//! Copying what was already on the pages. A line is copied as a text. An image is copied as a picture, which the
//! engine has to draw.

use std::fs::File;
use std::io::BufWriter;
use std::path::Path;
use std::sync::Arc;

use pdfapp_core::{Bitmap, MOST_COPIED, PdfError, Query};
use pdfapp_page::{
    Action, Color, Content, Matrix, Object, PageKey, Piece, PieceId, PieceKind, Placement, Point,
    Rect, Size, TextBox, To, Typing,
};

use super::acting::UNBORN;
use super::images::{Clip, Image, size_to_show};
use super::work::{Lost, Work};
use super::{Answer, Editor, Event, Merge, fonts};
use crate::private::PrivateFolder;

/// An image of the document on its way to the clipboard. Only the last one asked for matters.
pub(super) struct Copying {
    cuts: bool,
    copied: CopiedPiece,
    step: Step,
}

/// How it was when it was copied.
#[derive(Clone, Debug)]
pub(super) struct CopiedPiece {
    pub piece: PieceId,
    to: To,
}

enum Step {
    /// The engine is drawing it.
    Asked(Query),
    /// It is there, and the app was told to take it.
    Ready(Clip),
}

/// The width of a text box is measured without the last hundredths, and its text must not wrap.
const ROOM: f64 = 1.0;

/// A picture in a file of its own, as one that a person adds. Blocks. It is not read again to show it: with all its
/// pixels that would take a gigabyte in the worker.
pub(crate) fn as_image(bitmap: &Bitmap, taken: usize) -> Result<Arc<Image>, PdfError> {
    let writing = |error: std::io::Error| PdfError::writing(&error);
    let folder = PrivateFolder::new().map_err(writing)?;
    let path = folder.path().join("image.png");
    write_png(bitmap, &path).map_err(|error| writing(error.into()))?;
    // On paper as any image without a resolution of its own.
    let side = |pixels: u32| f64::from(pixels) * 72.0 / 96.0;
    let size = Size::new(side(bitmap.width), side(bitmap.height));
    let shown = smaller(bitmap, size_to_show(taken));
    Ok(Arc::new(Image::made(path, folder, size, shown)))
}

