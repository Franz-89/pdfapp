//! Pictures of the pages one by one, for people to look at.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use pdfapp_core::{Lang, texts};
use windows::Win32::UI::Accessibility::UIA_ListItemControlTypeId;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

use crate::harness::{App, wait};
use crate::samples::{Folder, lease, report_of, slides};

const GRID: &str = "desk.pages";

/// The pictures of the pages come one after the other, and nobody says which is the last.
fn all_drawn(app: &App) {
    const LONG: Duration = Duration::from_millis(500);
    let (mut last, mut since) = (app.client(), Instant::now());
    wait("the pictures of the pages", || {
        let now = app.client();
        if now != last {
            (last, since) = (now, Instant::now());
        }
        (since.elapsed() > LONG).then_some(())
    });
}

fn wait_pages(app: &App, count: usize) {
    wait(&format!("{count} pages"), || {
        app.look(GRID)?;
        let pages = app.inside(GRID, UIA_ListItemControlTypeId);
        (pages.len() == count).then_some(())
    });
}

/// Every way to use the pages, in the look of now.
pub fn walk_pages<'a>(
    lang: Lang,
    folder: &Folder,
    open: impl Fn(&[PathBuf]) -> App<'a>,
    shot: impl Fn(&App, &str),
) {
    let page = |app: &App, place: usize| {
        app.inside(GRID, UIA_ListItemControlTypeId)
            .remove(place - 1)
    };
    let report = folder.add("Quarterly report.pdf", &report_of(14));
    let app = open(std::slice::from_ref(&report));
    app.wait_files(1);
    app.click(&app.by_id("tool.organize"));
    wait_pages(&app, 14);
    app.click(&page(&app, 1));
    app.press_with_shift(VK_RIGHT);
    app.press_with(&[VK_CONTROL], VK_R);
    app.press_with(&[VK_MENU, VK_SHIFT], VK_DOWN);
    all_drawn(&app);
    shot(&app, "pages-organize");
    app.close();

    let files = [
        folder.add("Residential lease.pdf", &lease(5)),
        folder.add("Workshop.pdf", &slides(6)),
    ];
    let app = open(&files);
    app.wait_files(2);
    app.click(&app.by_id("tool.organize"));
    wait_pages(&app, 11);
    app.click(&page(&app, 7));
    all_drawn(&app);
    shot(&app, "pages-files");
    app.close();

    let app = open(std::slice::from_ref(&report));
    app.wait_files(1);
    app.click(&app.by_id("tool.split"));
    wait_pages(&app, 14);
    app.by_id("option.ranges").set_value("1-3, 4-8, 11-14");
    let part = texts::format(lang, "app.pages.part", &["3"]);
    wait("the parts", || {
        page(&app, 11).name().contains(&part).then_some(())
    });
    app.hover(&page(&app, 6));
    all_drawn(&app);
    shot(&app, "pages-split");
    app.use_it("back");
    app.click(&app.by_id("tool.extract"));
    wait_pages(&app, 14);
    app.by_id("option.pages").set_value("2-4, 7");
    wait("the pages chosen", || {
        page(&app, 7).is_selected().then_some(())
    });
    all_drawn(&app);
    shot(&app, "pages-extract");
    app.close();
}
