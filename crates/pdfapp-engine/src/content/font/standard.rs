//! What a PDF does not need to say, because every reader knows it: the encodings, and the widths
//! of the letters of the fourteen standard fonts.

use std::collections::HashMap;
use std::sync::OnceLock;

/// What a code stands for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sign {
    Character(char),
    /// The name of a glyph.
    Name(String),
}

/// The codes from 128 of the code page of Windows, up to where it is as Latin 1.
const WINDOWS: &str = "€•‚ƒ„…†‡ˆ‰Š‹Œ•Ž••‘’“”•–—˜™š›œ•žŸ";

/// The codes from 128 of the old Macs. The apple at 240 is not in the PDF format.
const MAC: &str = "ÄÅÇÉÑÖÜáàâäãåçéèêëíìîïñóòôöõúùûü†°¢£§•¶ß®©™´¨≠ÆØ∞±≤≥¥µ∂∑∏π∫ªºΩæø\
                   ¿¡¬√ƒ≈∆«»…\u{a0}ÀÃÕŒœ–—“”‘’÷◊ÿŸ⁄€‹›ﬁﬂ‡·‚„‰ÂÊÁËÈÍÎÏÌÓÔ\0ÒÚÛÙıˆ˜¯˘˙˚¸˝˛ˇ";

/// An encoding by its name, with its slash.
pub fn encoding(name: &str) -> Option<Vec<Option<Sign>>> {
    let high: Vec<char> = match name {
        "/WinAnsiEncoding" => WINDOWS.chars().chain('\u{a0}'..='\u{ff}').collect(),
        "/MacRomanEncoding" => MAC.chars().collect(),
        "/StandardEncoding" => {
            let standard = read_fonts::ps::PredefinedEncoding::Standard;
            let names = (0..=255).map(|code| standard.name(code));
            let sign = |name: &str| (name != ".notdef").then(|| Sign::Name(name.to_owned()));
            return Some(names.map(sign).collect());
        }
        _ => return None,
    };
    let low = (0..128u8).map(|code| (code >= 32 && code != 127).then_some(char::from(code)));
    let high = high.into_iter().map(|c| (c != '\0').then_some(c));
    Some(low.chain(high).map(|c| c.map(Sign::Character)).collect())
}

/// One of the fourteen fonts, or one with the same widths.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standard {
    /// The column of its widths.
    Latin(usize),
    Courier,
    Symbol,
    Dingbats,
}

struct Tables {
    latin: HashMap<char, [f64; 6]>,
    symbol: Pictures,
    dingbats: Pictures,
}

/// A font with an encoding of its own.
struct Pictures {
    codes: Vec<Option<Sign>>,
    /// The character and the width of each name.
    names: HashMap<&'static str, (char, f64)>,
}

fn tables() -> &'static Tables {
    static TABLES: OnceLock<Tables> = OnceLock::new();
    TABLES.get_or_init(|| Tables {
        latin: rows(include_str!("latin.txt"))
            .filter_map(|mut row| {
                let character = character(row.next()?)?;
                let mut widths = [0.0; 6];
                for width in &mut widths {
                    *width = self::width(row.next()?)?;
                }
                Some((character, widths))
            })
            .collect(),
        symbol: pictures(include_str!("symbol.txt")),
        dingbats: pictures(include_str!("dingbats.txt")),
    })
}

