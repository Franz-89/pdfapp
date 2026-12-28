//! The desktop app for Windows.
//!
//! [`home`] says what the window shows, with the elements of [`ui`]. `desktop` is the part that
//! talks to Windows, and the only one that is not built on the other systems.

#[cfg(windows)]
pub mod desktop;
#[cfg(debug_assertions)]
pub mod gallery;
pub mod home;
pub mod launch;
pub mod ui;

/// Opens the window, and returns when it is closed.
#[cfg(windows)]
pub fn start() -> std::process::ExitCode {
    let launch = launch::Launch::new(std::env::args_os());
    let app: Box<dyn ui::App> = match launch.window {
        #[cfg(debug_assertions)]
        launch::Window::Gallery => Box::new(gallery::Gallery::new(launch.lang)),
        launch::Window::Home => Box::new(home::Home::new(launch.lang)),
    };
    match desktop::run(app) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            std::process::ExitCode::FAILURE
        }
    }
}
