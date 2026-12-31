//! The fonts of a document, as far as finding the letters needs: how a text is cut into codes, and
//! the width and the character of each.

mod composite;
mod program;
mod shapes;
mod simple;
mod standard;

use std::borrow::Cow;
use std::cell::OnceCell;
use std::rc::Rc;

use hayro_cmap::{BfString, CMap};
use pdfapp_page::Path;
use qpdf::{QPdfDictionary, QPdfObject, QPdfObjectLike};
use read_fonts::types::GlyphId;
use unicode_normalization::UnicodeNormalization;

use self::composite::Composite;
use self::program::FILES;
use self::shapes::Shapes;
use self::standard::Sign;
use super::budget::Budget;
use super::bytes::decoded;
use super::resources::numbers;
use crate::assemble::object::name;
use crate::document::{array, dict, number};
use crate::edits::ending::Reader;

/// What a font takes at least, once read: in bytes, and in objects looked at.
const FONT: usize = 32 << 10;
const FONT_OBJECTS: usize = 600;

/// The most characters that a code can stand for. The longest ligature of Arabic has eighteen.
const MOST_CHARACTERS: usize = 64;

/// The longest map of the codes of a font. That of all the letters there are is some hundred kilobytes.
const MOST_MAP: usize = 8 << 20;

/// The width that a document says of a letter is that of its shape, but for some rounding. When it is
/// not, the font was not made to show it.
const SAME_WIDTH: f64 = 0.015;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// One byte for each letter.
    Simple,
    /// The same, with the letters drawn by contents of their own.
    Drawn,
    /// The codes have any length, two bytes as a rule.
    Composite,
}

pub struct Font {
    /// Its dictionary. `None` for the one that takes the place of a missing one.
    pub entry: Option<QPdfObject>,
    /// Without its slash.
    pub name: String,
    pub kind: Kind,
    /// The letters go down instead of right.
    pub is_vertical: bool,
    /// The shapes of its letters are in the document.
    pub is_embedded: bool,
    /// When not, the font is missing, or its codes are in a way that is not read here: how many
    /// letters there are, and where, is only a guess.
    pub is_known: bool,
    /// Some of its letters are drawn with colors that the text does not choose.
    pub has_own_colors: bool,
    /// Those of its descriptor: serif, italic and so on.
    pub flags: i64,
    /// See [`Show::em`](super::Show::em).
    pub em: f64,
    glyphs: Glyphs,
    descriptor: Option<QPdfDictionary>,
    /// Read only for a line that is changed: it takes longer than all the rest.
    shapes: OnceCell<Option<Shapes>>,
    typeable: OnceCell<Vec<Code>>,
}

enum Glyphs {
    /// For each of the 256 codes, with what it stands for.
    Simple(Vec<Glyph>, Vec<Option<Sign>>),
    Composite(Box<Composite>),
}

/// What a code draws.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Glyph {
    /// 1 is the size of the text.
    pub width: f64,
    /// The document says its width. When not, readers do not agree on it.
    pub has_width: bool,
    /// More than one character for a ligature. `None` when the document does not say it.
    pub characters: Option<Rc<str>>,
    /// Only in a vertical font.
    pub vertical: Option<Vertical>,
}

/// 1 is the size of the text.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertical {
    /// Down when it is negative.
    pub advance: f64,
    /// From the origin of the horizontal letter to where the vertical one starts.
    pub start: (f64, f64),
}

/// The bytes that stand for a letter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Code {
    pub value: u32,
    /// In bytes, from 1 to 4.
    pub length: u8,
}

impl Code {
    pub fn bytes(self) -> Vec<u8> {
        self.value.to_be_bytes()[4 - usize::from(self.length)..].to_vec()
    }

    /// The one that the space between words is added to.
    pub fn is_space(self) -> bool {
        (self.value, self.length) == (32, 1)
    }
}

