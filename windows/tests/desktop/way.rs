//! A person who only has the keyboard, and hears instead of seeing: all of a day's work, with real
//! keys. What is said is left in a file, to be read.

use pdfapp_core::{Lang, ToolId, texts};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};

use crate::again::Explorers;
use crate::harness::{App, Desktop, wait};
use crate::narrator::Narrator;
use crate::pages::GRID;
use crate::samples::*;
use crate::screen::Theme;

const CTRL: [VIRTUAL_KEY; 1] = [VK_CONTROL];
const SHIFT: [VIRTUAL_KEY; 1] = [VK_SHIFT];
const MOVE: [VIRTUAL_KEY; 2] = [VK_MENU, VK_SHIFT];

fn wait_value(app: &App, id: &str, expected: &str) {
    wait(&format!("{id} to have {expected:?}"), || {
        (app.look(id)?.value() == expected).then_some(())
    });
}

fn pages(app: &App) -> usize {
    app.look(GRID).map_or(0, |_| {
        app.inside(
            GRID,
            windows::Win32::UI::Accessibility::UIA_ListItemControlTypeId,
        )
        .len()
    })
}

fn wait_pages(app: &App, count: usize) {
    wait(&format!("{count} pages"), || {
        (pages(app) == count).then_some(())
    });
}

/// Only with the keys: finds a tool by the first letters of its name.
fn search(narrator: &Narrator, lang: Lang, tool: ToolId) {
    narrator.press_with(&CTRL, VK_F);
    narrator.wait_for_focus("search");
    narrator.write(texts::tool_name(lang, tool));
    let id = format!("tool.{}", tool.as_str());
    narrator.app.by_id(&id);
    narrator.press(VK_DOWN);
    narrator.wait_for_focus(&id);
    narrator.press(VK_RETURN);
    narrator.app.by_id("tool.description");
}

fn wait_done(narrator: &Narrator, lang: Lang) {
    let app = narrator.app;
    app.wait_name("page.title", texts::get(lang, "app.result.done"));
    narrator.wait_for_focus("result.show");
}

