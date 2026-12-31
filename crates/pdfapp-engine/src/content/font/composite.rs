//! Fonts whose codes are longer than a byte, for writings with thousands of letters.

use std::cell::{OnceCell, RefCell};
use std::collections::{BTreeMap, HashMap};

use hayro_cmap::{CMap, WritingMode};
use qpdf::{QPdfArray, QPdfDictionary, QPdfObjectLike, QPdfObjectType, QPdfStream};

use super::program::Program;
use super::{
    Code, Glyph, MOST_MAP, Vertical, characters_map, first_code, known_map, mapped, readable,
};
use crate::assemble::object::name;
use crate::content::bytes::{Budget, MOST, decoded};
use crate::document::{array, dict, number};

/// The letters of a font are at most these.
const LETTERS: usize = 1 << 16;

/// What reading a width costs, beside bytes that are only copied: a list can say again and again those
/// of all the letters.
const WIDTH: usize = 64;

/// Real maps have a few kinds of codes.
const MOST_KINDS: usize = 256;

pub struct Composite {
    pub descriptor: Option<QPdfDictionary>,
    pub is_vertical: bool,
    pub is_known: bool,
    codes: Codes,
    characters: Option<CMap>,
    widths: Vec<f32>,
    usual_width: f32,
    /// The letters with a vertical measure of their own.
    verticals: HashMap<u32, Vertical>,
    usual_vertical: (f64, f64),
    /// The glyph of each letter, two bytes each. `None` when they have the same numbers.
    glyph_map: Option<Vec<u8>>,
    /// The characters of the glyphs, from the program. Read only for a letter without them.
    of_glyphs: OnceCell<BTreeMap<u32, char>>,
    known: RefCell<HashMap<Code, Glyph>>,
    /// For what is read later.
    budget: Budget,
}

enum Codes {
    /// Two bytes, which are the number of the letter.
    Plain,
    Map(Box<CMap>),
}

impl Composite {
    /// `inner` is the one that `font` is made of.
    pub fn read(font: &QPdfDictionary, inner: &QPdfDictionary, budget: &Budget) -> Composite {
        let encoding = font.get("/Encoding");
        let encoding_name = encoding.as_ref().and_then(name);
        let mut is_vertical = encoding_name
            .as_ref()
            .is_some_and(|name| name.ends_with("-V"));
        let mut codes = None;
        match encoding_name.as_deref() {
            Some("/Identity-H" | "/Identity-V") => codes = Some(Codes::Plain),
            Some(_) => {}
            None => {
                if let Some(encoding) = encoding
                    && encoding.get_type() == QPdfObjectType::Stream
                {
                    let entries = QPdfStream::from(encoding.clone()).get_dictionary();
                    let map = decoded(encoding, MOST_MAP, budget);
                    let map = map.and_then(|map| CMap::parse(&map, known_map));
                    let mode = map.as_ref().and_then(|map| map.metadata().writing_mode);
                    is_vertical = match entries.get("/WMode").and_then(number) {
                        Some(mode) => mode == 1.0,
                        None => mode == Some(WritingMode::Vertical),
                    };
                    codes = map.map(|map| Codes::Map(Box::new(map)));
                }
            }
        }
        let usual_width = inner.get("/DW").and_then(number).unwrap_or(1000.0) as f32;
        let usual_vertical = inner
            .get("/DW2")
            .and_then(array)
            .and_then(|both| Some((both.get(0).and_then(number)?, both.get(1).and_then(number)?)));
        let widths = inner.get("/W").and_then(array);
        let verticals = inner.get("/W2").and_then(array).filter(|_| is_vertical);
        Composite {
            descriptor: inner.get("/FontDescriptor").and_then(dict),
            is_vertical,
            is_known: codes.is_some(),
            codes: codes.unwrap_or(Codes::Plain),
            characters: characters_map(font, budget),
            widths: widths.map_or(Vec::new(), |list| read_widths(&list, usual_width, budget)),
            usual_width,
            verticals: verticals.map_or(HashMap::new(), |list| read_verticals(&list, budget)),
            usual_vertical: usual_vertical.unwrap_or((880.0, -1000.0)),
            glyph_map: inner.get("/CIDToGIDMap").and_then(|map| {
                let mut map = decoded(map, MOST, budget)?;
                map.truncate(LETTERS * 2);
                map.shrink_to_fit();
                Some(map)
            }),
            budget: budget.clone(),
            of_glyphs: OnceCell::new(),
            known: RefCell::default(),
        }
    }

    pub fn code(&self, text: &[u8]) -> Code {
        let Codes::Map(map) = &self.codes else {
            return first_code(text, 2);
        };
        let kinds = || {
            let mut maps = std::iter::successors(Some(&**map), |map| map.base());
            let owner = maps.find(|map| !map.codespace_ranges().is_empty());
            let kinds = owner.map_or(&[][..], |map| map.codespace_ranges());
            kinds.iter().take(MOST_KINDS)
        };
        let lengths = 1..=text.len().min(4);
        let mut codes = lengths.map(|length| first_code(text, length));
        let is_one = |code: &Code| {
            kinds().any(|kind| {
                // Each byte must be between those of the two ends.
                let byte = |value: u32, index: u8| (value >> (8 * index)) & 0xff;
                kind.byte_len() == code.length
                    && (0..code.length).all(|index| {
                        let ends = byte(kind.low(), index)..=byte(kind.high(), index);
                        ends.contains(&byte(code.value, index))
                    })
            })
        };
        codes.find(is_one).unwrap_or_else(|| {
            let shortest = kinds().map(|kind| kind.byte_len()).min();
            first_code(text, shortest.unwrap_or(2).max(1).into())
        })
    }

