//! The options of the chosen tool, drawn from the catalogue, and the button that starts.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use pdfapp_core::OptionKind;
use pdfapp_desk::{Advice, AdviceKind};

use crate::destination::DestinationRow;
use crate::field::Field;
use crate::files::choose_folder;
use crate::notes::{Kind, note};
use crate::panel::{Page, wide_button, words};
use crate::session::Session;

pub struct OptionsPage {
    page: Page,
    session: Rc<Session>,
    fields: gtk::Box,
    shown: RefCell<Vec<Field>>,
    notes: gtk::Box,
    advice: RefCell<Vec<Advice>>,
    destination: DestinationRow,
    start: gtk::Button,
    needs: gtk::Label,
    /// The tool works on pages seen one by one, and they cannot be seen yet.
    needs_pages: Cell<bool>,
}

impl OptionsPage {
    pub fn new(session: &Rc<Session>) -> Rc<OptionsPage> {
        let tool = session.read(|desk| desk.tool());
        let (name, detail) = tool.map_or(("", ""), |tool| (tool.name, tool.description));
        let page = Page::new(name, Some(detail));
        let column = |spacing| {
            gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .spacing(spacing)
                .build()
        };
        let (fields, notes) = (column(18), column(8));
        // Just above the button that starts, and they scroll when there is no room.
        notes.set_valign(gtk::Align::End);
        notes.set_vexpand(true);
        page.body.append(&fields);
        page.body.append(&notes);

        let destination = DestinationRow::new(session);
        let start = wide_button(name, true);
        let needs = words("", &["caption", "dim-label"]);
        needs.set_xalign(0.5);
        needs.set_justify(gtk::Justification::Center);
        page.footer.append(&destination.root);
        page.footer.append(&start);
        page.footer.append(&needs);

        let is_list = |option: &pdfapp_core::OptionSpec| option.kind == OptionKind::PageList;
        let needs_pages = tool.is_some_and(|tool| tool.id.spec().options.iter().any(is_list));
        let options = Rc::new(OptionsPage {
            page,
            session: session.clone(),
            fields,
            shown: RefCell::default(),
            notes,
            advice: RefCell::default(),
            destination,
            start,
            needs,
            needs_pages: Cell::new(needs_pages),
        });
        let this = Rc::downgrade(&options);
        options.start.connect_clicked(move |_| {
            if let Some(options) = this.upgrade() {
                options.start();
            }
        });
        // Return in a field starts.
        let button = options.start.clone();
        options.page.root.connect_map(move |page| {
            if let Some(window) = page.root().and_downcast::<gtk::Window>() {
                window.set_default_widget(Some(&button));
            }
        });
        options.page.root.connect_unmap(|page| {
            if let Some(window) = page.root().and_downcast::<gtk::Window>() {
                window.set_default_widget(gtk::Widget::NONE);
            }
        });
        options.refresh();
        options
    }

    pub fn root(&self) -> gtk::Widget {
        self.page.root.clone().upcast()
    }

    /// The keyboard goes to the first thing to fill in, or to the button that starts.
    pub fn take_focus(&self) {
        let shown = self.shown.borrow();
        if !shown.first().is_some_and(Field::take_focus) {
            self.page.footer.child_focus(gtk::DirectionType::TabForward);
        }
    }

    /// The keyboard goes back to the button that starts, when nothing came of it.
    pub fn focus_start(&self) {
        if !self.start.grab_focus() {
            self.take_focus();
        }
    }

    pub fn refresh(&self) {
        self.show_fields();
        self.show_notes();
        self.destination.refresh();
        let (can_run, needs) = self.session.read(|desk| (desk.can_run(), desk.needs()));
        let is_whole = !self.session.is_expecting_files();
        self.start
            .set_sensitive(can_run && is_whole && !self.needs_pages.get());
        let needs = match needs {
            _ if self.needs_pages.get() => Some(self.session.text("error.not-implemented").into()),
            None if self.session.needs_destination() => {
                Some(self.session.text("app.destination.unreachable").to_owned())
            }
            needs => needs,
        };
        self.needs.set_label(needs.as_deref().unwrap_or_default());
        self.needs.set_visible(needs.is_some());
    }

    /// Only what appears is made anew: the others keep the keyboard and what is being typed.
    fn show_fields(&self) {
        let options = self.session.read(|desk| desk.options());
        let mut shown = self.shown.borrow_mut();
        let keys = |fields: &[Field]| fields.iter().map(|field| field.key).collect::<Vec<_>>();
        if keys(&shown) != options.iter().map(|option| option.key).collect::<Vec<_>>() {
            shown.retain(|field| {
                let is_kept = options.iter().any(|option| option.key == field.key);
                if !is_kept {
                    self.fields.remove(&field.root);
                }
                is_kept
            });
            for (place, option) in options.iter().enumerate() {
                if shown.get(place).is_none_or(|field| field.key != option.key) {
                    let field = Field::new(&self.session, option);
                    let before = place.checked_sub(1).map(|before| &shown[before].root);
                    self.fields.insert_child_after(&field.root, before);
                    shown.insert(place, field);
                }
            }
        }
        self.fields.set_visible(!options.is_empty());
        for (field, option) in shown.iter().zip(&options) {
            field.refresh(option);
        }
    }

    fn show_notes(&self) {
        let advice = self.session.read(|desk| desk.notes());
        if *self.advice.borrow() == advice {
            return;
        }
        while let Some(child) = self.notes.first_child() {
            self.notes.remove(&child);
        }
        for one in &advice {
            let kind = match one.kind {
                AdviceKind::Locked => Kind::Locked,
                _ => Kind::Warning,
            };
            let session = self.session.clone();
            let run: Box<dyn Fn()> = match one.kind {
                AdviceKind::Locked => Box::new(move || session.run(|desk| desk.ask_passwords())),
                _ => Box::new(move || session.run(|desk| desk.retry())),
            };
            let button = one.kind.action().map(|key| (self.session.text(key), run));
            self.notes.append(&note(kind, None, &one.message, button));
            let is_new = !self.advice.borrow().contains(one);
            if is_new && one.kind == AdviceKind::NotStarted {
                self.notes
                    .announce(&one.message, gtk::AccessibleAnnouncementPriority::High);
            }
        }
        self.notes.set_visible(!advice.is_empty());
        self.advice.replace(advice);
    }

    /// Starts the job. When there is no folder for the results it is asked for first.
    pub fn start(&self) {
        if !self.start.is_sensitive() {
            return;
        }
        if self.session.needs_destination() {
            choose_folder(&self.start, &self.session, |session| {
                session.run(|desk| desk.start());
            });
        } else {
            self.session.run(|desk| desk.start());
        }
    }
}
