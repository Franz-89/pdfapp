//! Every tool, from the files to the results, with the real engine.

use std::path::{Path, PathBuf};

use pdfapp_core::{Lang, ToolId, texts, tools};
use pdfapp_testkit::{check, labels, open, rotations};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

use crate::harness::{App, Desktop, wait};
use crate::samples::{Folder, bulky, damaged, lease, photo};

fn text(key: &str) -> &'static str {
    texts::get(Lang::En, key)
}

fn args(files: &[PathBuf]) -> Vec<std::ffi::OsString> {
    let files = files.iter().map(|file| file.clone().into_os_string());
    ["--lang".into(), "en".into()]
        .into_iter()
        .chain(files)
        .collect()
}

/// Opens the app with these files and a tool.
fn with_tool<'a>(desktop: &'a Desktop, files: &[PathBuf], tool: ToolId) -> App<'a> {
    let app = desktop.open(args(files));
    app.wait_files(files.len());
    app.use_it(&format!("tool.{}", tool.as_str()));
    app.wait_name("page.title", texts::tool_name(Lang::En, tool));
    app
}

/// Starts, waits for the results, and gives the new files.
fn run(app: &App, folder: &Folder) -> Vec<PathBuf> {
    let before = folder.names();
    app.use_it("start");
    app.wait_name("page.title", text("app.result.done"));
    let made = folder.new_since(&before);
    assert!(!made.is_empty());
    app.wait_files(made.len());
    made
}

/// In the order of the pages, whatever the names of the files are.
fn all_labels(files: &[PathBuf]) -> Vec<Vec<String>> {
    let mut all: Vec<Vec<String>> = files.iter().map(|file| labels(file, None)).collect();
    all.sort();
    all
}

