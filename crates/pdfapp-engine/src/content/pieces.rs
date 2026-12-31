//! The lines and the images of a page as the apps know them.

use pdfapp_page::{
    Action, MAX_LINE_TEXT, PageKey, Picture, Piece, PieceId, PieceKind, Quad, Refusal, WhyNot,
};

use super::lines::Line;
use super::obstacles::Obstacle;
use super::{Color, Image, PageContent};

/// An image that covers so much of its page is a scan, or a background.
const WHOLE_PAGE: f64 = 0.9;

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
    pub fn of(page: &PageContent) -> Pieces {
        let lines = page.lines().into_iter();
        let mut all: Vec<(u32, Original)> = lines
            .map(|line| (line.painted, Original::Line(Box::new(line))))
            .collect();
        let images = (0..).zip(&page.images);
        all.extend(images.map(|(index, image)| (image.painted, Original::Images(vec![index]))));
        // Two lines can share an operator: they stay in the order in which they are read.
        all.sort_by_key(|(painted, _)| *painted);
        let originals: Vec<Original> = all.into_iter().map(|(_, original)| original).collect();
        let key = PageKey(page.index);
        let pieces = (0..).zip(&originals).filter_map(|(index, original)| {
            let (quad, kind, refused) = match original {
                Original::Line(line) => seen_line(page, line),
                Original::Images(images) => seen_image(page, &page.images[images[0] as usize])?,
            };
            let piece = Piece {
                id: PieceId { page: key, index },
                quad,
                kind,
                refused,
            };
            piece.validate().is_ok().then_some(piece)
        });
        Pieces {
            seen: pdfapp_page::Pieces {
                pieces: pieces.collect(),
                is_complete: page.is_complete,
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

/// `None` for one that is not seen.
fn seen_image(page: &PageContent, image: &Image) -> Option<(Quad, PieceKind, Vec<Refusal>)> {
    let seen = image.seen(page).filter(|_| !image.is_hidden)?;
    let whole = image.quad(page.to_view);
    let kind = PieceKind::Picture(Picture {
        pixels: image.pixels,
        whole,
        is_page: image.share_of_page(page) >= WHOLE_PAGE,
        is_shaped: false,
    });
    let quad = if image.is_slanted() {
        whole
    } else {
        seen.into()
    };
    Some((quad, kind, Vec::new()))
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

impl Image {
    /// Not along the sides of the page.
    fn is_slanted(&self) -> bool {
        let m = self.to_page;
        let small = 1e-6 * (m.a.abs() + m.b.abs() + m.c.abs() + m.d.abs());
        let is_level = m.b.abs() <= small && m.c.abs() <= small;
        let is_upright = m.a.abs() <= small && m.d.abs() <= small;
        !is_level && !is_upright
    }
}
