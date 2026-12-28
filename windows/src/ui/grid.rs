//! Many things of the same size, one beside the other, of which only the visible ones are made.
//!
//! A [`Grid`] knows its things only by their keys: what they look like is asked to the app, one
//! by one, with [`App::cell`](super::App::cell). [`GridPlan`] says where each one is.

use std::collections::{BTreeSet, HashMap};
use std::ops::Range;
use std::rc::Rc;

use pdfapp_desk::{PageLayout, Place};

use super::geometry::{Point, Rect, Size, point, rect, size};
use super::layout::metrics::Metrics;

/// What is in a grid, in order. Shared, because it is made once and read at every drawing.
#[derive(Debug, Default)]
pub struct Keys {
    list: Vec<u32>,
    places: HashMap<u32, usize>,
}

impl Keys {
    /// The keys must be different.
    pub fn new(list: Vec<u32>) -> Rc<Keys> {
        let places: HashMap<u32, usize> = list.iter().copied().zip(0..).collect();
        debug_assert_eq!(places.len(), list.len(), "two things with the same key");
        Rc::new(Keys { list, places })
    }

    pub fn list(&self) -> &[u32] {
        &self.list
    }

    pub fn len(&self) -> usize {
        self.list.len()
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn at(&self, position: usize) -> Option<u32> {
        self.list.get(position).copied()
    }

    pub fn position(&self, key: u32) -> Option<usize> {
        self.places.get(&key).copied()
    }
}

#[derive(Clone, Debug)]
pub struct Grid {
    pub keys: Rc<Keys>,
    pub selected: Rc<BTreeSet<u32>>,
    pub sheets: Sheets,
    pub dragging: Dragging,
    /// A click and an arrow, without other keys, select where they go. Otherwise they only move the
    /// keyboard, a click beside changes nothing, and the space bar adds and takes away.
    pub plain_selects: bool,
}

/// How large the sheets are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sheets {
    /// As large as they can be while all of them are visible.
    Fit {
        /// Height for width of the tallest one.
        aspect: f32,
    },
    /// The pages of a document, as wide as the person wants: see [`PageLayout`].
    Pages {
        width: u32,
        /// Height for width of the tallest one, when it is known.
        tallest: Option<f64>,
        /// There is a line under the numbers.
        has_details: bool,
    },
}

/// What happens to the things of a grid that are dragged with the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dragging {
    Nothing,
    Moves,
    /// With Ctrl they stay, and copies of them go.
    MovesOrCopies,
    /// Where things are only chosen, a rectangle that selects can start on them too.
    Selects,
}

impl Dragging {
    pub fn moves(self) -> bool {
        matches!(self, Dragging::Moves | Dragging::MovesOrCopies)
    }
}

impl PartialEq for Grid {
    fn eq(&self, other: &Grid) -> bool {
        Rc::ptr_eq(&self.keys, &other.keys)
            && self.selected == other.selected
            && self.sheets == other.sheets
            && self.dragging == other.dragging
            && self.plain_selects == other.plain_selects
    }
}

/// The room around a sheet.
pub const PADDING: f32 = 10.0;
/// Around all of them.
pub const MARGIN: f32 = 16.0;
const LARGEST: f32 = 280.0;
const SMALLEST: f32 = 124.0;
/// Height of the sheets for their width: from slides to portrait pages.
const ASPECTS: (f32, f32) = (0.7, 1.25);

/// Where the things of a grid go.
///
/// Positions are from the top of the content, before scrolling.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GridPlan {
    pub count: usize,
    pub columns: usize,
    /// A sheet with the words under it and the room around.
    pub cell: Size,
    /// From the start of one to the start of the next. It is never less than a cell.
    pub pitch: Size,
    pub origin: Point,
    pub height: f32,
    /// The room under the sheets, for the words.
    pub caption: f32,
}

impl GridPlan {
    pub fn new(count: usize, room: Size, grid: &Grid, metrics: &Metrics) -> GridPlan {
        match grid.sheets {
            Sheets::Fit { aspect } => GridPlan::fit(count, room, aspect, metrics),
            Sheets::Pages {
                width,
                tallest,
                has_details,
            } => {
                let layout = PageLayout::new(room.width as u32, width, tallest);
                let caption = metrics.page_caption(has_details);
                GridPlan::pages(count, room, layout, caption)
            }
        }
    }