fn the_whole_way(lang: Lang) {
    let desktop = Desktop::take();
    let _theme = Theme::light();
    let folder = Folder::new();
    let text = |key| texts::get(lang, key);
    let lease = folder.add("Lease agreement.pdf", &lease(6));
    let payslip = folder.locked("Payslip.pdf", "secret");
    let long = folder.numbered("Long.pdf", 1500);

    let app = desktop.start(&["--lang", lang.code()]);
    let narrator = Narrator::of(&app, &format!("spoken-{}", lang.code()));
    narrator.chapter("The app starts, with nothing on the desk");
    narrator.read_all("the empty desk");

    narrator.chapter("Files are added");
    // Before any key: or only the name of the window would be heard.
    narrator.wait_said(text("app.action.choose-files"));
    narrator.press(VK_RETURN);
    app.answer_dialog_with_keys(&lease);
    app.wait_files(1);
    // The button is gone: what came in its place has the keyboard.
    app.wait_for_focus(&app.files()[0].id());
    narrator.press_with(&CTRL, VK_O);
    app.answer_dialog_with_keys(&payslip);
    let files = app.wait_files(2);
    wait("what is known of the files", || {
        files[1]
            .name()
            .contains(text("app.file.locked"))
            .then_some(())
    });
    app.wait_for_focus(&files[0].id());
    narrator.press(VK_RIGHT);
    narrator.wait_for_focus(&files[1].id());
    narrator.read_all("two files");

    narrator.chapter("A tool is found by its name, with a password to set");
    narrator.press_with(&CTRL, VK_F);
    narrator.write("zzz");
    narrator.wait_said(text("app.search.nothing"));
    narrator.press(VK_ESCAPE);
    narrator.write(texts::tool_name(lang, ToolId::Merge));
    narrator.wait_mentioned(texts::tool_name(lang, ToolId::Merge));
    narrator.press(VK_ESCAPE);
    search(&narrator, lang, ToolId::Merge);
    narrator.wait_for_focus("option.new-password");
    narrator.read_all("the options of Merge");
    narrator.tab_to(&files[1].id(), true);
    narrator.press_with(&MOVE, VK_LEFT);
    wait("another order", || {
        (app.files()[0].id() == files[1].id()).then_some(())
    });
    narrator.press_with(&MOVE, VK_RIGHT);
    narrator.tab_to("option.new-password", false);
    narrator.write("abc");
    narrator.press(VK_TAB);
    narrator.wait_for_focus("show.new-password");
    narrator.press(VK_SPACE);
    app.wait_name("show.new-password", text("app.password.hide"));
    narrator.press(VK_SPACE);
    app.wait_name("show.new-password", text("app.password.show"));
    narrator.press_with(&SHIFT, VK_TAB);
    narrator.wait_for_focus("option.new-password");
    narrator.press_with(&CTRL, VK_A);
    narrator.press(VK_DELETE);
    narrator.tab_to("destination.choose", false);
    narrator.press(VK_SPACE);
    wait("the menu", || app.window_of_class("#32768"));
    narrator.press_menu(VK_DOWN);
    narrator.press_menu(VK_ESCAPE);
    wait("the menu to go", || {
        app.window_of_class("#32768").is_none().then_some(())
    });
    narrator.tab_to("start", false);
    narrator.press(VK_RETURN);

    narrator.chapter("A file asks for its password");
    narrator.wait_for_focus("dialog.password");
    narrator.read_all("the password");
    narrator.write("wrong");
    narrator.press(VK_RETURN);
    app.wait_name("dialog.problem", text("error.wrong-password"));
    narrator.wait_said(text("error.wrong-password"));
    narrator.tab_to("dialog.show", false);
    narrator.press_with(&SHIFT, VK_TAB);
    narrator.write("secret");
    narrator.press(VK_RETURN);
    app.wait_gone("dialog");
    wait("the job, or its button", || {
        let is_ready = app.look("start").is_some_and(|start| start.is_enabled());
        (is_ready || app.look("result.show").is_some()).then_some(())
    });
    if app.look("result.show").is_none() {
        narrator.press_with(&CTRL, VK_RETURN);
    }

    narrator.chapter("The results, and their folder");
    wait_done(&narrator, lang);
    narrator.read_all("the results");
    let explorers = Explorers;
    let first = || Explorers::all().first().copied();
    let shown = narrator.press_until_there(&[], VK_RETURN, "the folder", first);
    drop(explorers);
    close(shown);
    narrator.wait_for_focus("result.show");
    narrator.tab_to("result.continue", false);
    narrator.press(VK_RETURN);
    app.by_id("tools.list");

    narrator.chapter("A tool is chosen from the list: the pages are put in order");
    narrator.tab_to("tool.edit", false);
    narrator.press(VK_DOWN);
    narrator.press(VK_DOWN);
    narrator.press(VK_DOWN);
    narrator.wait_for_focus("tool.organize");
    narrator.press(VK_RETURN);
    wait("the pages", || app.look(GRID));
    let count = pages(&app);
    narrator.wait_for_focus("desk.pages/0");
    narrator.read_all("the pages to organize");
    narrator.press(VK_RIGHT);
    narrator.press_with(&SHIFT, VK_RIGHT);
    narrator.press_with(&CTRL, VK_SPACE);
    narrator.press_with(&CTRL, VK_SPACE);
    narrator.press_with(&MOVE, VK_RIGHT);
    narrator.press_with(&CTRL, VK_R);
    narrator.press(VK_DELETE);
    wait_pages(&app, count - 2);
    narrator.press_with(&CTRL, VK_Z);
    wait_pages(&app, count);
    narrator.press_with(&CTRL, VK_Y);
    wait_pages(&app, count - 2);
    // What was selected is gone with the pages: another one.
    narrator.press(VK_SPACE);
    narrator.tab_to("pages.size", false);
    narrator.press(VK_RIGHT);
    narrator.tab_to("pages.do.duplicate", false);
    narrator.press(VK_SPACE);
    wait_pages(&app, count - 1);
    narrator.press_until(&CTRL, VK_RETURN, "result.show");
    wait_done(&narrator, lang);
    narrator.press_until(&[], VK_ESCAPE, "start");
    narrator.press_until(&[], VK_ESCAPE, "tools.list");

    narrator.chapter("A document is cut, by numbers and then where one is");
    search(&narrator, lang, ToolId::Split);
    app.by_id(GRID);
    narrator.wait_for_focus("option.mode.ranges");
    narrator.press(VK_DOWN);
    narrator.wait_for_focus("option.mode.every");
    narrator.tab_to("option.every", false);
    narrator.press(VK_UP);
    wait_value(&app, "option.every", "2");
    narrator.write("999999");
    app.by_id("option.every.problem");
    narrator.read_all("a number that is wrong");
    narrator.press_with(&CTRL, VK_RETURN);
    narrator.press_with(&CTRL, VK_A);
    narrator.write("2");
    narrator.press_with(&SHIFT, VK_TAB);
    narrator.press(VK_UP);
    narrator.wait_for_focus("option.mode.ranges");
    narrator.tab_to("option.ranges", false);
    narrator.write("1-2, 99");
    app.by_id("option.ranges.problem");
    narrator.press_with(&CTRL, VK_A);
    narrator.press(VK_DELETE);
    narrator.tab_to("desk.pages/0", true);
    narrator.press(VK_RIGHT);
    narrator.press_with(&CTRL, VK_X);
    wait("a cut", || {
        app.look("option.ranges")?
            .value()
            .starts_with("1, 2")
            .then_some(())
    });
    narrator.press(VK_RIGHT);
    narrator.press(VK_RIGHT);
    narrator.press_with(&CTRL, VK_X);
    narrator.wait_said(text("app.announce.cut").trim_end_matches("{0}"));
    narrator.press_with(&CTRL, VK_X);
    narrator.wait_said(text("app.announce.join").trim_end_matches("{0}"));
    narrator.read_all("the pages to cut");
    narrator.press_until(&CTRL, VK_RETURN, "result.show");
    wait_done(&narrator, lang);
    narrator.press_until(&[], VK_ESCAPE, "start");
    narrator.press_until(&[], VK_ESCAPE, "tools.list");

    narrator.chapter("Some pages are taken, each in its file");
    search(&narrator, lang, ToolId::Extract);
    app.by_id(GRID);
    narrator.tab_to("option.pages", false);
    narrator.write("1-2");
    narrator.tab_to("option.separate", false);
    narrator.press(VK_SPACE);
    wait("the box", || {
        let state = app.look("option.separate")?.toggle_state();
        (state == windows::Win32::UI::Accessibility::ToggleState_On).then_some(())
    });
    narrator.press_until(&CTRL, VK_RETURN, "result.show");
    wait_done(&narrator, lang);
    narrator.press_until(&[], VK_ESCAPE, "start");
    narrator.press_until(&[], VK_ESCAPE, "tools.list");

    narrator.chapter("A long job is stopped");
    narrator.press_with(&CTRL, VK_O);
    app.answer_dialog_with_keys(&long);
    app.wait_files(2);
    search(&narrator, lang, ToolId::PdfToImages);
    narrator.tab_to("start", false);
    narrator.press(VK_SPACE);
    narrator.wait_for_focus("stop");
    narrator.read_all("a job in progress");
    let bar = app.by_id("progress");
    wait("some progress", || (bar.range_value() > 2.0).then_some(()));
    let told = narrator.progress();
    narrator.press_until(&[], VK_SPACE, "start");
    narrator.wait_for_focus("start");
    println!("progress told: {told:?}");

    narrator.chapter("The menu, the keys, and the end");
    narrator.press(VK_F10);
    wait("the menu", || app.window_of_class("#32768"));
    narrator.press_menu(VK_DOWN);
    narrator.press_menu(VK_ESCAPE);
    narrator.press(VK_F1);
    narrator.wait_for_focus("dialog.cancel");
    narrator.read_all("the keys");
    narrator.press(VK_ESCAPE);
    narrator.wait_for_focus("start");
    narrator.press_at_last(&[VK_MENU], VK_F4);
    drop(narrator);
    app.wait_end();
}

fn close(window: HWND) {
    let _ = unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
}

#[test]
#[ignore = "needs a desktop"]
fn the_whole_way_without_the_mouse_in_english() {
    the_whole_way(Lang::En);
}

/// Only the words are others: once is enough.
#[cfg(target_arch = "x86_64")]
#[test]
#[ignore = "needs a desktop"]
fn the_whole_way_without_the_mouse_in_italian() {
    the_whole_way(Lang::It);
}
