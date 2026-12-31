//! Between the tools and the pages: what came of saving, and that the document has changed on the disk.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use pdfapp_desk::editor::Editor;
use pdfapp_desk::{Desk, Stage};
use pdfapp_linux::icons;

use super::EditorView;
use crate::panel::words;
use crate::session::Session;

pub struct Strip {
    pub root: gtk::Box,
    outdated: adw::Banner,
    results: gtk::Revealer,
    /// What came out, not to say it twice.
    told: RefCell<Option<String>>,
}

impl Strip {
    pub fn new(session: &Rc<Session>) -> Strip {
        let outdated = adw::Banner::builder()
            .button_label(session.text("app.editor.outdated.accept"))
            .use_markup(false)
            .build();
        let this = session.clone();
        outdated.connect_button_clicked(move |_| this.run(Desk::accept_new_document));
        let results = gtk::Revealer::builder()
            .transition_type(gtk::RevealerTransitionType::SlideDown)
            .build();
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .build();
        root.append(&outdated);
        root.append(&results);
        Strip {
            root,
            outdated,
            results,
            told: RefCell::default(),
        }
    }

    pub fn refresh(&self, view: &Rc<EditorView>) {
        let session = &view.session;
        let outdated = session.read(|desk| {
            let editor = desk.editor().filter(|editor| editor.is_outdated())?;
            Some(Editor::outdated_text(editor))
        });
        if let Some(words) = &outdated {
            self.outdated.set_title(words);
        }
        // Its button goes away with it.
        let had_keyboard = crate::keyboard::holder(&self.outdated).is_some();
        self.outdated.set_revealed(outdated.is_some());
        if had_keyboard && outdated.is_none() {
            view.take_the_keyboard();
        }

        let has_results = session.read(|desk| Some(desk.stage())) == Some(Stage::Results);
        if !has_results {
            if self.told.take().is_some() {
                let had_keyboard = crate::keyboard::holder(&self.results).is_some();
                self.results.set_reveal_child(false);
                if had_keyboard {
                    view.take_the_keyboard();
                }
            }
            return;
        }
        if self.told.borrow().is_some() {
            return;
        }
        let Some((shown, said)) = results(session) else {
            return;
        };
        self.results.set_child(Some(&shown));
        self.results.set_reveal_child(true);
        // Who listens must know that it is over, wherever they are.
        view.canvas
            .announce(&said, gtk::AccessibleAnnouncementPriority::Medium);
        self.told.replace(Some(said));
    }
}

type Action = Box<dyn Fn(&gtk::Button, &Rc<Session>)>;

/// What came out, with what to do with it, and what to say of it.
fn results(session: &Rc<Session>) -> Option<(gtk::Box, String)> {
    let summary = session.read(|desk| desk.summary().cloned())?;
    let created = summary.created().first().cloned();
    let icon = gtk::Image::builder()
        .icon_name(match created {
            Some(_) => "object-select-symbolic",
            None => icons::WARNING,
        })
        .css_classes([if created.is_some() {
            "accent"
        } else {
            "warning"
        }])
        .valign(gtk::Align::Start)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    let column = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(2)
        .hexpand(true)
        .build();
    // Where it is says more than how many: it is always one.
    let detail = summary.place().unwrap_or_else(|| summary.detail());
    let name = created.as_ref().and_then(|path| path.file_name());
    let title = match name {
        Some(name) => format!("{}: {}", summary.title(), name.to_string_lossy()),
        None => summary.title(),
    };
    column.append(&words(&title, &["heading"]));
    column.append(&words(&detail, &["dim-label", "message"]));
    let mut said = format!("{title}. {detail}");
    let (problems, _) = summary.told();
    let notes = summary.notes().iter().map(|note| note.message.clone());
    for message in problems
        .into_iter()
        .map(|problem| problem.message)
        .chain(notes)
    {
        column.append(&words(&message, &["message"]));
        said = format!("{said} {message}");
    }
    let buttons = adw::WrapBox::builder()
        .child_spacing(6)
        .line_spacing(6)
        .valign(gtk::Align::Center)
        .build();
    let add = |label: &str, run: Action| {
        let button = gtk::Button::with_label(label);
        let session = session.clone();
        button.connect_clicked(move |button| run(button, &session));
        buttons.append(&button);
    };
    if let Some(file) = created {
        let path = file.clone();
        add(
            session.text("app.menu.open"),
            Box::new(move |button, session| crate::files::open(button, &path, session)),
        );
        add(
            session.text("app.menu.reveal"),
            Box::new(move |button, session| {
                crate::files::reveal(button, vec![file.clone()], session);
            }),
        );
        add(
            session.text("app.action.continue"),
            Box::new(|_, session| session.run(Desk::continue_with_results)),
        );
    }
    let close = gtk::Button::builder()
        .icon_name("window-close-symbolic")
        .tooltip_text(session.text("app.menu.back"))
        .valign(gtk::Align::Center)
        .css_classes(["flat", "circular"])
        .build();
    close.update_property(&[gtk::accessible::Property::Label(
        session.text("app.menu.back"),
    )]);
    let this = session.clone();
    close.connect_clicked(move |_| this.run(Desk::go_back));
    let strip = gtk::Box::builder()
        .spacing(12)
        .css_classes(["strip"])
        .accessible_role(gtk::AccessibleRole::Group)
        .build();
    strip.append(&icon);
    strip.append(&column);
    strip.append(&buttons);
    strip.append(&close);
    Some((strip, said))
}
