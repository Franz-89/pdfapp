//! Does the operations of a content one after the other, as who draws it, and takes note of the
//! letters and of the images.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;

use pdfapp_page::{Matrix, Point, Rect};
use qpdf::QPdfDictionary;

use super::budget::Budget;
use super::crops::{Crop, Cropper, Outline, corners};
use super::font::on_one_line;
use super::operands::{Operand, Operands};
use super::operations::Stream;
use super::resources::{Drawing, Form, Picture, Resources, Space, matrix};
use super::state::{Color, Paint, State};
use super::{At, ContentReader, Font, Image, Letter, Mark, PageContent, Painted, Run, Show, bytes};
use super::{Fill, shared};
use crate::assemble::object::{Id, id};
use crate::document::dict;
use crate::edits::ending::is_space;
use crate::edits::place;

/// The lines of a shape that is looked at. Larger ones are letters and drawings, which hide little.
const PLAIN: usize = 10;

/// Forms inside forms. Real pages have a few.
const DEEPEST: usize = 24;

/// The steps that an operation takes at least, beside its bytes.
const OPERATION: usize = 32;

/// Farther than this is not on any page.
const FARTHEST: f64 = 1e8;

struct Walk<'r> {
    reader: &'r mut ContentReader,
    page: PageContent,
    /// Those of the page first, where PDFium looks for what a form does not have.
    resources: Vec<Resources>,
    /// In [`PageContent::streams`]. `None` for a form that cannot be read.
    forms: HashMap<Id, Option<u32>>,
    /// Those of the forms that have some.
    own_resources: HashMap<Id, usize>,
    /// In [`PageContent::fonts`].
    fonts: HashMap<Id, u32>,
    missing_font: Option<u32>,
    /// The most states saved at one time: their place is used again.
    deepest: usize,
    budget: Budget,
}

/// Reading stops here: the budget is spent.
struct TooMuch;

fn enough(is_enough: bool) -> Result<(), TooMuch> {
    if is_enough { Ok(()) } else { Err(TooMuch) }
}

/// What a run needs to know of where it is.
struct Place {
    run: u32,
    resources: usize,
    /// The streams being drawn, from the page.
    inside: Vec<u32>,
    mark: Option<u32>,
    is_hidden: bool,
}

/// `start` has only the content of the page, and nothing of what it paints.
pub fn page(reader: &mut ContentReader, start: PageContent) -> PageContent {
    let resources = start.resources[0].clone().and_then(dict);
    let budget = reader.budget.clone();
    let mut walk = Walk {
        reader,
        page: start,
        resources: vec![Resources::new(resources)],
        forms: HashMap::new(),
        own_resources: HashMap::new(),
        fonts: HashMap::new(),
        missing_font: None,
        deepest: 0,
        budget,
    };
    let place = Place {
        run: 0,
        resources: 0,
        inside: vec![0],
        mark: None,
        is_hidden: false,
    };
    let is_done = walk.run(place, State::default()).is_ok();
    walk.page.is_complete = is_done && !walk.budget.is_spent();
    walk.page
}

