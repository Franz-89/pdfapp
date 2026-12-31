//! The menus of the editor: the words, the keys and what can be done are asked each time that one is opened.

use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, gio, glib};
use pdfapp_core::{Lang, texts};
use pdfapp_desk::editor::{Command, Editor, Entry, Item, Key, Shortcut};

use pdfapp_page::Point;

use super::EditorView;

/// The group of the actions of a menu, for the widget that opens it.
const GROUP: &str = "editor";

/// A menu being made, and its actions.
pub struct Menu {
    pub model: gio::Menu,
    actions: gio::SimpleActionGroup,
    view: Rc<EditorView>,
    /// Where it was opened on the pages: what is pasted from it goes there.
    at: Option<Point>,
    count: usize,
}

impl Menu {
    pub fn new(view: &Rc<EditorView>) -> Menu {
        Menu {
            model: gio::Menu::new(),
            actions: gio::SimpleActionGroup::new(),
            view: view.clone(),
            at: None,
            count: 0,
        }
    }

    pub fn of(view: &Rc<EditorView>, entries: &[Entry], at: Option<Point>) -> Menu {
        let mut menu = Menu::new(view);
        menu.at = at;
        let model = menu.model.clone();
        menu.add(&model, entries);
        menu
    }

    /// Some entries, in as many sections as the lines between them make.
    pub fn add(&mut self, model: &gio::Menu, entries: &[Entry]) {
        for group in entries.split(|entry| *entry == Entry::Line) {
            let section = gio::Menu::new();
            for entry in group {
                if let Entry::Item(item) = entry {
                    section.append_item(&self.item(item));
                }
            }
            model.append_section(None, &section);
        }
    }

    fn item(&mut self, item: &Item) -> gio::MenuItem {
        let name = format!("command-{}", self.count);
        self.count += 1;
        let action = match item.is_checked {
            Some(is_on) => gio::SimpleAction::new_stateful(&name, None, &is_on.to_variant()),
            None => gio::SimpleAction::new(&name, None),
        };
        action.set_enabled(item.is_enabled);
        let (view, command, at) = (Rc::downgrade(&self.view), item.command, self.at);
        action.connect_activate(move |_, _| {
            let view = view.clone();
            // The menu is still open, and has the keyboard.
            glib::idle_add_local_once(move || {
                if let Some(view) = view.upgrade() {
                    view.run_at(command, at);
                    // Also from a menu of the window: the button that opened it would keep it.
                    view.take_the_keyboard();
                }
            });
        });
        self.actions.add_action(&action);
        let entry = gio::MenuItem::new(Some(&item.label), Some(&format!("{GROUP}.{name}")));
        if let Some(keys) = item.shortcut.as_ref().and_then(accelerator) {
            entry.set_attribute_value("accel", Some(&keys.to_variant()));
        }
        entry
    }

    /// Lets a widget run what is in the menu.
    pub fn give_to(&self, widget: &impl IsA<gtk::Widget>) {
        widget.insert_action_group(GROUP, Some(&self.actions));
    }
}

/// The keys as GTK writes them, such as `<Control>z`: it shows them as the system does.
pub fn accelerator(shortcut: &Shortcut) -> Option<String> {
    let key = match shortcut.key {
        Key::Left => gdk::Key::Left,
        Key::Right => gdk::Key::Right,
        Key::Up => gdk::Key::Up,
        Key::Down => gdk::Key::Down,
        Key::Home => gdk::Key::Home,
        Key::End => gdk::Key::End,
        Key::PageUp => gdk::Key::Page_Up,
        Key::PageDown => gdk::Key::Page_Down,
        Key::Backspace => gdk::Key::BackSpace,
        Key::Delete => gdk::Key::Delete,
        Key::Enter => gdk::Key::Return,
        Key::Escape => gdk::Key::Escape,
        Key::Tab => gdk::Key::Tab,
        Key::F2 => gdk::Key::F2,
        Key::Character('+') => gdk::Key::plus,
        Key::Character('-') => gdk::Key::minus,
        // The letters and the digits are called as they are written.
        Key::Character(character) => gdk::Key::from_name(character.to_string())?,
        Key::Digit(digit) => gdk::Key::from_name(digit.to_string())?,
    };
    let mut held = gdk::ModifierType::empty();
    held.set(gdk::ModifierType::SHIFT_MASK, shortcut.held.shift);
    held.set(gdk::ModifierType::CONTROL_MASK, shortcut.held.primary);
    held.set(gdk::ModifierType::ALT_MASK, shortcut.held.alt);
    Some(gtk::accelerator_name(key, held).into())
}

