//! What the apps add to the catalogue of the core: the groups in the list and the search.

use std::path::Path;

use pdfapp_core::{Lang, ToolId, ToolSpec, texts, tools};
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

use crate::photos::is_photo;

/// A tool in the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToolView {
    pub id: ToolId,
    pub name: &'static str,
    pub description: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolGroup {
    /// `None` for what was found by searching: one list, the best first.
    pub title: Option<&'static str>,
    pub tools: Vec<ToolView>,
}

const GROUPS: [&str; 3] = ["app.group.pages", "app.group.files", "app.group.safety"];

/// A new tool does not compile until it has a group.
fn group_of(tool: ToolId) -> &'static str {
    match tool {
        ToolId::Merge
        | ToolId::Split
        | ToolId::Organize
        | ToolId::Extract
        | ToolId::Rotate
        | ToolId::Edit => GROUPS[0],
        ToolId::Compress | ToolId::ImagesToPdf | ToolId::PdfToImages => GROUPS[1],
        ToolId::Protect | ToolId::Unlock | ToolId::Repair => GROUPS[2],
    }
}

pub(crate) fn view(lang: Lang, tool: ToolId) -> ToolView {
    ToolView {
        id: tool,
        name: texts::tool_name(lang, tool),
        description: texts::tool_description(lang, tool),
    }
}

/// The tools in their groups. Empty groups are left out.
pub(crate) fn grouped(lang: Lang, tools: &[&ToolSpec]) -> Vec<ToolGroup> {
    GROUPS
        .iter()
        .map(|&group| ToolGroup {
            title: Some(texts::get(lang, group)),
            tools: tools
                .iter()
                .filter(|tool| group_of(tool.id) == group)
                .map(|tool| view(lang, tool.id))
                .collect(),
        })
        .filter(|group| !group.tools.is_empty())
        .collect()
}

/// The tools in one list, those whose name answers best to the search first. Those that answer
/// equally well stay in the order of the catalogue.
pub(crate) fn best_first(lang: Lang, tools: &[&ToolSpec], search: &str) -> Vec<ToolGroup> {
    let mut found: Vec<ToolView> = tools.iter().map(|tool| view(lang, tool.id)).collect();
    found.sort_by_key(|tool| rank(tool.name, search));
    let group = ToolGroup {
        title: None,
        tools: found,
    };
    Some(group)
        .filter(|group| !group.tools.is_empty())
        .into_iter()
        .collect()
}

/// How well a name answers to the search, the smaller the better: it is what was typed, it starts
/// with it, one of its words does, it has it inside, or only the description does.
fn rank(name: &str, search: &str) -> u8 {
    let name = plain(name);
    let search = plain(search);
    let words: Vec<&str> = search.split_whitespace().collect();
    let typed = words.join(" ");
    let starts_a_word = |at: usize| {
        let before = name[..at].chars().next_back();
        !before.is_some_and(char::is_alphanumeric)
    };
    if name == typed {
        0
    } else if name.starts_with(&typed) {
        1
    } else if name.match_indices(&typed).any(|(at, _)| starts_a_word(at)) {
        2
    } else if words.iter().all(|word| name.contains(word)) {
        3
    } else {
        4
    }
}

/// Which files can be used, judging by their name.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Kinds {
    /// Also the photos that the engine does not read.
    pub has_photos: bool,
}

impl Kinds {
    pub fn are_taken_by(self, tool: &ToolSpec, path: &Path) -> bool {
        tool.accepts.path(path) || (self.has_photos && tool.accepts.images && is_photo(path))
    }

    /// Whether some tool can do something with this file.
    pub fn have(self, path: &Path) -> bool {
        tools().iter().any(|tool| self.are_taken_by(tool, path))
    }
}

/// Whether the tool answers to what was typed in the search field: every word must be in its
/// name or description, whatever the accents and the capitals.
pub(crate) fn matches(tool: ToolView, search: &str) -> bool {
    let place = plain(&format!("{} {}", tool.name, tool.description));
    plain(search)
        .split_whitespace()
        .all(|word| place.contains(word))
}

/// Without accents and capitals.
pub(crate) fn plain(text: &str) -> String {
    text.nfd()
        .filter(|&letter| !is_combining_mark(letter))
        .flat_map(char::to_lowercase)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_is_in_one_group() {
        let all: Vec<&ToolSpec> = tools().iter().collect();
        let groups = grouped(Lang::En, &all);
        assert_eq!(groups.len(), GROUPS.len());
        let count: usize = groups.iter().map(|group| group.tools.len()).sum();
        assert_eq!(count, all.len());
        assert!(grouped(Lang::En, &[]).is_empty());
    }

    fn found(lang: Lang, search: &str) -> Vec<ToolId> {
        let matching: Vec<&ToolSpec> = tools()
            .iter()
            .filter(|tool| matches(view(lang, tool.id), search))
            .collect();
        let groups = best_first(lang, &matching, search);
        assert!(groups.iter().all(|group| group.title.is_none()));
        let tools = groups.iter().flat_map(|group| &group.tools);
        tools.map(|tool| tool.id).collect()
    }

    #[test]
    fn a_tool_comes_first_when_its_name_is_typed() {
        for &lang in &[Lang::En, Lang::It] {
            for tool in tools() {
                let name = view(lang, tool.id).name;
                for typed in [
                    name.to_owned(),
                    name.to_uppercase(),
                    format!("  {} ", plain(name)),
                ] {
                    assert_eq!(found(lang, &typed).first(), Some(&tool.id), "{typed}");
                }
            }
        }
        assert_eq!(found(Lang::En, "rotate")[0], ToolId::Rotate);
        assert_eq!(found(Lang::En, "pdf to im")[0], ToolId::PdfToImages);
    }

    #[test]
    fn those_that_answer_equally_well_stay_in_their_order() {
        let place = |id: &ToolId| tools().iter().position(|tool| tool.id == *id);
        // Only spaces is no search: all of them, as they are.
        let all: Vec<ToolId> = tools().iter().map(|tool| tool.id).collect();
        assert_eq!(found(Lang::En, "  "), all);
        let mut had_equals = false;
        for word in ["pdf", "page", "file", "a", "e"] {
            let found = found(Lang::En, word);
            for pair in found.windows(2) {
                let ranks = [0, 1].map(|at| rank(view(Lang::En, pair[at]).name, word));
                assert!(ranks[0] <= ranks[1], "{word}: {pair:?}");
                if ranks[0] == ranks[1] {
                    had_equals = true;
                    assert!(place(&pair[0]) < place(&pair[1]), "{word}: {pair:?}");
                }
            }
        }
        assert!(had_equals, "the test needs some");
    }

    #[test]
    fn the_name_counts_more_than_the_description() {
        let ranks = |name: &str| rank(name, "unita");
        let order = [
            ranks("Unità"),
            ranks("Unità di misura"),
            ranks("Le unità"),
            ranks("Comunità"),
            ranks("Altro"),
        ];
        assert_eq!(order, [0, 1, 2, 3, 4]);
        assert_eq!(rank("Images to PDF", "pdf images"), 3);
        assert_eq!(rank("PDF to images", "to  IM"), 2);
    }

    #[test]
    fn search_looks_in_name_and_description_without_accents() {
        let tool = ToolView {
            id: ToolId::Rotate,
            name: "Unità",
            description: "Gira le pagine",
        };
        assert!(matches(tool, "unita"));
        assert!(matches(tool, "  PAGINE gir "));
        assert!(matches(tool, ""));
        assert!(!matches(tool, "unita password"));
    }
}