impl Font {
    pub fn read(font: &QPdfDictionary, budget: &Budget) -> Font {
        if !budget.keep(FONT) || !budget.objects(FONT_OBJECTS) {
            return Font::missing();
        }
        let kind = match font.get("/Subtype").and_then(|kind| name(&kind)).as_deref() {
            Some("/Type0") => Kind::Composite,
            Some("/Type3") => Kind::Drawn,
            _ => Kind::Simple,
        };
        let inner = (kind == Kind::Composite).then(|| {
            let inside = font.get("/DescendantFonts").and_then(array);
            inside.and_then(|fonts| fonts.get(0)).and_then(dict)
        });
        let composite = inner
            .flatten()
            .map(|inner| Composite::read(font, &inner, budget));
        let own = font.get("/FontDescriptor").and_then(dict);
        let descriptor = match &composite {
            Some(composite) => composite.descriptor.as_ref(),
            None => own.as_ref(),
        };
        let name = font.get("/BaseFont").and_then(|font| name(&font));
        let name = name.map_or(String::new(), |name| name[1..].to_owned());
        let has_file = |one: &QPdfDictionary| FILES.iter().any(|file| one.has(file));
        let flags = descriptor.and_then(|one| one.get("/Flags"));
        Font {
            entry: Some(font.as_object().clone()),
            is_vertical: composite.as_ref().is_some_and(|one| one.is_vertical),
            is_embedded: kind == Kind::Drawn || descriptor.is_some_and(has_file),
            is_known: match &composite {
                Some(composite) => composite.is_known,
                None => kind != Kind::Composite,
            },
            em: if kind == Kind::Drawn {
                em_of(font)
            } else {
                1.0
            },
            has_own_colors: kind == Kind::Drawn && has_own_colors(font, budget),
            flags: flags.and_then(number).unwrap_or(0.0) as i64,
            // The same object, as a dictionary cannot be cloned.
            descriptor: descriptor.map(|one| one.as_object().clone().into()),
            shapes: OnceCell::new(),
            typeable: OnceCell::new(),
            glyphs: match composite {
                Some(composite) => Glyphs::Composite(Box::new(composite)),
                None => {
                    let (glyphs, signs) = simple::glyphs(font, &name, kind, descriptor, budget);
                    Glyphs::Simple(glyphs, signs)
                }
            },
            kind,
            name,
        }
    }

    /// What readers use when a text has no font: Helvetica.
    pub fn missing() -> Font {
        Font {
            entry: None,
            name: String::new(),
            kind: Kind::Simple,
            is_vertical: false,
            is_embedded: false,
            is_known: false,
            em: 1.0,
            has_own_colors: false,
            flags: 0,
            descriptor: None,
            shapes: OnceCell::new(),
            typeable: OnceCell::new(),
            glyphs: Glyphs::Simple(simple::helvetica(), Vec::new()),
        }
    }

    /// The first code of a text that is not empty.
    pub fn code(&self, text: &[u8]) -> Code {
        match &self.glyphs {
            Glyphs::Simple(..) => first_code(text, 1),
            Glyphs::Composite(font) => font.code(text),
        }
    }

    pub fn glyph(&self, code: Code) -> Glyph {
        match &self.glyphs {
            Glyphs::Simple(glyphs, _) => glyphs[code.value as usize & 0xff].clone(),
            Glyphs::Composite(font) => font.glyph(code),
        }
    }
}

/// How tall the letters are, where the size is 1, in a font drawn by contents.
fn em_of(font: &QPdfDictionary) -> f64 {
    let up = numbers::<6>(font, "/FontMatrix").map_or(0.001, |matrix| matrix[3].abs());
    // As in the fonts of files, nearly always.
    if (0.0005..=0.002).contains(&up) {
        return 1.0;
    }
    let sides = numbers::<4>(font, "/FontBBox").unwrap_or_default();
    let tall = (sides[3] - sides[1]).abs() * up;
    if tall > 0.0 {
        return tall;
    }
    // Its box can be all zeros. Letters are about half as wide as they are tall.
    let widths = font.get("/Widths").and_then(array);
    // As many as the codes, whatever the list has.
    let widths = widths
        .iter()
        .flat_map(|all| all.iter().take(256))
        .filter_map(number);
    let widest = widths.fold(0.0, |widest: f64, width| widest.max(width.abs()));
    if widest > 0.0 { widest * up * 1.5 } else { 1.0 }
}

