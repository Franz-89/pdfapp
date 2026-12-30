//! The files and the pages as an interface shows them.

use std::collections::BTreeSet;
use std::path::PathBuf;

use pdfapp_core::{APP_NAME, PageSize, ToolId, pages};

use super::{Desk, Stage};
use crate::changes::Changes;
use crate::item::{FileId, FileState, Item, State, display_name};
use crate::pages::{GridPage, PageChooser, PageEditor, PageId};
use crate::words::{counted, number};

/// A file on the desk.
#[derive(Clone, Debug, PartialEq)]
pub struct FileView {
    pub id: FileId,
    /// Only to be shown: use `path` to reach the file.
    pub name: String,
    pub path: PathBuf,
    pub state: FileState,
    /// The line under the name: why it failed, or how large it is.
    pub caption: String,
    /// What to know about it in a word, such as that it is signed.
    pub mark: Option<String>,
    pub is_signed: bool,
    /// Something is wrong with it: it is damaged, or it failed.
    pub has_warning: bool,
    /// Its place in the result, from 1, when the order matters.
    pub number: Option<usize>,
    /// How far to turn the sheet, clockwise, to show what the tool will do.
    pub angle: u16,
    /// The size of the first page, to draw a sheet of the right shape before its picture.
    pub size: Option<PageSize>,
    pub page_count: Option<u32>,
    /// Everything above for who listens.
    pub label: String,
}

/// Which page is at a place of the grid. The same places with the same tiles need not be made
/// again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PageTile {
    pub id: PageId,
    pub file: FileId,
    /// From 0, in its file.
    pub page: u32,
}

/// A page in the grid.
#[derive(Clone, Debug, PartialEq)]
pub struct PageView {
    pub tile: PageTile,
    pub size: Option<PageSize>,
    /// Its place in the grid, from 1.
    pub number: usize,
    /// How far to turn it, clockwise.
    pub angle: u16,
    /// The line under the number, such as the file it comes from.
    pub detail: Option<String>,
    /// Which color tells it from the others: that of its file, or of the part of the result.
    pub tint: Option<usize>,
    /// It will not be in any of the files made by splitting.
    pub is_left_out: bool,
    /// It cannot be drawn: see [`Desk::has_preview_failed`].
    pub has_no_preview: bool,
    /// What there is between this page and the one before, when splitting.
    pub cut: Option<Cut>,
    /// Everything above for who listens.
    pub label: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cut {
    /// The document is cut here. Otherwise it could be.
    pub is_made: bool,
    /// The person can cut or join here now, with [`PageSelection::toggle_cut`].
    ///
    /// [`PageSelection::toggle_cut`]: crate::PageSelection::toggle_cut
    pub can_change: bool,
}

/// Where the results go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Destination {
    pub folder: PathBuf,
    /// Only to be shown.
    pub name: String,
    /// It is no longer there, such as when it is on a disk taken away.
    pub is_missing: bool,
}

impl Desk {
    /// The files on the desk: the results take the place of the originals.
    pub fn shown(&self) -> &[FileId] {
        match self.stage {
            Stage::Results => &self.results,
            _ => &self.files,
        }
    }

    /// A file, wherever it is. `None` when it has left.
    pub fn file(&self, id: FileId) -> Option<FileView> {
        let item = self.items.get(&id)?;
        let shown = self.shown();
        let has_number = self.can_order_files() && shown.len() > 1;
        let position = || shown.iter().position(|other| *other == id);
        let number = if has_number { position() } else { None };
        let number = number.map(|position| position + 1);
        // What was known of the originals says nothing new beside the results.
        let is_marked = self.stage != Stage::Results;
        let document = item.document().filter(|_| is_marked);
        let caption = match &item.job_failure {
            Some(failure) => failure.clone(),
            None => item.caption(self.lang),
        };
        let mark = item.mark(self.lang);
        let mark = mark.filter(|_| is_marked && item.job_failure.is_none());
        let name = item.name();

        let mut label = number.map_or_else(String::new, |number| format!("{number}. "));
        label.push_str(&name);
        for words in [Some(&caption), mark.as_ref()].into_iter().flatten() {
            if !words.is_empty() {
                label.push_str(", ");
                label.push_str(words);
            }
        }
        Some(FileView {
            id,
            name,
            path: item.origin.clone().unwrap_or_else(|| item.path.clone()),
            state: match &item.state {
                State::Checking => FileState::Checking,
                State::Pdf(_) | State::Image(_) => FileState::Ready,
                State::Locked => FileState::Locked,
                State::Failed(_) => FileState::Failed,
            },
            caption,
            mark,
            is_signed: document.is_some_and(|document| document.signed),
            has_warning: item.job_failure.is_some()
                || item.is_failed()
                || document.is_some_and(|document| document.damaged),
            number,
            angle: self.angle_of(item),
            size: item.page_size(0),
            page_count: item.page_count(),
            label,
        })
    }

