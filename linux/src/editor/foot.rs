//! Below the pages: which one is in sight, and how large they are.

use std::rc::Rc;

use adw::prelude::*;
use gtk::accessible::Property;
use pdfapp_desk::editor::{Command, Editor};

use super::EditorView;
use super::menus::{Menu, tooltip};
use crate::session::Session;

pub struct Foot {
    pub root: gtk::Box,
    /// Shows the small pictures where they are away.
    pages: gtk::ToggleButton,
    /// The words, or the field where a number is typed.
    page: gtk::Stack,
    words: gtk::Button,
    number: gtk::Entry,
    smaller: gtk::Button,
    zoom: gtk::MenuButton,
    larger: gtk::Button,
}

impl Foot {
    pub fn new(session: &Rc<Session>, split: &adw::OverlaySplitView) -> Foot {
        let label = session.text("app.editor.pages");
        let pages = gtk::ToggleButton::builder()
            .icon_name("sidebar-show-symbolic")
            .tooltip_text(label)
            .visible(false)
            .css_classes(["flat"])
            .build();
        pages.update_property(&[Property::Label(label)]);
        split
            .bind_property("show-sidebar", &pages, "active")
            .bidirectional()
            .sync_create()
            .build();
        let words = gtk::Button::builder()
            .css_classes(["flat", "numeric"])
            .build();
        let number = gtk::Entry::builder()
            .width_chars(5)
            .max_width_chars(5)
            .input_purpose(gtk::InputPurpose::Digits)
            .build();
        let page = gtk::Stack::builder().hhomogeneous(false).build();
        page.add_child(&words);
        page.add_child(&number);

        let icon = |name: &str| {
            gtk::Button::builder()
                .icon_name(name)
                .css_classes(["flat"])
                .focus_on_click(false)
                .build()
        };
        let (smaller, larger) = (icon("zoom-out-symbolic"), icon("zoom-in-symbolic"));
        let zoom = gtk::MenuButton::builder()
            .label("100%")
            .css_classes(["flat", "numeric", "zoom"])
            .direction(gtk::ArrowType::Up)
            .build();
        let root = gtk::Box::builder()
            .css_classes(["pages-bar", "editor-foot"])
            .build();
        root.append(&pages);
        root.append(&page);
        root.append(&gtk::Box::builder().hexpand(true).build());
        root.append(&smaller);
        root.append(&zoom);
        root.append(&larger);
        Foot {
            root,
            pages,
            page,
            words,
            number,
            smaller,
            zoom,
            larger,
        }
    }

    pub fn follow(&self, view: &Rc<EditorView>) {
        for (button, command) in [
            (&self.smaller, Command::ZoomOut),
            (&self.larger, Command::ZoomIn),
        ] {
            let this = Rc::downgrade(view);
            button.connect_clicked(move |_| {
                if let Some(view) = this.upgrade() {
                    view.run(command);
                }
            });
        }
        let this = Rc::downgrade(view);
        self.zoom.set_create_popup_func(move |button| {
            let Some(view) = this.upgrade() else { return };
            let entries = view
                .session
                .read(|desk| desk.editor().map(Editor::zoom_menu));
            let menu = Menu::of(&view, &entries.unwrap_or_default(), None);
            menu.give_to(button);
            button.set_menu_model(Some(&menu.model));
        });

        let this = Rc::downgrade(view);
        self.zoom.connect_active_notify(move |button| {
            if let Some(view) = this.upgrade().filter(|_| !button.is_active()) {
                view.after_a_menu(button);
            }
        });

        let this = Rc::downgrade(view);
        self.words.connect_clicked(move |_| {
            if let Some(view) = this.upgrade() {
                let foot = &view.foot;
                let page = view
                    .session
                    .read(|desk| Some(desk.editor()?.view().current_page().0 + 1));
                foot.number.set_text(&page.unwrap_or_default().to_string());
                foot.page.set_visible_child(&foot.number);
                foot.number.grab_focus();
            }
        });
        let this = Rc::downgrade(view);
        self.number.connect_activate(move |number| {
            let Some(view) = this.upgrade() else { return };
            let typed = number.text();
            if view.edit(|editor| editor.go_to_typed(&typed)) {
                view.canvas.grab_focus();
            } else {
                number.error_bell();
                number.select_region(0, -1);
            }
        });
        let keys = gtk::EventControllerKey::new();
        let this = Rc::downgrade(view);
        keys.connect_key_pressed(move |_, key, _, _| {
            let view = this.upgrade().filter(|_| key == gtk::gdk::Key::Escape);
            view.map_or(gtk::glib::Propagation::Proceed, |view| {
                view.canvas.grab_focus();
                gtk::glib::Propagation::Stop
            })
        });
        self.number.add_controller(keys);
        let leave = gtk::EventControllerFocus::new();
        let this = Rc::downgrade(view);
        leave.connect_leave(move |_| {
            if let Some(view) = this.upgrade() {
                view.foot.page.set_visible_child(&view.foot.words);
            }
        });
        self.number.add_controller(leave);
    }

    pub fn set_narrow(&self, is_narrow: bool) {
        self.pages.set_visible(is_narrow);
    }

    pub fn refresh(&self, session: &Session) {
        let shown = session.read(|desk| {
            let editor = desk.editor()?;
            let button = |command| (tooltip(editor, command), editor.item(command));
            Some((
                editor.page_words(),
                editor.zoom_words(),
                button(Command::ZoomOut),
                button(Command::ZoomIn),
            ))
        });
        let Some((page, zoom, smaller, larger)) = shown else {
            return;
        };
        if self.words.label().as_deref() != Some(&page) {
            self.words.set_label(&page);
            self.number.update_property(&[Property::Label(&page)]);
        }
        if self.zoom.label().as_deref() != Some(&zoom) {
            self.zoom.set_label(&zoom);
        }
        for (button, (tooltip, item)) in [(&self.smaller, smaller), (&self.larger, larger)] {
            button.set_sensitive(item.is_enabled);
            button.set_tooltip_text(Some(&tooltip));
            button.update_property(&[Property::Label(&item.label)]);
        }
    }
}