#[test]
#[ignore = "needs a desktop"]
fn merging_in_the_order_chosen() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let files = [folder.numbered("a.pdf", 2), folder.numbered("b.pdf", 3)];
    let app = with_tool(&desktop, &files, ToolId::Merge);
    let first = app.files().remove(0);
    assert!(first.name().starts_with("1. a.pdf"), "{}", first.name());
    first.select();
    app.focus(&first);
    app.press_with(&[VK_MENU, VK_SHIFT], VK_RIGHT);
    wait("the other order", || {
        app.files()[0].name().starts_with("1. b.pdf").then_some(())
    });
    let made = run(&app, &folder);
    assert_eq!(all_labels(&made), [["1", "2", "3", "1", "2"]]);
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn splitting_by_ranges_and_every_so_many_pages() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let files = [folder.numbered("a.pdf", 5)];
    let app = with_tool(&desktop, &files, ToolId::Split);
    let ranges = app.by_id("option.ranges");
    ranges.set_value("1-2, 9");
    // What is wrong is said near the field, and nothing can start.
    app.by_id("option.ranges.problem");
    assert!(!app.by_id("start").is_enabled());
    ranges.set_value("1-2, 5");
    let made = run(&app, &folder);
    assert_eq!(all_labels(&made), [vec!["1", "2"], vec!["5"]]);

    app.use_it("back");
    app.by_id("option.mode.every").select();
    let count = app.by_id("option.every");
    app.focus(&count);
    app.press(VK_UP);
    wait("one more", || (count.value() == "2").then_some(()));
    let made = run(&app, &folder);
    assert_eq!(
        all_labels(&made),
        [vec!["1", "2"], vec!["3", "4"], vec!["5"]]
    );
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn arranging_pages_says_that_it_is_not_ready() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let app = desktop.open(args(&[folder.numbered("a.pdf", 2)]));
    app.wait_files(1);
    let row = app.by_id("tool.organize");
    assert!(!row.is_enabled());
    assert_eq!(row.help(), text("app.result.not-ready"));
    app.close();
    // All the tools of the catalogue are there when there are no files to choose for.
    let app = desktop.open(args(&[]));
    for tool in tools() {
        app.by_id(&format!("tool.{}", tool.id.as_str()));
    }
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn taking_and_turning_some_pages() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let files = [folder.numbered("a.pdf", 5)];
    let app = with_tool(&desktop, &files, ToolId::Extract);
    assert!(app.by_id("needs").name().contains("Pages"));
    app.by_id("option.pages").set_value("2-3");
    app.wait_gone("needs");
    let made = run(&app, &folder);
    assert_eq!(all_labels(&made), [["2", "3"]]);

    // The results are the files of the next tool.
    app.use_it("result.continue");
    app.use_it("tool.rotate");
    app.by_id("option.angle.180").select();
    app.by_id("option.pages").set_value("2");
    let made = run(&app, &folder);
    assert_eq!(rotations(&made[0], None), [0, 180]);
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn a_smaller_file() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let file = folder.add("bulky.pdf", &bulky());
    let app = with_tool(&desktop, std::slice::from_ref(&file), ToolId::Compress);
    let made = run(&app, &folder);
    let size = |file: &Path| std::fs::metadata(file).unwrap().len();
    assert!(size(&made[0]) < size(&file) / 2);
    assert_eq!(labels(&made[0], None).len(), 4);
    assert!(app.by_id("result.saving").name().contains("smaller"));
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn from_images_and_to_images() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let files = [
        folder.add("one.png", &photo(300, 200)),
        folder.add("two.png", &photo(200, 300)),
    ];
    let app = with_tool(&desktop, &files, ToolId::ImagesToPdf);
    let made = run(&app, &folder);
    assert_eq!(made.len(), 1);
    check(&made[0], None);
    assert_eq!(rotations(&made[0], None).len(), 2);

    app.use_it("result.continue");
    app.use_it("tool.pdf-to-images");
    let made = run(&app, &folder);
    let is_image = |file: &PathBuf| std::fs::read(file).unwrap().starts_with(&[0xFF, 0xD8]);
    let made: Vec<PathBuf> = if made[0].is_dir() {
        let inside = std::fs::read_dir(&made[0]).unwrap();
        inside.map(|entry| entry.unwrap().path()).collect()
    } else {
        made
    };
    assert_eq!(made.len(), 2);
    assert!(made.iter().all(is_image), "{made:?}");
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn a_password_is_set_and_then_removed() {
    const PASSWORD: &str = "Perché 123";
    let desktop = Desktop::take();
    let folder = Folder::new();
    let file = folder.add("lease.pdf", &lease(2));
    let app = with_tool(&desktop, &[file], ToolId::Protect);
    let field = app.by_id("option.new-password");
    app.focus(&field);
    app.wait_for_focus("option.new-password");
    app.write(PASSWORD);
    let start = app.by_id("start");
    wait("the button to start", || start.is_enabled().then_some(()));
    // Nobody can read it from outside until the person asks to see it.
    assert!(field.is_password());
    assert!(!field.all_that_can_be_read().contains("Perch"));
    app.use_it("show.new-password");
    app.wait_name("show.new-password", text("app.password.hide"));
    // Then it is a text like the others, also while it is being written.
    let field = || app.by_id("option.new-password");
    wait("a plain field", || (!field().is_password()).then_some(()));
    app.focus(&field());
    app.wait_for_focus("option.new-password");
    app.write("!");
    wait("the password", || {
        (field().value() == format!("{PASSWORD}!")).then_some(())
    });
    app.shot("password-written-light-en");
    app.press(VK_BACK);
    wait("one letter less", || {
        (field().value() == PASSWORD).then_some(())
    });
    // What is selected stays selected when the password is covered, and shown again.
    app.press_with_shift(VK_HOME);
    app.use_it("show.new-password");
    wait("a password again", || field().is_password().then_some(()));
    app.wait_for_focus("option.new-password");
    app.write("Other");
    app.press_with_shift(VK_LEFT);
    app.use_it("show.new-password");
    wait("the password in one piece", || {
        (field().value() == "Other").then_some(())
    });
    app.wait_for_focus("option.new-password");
    app.write("rs");
    wait("the last letter replaced", || {
        (field().value() == "Others").then_some(())
    });
    app.press_with(&[VK_CONTROL], VK_A);
    app.write(PASSWORD);
    app.use_it("show.new-password");
    wait("a password again", || field().is_password().then_some(()));
    assert!(!field().all_that_can_be_read().contains("Perch"));
    assert!(!app.tree().join("\n").contains("Perch"));
    let made = run(&app, &folder);
    check(&made[0], Some(PASSWORD));
    app.close();

    let app = with_tool(&desktop, &made, ToolId::Unlock);
    app.use_it("start");
    let field = app.by_id("dialog.password");
    app.wait_for_focus("dialog.password");
    app.write("wrong");
    app.press(VK_RETURN);
    app.wait_name("dialog.problem", text("error.wrong-password"));
    app.wait_for_focus("dialog.password");
    app.write(PASSWORD);
    assert!(!field.all_that_can_be_read().contains("Perch"));
    let before = folder.names();
    app.press(VK_RETURN);
    app.wait_name("page.title", text("app.result.done"));
    let made = folder.new_since(&before);
    assert_eq!(labels(&made[0], None).len(), 2);
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn a_damaged_file_is_repaired() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let file = folder.add("broken.pdf", &damaged());
    let app = with_tool(&desktop, &[file], ToolId::Repair);
    let before = folder.names();
    app.use_it("start");
    app.by_id("result.show");
    let made = folder.new_since(&before);
    assert_eq!(open(&made[0], None).get_num_pages().unwrap(), 2);
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn one_file_that_fails_does_not_stop_the_others() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let files = [
        folder.numbered("good.pdf", 1),
        folder.add("bad.pdf", b"this is not a document"),
        folder.numbered("fine.pdf", 2),
    ];
    let app = with_tool(&desktop, &files, ToolId::Rotate);
    let before = folder.names();
    app.use_it("start");
    app.wait_name("page.title", text("app.result.partly"));
    assert_eq!(app.by_id("problem.0.title").name(), "bad.pdf");
    assert_eq!(app.by_id("problem.0.text").name(), text("error.not-a-pdf"));
    assert_eq!(folder.new_since(&before).len(), 2);
    // The one that failed is beside the results, with its reason.
    let files = app.wait_files(3);
    assert!(files.iter().any(|file| {
        let name = file.name();
        name.contains("bad.pdf") && name.contains(text("error.not-a-pdf"))
    }));
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn files_are_removed_and_come_back() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let files = ["a.pdf", "b.pdf", "c.pdf"].map(|name| folder.numbered(name, 1));
    let app = desktop.open(args(&files));
    let shown = app.wait_files(3);
    app.click(&shown[0]);
    wait("the first selected", || {
        shown[0].is_selected().then_some(())
    });
    shown[2].add_to_selection();
    assert!(shown[0].is_selected() && shown[2].is_selected());
    app.press(VK_DELETE);
    app.wait_files(1);
    app.press_with(&[VK_CONTROL], VK_Z);
    assert!(app.wait_files(3)[0].name().contains("a.pdf"));
    app.press_with(&[VK_CONTROL], VK_Y);
    app.wait_files(1);
    app.press_with(&[VK_CONTROL, VK_SHIFT], VK_Z);
    app.press_with(&[VK_CONTROL], VK_Z);
    app.wait_files(3);
    // The same from the menu, which says what it is about.
    app.press(VK_F10);
    app.pick(&format!(
        "{}: {}",
        text("app.menu.redo"),
        text("app.action.remove").to_lowercase()
    ));
    app.wait_files(1);
    assert_eq!(folder.names().len(), 3, "the files are still on the disk");
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn a_file_is_dragged_to_another_place() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let files = ["a.pdf", "b.pdf", "c.pdf"].map(|name| folder.numbered(name, 1));
    let app = with_tool(&desktop, &files, ToolId::Merge);
    let shown = app.wait_files(3);
    app.drag(&shown[0], &shown[1], 0.95, || app.shot("dragging"));
    wait("the other order", || {
        app.files()[0].name().starts_with("1. b.pdf").then_some(())
    });
    assert!(app.files()[1].name().starts_with("2. a.pdf"));
    // A rectangle that starts beside the files selects them.
    let desk = app.by_id("desk.files");
    assert_eq!(desk.selected_count(), 1);
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn files_and_folders_are_chosen_with_the_dialogs_of_windows() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let file = folder.numbered("a.pdf", 1);
    let app = desktop.open(args(&[]));
    app.press_with(&[VK_CONTROL], VK_O);
    app.answer_dialog(&file);
    app.wait_files(1);

    let results = folder.path().join("results");
    std::fs::create_dir(&results).unwrap();
    app.use_it("tool.rotate");
    app.use_it("destination.choose");
    app.pick(text("app.destination.choose"));
    app.answer_dialog(&results);
    app.wait_name("destination.choose", "results");
    let before = folder.names();
    app.use_it("start");
    app.wait_name("page.title", text("app.result.done"));
    assert_eq!(folder.names(), before);
    assert_eq!(crate::samples::names_in(&results).len(), 1);
    // Back beside the originals.
    app.use_it("back");
    app.use_it("destination.choose");
    app.pick(text("app.destination.beside"));
    app.wait_name("destination.choose", text("app.destination.beside"));
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn the_keyboard_is_enough() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let app = desktop.open(args(&[folder.numbered("a.pdf", 3)]));
    app.wait_files(1);
    let before = folder.names();
    app.press_with(&[VK_CONTROL], VK_F);
    app.wait_for_focus("search");
    app.write("rota");
    app.by_id("tool.rotate");
    app.wait_gone("tool.merge");
    app.press(VK_DOWN);
    app.wait_for_focus("tool.rotate");
    app.press(VK_RETURN);
    // The first option has the keyboard, and the arrows choose.
    app.wait_for_focus("option.angle.90");
    app.press(VK_DOWN);
    wait("another angle", || {
        app.by_id("option.angle.180").is_selected().then_some(())
    });
    app.press_with(&[VK_CONTROL], VK_RETURN);
    app.wait_name("page.title", text("app.result.done"));
    let made = folder.new_since(&before);
    assert_eq!(rotations(&made[0], None), [180, 180, 180]);
    app.press(VK_ESCAPE);
    app.by_id("start");
    app.press_with(&[VK_MENU], VK_LEFT);
    app.by_id("tool.merge");
    app.press(VK_F1);
    app.wait_for_focus("dialog.cancel");
    // Under a dialog there is nothing to find.
    assert!(app.look("search").is_none());
    app.press(VK_ESCAPE);
    app.by_id("search");
    app.press_with(&[VK_MENU], VK_F4);
    app.wait_end();
}