/// Keys as people write them in this language, such as "Ctrl+Maiusc+Z" or "Alt+←→", as GTK writes them, for the
/// window of the shortcuts, which draws each key. Several are apart with a space.
pub fn accelerators(written: &str, lang: Lang) -> Option<String> {
    let name = |key: &str| texts::get(lang, key);
    let mut key = written;
    let mut held = String::new();
    for (word, sign) in [
        ("Ctrl", "<Control>"),
        ("Alt", "<Alt>"),
        (name("app.key.shift"), "<Shift>"),
    ] {
        if let Some(rest) = key
            .strip_prefix(word)
            .and_then(|rest| rest.strip_prefix('+'))
        {
            (key, held) = (rest, held + sign);
        }
    }
    let named = [
        (name("app.key.delete"), "Delete"),
        (name("app.key.enter"), "Return"),
        (name("app.key.page-up"), "Page_Up"),
        (name("app.key.page-down"), "Page_Down"),
        (name("app.key.tab"), "Tab"),
        (name("app.key.space"), "space"),
        (name("app.key.home"), "Home"),
        (name("app.key.end"), "End"),
        ("Esc", "Escape"),
        ("F2", "F2"),
    ];
    if let Some((_, key)) = named.iter().find(|(word, _)| *word == key) {
        return Some(format!("{held}{key}"));
    }
    // Only the arrows are written together: a word that is not here is no key.
    let is_one = key.chars().count() == 1;
    let one = |sign: char| {
        let key = match sign {
            '←' => "Left".to_owned(),
            '→' => "Right".to_owned(),
            '↑' => "Up".to_owned(),
            '↓' => "Down".to_owned(),
            '⌫' => "BackSpace".to_owned(),
            '+' => "plus".to_owned(),
            '-' => "minus".to_owned(),
            sign if is_one && sign.is_ascii_alphanumeric() => sign.to_lowercase().to_string(),
            _ => return None,
        };
        Some(format!("{held}{key}"))
    };
    let keys: Option<Vec<String>> = key.chars().map(one).collect();
    keys.filter(|keys| !keys.is_empty())
        .map(|keys| keys.join(" "))
}

/// The words of a button with only an icon: what it does and its keys.
pub fn tooltip(editor: &Editor, command: Command) -> String {
    let item = editor.item(command);
    match &item.shortcut {
        Some(shortcut) => format!("{} ({})", item.label, shortcut.words),
        None => item.label,
    }
}

impl EditorView {
    /// The menu for the right button at a point of the canvas, or for the key of the menus.
    pub fn open_menu(self: &Rc<Self>, at: Option<(f64, f64)>) {
        let at = at.map(|(x, y)| self.canvas.to_editor(x, y));
        let Some(menu) = self.edit(|editor| Some(editor.open_menu(at))) else {
            return;
        };
        let entries = Menu::of(self, &menu.entries, at);
        let popover = gtk::PopoverMenu::from_model(Some(&entries.model));
        entries.give_to(&popover);
        popover.set_parent(&self.over);
        popover.set_has_arrow(false);
        popover.set_halign(gtk::Align::Start);
        let point = gtk::graphene::Point::new(menu.at.x as f32, menu.at.y as f32);
        let point = self.canvas.compute_point(&self.over, &point);
        if let Some(point) = point {
            let place = gdk::Rectangle::new(point.x() as i32, point.y() as i32, 1, 1);
            popover.set_pointing_to(Some(&place));
        }
        let this = Rc::downgrade(self);
        popover.connect_closed(move |popover| {
            let (popover, view) = (popover.clone(), this.clone());
            // After its command, which needs it to find its actions.
            glib::idle_add_local_once(move || {
                popover.unparent();
                if let Some(view) = view.upgrade() {
                    view.take_the_keyboard();
                }
            });
        });
        popover.popup();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn written_keys_become_those_of_gtk() {
        let it = |written| accelerators(written, Lang::It).unwrap();
        assert_eq!(it("Ctrl+Maiusc+Z"), "<Control><Shift>z");
        assert_eq!(it("Pag giù"), "Page_Down");
        assert_eq!(it("Alt+←→"), "<Alt>Left <Alt>Right");
        assert_eq!(it("Ctrl++"), "<Control>plus");
        let en = |written| accelerators(written, Lang::En).unwrap();
        assert_eq!(en("Shift+Tab"), "<Shift>Tab");
        assert_eq!(en("Del"), "Delete");
        assert_eq!(accelerators("Meta+Q", Lang::En), None);
    }
}
