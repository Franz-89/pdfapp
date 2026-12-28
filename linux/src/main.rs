//! The Linux app: one window with the desk of the documents and the panel of the tools.

mod window;

use adw::prelude::*;
use gtk::{gio, glib};
use pdfapp_core::{Engine, Lang};
use pdfapp_linux::{APP_ID, launch, style, worker};

fn main() -> glib::ExitCode {
    let measure = launch::asked();
    let application = adw::Application::builder()
        .application_id(APP_ID)
        // To measure a start, an app already open must not take its place.
        .flags(if measure {
            gio::ApplicationFlags::NON_UNIQUE
        } else {
            gio::ApplicationFlags::empty()
        })
        .build();
    application.connect_startup(|_| {
        follow_the_appearance();
        check_the_worker();
    });
    application.connect_activate(move |application| {
        // Starting the app again shows the window that is already there.
        if let Some(window) = application.active_window() {
            window.present();
            return;
        }
        let window = window::open(application, Lang::system());
        if measure {
            measure_the_start(application, &window);
        }
    });
    application.run()
}

/// Puts the green of the app over the theme, again every time the system goes light or dark.
fn follow_the_appearance() {
    let Some(display) = gtk::gdk::Display::default() else {
        return;
    };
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
