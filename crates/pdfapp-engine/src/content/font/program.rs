//! What the font inside a document says, for the fonts whose dictionary does not say it.

use std::collections::{BTreeMap, HashMap};

use qpdf::QPdfDictionary;
use read_fonts::ps::agl;
use read_fonts::ps::cff::CffFontRef;
use read_fonts::ps::type1::Type1Font;
use read_fonts::tables::cmap::{CmapIterLimits, CmapSubtable, PlatformId};
use read_fonts::types::{GlyphId, Tag};
use read_fonts::{FontRef, TableProvider};

use crate::content::budget::Budget;
use crate::content::bytes::{MOST, decoded};

/// Where a descriptor has the file of its font.
pub const FILES: [&str; 3] = ["/FontFile2", "/FontFile", "/FontFile3"];

pub enum Program {
    TrueType(Vec<u8>),
    /// From a file of its own, or from an OpenType one.
    Cff(Vec<u8>),
    Type1(Box<Type1Font>),
}

/// The file of a font, whatever its format.
pub fn file(descriptor: &QPdfDictionary, budget: &Budget) -> Option<Vec<u8>> {
    let mut files = FILES.iter().filter_map(|key| descriptor.get(key));
    decoded(files.next()?, MOST, budget)
}

impl Program {
    pub fn of(descriptor: &QPdfDictionary, budget: &Budget) -> Option<Program> {
        let decoded = |file| decoded(file, MOST, budget);
        if let Some(file) = descriptor.get("/FontFile2") {
            return decoded(file).map(Program::TrueType);
        }
        if let Some(file) = descriptor.get("/FontFile") {
            let font = Type1Font::new(&decoded(file)?).ok()?;
            return Some(Program::Type1(Box::new(font)));
        }
        let data = decoded(descriptor.get("/FontFile3")?)?;
        let Ok(font) = FontRef::new(&data) else {
            return Some(Program::Cff(data));
        };
        match font.table_data(Tag::new(b"CFF ")) {
            Some(table) => Some(Program::Cff(table.as_bytes().to_vec())),
            None => Some(Program::TrueType(data)),
        }
    }

    /// The names of the letters of each code, when the program says them.
    pub fn encoding(&self) -> Option<Vec<Option<String>>> {
        let codes = 0..=255u8;
        match self {
            Program::TrueType(_) => None,
            Program::Type1(font) => {
                let encoding = font.encoding()?;
                let names = codes.map(|code| encoding.glyph_name(code).map(str::to_owned));
                Some(names.map(known).collect())
            }
            Program::Cff(data) => {
                let font = CffFontRef::new_cff(data, 0, None).ok()?;
                let encoding = font.encoding()?;
                let charset = font.charset()?;
                let name = |code| {
                    if let Some(standard) = encoding.predefined() {
                        return Some(standard.name(code).to_owned());
                    }
                    let id = charset.string_id(encoding.map(code)?)?;
                    String::from_utf8(font.string(id)?.to_vec()).ok()
                };
                Some(codes.map(|code| known(name(code))).collect())
            }
        }
    }

    /// The characters of the glyphs of a TrueType font.
    ///
    /// In order: two glyphs can have the same character, and a page is always read in one way.
    pub fn characters(&self) -> BTreeMap<u32, char> {
        let mut characters = BTreeMap::new();
        let Program::TrueType(data) = self else {
            return characters;
        };
        for (platform, encoding, table) in tables(data) {
            let is_unicode = matches!(
                (platform, encoding),
                (PlatformId::Unicode, _) | (PlatformId::Windows, 1 | 10)
            );
            if !is_unicode {
                continue;
            }
            let limits = CmapIterLimits {
                max_char: char::MAX.into(),
                glyph_count: u16::MAX.into(),
            };
            for (code, glyph) in table.iter_with_limits(limits) {
                if let Some(c) = char::from_u32(code) {
                    characters.entry(glyph.to_u32()).or_insert(c);
                }
            }
        }
        characters
    }

    /// The glyph that a reader draws for a code of a TrueType font without an encoding.
    pub fn glyph_of_code(&self, code: u8) -> Option<u32> {
        let Program::TrueType(data) = self else {
            return None;
        };
        tables(data).find_map(|(platform, encoding, table)| {
            let codes = match (platform, encoding) {
                (PlatformId::Windows, 0) => [0xf000 + u32::from(code), code.into()],
                (PlatformId::Macintosh, 0) => [code.into(), code.into()],
                _ => return None,
            };
            let mut glyphs = codes
                .into_iter()
                .filter_map(|code| table.map_codepoint(code));
            glyphs.find_map(|glyph| (glyph.to_u32() != 0).then_some(glyph.to_u32()))
        })
    }

    /// How wide some letters are, 1 being the size. By their name, or by their character.
    pub fn widths(&self) -> Widths {
        let mut widths = Widths::default();
        match self {
            Program::TrueType(data) => {
                let Ok(font) = FontRef::new(data) else {
                    return widths;
                };
                let (Ok(head), Ok(metrics)) = (font.head(), font.hmtx()) else {
                    return widths;
                };
                let em = f64::from(head.units_per_em().max(1));
                for (glyph, character) in self.characters() {
                    let width = metrics.advance(GlyphId::new(glyph));
                    let width = width.map(|width| f64::from(width) / em);
                    widths.by_character.extend(width.map(|w| (character, w)));
                }
            }
            Program::Type1(font) => {
                let em = f64::from(font.upem().max(1));
                for (glyph, name) in font.glyph_names() {
                    if let Ok(Some(width)) = font.evaluate_width(glyph) {
                        widths.add(name, width.to_f64() / em);
                    }
                }
            }
            Program::Cff(data) => {
                let Ok(font) = CffFontRef::new_cff(data, 0, None) else {
                    return widths;
                };
                let (Some(charset), Ok(part)) = (font.charset(), font.subfont(0, &[])) else {
                    return widths;
                };
                let em = f64::from(font.upem().max(1));
                for (glyph, id) in charset.iter() {
                    let name = font
                        .string(id)
                        .and_then(|name| std::str::from_utf8(name).ok());
                    if let (Some(name), Ok(Some(width))) =
                        (name, font.evaluate_width(&part, glyph, &[]))
                    {
                        widths.add(name, width.to_f64() / em);
                    }
                }
            }
        }
        widths
    }
}

#[derive(Default)]
pub struct Widths {
    pub by_name: HashMap<String, f64>,
    pub by_character: HashMap<char, f64>,
}

impl Widths {
    fn add(&mut self, name: &str, width: f64) {
        if let Some(character) = agl::name_to_char(name) {
            self.by_character.insert(character, width);
        }
        self.by_name.insert(name.to_owned(), width);
    }
}

fn known(name: Option<String>) -> Option<String> {
    name.filter(|name| !name.is_empty() && name != ".notdef")
}

fn tables(data: &[u8]) -> impl Iterator<Item = (PlatformId, u16, CmapSubtable<'_>)> {
    let map = FontRef::new(data).and_then(|font| font.cmap()).ok();
    map.into_iter().flat_map(|map| {
        let records = map.encoding_records().iter();
        records.filter_map(move |record| {
            let table = record.subtable(map.offset_data()).ok()?;
            Some((record.platform_id(), record.encoding_id(), table))
        })
    })
}