impl Walk<'_> {
    fn run(&mut self, mut place: Place, mut state: State) -> Result<(), TooMuch> {
        let stream = self.page.runs[place.run as usize].stream;
        let stream = self.page.streams[stream as usize].clone();
        let outside = (place.mark, place.is_hidden);
        let mut saved = Vec::new();
        // The first operation of the path being made, and whether it will clip.
        let (mut path, mut clips) = (None, false);
        let mut has_cropping_letters = false;
        for (index, &operation) in stream.operations.iter().enumerate() {
            enough(self.budget.work(operation.range().len() + OPERATION))?;
            let at = At {
                run: place.run,
                operation: index as u32,
            };
            let operator = stream.operator(operation);
            let operands = || Operands::read(stream.operands(operation));
            match operator {
                b"m" | b"l" | b"c" | b"v" | b"y" | b"re" => {
                    path.get_or_insert(index);
                }
                b"h" => {}
                b"W" | b"W*" => clips = true,
                b"n" | b"S" | b"s" | b"f" | b"F" | b"f*" | b"B" | b"B*" | b"b" | b"b*" => {
                    let made = path.unwrap_or(index)..index;
                    if !matches!(operator, b"n" | b"S" | b"s") && made.len() <= PLAIN {
                        self.fill(&stream, made.clone(), &state, &place)?;
                    }
                    if clips {
                        let outline = Outline::read(&stream, made.clone());
                        let first = made.start as u32;
                        self.crop(Cropper::Path { first, end: at }, &outline, &mut state)?;
                    }
                    (path, clips) = (None, false);
                }
                b"q" => {
                    if saved.len() == self.deepest {
                        enough(self.budget.keep_one::<State>())?;
                        self.deepest += 1;
                    }
                    saved.push(state);
                }
                b"Q" => state = saved.pop().unwrap_or(state),
                b"cm" => state.transform(matrix_of(&operands())),
                b"Do" => self.draw(at, &operands(), &state, &place)?,
                b"BI" => {
                    let picture = written_picture(&stream.bytes[operation.range()]);
                    self.image(at, &picture, &state, &place)?;
                }
                b"BMC" | b"BDC" => self.open_mark(at, &operands(), &mut place)?,
                b"EMC" => {
                    // A form does not close what is open where it is drawn.
                    if let Some(mark) = place.mark.filter(|_| place.mark != outside.0) {
                        let parent = self.page.marks[mark as usize].parent;
                        place.mark = parent;
                        place.is_hidden = match parent {
                            Some(parent) if place.mark != outside.0 => {
                                self.page.marks[parent as usize].is_hidden
                            }
                            _ => outside.1,
                        };
                    }
                }
                b"w" => state.line_width = operands().number(0),
                b"sh" => self.shade(&state, &place)?,
                b"gs" => self.set_look(at, &operands(), &mut state, place.resources),
                b"ET" if std::mem::take(&mut has_cropping_letters) => {
                    // Their shapes are not worked out.
                    let all = Outline::of_box(self.page.sides);
                    let to_page = std::mem::replace(&mut state.to_page, Matrix::IDENTITY);
                    self.crop(Cropper::Letters(at), &all.without_corners(), &mut state)?;
                    state.to_page = to_page;
                }
                b"Tj" | b"TJ" | b"'" | b"\"" => {
                    let operands = operands();
                    has_cropping_letters |= state.mode > 3;
                    if operator == b"\"" {
                        state.word_space = operands.number(2);
                        state.letter_space = operands.number(1);
                    }
                    if operator == b"'" || operator == b"\"" {
                        state.next_line(0.0, -state.leading);
                    }
                    // The other way round, readers show nothing.
                    let elements = match operands.get(0) {
                        Some(Operand::Array(elements)) if operator == b"TJ" => elements,
                        Some(text @ Operand::Text(_)) if operator != b"TJ" => {
                            std::slice::from_ref(text)
                        }
                        _ => continue,
                    };
                    self.show(at, elements, &mut state, &place)?;
                }
                b"Tf" => {
                    let operands = operands();
                    state.size = operands.number(0);
                    let name = operands.name(1).unwrap_or_default();
                    state.font = Some(self.font(name, place.resources));
                }
                _ => {
                    set_text(operator, &operands, &mut state);
                    self.set_color(at, operator, &operands, &mut state, place.resources);
                }
            }
        }
        Ok(())
    }

    /// Takes note of a shape that hides what is under it.
    fn fill(
        &mut self,
        stream: &Stream,
        path: std::ops::Range<usize>,
        state: &State,
        place: &Place,
    ) -> Result<(), TooMuch> {
        let is_opaque = state.fill_alpha == 1.0 && !state.is_blended && !state.is_masked;
        let has_ink = !matches!(state.fill.space, Some((_, Space::Nothing)));
        if place.is_hidden || !is_opaque || !has_ink {
            return Ok(());
        }
        let points = Outline::read(stream, path).points.into_iter();
        let around = Rect::around(points.map(|point| state.to_page.apply(point)));
        self.cover(around, state)
    }

    /// Takes note of a shade, which fills all that it can. It can end before.
    fn shade(&mut self, state: &State, place: &Place) -> Result<(), TooMuch> {
        let is_opaque = state.fill_alpha == 1.0 && !state.is_blended && !state.is_masked;
        if place.is_hidden || !is_opaque {
            return Ok(());
        }
        self.cover(Some(self.page.sides), state)
    }

    fn cover(&mut self, around: Option<Rect>, state: &State) -> Result<(), TooMuch> {
        let around = around.and_then(|around| match state.clip {
            Some(clip) => shared(around, clip),
            None => Some(around),
        });
        if let Some(around) = around {
            enough(self.budget.keep_one::<Fill>())?;
            let over = self.page.painted.len() as u32;
            self.page.fills.push(Fill { around, over });
        }
        Ok(())
    }

    /// Looks where a content does, then in the page, as PDFium.
    fn find<T>(&mut self, own: usize, look: impl Fn(&mut Self, usize) -> Option<T>) -> Option<T> {
        look(self, own).or_else(|| (own != 0).then(|| look(self, 0))?)
    }

    fn font(&mut self, name: &[u8], resources: usize) -> u32 {
        let found = self.find(resources, |walk, list| {
            if let Some(&known) = walk.resources[list].fonts.get(name) {
                return Some(known);
            }
            let font = walk.resources[list].find("/Font", name);
            let font = walk.add_font(&font.and_then(dict)?);
            walk.resources[list].fonts.insert(name.to_vec(), font);
            Some(font)
        });
        found.unwrap_or_else(|| self.no_font())
    }

    fn add_font(&mut self, font: &QPdfDictionary) -> u32 {
        let id = id(font);
        if let Some(&known) = id.and_then(|id| self.fonts.get(&id)) {
            return known;
        }
        let font = self.reader.font(font);
        let index = self.page.fonts.len() as u32;
        self.page.fonts.push(font);
        if let Some(id) = id {
            self.fonts.insert(id, index);
        }
        index
    }

    fn no_font(&mut self) -> u32 {
        *self.missing_font.get_or_insert_with(|| {
            self.page.fonts.push(Rc::new(Font::missing()));
            self.page.fonts.len() as u32 - 1
        })
    }

    fn set_look(&mut self, at: At, operands: &Operands, state: &mut State, resources: usize) {
        let name = operands.name(0).unwrap_or_default();
        let look = self.find(resources, |walk, list| walk.resources[list].look(name));
        let Some(look) = look else { return };
        if let Some((font, size)) = &look.font {
            state.font = Some(self.add_font(font));
            state.size = *size;
        }
        state.fill_alpha = look.fill_alpha.unwrap_or(state.fill_alpha);
        state.stroke_alpha = look.stroke_alpha.unwrap_or(state.stroke_alpha);
        state.line_width = look.line_width.unwrap_or(state.line_width);
        state.is_blended = look.is_blended.unwrap_or(state.is_blended);
        if let Some(is_masked) = look.is_masked {
            state.is_masked = is_masked;
            state.masked_by = is_masked.then_some(at);
        }
    }

    fn set_color<'a>(
        &mut self,
        at: At,
        operator: &[u8],
        operands: &impl Fn() -> Operands<'a>,
        state: &mut State,
        resources: usize,
    ) {
        let is_fill = operator.first().is_some_and(u8::is_ascii_lowercase);
        let paint = if is_fill {
            &mut state.fill
        } else {
            &mut state.stroke
        };
        let color = |space| color(space, &operands());
        match operator {
            b"g" | b"G" => *paint = Paint::device(at, Space::Gray, color(Space::Gray)),
            b"rg" | b"RG" => *paint = Paint::device(at, Space::Rgb, color(Space::Rgb)),
            b"k" | b"K" => *paint = Paint::device(at, Space::Cmyk, color(Space::Cmyk)),
            b"cs" | b"CS" => {
                let operands = operands();
                let name = operands.name(0).unwrap_or_default();
                let space = self.resources[resources].space(name);
                *paint = Paint {
                    color: black(space),
                    set: None,
                    space: Some((at, space)),
                };
            }
            b"sc" | b"scn" | b"SC" | b"SCN" => {
                let space = paint.space.map_or(Space::Gray, |(_, space)| space);
                paint.color = color(space);
                paint.set = Some(at);
            }
            _ => {}
        }
    }

    fn open_mark(&mut self, at: At, operands: &Operands, place: &mut Place) -> Result<(), TooMuch> {
        enough(self.budget.keep_one::<Mark>())?;
        let (mut text, mut is_hidden): (Option<Rc<str>>, bool) = (None, false);
        match operands.get(0) {
            Some(Operand::Dictionary(entries)) => {
                let is_text = |entry: &&[Operand]| matches!(&entry[0], Operand::Name(name) if **name == *b"ActualText");
                if let Some([_, Operand::Text(said)]) = entries.chunks(2).find(is_text) {
                    enough(self.budget.keep(said.len()))?;
                    text = Some(on_one_line(&text_string(said)).into());
                }
            }
            Some(Operand::Name(name)) if operands.all().len() > 1 => {
                let found = self.find(place.resources, |walk, list| {
                    walk.resources[list].properties(name, &walk.reader.layers, &walk.budget)
                });
                if let Some(found) = found {
                    text.clone_from(&found.actual_text);
                    is_hidden = found.is_hidden && operands.name(1) == Some(b"OC");
                }
            }
            _ => {}
        }
        place.is_hidden |= is_hidden;
        let around = place.mark.map(|mark| &self.page.marks[mark as usize]);
        let mark = Mark {
            at,
            said_by: match text {
                Some(_) => Some(self.page.marks.len() as u32),
                None => around.and_then(|mark| mark.said_by),
            },
            parent: place.mark,
            actual_text: text,
            is_hidden: place.is_hidden,
        };
        place.mark = Some(self.page.marks.len() as u32);
        self.page.marks.push(mark);
        Ok(())
    }

    fn draw(
        &mut self,
        at: At,
        operands: &Operands,
        state: &State,
        place: &Place,
    ) -> Result<(), TooMuch> {
        let name = operands.name(0).unwrap_or_default();
        let drawing = self.find(place.resources, |walk, list| {
            walk.resources[list].drawing(name, &walk.reader.layers, &walk.budget)
        });
        match drawing.as_deref() {
            Some(Drawing::Image(picture)) => self.image(at, picture, state, place),
            Some(Drawing::Form(form)) => self.draw_form(at, form, *state, place),
            None => Ok(()),
        }
    }

    fn crop(&mut self, by: Cropper, outline: &Outline, state: &mut State) -> Result<(), TooMuch> {
        let to_page = |point: &Point| state.to_page.apply(*point);
        // Without a path readers cut nothing.
        let Some(around) = Rect::around(outline.points.iter().map(to_page)) else {
            return Ok(());
        };
        enough(self.budget.keep_one::<Crop>())?;
        let corners = outline
            .corners()
            .map(|all| all.map(|point| to_page(&point)));
        let outer = state.crop.replace(self.page.crops.len() as u32);
        self.page.crops.push(Crop {
            by,
            corners,
            around,
            to_page: state.to_page,
            outer,
        });
        state.clip_to(around);
        Ok(())
    }

    fn draw_form(
        &mut self,
        at: At,
        form: &Form,
        mut state: State,
        place: &Place,
    ) -> Result<(), TooMuch> {
        let Some((stream, resources)) = self.form(form, place.resources)? else {
            return Ok(());
        };
        // A form that draws itself never ends: readers draw nothing.
        if place.inside.contains(&stream) {
            return Ok(());
        }
        if place.inside.len() > DEEPEST {
            return Err(TooMuch);
        }
        enough(self.budget.keep_one::<Run>())?;
        let run = self.page.runs.len() as u32;
        state.transform(form.matrix);
        self.page.runs.push(Run {
            stream,
            drawn_by: Some(at),
            resources: resources as u32,
            to_page: state.to_page,
            sides: form.sides.and_then(|[left, bottom, right, top]| {
                Rect::around(corners(left, bottom, right, top))
            }),
        });
        state.text = Matrix::IDENTITY;
        state.line = Matrix::IDENTITY;
        if let Some([left, bottom, right, top]) = form.sides {
            let outline = Outline::of_box(Rect::new(left, bottom, right, top));
            self.crop(Cropper::Box(run), &outline, &mut state)?;
        }
        let mut inside = place.inside.clone();
        inside.push(stream);
        let place = Place {
            run,
            resources,
            inside,
            mark: place.mark,
            is_hidden: place.is_hidden || form.is_hidden,
        };
        self.run(place, state)
    }

    fn form(&mut self, form: &Form, around: usize) -> Result<Option<(u32, usize)>, TooMuch> {
        // Streams are always objects of their own.
        let Some(id) = form.id else { return Ok(None) };
        let stream = match self.forms.get(&id) {
            Some(known) => *known,
            None => {
                let new = self.form_stream(id, form)?;
                self.forms.insert(id, new);
                new
            }
        };
        // A form without its own uses those of whoever draws it, each time.
        let resources = match self.own_resources.get(&id) {
            Some(known) => *known,
            None => match form.resources.clone().and_then(dict) {
                Some(own) => {
                    self.resources.push(Resources::new(Some(own)));
                    self.page.resources.push(form.resources.clone());
                    self.own_resources.insert(id, self.resources.len() - 1);
                    self.resources.len() - 1
                }
                None => around,
            },
        };
        Ok(stream.map(|stream| (stream, resources)))
    }

    fn form_stream(&mut self, id: Id, form: &Form) -> Result<Option<u32>, TooMuch> {
        let content = bytes::decoded(form.content.clone(), bytes::MOST, &self.budget);
        enough(!self.budget.is_spent())?;
        let Some(content) = content else {
            return Ok(None);
        };
        let stream = Stream::new(Some(id), vec![(Some(id), content)], &self.budget);
        self.page.streams.push(Rc::new(stream));
        Ok(Some(self.page.streams.len() as u32 - 1))
    }

    fn image(
        &mut self,
        at: At,
        picture: &Picture,
        state: &State,
        place: &Place,
    ) -> Result<(), TooMuch> {
        enough(self.budget.keep_one::<Image>())?;
        let to_page = state.to_page;
        let ends = [Point::new(0.0, 0.0), Point::new(1.0, 1.0)];
        if ends.iter().all(|&end| is_near(to_page.apply(end))) {
            let index = self.page.images.len() as u32;
            self.page.painted.push(Painted::Image(index));
            self.page.images.push(Image {
                at,
                object: picture.object,
                pixels: picture.pixels,
                is_stencil: picture.is_stencil,
                has_mask: picture.has_mask,
                colors: picture.colors,
                to_page,
                state: *state,
                mark: place.mark,
                is_hidden: place.is_hidden || picture.is_hidden,
                painted: self.page.painted.len() as u32 - 1,
            });
        }
        Ok(())
    }

    fn show(
        &mut self,
        at: At,
        elements: &[Operand],
        state: &mut State,
        place: &Place,
    ) -> Result<(), TooMuch> {
        let font = match state.font {
            Some(font) => font,
            None => *state.font.insert(self.no_font()),
        };
        let font = self.page.fonts[font as usize].clone();
        let to_page = place::compose(state.to_page, state.text);
        let show = self.page.shows.len() as u32;
        let first = self.page.letters.len();
        // Along the line, down in a vertical one.
        let along_scale = if font.is_vertical { 1.0 } else { state.stretch };
        let mut along = 0.0;
        for (element, value) in elements.iter().enumerate() {
            let text = match value {
                Operand::Number(back) => {
                    along -= back / 1000.0 * state.size * along_scale;
                    continue;
                }
                Operand::Text(text) => text,
                _ => continue,
            };
            let mut offset = 0;
            while offset < text.len() {
                if !self.budget.letter() {
                    // A show is whole, or it is not there.
                    self.page.letters.truncate(first);
                    return Err(TooMuch);
                }
                let code = font.code(&text[offset..]);
                let glyph = font.glyph(code);
                let is_space = code.length == 1 && code.value == 32;
                let space = if is_space { state.word_space } else { 0.0 };
                let space = state.letter_space + space;
                let point = |x, y| to_page.apply(Point::new(x, y + state.rise));
                let (width, start, end) = match glyph.vertical {
                    None => {
                        let end = along + glyph.width * state.size * along_scale;
                        (glyph.width, point(along, 0.0), point(end, 0.0))
                    }
                    Some(vertical) => {
                        let end = along + vertical.advance * state.size;
                        (vertical.advance, point(0.0, along), point(0.0, end))
                    }
                };
                let advance = (width * state.size + space) * along_scale;
                if is_near(start) && is_near(end) {
                    self.page.letters.push(Letter {
                        show,
                        element: element as u32,
                        offset: offset as u32,
                        code,
                        characters: glyph.characters,
                        width,
                        along,
                        advance,
                        start,
                        end,
                    });
                }
                along += advance;
                offset += usize::from(code.length);
            }
        }
        let last = self.page.letters.len();
        if last > first {
            enough(self.budget.keep_one::<Show>())?;
            self.page.painted.push(Painted::Show(show));
            self.page.shows.push(Show {
                at,
                em: font.em,
                state: *state,
                letters: first as u32..last as u32,
                advance: along,
                mark: place.mark,
                is_hidden: place.is_hidden,
                painted: self.page.painted.len() as u32 - 1,
            });
        }
        let by = if font.is_vertical {
            Point::new(0.0, along)
        } else {
            Point::new(along, 0.0)
        };
        state.text = state.text.after(1.0, 1.0, by);
        Ok(())
    }
}

