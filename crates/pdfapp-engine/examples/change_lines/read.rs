//! Whether programs read the text that was asked for: in its order, once, with its spaces. That is what is
//! copied and searched.

use pdfapp_page::To;

/// A text with one space for every white, and without what readers add.
pub fn plain(text: &str) -> String {
    // PDFium's mark for a hyphen at the end of a line, and those for the direction.
    let text = text.replace(['\u{2}', '\u{ad}'], "-");
    let is_mark = |c: char| ('\u{202a}'..='\u{202e}').contains(&c) || c == '\u{fffe}';
    let text: String = text.chars().filter(|&c| !is_mark(c)).collect();
    let words = text.split(|c: char| c.is_whitespace() || c.is_control());
    words
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Clone, Copy, PartialEq)]
pub enum Reading {
    Right,
    /// The line was not read in its order before either: nothing can be said.
    Unknown,
    OtherSpaces,
    Wrong,
}

/// `before` and `after` are all that a program reads on a page.
pub fn compare(before: &str, after: &str, line: &str, to: &To) -> Reading {
    let new = match to {
        To::Line(change) => Some(change.text.as_deref().unwrap_or(line)),
        _ => None,
    };
    let (before, after, line) = (plain(before), plain(after), plain(line));
    let new = new.map(plain);
    let tight = |text: &str| text.replace(' ', "");
    if is_right(&before, &after, &line, new.as_deref()) == Some(true) {
        return Reading::Right;
    }
    let had_spaces = before.contains(&line);
    let new = new.map(|new| tight(&new));
    match is_right(
        &tight(&before),
        &tight(&after),
        &tight(&line),
        new.as_deref(),
    ) {
        None => Reading::Unknown,
        Some(true) if had_spaces => Reading::OtherSpaces,
        Some(true) => Reading::Right,
        Some(false) => Reading::Wrong,
    }
}

/// `None` when the line is not in the text as it was.
fn is_right(before: &str, after: &str, line: &str, new: Option<&str>) -> Option<bool> {
    if line.is_empty() || !before.contains(line) {
        return None;
    }
    let count = |all: &str, part: &str| all.matches(part).count();
    let Some(new) = new else {
        return Some(count(after, line) + 1 == count(before, line));
    };
    if new == line {
        return Some(count(after, line) == count(before, line));
    }
    // Each can be a part of the other.
    let is_there = count(after, new) + count(line, new) == count(before, new) + 1;
    let is_gone = count(after, line) + 1 == count(before, line) + count(new, line);
    Some(is_there && is_gone)
}

/// Where two pages begin to be read in another way, for who looks into it.
pub fn difference(before: &str, after: &str) -> String {
    let (before, after) = (plain(before), plain(after));
    let pairs = before.chars().zip(after.chars());
    let start = pairs.take_while(|(a, b)| a == b).count();
    let part = |text: &str| -> String {
        let from = start.saturating_sub(20);
        text.chars().skip(from).take(90).collect()
    };
    format!("{:?} now {:?}", part(&before), part(&after))
}
