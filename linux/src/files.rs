//! Choosing files and folders, and handing files to the other programs of the desktop.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, gio, glib};

use crate::session::Session;

/// A passing message.
pub fn tell(widget: &impl IsA<gtk::Widget>, message: &str) {
    let overlay = widget.ancestor(adw::ToastOverlay::static_type());
    if let Some(overlay) = overlay.and_downcast::<adw::ToastOverlay>() {
        let toast = adw::Toast::builder().title(message).timeout(5).build();
        overlay.add_toast(toast);
    }
}

fn window_of(widget: &impl IsA<gtk::Widget>) -> Option<gtk::Window> {
    widget.root().and_downcast()
}

/// Asks for the files to add, at a position or at the end.
pub fn choose(widget: &impl IsA<gtk::Widget>, session: &Rc<Session>, position: Option<usize>) {
    let accepted = session.read(|desk| desk.can_add_files().then(|| desk.accepted_kinds()));
    let (Some(accepted), Some(window)) = (accepted, window_of(widget)) else {
        return;
    };
    let kinds = gtk::FileFilter::new();
    kinds.set_name(Some(session.text("app.desk")));
    for (is_taken, endings) in [
        (accepted.pdf, &["pdf"][..]),
        (accepted.images, &["jpg", "jpeg", "png"]),
    ] {
        if is_taken {
            endings.iter().for_each(|ending| kinds.add_suffix(ending));
        }
    }
    let dialog = gtk::FileDialog::builder()
        .title(session.text("app.action.add-files"))
        .modal(true)
        .default_filter(&kinds)
        .build();
    let session = session.clone();
    glib::spawn_future_local(async move {
        // An error is the person changing their mind.
        if let Ok(files) = dialog.open_multiple_future(Some(&window)).await {
            let files = files.iter::<gio::File>().flatten();
            session.add(files.filter_map(|file| file.path()).collect(), position);
        }
    });
}

/// Asks where to save, and then goes on.
pub fn choose_folder(
    widget: &impl IsA<gtk::Widget>,
    session: &Rc<Session>,
    then: impl FnOnce(&Rc<Session>) + 'static,
) {
    let (widget, session) = (widget.clone().upcast::<gtk::Widget>(), session.clone());
    glib::spawn_future_local(async move {
        if ask_folder(&widget, &session).await {
            then(&session);
        }
    });
}

/// Asks where to save. False when the person has changed their mind.
pub async fn ask_folder(widget: &impl IsA<gtk::Widget>, session: &Rc<Session>) -> bool {
    let Some(window) = window_of(widget) else {
        return false;
    };
    let dialog = gtk::FileDialog::builder()
        .title(session.text("app.destination"))
        .accept_label(session.text("app.destination.use"))
        .modal(true)
        .build();
    let start = session.read(|desk| desk.folder_to_start_from());
    if let Some(folder) = start {
        dialog.set_initial_folder(Some(&gio::File::for_path(folder)));
    }
    let folder = dialog.select_folder_future(Some(&window)).await;
    let Some(folder) = folder.ok().and_then(|folder| folder.path()) else {
        return false;
    };
    let folder = pdfapp_linux::portal::real_paths(vec![folder]).await.pop();
    session.run(|desk| desk.set_destination(folder));
    true
}

/// Opens a file with the program the person uses for it.
pub fn open(widget: &impl IsA<gtk::Widget>, path: &Path, session: &Rc<Session>) {
    let launcher = gtk::FileLauncher::new(Some(&gio::File::for_path(path)));
    let (widget, session) = (widget.clone().upcast::<gtk::Widget>(), session.clone());
    glib::spawn_future_local(async move {
        let answer = launcher.launch_future(window_of(&widget).as_ref()).await;
        complain(&widget, &session, answer, "app.open.failed");
    });
}

/// Shows some files, selected, in the file manager.
pub fn reveal(widget: &impl IsA<gtk::Widget>, paths: Vec<PathBuf>, session: &Rc<Session>) {
    let files: Vec<gio::File> = paths.into_iter().map(gio::File::for_path).collect();
    let Some(first) = files.first().cloned() else {
        return;
    };
    let (widget, session) = (widget.clone().upcast::<gtk::Widget>(), session.clone());
    glib::spawn_future_local(async move {
        if show_items(&files, &widget.display()).await.is_ok() {
            return;
        }
        // Without the right to talk to the file manager, or without one that understands: this
        // asks the portal, and shows one file.
        let launcher = gtk::FileLauncher::new(Some(&first));
        let window = window_of(&widget);
        let answer = launcher
            .open_containing_folder_future(window.as_ref())
            .await;
        complain(&widget, &session, answer, "app.reveal.failed");
    });
}

async fn show_items(files: &[gio::File], display: &gdk::Display) -> Result<(), glib::Error> {
    let uris: Vec<String> = files.iter().map(|file| file.uri().into()).collect();
    // The leave to come to the front. Without it a file manager that is already open stays behind
    // on Wayland, and the desktop only says that it is ready.
    let leave = display
        .app_launch_context()
        .startup_notify_id(None::<&gio::AppInfo>, &[]);
    let leave = leave.unwrap_or_default();
    let bus = gio::bus_get_future(gio::BusType::Session).await?;
    bus.call_future(
        Some("org.freedesktop.FileManager1"),
        "/org/freedesktop/FileManager1",
        "org.freedesktop.FileManager1",
        "ShowItems",
        Some(&(uris, leave.as_str()).to_variant()),
        None,
        gio::DBusCallFlags::NONE,
        // It may have to start.
        10_000,
    )
    .await?;
    Ok(())
}

fn complain(
    widget: &gtk::Widget,
    session: &Session,
    answer: Result<(), glib::Error>,
    message: &str,
) {
    let is_failed = |error: &glib::Error| !error.matches(gtk::DialogError::Dismissed);
    if answer.err().as_ref().is_some_and(is_failed) {
        tell(widget, session.text(message));
    }
}
