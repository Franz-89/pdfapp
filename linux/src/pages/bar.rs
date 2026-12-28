//! Under the pages: how many there are and are selected, and how large they are shown.

use std::rc::Rc;

use adw::prelude::*;
use gtk::accessible::Property;
use pdfapp_desk::{Desk, PageLayout, counted, number};

use crate::session::Session;

/// How much larger or smaller at each press of a key.
const STEP: f64 = 1.25;

pub struct Bar {
    pub root: gtk::Box,
    pub size: gtk::Scale,
    words: gtk::Label,
    remove: gtk::Button,
    session: Rc<Session>,
}

impl Bar {
    pub fn new(session: &Rc<Session>) -> Bar {
        let words = gtk::Label::builder()
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::Middle)
            .css_classes(["dim-label", "numeric"])
            .build();
        // The only document has no place of its own from which to remove it.
        let label = session.text("app.pages.remove-file");
        let remove = gtk::Button::builder()
            .icon_name("window-close-symbolic")
            .tooltip_text(label)
            .valign(gtk::Align::Center)
            .css_classes(["flat", "circular", "remove"])
            .build();
        remove.update_property(&[Property::Label(label)]);
        let this = session.clone();
        remove.connect_clicked(move |_| {
            this.run(|desk| desk.remove(&desk.shown().iter().copied().collect()));
        });

        let widths = PageLayout::WIDTHS;
        let (least, most) = (f64::from(*widths.start()), f64::from(*widths.end()));
        let size = gtk::Scale::with_range(gtk::Orientation::Horizontal, least, most, 1.0);
        size.set_draw_value(false);
        size.set_width_request(130);
        size.set_value(session.read(|desk| f64::from(desk.page_width())));
        let label = session.text("app.pages.zoom");
        size.set_tooltip_text(Some(label));
        size.update_property(&[Property::Label(label)]);
        let icon = |pixels| {
            gtk::Image::builder()
                .icon_name("image-x-generic-symbolic")
                .pixel_size(pixels)
                .css_classes(["dim-label"])
                .build()
        };

        let root = gtk::Box::builder().css_classes(["pages-bar"]).build();
        root.append(&words);
        root.append(&remove);
        let space = gtk::Box::builder().hexpand(true).build();
        root.append(&space);
        root.append(&icon(11));
        root.append(&size);
        root.append(&icon(17));
        Bar {
            root,
            size,
            words,
            remove,
            session: session.clone(),
        }
    }

    pub fn refresh(&self, selected: usize) {
        let lang = self.session.lang;
        let (words, can_remove) = self.session.read(|desk: &Desk| {
            let count = desk.page_tiles().len();
            let chooser = desk.page_chooser();
            // Nothing is chosen page by page now: all of them are in some file.
            let is_closed = chooser.is_some_and(|chooser| !chooser.is_open());
            let pages = match selected {
                _ if is_closed => counted(lang, "app.pages", count),
                0 => counted(lang, "app.pages", count),
                _ => {
                    let key = match selected {
                        1 => "app.pages.chosen.one",
                        _ => "app.pages.chosen.many",
                    };
                    let numbers = [number(lang, selected), number(lang, count)];
                    pdfapp_core::texts::format(lang, key, &[&numbers[0], &numbers[1]])
                }
            };
            let file = chooser.and_then(|chooser| desk.file(chooser.file()));
            let can_remove = file.is_some() && desk.can_edit_files();
            let words = match file {
                Some(file) => format!("{} · {pages}", file.name),
                None => pages,
            };
            (words, can_remove)
        });
        self.words.set_label(&words);
        self.remove.set_visible(can_remove);
    }

    /// Some steps larger, or smaller when it is negative.
    pub fn zoom(&self, steps: i32) {
        self.size.set_value(self.size.value() * STEP.powi(steps));
    }
}
