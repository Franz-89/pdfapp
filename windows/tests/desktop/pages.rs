//! The pages one by one, with the keyboard, the mouse and as a screen reader does: the results
//! are read page by page.

use std::path::PathBuf;

use pdfapp_core::{Lang, ToolId, texts};
use pdfapp_testkit::{labels, rotations};
use windows::Win32::Foundation::{LPARAM, RECT, WPARAM};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, WA_ACTIVE, WM_ACTIVATE};

use crate::ears::Heard;
use crate::found::Found;
use crate::harness::{App, Desktop, give_up_pages_soon, wait};
use crate::input::{HeldButton, key, move_to, send};
use crate::outside::drop_files;
use crate::samples::{Folder, crowded, report_of};
use crate::tools::{args, run, with_tool};

/// Left for who measures the final program.
const THOUSAND: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/thousand.pdf");
/// For the editor of the pages.
const HUNDRED: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/hundred.pdf");
/// The same, for a page of two thousand lines.
const CROWDED: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/crowded.pdf");
pub const GRID: &str = "desk.pages";
const MOVE: [VIRTUAL_KEY; 2] = [VK_MENU, VK_SHIFT];
const CTRL: [VIRTUAL_KEY; 1] = [VK_CONTROL];

fn text(key: &str) -> &'static str {
    texts::get(Lang::En, key)
}

/// What is said of pages that were at these places of the only document.
fn was(numbers: &[u32]) -> Vec<String> {
    let name = |(index, was): (usize, &u32)| {
        let label = texts::format(Lang::En, "app.pages.label", &[&(index + 1).to_string()]);
        if *was as usize == index + 1 {
            return label;
        }
        let was = texts::format(Lang::En, "app.pages.was", &[&was.to_string()]);
        format!("{label}, {was}")
    };
    numbers.iter().enumerate().map(name).collect()
}

fn pages(app: &App) -> Vec<Found> {
    app.inside(GRID, UIA_ListItemControlTypeId)
}

fn page(app: &App, number: usize) -> Found {
    pages(app).remove(number - 1)
}

fn wait_pages(app: &App, expected: &[String]) {
    let mut last = Vec::new();
    wait(&format!("the pages {expected:?}"), || {
        app.look(GRID)?;
        let now: Vec<String> = pages(app).iter().map(Found::name).collect();
        if now != expected && now != last {
            println!("the pages are {now:?}");
            last.clone_from(&now);
        }
        (now == expected).then_some(())
    });
}

fn wait_chosen(app: &App, expected: &[usize]) {
    wait(&format!("{expected:?} selected"), || {
        let pages = pages(app);
        let chosen = pages.iter().zip(1..).filter(|(page, _)| page.is_selected());
        let chosen: Vec<usize> = chosen.map(|(_, number)| number).collect();
        (chosen == expected).then_some(())
    });
}

/// Chooses the tool with a click, as a person does, and waits for the keyboard on the pages.
fn organize<'a>(desktop: &'a Desktop, files: &[PathBuf]) -> App<'a> {
    let app = desktop.open(args(files));
    app.wait_files(files.len());
    app.click_away("tool.organize");
    wait("the pages", || app.look(GRID));
    app
}

/// The names of the pages of the only result, with how they are turned.
fn result(app: &App, folder: &Folder) -> Vec<String> {
    let made = run(app, folder);
    assert_eq!(made.len(), 1);
    let turned = rotations(&made[0], None);
    let pages = labels(&made[0], None).into_iter().zip(turned);
    pages
        .map(|(label, turned)| match turned {
            0 => label,
            turned => format!("{label} {turned}"),
        })
        .collect()
}

fn middle(place: RECT) -> (i32, i32) {
    (
        (place.left + place.right) / 2,
        (place.top + place.bottom) / 2,
    )
}

/// As when a person comes back from another program.
fn come_back(app: &App) {
    let active = WPARAM(WA_ACTIVE as usize);
    unsafe { SendMessageW(app.window, WM_ACTIVATE, Some(active), Some(LPARAM(0))) };
}

