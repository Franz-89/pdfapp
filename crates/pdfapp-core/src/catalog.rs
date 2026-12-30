//! The tools and their options. Interfaces draw their screens from this: a tool or an option
//! added here appears everywhere.

use std::fmt;
use std::path::Path;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::error::{ErrorCode, PdfError};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ToolId {
    Merge,
    Split,
    Organize,
    Extract,
    Rotate,
    Compress,
    ImagesToPdf,
    PdfToImages,
    Protect,
    Unlock,
    Repair,
    Edit,
}

impl ToolId {
    /// The name in commands, `--json` and text keys.
    pub const fn as_str(self) -> &'static str {
        match self {
            ToolId::Merge => "merge",
            ToolId::Split => "split",
            ToolId::Organize => "organize",
            ToolId::Extract => "extract",
            ToolId::Rotate => "rotate",
            ToolId::Compress => "compress",
            ToolId::ImagesToPdf => "images-to-pdf",
            ToolId::PdfToImages => "pdf-to-images",
            ToolId::Protect => "protect",
            ToolId::Unlock => "unlock",
            ToolId::Repair => "repair",
            ToolId::Edit => "edit",
        }
    }

    pub fn spec(self) -> &'static ToolSpec {
        all_tools()
            .find(|spec| spec.id == self)
            .expect("every tool is in the catalogue")
    }
}

impl fmt::Display for ToolId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ToolId {
    type Err = PdfError;

    fn from_str(name: &str) -> Result<Self, PdfError> {
        all_tools()
            .map(|spec| spec.id)
            .find(|id| id.as_str() == name)
            .ok_or_else(|| {
                PdfError::new(ErrorCode::UnknownTool, format!("no tool named {name}")).arg(name)
            })
    }
}

/// Which kinds of file a tool takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Accepts {
    pub pdf: bool,
    pub images: bool,
}

impl Accepts {
    const PDF: Accepts = Accepts {
        pdf: true,
        images: false,
    };
    const IMAGES: Accepts = Accepts {
        pdf: false,
        images: true,
    };
    const BOTH: Accepts = Accepts {
        pdf: true,
        images: true,
    };

    /// Whether to offer the tool for this file, judging by the extension only. A job does not
    /// check it: the worker looks at the content.
    pub fn path(self, path: &Path) -> bool {
        let extension = path.extension().and_then(|extension| extension.to_str());
        extension.is_some_and(|extension| {
            let mut known = self.extensions().into_iter();
            known.any(|known| extension.eq_ignore_ascii_case(known))
        })
    }

    /// The endings of the names, such as for a dialog that chooses files.
    pub fn extensions(self) -> Vec<&'static str> {
        let pdf: &[&str] = if self.pdf { &["pdf"] } else { &[] };
        let images: &[&str] = if self.images {
            &["jpg", "jpeg", "png"]
        } else {
            &[]
        };
        [pdf, images].concat()
    }
}

/// How the files of a job are divided.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grouping {
    /// Each file is processed by itself, in parallel, with its own outcome.
    PerFile,
    /// All the files contribute to one result, with one outcome.
    Together,
}

