//! What can be done from the menus and with the keyboard.

use std::rc::{Rc, Weak};

use adw::prelude::*;
use gtk::{gdk, gio, glib};

use crate::session::Session;
use crate::window::Window;

/// Where a shortcut is told in the window of the shortcuts.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Files,
    Tools,
    Window,
}

pub struct Command {
    /// Of the action, in the group `win`.
    pub name: &'static str,
    /// The key of its text.
    pub text: &'static str,
    /// The first one is the one that is told.
    pub keys: &'static [&'static str],
    pub group: Group,
    /// What is typed in a field has its own meaning for these keys.
    is_of_text: bool,
}

const fn command(
    name: &'static str,
    text: &'static str,
    keys: &'static [&'static str],
    group: Group,
) -> Command {
    Command {
        name,
        text,
        keys,
        group,
        is_of_text: false,
    }
}

const fn of_text(command: Command) -> Command {
    Command {
        is_of_text: true,
        ..command
    }
}

pub const COMMANDS: &[Command] = &[
    command(
        "add-files",
        "app.menu.add-files",
        &["<Control>o"],
        Group::Files,
    ),
    command("open", "app.menu.open", &[], Group::Files),
    command(
        "reveal",
        "app.menu.reveal",
        &["<Control><Alt>o"],
        Group::Files,
    ),
    command(
        "retry",
        "app.action.retry",
        &["<Control>r", "F5"],
        Group::Files,
    ),
    of_text(command(
        "remove",
        "app.action.remove",
        &["Delete", "KP_Delete"],
        Group::Files,
    )),
    command("earlier", "app.action.earlier", &["<Alt>Up"], Group::Files),
    command("later", "app.action.later", &["<Alt>Down"], Group::Files),
    of_text(command(
        "select-all",
        "app.menu.select-all",
        &["<Control>a"],
        Group::Files,
    )),
    of_text(command(
        "undo",
        "app.menu.undo",
        &["<Control>z"],
        Group::Files,
    )),
    of_text(command(
        "redo",
        "app.menu.redo",
        &["<Shift><Control>z", "<Control>y"],
        Group::Files,
    )),
    command(
        "search",
        "app.menu.find-tool",
        &["<Control>f"],
        Group::Tools,
    ),
    command(
        "start",
        "app.menu.start",
        &["<Control>Return", "<Control>KP_Enter"],
        Group::Tools,
    ),
    command("stop", "app.menu.stop", &["Escape"], Group::Tools),
    command(
        "back",
        "app.menu.back",
        &["Escape", "<Alt>Left"],
        Group::Tools,
    ),
    command(
        "shortcuts",
        "app.menu.shortcuts",
        &["<Control>question"],
        Group::Window,
    ),
    command("about", "app.menu.about", &[], Group::Window),
    command(
        "close",
        "app.menu.quit",
        &["<Control>q", "<Control>w"],
        Group::Window,
    ),
];

/// The keys that the menus show beside a command.
pub fn keys_of(name: &str) -> Option<&'static str> {
    let command = COMMANDS.iter().find(|command| command.name == name)?;
    command.keys.first().copied()
}

/// Makes the actions of the window and gives them their keys.
pub fn install(window: &Rc<Window>) {
    for command in COMMANDS {
        let action = gio::SimpleAction::new(command.name, None);
        let (this, name) = (Rc::downgrade(window), command.name);
        action.connect_activate(move |_, _| {
            if let Some(window) = this.upgrade() {
                run(&window, name);
            }
        });
        window.root.add_action(&action);
    }

    let shortcuts = gtk::ShortcutController::new();
    // After the element with the keyboard: a list, a field or a menu may want the same key.
    shortcuts.set_propagation_phase(gtk::PropagationPhase::Bubble);
    for command in COMMANDS {
        for keys in command.keys {
            let this = Rc::downgrade(window);
            let press = gtk::CallbackAction::new(move |_, _| pressed(&this, command));
            let trigger = gtk::ShortcutTrigger::parse_string(keys);
            shortcuts.add_shortcut(gtk::Shortcut::new(trigger, Some(press)));
        }
    }
    window.root.add_controller(shortcuts);
    refresh(window);
}

