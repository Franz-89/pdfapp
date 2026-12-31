//! Finds which of many boxes are near another one, without looking at all of them each time.

use std::collections::HashMap;

use pdfapp_page::Rect;

use super::ink;

/// The side of a cell, in points: some words of a text.
const CELL: f64 = 48.0;

/// A box in more cells than this is looked at each time.
const MOST_CELLS: i64 = 64;

/// Boxes, each with something of its own.
pub struct Near<T> {
    all: Vec<(Rect, T)>,
    cells: HashMap<(i64, i64), Vec<u32>>,
    large: Vec<u32>,
}

impl<T> FromIterator<(Rect, T)> for Near<T> {
    fn from_iter<I: IntoIterator<Item = (Rect, T)>>(boxes: I) -> Near<T> {
        let mut near = Near {
            all: Vec::new(),
            cells: HashMap::new(),
            large: Vec::new(),
        };
        for (around, what) in boxes {
            let index = near.all.len() as u32;
            match cells(around) {
                Some(cells) => {
                    cells.for_each(|cell| near.cells.entry(cell).or_default().push(index))
                }
                None => near.large.push(index),
            }
            near.all.push((around, what));
        }
        near
    }
}

/// `None` when they are too many.
fn cells(around: Rect) -> Option<impl Iterator<Item = (i64, i64)>> {
    let cell = |at: f64| (at / CELL).floor() as i64;
    let (left, right) = (cell(around.left), cell(around.right));
    let (top, bottom) = (cell(around.top), cell(around.bottom));
    let wide = right.checked_sub(left)?.checked_add(1)?;
    let high = bottom.checked_sub(top)?.checked_add(1)?;
    let is_small = wide.checked_mul(high)? <= MOST_CELLS;
    is_small.then(|| (left..=right).flat_map(move |x| (top..=bottom).map(move |y| (x, y))))
}

impl<T> Near<T> {
    /// Those that have something in common with a box. One can come more than once.
    pub fn to(&self, around: Rect) -> impl Iterator<Item = &(Rect, T)> {
        let in_cells: Vec<u32> = match cells(around) {
            Some(cells) => {
                let lists = cells.filter_map(|cell| self.cells.get(&cell));
                lists.flatten().chain(&self.large).copied().collect()
            }
            None => (0..self.all.len() as u32).collect(),
        };
        let all = in_cells.into_iter().map(|index| &self.all[index as usize]);
        all.filter(move |(one, _)| ink::meet(*one, around))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_near_is_found_wherever_it_is() {
        let mut last = 5_u32;
        let mut random = move |below: u32| {
            last = last.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            f64::from((last >> 8) % below)
        };
        let mut some = move || {
            let (x, y) = (random(900) - 300.0, random(900) - 300.0);
            let large = if random(9) == 0.0 { 40.0 } else { 1.0 };
            Rect::new(
                x,
                y,
                x + 1.0 + random(60) * large,
                y + 1.0 + random(60) * large,
            )
        };
        let all: Vec<Rect> = (0..300).map(|_| some()).collect();
        let near: Near<usize> = all.iter().copied().zip(0..).collect();
        for _ in 0..300 {
            let around = some();
            let mut found: Vec<usize> = near.to(around).map(|(_, index)| *index).collect();
            found.sort_unstable();
            found.dedup();
            let expected = (0..all.len()).filter(|&index| ink::meet(all[index], around));
            assert_eq!(found, expected.collect::<Vec<_>>());
        }
    }
}
