//! The menus, the window of the shortcuts and the one about the app.

use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, gio, glib};
use pdfapp_core::{APP_NAME, Lang, texts};
use pdfapp_linux::APP_ID;

use crate::commands::{COMMANDS, Command, Group, keys_of, tool_keys};
use crate::editor::{self, EditorView};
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

/// The same while there are pages in the editor: its menus are in the place of what is for the desk.
pub fn of_the_editor(view: &Rc<EditorView>) -> Option<editor::Menu> {
    let menus = view
        .session
        .read(|desk| desk.editor().map(|editor| editor.menus()))?;
    let mut menu = editor::Menu::new(view);
    let inside = gio::Menu::new();
    for one in menus {
        let entries = gio::Menu::new();
        menu.add(&entries, &one.entries);
        inside.append_submenu(Some(&one.label), &entries);
    }
    menu.model.append_section(None, &inside);
    let window = section(view.session.lang, &["shortcuts", "about"]);
    menu.model.append_section(None, &window);
    Some(menu)
}

/// Some commands together: those that cannot be done now are not there.
fn possible(lang: Lang, names: &[&str]) -> gio::Menu {
    let section = gio::Menu::new();
    for name in names {
        let item = item(lang, name);
        item.set_attribute_value("hidden-when", Some(&"action-disabled".to_variant()));
        section.append_item(&item);
    }
    section
}

/// The menu of the selected documents.
pub fn documents(lang: Lang) -> gio::Menu {
    let menu = gio::Menu::new();
    menu.append_section(None, &section(lang, &["open", "reveal"]));
    menu.append_section(
        None,
        &possible(lang, &["retry", "earlier", "later", "remove"]),
    );
    menu
}

/// The menu of the selected pages.
pub fn pages(lang: Lang) -> gio::Menu {
    let menu = gio::Menu::new();
    for names in [
        &["rotate-left", "rotate-right"][..],
        &["pages-earlier", "pages-later", "duplicate", "insert-pages"],
        &["cut-pages", "divide-pages"],
        &["delete-pages"],
    ] {
        menu.append_section(None, &possible(lang, names));
    }
    menu
}

/// A grid whose elements have a menu.
pub trait WithMenu {
    /// What the menu appears over.
    fn over(&self) -> gtk::Widget;
    fn grid(&self) -> &gtk::GridView;
    /// Something can be done with the elements.
    fn has_menu(&self) -> bool;
    /// The menu will be about the element at this place.
    fn take(&self, place: u32);
    /// The menu will be about the element with the keyboard, if there is one.
    fn take_focused(&self) -> bool;
    /// The place of the element with the keyboard.
    fn focused(&self) -> Option<u32>;
    /// The menu has gone: the keyboard is again on the element at a place, if it is still the
    /// one the menu was about.
    fn focus_again(&self, place: Option<u32>);
}

/// For the element at `place`, which has the keyboard again when the menu goes.
fn popover<V: WithMenu + 'static>(
    view: &Rc<V>,
    menu: &gio::Menu,
    place: Option<u32>,
) -> gtk::PopoverMenu {
    let popover = gtk::PopoverMenu::from_model(Some(menu));
    popover.set_parent(&view.over());
    popover.set_has_arrow(false);
    popover.set_halign(gtk::Align::Start);
    // It goes after its command has run, which needs it to find the window.
    let view = Rc::downgrade(view);
    popover.connect_closed(move |popover| {
        let (popover, view) = (popover.clone(), view.clone());
        glib::idle_add_local_once(move || {
            popover.unparent();
            if let Some(view) = view.upgrade() {
                view.focus_again(place);
            }
        });
    });
    popover
}

/// The second button on an element.
pub fn open_with_the_pointer<V: WithMenu + 'static>(
    view: &Rc<V>,
    item: &gtk::ListItem,
    cell: &gtk::Box,
    menu: &gio::Menu,
) {
    let click = gtk::GestureClick::builder()
        .button(gdk::BUTTON_SECONDARY)
        .build();
    let (this, item, menu) = (Rc::downgrade(view), item.clone(), menu.clone());
    click.connect_pressed(move |click, _, x, y| {
        let (Some(view), Some(cell)) = (this.upgrade(), click.widget()) else {
            return;
        };
        if !view.has_menu() {
            return;
        }
        view.take(item.position());
        let over = view.over();
        let point = gtk::graphene::Point::new(x as f32, y as f32);
        let Some(point) = cell.compute_point(&over, &point) else {
            return;
        };
        let popover = popover(&view, &menu, Some(item.position()));
        let point = gdk::Rectangle::new(point.x() as i32, point.y() as i32, 1, 1);
        popover.set_pointing_to(Some(&point));
        popover.popup();
        click.set_state(gtk::EventSequenceState::Claimed);
    });
    cell.add_controller(click);
}

/// The key of the menu, or Shift+F10, on the element with the keyboard.
pub fn open_with_the_keyboard<V: WithMenu + 'static>(view: &Rc<V>, menu: &gio::Menu) {
    let keys = gtk::ShortcutController::new();
    for trigger in ["Menu", "<Shift>F10"] {
        let (this, menu) = (Rc::downgrade(view), menu.clone());
        let press = gtk::CallbackAction::new(move |_, _| {
            let Some(view) = this.upgrade() else {
                return glib::Propagation::Proceed;
            };
            if !view.has_menu() || !view.take_focused() {
                return glib::Propagation::Proceed;
            }
            let popover = popover(&view, &menu, view.focused());
            let over = view.over();
            let focus = view.grid().focus_child();
            let place = focus.and_then(|child| child.compute_bounds(&over));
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
    view.grid().add_controller(keys);
}

pub fn shortcuts(session: &Session) -> adw::ShortcutsDialog {
    let dialog = adw::ShortcutsDialog::new();
    let groups = session.read(|desk| {
        desk.editor()
            .map(|_| desk.editor_shortcuts_of(&editor::OFFERED))
    });
    let is_editing = groups.is_some();
    for group in groups.unwrap_or_default() {
        let section = adw::ShortcutsSection::new(Some(&group.title));
        for row in group.rows {
            let keys = row.keys.iter();
            let keys = keys.filter_map(|keys| editor::accelerators(keys, session.lang));
            let keys: Vec<String> = keys.collect();
            section.add(adw::ShortcutsItem::new(&row.label, &keys.join(" ")));
        }
        dialog.add(section);
    }
    for (group, title) in [
        (Group::Files, "app.desk"),
        (Group::Pages, "app.group.pages"),
        (Group::Tools, "app.tools"),
        (Group::Window, "app.menu.window"),
    ] {
        // One by one there are none to put in order.
        if is_editing && group == Group::Pages {
            continue;
        }
        let section = adw::ShortcutsSection::new(Some(session.text(title)));
        let told = |command: &&Command| {
            let is_here = match command.group {
                Group::Editor => is_editing && group == Group::Tools,
                other => other == group,
            };
            is_here && !command.keys.is_empty()
        };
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
        if group == Group::Pages {
            // By a row.
            let keys = "<Alt>Up <Alt>Down";
            section.add(adw::ShortcutsItem::new(
                session.text("app.pages.move"),
                keys,
            ));
        }
        dialog.add(section);
    }
    dialog
}

pub fn about(session: &Session) -> adw::AboutDialog {
    let dialog = adw::AboutDialog::builder()
        .application_icon(APP_ID)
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
