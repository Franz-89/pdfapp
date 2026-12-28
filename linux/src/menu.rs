//! The menus, the window of the shortcuts and the one about the app.

use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, gio, glib};
use pdfapp_core::{APP_NAME, Lang, texts};

use crate::commands::{COMMANDS, Command, Group, keys_of, tool_keys};
use crate::desk::DeskView;
use crate::session::Session;

fn item(lang: Lang, name: &str) -> gio::MenuItem {
    let command = COMMANDS.iter().find(|command| command.name == name);
    let label = command.map(|command| texts::format(lang, command.text, &[APP_NAME]));
    let item = gio::MenuItem::new(label.as_deref(), Some(&format!("win.{name}")));
    if let Some(keys) = keys_of(name) {
        item.set_attribute_value("accel", Some(&keys.to_variant()));
    }
    item
}

fn section(lang: Lang, names: &[&str]) -> gio::Menu {
    let section = gio::Menu::new();
    names
        .iter()
        .for_each(|name| section.append_item(&item(lang, name)));
    section
}

/// The menu of the window.
pub fn main(lang: Lang) -> gio::Menu {
    let menu = gio::Menu::new();
    menu.append_section(None, &section(lang, &["select-all"]));
    menu.append_section(None, &section(lang, &["shortcuts", "about"]));
    menu
}

/// The menu of the selected documents.
pub fn documents(lang: Lang) -> gio::Menu {
    let menu = gio::Menu::new();
    menu.append_section(None, &section(lang, &["open", "reveal"]));
    // What cannot be done now is not there.
    let edits = gio::Menu::new();
    for name in ["retry", "earlier", "later", "remove"] {
        let item = item(lang, name);
        item.set_attribute_value("hidden-when", Some(&"action-disabled".to_variant()));
        edits.append_item(&item);
    }
    menu.append_section(None, &edits);
    menu
}

/// For the document at `position`, which has the keyboard again when the menu goes.
fn popover(desk: &Rc<DeskView>, menu: &gio::Menu, position: Option<u32>) -> gtk::PopoverMenu {
    let popover = gtk::PopoverMenu::from_model(Some(menu));
    popover.set_parent(&desk.root);
    popover.set_has_arrow(false);
    popover.set_halign(gtk::Align::Start);
    // It goes after its command has run, which needs it to find the window.
    let desk = Rc::downgrade(desk);
    popover.connect_closed(move |popover| {
        let (popover, desk) = (popover.clone(), desk.clone());
        glib::idle_add_local_once(move || {
            popover.unparent();
            if let Some(desk) = desk.upgrade() {
                desk.focus_again(position);
            }
        });
    });
    popover
}

/// The second button on a document.
pub fn open_with_the_pointer(
    desk: &Rc<DeskView>,
    item: &gtk::ListItem,
    cell: &gtk::Box,
    menu: &gio::Menu,
) {
    let click = gtk::GestureClick::builder()
        .button(gdk::BUTTON_SECONDARY)
        .build();
    let (this, item, menu) = (Rc::downgrade(desk), item.clone(), menu.clone());
    click.connect_pressed(move |click, _, x, y| {
        let (Some(desk), Some(cell)) = (this.upgrade(), click.widget()) else {
            return;
        };
        desk.select_for_menu(item.position());
        let point = gtk::graphene::Point::new(x as f32, y as f32);
        let Some(point) = cell.compute_point(&desk.root, &point) else {
            return;
        };
        let popover = popover(&desk, &menu, Some(item.position()));
        let point = gdk::Rectangle::new(point.x() as i32, point.y() as i32, 1, 1);
        popover.set_pointing_to(Some(&point));
        popover.popup();
        click.set_state(gtk::EventSequenceState::Claimed);
    });
    cell.add_controller(click);
}

/// The key of the menu, or Shift+F10, on the document with the keyboard.
pub fn open_with_the_keyboard(desk: &Rc<DeskView>, menu: &gio::Menu) {
    let keys = gtk::ShortcutController::new();
    for trigger in ["Menu", "<Shift>F10"] {
        let (this, menu) = (Rc::downgrade(desk), menu.clone());
        let press = gtk::CallbackAction::new(move |_, _| {
            let Some(desk) = this.upgrade() else {
                return glib::Propagation::Proceed;
            };
            desk.select_focused();
            if desk.target().is_empty() {
                return glib::Propagation::Proceed;
            }
            let popover = popover(&desk, &menu, desk.focused());
            let focus = desk.grid.focus_child();
            let place = focus.and_then(|child| child.compute_bounds(&desk.root));
            if let Some(place) = place {
                let middle = place.center();
                let point = gdk::Rectangle::new(middle.x() as i32, middle.y() as i32, 1, 1);
                popover.set_pointing_to(Some(&point));
            }
            popover.popup();
            glib::Propagation::Stop
        });
        let trigger = gtk::ShortcutTrigger::parse_string(trigger);
        keys.add_shortcut(gtk::Shortcut::new(trigger, Some(press)));
    }
    desk.grid.add_controller(keys);
}

pub fn shortcuts(session: &Session) -> adw::ShortcutsDialog {
    let dialog = adw::ShortcutsDialog::new();
    for (group, title) in [
        (Group::Files, "app.desk"),
        (Group::Tools, "app.tools"),
        (Group::Window, "app.menu.window"),
    ] {
        let section = adw::ShortcutsSection::new(Some(session.text(title)));
        let told = |command: &&Command| command.group == group && !command.keys.is_empty();
        if group == Group::Tools {
            for (tool, keys) in tool_keys() {
                let name = texts::tool_name(session.lang, tool);
                section.add(adw::ShortcutsItem::new(name, &keys));
            }
        }
        for command in COMMANDS.iter().filter(told) {
            let title = texts::format(session.lang, command.text, &[APP_NAME]);
            // Several keys are apart with a space.
            let keys = command.keys.iter().filter(|keys| !keys.contains("KP_"));
            let keys: Vec<&str> = keys.copied().collect();
            let title = title.trim_end_matches('…');
            section.add(adw::ShortcutsItem::new(title, &keys.join(" ")));
        }
        dialog.add(section);
    }
    dialog
}

pub fn about(session: &Session) -> adw::AboutDialog {
    let dialog = adw::AboutDialog::builder()
        .application_name(APP_NAME)
        .version(env!("CARGO_PKG_VERSION"))
        .comments(session.text("cli.about"))
        .license_type(gtk::License::_0bsd)
        .website(env!("CARGO_PKG_REPOSITORY"))
        .build();
    dialog.add_legal_section("PDFium", None, gtk::License::Bsd3, None);
    dialog.add_legal_section("qpdf", None, gtk::License::Apache20, None);
    dialog.add_legal_section("GTK, libadwaita", None, gtk::License::Lgpl21, None);
    dialog
}
