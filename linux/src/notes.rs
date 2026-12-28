//! Something to know, in a quiet box with its icon.

use adw::prelude::*;

use crate::panel::words;

pub enum Kind {
    Warning,
    Information,
    Locked,
}

/// What a button says and what it does.
pub type Answer<'a> = (&'a str, Box<dyn Fn()>);

pub fn note(kind: Kind, title: Option<&str>, message: &str, button: Option<Answer>) -> gtk::Box {
    use pdfapp_linux::icons;

    let (icon, class) = match kind {
        Kind::Warning => (icons::WARNING, "warning"),
        Kind::Information => (icons::INFORMATION, "dim-label"),
        Kind::Locked => (icons::LOCKED, "dim-label"),
    };
    let icon = gtk::Image::builder()
        .icon_name(icon)
        .valign(gtk::Align::Start)
        .css_classes([class])
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    let column = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(2)
        .hexpand(true)
        .build();
    if let Some(title) = title {
        column.append(&words(title, &["heading"]));
    }
    column.append(&words(message, &["message"]));
    if let Some((label, run)) = button {
        let button = gtk::Button::builder()
            .label(label)
            .halign(gtk::Align::Start)
            .margin_top(6)
            .build();
        button.connect_clicked(move |_| run());
        column.append(&button);
    }
    let note = gtk::Box::builder()
        .spacing(10)
        .css_classes(["card", "note"])
        .accessible_role(gtk::AccessibleRole::Group)
        .build();
    note.append(&icon);
    note.append(&column);
    note
}
