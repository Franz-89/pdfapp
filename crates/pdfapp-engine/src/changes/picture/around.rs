//! What is set around something in a content, to leave it and to come back.

use std::ops::Range;

use pdfapp_page::Matrix;

use crate::content::{At, Operands, PageContent};
use crate::edits::place::compose;

/// One thing that a content does to its state.
#[derive(Clone, Debug, PartialEq)]
pub enum Set {
    /// As it is written, in the bytes of the content.
    Written(Range<usize>),
    /// The same in other words, where the operator also paints or moves the text.
    Said(String),
    /// A path that crops: its operations, without the one that ends it.
    Crop(Range<u32>),
    /// The letters that were shown crop what follows. It cannot be written again.
    Letters,
}

/// Of one place, in one of the times that its content is drawn.
#[derive(Debug)]
pub struct Around {
    /// What is set and not restored: first since the start of the content, then since each `q`.
    pub levels: Vec<Vec<Set>>,
    /// From the units there to the page as it is seen.
    pub to_view: Matrix,
    /// Between `BT` and `ET`.
    pub is_in_text: bool,
}

impl Around {
    /// Before an operation.
    pub fn of(page: &PageContent, at: At) -> Around {
        let stream = page.stream(at);
        let mut to_view = compose(page.to_view, page.runs[at.run as usize].to_page);
        let mut levels = vec![Vec::new()];
        let mut saved = Vec::new();
        // Where the path being made starts, and whether it crops.
        let (mut path, mut is_crop) = (None, false);
        let mut is_in_text = false;
        let (mut mode, mut has_cropping_letters) = (0.0, false);
        let before = &stream.operations[..at.operation as usize];
        for (index, &operation) in (0..).zip(before) {
            let operator = stream.operator(operation);
            let range = operation.range();
            let number = |from_last| Operands::read(stream.operands(operation)).number(from_last);
            let set = match operator {
                b"q" => {
                    saved.push((to_view, mode));
                    levels.push(Vec::new());
                    None
                }
                b"Q" => {
                    if let Some(outer) = saved.pop() {
                        (to_view, mode) = outer;
                        levels.pop();
                    }
                    None
                }
                b"cm" => {
                    let [f, e, d, c, b, a] = [0, 1, 2, 3, 4, 5].map(number);
                    to_view = compose(to_view, Matrix { a, b, c, d, e, f });
                    Some(Set::Written(range))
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
                    std::mem::take(&mut has_cropping_letters).then_some(Set::Letters)
                }
                b"Tj" | b"TJ" | b"'" | b"\"" => {
                    has_cropping_letters |= mode > 3.0;
                    let is_spaced = operator == b"\"";
                    is_spaced.then(|| Set::Said(format!("{} Tw {} Tc", number(2), number(1))))
                }
                b"TD" => Some(Set::Said(format!("{} TL", -number(0)))),
                b"Tr" => {
                    mode = number(0);
                    Some(Set::Written(range))
                }
                b"gs" | b"g" | b"rg" | b"k" | b"cs" | b"sc" | b"scn" | b"G" | b"RG" | b"K"
                | b"CS" | b"SC" | b"SCN" | b"w" | b"J" | b"j" | b"M" | b"d" | b"ri" | b"i"
                | b"Tc" | b"Tw" | b"Tz" | b"TL" | b"Tf" | b"Ts" => Some(Set::Written(range)),
                _ => None,
            };
            levels.last_mut().expect("the first stays").extend(set);
        }
        Around {
            levels,
            to_view,
            is_in_text,
        }
    }
}