    /// As large as they can be while all of them are visible, down to a size that can still be
    /// read; from there on the grid scrolls.
    fn fit(count: usize, room: Size, aspect: f32, metrics: &Metrics) -> GridPlan {
        let caption = metrics.caption();
        // Larger words need more room to be read.
        let smallest = SMALLEST * (1.0 + (metrics.text_scale - 1.0) * 0.6);
        let smallest = (smallest / 4.0).round() * 4.0;
        let aspect = aspect.clamp(ASPECTS.0, ASPECTS.1);
        let width = (room.width - 2.0 * MARGIN).max(1.0);
        let height = (room.height - 2.0 * MARGIN).max(1.0);
        let cell = |side: f32| {
            size(
                side + 2.0 * PADDING,
                (side * aspect).round() + 2.0 * PADDING + caption,
            )
        };
        let columns = |cell: Size| ((width / cell.width) as usize).max(1);
        let rows = |columns: usize| count.div_ceil(columns);
        let mut side = LARGEST;
        while side > smallest {
            let cell = cell(side);
            if cell.width <= width && rows(columns(cell)) as f32 * cell.height <= height {
                break;
            }
            side -= 4.0;
        }
        let cell = cell(side);
        let columns = columns(cell).min(count.max(1));
        let block = size(
            columns as f32 * cell.width,
            rows(columns) as f32 * cell.height,
        );
        // A little above the middle looks more centred than the middle.
        let free = (height - block.height).max(0.0);
        GridPlan {
            count,
            columns,
            cell,
            pitch: cell,
            origin: point(
                ((room.width - block.width) / 2.0).round().max(0.0),
                (MARGIN + free * 0.42).round(),
            ),
            height: (block.height + 2.0 * MARGIN).max(room.height),
            caption,
        }
    }

    fn pages(count: usize, room: Size, layout: PageLayout, caption: f32) -> GridPlan {
        let (width, height) = (layout.width as f32, layout.height as f32);
        let (columns, gap) = (layout.columns as usize, layout.gap as f32);
        let cell = size(width + 2.0 * PADDING, height + 2.0 * PADDING + caption);
        let rows = count.div_ceil(columns);
        GridPlan {
            count,
            columns,
            cell,
            pitch: size(width + gap, cell.height),
            origin: point((gap - PADDING).max(0.0), MARGIN / 2.0),
            height: (rows as f32 * cell.height + MARGIN).max(room.height),
            caption,
        }
    }

    /// Of the sheets.
    pub fn sheet(&self) -> Size {
        size(
            (self.cell.width - 2.0 * PADDING).max(0.0),
            (self.cell.height - 2.0 * PADDING - self.caption).max(0.0),
        )
    }

    /// Between two sheets beside each other.
    pub fn between(&self) -> f32 {
        self.pitch.width - self.sheet().width
    }

    pub fn place(&self, index: usize) -> Rect {
        let (row, column) = (index / self.columns.max(1), index % self.columns.max(1));
        rect(
            self.origin.x + column as f32 * self.pitch.width,
            self.origin.y + row as f32 * self.pitch.height,
            self.cell.width,
            self.cell.height,
        )
    }

    /// Whole rows, those that are between two heights.
    pub fn rows_between(&self, top: f32, bottom: f32) -> Range<usize> {
        if self.count == 0 || bottom <= self.origin.y {
            return 0..0;
        }
        let row = |y: f32| ((y - self.origin.y) / self.pitch.height).max(0.0) as usize;
        let first = row(top) * self.columns;
        let last = ((row(bottom) + 1) * self.columns).min(self.count);
        first.min(last)..last
    }

