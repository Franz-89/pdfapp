//! What the Linux app does that can be checked without a screen.

pub mod icons;
pub mod launch;
pub mod layout;
pub mod portal;
pub mod style;
pub mod worker;

/// The identifier of the application for the desktop: D-Bus, the launcher and the Flatpak. It
/// contains the name of the app, and this is the only place of this app that does.
pub const APP_ID: &str = "io.github.franz_89.Pdfapp";
