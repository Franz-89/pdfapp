//! The included fonts: Liberation Sans, Serif and Mono, in four styles each.

use std::sync::OnceLock;

use harfrust::font::glyph::outline::{DrawMemory, DrawOptions, PathSink};
use harfrust::{Direction, Font, GlyphId, Script, ShapePlan};
use serde::{Deserialize, Serialize};

use crate::geometry::{Path, Point, Segment};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Family {
    /// As wide as Arial.
    #[default]
    Sans,
    /// As wide as Times New Roman.
    Serif,
    /// As wide as Courier New.
    Mono,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct FontId {
    pub family: Family,
    pub bold: bool,
    pub italic: bool,
}

macro_rules! font {
    ($name:literal) => {
        (
            $name,
            include_bytes!(concat!("../fonts/", $name, ".ttf")).as_slice(),
        )
    };
}

/// The names inside the files, and the files. In the order of [`FontId::index`].
static FILES: [(&str, &[u8]); 12] = [
    font!("LiberationSans-Regular"),
    font!("LiberationSans-Bold"),
    font!("LiberationSans-Italic"),
    font!("LiberationSans-BoldItalic"),
    font!("LiberationSerif-Regular"),
    font!("LiberationSerif-Bold"),
    font!("LiberationSerif-Italic"),
    font!("LiberationSerif-BoldItalic"),
    font!("LiberationMono-Regular"),
    font!("LiberationMono-Bold"),
    font!("LiberationMono-Italic"),
    font!("LiberationMono-BoldItalic"),
];

impl FontId {
    pub const ALL: [FontId; 12] = {
        let mut all = [FontId {
            family: Family::Sans,
            bold: false,
            italic: false,
        }; 12];
        let mut i = 0;
        while i < 12 {
            all[i] = FontId {
                family: match i / 4 {
                    0 => Family::Sans,
                    1 => Family::Serif,
                    _ => Family::Mono,
                },
                bold: i % 2 == 1,
                italic: i % 4 >= 2,
            };
            i += 1;
        }
        all
    };

    fn index(self) -> usize {
        self.family as usize * 4 + usize::from(self.italic) * 2 + usize::from(self.bold)
    }

    /// The name a PDF gives to the font, such as `LiberationSans-Bold`.
    pub fn postscript_name(self) -> &'static str {
        FILES[self.index()].0
    }

    /// The TrueType file, to take from it the letters that go in a PDF.
    pub fn file(self) -> &'static [u8] {
        FILES[self.index()].1
    }
}

/// The fonts, each read when it is first used. Making one costs nothing: the files are a part of
/// the program that the system brings into memory only where it is read. One is enough for a
/// program, and every thread can use it.
pub struct Fonts {
    faces: [OnceLock<Face>; 12],
}

impl Default for Fonts {
    fn default() -> Fonts {
        Fonts::new()
    }
}

/// How far the lines of a font go from the baseline, where the size of the font is 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct LineMetrics {
    pub ascent: f64,
    pub descent: f64,
    /// From a baseline to the next.
    pub advance: f64,
}

pub(crate) struct Face {
    pub font: Font,
    pub units_per_em: f64,
    pub line: LineMetrics,
    /// The glyph of the space, and how wide it is where the size is 1.
    pub space: (u16, f64),
    /// What the shaping prepares for each script: it takes longer than shaping a short text.
    plans: [OnceLock<ShapePlan>; SCRIPTS.len()],
    outlines: Box<[OnceLock<Path>]>,
}

/// The scripts of the fonts. The Hebrew letters some have are left out: see [`crate::text`].
pub(crate) const SCRIPTS: [Script; 3] = [Script::LATIN, Script::GREEK, Script::CYRILLIC];

impl Face {
    fn read(file: &'static [u8]) -> Face {
        let font = Font::new(file, 0).expect("the included fonts are not broken");
        let metrics = font.metrics();
        let units_per_em = f64::from(metrics.units_per_em);
        let line = metrics.hhea_line.unwrap_or_default();
        let ascent = line.ascender.to_f64() / units_per_em;
        let descent = -line.descender.to_f64() / units_per_em;
        let gap = line.line_gap.to_f64() / units_per_em;
        let space = font.charmap().map_unicode(' ').unwrap_or_default();
        let space_width = f64::from(font.glyph_metrics().h_advance(space)) / units_per_em;
        let glyphs = font.num_glyphs() as usize;
        Face {
            units_per_em,
            line: LineMetrics {
                ascent,
                descent,
                advance: ascent + descent + gap,
            },
            space: (space.to_u32() as u16, space_width),
            plans: Default::default(),
            outlines: (0..glyphs).map(|_| OnceLock::new()).collect(),
            font,
        }
    }