    /// The sheet is the first page: it stays as it is when the first page is not among those to
    /// turn.
    fn angle_of(&self, item: &Item) -> u16 {
        let (Stage::Options | Stage::Running, Some(form)) = (self.stage, &self.form) else {
            return 0;
        };
        if form.tool().id != ToolId::Rotate {
            return 0;
        }
        let typed = form.text("pages");
        let chosen = pages::parse_ranges(typed, item.page_count().unwrap_or(1));
        if typed.trim().is_empty() || chosen.is_ok_and(|pages| pages.contains(&0)) {
            form.angle()
        } else {
            0
        }
    }

    /// The height of the tallest first page among the files shown for its width, like
    /// [`tallest_page`](Self::tallest_page). `None` when there is none, or some is not known yet.
    pub fn tallest_file(&self) -> Option<f64> {
        let shape = |(_, item): (FileId, &Item)| {
            let size = item.page_size(0)?;
            Some(f64::from(size.height / size.width.max(1.0)))
        };
        let shapes: Option<Vec<f64>> = self.those(self.shown()).map(shape).collect();
        shapes?.into_iter().reduce(f64::max)
    }

    /// The title of the window, and the line under it: what is on the desk. The name of the
    /// tool is already in the panel. For a document in the editor, also during the job that saves it
    /// and beside its results, they are its name and its pages; that it has changes not saved is shown
    /// in the way of each system, by [`has_unsaved_edits`](Self::has_unsaved_edits).
    pub fn title(&self) -> (String, Option<String>) {
        let files = |count| counted(self.lang, "app.files", count);
        let pages = |count| Some(counted(self.lang, "app.pages", count));
        if let Some(editor) = self.editor()
            && let Some(item) = self.items.get(&editor.file())
        {
            return (item.name(), pages(editor.page_count()));
        }
        if let Some(editor) = self.page_editor() {
            let used: BTreeSet<u32> = editor.pages().iter().map(|page| page.source).collect();
            return (files(used.len()), pages(editor.pages().len()));
        }
        let shown = self.shown();
        if shown.is_empty() {
            return (APP_NAME.to_owned(), None);
        }
        // Pages not known yet, or never, would make the sum wrong.
        let counts = self.those(shown).map(|(_, item)| item.page_count());
        let sum: Option<usize> = counts.map(|count| Some(count? as usize)).sum();
        (files(shown.len()), sum.and_then(pages))
    }

    // ------------------------------------------------------------------------------ the pages

    /// The pages are on screen, and not the files.
    pub fn shows_pages(&self) -> bool {
        self.page_editor().is_some() || self.chooser.is_some()
    }

    /// Which pages are in the grid, in order. Empty when it is not on screen.
    pub fn page_tiles(&self) -> Vec<PageTile> {
        if let Some(editor) = self.page_editor() {
            let tile = |page: &GridPage| tile_of(page, editor);
            return editor.pages().iter().map(tile).collect();
        }
        let Some(chooser) = self.page_chooser() else {
            return Vec::new();
        };
        let file = chooser.file();
        (0..chooser.page_count())
            .map(|page| PageTile {
                id: PageId(page),
                file,
                page,
            })
            .collect()
    }

    /// The page at a place of the grid, from 0.
    pub fn page(&self, index: usize) -> Option<PageView> {
        if let Some(editor) = self.page_editor() {
            return self.arranged_page(editor, index);
        }
        self.chosen_page(self.page_chooser()?, index)
    }

    fn has_no_preview(&self, tile: PageTile) -> bool {
        let version = self.items.get(&tile.file).map(|item| item.version);
        version.is_some_and(|version| self.previews.has_failed_at(tile.file, tile.page, version))
    }

    fn no_preview_words(&self, tile: PageTile) -> Option<String> {
        let has_none = self.has_no_preview(tile);
        has_none.then(|| self.text("app.pages.no-preview", &[]))
    }

    /// How wide the person wants the pages in the grid: see [`PageLayout`](crate::PageLayout).
    pub fn page_width(&self) -> u32 {
        self.preferences.page_width()
    }

    /// Chooses how wide the pages are, for the next times too.
    pub fn set_page_width(&mut self, width: u32) {
        self.preferences.set_page_width(width);
    }

    /// The height of the tallest page in the grid for its width, to give the rows their height.
    /// `None` when no size is known.
    pub fn tallest_page(&self) -> Option<f64> {
        let shape = |tile: &PageTile| {
            let size = self.items.get(&tile.file)?.page_size(tile.page)?;
            Some(f64::from(size.height / size.width.max(1.0)))
        };
        self.page_tiles().iter().filter_map(shape).reduce(f64::max)
    }

    fn page_words(&self, index: usize, angle: u16) -> (String, Option<String>) {
        let number = number(self.lang, index + 1);
        let turned = || self.text("app.pages.turned", &[&angle.to_string()]);
        (
            self.text("app.pages.label", &[&number]),
            (angle != 0).then(turned),
        )
    }