fn write_png(bitmap: &Bitmap, path: &Path) -> Result<(), png::EncodingError> {
    let file = BufWriter::new(File::create(path)?);
    let mut encoder = png::Encoder::new(file, bitmap.width, bitmap.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(&bitmap.rgba)?;
    writer.finish()
}

/// With at most so many pixels a side: each is the mean of a square of the others.
fn smaller(bitmap: &Bitmap, longest: u32) -> Bitmap {
    let by = bitmap.width.max(bitmap.height).div_ceil(longest).max(1);
    let (width, height) = (bitmap.width.div_ceil(by), bitmap.height.div_ceil(by));
    let pixels = bitmap.rgba.as_chunks::<4>().0;
    let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
    for y in (0..bitmap.height).step_by(by as usize) {
        for x in (0..bitmap.width).step_by(by as usize) {
            let (mut sums, mut count) = ([0_u64; 4], 0);
            for row in y..(y + by).min(bitmap.height) {
                let start = row as usize * bitmap.width as usize;
                let part = x as usize..(x + by).min(bitmap.width) as usize;
                for [red, green, blue, alpha] in &pixels[start..][part] {
                    // What is not there has no part in the color.
                    let there = u64::from(*alpha);
                    sums[0] += u64::from(*red) * there;
                    sums[1] += u64::from(*green) * there;
                    sums[2] += u64::from(*blue) * there;
                    sums[3] += there;
                    count += 1;
                }
            }
            let color = |sum: u64| ((sum + sums[3] / 2) / sums[3].max(1)) as u8;
            let alpha = ((sums[3] + count / 2) / count) as u8;
            rgba.extend([color(sums[0]), color(sums[1]), color(sums[2]), alpha]);
        }
    }
    Bitmap {
        width,
        height,
        rgba,
    }
}

impl Editor {
    /// The picture of an image of the document was asked for by a copy or a cut, and the app has not taken it yet.
    /// It is false again when it was taken, and when it was given up: [`Changes::EDITOR`] comes for both. A paste
    /// asked for meanwhile can wait for that. What the clipboard has then can be newer than the copy: an app that
    /// finds it so does not take the picture, and tells `app.editor.image-not-copied-meanwhile`.
    ///
    /// [`Changes::EDITOR`]: crate::Changes::EDITOR
    pub fn is_copying(&self) -> bool {
        self.copying.is_some()
    }

    /// The piece selected, for the clipboard. `None` also when its picture is on its way.
    pub(super) fn copy_piece(&mut self, id: PieceId, cuts: bool) -> Option<Clip> {
        let piece = self.piece(id)?;
        let to = self.to_now(piece)?;
        let (object, image) = match (&piece.kind, &to) {
            (PieceKind::Line(_), To::Line(_)) => (self.line_as_text(piece, &to)?, None),
            (PieceKind::Picture(_), To::Picture(change)) => {
                let Some(image) = change.image else {
                    self.ask_to_copy(id, to, cuts);
                    return None;
                };
                let object = alone(id.page, change.placement, Content::Image(image));
                (object, self.image(image).cloned())
            }
            _ => return None,
        };
        Some(Clip::new(vec![object], |_| image.clone()))
    }

    /// A text box that says the same in the same place, for who pastes it on a page.
    fn line_as_text(&self, piece: &Piece, to: &To) -> Option<Object> {
        let line = piece.line()?;
        let To::Line(change) = to else { return None };
        let spot = piece.spot(Some(to), self.width_now(piece, to))?;
        let words = change.text.as_ref().unwrap_or(&line.text);
        let mut text = TextBox::new(words.clone());
        text.size = line.size * change.scale;
        text.color = change.color.or(line.color).unwrap_or(Color::BLACK);
        let first = |letters: &Arc<pdfapp_page::Letters>| {
            let style = letters.line().first()?.style;
            Some(letters.styles().get(style as usize)?.similar)
        };
        if let Some(similar) = self.letters(piece.id).and_then(first) {
            (text.font, text.bold, text.italic) = (similar.family, similar.bold, similar.italic);
        }
        let typing = Typing::new(text.clone(), f64::INFINITY, self.system.word_stop());
        let before = spot.placement;
        let size = Size::new(typing.layout(fonts()).width + ROOM, before.size.height);
        // Its start stays where it is, also when it is turned.
        let longer = Point::new((size.width - before.size.width) / 2.0, 0.0);
        let longer = Matrix::rotation(before.angle).apply(longer);
        let placement = Placement {
            center: before.center + longer,
            size,
            ..before
        };
        let mut object = alone(piece.id.page, placement, Content::Text(text));
        object.fit_text(fonts());
        Some(object)
    }

    fn ask_to_copy(&mut self, id: PieceId, to: To, cuts: bool) {
        self.forget_copy();
        let Some(scale) = self.piece(id).and_then(own_scale) else {
            return;
        };
        let query = Query::new();
        self.copying = Some(Copying {
            cuts,
            copied: CopiedPiece { piece: id, to },
            step: Step::Asked(query.clone()),
        });
        let taken = self.taken_by_images();
        self.orders.push_back(Work::Copy(id, scale, taken, query));
    }

    /// Another copy, or another document, takes the place of the one on its way. An app that has not looked yet
    /// must not be told of it, or it would copy or cut what is selected now.
    pub(super) fn forget_copy(&mut self) {
        self.events
            .withdraw(|event| matches!(event, Event::Answer(_)));
        let Some(copying) = self.copying.take() else {
            return;
        };
        if let Step::Asked(query) = copying.step {
            query.cancel();
        }
        self.changed();
    }

    pub(crate) fn piece_copied(&mut self, id: PieceId, answer: Option<Result<Arc<Image>, Lost>>) {
        let is_it = |one: &mut Copying| {
            let is_waiting = matches!(&one.step, Step::Asked(query) if !query.is_cancelled());
            is_waiting && one.copied.piece == id
        };
        let Some(copying) = self.copying.take_if(is_it) else {
            return;
        };
        // Also when nothing comes of it.
        self.changed();
        let not_copied = self.text("app.editor.image-not-copied", &[]);
        let image = match answer {
            // While a text is written the clipboard is for that, and later it would be a surprise.
            Some(Ok(_)) if self.is_writing() => return self.tell(not_copied),
            Some(Ok(image)) => image,
            // The file is another one, or is away: that is told.
            None => return,
            Some(Err(_)) => return self.tell(not_copied),
        };
        let Some(piece) = self.piece(id) else { return };
        let is_smaller = is_too_large(piece);
        let Some(placement) = place_of_picture(piece, &copying.copied.to) else {
            return;
        };
        let object = alone(id.page, placement, Content::Image(pdfapp_page::ImageRef(0)));
        let clip = Clip::copied(object, image);
        let answer = if copying.cuts {
            Answer::Cut
        } else {
            Answer::Copy
        };
        self.copying = Some(Copying {
            step: Step::Ready(clip),
            ..copying
        });
        self.events.add(Event::Answer(answer));
        if is_smaller {
            self.tell(self.text("app.editor.copy-is-smaller", &[]));
        }
    }

    /// What the app was told that it can take, once.
    pub(super) fn take_copied(&mut self, cuts: bool) -> Option<(Clip, CopiedPiece)> {
        let is_it = |one: &mut Copying| one.cuts == cuts && matches!(one.step, Step::Ready(_));
        let copying = self.copying.take_if(is_it)?;
        self.changed();
        match copying.step {
            Step::Ready(clip) => Some((clip, copying.copied)),
            Step::Asked(_) => None,
        }
    }

    /// How it is now, to know later whether it has changed since.
    pub(super) fn as_copied(&self, piece: PieceId) -> Option<CopiedPiece> {
        let to = self.to_now(self.piece(piece)?)?;
        Some(CopiedPiece { piece, to })
    }

    /// Takes it away, if it is still as it was copied.
    pub(super) fn cut_piece(&mut self, copied: &CopiedPiece) -> bool {
        let id = copied.piece;
        let is_same = self.as_copied(id).is_some_and(|now| now.to == copied.to);
        if !is_same || self.is_writing_in(id) {
            return false;
        }
        if self.state.piece() == Some(id) {
            self.give_up_action();
        }
        self.change_piece(id, "app.editor.did.cut", Merge::Never, To::Gone)
    }

    /// Not an image that would lose pixels: what is cut is no longer in the document.
    pub(super) fn may_cut_piece(&self) -> bool {
        let piece = self.state.piece().and_then(|piece| self.piece(piece));
        let is_whole = piece.is_some_and(|piece| self.is_new_image(piece) || !is_too_large(piece));
        self.may(Action::Delete) && is_whole
    }

    /// It was put in the place of the one of the document, and its file is here.
    fn is_new_image(&self, piece: &Piece) -> bool {
        matches!(self.to_now(piece), Some(To::Picture(change)) if change.image.is_some())
    }
}

fn alone(page: PageKey, placement: Placement, content: Content) -> Object {
    Object {
        id: UNBORN,
        page,
        placement,
        opacity: 1.0,
        content,
    }
}

/// As many pixels in a point as the image has itself. The engine gives fewer of a large one.
fn own_scale(piece: &Piece) -> Option<f64> {
    let PieceKind::Picture(picture) = &piece.kind else {
        return None;
    };
    let size = piece.placement()?.size;
    let (wide, high) = picture.pixels;
    let scale = (f64::from(wide) / size.width).max(f64::from(high) / size.height);
    (scale.is_finite() && scale > 0.0).then_some(scale)
}

/// Its copy has fewer pixels than what is seen of it.
fn is_too_large(piece: &Piece) -> bool {
    let size = piece.drawn_place().map(Rect::size);
    let pixels = size.zip(own_scale(piece)).map(|(size, scale)| {
        let side = |points: f64| (points * scale).round();
        side(size.width) * side(size.height)
    });
    pixels.is_some_and(|pixels| pixels > f64::from(MOST_COPIED))
}

/// Where the picture goes that the engine has drawn of a piece, as it is now. That is upright on the page as it
/// was, with all that is around the piece.
fn place_of_picture(piece: &Piece, to: &To) -> Option<Placement> {
    let drawn = piece.drawn_place()?;
    let was = piece.placement()?;
    let to_page = piece.bitmap_to_page(to, drawn)?;
    let corner = |x: f64, y: f64| to_page.apply(Point::new(x, y));
    let (start, side, below) = (corner(0.0, 0.0), corner(1.0, 0.0), corner(0.0, 1.0));
    let To::Picture(now) = to else { return None };
    Some(Placement {
        center: Rect::around([side, below])?.center(),
        size: Size::new((side - start).length(), (below - start).length()),
        angle: (now.placement.angle - was.angle).rem_euclid(360.0) % 360.0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_to_show_is_the_mean_of_the_whole_one() {
        let (red, blue, nothing) = ([200, 0, 0, 255], [0, 0, 100, 255], [0; 4]);
        let rows = [
            [red, red, blue, nothing, red],
            [red, red, nothing, nothing, red],
            [blue, blue, blue, blue, blue],
        ];
        let whole = Bitmap {
            width: 5,
            height: 3,
            rgba: rows.concat().concat(),
        };
        let small = smaller(&whole, 3);
        assert_eq!((small.width, small.height), (3, 2));
        let pixels = small.rgba.as_chunks::<4>().0;
        // Only a quarter of the second is there, and it is all blue.
        assert_eq!(pixels, [red, [0, 0, 100, 64], red, blue, blue, blue]);
        assert_eq!(smaller(&whole, 5).rgba, whole.rgba);
    }

    #[test]
    fn a_copied_picture_has_a_file_with_the_same_pixels() {
        let bitmap = Bitmap {
            width: 2,
            height: 1,
            rgba: vec![10, 20, 30, 255, 0, 0, 0, 0],
        };
        let image = as_image(&bitmap, 0).unwrap();
        let file = std::io::BufReader::new(File::open(&image.path).unwrap());
        let mut reader = png::Decoder::new(file).read_info().unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut pixels).unwrap();
        assert_eq!(pixels, bitmap.rgba);
        assert_eq!((image.size.width, image.size.height), (1.5, 0.75));
        assert_eq!(image.shown.bitmap, bitmap);
    }
}
