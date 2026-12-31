//! Pictures of a document being edited, for people to look at.

use std::path::PathBuf;

use pdfapp_core::{Lang, texts};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

use crate::editing::{BOARD, choose_shape, click_at, drag, edit, sheet, still};
use crate::harness::App;
use crate::pieces::{center, field, piece};
use crate::samples::{Folder, LINES, lease, with_pieces};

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
    app.press(VK_ESCAPE);
    app.use_it("editor.tool.highlight");
    drag(&app, on.at(75.0, 125.0), on.at(200.0, 127.0));
    app.use_it("editor.tool.ink");
    drag(&app, on.at(300.0, 118.0), on.at(420.0, 128.0));
    app.press(VK_ESCAPE);
    app.use_it("editor.tool.signature");
    let pad = app.by_id("dialog.pad").place();
    let inside = |x: i32, y: i32| {
        let part = |a: i32, b: i32, share: i32| a + (b - a) * share / 100;
        (part(pad.left, pad.right, x), part(pad.top, pad.bottom, y))
    };
    still(&app);
    shot(&app, "editor-signing-empty");
    for (from, to) in [
        ((20, 70), (40, 20)),
        ((40, 20), (48, 75)),
        ((48, 75), (80, 55)),
    ] {
        drag(&app, inside(from.0, from.1), inside(to.0, to.1));
    }
    still(&app);
    shot(&app, "editor-signing");
    app.use_it("dialog.sign");
    app.wait_gone("dialog");
    still(&app);
    shot(&app, "editor-signed");
    app.press_with(&[VK_CONTROL], VK_S);
    app.by_id("result.title");
    still(&app);
    shot(&app, "editor-saved");
    app.close();

    let pieces = folder.add("Rent in Dublin.pdf", &with_pieces(0));
    let app = open(std::slice::from_ref(&pieces));
    app.wait_files(1);
    edit(&app);
    click_at(&app, center(piece(&app, LINES[0]).place()));
    field(&app);
    app.press(VK_END);
    // The document does not have the last letter: a similar font lends it.
    app.write("0 è");
    if app.look("panel").is_none() {
        app.use_it("editor.show-panel");
        app.by_id("panel");
    }
    still(&app);
    shot(&app, "editor-line");
    if app.look("editor.show-panel").is_some() {
        app.use_it("editor.show-panel");
        app.wait_gone("panel");
    }
    app.press(VK_ESCAPE);
    let image = texts::get(lang, "app.editor.piece.picture");
    click_at(&app, center(piece(&app, image).place()));
    still(&app);
    shot(&app, "editor-image-of-the-document");
    app.close_without_saving();
}
