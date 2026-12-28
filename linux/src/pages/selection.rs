//! Which pages are selected, and which has the keyboard.

use std::collections::BTreeSet;
use std::rc::Rc;

use adw::prelude::*;
use pdfapp_desk::{PageId, PageTile};

use super::PagesView;
use super::cell::PageCell;

impl PagesView {
    /// Selects some pages. The keyboard goes with them, when they are not where they were: to the
    /// same page as before, or else to the first.
    pub(super) fn select(
        &self,
        pages: &BTreeSet<PageId>,
        keyboard: Option<PageId>,
        has_keyboard: bool,
    ) {
        let chosen = gtk::Bitset::new_empty();
        let mut same = None;
        for (place, tile) in self.tiles.borrow().iter().enumerate() {
            if pages.contains(&tile.id) {
                chosen.add(place as u32);
                same = same.or((keyboard == Some(tile.id)).then_some(place as u32));
            }
        }
        if chosen.equals(&self.selection.selection()) {
            return;
        }
        // A range that is being typed does not move the view.
        let is_typed = self.session.read(|desk| desk.page_chooser().is_some());
        if !is_typed && !chosen.is_empty() {
            let (first, last) = (chosen.minimum(), chosen.maximum());
            let to = same.unwrap_or(first);
            self.go_to(to, if to == first { last } else { first }, has_keyboard);
            self.selection.set_selection(&chosen, &self.all());
            if has_keyboard && self.focused() != Some(to) {
                self.focus_again(Some(to));
            }
            return;
        }
        self.selection.set_selection(&chosen, &self.all());
    }

    fn all(&self) -> gtk::Bitset {
        gtk::Bitset::new_range(0, self.places.n_items())
    }

    /// Takes the view to a page, and the keyboard if it was among the pages. A selection made
    /// with Shift starts from the other one.
    fn go_to(&self, place: u32, anchor: u32, has_keyboard: bool) {
        if has_keyboard {
            self.grid
                .scroll_to(place, gtk::ListScrollFlags::FOCUS, None);
        } else {
            self.grid.scroll_to(place, gtk::ListScrollFlags::NONE, None);
        }
        let only = (anchor, false, false).to_variant();
        let _ = self.grid.activate_action("list.select-item", Some(&only));
    }

    /// The place with the keyboard.
    pub(super) fn focused(&self) -> Option<u32> {
        let focus = self.grid.focus_child()?;
        let cells = self.cells.borrow();
        let is_focused = |(_, cell): &&(gtk::ListItem, Rc<PageCell>)| {
            cell.root.parent().as_ref() == Some(&focus)
        };
        cells
            .iter()
            .find(is_focused)
            .map(|(item, _)| item.position())
    }

    pub fn when_selection_changes(&self, run: impl Fn() + 'static) {
        self.on_selection.borrow_mut().push(Box::new(run));
    }

    pub(super) fn tell_selection(&self) {
        self.bar.refresh(self.selection.selection().size() as usize);
        self.on_selection.borrow().iter().for_each(|run| run());
    }

    /// For the tools that take a range, the selection is the option.
    pub(super) fn chosen_by_the_person(self: &Rc<Self>) {
        let selected = self.selected();
        let is_choosing = self.session.read(|desk| desk.page_chooser().is_some());
        if is_choosing {
            let pages = selected.iter().map(|id| id.0).collect();
            // A rectangle over nothing does not take away the parts of a document that is split.
            if !(selected.is_empty() && self.splits()) {
                self.session
                    .run(|desk| desk.choose_pages(|chosen| chosen.choose(&pages)));
            }
            // When they cannot be chosen now, they stay as they were.
            let chosen = self.session.read(|desk| desk.pages_to_select());
            self.is_following.set(true);
            self.select(&chosen, None, false);
            self.is_following.set(false);
        } else {
            self.session.run(|desk| desk.select_pages(selected));
        }
        self.tell_selection();
    }

    pub fn selected(&self) -> BTreeSet<PageId> {
        let chosen = self.selection.selection();
        let tiles = self.tiles.borrow();
        let selected =
            |(place, tile): (usize, &PageTile)| chosen.contains(place as u32).then_some(tile.id);
        tiles.iter().enumerate().filter_map(selected).collect()
    }

    pub fn has_selection(&self) -> bool {
        !self.selection.selection().is_empty()
    }

    pub fn select_all(&self) {
        self.selection.select_all();
    }

    /// Before opening the menu of a page.
    pub(super) fn select_for_menu(&self, place: u32) {
        let is_selected = self.selection.is_selected(place);
        let flags = if self.can_arrange() && !is_selected {
            gtk::ListScrollFlags::FOCUS | gtk::ListScrollFlags::SELECT
        } else {
            // Where pages are chosen, looking at the menu does not choose another.
            gtk::ListScrollFlags::FOCUS
        };
        self.grid.scroll_to(place, flags, None);
    }

    /// The keyboard comes to the pages, or to the words that say that there are none.
    pub fn take_the_keyboard(&self) {
        if self.places.n_items() == 0 {
            self.empty.grab_focus();
        } else {
            self.focus_again(None);
        }
    }

    /// Gives the keyboard back to the pages: to the one at a place, or to those the last command
    /// was about when they are elsewhere.
    pub(super) fn focus_again(&self, place: Option<u32>) {
        let count = self.places.n_items();
        if count == 0 {
            return;
        }
        let chosen = self.selection.selection();
        // Where pages are chosen, the menu is not about those chosen.
        let is_same =
            |place: &u32| *place < count && (chosen.contains(*place) || !self.can_arrange());
        let first = || (!chosen.is_empty()).then(|| chosen.minimum());
        let place = place.filter(is_same).or_else(first).unwrap_or(0);
        self.grid
            .scroll_to(place, gtk::ListScrollFlags::FOCUS, None);
        // From outside, the grid gives it to its first page whatever it is told.
        let cells = self.cells.borrow().clone();
        let cell = cells.iter().find(|(item, _)| item.position() == place);
        if let Some(item) = cell.and_then(|(_, cell)| cell.root.parent()) {
            item.grab_focus();
        }
    }
}
