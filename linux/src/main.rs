//! The Linux app: one window with the desk of the documents and the panel of the tools.
//!
//! - `session`: the desk of `pdfapp-desk`, and how the window hears of its changes;
//! - `arriving`: the files that the desk cannot have yet;
//! - `window`: the frame, the title, the closing;
//! - `desk`, `cell`, `papers`: the documents;
//! - `pages`: the pages one by one;
//! - `editor`: the large pages, to add something to them;
//! - `sheet`, `picture`, `drag`: what the documents and the pages share, with
//!   `beside`, a click on none of them;
//! - `panel`: the pages on the right, `tools`, `options`, `progress` and `results`, with their
//!   parts, `field`, `destination` and `notes`;
//! - `commands` and `menu`: the actions with their keys, the menus;
//! - `keyboard`: what has the keyboard;
//! - `password`: the question about a file;
//! - `measure`: how soon a document is seen, and the memory;
//! - `files`: choosing files, and handing them to the other programs.

mod arriving;
mod beside;
mod cell;
mod commands;
mod desk;
mod destination;
mod drag;
mod editor;
mod field;
mod files;
mod keyboard;
mod measure;
mod menu;
mod notes;
mod options;
mod pages;
mod panel;
mod papers;
mod password;
mod picture;
mod progress;
mod results;
mod session;
mod sheet;
mod signals;
mod tools;
mod window;

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};
use pdfapp_core::{Engine, Lang};
use pdfapp_desk::{Preferences, remove_temporary_files};
use pdfapp_linux::{APP_ID, icons, launch, style, worker};

use crate::session::Session;
use crate::window::Window;

fn main() -> glib::ExitCode {
    let measure = launch::asked();
    let folder_to_measure = measure::folder();
    let application = adw::Application::builder()
        .application_id(APP_ID)
        // To measure a start, an app already open must not take its place.
        .flags(if measure || folder_to_measure.is_some() {
            gio::ApplicationFlags::NON_UNIQUE
        } else {
            gio::ApplicationFlags::HANDLES_OPEN
        })
        .build();
    application.connect_startup(|_| {
        if let Err(error) = gio::resources_register_include!("app.gresource") {
            eprintln!("pdfapp: {error}");
        }
        follow_the_appearance();
        check_the_worker();
    });

    let preferences: Rc<RefCell<Option<Preferences>>> = Rc::default();
    let opened: Rc<RefCell<Option<Rc<Window>>>> = Rc::default();
    let show = {
        let (preferences, opened) = (preferences.clone(), opened.clone());
        move |application: &adw::Application| -> Rc<Window> {
            // Starting the app again shows the window that is already there.
            if let Some(window) = &*opened.borrow() {
                window.root.present();
                return window.clone();
            }
            let habits = Preferences::load(settings_file());
            preferences.replace(Some(habits.clone()));
            let session = Session::new(Lang::system(), habits);
            let window = Window::open(application, &session);
            opened.replace(Some(window.clone()));
            window
        }
    };
    let show_again = show.clone();
    application.connect_activate(move |application| {
        let window = show_again(application);
        if measure {
            measure_the_start(application, &window.root);
        }
        if let Some(folder) = &folder_to_measure {
            measure::start(window, folder.clone());
        }
    });
    // From the file manager, or named on the command line, also of a second start.
    application.connect_open(move |application, files, _| {
        let window = show(application);
        let paths = files.iter().filter_map(|file| file.path()).collect();
        window.session.add(paths, None);
    });
    let code = application.run();

    opened.take();
    if let Some(preferences) = preferences.take() {
        preferences.flush();
        remove_temporary_files();
    }
    code
}

fn settings_file() -> PathBuf {
    glib::user_config_dir().join(APP_ID).join("settings.json")
}

/// Puts the green of the app over the theme, again every time the system goes light or dark.
fn follow_the_appearance() {
    let Some(display) = gtk::gdk::Display::default() else {
        return;
    };
    gtk::IconTheme::for_display(&display).add_resource_path(icons::RESOURCES);
    let provider = gtk::CssProvider::new();
    gtk::style_context_add_provider_for_display(
        &display,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
    let system = adw::StyleManager::default();
    provider.load_from_string(&style::css(system.is_dark()));
    system.connect_dark_notify(move |system| {
        provider.load_from_string(&style::css(system.is_dark()));
    });
}

/// Says at once, on the terminal, when the app is installed without its worker. Not on the thread of
/// the interface: it looks at the disk.
fn check_the_worker() {
    std::thread::spawn(|| {
        let engine = worker::config(std::env::var_os(worker::VARIABLE)).and_then(Engine::new);
        if let Err(error) = engine {
            eprintln!("pdfapp: {} {}", error.code, error.args.join(" "));
        }
    });
}

/// Prints the time when the first frame has been drawn and the app is back to answering, and quits.
fn measure_the_start(application: &adw::Application, window: &adw::ApplicationWindow) {
    let Some(clock) = window.frame_clock() else {
        return;
    };
    let application = application.clone();
    let painted = std::cell::Cell::new(false);
    clock.connect_after_paint(move |_| {
        if painted.replace(true) {
            return;
        }
        let application = application.clone();
        glib::idle_add_local_once(move || {
            match launch::since_start_ms() {
                Some(milliseconds) => println!("launch-ms {milliseconds}"),
                None => eprintln!("pdfapp: the time of the start cannot be read"),
            }
            application.quit();
        });
    });
}
