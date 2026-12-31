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
    /// What was added first is above what was added last.
    Order,
    /// All that is on the page is one pixel away.
    Page,
    /// Of a part of the window that is drawn again, what is near its sides stays as it was.
    Short,
}

/// How far a colour is from the right one, in levels of 256, and a thing in pixels.
pub const LEVELS: u8 = 3;
pub const PIXELS: f32 = 2.0;
/// How much of a part is left out on each side, in the units of the window.
pub const SIDE: f32 = 12.0;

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
            Fault::Page,
            Fault::Short,
        ];
        number.checked_sub(1).and_then(|at| all.get(at)).copied()
    }

    /// The marks of a page as this fault would draw them.
    pub fn on(self, marks: &mut Vec<&Mark>) {
        let is_object = |mark: &&Mark| matches!(mark, Mark::Object { .. });
        match self {
            Fault::Missing => {
                if let Some(last) = marks.iter().rposition(is_object) {
                    marks.remove(last);
                }
            }
            Fault::Order => {
                let places = (0..marks.len()).filter(|at| is_object(&marks[*at]));
                let places: Vec<usize> = places.collect();
                let half = places.len() / 2;
                for (one, other) in places.iter().zip(places.iter().rev()).take(half) {
                    marks.swap(*one, *other);
                }
            }
            Fault::Covers | Fault::Color | Fault::Moved | Fault::Page | Fault::Short => {}
        }
    }
}
