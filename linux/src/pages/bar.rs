//! Under the pages: how many there are and are selected, and how large they are shown.

use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::accessible::Property;
use pdfapp_desk::{Desk, PageLayout, counted, number};

use crate::session::Session;

/// How much larger or smaller at each press of a key.
const STEP: f64 = 1.25;
/// The width of the slider, usually and where there is little room.
const SLIDER: (i32, i32) = (130, 80);
/// A name shorter than this says nothing.
const LEAST_NAME: i32 = 80;

pub struct Bar {
    pub root: gtk::Box,
    pub size: gtk::Scale,
    icons: [gtk::Image; 2],
    file: gtk::Label,
    words: gtk::Label,
    room: Cell<i32>,
    remove: gtk::Button,
    session: Rc<Session>,
}

impl Bar {
    pub fn new(session: &Rc<Session>) -> Bar {
        let file = gtk::Label::builder()
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::Middle)
            .css_classes(["dim-label"])
            .build();
        let words = gtk::Label::builder()
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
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
        size.set_width_request(SLIDER.0);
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
        root.append(&file);
        root.append(&words);
        root.append(&remove);
        let space = gtk::Box::builder().hexpand(true).build();
        root.append(&space);
        let icons = [icon(11), icon(17)];
        root.append(&icons[0]);
        root.append(&size);
        root.append(&icons[1]);
        Bar {
            root,
            size,
            icons,
            file,
            words,
            remove,
            session: session.clone(),
            room: Cell::default(),
        }
    }

    pub fn refresh(&self, selected: usize) {
        let lang = self.session.lang;
        let (file, words, can_remove) = self.session.read(|desk: &Desk| {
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
            (file.map(|file| file.name), pages, can_remove)
        });
        let file = file.map(|name| format!("{name} · "));
        self.file.set_label(file.as_deref().unwrap_or_default());
        self.words.set_label(&words);
        self.remove.set_visible(can_remove);
        self.fit(self.room.get());
    }

    /// Where there is little room, or the text is large, the numbers count more than the name of
    /// the file, which is the only one there is.
    pub fn fit(&self, room: i32) {
        self.room.set(room);
        let wanted = |widget: &gtk::Widget| widget.measure(gtk::Orientation::Horizontal, -1).1;
        self.file.set_visible(false);
        self.icons.iter().for_each(|icon| icon.set_visible(true));
        self.size.set_width_request(SLIDER.0);
        let free = room - wanted(self.root.upcast_ref());
        if free < 0 {
            self.icons.iter().for_each(|icon| icon.set_visible(false));
            self.size.set_width_request(SLIDER.1);
        }
        let has_name = !self.file.label().is_empty();
        self.file.set_visible(has_name && free >= LEAST_NAME);
    }

    /// Some steps larger, or smaller when it is negative.
    pub fn zoom(&self, steps: i32) {
        self.size.set_value(self.size.value() * STEP.powi(steps));
    }
}
