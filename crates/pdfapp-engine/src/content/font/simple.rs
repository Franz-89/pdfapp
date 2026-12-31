//! Fonts with one byte for each letter.

use std::rc::Rc;

use qpdf::{QPdfDictionary, QPdfObjectLike, QPdfObjectType};
use read_fonts::ps::agl;

use super::program::{Program, Widths};
use super::standard::{Sign, Standard, encoding};
use super::{Glyph, Kind, characters_map, mapped, readable};
use crate::assemble::object::name;
use crate::content::budget::Budget;
use crate::content::resources::numbers;
use crate::document::{array, dict, number};

const SYMBOLIC: i64 = 1 << 2;

/// The program inside the font, read only when the dictionary does not say enough: that is slow.
struct Lazy<'a> {
    descriptor: Option<&'a QPdfDictionary>,
    budget: &'a Budget,
    program: Option<Option<Program>>,
}

impl Lazy<'_> {
    fn get(&mut self) -> Option<&Program> {
        let read = || Program::of(self.descriptor?, self.budget);
        self.program.get_or_insert_with(read).as_ref()
    }
}

/// What each of the 256 codes draws, and what it stands for. `font_name` is without its slash.
pub fn glyphs(
    font: &QPdfDictionary,
    font_name: &str,
    kind: Kind,
    descriptor: Option<&QPdfDictionary>,
    budget: &Budget,
) -> (Vec<Glyph>, Vec<Option<Sign>>) {
    let mut program = Lazy {
        descriptor,
        budget,
        program: None,
    };
    let flags = descriptor.and_then(|one| one.get("/Flags"));
    let flags = flags.and_then(number).unwrap_or(0.0) as i64;
    let standard = match kind {
        Kind::Drawn => None,
        _ => Standard::named(font_name),
    };
    let signs = signs(font, kind, standard, flags, &mut program);
    let map = characters_map(font, budget);
    let characters: Vec<Option<Rc<str>>> = (0..256)
        .map(|code| {
            let said = map.as_ref().and_then(|map| mapped(map, code as u32));
            said.or_else(|| {
                signs[code]
                    .as_ref()
                    .and_then(|s| characters_of(s, standard))
            })
        })
        .collect();
    let characters = with_program(characters, &signs, &mut program);

    let (widths, missing) = widths(font, kind, descriptor);
    // A font of the file can have the name of a standard one, and other letters.
    let by_program = widths.is_none() && kind != Kind::Drawn;
    let by_program = by_program
        .then(|| program.get().map(Program::widths))
        .flatten();
    let instead = standard.unwrap_or_else(|| Standard::instead_of(font_name, flags));
    let glyph = |(code, characters): (usize, Option<Rc<str>>)| {
        let sign = signs[code].as_ref();
        let known = match (&widths, &by_program) {
            (Some(widths), _) => widths[code],
            (None, Some(program)) => Some(program_width(program, sign, &characters)),
            (None, None) => sign.and_then(|sign| instead.width(sign, only(&characters))),
        };
        Glyph {
            width: known.unwrap_or(missing),
            has_width: known.is_some(),
            characters,
            vertical: None,
        }
    };
    let glyphs = characters.into_iter().enumerate().map(glyph).collect();
    (glyphs, signs)
}

/// The letters of Helvetica, for a text without a font.
pub fn helvetica() -> Vec<Glyph> {
    let signs = encoding("/WinAnsiEncoding").unwrap_or_default();
    let helvetica = Standard::Latin(0);
    let glyph = |sign: Option<Sign>| {
        let characters = sign.as_ref().and_then(|s| characters_of(s, None));
        let width = sign.and_then(|sign| helvetica.width(&sign, only(&characters)));
        Glyph {
            width: width.unwrap_or(0.0),
            has_width: width.is_some(),
            characters,
            vertical: None,
        }
    };
    signs.into_iter().map(glyph).collect()
}

fn only(characters: &Option<Rc<str>>) -> Option<char> {
    let mut all = characters.as_ref()?.chars();
    all.next().filter(|_| all.next().is_none())
}

fn characters_of(sign: &Sign, standard: Option<Standard>) -> Option<Rc<str>> {
    let name = match sign {
        Sign::Character(c) => return readable(&c.to_string()),
        Sign::Name(name) => name,
    };
    if let Some(c) = standard.and_then(|font| font.character(name)) {
        return Some(c.to_string().into());
    }
    // The names of ZapfDingbats, as `a12`. In other fonts they are only numbers.
    let mut letters = name.chars();
    if letters.next() == Some('a') && name.len() > 1 && letters.all(|c| c.is_ascii_digit()) {
        return None;
    }
    readable(&agl::name_to_chars(name).collect::<String>())
}

