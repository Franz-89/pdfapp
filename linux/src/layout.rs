//! Where the documents go on the desk. They are as large as they can be while all of them are
//! visible, down to a size that is still readable; from there on the desk scrolls.

/// The width of a sheet.
const LARGEST: i32 = 300;
const SMALLEST: i32 = 124;
/// Around the sheet and its words.
pub const PADDING: i32 = 10;
/// Around all the documents.
const MARGIN: i32 = 16;
/// Height of the sheets for their width: from slides to portrait pages.
const ASPECTS: (f64, f64) = (0.7, 1.25);

/// The size of the documents, and the space around all of them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Fit {
    /// The room for a sheet.
    pub width: i32,
    pub height: i32,
    pub columns: u32,
    pub left: i32,
    pub top: i32,
}

/// `aspect` is the height of the tallest page for its width, `words` the height of what is
/// written under each sheet, `text` how large the text of the system is, from 1.
pub fn fit(count: usize, (width, height): (i32, i32), aspect: f64, words: i32, text: f64) -> Fit {
    // Larger words need more room to be read.
    let smallest = (f64::from(SMALLEST) * text.clamp(1.0, 1.6)) as i32;
    let aspect = aspect.clamp(ASPECTS.0, ASPECTS.1);
    let count = count.max(1) as i32;
    let room = (width - 2 * MARGIN).max(1);
    let cell = |side: i32| {
        let sheet = (f64::from(side) * aspect).round() as i32;
        (side + 2 * PADDING, sheet + 2 * PADDING + words)
    };
    let columns = |side: i32| (room / cell(side).0).clamp(1, count);
    let block = |side: i32| (count + columns(side) - 1) / columns(side) * cell(side).1;

    let mut side = LARGEST;
    let fits = |side: i32| cell(side).0 <= room && block(side) <= height - 2 * MARGIN;
    while side > smallest && !fits(side) {
        side -= 4;
    }
    let side = side.max(smallest).min((room - 2 * PADDING).max(1));
    // A little above the middle looks more centred than the middle.
    let free = (height - 2 * MARGIN - block(side)).max(0);
    Fit {
        width: side,
        height: cell(side).1 - 2 * PADDING - words,
        columns: columns(side) as u32,
        left: ((width - columns(side) * cell(side).0) / 2).max(0),
        top: match free {
            // It scrolls: the space is that of the documents.
            0 => 0,
            free => MARGIN + (f64::from(free) * 0.42) as i32,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DESK: (i32, i32) = (660, 590);
    const WORDS: i32 = 74;

    fn width_of(fit: Fit) -> i32 {
        fit.columns as i32 * (fit.width + 2 * PADDING)
    }

    #[test]
    fn one_document_is_large_and_centred() {
        let fit = fit(1, DESK, 1.25, WORDS, 1.0);
        assert_eq!((fit.width, fit.columns), (300, 1));
        assert_eq!(fit.left, (660 - 320) / 2);
        assert!(fit.top > MARGIN);
    }

    #[test]
    fn documents_shrink_to_be_all_in_sight() {
        let mut before = fit(1, DESK, 1.25, WORDS, 1.0);
        for count in 2..=12 {
            let now = fit(count, DESK, 1.25, WORDS, 1.0);
            assert!(now.width <= before.width, "{count}");
            let rows = (count as i32 + now.columns as i32 - 1) / now.columns as i32;
            if now.width > SMALLEST {
                assert!(
                    rows * (now.height + 2 * PADDING + WORDS) <= DESK.1,
                    "{count}"
                );
            }
            assert!(width_of(now) <= DESK.0);
            before = now;
        }
    }

    #[test]
    fn many_documents_scroll_at_the_smallest_size() {
        let fit = fit(300, DESK, 1.25, WORDS, 1.0);
        assert_eq!((fit.width, fit.columns, fit.top), (SMALLEST, 4, 0));
    }

    #[test]
    fn larger_words_have_more_room() {
        let fit = fit(300, DESK, 1.25, WORDS, 1.6);
        assert_eq!((fit.width, fit.columns), (198, 2));
    }

    #[test]
    fn a_desk_with_no_room_still_has_a_column() {
        let fit = fit(3, (100, 80), 2.0, WORDS, 1.0);
        assert_eq!(fit.columns, 1);
        assert!(fit.width > 0 && fit.left >= 0);
    }
}
