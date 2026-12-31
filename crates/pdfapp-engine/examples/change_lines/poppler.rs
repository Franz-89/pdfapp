//! The same question to a program that has nothing in common with PDFium or with us.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use pdfapp_core::Secret;
use pdfapp_page::{Color, LineChange, To};

use crate::judge::{Area, SCALE, Wrong, letters_without_ink};
use crate::read::{self, Reading};

/// A page as Poppler shows it.
pub struct Page {
    width: usize,
    height: usize,
    pixels: Vec<u8>,
    /// How many times each letter is there.
    letters: Letters,
    /// In the order of the content.
    text: String,
}

type Letters = BTreeMap<char, i64>;

/// `None` when Poppler is not there, or shows nothing.
pub fn page(file: &Path, password: Option<&Secret>, page: u32) -> Option<Page> {
    let ask = |program: &str, options: &[&str]| {
        let mut asked = pdfapp_testkit::poppler(program)?;
        let number = (page + 1).to_string();
        asked.args(["-f", &number, "-l", &number, "-cropbox"]);
        asked.args(options);
        if let Some(password) = password {
            asked.args(["-upw", password.reveal(), "-opw", password.reveal()]);
        }
        asked.arg(file);
        if program == "pdftotext" {
            asked.arg("-");
        }
        let said = asked.output().ok()?;
        said.status.success().then_some(said.stdout)
    };
    let dots = (72.0 * SCALE).to_string();
    let picture = ask("pdftoppm", &["-r", &dots])?;
    // `P6`, the width, the height and the largest value, and then the pixels.
    let mut at = 0;
    let mut numbers = Vec::new();
    while numbers.len() < 4 {
        let end = at
            + picture
                .get(at..)?
                .iter()
                .position(u8::is_ascii_whitespace)?;
        numbers.push(std::str::from_utf8(&picture[at..end]).ok()?.to_owned());
        at = end + 1;
    }
    let text = String::from_utf8_lossy(&ask("pdftotext", &["-raw"])?).into_owned();
    let mut page = Page {
        width: numbers[1].parse().ok()?,
        height: numbers[2].parse().ok()?,
        pixels: picture[at..].to_vec(),
        letters: Letters::new(),
        text: String::new(),
    };
    count(&text, 1, &mut page.letters);
    page.text = text;
    (page.pixels.len() == page.width * page.height * 3).then_some(page)
}

fn count(text: &str, by: i64, letters: &mut Letters) {
    // Not the marks for the direction, which it adds itself.
    let is_mark = |c: &char| ('\u{202a}'..='\u{202e}').contains(c);
    let says = |c: &char| !c.is_whitespace() && !c.is_control() && !is_mark(c);
    for c in text.chars().filter(says) {
        *letters.entry(c).or_default() += by;
    }
    letters.retain(|_, count| *count != 0);
}

impl Page {
    fn changes(&self, other: &Page) -> HashSet<usize> {
        let pixels = self.pixels.as_chunks::<3>().0.iter();
        let pairs = pixels.zip(other.pixels.as_chunks::<3>().0).enumerate();
        let changed =
            pairs.filter(|(_, (a, b))| a.iter().zip(b.iter()).any(|(a, b)| a.abs_diff(*b) > 8));
        changed.map(|(index, _)| index).collect()
    }

    /// What is in this page and not in another, and with a minus what is only there.
    fn more_than(&self, other: &Page) -> Letters {
        let mut more = self.letters.clone();
        for (c, count) in &other.letters {
            *more.entry(*c).or_default() -= count;
        }
        more.retain(|_, count| *count != 0);
        more
    }
}

/// What is wrong with a page after a change that can be seen only in some areas. The pages are the
/// original, the one without the line, whose text is `text`, and the one to judge.
pub fn wrong(
    to: &To,
    text: &str,
    pages: [&Page; 3],
    areas: &[Area],
    is_mixed: bool,
    [old, new]: [&[Area]; 2],
) -> Result<(), Wrong> {
    let [before, without, after] = pages;
    if (before.width, before.height) != (after.width, after.height) {
        return Err(("Poppler: another size", String::new()));
    }
    let ink = before.changes(without);
    let is_in = |pixel: usize| {
        let x = (pixel % after.width) as f64 + 0.5;
        let y = (pixel / after.width) as f64 + 0.5;
        let is_in = |a: &Area| (a[0]..=a[2]).contains(&x) && (a[1]..=a[3]).contains(&y);
        areas.iter().any(is_in)
    };
    let changes = after.changes(before).into_iter();
    let stray = changes
        .filter(|at| !ink.contains(at) && !is_in(*at))
        .count();
    if stray > 0 {
        return Err(("Poppler: pixels change elsewhere", stray.to_string()));
    }
    let mut expected = Letters::new();
    let change = match to {
        To::Line(change) => change.clone(),
        _ => {
            count(text, -1, &mut expected);
            LineChange::default()
        }
    };
    if let Some(new) = &change.text {
        count(text, -1, &mut expected);
        count(new, 1, &mut expected);
    }
    let found = after.more_than(before);
    if found != expected {
        // It leaves out what is off the page.
        let is_out = |a: &Area| {
            a[0] < 0.0 || a[1] < 0.0 || a[2] > after.width as f64 || a[3] > after.height as f64
        };
        let is_less = found.iter().all(|(c, count)| {
            let expected = expected.get(c).copied().unwrap_or(0);
            *count <= expected
        });
        let is_off = is_less && areas.iter().any(is_out);
        // Letters that the font gives no meaning, ligatures, forms of Arabic.
        let is_only_less = *to == To::Gone && found.values().all(|count| *count < 0);
        let what = if is_off {
            "Poppler: letters off the page"
        } else if is_only_less {
            "right, Poppler has other names for its letters"
        } else {
            "Poppler: another text"
        };
        return Err((what, format!("{found:?}, not {expected:?}")));
    }
    let part = || read::difference(&before.text, &after.text);
    match read::compare(&before.text, &after.text, text, to) {
        Reading::Right | Reading::Unknown => {}
        // It takes letters over each other for one that is drawn twice.
        Reading::Wrong if is_mixed => {}
        Reading::OtherSpaces => return Err(("Poppler reads other spaces", part())),
        Reading::Wrong => return Err(("Poppler reads another text", part())),
    }
    if *to == To::Gone {
        return Ok(());
    }
    let inked = after.changes(without);
    let size = (after.width, after.height);
    let had_ink = letters_without_ink(old, &ink, size) == 0;
    if had_ink && !is_mixed && letters_without_ink(new, &inked, size) > 0 {
        return Err(("Poppler: a letter has no ink", String::new()));
    }
    let least = 0.85 * ink.len() as f64 * change.scale * change.scale - 20.0;
    if change.text.is_none() && (inked.len() as f64) < least {
        let what = format!("{} of {}", inked.len(), ink.len());
        return Err(("Poppler: less ink", what));
    }
    if let Some(Color(r, g, b)) = change.color {
        let pixels = after.pixels.as_chunks::<3>().0;
        let is_near = |at: &usize| {
            let pixel = pixels[*at].iter().zip([r, g, b]);
            pixel.fold(true, |is, (a, b)| is && a.abs_diff(b) < 60)
        };
        if !ink.is_empty() && !inked.iter().any(is_near) {
            return Err(("Poppler: another color", String::new()));
        }
    }
    Ok(())
}
