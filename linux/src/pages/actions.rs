//! What can be done to the selected pages: it takes the place of the option with their list.

use adw::prelude::*;
use gtk::accessible::Property;

use crate::commands;
use crate::panel::words;
use crate::session::Session;

/// Between two buttons.
const SPACE: i32 = 7;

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
    let buttons = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(SPACE)
        .css_classes(["actions"])
        .build();
    // Two in a line, or one under the other when their words do not fit.
    for line in [
        &[
            ("rotate-left", "object-rotate-left-symbolic"),
            ("rotate-right", "object-rotate-right-symbolic"),
        ][..],
        &[
            ("duplicate", "edit-copy-symbolic"),
            ("delete-pages", "user-trash-symbolic"),
        ],
        &[("insert-pages", "list-add-symbolic")],
        &[("reset-pages", "document-revert-symbolic")],
    ] {
        let pair = adw::WrapBox::builder()
            .child_spacing(SPACE)
            .line_spacing(SPACE)
            .justify(adw::JustifyMode::Fill)
            .justify_last_line(true)
            .build();
        for (command, icon) in line {
            pair.append(&button(session, command, icon));
        }
        buttons.append(&pair);
    }
    root.append(&buttons);
    root
}

fn button(session: &Session, command: &str, icon: &str) -> gtk::Button {
    let label = commands::text_of(session, command);
    let content = gtk::Box::builder()
        .halign(gtk::Align::Center)
        .spacing(5)
        .build();
    content.append(&gtk::Image::from_icon_name(icon));
    let words = gtk::Label::builder()
        .label(label)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .build();
    content.append(&words);
    let button = gtk::Button::builder()
        .child(&content)
        .action_name(format!("win.{command}"))
        // After a click the keyboard is still on the pages.
        .focus_on_click(false)
        .tooltip_text(commands::tooltip(session, command))
        .build();
    button.update_property(&[Property::Label(label)]);
    button
}
