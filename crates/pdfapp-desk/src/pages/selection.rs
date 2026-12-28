//! The pages chosen in one document.

use std::collections::BTreeSet;
use std::ops::RangeInclusive;

/// The pages chosen in one document, for a tool that asks for a range such as `1-3, 5`: the same
/// thing seen as text and as pages. For "split" each part between commas is a file, so it also
/// knows where the document is cut. Pages are counted from 0, except in the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageSelection {
    count: u32,
    parts: Vec<RangeInclusive<u32>>,
    /// The pages before which there is a cut. They stay when the pages around them are no
    /// longer chosen.
    cuts: BTreeSet<u32>,
}

impl PageSelection {
    /// `parts` are in the order in which they are written, and may overlap.
    pub fn new(count: u32, parts: Vec<RangeInclusive<u32>>) -> PageSelection {
        let ends: BTreeSet<u32> = parts.iter().map(|part| *part.end()).collect();
        let cuts = parts
            .iter()
            .map(|part| *part.start())
            .filter(|&start| start > 0 && ends.contains(&(start - 1)))
            .collect();
        PageSelection { count, parts, cuts }
    }

    pub fn parts(&self) -> &[RangeInclusive<u32>] {
        &self.parts
    }

    pub fn pages(&self) -> BTreeSet<u32> {
        self.parts.iter().cloned().flatten().collect()
    }

    /// The part with this page, from 0. The first, when there is more than one.
    pub fn part_of(&self, page: u32) -> Option<usize> {
        self.parts.iter().position(|part| part.contains(&page))
    }

    /// Chooses exactly these pages. Those next to each other make one part, unless there is a
    /// cut.
    pub fn choose(&mut self, pages: &BTreeSet<u32>) {
        let mut parts: Vec<RangeInclusive<u32>> = Vec::new();
        for &page in pages.range(..self.count) {
            match parts.last_mut() {
                Some(part) if *part.end() + 1 == page && !self.cuts.contains(&page) => {
                    *part = *part.start()..=page;
                }
                _ => parts.push(page..=page),
            }
        }
        self.parts = parts;
    }

    /// Whether the document is cut between this page and the one before.
    pub fn is_cut(&self, before: u32) -> bool {
        before > 0
            && self
                .part_of(before)
                .is_some_and(|part| *self.parts[part].start() == before)
            && self.part_of(before - 1).is_some()
    }

    /// Cuts or joins again between this page and the one before. With no page chosen it is about
    /// all of them.
    pub fn toggle_cut(&mut self, before: u32) {
        if before == 0 || before >= self.count {
            return;
        }
        let chosen = if self.parts.is_empty() {
            (0..self.count).collect()
        } else {
            self.pages()
        };
        if self.is_cut(before) {
            self.cuts.remove(&before);
        } else {
            self.cuts.insert(before);
        }
        self.choose(&chosen);
    }

    /// Makes one file of some pages next to each other, and others of what is before and after.
    pub fn divide_around(&mut self, chosen: &BTreeSet<u32>) {
        let (Some(&first), Some(&last)) = (chosen.first(), chosen.last()) else {
            return;
        };
        let edges = [first, last.saturating_add(1)];
        let inside = |&edge: &u32| edge > 0 && edge < self.count;
        self.cuts.extend(edges.into_iter().filter(inside));
        self.choose(&(0..self.count).collect());
    }

    /// As a person would write it.
    pub fn text(&self) -> String {
        let part = |part: &RangeInclusive<u32>| {
            let (first, last) = (part.start() + 1, part.end() + 1);
            if first == last {
                first.to_string()
            } else {
                format!("{first}-{last}")
            }
        };
        self.parts.iter().map(part).collect::<Vec<_>>().join(", ")
    }
}

#[cfg(test)]
mod tests {
    use pdfapp_core::pages::parse_groups;

    use super::*;

    fn typed(text: &str) -> PageSelection {
        PageSelection::new(10, parse_groups(text, 10).unwrap())
    }

    fn cuts(selection: &PageSelection) -> Vec<u32> {
        (0..10).filter(|&page| selection.is_cut(page)).collect()
    }

    #[test]
    fn text_and_pages_are_the_same_thing() {
        for text in ["1", "1-3, 5", "1-3, 4-8", "10", "5, 1-2", "1-10"] {
            assert_eq!(typed(text).text(), text);
        }
        assert_eq!(typed("8-").text(), "8-10");
        assert_eq!(typed("1-3, 5").pages(), [0, 1, 2, 4].into());
        assert_eq!(PageSelection::new(10, Vec::new()).text(), "");
    }

    #[test]
    fn choosing_pages_joins_those_next_to_each_other() {
        let mut selection = PageSelection::new(10, Vec::new());
        selection.choose(&[4, 0, 1, 2, 9].into());
        assert_eq!(selection.text(), "1-3, 5, 10");
        selection.choose(&BTreeSet::new());
        assert_eq!(selection.text(), "");
        selection.choose(&[8, 9, 10, 11].into());
        assert_eq!(selection.text(), "9-10", "there is no eleventh page");
    }

    #[test]
    fn cutting_and_joining() {
        let mut selection = PageSelection::new(10, Vec::new());
        selection.toggle_cut(3);
        assert_eq!(selection.text(), "1-3, 4-10");
        selection.toggle_cut(7);
        assert_eq!(selection.text(), "1-3, 4-7, 8-10");
        assert_eq!(cuts(&selection), [3, 7]);
        assert_eq!(selection.part_of(5), Some(1));
        selection.toggle_cut(3);
        assert_eq!(selection.text(), "1-7, 8-10");
        // At the ends there is nothing to cut.
        selection.toggle_cut(0);
        selection.toggle_cut(10);
        assert_eq!(selection.text(), "1-7, 8-10");
    }

    #[test]
    fn choosing_other_pages_keeps_the_cuts() {
        let mut selection = typed("1-3, 4-8");
        selection.choose(&(0..10).collect());
        assert_eq!(selection.text(), "1-3, 4-10");
        selection.choose(&[4].into());
        assert_eq!(selection.text(), "5");
        selection.choose(&(1..6).collect());
        assert_eq!(selection.text(), "2-3, 4-6");
    }

    #[test]
    fn dividing_around_some_pages() {
        let mut selection = PageSelection::new(10, Vec::new());
        selection.divide_around(&[3, 4, 5].into());
        assert_eq!(selection.text(), "1-3, 4-6, 7-10");
        selection.divide_around(&[0].into());
        assert_eq!(selection.text(), "1, 2-3, 4-6, 7-10");
        selection.divide_around(&[9].into());
        assert_eq!(selection.text(), "1, 2-3, 4-6, 7-9, 10");
    }

    #[test]
    fn parts_that_overlap_are_shown_and_not_lost() {
        let selection = typed("1-5, 3-8");
        assert_eq!(selection.text(), "1-5, 3-8");
        assert_eq!(selection.part_of(3), Some(0));
        assert_eq!(selection.part_of(7), Some(1));
    }
}
