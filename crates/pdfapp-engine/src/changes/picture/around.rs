//! What is set around something in a content, to leave it and to come back.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use crate::content::{Operands, PageContent};

/// One thing that a content does to its state.
#[derive(Clone, Debug, PartialEq)]
pub enum Set {
    /// As it is written, in the bytes of the content.
    Written(Range<usize>),
    /// The same in other words, where the operator also paints or moves the text.
    Said(String),
    /// A path that crops: its operations, without the one that ends it.
    Crop(Range<u32>),
}

/// Sets kept for all the places asked in a content. With more, the last ones have no answer: a small
/// file can set something before each of a million places.
const MOST_SETS: usize = 2_000_000;

/// Of one place, in one of the times that its content is drawn.
#[derive(Clone, Debug)]
pub struct Around {
    /// What is set and not restored: first since the start of the content, then since each `q`.
    pub levels: Vec<Vec<Set>>,
    /// Between `BT` and `ET`.
    pub is_in_text: bool,
}

impl Around {
    /// Before some operations of a run. The one after the last is its end.
    pub fn before(page: &PageContent, run: u32, places: &BTreeSet<u32>) -> BTreeMap<u32, Around> {
        let stream = page.stream_of(run);
        let mut found = BTreeMap::new();
        let mut kept = 0;
        let mut next = places.iter().copied().peekable();
        let last = places.last().copied().unwrap_or(0) as usize;
        let mut levels = vec![Vec::new()];
        // Where the path being made starts, and whether it crops.
        let (mut path, mut is_crop) = (None, false);
        let mut is_in_text = false;
        let mut keep = |index: u32, levels: &Vec<Vec<Set>>, is_in_text: bool| {
            kept += levels.iter().map(|sets| sets.len() + 1).sum::<usize>();
            if kept <= MOST_SETS {
                let around = Around {
                    levels: levels.clone(),
                    is_in_text,
                };
                found.insert(index, around);
            }
        };
        let operations = &stream.operations[..last.min(stream.operations.len())];
        for (index, &operation) in (0..).zip(operations) {
            if next.next_if_eq(&index).is_some() {
                keep(index, &levels, is_in_text);
            }
            let operator = stream.operator(operation);
            let range = operation.range();
            let number = |from_last| Operands::read(stream.operands(operation)).number(from_last);
            let set = match operator {
                b"q" => {
                    levels.push(Vec::new());
                    None
                }
                b"Q" => {
                    if levels.len() > 1 {
                        levels.pop();
                    }
                    None
                }
                b"m" | b"l" | b"c" | b"v" | b"y" | b"re" => {
                    path.get_or_insert(index);
                    None
                }
                b"W" | b"W*" => {
                    path.get_or_insert(index);
                    is_crop = true;
                    None
                }
                b"n" | b"S" | b"s" | b"f" | b"F" | b"f*" | b"B" | b"B*" | b"b" | b"b*" => {
                    let start = path.take();
                    let crops = std::mem::take(&mut is_crop);
                    start.filter(|_| crops).map(|start| Set::Crop(start..index))
                }
                b"BT" => {
                    is_in_text = true;
                    None
                }
                b"ET" => {
                    is_in_text = false;
                    None
                }
                b"\"" => Some(Set::Said(format!("{} Tw {} Tc", number(2), number(1)))),
                b"TD" => Some(Set::Said(format!("{} TL", -number(0)))),
                b"cm" | b"gs" | b"g" | b"rg" | b"k" | b"cs" | b"sc" | b"scn" | b"G" | b"RG"
                | b"K" | b"CS" | b"SC" | b"SCN" | b"w" | b"J" | b"j" | b"M" | b"d" | b"ri"
                | b"i" | b"Tc" | b"Tw" | b"Tz" | b"TL" | b"Tf" | b"Ts" | b"Tr" => {
                    Some(Set::Written(range))
                }
                _ => None,
            };
            levels.last_mut().expect("the first stays").extend(set);
        }
        if let Some(end) = next.next() {
            keep(end, &levels, is_in_text);
        }
        found
    }
}
