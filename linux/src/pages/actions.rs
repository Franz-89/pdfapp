//! What can be done to the selected pages: it takes the place of the option with their list.

use adw::prelude::*;
use gtk::accessible::Property;

use crate::commands;
use crate::panel::words;
use crate::session::Session;

/// The buttons of the panel, each for a command of the window.
pub fn new(session: &Session) -> gtk::Box {
    let root = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .build();
    root.append(&words(
        session.text("app.pages.hint"),
        &["caption", "dim-label"],
    ));
    // Two in a line, as long as their words fit.
    let buttons = adw::WrapBox::builder()
        .child_spacing(8)
        .line_spacing(8)
        .justify(adw::JustifyMode::Fill)
        .justify_last_line(true)
        .line_homogeneous(true)
        .build();
    for (command, icon) in [
        ("rotate-left", "object-rotate-left-symbolic"),
        ("rotate-right", "object-rotate-right-symbolic"),
        ("duplicate", "edit-copy-symbolic"),
        ("delete-pages", "user-trash-symbolic"),
        ("insert-pages", "list-add-symbolic"),
        ("reset-pages", "document-revert-symbolic"),
    ] {
        buttons.append(&button(session, command, icon));
    }
    root.append(&buttons);
    root
}

fn button(session: &Session, command: &str, icon: &str) -> gtk::Button {
    let label = commands::text_of(session, command);
    let content = adw::ButtonContent::builder()
        .icon_name(icon)
        .label(label)
        .can_shrink(true)
        .build();
    let button = gtk::Button::builder()
        .child(&content)
        .action_name(format!("win.{command}"))
        .tooltip_text(commands::tooltip(session, command))
        .build();
    button.update_property(&[Property::Label(label)]);
    button
}
