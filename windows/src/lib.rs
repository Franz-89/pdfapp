//! The desktop app for Windows.
//!
//! [`home`] says what the window shows, with the elements of [`ui`]. `desktop` is the part that
//! talks to Windows, and the only one that is not built on the other systems.

#[cfg(windows)]
pub mod desktop;
#[cfg(debug_assertions)]
pub mod gallery;
pub mod home;
pub mod identity;
pub mod launch;
pub mod ui;

/// Opens the window, and returns when it is closed.
#[cfg(windows)]
pub fn start() -> std::process::ExitCode {
    use std::process::ExitCode;

    use desktop::inbox::Inbox;
    use desktop::instance::{self, Claim};

    let launch = launch::Launch::new(std::env::args_os());
    let inbox = Inbox::new();
    #[cfg(debug_assertions)]
    match launch.window {
        launch::Window::Home => {}
        launch::Window::Gallery => {
            let gallery = Box::new(gallery::Gallery::new(launch.lang));
            return ended(desktop::run(gallery, inbox));
        }
        launch::Window::GalleryGrid => {
            let grid = Box::new(gallery::GridGallery::new(launch.lang));
            return ended(desktop::run(grid, inbox));
        }
    }
    // It is measured alone, also when there is a window already.
    let measures = [
        "PDFAPP_MEASURE_LAUNCH",
        "PDFAPP_MEASURE_PAGES",
        "PDFAPP_MEASURE_EDITOR",
        "PDFAPP_MEASURE_PIECES",
        "PDFAPP_MEASURE_FIRST_PAGE",
    ];
    let is_measured = measures.iter().any(|name| std::env::var_os(name).is_some());
    let claim = if is_measured {
        Claim::First {
            mark: None,
            is_second: false,
        }
    } else {
        instance::claim(&launch.files)
    };
    let Claim::First {
        mark: _mark,
        is_second,
    } = claim
    else {
        return ExitCode::SUCCESS;
    };
    let preferences = pdfapp_desk::Preferences::load(launch::settings_file());
    let service = std::sync::Arc::new(launch::service(launch.lang));
    service.prepare();
    let wake = {
        let inbox = inbox.clone();
        std::sync::Arc::new(move || inbox.wake())
    };
    let mut home = home::Home::new(
        launch.lang,
        service,
        preferences.clone(),
        wake,
        launch.files,
    );
    if is_second {
        home.say_there_is_another();
    }
    let ending = desktop::run(Box::new(home), inbox);
    home::Home::flush(&preferences);
    ended(ending)
}

#[cfg(windows)]
fn ended(how: windows::core::Result<()>) -> std::process::ExitCode {
    match how {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            std::process::ExitCode::FAILURE
        }
    }
}
