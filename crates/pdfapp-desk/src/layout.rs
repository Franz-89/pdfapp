//! Where things are in a grid: plain sums, in the points of the screen, for the apps to place
//! what they draw.

use std::ops::RangeInclusive;

/// How the pages are laid out: sheets as wide as the person wants, in as many columns as there is
/// room for, with the same space on the left and on the right.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PageLayout {
    /// The room for a sheet.
    pub width: u32,
    pub height: u32,
    pub columns: u32,
    /// The space beside the first column, without [`GAP`](Self::GAP).
    pub left: u32,
}

impl PageLayout {
    /// How wide the pages can be.
    pub const WIDTHS: RangeInclusive<u32> = 84..=420;
    pub const USUAL_WIDTH: u32 = 122;
    /// Between two sheets of a row: the mark of a cut, and where dragged pages would go, must be
    /// seen there.
    pub const GAP: u32 = 20;
    /// Around all the pages, at least.
    const MARGIN: u32 = 14;
    /// Height of the sheets for their width: from slides to portrait pages. A taller page is
    /// narrower.
    const SHAPES: (f64, f64) = (0.7, 1.25);

    /// `room` is the width of the window left to the pages, `tallest` what
    /// [`Desk::tallest_page`](crate::Desk::tallest_page) says.
    pub fn new(room: u32, width: u32, tallest: Option<f64>) -> PageLayout {
        let shape = tallest.unwrap_or(Self::SHAPES.1);
        let shape = shape.clamp(Self::SHAPES.0, Self::SHAPES.1);
        // The space after the last column is not needed.
        let room_inside = room.saturating_sub(2 * Self::MARGIN);
        let width = width.min(room_inside).max(1);
        let columns = ((room_inside + Self::GAP) / (width + Self::GAP)).max(1);
        let taken = columns * (width + Self::GAP) - Self::GAP;
        PageLayout {
            width,
            height: (f64::from(width) * shape).round() as u32,
            columns,
            left: room.saturating_sub(taken) / 2,
        }
    }
}

/// Where something is in a grid now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub index: u32,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// A space between two places, or at an end of a row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gap {
    /// From 0, before the first.
    pub index: u32,
    pub x: f32,
    pub y: f32,
    pub height: f32,
}

/// The gap nearest to a point, among the places in sight.
pub fn gap(places: &[Place], x: f32, y: f32) -> Option<Gap> {
    let distance = |from: f32, length: f32, to: f32| (from - to).max(to - from - length).max(0.0);
    // The row first: a point beside the last place is about its row.
    let nearest = places.iter().min_by(|a, b| {
        let key = |place: &Place| {
            (
                distance(place.y, place.height, y),
                distance(place.x, place.width, x),
            )
        };
        let (a, b) = (key(a), key(b));
        a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1))
    })?;
    let is_after = x > nearest.x + nearest.width / 2.0;
    Some(Gap {
        index: nearest.index + u32::from(is_after),
        x: nearest.x + if is_after { nearest.width } else { 0.0 },
        y: nearest.y,
        height: nearest.height,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_many_columns_as_there_is_room_for() {
        let at = |room, width| {
            let layout = PageLayout::new(room, width, None);
            let taken = layout.columns * (layout.width + PageLayout::GAP) - PageLayout::GAP;
            assert!(taken + 2 * layout.left <= room.max(1));
            assert!(layout.left >= PageLayout::MARGIN || room < 40);
            (layout.width, layout.columns)
        };
        assert_eq!(at(660, 122), (122, 4));
        assert_eq!(at(660, 84), (84, 6));
        assert_eq!(at(660, 420), (420, 1));
        // Never wider than the window, and never nothing.
        assert_eq!(at(300, 420), (272, 1));
        assert_eq!(at(0, 122), (1, 1));
    }

    #[test]
    fn the_rows_follow_the_tallest_page() {
        let height = |tallest| PageLayout::new(660, 100, tallest).height;
        assert_eq!(height(Some(0.56)), 70);
        assert_eq!(height(Some(1.0)), 100);
        assert_eq!(height(Some(1.41)), 125);
        assert_eq!(height(None), 125);
    }

    /// Two rows of two, and one alone.
    fn places() -> Vec<Place> {
        (0..5)
            .map(|index| Place {
                index,
                x: (index % 2) as f32 * 100.0,
                y: (index / 2) as f32 * 200.0,
                width: 100.0,
                height: 200.0,
            })
            .collect()
    }

    #[test]
    fn the_gap_is_the_side_nearest_to_the_pointer() {
        let at = |x, y| gap(&places(), x, y).unwrap().index;
        assert_eq!(at(10.0, 10.0), 0);
        assert_eq!(at(90.0, 10.0), 1);
        assert_eq!(at(110.0, 250.0), 3);
        assert_eq!(at(-50.0, 250.0), 2);
        // Beside and below the last one.
        assert_eq!(at(500.0, 450.0), 5);
        assert_eq!(at(500.0, 900.0), 5);
        assert_eq!(gap(&[], 1.0, 1.0), None);
    }
}
