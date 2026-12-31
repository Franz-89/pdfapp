//! Which pieces of a content are saved and restored around one thing alone: what is written at
//! their start moves that thing with its crop, and nothing else.

use std::collections::HashMap;
use std::ops::RangeInclusive;

use super::operations::Stream;

/// All the numbers are indexes in [`Stream::operations`].
#[derive(Debug, Default)]
pub struct Blocks {
    /// By the operation that paints, the outermost block that paints only it.
    around: HashMap<u32, RangeInclusive<u32>>,
    /// Each `Q` without its `q`. Readers ignore it, but inside a saved state it would count.
    unmatched: Vec<u32>,
}

struct Open {
    start: u32,
    painted: Painted,
}

#[derive(Clone, Copy)]
enum Painted {
    Nothing,
    One(u32),
    More,
}

impl Painted {
    fn and(self, other: Painted) -> Painted {
        match (self, other) {
            (one, Painted::Nothing) | (Painted::Nothing, one) => one,
            _ => Painted::More,
        }
    }
}

impl Blocks {
    pub fn of(stream: &Stream) -> Blocks {
        let mut blocks = Blocks::default();
        let mut open: Vec<Open> = Vec::new();
        for (index, &operation) in (0..).zip(&stream.operations) {
            match stream.operator(operation) {
                b"q" => open.push(Open {
                    start: index,
                    painted: Painted::Nothing,
                }),
                b"Q" => {
                    let Some(block) = open.pop() else {
                        blocks.unmatched.push(index);
                        continue;
                    };
                    if let Painted::One(what) = block.painted {
                        // The outer ones close later.
                        blocks.around.insert(what, block.start..=index);
                    }
                    if let Some(outer) = open.last_mut() {
                        outer.painted = outer.painted.and(block.painted);
                    }
                }
                b"Do" | b"BI" | b"sh" | b"Tj" | b"TJ" | b"'" | b"\"" | b"S" | b"s" | b"f"
                | b"F" | b"f*" | b"B" | b"B*" | b"b" | b"b*" => {
                    if let Some(block) = open.last_mut() {
                        block.painted = block.painted.and(Painted::One(index));
                    }
                }
                _ => {}
            }
        }
        blocks
    }

    /// From its `q` to its `Q`.
    pub fn around(&self, operation: u32) -> Option<RangeInclusive<u32>> {
        self.around.get(&operation).cloned()
    }

    pub fn unmatched(&self) -> &[u32] {
        &self.unmatched
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::budget::Budget;

    #[test]
    fn the_outermost_block_of_each_thing_is_found() {
        let content =
            b"Q q 5 w q /A gs q 0 0 9 9 re W n /I Do Q Q Q q /I Do 0 0 1 1 re f Q q /I Do /S sh Q /I Do q /I Do";
        let stream = Stream::new(None, vec![(None, content.to_vec())], &Budget::default());
        let blocks = Blocks::of(&stream);
        assert_eq!(blocks.unmatched(), [0]);
        let images: Vec<_> = (0..)
            .zip(&stream.operations)
            .filter(|(_, one)| stream.operator(**one) == b"Do")
            .map(|(index, _)| blocks.around(index))
            .collect();
        // Alone in three blocks, with a shape, with a shading, in no block, in one that does not end.
        assert_eq!(images, [Some(1..=12), None, None, None, None]);
    }
}
