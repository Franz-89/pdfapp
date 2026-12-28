//! What the apps add to the catalogue of the core: the groups in the list and the search.

use std::path::Path;

use pdfapp_core::{Lang, ToolId, ToolSpec, texts, tools};
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

/// A tool in the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToolView {
    pub id: ToolId,
    pub name: &'static str,
    pub description: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolGroup {
    pub title: &'static str,
    pub tools: Vec<ToolView>,
}

const GROUPS: [&str; 3] = ["app.group.pages", "app.group.files", "app.group.safety"];

/// A new tool does not compile until it has a group.
fn group_of(tool: ToolId) -> &'static str {
    match tool {
        ToolId::Merge | ToolId::Split | ToolId::Organize | ToolId::Extract | ToolId::Rotate => {
            GROUPS[0]
        }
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
            title: texts::get(lang, group),
            tools: tools
                .iter()
                .filter(|tool| group_of(tool.id) == group)
                .map(|tool| view(lang, tool.id))
                .collect(),
        })
        .filter(|group| !group.tools.is_empty())
        .collect()
}

/// Whether some tool can do something with this file, judging by its name.
pub(crate) fn is_known(path: &Path) -> bool {
    tools().iter().any(|tool| tool.accepts.path(path))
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