    pub fn glyph(&self, code: Code) -> Glyph {
        if let Some(known) = self.known.borrow().get(&code) {
            return known.clone();
        }
        let (letter, _) = self.letter(code);
        let width = self.widths.get(letter as usize);
        let width = f64::from(*width.unwrap_or(&self.usual_width)) / 1000.0;
        let map = self.characters.as_ref();
        let characters = map.and_then(|map| mapped(map, code.value));
        let characters = characters.or_else(|| {
            // How many letters there are is a guess: what they say would be too.
            let c = self.is_known.then(|| self.character_of_glyph(letter))??;
            readable(&c.to_string())
        });
        let (height, advance) = self.usual_vertical;
        let vertical = self.is_vertical.then(|| {
            let own = self.verticals.get(&letter).copied();
            own.unwrap_or(Vertical {
                advance: advance / 1000.0,
                start: (width / 2.0, height / 1000.0),
            })
        });
        let glyph = Glyph {
            width,
            has_width: true,
            characters,
            vertical,
        };
        self.known.borrow_mut().insert(code, glyph.clone());
        glyph
    }

    /// The number of the letter of a code, and the glyph that the font gives it, if it says it.
    pub fn letter(&self, code: Code) -> (u32, Option<u32>) {
        let letter = match &self.codes {
            Codes::Plain => code.value,
            Codes::Map(map) => map.lookup_cid_code(code.value, code.length).unwrap_or(0),
        };
        (
            letter,
            self.glyph_map.as_ref().map(|map| mapped_glyph(map, letter)),
        )
    }

    /// The codes of two bytes of which the font says the characters.
    pub fn said(&self) -> impl Iterator<Item = Code> {
        let map = self.characters.as_ref().filter(|_| self.is_known);
        (0..map.map_or(0, |_| 1 << 16)).filter_map(move |value| {
            let code = Code { value, length: 2 };
            mapped(map?, value)?;
            let is_one = match &self.codes {
                Codes::Plain => true,
                Codes::Map(_) => self.code(&(value as u16).to_be_bytes()) == code,
            };
            is_one.then_some(code)
        })
    }

    fn character_of_glyph(&self, letter: u32) -> Option<char> {
        let glyph = match &self.glyph_map {
            Some(map) => mapped_glyph(map, letter),
            None => letter,
        };
        let of_glyphs = self.of_glyphs.get_or_init(|| {
            let program = self
                .descriptor
                .as_ref()
                .and_then(|one| Program::of(one, &self.budget));
            program.map_or(BTreeMap::new(), |program| program.characters())
        });
        (glyph != 0).then(|| of_glyphs.get(&glyph).copied())?
    }
}

/// 0 when the map does not go so far.
fn mapped_glyph(map: &[u8], letter: u32) -> u32 {
    let at = letter as usize * 2;
    let glyph = map.get(at..at + 2);
    glyph.map_or(0, |bytes| {
        u32::from(u16::from_be_bytes([bytes[0], bytes[1]]))
    })
}

/// Goes over a list of measures: `first [a b c]`, or `first last a`, with `N` numbers for each
/// letter.
fn read_list<const N: usize>(
    list: &QPdfArray,
    budget: &Budget,
    mut set: impl FnMut(usize, [f64; N]),
) {
    let at = |index| list.get(index).and_then(number);
    let mut index = 0;

    while let Some(first) = at(index) {
        let first = first.max(0.0) as usize;
        if let Some(own) = list.get(index + 1).and_then(array) {
            // Many fonts can have the same one.
            if !budget.spend(own.len() * WIDTH) {
                return;
            }
            let own: Vec<f64> = own.iter().map(|w| number(w).unwrap_or(0.0)).collect();
            for (letter, values) in (first..LETTERS).zip(own.as_chunks::<N>().0) {
                set(letter, *values);
            }
            index += 2;
            continue;
        }
        let Some(last) = at(index + 1) else { return };
        let mut values = [0.0; N];
        for (offset, value) in values.iter_mut().enumerate() {
            let Some(said) = at(index + 2 + offset) else {
                return;
            };
            *value = said;
        }
        let letters = first..(last.max(0.0) as usize).saturating_add(1).min(LETTERS);
        if !budget.spend((letters.len() + 1) * WIDTH) {
            return;
        }
        for letter in letters {
            set(letter, values);
        }
        index += 2 + N;
    }
}

fn read_widths(list: &QPdfArray, usual: f32, budget: &Budget) -> Vec<f32> {
    let mut widths = Vec::new();
    read_list(list, budget, |letter, [width]| {
        if widths.len() <= letter {
            widths.resize(letter + 1, usual);
        }
        widths[letter] = width as f32;
    });
    widths
}

fn read_verticals(list: &QPdfArray, budget: &Budget) -> HashMap<u32, Vertical> {
    let mut verticals = HashMap::new();
    read_list(list, budget, |letter, values| {
        let [advance, x, y] = values.map(|value| value / 1000.0);
        let start = (x, y);
        verticals.insert(letter as u32, Vertical { advance, start });
    });
    verticals
}