fn pressed(window: &Weak<Window>, command: &Command) -> glib::Propagation {
    let Some(window) = window.upgrade() else {
        return glib::Propagation::Proceed;
    };
    let focus = gtk::prelude::GtkWindowExt::focus(&window.root);
    let is_typing = focus.is_some_and(|focus| focus.is::<gtk::Text>());
    // A dialog has the window for itself.
    let is_busy = window.root.visible_dialog().is_some();
    let action = window.root.lookup_action(command.name);
    let is_possible = action.is_some_and(|action| action.is_enabled());
    if is_busy || !is_possible || (command.is_of_text && is_typing) {
        return glib::Propagation::Proceed;
    }
    run(&window, command.name);
    glib::Propagation::Stop
}

fn run(window: &Rc<Window>, name: &str) {
    let (session, desk) = (&window.session, &window.desk);
    let paths = || desk.target().into_iter().map(|file| file.path);
    match name {
        "add-files" => crate::files::choose(&desk.root, session),
        "open" => paths().for_each(|path| crate::files::open(&desk.root, &path, session)),
        "reveal" => crate::files::reveal(&desk.root, paths().collect(), session),
        "retry" => session.run(|desk| desk.retry()),
        "remove" => {
            let files = desk.selection_set();
            session.run(|desk| desk.remove(&files));
        }
        "earlier" => desk.shift(false),
        "later" => desk.shift(true),
        "select-all" => drop(desk.selection.select_all()),
        "undo" => session.run(|desk| desk.undo()),
        "redo" => session.run(|desk| desk.redo()),
        "search" => window.panel.search(),
        "start" => window.panel.start(),
        "stop" => session.run(|desk| desk.stop()),
        "back" => session.run(|desk| desk.go_back()),
        "shortcuts" => crate::menu::shortcuts(session).present(Some(&window.root)),
        "about" => crate::menu::about(session).present(Some(&window.root)),
        "close" => window.root.close(),
        _ => {}
    }
}

/// What can be done now.
pub fn refresh(window: &Window) {
    let (session, desk) = (&window.session, &window.desk);
    let target = desk.target();
    let has_selection = !desk.selected().is_empty();
    let is_there = |file: &pdfapp_desk::FileView| file.state != pdfapp_desk::FileState::Failed;
    let is_running = desk.is_running();
    let states = session.read(|desk| {
        [
            ("add-files", desk.can_add_files()),
            ("open", !target.is_empty()),
            ("reveal", !target.is_empty()),
            (
                "retry",
                desk.can_edit_files() && !target.iter().all(is_there),
            ),
            ("remove", desk.can_edit_files() && has_selection),
            ("earlier", desk.can_order_files() && has_selection),
            ("later", desk.can_order_files() && has_selection),
            ("select-all", !desk.shown().is_empty()),
            ("undo", desk.undo_name().is_some()),
            ("redo", desk.redo_name().is_some()),
            ("search", !is_running),
            ("start", desk.can_run()),
            ("stop", is_running && !desk.is_stopping()),
            ("back", desk.can_go_back()),
        ]
    });
    for (name, is_enabled) in states {
        let action = window.root.lookup_action(name);
        if let Some(action) = action.and_downcast::<gio::SimpleAction>() {
            action.set_enabled(is_enabled);
        }
    }
}

/// The keys as people read them, such as `Ctrl+O`.
pub fn told(keys: &str) -> Option<String> {
    let (key, modifiers) = gtk::accelerator_parse(keys)?;
    (key != gdk::Key::VoidSymbol).then(|| gtk::accelerator_get_label(key, modifiers).into())
}

/// The words for a button that has only an icon, with its keys.
pub fn tooltip(session: &Session, name: &str) -> String {
    let command = COMMANDS.iter().find(|command| command.name == name);
    let Some(command) = command else {
        return String::new();
    };
    let text = session.text(command.text).trim_end_matches('…').to_owned();
    match command.keys.first().and_then(|keys| told(keys)) {
        Some(keys) => format!("{text} ({keys})"),
        None => text,
    }
}
