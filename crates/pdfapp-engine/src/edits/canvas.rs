//! What is drawn, as the operators of the content of a page.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;

use pdfapp_core::PdfError;
use pdfapp_page::{
    Blend, Cap, Color, Draw, FontId, Fonts, ImageRef, Join, Matrix, Path, PlacedGlyph, Point,
    Segment, drawn_bounds, glyph_to_page,
};
use pdfium_render::prelude::PdfPageObjectType;
use qpdf::{QPdf, QPdfDictionary, QPdfObject, QPdfObjectLike};

use super::font::UsedFont;
use super::look_back::{Around, Shown};
use super::place::compose;
use crate::assemble::object::{Id, id, is_exact, shallow_copy};
use crate::document::dict;
use crate::images::{self, Embedded, deflate, object, stream};

/// What the pages of a document have in common: each of these is in the file once.
pub struct Shared<'a> {
    pub pdf: &'a QPdf,
    pub fonts: &'a Fonts,
    /// The files of the images that the objects use.
    files: &'a BTreeMap<ImageRef, Vec<u8>>,
    used_fonts: HashMap<FontId, UsedFont>,
    images: HashMap<ImageRef, Embedded>,
    looks: HashMap<(String, Blend), QPdfObject>,
    /// The first version of the format with all that was used.
    pub version: &'static str,
}

impl<'a> Shared<'a> {
    pub fn new(
        pdf: &'a QPdf,
        fonts: &'a Fonts,
        files: &'a BTreeMap<ImageRef, Vec<u8>>,
    ) -> Shared<'a> {
        Shared {
            pdf,
            fonts,
            files,
            used_fonts: HashMap::new(),
            images: HashMap::new(),
            looks: HashMap::new(),
            version: "1.3",
        }
    }

    /// For a page that is only to be drawn, and shares nothing with those that are saved.
    pub fn fresh(&self) -> Shared<'a> {
        Shared::new(self.pdf, self.fonts, self.files)
    }

    /// Puts the fonts in the document, once all the pages are written.
    pub fn finish(&mut self) -> Result<(), PdfError> {
        let mut fonts: Vec<_> = self.used_fonts.drain().collect();
        // Always in the same order, so that the same edits give the same file.
        fonts.sort_by_key(|(id, _)| id.postscript_name());
        fonts
            .into_iter()
            .try_for_each(|(_, font)| font.finish(self.pdf))
    }

    /// Writes what is known of the included fonts, for who reads a page before the end, and gives them.
    pub fn describe_fonts(&self) -> Result<Vec<Id>, PdfError> {
        let fonts = self.used_fonts.values();
        fonts.map(|font| font.describe(self.pdf)).collect()
    }

    fn needs(&mut self, version: &'static str) {
        self.version = self.version.max(version);
    }

    pub fn font(&mut self, id: FontId) -> &mut UsedFont {
        let pdf = self.pdf;
        self.used_fonts
            .entry(id)
            .or_insert_with(|| UsedFont::new(pdf, id))
    }

    pub(crate) fn image(&mut self, image: ImageRef) -> Result<Embedded, PdfError> {
        if let Some(known) = self.images.get(&image) {
            return Ok(known.clone());
        }
        let file = &self.files[&image];
        // The same file may have been given twice.
        let mut known = self.images.iter();
        let embedded = match known.find(|(other, _)| self.files[other] == *file) {
            Some((_, same)) => same.clone(),
            // The document is the first input.
            None => images::embed(self.pdf, file)
                .map_err(|error| error.at_input(image.0 as usize + 1))?,
        };
        self.needs(embedded.version);
        self.images.insert(image, embedded.clone());
        Ok(embedded)
    }

    /// The state that makes what follows transparent, or multiplied by what is below.
    pub fn look(&mut self, opacity: f32, blend: Blend) -> Result<QPdfObject, PdfError> {
        self.needs("1.4");
        let opacity = decimal(opacity.into(), 4);
        let key = (opacity, blend);
        if let Some(known) = self.looks.get(&key) {
            return Ok(known.clone());
        }
        let mode = match blend {
            Blend::Normal => "/Normal",
            Blend::Multiply => "/Multiply",
        };
        let opacity = &key.0;
        let state = format!("<< /Type /ExtGState /ca {opacity} /CA {opacity} /BM {mode} >>");
        let state = object(self.pdf, &state)?.into_indirect();
        self.looks.insert(key, state.clone());
        Ok(state)
    }
}