#[test]
#[ignore = "needs a desktop"]
fn pages_are_put_in_order_with_the_keyboard() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let app = organize(&desktop, &[folder.named("a.pdf", 9)]);
    app.wait_for_focus("desk.pages/0");
    wait_pages(&app, &was(&[1, 2, 3, 4, 5, 6, 7, 8, 9]));
    wait_chosen(&app, &[]);
    assert!(!app.by_id("start").is_enabled());
    let ears = app.listen("desk.undo");
    app.press(VK_HOME);
    app.press_with_shift(VK_RIGHT);
    wait_chosen(&app, &[1, 2]);
    app.press_with(&MOVE, VK_RIGHT);
    wait_pages(&app, &was(&[3, 1, 2, 4, 5, 6, 7, 8, 9]));
    wait_chosen(&app, &[2, 3]);
    ears.wait_for(&Heard::Said("Position 2 of 9".into()));
    // A row below: how many there are in one is seen from where they are.
    let shown = pages(&app);
    let top = shown[0].place().top;
    let row = shown.iter().filter(|page| page.place().top == top).count();
    app.press_with(&MOVE, VK_DOWN);
    wait_chosen(&app, &[2 + row, 3 + row]);
    let focused = app.focused().unwrap();
    assert_eq!(focused.place_in_set(), (3 + row as i32, 9));
    app.press_with(&MOVE, VK_HOME);
    wait_pages(&app, &was(&[1, 2, 3, 4, 5, 6, 7, 8, 9]));
    app.press_with(&CTRL, VK_R);
    let turned = texts::format(Lang::En, "app.pages.turned", &["90"]);
    wait("two turned", || {
        let pages = pages(&app);
        let turned = pages.iter().filter(|page| page.name().contains(&turned));
        (turned.count() == 2).then_some(())
    });
    app.press(VK_END);
    wait_chosen(&app, &[9]);
    app.press(VK_DELETE);
    // Going on deleting needs no new selection.
    wait_chosen(&app, &[8]);
    app.press(VK_DELETE);
    wait_chosen(&app, &[7]);
    app.press_with(&CTRL, VK_D);
    wait_chosen(&app, &[8]);
    app.press_with(&CTRL, VK_L);
    ears.wait_for(&Heard::Said(format!(
        "{}, 1 page",
        text("app.pages.rotate-left")
    )));
    app.shot("pages-keyboard");
    let before = folder.names();
    app.press_with(&CTRL, VK_RETURN);
    app.wait_name("page.title", text("app.result.done"));
    let made = folder.new_since(&before);
    let order = ["a1", "a2", "a3", "a4", "a5", "a6", "a7", "a7"];
    assert_eq!(labels(&made[0], None), order);
    assert_eq!(rotations(&made[0], None), [90, 90, 0, 0, 0, 0, 0, 270]);
    drop(ears);
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn changes_to_the_pages_are_undone_and_done_again() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let app = organize(&desktop, &[folder.named("a.pdf", 6)]);
    app.wait_for_focus("desk.pages/0");
    app.press(VK_HOME);
    app.press_with_shift(VK_RIGHT);
    app.press(VK_DELETE);
    wait_pages(&app, &was(&[3, 4, 5, 6]));
    app.press_with(&MOVE, VK_END);
    wait_pages(&app, &was(&[4, 5, 6, 3]));
    app.press_with(&CTRL, VK_Z);
    wait_pages(&app, &was(&[3, 4, 5, 6]));
    wait_chosen(&app, &[1]);
    // The same with the buttons. The one that has nothing more to do gives the keyboard back.
    app.click(&app.by_id("desk.undo"));
    wait_pages(&app, &was(&[1, 2, 3, 4, 5, 6]));
    wait_chosen(&app, &[1, 2]);
    assert!(!app.by_id("desk.undo").is_enabled());
    wait("the keyboard on the pages", || {
        app.focused()?.id().starts_with(GRID).then_some(())
    });
    app.press_with(&CTRL, VK_Y);
    app.click(&app.by_id("desk.redo"));
    wait_pages(&app, &was(&[4, 5, 6, 3]));
    app.use_it("pages.do.reset");
    wait_pages(&app, &was(&[1, 2, 3, 4, 5, 6]));
    app.press_with(&CTRL, VK_Z);
    wait_pages(&app, &was(&[4, 5, 6, 3]));
    assert_eq!(result(&app, &folder), ["a4", "a5", "a6", "a3"]);
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn pages_are_dragged_with_the_mouse() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let app = organize(&desktop, &[folder.named("a.pdf", 60)]);
    wait("the pages", || (pages(&app).len() == 60).then_some(()));
    app.click(&page(&app, 1));
    app.press_with(&CTRL, VK_RIGHT);
    app.press_with(&CTRL, VK_SPACE);
    wait_chosen(&app, &[1, 2]);
    app.drag(&page(&app, 1), &page(&app, 4), 0.95, || {
        app.shot("pages-dragging")
    });
    wait_chosen(&app, &[3, 4]);
    // Escape gives up what is being dragged, and nothing else.
    app.drag(&page(&app, 1), &page(&app, 8), 0.95, || {
        app.settled();
        app.press(VK_ESCAPE);
    });
    wait_chosen(&app, &[1]);
    assert_eq!(page(&app, 1).name(), "Page 1, was 3", "nothing has moved");
    assert!(app.look("pages.do.insert").is_some());
    // With Ctrl copies of them go. One that is not selected goes alone.
    app.drag(&page(&app, 1), &page(&app, 2), 0.95, || {
        send(&[key(VK_CONTROL, 0, false)]);
    });
    send(&[key(VK_CONTROL, 0, true)]);
    wait("a page more", || (pages(&app).len() == 61).then_some(()));
    wait_chosen(&app, &[3]);

    // Near the edge the pages scroll by themselves.
    let grid = app.by_id(GRID).place();
    let from = middle(page(&app, 1).place());
    app.point_at(&page(&app, 1));
    {
        let _held = HeldButton::press();
        move_to(from.0 + 20, from.1 + 20);
        move_to(from.0, grid.bottom - 6);
        let far = page(&app, 45);
        wait("the pages to scroll", || {
            (!far.is_offscreen()).then_some(())
        });
    }
    wait("the first page far away", || {
        let place = pages(&app).iter().position(|page| page.is_selected())?;
        (place > 20).then_some(())
    });

    // From the space beside them a rectangle selects those it goes over.
    app.press_with(&CTRL, VK_HOME);
    let (first, third) = (page(&app, 1), page(&app, 3));
    wait("the first pages", || (!first.is_offscreen()).then_some(()));
    let start = first.place();
    app.come_to_front();
    move_to(start.left - 3, start.top + 20);
    {
        let _held = HeldButton::press();
        let (x, y) = middle(third.place());
        move_to(start.left + 40, y);
        move_to(x, y);
        wait_chosen(&app, &[1, 2, 3]);
        app.shot("pages-rectangle");
    }
    let made = result(&app, &folder);
    assert_eq!(made.len(), 61);
    assert_eq!(made[..3], ["a4", "a3", "a1"]);
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn pages_of_other_files_are_inserted() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let app = organize(&desktop, &[folder.named("a.pdf", 3)]);
    wait_pages(&app, &was(&[1, 2, 3]));
    let place = page(&app, 2).place();
    let before_it = (place.left + 6, (place.top + place.bottom) / 2);
    let other = [folder.named("b.pdf", 2)];
    drop_files(&other, before_it, || app.shot("pages-files-over"));
    wait("five pages", || (pages(&app).len() == 5).then_some(()));
    wait_chosen(&app, &[2, 3]);
    let origin = texts::format(Lang::En, "app.pages.origin", &["1", "b.pdf"]);
    assert_eq!(page(&app, 2).name(), format!("Page 2, {origin}"));
    app.shot("pages-inserted");
    // With the button they go after those selected.
    app.use_it("pages.do.insert");
    app.answer_dialog(&folder.named("c.pdf", 1));
    wait("six pages", || (pages(&app).len() == 6).then_some(()));
    wait_chosen(&app, &[4]);
    let made = result(&app, &folder);
    assert_eq!(made, ["a1", "b1", "b2", "c1", "a2", "a3"]);
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn the_range_and_the_clicks_say_the_same() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let app = with_tool(&desktop, &[folder.named("a.pdf", 6)], ToolId::Extract);
    let range = app.by_id("option.pages");
    let wait_range = |expected: &str| {
        wait(&format!("the range {expected}"), || {
            (range.value() == expected).then_some(())
        });
    };
    range.set_value("2-3");
    wait_chosen(&app, &[2, 3]);
    app.click(&page(&app, 5));
    wait_range("5");
    app.press_with_shift(VK_RIGHT);
    wait_range("5-6");
    app.press_with(&CTRL, VK_HOME);
    app.press_with(&CTRL, VK_SPACE);
    wait_range("1, 5-6");
    // One click too many is taken back, and the file stays.
    app.click(&page(&app, 3));
    wait_range("3");
    app.press_with(&CTRL, VK_Z);
    wait_range("1, 5-6");
    // So is a rectangle that is given up.
    let (from, to) = (middle(page(&app, 2).place()), middle(page(&app, 3).place()));
    app.point_at(&page(&app, 2));
    {
        let _held = HeldButton::press();
        move_to(from.0 + 20, from.1);
        move_to(to.0, to.1);
        wait_range("2-3");
        app.press(VK_ESCAPE);
        wait_range("1, 5-6");
    }
    // What is wrong chooses nothing.
    range.set_value("1, 9");
    wait_chosen(&app, &[]);
    app.by_id("option.pages.problem");
    range.set_value("1, 5-6");
    wait_chosen(&app, &[1, 5, 6]);
    assert_eq!(result(&app, &folder), ["a1", "a5", "a6"]);
    app.close();

    let app = with_tool(&desktop, &[folder.named("b.pdf", 3)], ToolId::Rotate);
    wait_pages_turned(&app, &[1, 2, 3], "90");
    app.click(&page(&app, 2));
    app.by_id("option.angle.180").select();
    wait_pages_turned(&app, &[2], "180");
    assert_eq!(result(&app, &folder), ["b1", "b2 180", "b3"]);
    app.close();
}

