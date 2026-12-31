//! Copying what was already on the pages. A line is copied as a text. An image is copied as a picture, which the
//! engine has to draw.

use std::sync::Arc;

use pdfapp_core::{Bitmap, Query};
use pdfapp_page::{
    Action, Color, Content, Matrix, Object, PageKey, Piece, PieceId, PieceKind, Placement, Point,
    Rect, Size, TextBox, To, Typing,
};

use super::acting::UNBORN;
use super::images::{Clip, Image, NotLoaded, Source, load, size_to_show};
use super::work::{Lost, Work};
use super::{Answer, Editor, Event, Merge, fonts};
use crate::service::Service;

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
    /// It can be taken.
    Ready(Clip),
    /// And the app knows.
    Told(Clip),
}

/// The width of a text box is measured without the last hundredths, and its text must not wrap.
const ROOM: f64 = 1.0;

/// A picture in a file of its own, as one that a person adds. Blocks.
pub(crate) fn as_image(
    service: &dyn Service,
    bitmap: &Bitmap,
    taken: usize,
) -> Result<Arc<Image>, NotLoaded> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, bitmap.width, bitmap.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_compression(png::Compression::Fast);
    let written = encoder.write_header().and_then(|mut writer| {
        writer.write_image_data(&bitmap.rgba)?;
        writer.finish()
    });
    // What is not a picture is refused with its first bytes.
    if written.is_err() {
        bytes.clear();
    }
    load(service, Source::Bytes(bytes), size_to_show(taken))
}

impl Editor {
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

    /// Another copy, or another document, takes the place of the one on its way.
    pub(super) fn forget_copy(&mut self) {
        if let Some(Copying {
            step: Step::Asked(query),
            ..
        }) = self.copying.take()
        {
            query.cancel();
        }
    }

    pub(crate) fn piece_copied(&mut self, id: PieceId, answer: Option<Result<Arc<Image>, Lost>>) {
        let is_it = |one: &mut Copying| {
            let is_waiting = matches!(&one.step, Step::Asked(query) if !query.is_cancelled());
            is_waiting && one.copied.piece == id
        };
        let Some(copying) = self.copying.take_if(is_it) else {
            return;
        };
        let image = match answer {
            Some(Ok(image)) => image,
            // The file is another one, or is away: that is told.
            None => return,
            Some(Err(_)) => return self.tell(self.text("app.editor.cannot-copy", &[])),
        };
        let piece = self.piece(id);
        let placement = piece.and_then(|piece| place_of_picture(piece, &copying.copied.to));
        let Some(placement) = placement else { return };
        let object = alone(id.page, placement, Content::Image(pdfapp_page::ImageRef(0)));
        let clip = Clip::new(vec![object], |_| Some(image.clone()));
        self.copying = Some(Copying {
            step: Step::Ready(clip),
            ..copying
        });
    }

    /// The app is told when it can take the picture: not while a text is written, or it would take that.
    pub(super) fn tell_what_is_copied(&mut self) {
        if self.is_writing() {
            return;
        }
        if let Some(copying) = &mut self.copying
            && let Step::Ready(clip) = &copying.step
        {
            copying.step = Step::Told(clip.clone());
            let answer = if copying.cuts {
                Answer::Cut
            } else {
                Answer::Copy
            };
            self.events.add(Event::Answer(answer));
            self.changed();
        }
    }

    /// What the app was told that it can take, once.
    pub(super) fn take_copied(&mut self, cuts: bool) -> Option<(Clip, CopiedPiece)> {
        let is_it = |one: &mut Copying| one.cuts == cuts && matches!(one.step, Step::Told(_));
        let copying = self.copying.take_if(is_it)?;
        match copying.step {
            Step::Told(clip) => Some((clip, copying.copied)),
            Step::Asked(_) | Step::Ready(_) => None,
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

    pub(super) fn may_cut_piece(&self) -> bool {
        self.may(Action::Delete)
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