    /// Those that a rectangle touches, without the room between one and the other.
    pub fn touched(&self, area: Rect) -> impl Iterator<Item = usize> + '_ {
        self.rows_between(area.y, area.bottom())
            .filter(move |&index| {
                let place = self.place(index).inset(PADDING / 2.0);
                area.x < place.right()
                    && area.right() > place.x
                    && area.y < place.bottom()
                    && area.bottom() > place.y
            })
    }

    /// A thing with half of what is between it and those beside it, where the mark of a gap goes.
    fn wide_place(&self, index: usize) -> Place {
        let cell = self.place(index);
        let beside = (self.pitch.width - self.cell.width) / 2.0;
        Place {
            index: index as u32,
            x: cell.x - beside,
            y: cell.y,
            width: self.pitch.width,
            height: cell.height,
        }
    }

    /// The place between two things nearest to a point.
    pub fn gap(&self, at: Point) -> Gap {
        let rows = self.count.div_ceil(self.columns.max(1));
        let bottom = self.origin.y + rows as f32 * self.pitch.height;
        let y = at.y.max(self.origin.y + 1.0).min(bottom - 1.0);
        let row = self.rows_between(y, y);
        let places: Vec<Place> = row.clone().map(|index| self.wide_place(index)).collect();
        let position = match pdfapp_desk::gap(&places, at.x, at.y) {
            Some(gap) => gap.index as usize,
            None => 0,
        };
        Gap {
            position,
            is_after: position > 0 && position == row.end,
        }
    }

    /// Where the line that shows a gap goes.
    pub fn mark(&self, gap: Gap) -> Rect {
        let Gap { position, is_after } = gap;
        let beside = self.wide_place(if is_after { position - 1 } else { position });
        let x = beside.x + if is_after { beside.width } else { 0.0 };
        rect(
            x - 5.0,
            beside.y + 2.0,
            10.0,
            (beside.height - self.caption - 2.0).max(0.0),
        )
    }

    /// Reached from another with an arrow.
    pub fn neighbour(&self, index: usize, towards: Towards) -> usize {
        let last = self.count.saturating_sub(1);
        let columns = self.columns.max(1);
        match towards {
            Towards::Left => index.saturating_sub(1),
            Towards::Right => (index + 1).min(last),
            Towards::Up => index.checked_sub(columns).unwrap_or(index),
            // Under the last row there may still be a shorter one.
            Towards::Down if index / columns == last / columns => index,
            Towards::Down => (index + columns).min(last),
            Towards::Rows(rows) => {
                let row = (index / columns).saturating_add_signed(rows);
                let to = row.min(last / columns) * columns + index % columns;
                to.min(last)
            }
        }
    }
}

