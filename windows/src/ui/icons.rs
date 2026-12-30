//! The symbols of the app, drawn for it: lines of the same thickness in a square of 20.
//!
//! They are written as in SVG: `M` moves, `L` draws a line, `C` a curve, `A` an arc of a circle
//! (radius, large, clockwise, end), `Z` closes. The positions are absolute.

use pdfapp_core::ToolId;

use super::geometry::{Point, point};

/// Half of the side is the middle.
pub const SIDE: f32 = 20.0;
/// How thick the lines are, in the units of the drawing.
pub const STROKE: f32 = 1.4;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    // The tools.
    Merge,
    Split,
    Organize,
    Extract,
    Rotate,
    Compress,
    ImagesToPdf,
    PdfToImages,
    Protect,
    Unlock,
    Repair,
    Edit,
    // Those of the editor of the pages.
    Pointer,
    Text,
    Highlight,
    Rectangle,
    Ellipse,
    Line,
    Arrow,
    Ink,
    Properties,
    Bold,
    Italic,
    AlignLeft,
    AlignCenter,
    AlignRight,
    // The rest.
    Search,
    Check,
    Add,
    Minus,
    More,
    Back,
    Down,
    Up,
    Close,
    Eye,
    EyeClosed,
    Folder,
    Lock,
    Warning,
    Info,
    Signature,
    Question,
    Cut,
    Undo,
    Redo,
    TurnLeft,
    TurnRight,
    Copy,
    Bin,
    /// Back to the beginning.
    Reset,
    Page,
}

/// The symbol of a tool: a new one does not compile until it has its own.
pub const fn of_tool(tool: ToolId) -> Icon {
    match tool {
        ToolId::Merge => Icon::Merge,
        ToolId::Split => Icon::Split,
        ToolId::Organize => Icon::Organize,
        ToolId::Extract => Icon::Extract,
        ToolId::Rotate => Icon::Rotate,
        ToolId::Compress => Icon::Compress,
        ToolId::ImagesToPdf => Icon::ImagesToPdf,
        ToolId::PdfToImages => Icon::PdfToImages,
        ToolId::Protect => Icon::Protect,
        ToolId::Unlock => Icon::Unlock,
        ToolId::Repair => Icon::Repair,
        ToolId::Edit => Icon::Edit,
    }
}

impl Icon {
    pub const ALL: [Icon; 52] = [
        Icon::Merge,
        Icon::Split,
        Icon::Organize,
        Icon::Extract,
        Icon::Rotate,
        Icon::Compress,
        Icon::ImagesToPdf,
        Icon::PdfToImages,
        Icon::Protect,
        Icon::Unlock,
        Icon::Repair,
        Icon::Edit,
        Icon::Pointer,
        Icon::Text,
        Icon::Highlight,
        Icon::Rectangle,
        Icon::Ellipse,
        Icon::Line,
        Icon::Arrow,
        Icon::Ink,
        Icon::Properties,
        Icon::Bold,
        Icon::Italic,
        Icon::AlignLeft,
        Icon::AlignCenter,
        Icon::AlignRight,
        Icon::Search,
        Icon::Check,
        Icon::Add,
        Icon::Minus,
        Icon::More,
        Icon::Back,
        Icon::Down,
        Icon::Up,
        Icon::Close,
        Icon::Eye,
        Icon::EyeClosed,
        Icon::Folder,
        Icon::Lock,
        Icon::Warning,
        Icon::Info,
        Icon::Signature,
        Icon::Question,
        Icon::Cut,
        Icon::Undo,
        Icon::Redo,
        Icon::TurnLeft,
        Icon::TurnRight,
        Icon::Copy,
        Icon::Bin,
        Icon::Reset,
        Icon::Page,
    ];