/// What each code stands for.
fn signs(
    font: &QPdfDictionary,
    kind: Kind,
    standard: Option<Standard>,
    flags: i64,
    program: &mut Lazy,
) -> Vec<Option<Sign>> {
    let said = font.get("/Encoding");
    let changes = said.clone().and_then(dict);
    let base = match &changes {
        Some(changes) => changes.get("/BaseEncoding"),
        None => said,
    };
    let base = base.and_then(|base| name(&base));
    let mut signs = base.and_then(|base| encoding(&base)).or_else(|| {
        if let Some(own) = standard.and_then(Standard::encoding) {
            return Some(own);
        }
        if kind == Kind::Drawn {
            return None;
        }
        match program.get() {
            Some(Program::TrueType(_)) if flags & SYMBOLIC != 0 => None,
            Some(program @ (Program::Cff(_) | Program::Type1(_))) => {
                let names = program.encoding()?;
                Some(names.into_iter().map(|n| n.map(Sign::Name)).collect())
            }
            _ => encoding("/StandardEncoding"),
        }
    });
    let mut signs = signs.take().unwrap_or_default();
    signs.resize(256, None);
    let changes = changes.and_then(|changes| changes.get("/Differences"));
    if let Some(changes) = changes.and_then(array) {
        let mut code = 0;
        // Many fonts can have the same long list.
        if !program.budget.objects(changes.len()) {
            return signs;
        }
        for change in changes.iter() {
            if change.get_type() == QPdfObjectType::Name {
                let glyph = change.as_name().trim_start_matches('/').to_owned();
                if let Some(sign) = signs.get_mut(code) {
                    *sign = (glyph != ".notdef").then_some(Sign::Name(glyph));
                }
                code = code.saturating_add(1);
            } else {
                code = number(change).unwrap_or(0.0) as usize;
            }
        }
    }
    signs
}

/// The characters that only the program of a TrueType font says.
fn with_program(
    mut characters: Vec<Option<Rc<str>>>,
    signs: &[Option<Sign>],
    program: &mut Lazy,
) -> Vec<Option<Rc<str>>> {
    // Without an encoding, which says all its codes, nothing has a sign.
    if signs.iter().any(Option::is_some) || characters.iter().any(Option::is_some) {
        return characters;
    }
    let Some(program) = program.get() else {
        return characters;
    };
    let of_glyphs = program.characters();
    for (code, character) in (0..=255).zip(&mut characters) {
        let glyph = program.glyph_of_code(code);
        let found = glyph.and_then(|glyph| of_glyphs.get(&glyph));
        *character = found.and_then(|c| readable(&c.to_string()));
    }
    characters
}

fn program_width(widths: &Widths, sign: Option<&Sign>, characters: &Option<Rc<str>>) -> f64 {
    let by_name = match sign {
        Some(Sign::Name(name)) => widths.by_name.get(name),
        _ => None,
    };
    let by_character = || widths.by_character.get(&only(characters)?);
    by_name.or_else(by_character).copied().unwrap_or(0.0)
}

/// The widths that the font says, `None` when it says none, and that of the letters it forgets.
fn widths(
    font: &QPdfDictionary,
    kind: Kind,
    descriptor: Option<&QPdfDictionary>,
) -> (Option<Vec<Option<f64>>>, f64) {
    let Some(said) = font.get("/Widths").and_then(array) else {
        return (None, 0.0);
    };
    let first = font.get("/FirstChar").and_then(number).unwrap_or(0.0) as i64;
    let one = if kind == Kind::Drawn {
        numbers::<6>(font, "/FontMatrix").map_or(0.001, |matrix| matrix[0])
    } else {
        0.001
    };
    let missing = descriptor.and_then(|one| one.get("/MissingWidth"));
    let missing = missing.and_then(number).unwrap_or(0.0);
    let width = |code: i64| {
        let index = usize::try_from(code.saturating_sub(first)).ok()?;
        said.get(index).and_then(number)
    };
    let widths = (0..256).map(|c| Some(width(c)? * one)).collect();
    (Some(widths), missing * one)
}
