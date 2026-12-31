//! The panel of the editor: what is selected, or the tool, with its properties and what to do with it.
//!
//! A control stays the same as long as its property is there, so the one in use keeps the keyboard and what
//! is being typed.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use adw::prelude::*;
use gtk::accessible::Property;
use gtk::{gdk, glib};
use pdfapp_desk::editor::{Command, Control, Field, Item, Panel, Property as Which};

use super::EditorView;
use super::signing::Shown;
use super::values::{Row, Value};
use crate::destination::DestinationRow;
use crate::field::rows;
use crate::options::Notes;
use crate::panel::{Page, wide_button, words};
use crate::session::Session;

pub struct PropertiesPage {
    page: Page,
    title: gtk::Label,
    session: Rc<Session>,
    view: Weak<EditorView>,
    notes: gtk::Box,
    noted: RefCell<Vec<String>>,
    fields: gtk::Box,
    values: RefCell<Vec<Value>>,
    /// What the values were made for: with the same, they are only filled again.
    made_for: RefCell<Vec<(Which, Vec<String>)>>,
    signature: Shown,
    buttons: gtk::Box,
    shown: RefCell<Vec<(Command, gtk::Button)>>,
    advice: Notes,
    destination: DestinationRow,
    needs: gtk::Label,
}

fn column(spacing: i32) -> gtk::Box {
    gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(spacing)
        .build()
}

impl PropertiesPage {
    pub fn new(view: &Rc<EditorView>) -> Rc<PropertiesPage> {
        let session = view.session.clone();
        let page = Page::new("", None);
        let title = page.title.clone();
        let (notes, fields, buttons) = (column(8), column(18), column(8));
        let advice = Notes::new(&session);
        page.body.append(&notes);
        let name = session.text("app.editor.tool.signature");
        let signature = Shown::new(view.canvas.painter(), name);
        page.body.append(&fields);
        page.body.append(&signature);
        page.body.append(&buttons);
        page.body.append(&advice.root);
        let destination = DestinationRow::new(&session);
        let needs = words("", &["caption", "dim-label"]);
        needs.set_xalign(0.5);
        needs.set_justify(gtk::Justification::Center);
        page.footer.append(&destination.root);
        page.footer.append(&needs);

        // From here Escape goes back to the pages, and not to the tools.
        let keys = gtk::EventControllerKey::new();
        let this = Rc::downgrade(view);
        keys.connect_key_pressed(move |_, key, _, _| {
            let view = this.upgrade().filter(|_| key == gdk::Key::Escape);
            view.map_or(glib::Propagation::Proceed, |view| {
                view.leave_the_panel();
                glib::Propagation::Stop
            })
        });
        page.root.add_controller(keys);

        let properties = Rc::new(PropertiesPage {
            page,
            title,
            session,
            view: Rc::downgrade(view),
            notes,
            noted: RefCell::default(),
            fields,
            values: RefCell::default(),
            made_for: RefCell::default(),
            signature,
            buttons,
            shown: RefCell::default(),
            advice,
            destination,
            needs,
        });
        properties.refresh();
        properties
    }

    pub fn root(&self) -> gtk::Widget {
        self.page.root.clone().upcast()
    }

    pub fn refresh(&self) {
        let shown = self
            .session
            .read(|desk| Some((desk.editor()?.panel(), desk.needs())));
        let (Some((panel, needs)), Some(view)) = (shown, self.view.upgrade()) else {
            return;
        };
        if self.title.label() != panel.title {
            self.title.set_label(&panel.title);
            self.fields.update_property(&[Property::Label(&panel.name)]);
        }
        self.show_notes(&panel.notes);
        self.show_fields(&view, &panel);
        self.show_the_signature(&panel);
        self.show_buttons(&view, &panel.buttons);
        self.advice.refresh();
        self.destination.refresh();
        let needs = match needs {
            None if self.session.needs_destination() => {
                Some(self.session.text("app.destination.unreachable").to_owned())
            }
            needs => needs,
        };
        self.needs.set_label(needs.as_deref().unwrap_or_default());
        self.needs.set_visible(needs.is_some());
    }

