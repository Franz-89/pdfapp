//! What came out of the job, and what to do with it.

use std::path::Path;
use std::rc::Rc;

use adw::prelude::*;
use gtk::accessible::Property;
use pdfapp_desk::{Saving, Summary, counted};

use crate::notes::{Kind, note};
use crate::panel::{Page, wide_button, words};
use crate::session::Session;

/// Also gives the first of the things to do, for the keyboard.
pub fn page(session: &Rc<Session>) -> (gtk::Widget, Option<gtk::Button>) {
    let Some(summary) = session.read(|desk| desk.summary().cloned()) else {
        return (gtk::Box::default().upcast(), None);
    };
    let page = Page::new(&summary.title(), Some(&summary.detail()));
    if let Some(place) = summary.place() {
        page.body.append(&place_line(&place, &summary.folders()));
    }
    if let Some(saving) = summary.saving() {
        page.body.append(&saving_box(&saving));
    }
    let things = gtk::Box::new(gtk::Orientation::Vertical, 8);
    let (told, more) = summary.told();
    for problem in &told {
        things.append(&note(
            Kind::Warning,
            Some(&problem.file),
            &problem.message,
            None,
        ));
    }
    if let Some(more) = more {
        things.append(&words(&more, &["caption", "dim-label"]));
    }
    for one in summary.notes() {
        let files = (one.files > 1).then(|| counted(session.lang, "app.files", one.files));
        things.append(&note(
            Kind::Information,
            files.as_deref(),
            &one.message,
            None,
        ));
    }
    things.set_visible(things.first_child().is_some());
    page.body.append(&things);
    let has_results = !summary.created().is_empty();
    let first = has_results.then(|| add_actions(session, &page, &summary));
    // Who listens must know that it is over, wherever they are.
    let news = format!("{}. {}", summary.title(), summary.detail());
    page.root.connect_map(move |page| {
        let page = page.upcast_ref::<gtk::Widget>();
        page.announce(&news, gtk::AccessibleAnnouncementPriority::Medium);
    });
    (page.root.upcast(), first)
}

fn place_line(place: &str, folders: &[&Path]) -> gtk::Box {
    let icon = gtk::Image::builder()
        .icon_name("folder-symbolic")
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    let paths: Vec<_> = folders
        .iter()
        .take(20)
        .map(|path| path.to_string_lossy())
        .collect();
    let line = gtk::Box::builder()
        .spacing(8)
        .tooltip_text(paths.join("\n"))
        .build();
    line.append(&icon);
    line.append(&words(place, &[]));
    line
}

/// How much smaller the files are.
fn saving_box(saving: &Saving) -> gtk::Box {
    let percent = words(&saving.percent, &["percent", "numeric", "accent"]);
    percent.update_property(&[Property::Label(&saving.spoken)]);
    let bar = gtk::ProgressBar::builder()
        .fraction(1.0 - saving.fraction)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    let column = gtk::Box::new(gtk::Orientation::Vertical, 8);
    column.append(&percent);
    column.append(&bar);
    column.append(&words(&saving.sizes, &["dim-label"]));
    column
}

type Action = Box<dyn Fn(&gtk::Button, &Rc<Session>)>;

fn add_actions(session: &Rc<Session>, page: &Page, summary: &Summary) -> gtk::Button {
    let created = summary.created().to_vec();
    let is_one = created.len() == 1;
    let add = |label: &str, is_main: bool, run: Action| {
        let button = wide_button(label, is_main);
        let session = session.clone();
        button.connect_clicked(move |button| run(button, &session));
        page.footer.append(&button);
        button
    };
    let open = is_one.then(|| {
        let file = created[0].clone();
        let open = move |button: &gtk::Button, session: &Rc<Session>| {
            crate::files::open(button, &file, session);
        };
        add(session.text("app.menu.open"), true, Box::new(open))
    });
    let reveal = move |button: &gtk::Button, session: &Rc<Session>| {
        crate::files::reveal(button, created.clone(), session);
    };
    let reveal = add(session.text("app.menu.reveal"), !is_one, Box::new(reveal));
    let next = |_: &gtk::Button, session: &Rc<Session>| {
        session.run(|desk| desk.continue_with_results());
    };
    add(session.text("app.action.continue"), false, Box::new(next));
    open.unwrap_or(reveal)
}
