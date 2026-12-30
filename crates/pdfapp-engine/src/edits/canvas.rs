//! What is drawn, as the operators of the content of a page.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;

use pdfapp_core::PdfError;
use pdfapp_page::{
    Blend, Cap, Color, Draw, FontId, Fonts, ImageRef, Join, Matrix, Paint, Path, PlacedGlyph,
    Point, Segment, drawn_bounds, glyph_to_page,
};
use qpdf::{QPdf, QPdfDictionary, QPdfObject, QPdfObjectLike};

use super::font::UsedFont;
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

    /// Puts the fonts in the document, once all the pages are written.
    pub fn finish(&mut self) -> Result<(), PdfError> {
        let mut fonts: Vec<_> = self.used_fonts.drain().collect();
        // Always in the same order, so that the same edits give the same file.
        fonts.sort_by_key(|(id, _)| id.postscript_name());
        fonts
            .into_iter()
            .try_for_each(|(_, font)| font.finish(self.pdf))
    }

    fn needs(&mut self, version: &'static str) {
        self.version = self.version.max(version);
    }

    fn font(&mut self, id: FontId) -> &mut UsedFont {
        let pdf = self.pdf;
        self.used_fonts
            .entry(id)
            .or_insert_with(|| UsedFont::new(pdf, id))
    }

    fn image(&mut self, image: ImageRef) -> Result<Embedded, PdfError> {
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
    fn look(&mut self, opacity: f32, blend: Blend) -> Result<QPdfObject, PdfError> {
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
}

impl Resources {
    /// Those of a page, which other pages may use too: nothing is written in them, but in copies of
    /// the parts that change.
    pub fn copy_of(pdf: &QPdf, resources: Option<QPdfDictionary>) -> Resources {
        Resources {
            all: resources.map_or_else(|| pdf.new_dictionary(), |all| own(&all)),
            parts: HashMap::new(),
            names: HashMap::new(),
        }
    }

    pub fn dictionary(&self) -> &QPdfDictionary {
        &self.all
    }

    /// The name of an object, which is given one if needed.
    fn name(&mut self, part: &'static str, object: &QPdfObject) -> String {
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
        let mut free = (1..).map(|n| format!("/Added{n}"));
        let name = free
            .find(|name| !part.has(name))
            .expect("numbers do not end");
        part.set(&name, object);
        if let Some(id) = id(object) {
            self.names.insert(id, name.clone());
        }
        name
    }
}

/// A copy that can be changed. A dictionary with names that cannot be read as they are is not
/// copied, as they would be lost: one more name in it changes nothing for the others that use it.
fn own(dictionary: &QPdfDictionary) -> QPdfDictionary {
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
}

impl<'a, 'b> Canvas<'a, 'b> {
    pub fn new(shared: &'a mut Shared<'b>, resources: Resources) -> Canvas<'a, 'b> {
        Canvas {
            shared,
            resources,
            out: String::new(),
        }
    }

    pub fn finish(self) -> (String, Resources) {
        (self.out, self.resources)
    }

    /// The things of a list, each over the one before. Every one sets all that it depends on.
    pub fn draw(&mut self, draws: &[Draw]) -> Result<(), PdfError> {
        for draw in draws {
            match draw {
                Draw::Fill { path, paint } => self.with_look(paint, |canvas| {
                    canvas.color(paint.color, "rg");
                    canvas.path(path);
                    canvas.out.push_str("f\n");
                    Ok(())
                }),
                Draw::Stroke {
                    path,
                    paint,
                    width,
                    cap,
                    join,
                } => self.with_look(paint, |canvas| {
                    canvas.color(paint.color, "RG");
                    let cap = match cap {
                        Cap::Butt => 0,
                        Cap::Round => 1,
                    };
                    let join = match join {
                        Join::Miter => 0,
                        Join::Round => 1,
                    };
                    let width = decimal(*width, 6);
                    let _ = writeln!(canvas.out, "{width} w {cap} J {join} j");
                    canvas.path(path);
                    canvas.out.push_str("S\n");
                    Ok(())
                }),
                Draw::Glyphs {
                    font,
                    size,
                    glyphs,
                    text,
                    to_page,
                    paint,
                } => self.with_look(paint, |canvas| {
                    canvas.color(paint.color, "rg");
                    canvas.line(*font, *size, glyphs, text, *to_page)
                }),
                Draw::Image {
                    image,
                    to_page,
                    opacity,
                } => self.image(*image, *to_page, *opacity),
                Draw::Group { draws, opacity } => self.group(draws, *opacity),
            }?;
        }
        Ok(())
    }

    fn with_look(
        &mut self,
        paint: &Paint,
        write: impl FnOnce(&mut Self) -> Result<(), PdfError>,
    ) -> Result<(), PdfError> {
        if paint.opacity == 1.0 && paint.blend == Blend::Normal {
            return write(self);
        }
        self.set_look(paint.opacity, paint.blend)?;
        write(self)?;
        self.out.push_str("Q\n");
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

    /// Things that are transparent together, as if they were one.
    fn group(&mut self, draws: &[Draw], opacity: f32) -> Result<(), PdfError> {
        let pdf = self.shared.pdf;
        let Some(bounds) = drawn_bounds(draws, self.shared.fonts) else {
            return Ok(());
        };
        let mut inside = Canvas::new(self.shared, Resources::copy_of(pdf, None));
        inside.draw(draws)?;
        let (content, resources) = inside.finish();

        // A little larger, or the softened edges would be cut.
        let bounds = bounds.grown(1.0);
        let sides = [bounds.left, bounds.top, bounds.right, bounds.bottom];
        let sides = sides.map(|side| decimal(side, 5)).join(" ");
        let entries = format!(
            "/Type /XObject /Subtype /Form /BBox [{sides}] /Filter /FlateDecode \
             /Group << /Type /Group /S /Transparency /I true >>"
        );
        let form = stream(pdf, &entries, &deflate(content.as_bytes())?)?;
        form.get_dictionary()
            .set("/Resources", resources.dictionary());

        self.set_look(opacity, Blend::Normal)?;
        let name = self.resources.name("/XObject", form.as_object());
        let _ = writeln!(self.out, "{name} Do Q");
        Ok(())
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
            let entry = self.shared.font(font).entry.as_object().clone();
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
                self.path(&shape.transformed(glyph_to_page(to_page, size, accent)));
                self.out.push_str("f\n");
            }
        }
        Ok(())
    }
}

/// A number as written in a PDF, which has no exponents.
fn decimal(value: f64, digits: usize) -> String {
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