fn wait_pages_turned(app: &App, expected: &[usize], angle: &str) {
    let turned = texts::format(Lang::En, "app.pages.turned", &[angle]);
    wait(&format!("{expected:?} turned by {angle}"), || {
        app.look(GRID)?;
        let pages = pages(app);
        let is_turned = |(page, _): &(&Found, usize)| page.name().ends_with(&turned);
        let found: Vec<usize> = pages
            .iter()
            .zip(1..)
            .filter(is_turned)
            .map(|two| two.1)
            .collect();
        (found == expected).then_some(())
    });
}

#[test]
#[ignore = "needs a desktop"]
fn a_document_is_cut_where_the_person_says() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let app = with_tool(&desktop, &[folder.named("a.pdf", 6)], ToolId::Split);
    wait_pages(&app, &was(&[1, 2, 3, 4, 5, 6]));
    let ranges = app.by_id("option.ranges");
    let wait_range = |expected: &str| {
        wait(&format!("the parts {expected}"), || {
            (ranges.value() == expected).then_some(())
        });
    };
    // The scissors are between a page and the one before.
    let cut = app.by_id("page.cut.2");
    assert_eq!(cut.name(), text("app.pages.cut"));
    app.click(&cut);
    wait_range("1-2, 3-6");
    app.wait_name("page.cut.2", text("app.pages.join"));
    // A click only moves the keyboard, and Enter opens nothing.
    app.click(&page(&app, 6));
    app.wait_for_focus("desk.pages/5");
    app.press(VK_RETURN);
    assert_eq!(ranges.value(), "1-2, 3-6");
    // With the keyboard: the arrows move it, and change nothing.
    app.focus(&page(&app, 4));
    app.press(VK_RIGHT);
    app.wait_for_focus("desk.pages/4");
    app.press_with(&CTRL, VK_X);
    wait_range("1-2, 3-4, 5-6");
    assert_eq!(page(&app, 5).name(), "Page 5, File 3");
    app.shot("pages-cut");
    let made = run(&app, &folder);
    let mut parts: Vec<_> = made.iter().map(|file| labels(file, None)).collect();
    parts.sort();
    assert_eq!(parts, [["a1", "a2"], ["a3", "a4"], ["a5", "a6"]]);

    app.use_it("back");
    app.by_id("option.mode.every").select();
    let count = app.by_id("option.every");
    count.set_value("4");
    wait("the parts of four pages", || {
        let name = pages(&app).get(4)?.name();
        (name == "Page 5, File 2").then_some(())
    });
    assert!(!app.by_id("page.cut.4").is_enabled());
    assert!(app.look("page.cut.2").is_none());
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn a_thousand_pages_are_at_hand() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let app = organize(&desktop, &[folder.named("a.pdf", 1000)]);
    app.wait_for_focus("desk.pages/0");
    app.press(VK_END);
    app.wait_for_focus("desk.pages/999");
    assert_eq!(app.focused().unwrap().place_in_set(), (1000, 1000));
    app.press_with(&CTRL, VK_A);
    let all = texts::format(Lang::En, "app.pages.chosen.many", &["1,000", "1,000"]);
    app.wait_name("pages.count", &all);
    app.press(VK_HOME);
    app.wait_for_focus("desk.pages/0");
    // Some rows at once, to the end.
    app.press_with_shift(VK_NEXT);
    let last = app.focused().unwrap().place_in_set().0 as usize;
    assert!(last > 8);
    app.press_with(&MOVE, VK_END);
    let first = format!("Page 1, was {}", last + 1);
    app.press_with(&CTRL, VK_HOME);
    wait("another first page", || {
        (page(&app, 1).name() == first).then_some(())
    });

    // The slider and the wheel with Ctrl change the size of the pages.
    let size = app.by_id("pages.size");
    let before = page(&app, 1).height();
    size.set_range_value(70.0);
    wait("larger pages", || {
        (page(&app, 1).height() > before + 100).then_some(())
    });
    let grid = app.by_id(GRID);
    app.point_at(&grid);
    send(&[key(VK_CONTROL, 0, false)]);
    app.wheel(&grid, -3);
    wait("smaller pages", || {
        (size.range_value() < 60.0).then_some(())
    });
    send(&[key(VK_CONTROL, 0, true)]);
    app.focus(&size);
    app.press(VK_HOME);
    wait("the smallest pages", || {
        (size.range_value() == 0.0).then_some(())
    });
    app.shot("pages-smallest");

    let made = result(&app, &folder);
    let expected = (last + 1..=1000).chain(1..=last);
    let expected: Vec<String> = expected.map(|page| format!("a{page}")).collect();
    assert_eq!(made, expected);
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn files_with_problems_among_the_pages() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    give_up_pages_soon();
    let app = organize_later(&desktop, folder.torn("torn.pdf"));
    let none = format!("Page 2, {}", text("app.pages.no-preview"));
    wait_pages(&app, &["Page 1".to_owned(), none, "Page 3".to_owned()]);
    app.shot("pages-no-preview");
    app.close();

    // A locked one shows its pages once it is open.
    let app = organize_later(&desktop, folder.locked("locked.pdf", "secret"));
    app.use_it("notes.unlock");
    app.wait_for_focus("dialog.password");
    app.write("secret");
    app.press(VK_RETURN);
    wait_pages(&app, &was(&[1, 2]));
    app.close();

    // One that changes starts again from the pages it has now.
    let file = folder.named("changed.pdf", 5);
    let app = organize_later(&desktop, file.clone());
    wait_pages(&app, &was(&[1, 2, 3, 4, 5]));
    page(&app, 1).select();
    app.focus(&page(&app, 1));
    app.press(VK_DELETE);
    wait_pages(&app, &was(&[2, 3, 4, 5]));
    folder.named("changed.pdf", 3);
    come_back(&app);
    wait_pages(&app, &was(&[1, 2, 3]));
    std::fs::remove_file(&file).unwrap();
    come_back(&app);
    app.wait_gone(GRID);
    app.wait_files(1);
    assert!(!app.by_id("start").is_enabled());
    app.shot("pages-file-gone");
    app.close();
}

/// The tool is chosen before anything is known of the file.
fn organize_later(desktop: &Desktop, file: PathBuf) -> App<'_> {
    let app = desktop.open(args(&[file]));
    app.use_it("tool.organize");
    app.wait_name("page.title", texts::tool_name(Lang::En, ToolId::Organize));
    app
}

/// The final program scrolls over it by itself, and CI writes how long the frames took.
#[test]
#[ignore = "leaves a document"]
fn a_thousand_pages_to_measure() {
    std::fs::write(THOUSAND, report_of(1000)).unwrap();
    std::fs::write(HUNDRED, report_of(100)).unwrap();
    std::fs::write(CROWDED, crowded(2000)).unwrap();
    // Those for the first page and the memory.
    let folder = concat!(env!("CARGO_TARGET_TMPDIR"), "/measure");
    pdfapp_testkit::to_measure(std::path::Path::new(folder));
}