/// The operators that change only the state of the text.
fn set_text<'a>(operator: &[u8], operands: &impl Fn() -> Operands<'a>, state: &mut State) {
    let number = |from_last| operands().number(from_last);
    match operator {
        b"BT" => {
            state.text = Matrix::IDENTITY;
            state.line = Matrix::IDENTITY;
        }
        b"Tc" => state.letter_space = number(0),
        b"Tw" => state.word_space = number(0),
        b"Tz" => state.stretch = number(0) / 100.0,
        b"TL" => state.leading = number(0),
        b"Ts" => state.rise = number(0),
        b"Tr" => {
            let mode = number(0);
            if (0.0..8.0).contains(&mode) {
                state.mode = mode as u8;
            }
        }
        b"Td" => state.next_line(number(1), number(0)),
        b"TD" => {
            state.leading = -number(0);
            state.next_line(number(1), number(0));
        }
        b"Tm" => {
            state.line = matrix_of(&operands());
            state.text = state.line;
        }
        b"T*" => state.next_line(0.0, -state.leading),
        _ => {}
    }
}

fn is_near(point: Point) -> bool {
    point.x.abs() < FARTHEST && point.y.abs() < FARTHEST
}

fn matrix_of(operands: &Operands) -> Matrix {
    matrix([5, 4, 3, 2, 1, 0].map(|from_last| operands.number(from_last)))
}