/// Whether a letter drawn by a content says that it has colors, and sets some.
fn has_own_colors(font: &QPdfDictionary, budget: &Budget) -> bool {
    /// As many as the codes.
    const MOST: usize = 256;
    /// A letter, not a picture.
    const LONGEST: usize = 1 << 20;
    let Some(drawings) = font.get("/CharProcs").and_then(dict) else {
        return false;
    };
    let names = drawings.keys();
    if !budget.objects(names.len()) {
        return false;
    }
    names.iter().take(MOST).any(|name| {
        let drawing = drawings.get(name);
        let drawing = drawing.and_then(|one| decoded(one, LONGEST, budget));
        let drawing = drawing.unwrap_or_default();
        let mut reader = Reader::within(&drawing, drawing.len());
        let mut operators = std::iter::from_fn(|| Some(reader.operator()?.1));
        operators.next() == Some(b"d0")
            && operators.any(|one| {
                let colors: [&[u8]; 15] = [
                    b"g", b"G", b"rg", b"RG", b"k", b"K", b"cs", b"CS", b"sc", b"SC", b"scn",
                    b"SCN", b"sh", b"Do", b"BI",
                ];
                colors.contains(&one)
            })
    })
}

impl Font {
    /// The shape of a letter, where the size of the font is 1 and with y going down. Empty for a
    /// space, `None` when the document does not have it.
    pub fn outline(&self, code: Code) -> Option<Path> {
        let shapes = self.shapes()?;
        shapes.outline(self.shape(shapes, code)?)
    }

    /// The codes that the font can surely draw, with characters and a width that the document says,
    /// whether or not it uses them.
    pub fn typeable(&self) -> &[Code] {
        self.typeable.get_or_init(|| self.find_typeable())
    }

    fn find_typeable(&self) -> Vec<Code> {
        let codes: Vec<Code> = match &self.glyphs {
            Glyphs::Simple(..) => (0..256).map(|value| Code { value, length: 1 }).collect(),
            Glyphs::Composite(font) if self.is_embedded => font.said().collect(),
            Glyphs::Composite(_) => Vec::new(),
        };
        let can_draw = |code: &Code| {
            let glyph = self.glyph(*code);
            let Some(characters) = glyph.characters.filter(|_| glyph.has_width) else {
                return false;
            };
            match self.kind {
                Kind::Drawn => self.has_drawing(*code),
                // Readers take one of theirs, with all the usual letters.
                _ if !self.is_embedded => glyph.width > 0.0,
                _ => self.shapes().is_some_and(|shapes| {
                    let Some(shape) = self.shape(shapes, *code) else {
                        return false;
                    };
                    let is_blank = characters.trim().is_empty();
                    let is_drawn = || shapes.outline(shape).is_some_and(|one| !one.is_empty());
                    (shapes.width(shape) - glyph.width).abs() < SAME_WIDTH
                        && (is_blank || is_drawn())
                }),
            }
        };
        let mut codes: Vec<Code> = codes.into_iter().filter(can_draw).collect();
        // A tab says a space too: it is not the one to type.
        codes.sort_by_key(|code| {
            let says = self.glyph(*code).characters;
            says.as_deref() == Some(" ") && !code.is_space()
        });
        codes
    }

    fn shapes(&self) -> Option<&Shapes> {
        let read = || self.descriptor.as_ref().and_then(Shapes::of);
        self.shapes.get_or_init(read).as_ref()
    }