/// "When the option `key` has this value."
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct When {
    pub key: &'static str,
    pub value: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToolSpec {
    pub id: ToolId,
    pub accepts: Accepts,
    pub min_files: usize,
    pub max_files: Option<usize>,
    pub grouping: Grouping,
    /// When this holds, the pages of one file are divided among several workers, and each run
    /// sees only its share (`RunCx::page_span` in the engine).
    pub parallel_pages: Option<When>,
    /// When this holds, the tool draws pages, which may never end: it reports its progress
    /// before the first page and after each one (`RunCx::progress` in the engine), and a job
    /// waits only so long for the next (`EngineConfig::page_timeout`).
    pub draws_pages: Option<When>,
    pub options: &'static [OptionSpec],
}

impl ToolSpec {
    pub fn option(&self, key: &str) -> Option<&'static OptionSpec> {
        self.options.iter().find(|option| option.key == key)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OptionSpec {
    pub key: &'static str,
    pub kind: OptionKind,
    /// The job is refused without it. Only for kinds without a default.
    pub required: bool,
    /// The option exists only in this case: otherwise it is not shown, required or passed on.
    pub when: Option<When>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OptionKind {
    Choice {
        values: &'static [&'static str],
        default: &'static str,
    },
    Int {
        min: i64,
        max: i64,
        default: i64,
    },
    Bool {
        default: bool,
    },
    Text,
    Password,
    /// Pages written like `1-3, 5, 8-`. See [`crate::pages::parse_ranges`].
    PageRange {
        default: Option<&'static str>,
    },
    /// An explicit list of pages, possibly from several files. See [`crate::PageRef`].
    PageList,
    /// What to add to the pages. See [`pdfapp_page::EditList`].
    Edits,
}

/// The tools that every interface can show, in their order: files, options and a button.
pub fn tools() -> &'static [ToolSpec] {
    TOOLS
}

/// Also those that need more than options: an app shows one of them only when it has what it
/// takes, such as an editor of the pages.
pub fn all_tools() -> impl Iterator<Item = &'static ToolSpec> {
    TOOLS.iter().chain([&EDIT])
}

/// The page range that means "every page".
pub const ALL_PAGES: &str = "1-";

const fn option(key: &'static str, kind: OptionKind) -> OptionSpec {
    OptionSpec {
        key,
        kind,
        required: false,
        when: None,
    }
}

impl OptionSpec {
    const fn required(mut self) -> Self {
        self.required = true;
        self
    }

    const fn when(mut self, key: &'static str, value: &'static str) -> Self {
        self.when = Some(When { key, value });
        self
    }
}

const fn choice(
    key: &'static str,
    values: &'static [&'static str],
    default: &'static str,
) -> OptionSpec {
    option(key, OptionKind::Choice { values, default })
}

const fn per_file(id: ToolId, options: &'static [OptionSpec]) -> ToolSpec {
    ToolSpec {
        id,
        accepts: Accepts::PDF,
        min_files: 1,
        max_files: None,
        grouping: Grouping::PerFile,
        parallel_pages: None,
        draws_pages: None,
        options,
    }
}

const TOOLS: &[ToolSpec] = &[
    ToolSpec {
        accepts: Accepts::BOTH,
        min_files: 2,
        grouping: Grouping::Together,
        ..per_file(
            ToolId::Merge,
            &[option("new-password", OptionKind::Password)],
        )
    },
    per_file(
        ToolId::Split,
        &[
            choice("mode", &["ranges", "every"], "ranges"),
            option("ranges", OptionKind::PageRange { default: None })
                .required()
                .when("mode", "ranges"),
            option(
                "every",
                OptionKind::Int {
                    min: 1,
                    max: 100_000,
                    default: 1,
                },
            )
            .when("mode", "every"),
        ],
    ),
    ToolSpec {
        grouping: Grouping::Together,
        ..per_file(
            ToolId::Organize,
            &[option("pages", OptionKind::PageList).required()],
        )
    },
    per_file(
        ToolId::Extract,
        &[
            option("pages", OptionKind::PageRange { default: None }).required(),
            option("separate", OptionKind::Bool { default: false }),
        ],
    ),
    per_file(
        ToolId::Rotate,
        &[
            choice("angle", &["90", "180", "270"], "90"),
            option(
                "pages",
                OptionKind::PageRange {
                    default: Some(ALL_PAGES),
                },
            ),
        ],
    ),
    per_file(
        ToolId::Compress,
        &[choice(
            "level",
            &["light", "recommended", "strong"],
            "recommended",
        )],
    ),
    ToolSpec {
        accepts: Accepts::IMAGES,
        grouping: Grouping::Together,
        ..per_file(
            ToolId::ImagesToPdf,
            &[
                choice("page-size", &["a4", "letter", "image"], "a4"),
                choice("margin", &["none", "small", "large"], "none"),
                choice("orientation", &["auto", "portrait", "landscape"], "auto"),
            ],
        )
    },
    ToolSpec {
        parallel_pages: Some(When {
            key: "mode",
            value: "pages",
        }),
        draws_pages: Some(When {
            key: "mode",
            value: "pages",
        }),
        ..per_file(
            ToolId::PdfToImages,
            &[
                choice("mode", &["pages", "embedded"], "pages"),
                choice("format", &["jpg", "png"], "jpg").when("mode", "pages"),
                choice("dpi", &["150", "300"], "150").when("mode", "pages"),
            ],
        )
    },
    per_file(
        ToolId::Protect,
        &[option("new-password", OptionKind::Password).required()],
    ),
    per_file(ToolId::Unlock, &[]),
    per_file(ToolId::Repair, &[]),
];