    pub const fn path(self) -> &'static str {
        match self {
            // Three sheets, one on the other.
            Icon::Merge => {
                "M10 2.5 L17.5 6.2 L10 9.9 L2.5 6.2 Z M2.5 10 L10 13.7 L17.5 10 \
                 M2.5 13.8 L10 17.5 L17.5 13.8"
            }
            // A sheet cut in two.
            Icon::Split => {
                "M7.8 3 L4.5 3 A1.5 0 0 3 4.5 L3 15.5 A1.5 0 0 4.5 17 L7.8 17 Z \
                 M12.2 3 L15.5 3 A1.5 0 1 17 4.5 L17 15.5 A1.5 0 1 15.5 17 L12.2 17 Z"
            }
            Icon::Organize => {
                "M4 3 L7.3 3 A1 0 1 8.3 4 L8.3 7.3 A1 0 1 7.3 8.3 L4 8.3 A1 0 1 3 7.3 L3 4 A1 0 1 4 3 Z \
                 M12.7 3 L16 3 A1 0 1 17 4 L17 7.3 A1 0 1 16 8.3 L12.7 8.3 A1 0 1 11.7 7.3 L11.7 4 A1 0 1 12.7 3 Z \
                 M4 11.7 L7.3 11.7 A1 0 1 8.3 12.7 L8.3 16 A1 0 1 7.3 17 L4 17 A1 0 1 3 16 L3 12.7 A1 0 1 4 11.7 Z \
                 M12.7 11.7 L16 11.7 A1 0 1 17 12.7 L17 16 A1 0 1 16 17 L12.7 17 A1 0 1 11.7 16 L11.7 12.7 A1 0 1 12.7 11.7 Z"
            }
            // A page that comes out of a document.
            Icon::Extract => {
                "M9 17 L5.5 17 A1.5 0 1 4 15.5 L4 4.5 A1.5 0 1 5.5 3 L11.5 3 L16 7.5 L16 9.2 \
                 M11.5 3 L11.5 7.5 L16 7.5 M9.5 13.5 L17.5 13.5 M14.6 10.6 L17.5 13.5 L14.6 16.4"
            }
            // A sheet and the turn it makes.
            Icon::Rotate => {
                "M6.5 9 L15.5 9 A1.5 0 1 17 10.5 L17 15.5 A1.5 0 1 15.5 17 L6.5 17 A1.5 0 1 5 15.5 L5 10.5 A1.5 0 1 6.5 9 Z \
                 M3 9 A5.5 0 1 8.5 3.5 L12.5 3.5 M10.3 1.3 L12.5 3.5 L10.3 5.7"
            }
            // Four corners that come closer.
            Icon::Compress => {
                "M3 3 L8 8 M8 4.2 L8 8 L4.2 8 M17 3 L12 8 M12 4.2 L12 8 L15.8 8 \
                 M3 17 L8 12 M8 15.8 L8 12 L4.2 12 M17 17 L12 12 M12 15.8 L12 12 L15.8 12"
            }
            // A picture on a sheet.
            Icon::ImagesToPdf => {
                "M5.5 17.5 A1.5 0 1 4 16 L4 4 A1.5 0 1 5.5 2.5 L11.5 2.5 L16 7 L16 16 A1.5 0 1 14.5 17.5 Z \
                 M11.5 2.5 L11.5 7 L16 7 M6.6 14.8 L9.2 11.2 L11 13.4 L12 12.2 L13.8 14.8 Z"
            }
            // A picture.
            Icon::PdfToImages => {
                "M4 4 L16 4 A1.5 0 1 17.5 5.5 L17.5 14.5 A1.5 0 1 16 16 L4 16 A1.5 0 1 2.5 14.5 L2.5 5.5 A1.5 0 1 4 4 Z \
                 M2.9 14.6 L7.6 9.6 L11.4 13.6 L13.4 11.6 L17.1 15 \
                 M13 7.2 A0.9 0 1 13 9 A0.9 0 1 13 7.2 Z"
            }
            Icon::Protect => {
                "M10 2.5 L16.5 4.8 L16.5 9.6 C16.5 13.6 13.8 16.3 10 17.6 C6.2 16.3 3.5 13.6 3.5 9.6 L3.5 4.8 Z \
                 M7.2 10 L9.2 12 L13 8.2"
            }
            Icon::Unlock => {
                "M6 9 L14 9 A1.5 0 1 15.5 10.5 L15.5 15.5 A1.5 0 1 14 17 L6 17 A1.5 0 1 4.5 15.5 L4.5 10.5 A1.5 0 1 6 9 Z \
                 M6.8 9 L6.8 5.7 A3.2 0 1 13 4.6 M10 12 L10 14"
            }
            // A plaster.
            Icon::Repair => {
                "M4 10.2 L10.2 4 A3.35 0 1 14.94 4 L16 5.06 A3.35 0 1 16 9.8 L9.8 16 A3.35 0 1 5.06 16 L4 14.94 A3.35 0 1 4 10.2 Z \
                 M7.1 7.1 L12.9 12.9 M10 8.6 L10 8.7 M10 11.3 L10 11.4 M8.6 10 L8.7 10 M11.3 10 L11.4 10"
            }
            // A sheet with a pen on it.
            Icon::Edit => {
                "M15.5 11.5 L15.5 15.5 A1.5 0 1 14 17 L5 17 A1.5 0 1 3.5 15.5 L3.5 4.5 A1.5 0 1 5 3 L9 3 \
                 M7.5 12.5 L8.2 9.6 L14.6 3.2 A1.55 0 1 16.8 5.4 L10.4 11.8 Z"
            }
            Icon::Pointer => "M5 3 L5 15.5 L8.3 12.4 L10.4 17 L12.6 16 L10.5 11.5 L15 11.2 Z",
            Icon::Text => "M4 6.2 L4 4 L16 4 L16 6.2 M10 4 L10 16 M7.8 16 L12.2 16",
            // A marker, and the line that it leaves.
            Icon::Highlight => {
                "M7 10.2 L12.6 3.6 L16.6 7 L11 13.6 Z M7 10.2 L6 13.4 L7.4 14.6 L11 13.6 M3 17 L13 17"
            }
            Icon::Rectangle => "M3 5 L17 5 L17 15 L3 15 Z",
            Icon::Ellipse => {
                "M10 4.5 C14 4.5 17 6.9 17 10 C17 13.1 14 15.5 10 15.5 C6 15.5 3 13.1 3 10 C3 6.9 6 4.5 10 4.5 Z"
            }
            Icon::Line => "M4 16 L16 4",
            Icon::Arrow => "M4 16 L16 4 M9.5 4 L16 4 L16 10.5",
            Icon::Ink => {
                "M3 14.5 C4.5 7 8 4 9 6 C10 8 5.5 13.5 8 14.5 C10.5 15.5 12 8.5 13.5 9 C15 9.5 12.5 14 14.5 14.2 C15.5 14.3 16.4 13.4 17 12.5"
            }
            // Three lines with something to slide on each.
            Icon::Properties => {
                "M3 5.5 L11 5.5 M15 5.5 L17 5.5 M13 3.5 A2 0 1 13 7.5 A2 0 1 13 3.5 Z \
                 M3 14.5 L5 14.5 M9 14.5 L17 14.5 M7 12.5 A2 0 1 7 16.5 A2 0 1 7 12.5 Z"
            }
            // Two lines for its thicker side.
            Icon::Bold => {
                "M6 3.5 L11 3.5 A3 0 1 11 9.7 L6 9.7 Z M6 9.7 L12 9.7 A3.4 0 1 12 16.5 L6 16.5 Z \
                 M7.3 3.5 L7.3 16.5"
            }
            Icon::Italic => "M8.5 4 L14.5 4 M5.5 16 L11.5 16 M11.8 4 L8.2 16",
            Icon::AlignLeft => "M3 5 L17 5 M3 10 L11 10 M3 15 L14 15",
            Icon::AlignCenter => "M3 5 L17 5 M6 10 L14 10 M4.5 15 L15.5 15",
            Icon::AlignRight => "M3 5 L17 5 M9 10 L17 10 M6 15 L17 15",
            Icon::Minus => "M3.8 10 L16.2 10",
            Icon::Search => "M8.7 3.5 A5.2 0 1 8.7 13.9 A5.2 0 1 8.7 3.5 Z M12.5 12.5 L16.7 16.7",
            Icon::Check => "M4 10.6 L8 14.6 L16 6",
            Icon::Add => "M10 3.8 L10 16.2 M3.8 10 L16.2 10",
            Icon::More => {
                "M4.4 9.5 A0.5 0 1 4.4 10.5 A0.5 0 1 4.4 9.5 Z M10 9.5 A0.5 0 1 10 10.5 A0.5 0 1 10 9.5 Z \
                 M15.6 9.5 A0.5 0 1 15.6 10.5 A0.5 0 1 15.6 9.5 Z"
            }
            Icon::Back => "M12 4.5 L6.5 10 L12 15.5",
            Icon::Down => "M5 7.8 L10 12.8 L15 7.8",
            Icon::Up => "M5 12.2 L10 7.2 L15 12.2",
            Icon::Close => "M5 5 L15 15 M15 5 L5 15",
            Icon::Eye => {
                "M2.2 10 C4.4 6.4 7 4.8 10 4.8 C13 4.8 15.6 6.4 17.8 10 C15.6 13.6 13 15.2 10 15.2 C7 15.2 4.4 13.6 2.2 10 Z \
                 M10 7.6 A2.4 0 1 10 12.4 A2.4 0 1 10 7.6 Z"
            }
            Icon::EyeClosed => {
                "M2.2 10 C4.4 6.4 7 4.8 10 4.8 C13 4.8 15.6 6.4 17.8 10 C15.6 13.6 13 15.2 10 15.2 C7 15.2 4.4 13.6 2.2 10 Z \
                 M10 7.6 A2.4 0 1 10 12.4 A2.4 0 1 10 7.6 Z M3.5 16.5 L16.5 3.5"
            }
            Icon::Folder => {
                "M4 4 L7.6 4 L9.4 6 L16 6 A1.5 0 1 17.5 7.5 L17.5 14.5 A1.5 0 1 16 16 L4 16 A1.5 0 1 2.5 14.5 L2.5 5.5 A1.5 0 1 4 4 Z"
            }
            Icon::Lock => {
                "M6 9 L14 9 A1.5 0 1 15.5 10.5 L15.5 15.5 A1.5 0 1 14 17 L6 17 A1.5 0 1 4.5 15.5 L4.5 10.5 A1.5 0 1 6 9 Z \
                 M6.8 9 L6.8 6.2 A3.2 0 1 13.2 6.2 L13.2 9 M10 12 L10 14"
            }
            Icon::Warning => {
                "M8.7 3.7 A1.5 0 1 11.3 3.7 L17.5 14.6 A1.5 0 1 16.2 16.8 L3.8 16.8 A1.5 0 1 2.5 14.6 Z \
                 M10 7.8 L10 11.4 M10 13.9 L10 14"
            }
            Icon::Info => {
                "M10 2.7 A7.3 0 1 10 17.3 A7.3 0 1 10 2.7 Z M10 9.3 L10 13.6 M10 6.4 L10 6.5"
            }
            Icon::Signature => {
                "M3 13.2 C5.6 11.4 8.6 6.6 7.4 4.8 C6.2 3.2 4.6 7.6 5.8 11 C6.8 13.8 8.6 11.6 9.4 9.6 \
                 C9 12.4 10.4 12.6 11.6 10.6 C11.8 12.6 13.6 12.2 17 10.8 M3 16.6 L17 16.6"
            }
            Icon::Question => {
                "M10 2.7 A7.3 0 1 10 17.3 A7.3 0 1 10 2.7 Z \
                 M7.8 8 C7.8 5.2 12.3 5.4 12.2 8 C12.1 9.7 10 9.8 10 11.6 M10 14.2 L10 14.3"
            }
            Icon::Cut => {
                "M5 3.8 A2.2 0 1 5 8.2 A2.2 0 1 5 3.8 Z M5 11.8 A2.2 0 1 5 16.2 A2.2 0 1 5 11.8 Z \
                 M6.9 7.2 L17 14 M6.9 12.8 L17 6"
            }
            Icon::Undo => {
                "M7 4.5 L3.5 8 L7 11.5 M3.5 8 L12 8 C14.8 8 16.5 9.8 16.5 12 C16.5 14.2 14.8 16 12 16 L8 16"
            }
            Icon::Redo => {
                "M13 4.5 L16.5 8 L13 11.5 M16.5 8 L8 8 C5.2 8 3.5 9.8 3.5 12 C3.5 14.2 5.2 16 8 16 L12 16"
            }
            Icon::TurnLeft => "M4.2 3.8 L4.2 7.8 L8.2 7.8 M4.38 7.68 A6.2 1 1 4.63 13.4",
            Icon::TurnRight => "M15.8 3.8 L15.8 7.8 L11.8 7.8 M15.62 7.68 A6.2 1 0 15.37 13.4",
            // Two sheets, one behind the other.
            Icon::Copy => {
                "M8.5 3 L15.5 3 A1.5 0 1 17 4.5 L17 11.5 A1.5 0 1 15.5 13 L8.5 13 A1.5 0 1 7 11.5 L7 4.5 A1.5 0 1 8.5 3 Z \
                 M4.3 7 A1.5 0 0 3 8.5 L3 15.5 A1.5 0 0 4.5 17 L11.5 17 A1.5 0 0 13 15.7"
            }
            Icon::Bin => {
                "M3.5 5.5 L16.5 5.5 M7.5 5.5 L7.5 3 L12.5 3 L12.5 5.5 M5 5.5 L5.9 17 L14.1 17 L15 5.5 \
                 M8.6 8.5 L8.6 14 M11.4 8.5 L11.4 14"
            }
            Icon::Reset => "M3.5 4.5 L3.5 15.5 M10.3 5.7 L6 10 L10.3 14.3 M6 10 L17 10",
            Icon::Page => {
                "M6 3 L11.5 3 L15.5 7 L15.5 15.5 A1.5 0 1 14 17 L6 17 A1.5 0 1 4.5 15.5 L4.5 4.5 A1.5 0 1 6 3 Z \
                 M11.5 3 L11.5 7 L15.5 7"
            }
        }
    }

    pub fn steps(self) -> Vec<Step> {
        parse(self.path()).expect("tested")
    }
}

