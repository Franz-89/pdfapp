//! What can be done from the menus and with the keyboard.

use std::rc::{Rc, Weak};

use adw::prelude::*;
use gtk::{gdk, gio, glib};
use pdfapp_core::ToolId;
use pdfapp_desk::PageCommand;
use pdfapp_desk::editor::Command as InEditor;

use crate::session::Session;
use crate::window::Window;

/// Where a shortcut is told in the window of the shortcuts.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Files,
    Pages,
    Tools,
    /// Only while there are pages in it.
    Editor,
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
    /// What it does to the selected pages.
    on_pages: Option<PageCommand>,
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
        on_pages: None,
    }
}

const fn on_pages(command: Command, does: PageCommand) -> Command {
    Command {
        on_pages: Some(does),
        ..command
    }
}

const PAGES: Group = Group::Pages;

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
    command(
        "remove",
        "app.action.remove",
        &["Delete", "KP_Delete"],
        Group::Files,
    ),
    command("earlier", "app.action.earlier", &["<Alt>Up"], Group::Files),
    command("later", "app.action.later", &["<Alt>Down"], Group::Files),
    command(
        "select-all",
        "app.menu.select-all",
        &["<Control>a"],
        Group::Files,
    ),
    command("undo", "app.menu.undo", &["<Control>z"], Group::Files),
    command(
        "redo",
        "app.menu.redo",
        &["<Shift><Control>z", "<Control>y"],
        Group::Files,
    ),
    on_pages(
        command(
            "rotate-left",
            "app.pages.rotate-left",
            &["<Control>l"],
            PAGES,
        ),
        PageCommand::RotateLeft,
    ),
    // The same key tries again with the files that failed: never both at once.
    on_pages(
        command(
            "rotate-right",
            "app.pages.rotate-right",
            &["<Control>r"],
            PAGES,
        ),
        PageCommand::RotateRight,
    ),
    on_pages(
        command("duplicate", "app.pages.duplicate", &["<Control>d"], PAGES),
        PageCommand::Duplicate,
    ),
    on_pages(
        command(
            "delete-pages",
            "app.pages.delete",
            &["Delete", "KP_Delete"],
            PAGES,
        ),
        PageCommand::Delete,
    ),
    on_pages(
        command("pages-earlier", "app.action.earlier", &["<Alt>Left"], PAGES),
        PageCommand::Earlier,
    ),
    on_pages(
        command("pages-later", "app.action.later", &["<Alt>Right"], PAGES),
        PageCommand::Later,
    ),
    command("insert-pages", "app.pages.insert", &[], PAGES),
    on_pages(
        command("reset-pages", "app.pages.reset", &[], PAGES),
        PageCommand::Reset,
    ),
    command("cut-pages", "app.pages.cut-key", &["<Control>x"], PAGES),
    on_pages(
        command("divide-pages", "app.pages.divide", &["<Control>k"], PAGES),
        PageCommand::Divide,
    ),
    command(
        "larger",
        "app.menu.zoom-in",
        &["<Control>plus", "<Control>equal", "<Control>KP_Add"],
        PAGES,
    ),
    command(
        "smaller",
        "app.menu.zoom-out",
        &["<Control>minus", "<Control>KP_Subtract"],
        PAGES,
    ),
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
    command(
        "save",
        "app.editor.unsaved.save",
        &["<Control>s"],
        Group::Editor,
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

/// The first ten tools have a digit each, in the order of the catalogue.
pub fn tool_keys() -> impl Iterator<Item = (ToolId, String)> {
    let digits = (1..=9).chain([0]);
    let tools = pdfapp_core::tools().iter().map(|tool| tool.id);
    tools.zip(digits.map(|digit| format!("<Alt>{digit}")))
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
    // After the element with the keyboard: a list or a menu may want the same key, and a field
    // keeps all those of what is typed.
    shortcuts.set_propagation_phase(gtk::PropagationPhase::Bubble);
    for command in COMMANDS {
        for keys in command.keys {
            let this = Rc::downgrade(window);
            let press = gtk::CallbackAction::new(move |_, _| pressed(&this, command, keys));
            let trigger = gtk::ShortcutTrigger::parse_string(keys);
            shortcuts.add_shortcut(gtk::Shortcut::new(trigger, Some(press)));
        }
    }
    for (tool, keys) in tool_keys() {
        let this = Rc::downgrade(window);
        let press = gtk::CallbackAction::new(move |_, _| {
            let free = |window: &Rc<Window>| window.root.visible_dialog().is_none();
            let Some(window) = this.upgrade().filter(free) else {
                return glib::Propagation::Proceed;
            };
            // Not over the results: there they are still the files of before.
            window.session.run(|desk| {
                if desk.can_edit_files() {
                    desk.choose(tool);
                }
            });
            glib::Propagation::Stop
        });
        let trigger = gtk::ShortcutTrigger::parse_string(&keys);
        shortcuts.add_shortcut(gtk::Shortcut::new(trigger, Some(press)));
    }
    window.root.add_controller(shortcuts);
    take_first(window);
    refresh(window);
}

/// The keys that go to the window before the element with the keyboard. Not while something is
/// open over the window, a dialog or a menu, which has them for itself.
fn take_first(window: &Rc<Window>) {
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let this = Rc::downgrade(window);
    keys.connect_key_pressed(move |_, key, _, state| {
        let Some(window) = this.upgrade() else {
            return glib::Propagation::Proceed;
        };
        // What is being dragged is let go, and nothing else.
        if key == gdk::Key::Escape && window.session.held.cancel() {
            return glib::Propagation::Stop;
        }
        let focus = gtk::prelude::GtkWindowExt::focus(&window.root);
        let is_in = |kind| {
            let focus = focus.as_ref();
            focus.is_some_and(|focus| focus.type_().is_a(kind) || focus.ancestor(kind).is_some())
        };
        if window.root.visible_dialog().is_some() || is_in(gtk::Popover::static_type()) {
            return glib::Propagation::Proceed;
        }
        // The pages being edited have all the keys for themselves.
        if window.desk.editor.has_keyboard() {
            return glib::Propagation::Proceed;
        }
        // The button is down on something that has not moved yet: it is about that, and it does not
        // leave the tool. A job is stopped all the same.
        let is_pressed = state.contains(gdk::ModifierType::BUTTON1_MASK);
        if key == gdk::Key::Escape && is_pressed && !window.desk.is_running() {
            window.session.held.refuse();
            return glib::Propagation::Stop;
        }
        let command = |name| COMMANDS.iter().find(|command| command.name == name);
        let modifiers = state & gtk::accelerator_get_default_mod_mask();
        // A passing message would take it, and the job would go on.
        let is_stop = key == gdk::Key::Escape && modifiers.is_empty();
        // A list would take it, such as the one with the folder for the results.
        let is_all = modifiers == gdk::ModifierType::CONTROL_MASK
            && key.to_lower() == gdk::Key::a
            && !is_in(gtk::Text::static_type());
        let first = match (is_stop, is_all) {
            (true, _) => command("stop"),
            (_, true) => command("select-all"),
            _ => return window.desk.pages.move_with(key, state),
        };
        let this = Rc::downgrade(&window);
        first.map_or(glib::Propagation::Proceed, |first| {
            pressed(&this, first, "")
        })
    });
    window.root.add_controller(keys);

    let press = gtk::GestureClick::new();
    press.set_propagation_phase(gtk::PropagationPhase::Capture);
    let this = Rc::downgrade(window);
    press.connect_pressed(move |_, _, _, _| {
        if let Some(window) = this.upgrade() {
            window.session.held.press();
        }
    });
    window.root.add_controller(press);
}

fn pressed(window: &Weak<Window>, command: &Command, keys: &str) -> glib::Propagation {
    let Some(window) = window.upgrade() else {
        return glib::Propagation::Proceed;
    };
    // A dialog has the window for itself.
    let is_busy = window.root.visible_dialog().is_some();
    let action = window.root.lookup_action(command.name);
    let is_possible = action.is_some_and(|action| action.is_enabled());
    if is_busy || !is_possible {
        return glib::Propagation::Proceed;
    }
    // Pressed twice to be sure to stop, it does not go back too.
    if command.name == "back" && keys == "Escape" && window.panel.has_just_stopped() {
        return glib::Propagation::Stop;
    }
    // First what is over the pages goes away, wherever the keyboard is.
    if command.name == "back" && keys == "Escape" && window.uncover_the_pages() {
        return glib::Propagation::Stop;
    }
    run(&window, command.name);
    glib::Propagation::Stop
}

fn run(window: &Rc<Window>, name: &str) {
    let (session, desk) = (&window.session, &window.desk);
    let paths = || desk.target().into_iter().map(|file| file.path);
    let on_pages = session.read(|desk| desk.shows_pages());
    let command = COMMANDS.iter().find(|command| command.name == name);
    // Whatever it is, such as closing the window, which can save.
    desk.editor.confirm_typed();
    if let Some(does) = command.and_then(|command| command.on_pages) {
        return desk.pages.perform(does);
    }
    match name {
        "add-files" | "insert-pages" => {
            let selected = desk.pages.selected();
            let place = session.read(|desk| desk.insert_position(&selected));
            crate::files::choose(&desk.root, session, place);
        }
        "open" => paths().for_each(|path| crate::files::open(&desk.root, &path, session)),
        "reveal" => crate::files::reveal(&desk.root, paths().collect(), session),
        "retry" => session.run(|desk| desk.retry()),
        "remove" => {
            let files = desk.selection_set();
            session.run(|desk| desk.remove(&files));
        }
        "select-all" if desk.editor.is_open() => desk.editor.run(InEditor::SelectAll),
        "larger" if desk.editor.is_open() => desk.editor.run(InEditor::ZoomIn),
        "smaller" if desk.editor.is_open() => desk.editor.run(InEditor::ZoomOut),
        "select-all" if on_pages => desk.pages.select_all(),
        "cut-pages" => desk.pages.cut_here(),
        "larger" => desk.pages.zoom(1),
        "smaller" => desk.pages.zoom(-1),
        "earlier" => desk.shift(false),
        "later" => desk.shift(true),
        "select-all" => drop(desk.selection.select_all()),
        "undo" | "redo" => {
            session.run(|desk| match name {
                "undo" => desk.undo(),
                _ => desk.redo(),
            });
            if desk.editor.is_open() {
                desk.editor.take_the_keyboard();
            }
        }
        "search" => window.search(),
        "start" | "save" => window.panel.start(),
        "stop" => session.run(|desk| desk.stop()),
        "back" => session.run(|desk| desk.go_back()),
        "shortcuts" => crate::menu::shortcuts(session).present(Some(&window.root)),
        "about" => crate::menu::about(session).present(Some(&window.root)),
        "close" => window.root.close(),
        _ => {}
    }
}

/// What is done with the documents on the desk.
const OF_THE_DESK: [&str; 7] = [
    "add-files",
    "open",
    "reveal",
    "retry",
    "remove",
    "earlier",
    "later",
];

/// What can be done now.
pub fn refresh(window: &Window) {
    let (session, desk) = (&window.session, &window.desk);
    let target = desk.target();
    let has_selection = !desk.selected().is_empty();
    let has_pages = desk.pages.has_selection();
    let is_there = |file: &pdfapp_desk::FileView| file.state != pdfapp_desk::FileState::Failed;
    let is_running = desk.is_running();
    let mut states = session.read(|desk| {
        let on_pages = desk.shows_pages();
        let chooses = desk.page_chooser().is_none_or(|chooser| chooser.is_open());
        let can_do = |command| desk.can_do_with_pages(command, has_pages);
        let can_order = desk.can_order_files() && !on_pages && has_selection;
        let mut states = vec![
            ("add-files", desk.can_add_files()),
            ("open", !target.is_empty()),
            ("reveal", !target.is_empty()),
            (
                "retry",
                desk.can_edit_files() && !target.iter().all(is_there),
            ),
            (
                "remove",
                desk.can_edit_files() && !on_pages && has_selection,
            ),
            ("earlier", can_order),
            ("later", can_order),
            (
                "select-all",
                !desk.shown().is_empty() && (!on_pages || chooses),
            ),
            ("insert-pages", can_do(PageCommand::Insert)),
            ("cut-pages", desk.can_cut()),
            ("larger", on_pages),
            ("smaller", on_pages),
            ("undo", desk.undo_name().is_some()),
            ("redo", desk.redo_name().is_some()),
            ("search", !is_running),
            ("start", desk.can_run()),
            ("stop", is_running && !desk.is_stopping()),
            ("back", desk.can_go_back()),
        ];
        let on_pages = COMMANDS.iter();
        states.extend(on_pages.filter_map(|one| Some((one.name, can_do(one.on_pages?)))));
        states
    });
    let can_save = session.read(|desk| desk.editor().is_some() && desk.can_run());
    states.push(("save", can_save));
    if desk.editor.is_open() {
        // The document is not on the desk: what is said here is about its pages.
        states.retain(|(name, _)| !OF_THE_DESK.contains(name));
        states.extend(OF_THE_DESK.map(|name| (name, false)));
        let can =
            |command| session.read(|desk| desk.editor().is_some_and(|editor| editor.can(command)));
        states.extend([
            ("select-all", can(InEditor::SelectAll)),
            ("larger", can(InEditor::ZoomIn)),
            ("smaller", can(InEditor::ZoomOut)),
        ]);
    }
    let focus = gtk::prelude::GtkWindowExt::focus(&window.root);
    for (name, is_enabled) in states {
        let action = window.root.lookup_action(name);
        if let Some(action) = action.and_downcast::<gio::SimpleAction>() {
            action.set_enabled(is_enabled);
        }
    }
    // A button that had the keyboard may have nothing more to do, such as after undoing all.
    let is_lost = focus.is_some_and(|focus| !focus.is_sensitive());
    if is_lost && !is_running && desk.shows_pages() {
        desk.pages.take_the_keyboard();
    }
}

/// The words of a command, without those that say that it asks something first.
pub fn text_of(session: &Session, name: &str) -> &'static str {
    let command = COMMANDS.iter().find(|command| command.name == name);
    command.map_or("", |command| session.text(command.text))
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