/// The resources that a content refers to by name.
pub struct Resources {
    all: QPdfDictionary,
    /// The parts, such as `/Font`, that belong only to this content.
    parts: HashMap<&'static str, QPdfDictionary>,
    names: HashMap<Id, String>,
    /// The last number given to a name of ours.
    last: u32,
}

impl Resources {
    /// Those of a page, which other pages may use too: nothing is written in them, but in copies of
    /// the parts that change.
    pub fn copy_of(pdf: &QPdf, resources: Option<QPdfDictionary>) -> Resources {
        Resources {
            all: resources.map_or_else(|| pdf.new_dictionary(), |all| own(&all)),
            parts: HashMap::new(),
            names: HashMap::new(),
            last: 0,
        }
    }

    pub fn dictionary(&self) -> &QPdfDictionary {
        &self.all
    }

    /// The name of an object, which is given one if needed.
    pub fn name(&mut self, part: &'static str, object: &QPdfObject) -> String {
        let known = id(object).and_then(|id| self.names.get(&id));
        if let Some(name) = known {
            return name.clone();
        }
        let all = &self.all;
        let part = self.parts.entry(part).or_insert_with(|| {
            let copy = match all.get(part).and_then(dict) {
                Some(shared) => own(&shared),
                None => all.owner().new_dictionary(),
            };
            all.set(part, &copy);
            copy
        });
        // From the last one: starting again for every name would take longer and longer.
        let name = loop {
            self.last += 1;
            let name = format!("/Added{}", self.last);
            if !part.has(&name) {
                break name;
            }
        };
        part.set(&name, object);
        if let Some(id) = id(object) {
            self.names.insert(id, name.clone());
        }
        name
    }
}

/// A copy that can be changed. A dictionary with names that cannot be read as they are is not
/// copied, as they would be lost: one more name in it changes nothing for the others that use it.
pub fn own(dictionary: &QPdfDictionary) -> QPdfDictionary {
    if dictionary.keys().iter().all(|key| is_exact(key)) {
        shallow_copy(dictionary)
    } else {
        dictionary.as_object().clone().into()
    }
}

/// A content that is being written.
pub struct Canvas<'a, 'b> {
    shared: &'a mut Shared<'b>,
    resources: Resources,
    out: String,
    shown: Vec<Shown>,
    /// Not on the page itself, but in a content that the page draws.
    is_form: bool,
}

impl<'a, 'b> Canvas<'a, 'b> {
    pub fn new(shared: &'a mut Shared<'b>, resources: Resources) -> Canvas<'a, 'b> {
        Canvas {
            shared,
            resources,
            out: String::new(),
            shown: Vec::new(),
            is_form: false,
        }
    }

    /// The content, what it uses, and what a reader finds in it, on the page as it is seen.
    pub fn finish(self) -> (String, Resources, Vec<Shown>) {
        (self.out, self.resources, self.shown)
    }

    /// Notes what a reader will find for the operators of these.
    fn show(&mut self, kind: PdfPageObjectType, draws: &[Draw]) {
        // Readers measure a text by its lines and a line with its corners, and round the numbers.
        let place = drawn_bounds(draws, self.shared.fonts).map(|place| {
            let sides = [place.left, place.top, place.right, place.bottom];
            let furthest = sides
                .into_iter()
                .fold(0.0, |most: f64, v| most.max(v.abs()));
            (place, 2.0 + 2.0 * thickest(draws) + furthest * 1e-4)
        });
        self.shown.push(Shown {
            kind,
            place: place.map(|(place, room)| Around::new(place, room)),
        });
    }

    /// The things of a list, each over the one before. Every one sets all that it depends on.
    pub fn draw(&mut self, draws: &[Draw]) -> Result<(), PdfError> {
        for draw in draws {
            let one = std::slice::from_ref(draw);
            match draw {
                Draw::Group { draws, opacity } => self.group(draws, *opacity)?,
                Draw::Image {
                    image,
                    to_page,
                    opacity,
                } => {
                    self.show(PdfPageObjectType::Image, one);
                    self.image(*image, *to_page, *opacity)?;
                }
                Draw::Fill { paint, .. }
                | Draw::Stroke { paint, .. }
                | Draw::Glyphs { paint, .. } => {
                    if paint.blend != Blend::Normal && !self.is_form {
                        self.blended(one)?;
                        continue;
                    }
                    let is_text = matches!(draw, Draw::Glyphs { .. });
                    self.show(
                        if is_text {
                            PdfPageObjectType::Text
                        } else {
                            PdfPageObjectType::Path
                        },
                        one,
                    );
                    let is_plain = paint.opacity == 1.0 && paint.blend == Blend::Normal;
                    if !is_plain {
                        self.set_look(paint.opacity, paint.blend)?;
                    }
                    self.mark(draw)?;
                    if !is_plain {
                        self.out.push_str("Q\n");
                    }
                }
            }
        }
        Ok(())
    }