/// An image written in the content, from `BI` to `EI`.
fn written_picture(content: &[u8]) -> Picture {
    // Its entries end where its bytes start, which can look like anything.
    let is_start = |three: &[u8]| is_space(three[0]) && three[1..] == *b"ID";
    let end = content.windows(3).position(is_start);
    let entries = Operands::read_all(&content[2..end.unwrap_or(content.len()).max(2)]);
    let value = |short: &[u8], long: &[u8]| {
        let mut pairs = entries.all().chunks(2);
        pairs.find_map(|pair| match pair {
            [Operand::Name(key), value] if **key == *short || **key == *long => Some(value),
            _ => None,
        })
    };
    let side = |short, long| match value(short, long) {
        Some(Operand::Number(side)) => *side as u32,
        _ => 0,
    };
    Picture {
        object: None,
        pixels: (side(b"W", b"Width"), side(b"H", b"Height")),
        is_stencil: value(b"IM", b"ImageMask") == Some(&Operand::Other(b"true")),
        has_mask: false,
        colors: {
            let mut hasher = DefaultHasher::new();
            for (short, long) in [
                (b"CS".as_slice(), b"ColorSpace".as_slice()),
                (b"BPC", b"BitsPerComponent"),
                (b"F", b"Filter"),
                (b"D", b"Decode"),
            ] {
                format!("{:?}", value(short, long)).hash(&mut hasher);
            }
            hasher.finish()
        },
        is_hidden: false,
    }
}

