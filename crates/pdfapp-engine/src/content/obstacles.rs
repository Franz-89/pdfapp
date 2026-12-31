//! What a person can do with a line, and why not.

use std::collections::BTreeSet;

use super::font::Font;
use super::lines::{InLine, Line};
use super::reading::is_right_to_left;
use super::{PageContent, Show, Space};

/// Something a person does to a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Retype,
    Move,
    Resize,
    Recolor,
    Delete,
}

/// Why a line cannot be changed. The first ones are the most important.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Obstacle {
    /// Its letters are not seen, as the words that a program recognised in a scan: what is seen is
    /// a picture. Or they are painted with no ink.
    Invisible,
    /// The letters cut what is painted after them.
    Cuts,
    /// Its font is missing, or its codes are in a way that is not read: where a letter ends is a
    /// guess.
    UnknownFont,
    /// Drawn more than once, for a shadow or a bolder look.
    DrawnAgain,
    Vertical,
    RightToLeft,
    /// Chinese, Japanese or Korean.
    EastAsian,
    /// The document does not say which character some letters are.
    UnknownCharacters,
    /// Its letters are drawings that have their colors.
    OwnColors,
}

impl Obstacle {
    pub fn is_for(self, change: Change) -> bool {
        match self {
            Obstacle::Invisible | Obstacle::Cuts | Obstacle::UnknownFont => true,
            Obstacle::OwnColors => change == Change::Recolor,
            // The letters can still be changed as they are, without knowing what they say.
            _ => change == Change::Retype,
        }
    }
}

impl Line {
    /// Why it cannot be changed so. `None` when it can.
    pub fn obstacle_to(&self, change: Change) -> Option<Obstacle> {
        let mut obstacles = self.obstacles.iter().copied();
        obstacles.find(|obstacle| obstacle.is_for(change))
    }
}

/// In order.
pub fn obstacles(
    page: &PageContent,
    text: &str,
    letters: &[InLine],
    has_copies: bool,
) -> Vec<Obstacle> {
    let mut found = BTreeSet::new();
    let mut last = None;
    for one in letters {
        let letter = &page.letters[one.letter as usize];
        let says = letter.characters.as_deref();
        if says.is_none_or(|characters| characters.contains(is_private)) {
            found.insert(Obstacle::UnknownCharacters);
        }
        if last.replace(letter.show) != Some(letter.show) {
            let show = page.show(letter);
            found.extend(of_show(show, page.font(show)));
        }
    }
    let of_text = [
        (has_copies, Obstacle::DrawnAgain),
        (text.contains(is_right_to_left), Obstacle::RightToLeft),
        (text.contains(is_east_asian), Obstacle::EastAsian),
    ];
    found.extend(
        of_text
            .into_iter()
            .filter_map(|(is, what)| is.then_some(what)),
    );
    found.into_iter().collect()
}

fn of_show(show: &Show, font: &Font) -> impl Iterator<Item = Obstacle> {
    let has_no_ink = matches!(show.paint().space, Some((_, Space::Nothing)));
    let obstacles = [
        (show.state.mode == 3 || has_no_ink, Obstacle::Invisible),
        (show.state.mode > 3, Obstacle::Cuts),
        (!font.is_known, Obstacle::UnknownFont),
        (font.is_vertical, Obstacle::Vertical),
        (font.has_own_colors, Obstacle::OwnColors),
    ];
    obstacles
        .into_iter()
        .filter_map(|(is, what)| is.then_some(what))
}

/// Characters that mean something only for one program or one font.
fn is_private(c: char) -> bool {
    matches!(c, '\u{e000}'..='\u{f8ff}' | '\u{f0000}'..)
}

fn is_east_asian(c: char) -> bool {
    matches!(
        u32::from(c),
        0x1100..=0x11ff
            | 0x2e80..=0xa4cf
            | 0xa960..=0xa97f
            | 0xac00..=0xd7ff
            | 0xf900..=0xfaff
            | 0xfe30..=0xfe4f
            | 0xff00..=0xffef
            | 0x20000..=0x3ffff
    )
}
