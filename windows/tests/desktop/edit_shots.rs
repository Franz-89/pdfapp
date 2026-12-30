//! Pictures of a document being edited, for people to look at.

use std::path::PathBuf;

use pdfapp_core::Lang;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

use crate::editing::{BOARD, choose_shape, click_at, drag, edit, sheet, still};
use crate::harness::App;
use crate::samples::{Folder, lease};

/// The editor in the look of now.
pub fn walk_editor<'a>(
    lang: Lang,
    folder: &Folder,
    open: impl Fn(&[PathBuf]) -> App<'a>,
    shot: impl Fn(&App, &str),
) {
    let lease = folder.add("Flat in Dublin.pdf", &lease(6));
    let app = open(std::slice::from_ref(&lease));
    app.wait_files(1);
    edit(&app);
    shot(&app, "editor-start");
    let on = sheet(&app, 612.0);
    choose_shape(&app, lang, "ellipse");
    drag(&app, on.at(120.0, 60.0), on.at(330.0, 130.0));
    app.by_id(BOARD);
    if app.look("panel").is_none() {
        app.use_it("editor.show-panel");
    }
    app.by_id("property.width");
    still(&app);
    shot(&app, "editor-shape");
    if app.look("editor.show-panel").is_some() {
        app.use_it("editor.show-panel");
        app.wait_gone("panel");
    }
    app.press(VK_ESCAPE);
    app.use_it("editor.tool.text");
    click_at(&app, on.at(330.0, 60.0));
    app.by_id("editor.board");
    app.write("Così è deciso, a Dublino 😀");
    app.by_id("editor.warning");
    app.press_with(&[VK_CONTROL, VK_SHIFT], VK_LEFT);
    still(&app);
    shot(&app, "editor-text");
    app.press(VK_ESCAPE);
    app.press_with(&[VK_CONTROL], VK_S);
    app.by_id("result.title");
    still(&app);
    shot(&app, "editor-saved");
    app.close();
}