fn color(space: Space, operands: &Operands) -> Option<Color> {
    let number = |from_last| operands.number(from_last) as f32;
    // A pattern has a name after its numbers.
    if operands.name(0).is_some() {
        return None;
    }
    match space {
        Space::Gray => Some(Color::Gray(number(0))),
        Space::Rgb => Some(Color::Rgb([number(2), number(1), number(0)])),
        Space::Cmyk => Some(Color::Cmyk([number(3), number(2), number(1), number(0)])),
        Space::Nothing | Space::Other => None,
    }
}

/// The color that a space starts with.
fn black(space: Space) -> Option<Color> {
    match space {
        Space::Gray => Some(Color::Gray(0.0)),
        Space::Rgb => Some(Color::Rgb([0.0; 3])),
        Space::Cmyk => Some(Color::Cmyk([0.0, 0.0, 0.0, 1.0])),
        Space::Nothing | Space::Other => None,
    }
}

/// A text of a dictionary, in one of the ways a PDF writes them.
pub fn text_string(bytes: &[u8]) -> String {
    let units = |swap: bool, bytes: &[u8]| -> String {
        let pairs = bytes.as_chunks::<2>().0.iter();
        let units = pairs.map(|&pair| match swap {
            true => u16::from_le_bytes(pair),
            false => u16::from_be_bytes(pair),
        });
        char::decode_utf16(units)
            .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect()
    };
    match bytes {
        [0xfe, 0xff, rest @ ..] => units(false, rest),
        [0xff, 0xfe, rest @ ..] => units(true, rest),
        [0xef, 0xbb, 0xbf, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        // The encoding of PDF is Latin 1 but for signs that no letter needs.
        _ => bytes.iter().map(|&byte| char::from(byte)).collect(),
    }
}
