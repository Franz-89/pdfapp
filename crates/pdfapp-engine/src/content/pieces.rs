//! The lines and the images of a page as the apps know them.

use pdfapp_page::{
    Action, MAX_LINE_TEXT, PageKey, Piece, PieceId, PieceKind, Quad, Refusal, WhyNot,
};

use super::lines::Line;
use super::obstacles::Obstacle;
use super::pictures::{self, Seen};
use super::{Color, PageContent};

pub struct Pieces {
    /// Those that a person can take. One that is not seen, or whose numbers make no sense, is left
    /// out.
    pub seen: pdfapp_page::Pieces,
    /// What each is made of, by [`PieceId::index`], also of those left out.
    pub originals: Vec<Original>,
}

pub enum Original {
    Line(Box<Line>),
    /// In [`PageContent::images`]. More than one for a picture that is cut in strips.
    Images(Vec<u32>),
}

impl Pieces {
    /// The lines, changed or not.
    pub fn lines(&self) -> Vec<&Line> {
        let lines = self.originals.iter().filter_map(|original| match original {
            Original::Line(line) => Some(&**line),
            Original::Images(_) => None,
        });
        lines.collect()
    }

    pub fn of(page: &PageContent) -> Pieces {
        let lines = page.lines().into_iter();
        let mut all: Vec<(u32, Original, Option<Seen>)> = lines
            .map(|line| (line.painted, Original::Line(Box::new(line)), None))
            .collect();
        all.extend(pictures::of(page).into_iter().map(|found| {
            let painted = found
                .images
                .last()
                .map(|&last| page.images[last as usize].painted);
            let original = Original::Images(found.images);
            (painted.unwrap_or_default(), original, found.seen)
        }));
        let mut images = page.images.iter();
        let is_any_too_deep = images.any(|image| page.is_too_deep(image.state.crop));
        // Two lines can share an operator: they stay in the order in which they are read.
        all.sort_by_key(|(painted, ..)| *painted);
        let key = PageKey(page.index);
        let mut pieces = Vec::new();
        let mut originals = Vec::with_capacity(all.len());
        for (index, (_, original, picture)) in (0..).zip(all) {
            let seen = match &original {
                Original::Line(line) => Some(seen_line(page, line)),
                Original::Images(_) => {
                    picture.map(|one| (one.quad, PieceKind::Picture(one.picture), one.refused))
                }
            };
            originals.push(original);
            let Some((quad, kind, refused)) = seen else {
                continue;
            };
            let piece = Piece {
                id: PieceId { page: key, index },
                quad,
                kind,
                refused,
            };
            if piece.validate().is_ok() {
                pieces.push(piece);
            }
        }
        Pieces {
            seen: pdfapp_page::Pieces {
                pieces,
                is_complete: page.is_complete && !is_any_too_deep,
            },
            originals,
        }
    }
}

fn seen_line(page: &PageContent, line: &Line) -> (Quad, PieceKind, Vec<Refusal>) {
    let to_view = page.to_view;
    let start = to_view.apply(line.start);
    let along = to_view.apply(line.start + line.direction) - start;
    let seen = pdfapp_page::Line {
        text: line.text.clone(),
        size: line.size,
        is_one_size: line.is_one_size,
        color: line.color.map(seen_color),
        is_one_color: line.is_one_color,
        is_cut: line.is_cut,
        start,
        angle: along.y.atan2(along.x).to_degrees().rem_euclid(360.0),
    };
    let mut refused = Vec::new();
    for action in [
        Action::Retype,
        Action::Restyle,
        Action::Recolor,
        Action::Move,
        Action::Delete,
    ] {
        let obstacles = line.obstacles.iter().filter(|one| one.is_for(action));
        refused.extend(obstacles.map(|one| Refusal {
            action,
            why: why(*one),
        }));
    }
    if line.text.len() > MAX_LINE_TEXT {
        refused.push(Refusal {
            action: Action::Retype,
            why: WhyNot::TooLong,
        });
    }
    (line.quad, PieceKind::Line(seen), refused)
}

fn why(obstacle: Obstacle) -> WhyNot {
    match obstacle {
        Obstacle::Invisible => WhyNot::InvisibleText,
        Obstacle::Cuts => WhyNot::TextIsCrop,
        Obstacle::UnknownFont => WhyNot::UnknownFont,
        Obstacle::DrawnAgain => WhyNot::DrawnAgain,
        Obstacle::Vertical => WhyNot::VerticalText,
        Obstacle::RightToLeft => WhyNot::RightToLeft,
        Obstacle::EastAsian => WhyNot::EastAsian,
        Obstacle::UnknownCharacters => WhyNot::UnknownLetters,
        Obstacle::OwnColors => WhyNot::ColoredLetters,
    }
}

/// A color as a screen shows it.
pub fn seen_color(color: Color) -> pdfapp_page::Color {
    let byte = |part: f64| (part.clamp(0.0, 1.0) * 255.0).round() as u8;
    match color {
        Color::Gray(gray) => {
            let gray = byte(gray.into());
            pdfapp_page::Color(gray, gray, gray)
        }
        Color::Rgb([red, green, blue]) => {
            pdfapp_page::Color(byte(red.into()), byte(green.into()), byte(blue.into()))
        }
        Color::Cmyk(inks) => {
            let [red, green, blue] = printed(inks.map(|ink| f64::from(ink).clamp(0.0, 1.0)));
            pdfapp_page::Color(byte(red), byte(green), byte(blue))
        }
    }
}

/// What four inks look like on white paper: each mixture covers its part of it.
fn printed([cyan, magenta, yellow, black]: [f64; 4]) -> [f64; 3] {
    // With each of cyan, magenta and yellow or without: the usual inks of a print on a screen.
    const MIXED: [[u8; 3]; 8] = [
        [255, 255, 255],
        [0, 174, 239],
        [236, 0, 140],
        [46, 49, 146],
        [255, 242, 0],
        [0, 166, 81],
        [237, 28, 36],
        [54, 54, 57],
    ];
    const BLACK: [u8; 3] = [35, 31, 32];
    let mut seen = [0.0; 3];
    for (index, mixed) in MIXED.iter().enumerate() {
        let part = |ink: f64, bit: usize| if index & bit != 0 { ink } else { 1.0 - ink };
        let covered = part(cyan, 1) * part(magenta, 2) * part(yellow, 4);
        for (seen, (&mixed, black_part)) in seen.iter_mut().zip(mixed.iter().zip(BLACK)) {
            // Over the other inks black is a little darker, as they are.
            let dark = f64::from(black_part) * f64::from(mixed) / 255.0;
            let light = f64::from(mixed);
            *seen += covered * (light * (1.0 - black) + dark * black) / 255.0;
        }
    }
    seen
}