/// The first file is the document, the others are the images that the edits use.
const EDIT: ToolSpec = ToolSpec {
    accepts: Accepts::PDF,
    grouping: Grouping::Together,
    ..per_file(
        ToolId::Edit,
        &[option("edits", OptionKind::Edits).required()],
    )
};

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn eleven_tools_with_stable_names() {
        let names: Vec<_> = tools().iter().map(|spec| spec.id.as_str()).collect();
        assert_eq!(
            names,
            [
                "merge",
                "split",
                "organize",
                "extract",
                "rotate",
                "compress",
                "images-to-pdf",
                "pdf-to-images",
                "protect",
                "unlock",
                "repair"
            ]
        );
        assert_eq!(
            all_tools().last().unwrap().id,
            ToolId::Edit,
            "only for who has an editor"
        );
        for spec in all_tools() {
            assert_eq!(spec.id.spec().id, spec.id);
            assert_eq!(spec.id.as_str().parse::<ToolId>().unwrap(), spec.id);
            assert_eq!(
                serde_json::to_string(&spec.id).unwrap(),
                format!("\"{}\"", spec.id)
            );
        }
        assert_eq!(
            "explode".parse::<ToolId>().unwrap_err().code,
            ErrorCode::UnknownTool
        );
    }

    #[test]
    fn options_are_consistent() {
        for spec in all_tools() {
            let mut seen = HashSet::new();
            for option in spec.options {
                let name = format!("{}.{}", spec.id, option.key);
                assert!(seen.insert(option.key), "{name} is there twice");
                match option.kind {
                    OptionKind::Choice { values, default } => {
                        assert!(values.contains(&default), "{name}");
                    }
                    OptionKind::Int { min, max, default } => {
                        assert!((min..=max).contains(&default), "{name}");
                    }
                    _ => {}
                }
                if option.required {
                    assert!(
                        matches!(
                            option.kind,
                            OptionKind::Text
                                | OptionKind::Password
                                | OptionKind::PageList
                                | OptionKind::Edits
                                | OptionKind::PageRange { default: None }
                        ),
                        "{name} has a default, so it cannot be required"
                    );
                }
            }
            let conditions = spec.options.iter().filter_map(|option| option.when);
            for when in conditions
                .chain(spec.parallel_pages)
                .chain(spec.draws_pages)
            {
                let Some(OptionKind::Choice { values, .. }) =
                    spec.option(when.key).map(|option| option.kind)
                else {
                    panic!("{} depends on {}, not a choice", spec.id, when.key);
                };
                assert!(values.contains(&when.value), "{} {when:?}", spec.id);
            }
        }
    }

    #[test]
    fn files_are_offered_to_the_right_tools() {
        let merge = ToolId::Merge.spec().accepts;
        let rotate = ToolId::Rotate.spec().accepts;
        let images = ToolId::ImagesToPdf.spec().accepts;
        assert!(merge.path(Path::new("a.PDF")) && merge.path(Path::new("a.jpeg")));
        assert!(rotate.path(Path::new("a.pdf")) && !rotate.path(Path::new("a.png")));
        assert!(!images.path(Path::new("a.pdf")) && images.path(Path::new("a.JPG")));
        assert!(!merge.path(Path::new("pdf")));
    }
}