    /// The operators of what is made of one color.
    fn mark(&mut self, draw: &Draw) -> Result<(), PdfError> {
        match draw {
            Draw::Fill { path, paint } => {
                self.color(paint.color, "rg");
                self.path(path);
                self.out.push_str("f\n");
            }
            Draw::Stroke {
                path,
                paint,
                width,
                cap,
                join,
            } => {
                self.color(paint.color, "RG");
                let cap = match cap {
                    Cap::Butt => 0,
                    Cap::Round => 1,
                };
                let join = match join {
                    Join::Miter => 0,
                    Join::Round => 1,
                };
                let width = decimal(*width, 6);
                let _ = writeln!(self.out, "{width} w {cap} J {join} j");
                self.path(path);
                self.out.push_str("S\n");
            }
            Draw::Glyphs {
                font,
                size,
                glyphs,
                text,
                to_page,
                paint,
            } => {
                self.color(paint.color, "rg");
                self.line(*font, *size, glyphs, text, *to_page)?;
            }
            Draw::Image { .. } | Draw::Group { .. } => {}
        }
        Ok(())
    }

    /// Saves the state and changes how the colors meet those below.
    fn set_look(&mut self, opacity: f32, blend: Blend) -> Result<(), PdfError> {
        let state = self.shared.look(opacity, blend)?;
        let name = self.resources.name("/ExtGState", &state);
        let _ = writeln!(self.out, "q {name} gs");
        Ok(())
    }

    fn color(&mut self, Color(red, green, blue): Color, operator: &str) {
        for part in [red, green, blue] {
            let _ = write!(self.out, "{} ", decimal(f64::from(part) / 255.0, 4));
        }
        let _ = writeln!(self.out, "{operator}");
    }

    fn point(&mut self, p: Point) {
        let _ = write!(self.out, "{} {} ", decimal(p.x, 5), decimal(p.y, 5));
    }

    fn path(&mut self, path: &Path) {
        for segment in &path.segments {
            let operator = match *segment {
                Segment::Move(to) => {
                    self.point(to);
                    "m\n"
                }
                Segment::Line(to) => {
                    self.point(to);
                    "l\n"
                }
                Segment::Curve(first, second, to) => {
                    self.point(first);
                    self.point(second);
                    self.point(to);
                    "c\n"
                }
                Segment::Close => "h\n",
            };
            self.out.push_str(operator);
        }
    }

    fn image(&mut self, image: ImageRef, to_page: Matrix, opacity: f32) -> Result<(), PdfError> {
        let Embedded {
            xobject,
            upright: [a, b, c, d, e, f],
            ..
        } = self.shared.image(image)?;
        if opacity == 1.0 {
            self.out.push_str("q\n");
        } else {
            self.set_look(opacity, Blend::Normal)?;
        }
        let name = self.resources.name("/XObject", &xobject);
        let upright = Matrix { a, b, c, d, e, f };
        let place = matrix(compose(to_page, upright));
        let _ = writeln!(self.out, "{place} cm {name} Do Q");
        Ok(())
    }

    /// Something whose color mixes with those below. It goes in a content of its own: when the state
    /// that mixes them is among the resources of the page, and the page declares a space of colors
    /// such as CMYK for its transparency, Core Graphics (Preview, Safari) puts the whole page in that
    /// space, and all its colors change.
    fn blended(&mut self, draws: &[Draw]) -> Result<(), PdfError> {
        if let Some(name) = self.form(draws, "")? {
            self.show(PdfPageObjectType::XObjectForm, draws);
            let _ = writeln!(self.out, "{name} Do");
        }
        Ok(())
    }

    /// Things that are transparent together, as if they were one.
    fn group(&mut self, draws: &[Draw], opacity: f32) -> Result<(), PdfError> {
        // The colors are mixed as on a screen, whatever the page declares for its own.
        const GROUP: &str = "/Group << /Type /Group /S /Transparency /CS /DeviceRGB /I true >>";
        let Some(name) = self.form(draws, GROUP)? else {
            return Ok(());
        };
        self.show(PdfPageObjectType::XObjectForm, draws);
        self.set_look(opacity, Blend::Normal)?;
        let _ = writeln!(self.out, "{name} Do Q");
        Ok(())
    }