fn rows(table: &'static str) -> impl Iterator<Item = std::str::SplitAsciiWhitespace<'static>> {
    let rows = table.lines().filter(|line| !line.starts_with('#'));
    rows.map(str::split_ascii_whitespace)
}

fn character(hex: &str) -> Option<char> {
    char::from_u32(u32::from_str_radix(hex, 16).ok()?)
}

fn width(thousandths: &str) -> Option<f64> {
    Some(thousandths.parse::<f64>().ok()? / 1000.0)
}

fn pictures(table: &'static str) -> Pictures {
    let mut pictures = Pictures {
        codes: vec![None; 256],
        names: HashMap::new(),
    };
    for mut row in rows(table) {
        let mut read = || {
            let code = usize::from_str_radix(row.next()?, 16).ok()?;
            Some((
                code,
                row.next()?,
                character(row.next()?)?,
                width(row.next()?)?,
            ))
        };
        if let Some((code, name, character, width)) = read() {
            pictures.codes[code] = Some(Sign::Name(name.to_owned()));
            pictures.names.insert(name, (character, width));
        }
    }
    pictures
}

impl Standard {
    /// From the name of a font, in the ways programs write it: `ABCDEF+Arial,Bold`.
    pub fn named(name: &str) -> Option<Standard> {
        let name = name.rsplit('+').next().unwrap_or(name);
        let name: String = name
            .chars()
            .filter(|c| !matches!(c, ' ' | '-' | ',' | '_'))
            .map(|c| c.to_ascii_lowercase())
            .collect();
        let family = name
            .replace("bold", "")
            .replace("italic", "")
            .replace("oblique", "");
        let family = family.trim_end_matches("psmt").trim_end_matches("mt");
        let is_bold = name.contains("bold");
        let is_slanted = name.contains("italic") || name.contains("oblique");
        Some(match family {
            "helvetica" | "arial" => Standard::Latin(usize::from(is_bold)),
            "times" | "timesroman" | "timesnewroman" | "timesnewromanps" => {
                Standard::Latin(2 + usize::from(is_bold) + 2 * usize::from(is_slanted))
            }
            "courier" | "couriernew" | "couriernewps" => Standard::Courier,
            "symbol" => Standard::Symbol,
            "zapfdingbats" => Standard::Dingbats,
            _ => return None,
        })
    }

    /// What readers draw in place of a font that is not in the document.
    pub fn instead_of(name: &str, flags: i64) -> Standard {
        const FIXED: i64 = 1;
        const SERIF: i64 = 1 << 1;
        const ITALIC: i64 = 1 << 6;
        let name = name.to_ascii_lowercase();
        let is_bold = usize::from(name.contains("bold"));
        let is_slanted = usize::from(flags & ITALIC != 0 || name.contains("italic"));
        if flags & FIXED != 0 {
            Standard::Courier
        } else if flags & SERIF != 0 {
            Standard::Latin(2 + is_bold + 2 * is_slanted)
        } else {
            Standard::Latin(is_bold)
        }
    }

    fn pictures(self) -> Option<&'static Pictures> {
        match self {
            Standard::Symbol => Some(&tables().symbol),
            Standard::Dingbats => Some(&tables().dingbats),
            _ => None,
        }
    }

    /// `None` for the fonts of letters, which have the standard encoding.
    pub fn encoding(self) -> Option<Vec<Option<Sign>>> {
        self.pictures().map(|pictures| pictures.codes.clone())
    }

    /// The character of a name that only this font has.
    pub fn character(self, name: &str) -> Option<char> {
        Some(self.pictures()?.names.get(name)?.0)
    }

    pub fn width(self, sign: &Sign, character: Option<char>) -> Option<f64> {
        if let Some(pictures) = self.pictures() {
            let Sign::Name(name) = sign else {
                return None;
            };
            return Some(pictures.names.get(name.as_str())?.1);
        }
        let Standard::Latin(column) = self else {
            return Some(0.6);
        };
        let character = match character? {
            '\u{a0}' => ' ',
            '\u{ad}' => '-',
            other => other,
        };
        Some(tables().latin.get(&character)?[column])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodings_have_a_sign_for_each_code() {
        for (name, code, expected) in [
            ("/WinAnsiEncoding", 0x80, '€'),
            ("/WinAnsiEncoding", 0x9f, 'Ÿ'),
            ("/WinAnsiEncoding", 0xff, 'ÿ'),
            ("/MacRomanEncoding", 0x80, 'Ä'),
            ("/MacRomanEncoding", 0xca, '\u{a0}'),
            ("/MacRomanEncoding", 0xf1, 'Ò'),
            ("/MacRomanEncoding", 0xff, 'ˇ'),
        ] {
            let all = encoding(name).unwrap();
            assert_eq!(all.len(), 256, "{name}");
            assert_eq!(all[code], Some(Sign::Character(expected)), "{name} {code}");
        }
        let standard = encoding("/StandardEncoding").unwrap();
        assert_eq!(standard[0x27], Some(Sign::Name("quoteright".into())));
        assert_eq!((standard.len(), &standard[0]), (256, &None));
    }

    #[test]
    fn standard_fonts_are_found_by_their_names() {
        for (name, expected) in [
            ("Helvetica", Some(Standard::Latin(0))),
            ("ABCDEF+Arial-BoldMT", Some(Standard::Latin(1))),
            ("Arial,BoldItalic", Some(Standard::Latin(1))),
            ("Times-Roman", Some(Standard::Latin(2))),
            ("TimesNewRomanPS-BoldMT", Some(Standard::Latin(3))),
            ("Times New Roman,Italic", Some(Standard::Latin(4))),
            ("Times-BoldItalic", Some(Standard::Latin(5))),
            ("CourierNewPSMT", Some(Standard::Courier)),
            ("Symbol", Some(Standard::Symbol)),
            ("ArialNarrow", None),
            ("Calibri", None),
        ] {
            assert_eq!(Standard::named(name), expected, "{name}");
        }
    }

    #[test]
    fn standard_widths_are_known() {
        let width = |font: Standard, c| font.width(&Sign::Character(c), Some(c));
        assert_eq!(width(Standard::Latin(0), 'W'), Some(0.944));
        assert_eq!(width(Standard::Latin(5), 'W'), Some(0.889));
        assert_eq!(width(Standard::Latin(2), '\u{a0}'), Some(0.25));
        assert_eq!(width(Standard::Courier, 'i'), Some(0.6));
        let alpha = Sign::Name("alpha".into());
        assert_eq!(Standard::Symbol.width(&alpha, None), Some(0.631));
        assert_eq!(Standard::Symbol.character("alpha"), Some('α'));
        assert_eq!(Standard::Dingbats.character("a20"), Some('✔'));
        assert_eq!(tables().latin.len(), 229);
    }
}