    pub fn plan(&self, script: usize) -> &ShapePlan {
        self.plans[script].get_or_init(|| {
            ShapePlan::new(
                &self.font,
                Direction::LeftToRight,
                Some(SCRIPTS[script]),
                None,
                &[],
            )
        })
    }
}

impl Fonts {
    pub const fn new() -> Fonts {
        Fonts {
            faces: [const { OnceLock::new() }; 12],
        }
    }

    pub(crate) fn face(&self, font: FontId) -> &Face {
        self.faces[font.index()].get_or_init(|| Face::read(font.file()))
    }

    /// The shape of a glyph where the size of the font is 1, with the origin on the baseline and y
    /// going down. Empty for a space, and for a glyph the font does not have. It stays the same
    /// for as long as the fonts exist, so an app can keep its own form of it by font and glyph.
    pub fn outline(&self, font: FontId, glyph: u16) -> &Path {
        static NOTHING: Path = Path {
            segments: Vec::new(),
        };
        let face = self.face(font);
        let Some(outline) = face.outlines.get(usize::from(glyph)) else {
            return &NOTHING;
        };
        outline.get_or_init(|| {
            let mut pen = Pen {
                path: Path::default(),
                last: Point::default(),
                scale: 1.0 / face.units_per_em,
            };
            if let Some(shape) = face.font.outline_glyphs().get(GlyphId::new(glyph.into())) {
                let drawn = shape.draw(&DrawOptions::new(), DrawMemory::Scratch, &mut pen);
                debug_assert!(drawn.is_ok(), "{font:?} {glyph}");
            }
            pen.path
        })
    }

    pub(crate) fn space(&self, font: FontId) -> u16 {
        self.face(font).space.0
    }

    /// How far a glyph moves what follows, before kerning, where the size of the font is 1.
    pub fn advance(&self, font: FontId, glyph: u16) -> f64 {
        let face = self.face(font);
        let advance = face
            .font
            .glyph_metrics()
            .h_advance(GlyphId::new(glyph.into()));
        f64::from(advance) / face.units_per_em
    }
}

/// Puts the font units, with y going up, in our measures.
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

    /// PDF and cairo have only cubic curves: this is the same curve as one of those.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_font_can_be_read_and_has_the_style_it_is_asked_for() {
        let fonts = Fonts::new();
        for (i, id) in FontId::ALL.into_iter().enumerate() {
            assert_eq!(id.index(), i);
            let name = id.postscript_name();
            assert_eq!(name.contains("Bold"), id.bold, "{name}");
            assert_eq!(name.contains("Italic"), id.italic, "{name}");
            assert!(name.contains(&format!("{:?}", id.family)), "{name}");
            let face = fonts.face(id);
            assert_eq!(face.units_per_em, 2048.0);
            let style = face.font.default_attributes();
            assert_eq!(style.weight.value() > 600.0, id.bold, "{name}");
        }
    }

    #[test]
    fn the_files_are_those_of_the_release() {
        use sha2::{Digest, Sha256};
        let list = include_str!("../fonts/README.md");
        for id in FontId::ALL {
            let sum: String = Sha256::digest(id.file())
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            let line = format!("{sum}  {}.ttf", id.postscript_name());
            assert!(list.lines().any(|other| other == line), "{line}");
        }
    }

    #[test]
    fn every_glyph_of_every_font_can_be_drawn() {
        let fonts = Fonts::new();
        for id in FontId::ALL {
            let glyphs = fonts.face(id).font.num_glyphs();
            for glyph in 0..glyphs as u16 {
                if let Some(bounds) = fonts.outline(id, glyph).bounds() {
                    // The largest box in the files is 1.4 wide and 1.1 high.
                    assert!(Rect::new(-1.0, -1.5, 2.0, 1.0).contains_all(bounds));
                }
            }
            assert!(fonts.outline(id, u16::MAX).is_empty());
        }
    }

    use crate::geometry::Rect;

    impl Rect {
        fn contains_all(self, other: Rect) -> bool {
            self.and(other) == self
        }
    }
}