/// Between two things of a grid.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Gap {
    /// Of the thing after it: from 0, before the first, to how many there are.
    pub position: usize,
    /// Beside the thing before it: at the end of a row, and not at the start of the next.
    pub is_after: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Towards {
    Left,
    Right,
    Up,
    Down,
    /// So many rows lower, or higher when negative.
    Rows(isize),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(sheets: Sheets) -> Grid {
        Grid {
            keys: Rc::default(),
            selected: Rc::default(),
            sheets,
            dragging: Dragging::Moves,
            plain_selects: true,
        }
    }

    /// With pages of paper as wide as this.
    fn pages(count: usize, width: u32) -> GridPlan {
        let sheets = Sheets::Pages {
            width,
            tallest: Some(1.414),
            has_details: true,
        };
        let room = size(660.0, 560.0);
        GridPlan::new(count, room, &grid(sheets), &Metrics::default())
    }

    fn plan(count: usize, width: f32, height: f32) -> GridPlan {
        let sheets = Sheets::Fit { aspect: 1.25 };
        let room = size(width, height);
        GridPlan::new(count, room, &grid(sheets), &Metrics::default())
    }

    #[test]
    fn few_things_are_large_and_in_the_middle() {
        let one = plan(1, 640.0, 560.0);
        assert_eq!(one.columns, 1);
        assert!(one.cell.width > 280.0, "{one:?}");
        let place = one.place(0);
        assert!((place.center().x - 320.0).abs() <= 1.0);
        assert_eq!(one.height, 560.0);
    }

    #[test]
    fn all_are_visible_while_they_can_be_read() {
        for count in [2, 3, 5, 8] {
            let plan = plan(count, 640.0, 560.0);
            assert_eq!(plan.height, 560.0, "{count}");
            assert!(plan.place(count - 1).bottom() <= 560.0, "{count}");
        }
        let many = plan(300, 640.0, 560.0);
        assert_eq!(many.cell.width, SMALLEST + 2.0 * PADDING);
        assert!(many.height > 10_000.0);
        assert!(many.place(many.columns - 1).right() <= 640.0);
    }

    #[test]
    fn a_narrow_room_has_one_column() {
        let plan = plan(3, 90.0, 300.0);
        assert_eq!(plan.columns, 1);
        assert!(plan.origin.x >= 0.0);
    }

    #[test]
    fn only_the_rows_in_sight() {
        let plan = plan(5000, 640.0, 560.0);
        let columns = plan.columns;
        let first = plan.rows_between(0.0, 560.0);
        assert_eq!(first.start, 0);
        assert!(first.len() < 30, "{first:?}");
        let row = plan.cell.height;
        let middle = plan.rows_between(100.0 * row, 101.5 * row);
        assert!(middle.contains(&(100 * columns)));
        assert_eq!(middle.start % columns, 0);
        let end = plan.rows_between(plan.height - 10.0, plan.height + 900.0);
        assert_eq!(end.end, 5000);
        assert_eq!(super::GridPlan::default().rows_between(0.0, 100.0), 0..0);
    }

    #[test]
    fn a_gap_is_the_nearest_one() {
        let plan = plan(7, 640.0, 560.0);
        let (first, second) = (plan.place(0), plan.place(1));
        let gap = |x: f32, y: f32| plan.gap(point(x, y)).position;
        assert_eq!(gap(first.x + 5.0, first.center().y), 0);
        assert_eq!(gap(second.x - 5.0, first.center().y), 1);
        assert_eq!(gap(0.0, -50.0), 0);
        assert_eq!(gap(9000.0, 9000.0), 7);
        assert_eq!(GridPlan::default().gap(point(4.0, 4.0)), Gap::default());
        // The mark is beside the last one, and at the end of a row it stays there.
        let mark = |x: f32, y: f32| plan.mark(plan.gap(point(x, y))).center();
        assert_eq!(mark(9000.0, 9000.0).x, plan.place(6).right());
        let end = plan.place(plan.columns - 1);
        assert_eq!(gap(end.right(), end.center().y), plan.columns);
        assert_eq!(mark(end.right(), end.center().y).x, end.right());
        assert!(mark(end.right(), end.center().y).y < end.bottom());
    }

    #[test]
    fn pages_are_spread_over_the_room() {
        let plan = pages(30, 122);
        assert_eq!((plan.columns, plan.sheet().width), (4, 122.0));
        // The same room at the two ends as between them.
        let sheet = |index: usize| plan.place(index).inset(PADDING);
        assert_eq!(sheet(0).x, plan.between());
        assert_eq!(sheet(1).x - sheet(0).right(), plan.between());
        assert!((660.0 - sheet(3).right() - plan.between()).abs() < 5.0);
        // They stay in their columns also when they are few.
        assert_eq!(pages(1, 122).place(0), plan.place(0));
        assert!(pages(30, 84).columns > 4);
        assert_eq!(pages(30, 420).columns, 1);
    }

    #[test]
    fn the_mark_is_in_the_middle_between_two_pages() {
        let plan = pages(30, 122);
        let (first, second) = (plan.place(0), plan.place(1));
        let gap = plan.gap(point(second.x + 4.0, second.center().y));
        assert_eq!(gap.position, 1);
        let middle = (first.right() + second.x) / 2.0;
        assert!((plan.mark(gap).center().x - middle).abs() < 0.01);
        // At the end of a row it stays there, and at the start of the next it goes there.
        let end = plan.gap(point(650.0, first.center().y));
        let start = plan.gap(point(5.0, plan.place(4).center().y));
        assert_eq!((end.position, start.position), (4, 4));
        assert!(plan.mark(end).y < plan.mark(start).y);
        assert!(plan.mark(end).x > plan.mark(start).x);
    }

    #[test]
    fn arrows_reach_the_neighbours() {
        let plan = plan(300, 640.0, 560.0);
        let columns = plan.columns;
        assert_eq!(plan.neighbour(0, Towards::Left), 0);
        assert_eq!(plan.neighbour(0, Towards::Up), 0);
        assert_eq!(plan.neighbour(0, Towards::Down), columns);
        assert_eq!(plan.neighbour(299, Towards::Right), 299);
        assert_eq!(plan.neighbour(299, Towards::Down), 299);
        assert_eq!(plan.neighbour(1, Towards::Rows(3)), 3 * columns + 1);
        assert_eq!(
            plan.neighbour(1, Towards::Rows(9999)) / columns,
            299 / columns
        );
        assert_eq!(plan.neighbour(columns, Towards::Rows(-9)), 0);
    }

    #[test]
    fn a_rectangle_touches_what_it_crosses() {
        let plan = plan(8, 640.0, 560.0);
        let (a, b) = (plan.place(0).center(), plan.place(1).center());
        let touched: Vec<usize> = plan.touched(rect(a.x, a.y, b.x - a.x, 4.0)).collect();
        assert_eq!(touched, [0, 1]);
        assert_eq!(plan.touched(rect(0.0, 0.0, 3.0, 3.0)).count(), 0);
        assert_eq!(plan.touched(rect(0.0, 0.0, 900.0, 900.0)).count(), 8);
    }

    #[test]
    fn keys_know_their_position() {
        let keys = Keys::new(vec![7, 3, 9]);
        assert_eq!(keys.position(9), Some(2));
        assert_eq!(keys.position(4), None);
        assert_eq!((keys.at(1), keys.at(3)), (Some(3), None));
    }
}