    fn arranged_page(&self, editor: &PageEditor, index: usize) -> Option<PageView> {
        let page = editor.pages().get(index)?;
        let tile = tile_of(page, editor);
        let item = self.items.get(&tile.file)?;
        let (label, turned) = self.page_words(index, page.rotation);
        let own_number = number(self.lang, page.page as usize + 1);
        let (detail, origin) = if editor.is_mixed() {
            let name = item.name();
            let stem = std::path::Path::new(&name).file_stem();
            let stem = stem.map_or(name.clone(), |stem| stem.to_string_lossy().into_owned());
            let origin = self.text("app.pages.origin", &[&own_number, &name]);
            (Some(format!("{stem} · {}", page.page + 1)), Some(origin))
        } else if page.page as usize != index {
            // To read, without separators like the number above it; to hear, with them.
            let was = |number: &str| Some(self.text("app.pages.was", &[number]));
            (was(&(page.page + 1).to_string()), was(&own_number))
        } else {
            (None, None)
        };
        Some(PageView {
            tile,
            size: item.page_size(page.page),
            number: index + 1,
            angle: page.rotation,
            detail,
            tint: editor.is_mixed().then_some(page.source as usize),
            is_left_out: false,
            has_no_preview: self.has_no_preview(tile),
            cut: None,
            label: join([Some(label), origin, turned, self.no_preview_words(tile)]),
        })
    }

    fn chosen_page(&self, chooser: &PageChooser, index: usize) -> Option<PageView> {
        let page = u32::try_from(index).ok()?;
        if page >= chooser.page_count() {
            return None;
        }
        let item = self.items.get(&chooser.file())?;
        let form = self.form.as_ref()?;
        let angle = chooser.angle_of(page, form);
        let (label, turned) = self.page_words(index, angle);
        let tile = PageTile {
            id: PageId(page),
            file: chooser.file(),
            page,
        };
        let mut view = PageView {
            tile,
            size: item.page_size(page),
            number: index + 1,
            angle,
            detail: None,
            tint: None,
            is_left_out: false,
            has_no_preview: self.has_no_preview(tile),
            cut: None,
            label: String::new(),
        };
        let mut place = None;
        if chooser.is_splitting() {
            let selection = chooser.selection();
            let has_parts = !selection.parts().is_empty();
            if let Some(part) = selection.part_of(page) {
                let name = self.text("app.pages.part", &[&number(self.lang, part + 1)]);
                view.detail = Some(name.clone());
                view.tint = Some(part);
                place = Some(name);
            } else if has_parts {
                view.is_left_out = true;
                place = Some(self.text("app.pages.left-out", &[]));
            }
            let is_made = selection.is_cut(page);
            let is_inside = page > 0
                && (!has_parts
                    || (selection.part_of(page).is_some()
                        && selection.part_of(page - 1).is_some()));
            let can_change = is_inside && chooser.is_open() && self.stage == Stage::Options;
            view.cut = (is_made || can_change).then_some(Cut {
                is_made,
                can_change,
            });
        }
        view.label = join([Some(label), turned, place, self.no_preview_words(tile)]);
        Some(view)
    }

    // ------------------------------------------------------------------------ the destination

    /// The folder for the results, or `None` for next to each original.
    pub fn destination(&self) -> Option<Destination> {
        let folder = self.preferences.destination()?;
        Some(Destination {
            name: display_name(&folder),
            folder,
            is_missing: self.is_destination_missing,
        })
    }

    /// Chooses where the results go, in this window and in the others.
    pub fn set_destination(&mut self, folder: Option<PathBuf>) {
        self.preferences.set_destination(folder);
        if self.preferences.revision() != self.destination_revision {
            self.destination_changed();
        }
        // What was wrong with the folder of before is no longer true.
        if self.start_failure.take().is_some() {
            self.changed(Changes::OPTIONS);
        }
    }

    /// Where to open the dialog that chooses the folder.
    pub fn folder_to_start_from(&self) -> Option<PathBuf> {
        let first = || {
            let (_, item) = self.those(&self.files).next()?;
            Some(item.path.parent()?.to_owned())
        };
        self.preferences.destination().or_else(first)
    }

    pub(super) fn destination_changed(&mut self) {
        self.destination_revision = self.preferences.revision();
        self.is_destination_missing = false;
        self.changed(Changes::DESTINATION);
        self.look_at_destination();
    }

    /// The folder may have gone, or come back.
    pub(super) fn look_at_destination(&mut self) {
        let Some(folder) = self.preferences.destination() else {
            return;
        };
        let revision = self.destination_revision;
        // One look at each folder is enough: it has not answered yet.
        if self.destination_looked_at == Some(revision) {
            return;
        }
        self.destination_looked_at = Some(revision);
        self.ask_disk(
            folder.clone(),
            move || !folder.is_dir(),
            move |desk, is_missing| {
                if desk.destination_revision != revision {
                    return;
                }
                desk.destination_looked_at = None;
                if desk.is_destination_missing != is_missing {
                    desk.is_destination_missing = is_missing;
                    desk.changed(Changes::DESTINATION);
                }
            },
        );
    }
}

fn tile_of(page: &GridPage, editor: &PageEditor) -> PageTile {
    PageTile {
        id: page.id,
        file: editor.sources()[page.source as usize],
        page: page.page,
    }
}

fn join<const N: usize>(words: [Option<String>; N]) -> String {
    let words: Vec<String> = words.into_iter().flatten().collect();
    words.join(", ")
}
