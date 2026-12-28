//! A page in the grid: its sheet, its number, where it comes from, and the place before it where
//! the document can be cut.

use std::cell::{Cell as Value, OnceCell, RefCell};
use std::rc::{Rc, Weak};

use adw::prelude::*;
use gtk::accessible::Property;
use gtk::pango;
use pdfapp_desk::{Cut, PageLayout, PageTile, PageView, PreviewRequest};
use pdfapp_linux::icons;

use super::PagesView;
use crate::picture::Picture;
use crate::session::Session;
use crate::sheet::Sheet;

/// How many colors tell apart the files next to each other: see the styles.
const TINTS: usize = 6;

pub struct PageCell {
    pub root: gtk::Box,
    pub sheet: Sheet,
    /// What who listens is told of it.
    pub said: RefCell<String>,
    /// The space before the page, where the button that cuts is.
    gutter: gtk::Box,
    /// The sheet and the words under it.
    pub body: gtk::Box,
    cut: OnceCell<CutButton>,
    number: gtk::Label,
    detail: gtk::Box,
    dot: gtk::Box,
    words: gtk::Label,
    view: Weak<PagesView>,
    session: Weak<Session>,
    tile: Value<Option<PageTile>>,
    tint: Value<Option<usize>>,
    picture: Picture,
}

struct CutButton {
    button: gtk::Button,
    is_made: Value<Option<bool>>,
}

impl PageCell {
    pub fn new(view: &Rc<PagesView>) -> Rc<PageCell> {
        let column = |class: &str| {
            gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .css_classes([class])
                .build()
        };
        let sheet = Sheet::default();
        let number = gtk::Label::builder()
            .halign(gtk::Align::Center)
            .css_classes(["pill"])
            .build();
        let dot = gtk::Box::builder()
            .valign(gtk::Align::Center)
            .css_classes(["dot"])
            .build();
        let words = gtk::Label::builder()
            .ellipsize(pango::EllipsizeMode::Middle)
            .css_classes(["caption", "dim-label"])
            .build();
        let detail = gtk::Box::builder()
            .halign(gtk::Align::Center)
            .spacing(5)
            .build();
        detail.append(&dot);
        detail.append(&words);

        let body = column("body");
        body.append(&sheet);
        body.append(&number);
        body.append(&detail);
        let gutter = gtk::Box::builder()
            .hexpand(true)
            .valign(gtk::Align::Start)
            .build();
        let root = gtk::Box::builder().css_classes(["page-cell"]).build();
        root.append(&gutter);
        root.append(&body);
        Rc::new(PageCell {
            root,
            sheet,
            said: RefCell::default(),
            gutter,
            body,
            cut: OnceCell::new(),
            number,
            detail,
            dot,
            words,
            view: Rc::downgrade(view),
            session: Rc::downgrade(&view.session),
            tile: Value::default(),
            tint: Value::default(),
            picture: Picture::default(),
        })
    }

    pub fn tile(&self) -> Option<PageTile> {
        self.tile.get()
    }

    pub fn set_layout(&self, layout: PageLayout) {
        let (width, height) = (layout.width as i32, layout.height as i32);
        self.sheet.set_room(width, height);
        self.gutter.set_size_request(layout.gap as i32, height);
        self.body.set_width_request(width);
    }