    /// Writes things in a content of their own and gives its name. `None` when there is nothing.
    fn form(&mut self, draws: &[Draw], entries: &str) -> Result<Option<String>, PdfError> {
        let pdf = self.shared.pdf;
        let Some(bounds) = drawn_bounds(draws, self.shared.fonts) else {
            return Ok(None);
        };
        let mut inside = Canvas::new(self.shared, Resources::copy_of(pdf, None));
        inside.is_form = true;
        inside.draw(draws)?;
        let (content, resources, _) = inside.finish();

        // A little larger, or the softened edges would be cut.
        let bounds = bounds.grown(1.0);
        let sides = [bounds.left, bounds.top, bounds.right, bounds.bottom];
        let sides = sides.map(|side| decimal(side, 5)).join(" ");
        let entries =
            format!("/Type /XObject /Subtype /Form /BBox [{sides}] /Filter /FlateDecode {entries}");
        let form = stream(pdf, &entries, &deflate(content.as_bytes())?)?;
        form.get_dictionary()
            .set("/Resources", resources.dictionary());
        Ok(Some(self.resources.name("/XObject", form.as_object())))
    }

    /// One line of text. Each glyph goes where the layout put it, whatever the font says of the
    /// distance from the one before.
    fn line(
        &mut self,
        font: FontId,
        size: f64,
        glyphs: &[PlacedGlyph],
        text: &str,
        to_page: Matrix,
    ) -> Result<(), PdfError> {
        // An accent that has no text of its own, as its letter says it too: some readers would copy
        // its code. As a shape it looks the same, and only the letter is copied.
        let (accents, letters): (Vec<_>, Vec<_>) =
            glyphs.iter().partition(|glyph| glyph.text.is_empty());
        if let Some(first) = letters.first() {
            let entry = self.shared.font(font).entry();
            let name = self.resources.name("/Font", &entry);
            // The letters of a font go up.
            let start = matrix(to_page.after(1.0, -1.0, first.at));
            let _ = write!(self.out, "BT {name} {} Tf {start} Tm\n[", decimal(size, 6));

            // Where a reader is after each glyph, in thousandths of the size of the font.
            let mut reached = 0.0;
            let mut in_codes = false;
            for glyph in &letters {
                debug_assert_eq!(glyph.at.y, first.at.y);
                let wanted = (glyph.at.x - first.at.x) / size * 1000.0;
                let back = ((reached - wanted) * 100.0).round() / 100.0;
                if back.abs() >= 0.05 {
                    if in_codes {
                        self.out.push('>');
                    }
                    self.out.push_str(&decimal(back, 2));
                    in_codes = false;
                    reached -= back;
                }
                if !in_codes {
                    self.out.push('<');
                    in_codes = true;
                }
                let says = &text[glyph.text.clone()];
                let fonts = self.shared.fonts;
                let (code, width) = self.shared.font(font).code(fonts, glyph.glyph, says)?;
                let _ = write!(self.out, "{code:04X}");
                reached += width as f64;
            }
            self.out.push_str(">] TJ ET\n");
        }
        for accent in accents {
            let shape = self.shared.fonts.outline(font, accent.glyph);
            if !shape.is_empty() {
                let shape = shape.transformed(glyph_to_page(to_page, size, accent));
                self.path(&shape);
                self.shown.push(Shown {
                    kind: PdfPageObjectType::Path,
                    place: shape.bounds().map(|bounds| Around::new(bounds, 2.0)),
                });
                self.out.push_str("f\n");
            }
        }
        Ok(())
    }
}

/// The size of the largest letters, or the width of the widest line.
fn thickest(draws: &[Draw]) -> f64 {
    let sizes = draws.iter().map(|draw| match draw {
        Draw::Glyphs { size, .. } => *size,
        Draw::Stroke { width, .. } => *width,
        Draw::Group { draws, .. } => thickest(draws),
        Draw::Fill { .. } | Draw::Image { .. } => 0.0,
    });
    sizes.fold(0.0, f64::max)
}

/// A number as written in a PDF, which has no exponents.
pub fn decimal(value: f64, digits: usize) -> String {
    let mut text = format!("{value:.digits$}");
    if text.contains('.') {
        text.truncate(text.trim_end_matches('0').trim_end_matches('.').len());
    }
    if text == "-0" { "0".to_owned() } else { text }
}

pub fn matrix(m: Matrix) -> String {
    [m.a, m.b, m.c, m.d, m.e, m.f]
        .map(|value| decimal(value, 8))
        .join(" ")
}
