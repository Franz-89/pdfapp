//! The shapes of the letters of a font that is inside the document.

use std::cell::OnceCell;
use std::collections::HashMap;

use pdfapp_page::{Path, Point, Segment};
use qpdf::QPdfDictionary;
use read_fonts::model::charmap::Encoding;
use read_fonts::model::glyph::outline::{DrawMemory, DrawOptions, PathSink};
use read_fonts::model::{Font, Kind};
use read_fonts::ps::agl;
use read_fonts::types::GlyphId;

use super::program::file;
use super::standard::{Sign, encoding};
use crate::content::budget::Budget;

pub struct Shapes {
    font: Font,
    /// For the fonts whose glyphs have names.
    by_character: OnceCell<HashMap<char, GlyphId>>,
}

impl Shapes {
    pub fn of(descriptor: &QPdfDictionary) -> Option<Shapes> {
        Some(Shapes {
            font: Font::new(file(descriptor, &Budget::default())?, 0)?,
            by_character: OnceCell::new(),
        })
    }

    /// The glyph that readers draw for a code of one byte.
    pub fn of_code(&self, code: u8, sign: Option<&Sign>, is_symbolic: bool) -> Option<GlyphId> {
        if !matches!(self.font.kind(), Kind::Sfnt(..)) {
            return match sign? {
                Sign::Name(name) => self.font.glyph_by_name(name),
                Sign::Character(c) => self.by_character().get(c).copied(),
            };
        }
        let encodings: Vec<Encoding> = self.font.charmap().encodings().collect();
        let find = |ids: &[(u16, u16)], codes: &[u32]| {
            let tables = ids.iter().filter_map(|ids| {
                let mut same = encodings.iter();
                same.find(|one| one.sfnt_ids() == Some(*ids)).copied()
            });
            let mut pairs = tables.flat_map(|table| codes.iter().map(move |code| (table, *code)));
            pairs.find_map(|(table, code)| self.font.charmap().map_code(table, code))
        };
        const SYMBOL: (u16, u16) = (3, 0);
        const MAC: (u16, u16) = (1, 0);
        const UNICODE: [(u16, u16); 5] = [(3, 1), (3, 10), (0, 3), (0, 4), (0, 1)];
        let has_symbols = encodings.iter().any(|one| one.sfnt_ids() == Some(SYMBOL));
        if let Some(sign) = sign.filter(|_| !(is_symbolic && has_symbols)) {
            let (name, character) = match sign {
                Sign::Name(name) => (Some(name), agl::name_to_char(name)),
                Sign::Character(c) => (None, Some(*c)),
            };
            let found = character.and_then(|c| {
                let on_mac = || {
                    let mac = encoding("/MacRomanEncoding")?;
                    mac.iter()
                        .position(|sign| *sign == Some(Sign::Character(c)))
                };
                let unicode = find(&UNICODE, &[c.into()]);
                unicode.or_else(|| find(&[MAC], &[on_mac()? as u32]))
            });
            let by_name = || self.font.glyph_by_name(name?);
            if let Some(found) = found.or_else(by_name) {
                return Some(found);
            }
        }
        let codes = [code.into(), 0xf000 + u32::from(code)];
        find(&[SYMBOL, MAC], &codes).or_else(|| find(&UNICODE, &codes))
    }

    /// The glyph of a letter of a composite font. `mapped` is what the map of the font says.
    pub fn of_letter(&self, letter: u32, mapped: Option<u32>) -> Option<GlyphId> {
        if self.font.is_cid_keyed() {
            return self.font.glyph_by_cid(letter);
        }
        let glyph = mapped.unwrap_or(letter);
        (glyph != 0 && glyph < self.font.num_glyphs()).then(|| GlyphId::new(glyph))
    }

    /// Where the size of the font is 1, with y going down. Empty for a space.
    pub fn outline(&self, glyph: GlyphId) -> Option<Path> {
        let mut pen = Pen {
            path: Path::default(),
            last: Point::default(),
            scale: 1.0 / f64::from(self.font.units_per_em().max(1)),
        };
        let Some(shape) = self.font.outline_glyphs().get(glyph) else {
            return Some(pen.path);
        };
        let drawn = shape.draw(&DrawOptions::new(), DrawMemory::Scratch, &mut pen);
        drawn.is_ok().then_some(pen.path)
    }

    /// Where the size of the font is 1.
    pub fn width(&self, glyph: GlyphId) -> f64 {
        let width = self.font.glyph_metrics().h_advance(glyph);
        f64::from(width) / f64::from(self.font.units_per_em().max(1))
    }

    fn by_character(&self) -> &HashMap<char, GlyphId> {
        self.by_character.get_or_init(|| {
            let mut all = HashMap::new();
            for (glyph, name) in self.font.glyph_names() {
                if let Some(c) = agl::name_to_char(name.as_str()) {
                    all.entry(c).or_insert(glyph);
                }
            }
            all
        })
    }
}

/// Puts the units of the font, with y going up, in ours.
struct Pen {
    path: Path,
    last: Point,
    scale: f64,
}

impl Pen {
    fn at(&self, x: f32, y: f32) -> Point {
        Point::new(f64::from(x) * self.scale, -f64::from(y) * self.scale)
    }
}

impl PathSink for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.last = self.at(x, y);
        self.path.segments.push(Segment::Move(self.last));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.last = self.at(x, y);
        self.path.segments.push(Segment::Line(self.last));
    }

    /// The same curve with two controls, as our paths have only those.
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        let (from, control, to) = (self.last, self.at(cx, cy), self.at(x, y));
        let toward = |end: Point| end + (control - end) * (2.0 / 3.0);
        self.last = to;
        let curve = Segment::Curve(toward(from), toward(to), to);
        self.path.segments.push(curve);
    }

    fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        self.last = self.at(x, y);
        let curve = Segment::Curve(self.at(ax, ay), self.at(bx, by), self.last);
        self.path.segments.push(curve);
    }

    fn close(&mut self) {
        self.path.segments.push(Segment::Close);
    }
}