    fn shape(&self, shapes: &Shapes, code: Code) -> Option<GlyphId> {
        const SYMBOLIC: i64 = 1 << 2;
        match &self.glyphs {
            Glyphs::Simple(_, signs) => {
                let sign = signs.get(code.value as usize)?.as_ref();
                shapes.of_code(code.value as u8, sign, self.flags & SYMBOLIC != 0)
            }
            Glyphs::Composite(font) => {
                let (letter, glyph) = font.letter(code);
                shapes.of_letter(letter, glyph)
            }
        }
    }

    /// For a font whose letters are contents.
    fn has_drawing(&self, code: Code) -> bool {
        let Glyphs::Simple(_, signs) = &self.glyphs else {
            return false;
        };
        let Some(Some(Sign::Name(name))) = signs.get(code.value as usize) else {
            return false;
        };
        let drawings = self.entry.clone().and_then(dict);
        let drawings = drawings
            .and_then(|font| font.get("/CharProcs"))
            .and_then(dict);
        drawings.is_some_and(|all| !name.contains('\0') && all.has(&format!("/{name}")))
    }
}

fn first_code(text: &[u8], length: usize) -> Code {
    let bytes = &text[..text.len().min(length)];
    Code {
        value: bytes
            .iter()
            .fold(0, |all, &byte| all << 8 | u32::from(byte)),
        length: bytes.len() as u8,
    }
}

/// The map from the codes of a font to characters.
fn characters_map(font: &QPdfDictionary, budget: &Budget) -> Option<CMap> {
    let map = decoded(font.get("/ToUnicode")?, MOST_MAP, budget)?;
    if !can_parse(&map, budget) {
        return None;
    }
    // A map that is not known has nothing to say: this one still does.
    CMap::parse(&map, |name| known_map(name).or(Some(b"")))
}

/// A map takes some times its bytes, in memory and in time.
fn can_parse(map: &[u8], budget: &Budget) -> bool {
    budget.work(map.len() * 8) && budget.keep(map.len() * 8)
}

/// The characters of a code in such a map, if they say something.
fn mapped(map: &CMap, code: u32) -> Option<Rc<str>> {
    let text: String = match map.lookup_bf_string(code)? {
        BfString::Char(one) => one.into(),
        BfString::String(all) => all,
    };
    let says_nothing = |c: char| c == '\0' || c == char::REPLACEMENT_CHARACTER;
    let is_short = text.chars().nth(MOST_CHARACTERS).is_none();
    (is_short && !text.contains(says_nothing)).then(|| readable(&text))?
}

/// A space for each tab and for what ends a line: a line has none, and nobody could write in it.
pub fn on_one_line(text: &str) -> Cow<'_, str> {
    let is_break = |c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}');
    if text.contains(is_break) {
        text.replace(is_break, " ").into()
    } else {
        text.into()
    }
}

/// As a person would type them: the signs for joined letters, and for the shapes that an Arabic
/// letter takes in a word, become the letters. `None` for no character.
fn readable(text: &str) -> Option<Rc<str>> {
    let text = &*on_one_line(text);
    let is_shape = |c: char| matches!(c, '\u{fb00}'..='\u{fdff}' | '\u{fe70}'..='\u{fefc}');
    if text.is_empty() || !text.contains(is_shape) {
        return (!text.is_empty()).then(|| text.into());
    }
    let mut letters = String::new();
    for c in text.chars() {
        if is_shape(c) {
            // A sign over a letter is written over a space, when it is alone.
            letters.extend(c.nfkc().filter(|&letter| letter != ' '));
        } else {
            letters.push(c);
        }
    }
    Some(letters.into())
}

/// The maps that another one can start from. The others are large tables, for the fonts of Chinese,
/// Japanese and Korean that are not in the document.
fn known_map(name: hayro_cmap::CMapName<'_>) -> Option<&'static [u8]> {
    const TWO_BYTES: &[u8] = b"1 begincodespacerange <0000> <ffff> endcodespacerange \
                               1 begincidrange <0000> <ffff> 0 endcidrange";
    matches!(name.to_bytes(), b"Identity-H" | b"Identity-V").then_some(TWO_BYTES)
}