    /// Above the button that makes another.
    fn show_the_signature(&self, panel: &Panel) {
        let has_button = |item: &Item| item.command == Command::NewSignature;
        let is_here = panel.buttons.iter().any(has_button);
        let (look, picture) = self
            .session
            .read(|desk| {
                let editor = desk.editor().filter(|_| is_here)?;
                Some((editor.signature_look(), editor.signature_picture()))
            })
            .unwrap_or_default();
        self.signature.show(look, picture);
    }

    fn show_notes(&self, notes: &[String]) {
        if *self.noted.borrow() != notes {
            while let Some(child) = self.notes.first_child() {
                self.notes.remove(&child);
            }
            for note in notes {
                self.notes.append(&words(note, &["dim-label"]));
            }
            self.noted.replace(notes.to_vec());
        }
        self.notes.set_visible(!notes.is_empty());
    }

    fn show_fields(&self, view: &Rc<EditorView>, panel: &Panel) {
        let about = |field: &Field| {
            let choices: Vec<String> = match &field.control {
                Control::Choices(choices) => {
                    choices.iter().map(|choice| choice.label.clone()).collect()
                }
                Control::Color { choices, .. } => choices
                    .iter()
                    .map(|choice| format!("{:?}", choice.color))
                    .collect(),
                Control::Switch { .. } | Control::Number(_) => Vec::new(),
            };
            (field.property, choices)
        };
        let about: Vec<_> = panel.fields.iter().map(about).collect();
        if *self.made_for.borrow() != about {
            // What had the keyboard may go away.
            let had_keyboard = crate::keyboard::holder(&self.fields).is_some();
            while let Some(child) = self.fields.first_child() {
                self.fields.remove(&child);
            }
            let values: Vec<Value> = panel
                .fields
                .iter()
                .map(|field| Value::new(view, field, panel))
                .collect();
            self.place(&values);
            self.values.replace(values);
            self.made_for.replace(about);
            if had_keyboard && !view.take_the_keyboard() {
                self.page.root.child_focus(gtk::DirectionType::TabForward);
            }
        }
        self.fields.set_visible(!panel.fields.is_empty());
        for (value, field) in self.values.borrow().iter().zip(&panel.fields) {
            value.refresh(field, panel);
        }
    }

    /// The rows one after the other are in one list, and the small buttons in one line.
    fn place(&self, values: &[Value]) {
        let mut list: Option<gtk::ListBox> = None;
        let mut line: Option<gtk::Box> = None;
        for value in values {
            match value.row() {
                Row::InList(row) => {
                    line = None;
                    list.get_or_insert_with(|| {
                        let list = rows();
                        self.fields.append(&list);
                        list
                    })
                    .append(&row);
                }
                Row::InLine(button) => {
                    list = None;
                    line.get_or_insert_with(|| {
                        let line = gtk::Box::builder().spacing(6).build();
                        self.fields.append(&line);
                        line
                    })
                    .append(&button);
                }
                Row::Alone(alone) => {
                    (list, line) = (None, None);
                    self.fields.append(&alone);
                }
            }
        }
    }

    fn show_buttons(&self, view: &Rc<EditorView>, items: &[Item]) {
        let commands = |shown: &[(Command, gtk::Button)]| -> Vec<Command> {
            shown.iter().map(|(command, _)| *command).collect()
        };
        let wanted: Vec<Command> = items.iter().map(|item| item.command).collect();
        if commands(&self.shown.borrow()) != wanted {
            let had_keyboard = crate::keyboard::holder(&self.buttons).is_some();
            while let Some(child) = self.buttons.first_child() {
                self.buttons.remove(&child);
            }
            let button = |item: &Item| {
                let button = wide_button(&item.label, false);
                button.add_css_class("narrow");
                if let Some(shortcut) = &item.shortcut {
                    button.set_tooltip_text(Some(&shortcut.words));
                }
                let (this, command) = (self.view.clone(), item.command);
                button.connect_clicked(move |_| {
                    if let Some(view) = this.upgrade() {
                        view.run(command);
                        view.take_the_keyboard();
                    }
                });
                self.buttons.append(&button);
                (item.command, button)
            };
            self.shown.replace(items.iter().map(button).collect());
            if had_keyboard && !view.take_the_keyboard() {
                self.page.root.child_focus(gtk::DirectionType::TabForward);
            }
        }
        self.buttons.set_visible(!items.is_empty());
        for ((_, button), item) in self.shown.borrow().iter().zip(items) {
            button.set_sensitive(item.is_enabled);
        }
    }
}
