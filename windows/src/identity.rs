//! The names by which Windows and the installer know the app. What builds the packages includes
//! this file too, so it uses nothing else.

/// The class of the window: a program started again finds the first by it, and so does the
/// installer, to close it.
pub const WINDOW_CLASS: &str = "PdfappWindow";

/// What the installer knows the app by. It never changes, also if the name does: a new version
/// then takes the place of the old one.
pub const INSTALLER_ID: &str = "DFD7330A-9A24-4EFD-A0E6-9AD4FBB94C94";

/// The program of the app, without `.exe`.
pub const APP_PROGRAM: &str = "pdfapp-desktop";

/// The program that does the work, beside that of the app.
pub const WORKER_PROGRAM: &str = "pdfapp-worker";

#[cfg(test)]
mod tests {
    use super::*;

    /// The name is in one place: what contains it is changed together with it.
    #[test]
    fn every_identifier_has_the_name_of_the_app() {
        let name = pdfapp_core::APP_NAME;
        assert!(WINDOW_CLASS.to_lowercase().starts_with(name));
        // The core looks for the program by this name.
        assert_eq!(APP_PROGRAM, format!("{name}-desktop"));
        assert!(WORKER_PROGRAM.starts_with(name));
        let manifest = include_str!("../Cargo.toml");
        assert!(manifest.contains(&format!("name = \"{APP_PROGRAM}\"")));
    }
}
