//! Texts with their numbers, written as people of each language do.

use pdfapp_core::{Lang, texts};

pub(crate) fn text(lang: Lang, key: &str, values: &[&str]) -> String {
    texts::format(lang, key, values)
}

/// For texts that have one form for a single thing and one for more: `key.one` and `key.many`.
pub fn counted(lang: Lang, key: &str, count: usize) -> String {
    let form = if count == 1 { "one" } else { "many" };
    text(lang, &format!("{key}.{form}"), &[&number(lang, count)])
}

/// A whole number, with the thousands kept apart.
pub fn number(lang: Lang, number: usize) -> String {
    let digits = number.to_string();
    let separator = match lang {
        Lang::En => ',',
        Lang::It => '.',
    };
    let mut out = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(separator);
        }
        out.push(digit);
    }
    out
}

/// The size of a file, with the numbers that the file manager of the system shows: Windows
/// counts 1024 bytes in a KB, the others 1000.
pub fn file_size(lang: Lang, bytes: u64) -> String {
    size_in(lang, bytes, if cfg!(windows) { 1024.0 } else { 1000.0 })
}

fn size_in(lang: Lang, bytes: u64, base: f64) -> String {
    let mut size = bytes as f64;
    let mut unit = 0;
    const UNITS: [(&str, usize); 5] = [("B", 0), ("KB", 0), ("MB", 1), ("GB", 2), ("TB", 2)];
    // 999.96 KB would be written as 1000 KB.
    while unit + 1 < UNITS.len() && rounded(size, UNITS[unit].1) >= base {
        size /= base;
        unit += 1;
    }
    let (name, decimals) = UNITS[unit];
    let mut digits = format!("{:.decimals$}", rounded(size, decimals));
    if digits.contains('.') {
        digits.truncate(digits.trim_end_matches('0').trim_end_matches('.').len());
    }
    if lang == Lang::It {
        digits = digits.replace('.', ",");
    }
    // A space where a line never ends.
    format!("{digits}\u{a0}{name}")
}

fn rounded(number: f64, decimals: usize) -> f64 {
    let scale = 10f64.powi(decimals as i32);
    (number * scale).round() / scale
}

/// `0.254` is `25%`.
pub fn percent(fraction: f64) -> String {
    format!("{:.0}%", (fraction * 100.0).round())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_sizes_are_written_as_people_do() {
        assert_eq!(number(Lang::En, 7), "7");
        assert_eq!(number(Lang::En, 1234), "1,234");
        assert_eq!(number(Lang::It, 1234567), "1.234.567");
        let size = |bytes, base| size_in(Lang::It, bytes, base).replace('\u{a0}', " ");
        assert_eq!(size(0, 1000.0), "0 B");
        assert_eq!(size(999, 1000.0), "999 B");
        assert_eq!(size(12_400, 1000.0), "12 KB");
        assert_eq!(size(999_700, 1000.0), "1 MB");
        assert_eq!(size(1_250_000, 1000.0), "1,3 MB");
        assert_eq!(size(1_048_576, 1024.0), "1 MB");
        assert_eq!(size(3_456_000_000, 1000.0), "3,46 GB");
        assert_eq!(percent(0.256), "26%");
    }

    #[test]
    fn one_and_many_have_their_own_words() {
        assert_eq!(counted(Lang::En, "app.pages", 1), "1 page");
        assert_eq!(counted(Lang::En, "app.pages", 1200), "1,200 pages");
        assert_eq!(counted(Lang::It, "app.pages", 0), "0 pagine");
    }
}