/// A piece of a drawing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Move(Point),
    Line(Point),
    Curve(Point, Point, Point),
    /// The shorter arc of a circle to a point.
    Arc {
        radius: f32,
        is_large: bool,
        is_clockwise: bool,
        to: Point,
    },
    Close,
}

fn parse(path: &str) -> Option<Vec<Step>> {
    let mut words = Vec::new();
    for word in path.split_whitespace() {
        match word.chars().next()? {
            letter if letter.is_ascii_alphabetic() => {
                words.push(&word[..1]);
                if word.len() > 1 {
                    words.push(&word[1..]);
                }
            }
            _ => words.push(word),
        }
    }
    let mut steps = Vec::new();
    let mut words = words.into_iter();
    while let Some(letter) = words.next() {
        let mut number = || words.next()?.parse::<f32>().ok();
        steps.push(match letter {
            "M" => Step::Move(point(number()?, number()?)),
            "L" => Step::Line(point(number()?, number()?)),
            "C" => Step::Curve(
                point(number()?, number()?),
                point(number()?, number()?),
                point(number()?, number()?),
            ),
            "A" => Step::Arc {
                radius: number()?,
                is_large: number()? != 0.0,
                is_clockwise: number()? != 0.0,
                to: point(number()?, number()?),
            },
            "Z" => Step::Close,
            _ => return None,
        });
    }
    Some(steps)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_drawing_is_right_and_inside_its_square() {
        for icon in Icon::ALL {
            let steps = parse(icon.path()).unwrap_or_else(|| panic!("{icon:?}"));
            assert!(matches!(steps[0], Step::Move(_)), "{icon:?}");
            for step in steps {
                let points = match step {
                    Step::Move(to) | Step::Line(to) | Step::Arc { to, .. } => vec![to],
                    Step::Curve(a, b, to) => vec![a, b, to],
                    Step::Close => vec![],
                };
                for at in points {
                    let is_inside = |v: f32| (1.0..=SIDE - 1.0).contains(&v);
                    assert!(is_inside(at.x) && is_inside(at.y), "{icon:?} {at:?}");
                }
            }
        }
    }

    #[test]
    fn what_is_wrong_is_not_drawn() {
        assert_eq!(parse("M1 2 L3"), None);
        assert_eq!(parse("Q1 2"), None);
        assert_eq!(parse("M1 2 Z").unwrap().len(), 2);
    }
}
