//! Mistakes made on purpose, in a debug build and when a test asks for them: a comparison of
//! pictures is worth something only if it notices them.

use pdfapp_desk::editor::Mark;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// What annotations and highlights tint covers what is under it.
    Covers,
    /// Every colour of what was added is three levels away.
    Color,
    /// The last thing added is two pixels away.
    Moved,
    /// The last thing added is not there.
    Missing,
    /// The first thing added is above the others.
    Order,
}

/// How far a colour is from the right one, in levels of 256, and a thing in pixels.
pub const LEVELS: u8 = 3;
pub const PIXELS: f32 = 2.0;

impl Fault {
    /// By the number that a test sends. Zero is none.
    #[cfg_attr(not(debug_assertions), expect(dead_code))]
    pub fn numbered(number: usize) -> Option<Fault> {
        let all = [
            Fault::Covers,
            Fault::Color,
            Fault::Moved,
            Fault::Missing,
            Fault::Order,
        ];
        number.checked_sub(1).and_then(|at| all.get(at)).copied()
    }

    /// The marks of a page as this fault would draw them.
    pub fn on(self, marks: &mut Vec<&Mark>) {
        let is_object = |mark: &&Mark| matches!(mark, Mark::Object { .. });
        let first = marks.iter().position(is_object);
        let last = marks.iter().rposition(is_object);
        if let (Some(first), Some(last)) = (first, last) {
            match self {
                Fault::Missing => {
                    marks.remove(last);
                }
                Fault::Order => {
                    let moved = marks.remove(first);
                    marks.insert(last, moved);
                }
                Fault::Covers | Fault::Color | Fault::Moved => {}
            }
        }
    }
}