    /// Shows a page, which may be the same with something new to say. With `has_details` there is
    /// room for the line under the number also when it is empty: every row is as high as the
    /// others.
    pub fn show(self: &Rc<Self>, page: &PageView, has_details: bool, is_lifted: bool) {
        let is_same = self.tile.replace(Some(page.tile)) == Some(page.tile);
        if !is_same {
            self.picture.clear(&self.sheet);
        }
        self.sheet
            .set_page(page.size.map(|size| (size.width, size.height)));
        self.sheet.set_angle(page.angle, is_same);
        self.sheet
            .set_symbol(page.has_no_preview.then_some(icons::UNREADABLE));

        // A label that is set again to what it says would be measured again.
        let set = |label: &gtk::Label, text: &str| {
            if label.label() != text {
                label.set_label(text);
            }
        };
        set(&self.number, &page.number.to_string());
        let detail = page.detail.as_deref().unwrap_or_default();
        set(&self.words, detail);
        self.detail.set_visible(has_details);
        self.root
            .set_tooltip_text(page.has_no_preview.then_some(page.label.as_str()));
        self.set_tint(page.tint.filter(|_| !detail.is_empty()));
        for (class, is_on) in [("left-out", page.is_left_out), ("lifted", is_lifted)] {
            if self.root.has_css_class(class) != is_on {
                if is_on {
                    self.root.add_css_class(class);
                } else {
                    self.root.remove_css_class(class);
                }
            }
        }
        self.show_cut(page.cut);
        self.refresh_picture();
    }

    fn set_tint(&self, tint: Option<usize>) {
        let tint = tint.map(|tint| tint % TINTS);
        if self.tint.replace(tint) != tint {
            let class = tint.map(|tint| format!("tint-{tint}"));
            let classes: Vec<&str> = ["dot"].into_iter().chain(class.as_deref()).collect();
            self.dot.set_css_classes(&classes);
        }
        self.dot.set_visible(tint.is_some());
    }

    fn show_cut(self: &Rc<Self>, cut: Option<Cut>) {
        let Some(cut) = cut else {
            if let Some(shown) = self.cut.get() {
                shown.button.set_visible(false);
            }
            return;
        };
        let shown = self.cut.get_or_init(|| self.cut_button());
        shown.button.set_visible(true);
        shown.button.set_sensitive(cut.can_change);
        if shown.is_made.replace(Some(cut.is_made)) == Some(cut.is_made) {
            return;
        }
        let key = if cut.is_made {
            shown.button.add_css_class("made");
            "app.pages.join"
        } else {
            shown.button.remove_css_class("made");
            "app.pages.cut"
        };
        if let Some(session) = self.session.upgrade() {
            let words = session.text(key);
            shown.button.set_tooltip_text(Some(words));
            shown.button.update_property(&[Property::Label(words)]);
        }
    }

    fn cut_button(self: &Rc<Self>) -> CutButton {
        let line = || {
            gtk::Box::builder()
                .vexpand(true)
                .halign(gtk::Align::Center)
                .css_classes(["line"])
                .build()
        };
        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .build();
        content.append(&line());
        content.append(
            &gtk::Image::builder()
                .icon_name("edit-cut-symbolic")
                .halign(gtk::Align::Center)
                .build(),
        );
        content.append(&line());
        let button = gtk::Button::builder()
            .child(&content)
            .width_request(PageLayout::LEAST_GAP as i32)
            .hexpand(true)
            .halign(gtk::Align::Center)
            // The keyboard has its own key, on the page after the cut.
            .focusable(false)
            .css_classes(["cut"])
            .build();
        let cell = Rc::downgrade(self);
        button.connect_clicked(move |_| {
            let Some(cell) = cell.upgrade() else { return };
            if let (Some(view), Some(tile)) = (cell.view.upgrade(), cell.tile.get()) {
                view.toggle_cut(tile.page);
            }
        });
        self.gutter.append(&button);
        CutButton {
            button,
            is_made: Value::default(),
        }
    }

    /// It goes to another page, or to none.
    pub fn clear(&self) {
        self.tile.set(None);
        self.picture.clear(&self.sheet);
    }

    /// The picture to ask for.
    pub fn request(&self) -> Option<PreviewRequest> {
        let tile = self.tile.get()?;
        Some(Picture::request(&self.sheet, tile.file, tile.page))
    }

    pub fn refresh_picture(&self) {
        if let (Some(session), Some(request)) = (self.session.upgrade(), self.request()) {
            self.picture.refresh(&self.sheet, &session, request);
        }
    }
}