#[test]
#[ignore = "needs a desktop"]
fn a_screen_reader_goes_through_the_desk() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let files = [
        folder.numbered("a.pdf", 1),
        folder.locked("b.pdf", "secret"),
    ];
    let app = desktop.open(args(&files));
    let shown = app.wait_files(2);
    wait("what is known of the files", || {
        (app.files()[1].name().contains(text("app.file.locked"))).then_some(())
    });
    let help = shown[0].help();
    assert!(
        help.contains(&folder.path().display().to_string()),
        "{help}"
    );
    let tree = app.tree();
    let line = |end: &str| tree.iter().position(|line| line.trim().starts_with(end));
    let order = [
        "desk",
        "desk.title",
        "desk.add",
        "desk.menu",
        "desk.files",
        "panel",
        "search",
    ];
    let places: Vec<_> = order.iter().map(|id| line(id)).collect();
    assert!(places.is_sorted() && places[0].is_some(), "{tree:#?}");
    // The way in is one of the buttons on the file.
    let unlock = app.inside(&shown[1].id(), UIA_ButtonControlTypeId);
    let names: Vec<String> = unlock.iter().map(|button| button.name()).collect();
    assert_eq!(
        names,
        [text("app.action.remove"), text("app.action.enter-password")]
    );
    unlock[1].invoke();
    let dialog = app.by_id("dialog");
    assert!(dialog.is_dialog());
    assert!(dialog.name().contains("b.pdf"));
    app.wait_for_focus("dialog.password");
    app.press(VK_ESCAPE);
    app.wait_gone("dialog");
    app.click_twice(&shown[1]);
    app.by_id("dialog");
    app.close();
}
