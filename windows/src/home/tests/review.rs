//! Trials of the review.
use super::bench::*;
use super::*;
use crate::ui::point;

fn click(window: &mut Window, at: crate::ui::Point) {
    window.view.pointer_down(at, NONE);
    window.settle();
    window.view.pointer_up(at, NONE);
    window.settle();
}
fn second_click(window: &mut Window, at: crate::ui::Point) {
    window.view.pointer_twice(at, NONE);
    window.settle();
    window.view.pointer_up(at, NONE);
    window.settle();
}
fn middle(window: &Window, id: &str) -> crate::ui::Point {
    window.view.item(&id.into()).unwrap().visible().center()
}

#[test]
fn r1_double_click_on_start() {
    let mut window = Window::new(&["a.pdf"]);
    window.press("tool.rotate");
    let at = middle(&window, "start");
    click(&mut window, at);
    println!(
        "R1 after one click: stage {:?} under pointer {:?}",
        window.home.desk.stage(),
        window.view.element_at(at)
    );
    second_click(&mut window, at);
    println!(
        "R1 after the second: stopping {}",
        window.home.desk.is_stopping()
    );
    // When the job is already over.
    let mut window = Window::new(&["a.pdf"]);
    window.press("tool.rotate");
    click(&mut window, at);
    window.finish_job();
    println!(
        "R1b results: under pointer {:?}",
        window.view.element_at(at)
    );
    second_click(&mut window, at);
    println!(
        "R1b after: stage {:?} title {:?}",
        window.home.desk.stage(),
        window.files()
    );
}

#[test]
fn r2_double_click_on_a_tool() {
    for tool in tools() {
        if Home::needs_pages(tool.id) {
            continue;
        }
        for size in [WINDOW, LEAST_WINDOW] {
            let mut window = Window::sized(&["a.pdf"], size, 1.0, Lang::En);
            let id = format!("tool.{}", tool.id.as_str());
            if !window.has(&id) {
                continue;
            }
            let at = middle(&window, &id);
            if window.view.element_at(at) != Some(&id.as_str().into()) {
                continue;
            }
            click(&mut window, at);
            let before = format!("{:?}", window.home.desk.options());
            let under = window.view.element_at(at).cloned();
            second_click(&mut window, at);
            let after = format!("{:?}", window.home.desk.options());
            println!(
                "R2 {id} {} under {:?}: changed option {} stage {:?} tool {:?}",
                size.height,
                under,
                before != after,
                window.home.desk.stage(),
                window.home.desk.tool().map(|t| t.name)
            );
        }
    }
}

#[test]
fn r3_enter_twice_shows_the_password() {
    let mut window = Window::new(&["locked.pdf"]);
    window.does(Event::Opened(
        window.view.children(Some(&FILES.into()))[0].clone(),
    ));
    assert_eq!(window.view.focus(), Some(&"dialog.password".into()));
    window.does(Event::PasswordEdited(
        "dialog.password".into(),
        Secret::new("wrong"),
    ));
    // Enter, and the answer has not come yet.
    window
        .home
        .handle(Event::Submitted("dialog.password".into()));
    window.show();
    println!("R3 focus while trying {:?}", window.view.focus());
    window.view.key_down(Key::Enter, NONE);
    for event in window.view.take_events() {
        println!("R3 {event:?}");
        window.home.handle(event);
    }
    window.show();
    let shown = |window: &Window| match window.element("dialog.password").unwrap().content() {
        Content::Password { is_shown, text, .. } => (*is_shown, text.reveal().to_owned()),
        _ => panic!(),
    };
    println!("R3 while trying shown {:?}", shown(&window));
    window.settle();
    println!(
        "R3 after wrong shown {:?} focus {:?}",
        shown(&window),
        window.view.focus()
    );
}

#[test]
fn r4_files_given_to_a_window_that_closes() {
    let mut window = Window::new(&["a.pdf"]);
    window.press("tool.rotate");
    window.press("start");
    window.home.close();
    window.settle();
    window.press("dialog.stop");
    let new = place(&window.folder, "new.pdf");
    window.tasks.clear();
    window.does(Event::Handed(vec![new]));
    println!("R4 told {:?}", window.tasks);
    window.finish_job();
    println!(
        "R4 then {:?}, waiting {:?}",
        window.tasks,
        window.home.waiting.len()
    );
}

#[test]
fn r5_old_selection_comes_back() {
    let mut window = Window::new(&["a.pdf", "b.pdf", "c.pdf", "d.pdf", "e.pdf"]);
    window.press("tool.merge");
    window.select(&[0]);
    window.pressing(ShortcutKey::Delete, NONE);
    println!(
        "R5 {:?} selected {:?}",
        window.files(),
        window.home.selected
    );
    window.select(&[2, 3]);
    println!("R5 chosen by the person {:?}", window.home.selected);
    window.press("back");
    println!("R5 after back {:?}", window.home.selected);
    // Without leaving: a file changes on the disk and the window comes to the front.
    let mut window = Window::new(&["a.pdf", "b.pdf", "c.pdf", "d.pdf", "e.pdf"]);
    window.select(&[0]);
    window.pressing(ShortcutKey::Delete, NONE);
    window.select(&[2, 3]);
    println!("R5b chosen {:?}", window.home.selected);
    std::fs::write(window.folder.path().join("b.pdf"), "changed a lot").unwrap();
    window.does(Event::CameToFront);
    println!("R5b after coming back {:?}", window.home.selected);
    window.pressing(ShortcutKey::Delete, NONE);
    println!("R5b after Delete {:?}", window.files());
}

#[test]
fn r6_a_job_that_does_not_start_is_not_said() {
    let mut window = Window::new(&["a.pdf"]);
    let gone = window.folder.path().join("gone");
    std::fs::create_dir(&gone).unwrap();
    window.does(Event::FolderChosen(gone.clone()));
    window.press("tool.rotate");
    window.view.set_focus(&"start".into());
    window.settle();
    std::fs::remove_dir(&gone).unwrap();
    window.tasks.clear();
    window.key(Key::Enter);
    println!(
        "R6 stage {:?} note {:?} tasks {:?} focus {:?}",
        window.home.desk.stage(),
        window.element("note.0.text").map(|e| e.name()),
        window.tasks,
        window.view.focus()
    );
}

#[test]
fn r7_enter_twice_on_start_and_focus_after_stop() {
    let mut window = Window::new(&["a.pdf", "b.pdf"]);
    window.press("tool.rotate");
    window.view.set_focus(&"start".into());
    window.key(Key::Enter);
    println!("R7 focus {:?}", window.view.focus());
    window.key(Key::Enter);
    println!(
        "R7 stopping {} focus {:?}",
        window.home.desk.is_stopping(),
        window.view.focus()
    );
    window.finish_job();
    println!("R7 results focus {:?}", window.view.focus());
}

#[test]
fn r8_search_during_a_job() {
    let mut window = Window::new(&["a.pdf"]);
    window.press("tool.rotate");
    window.press("start");
    let e = window.element("search").unwrap();
    println!("R8 enabled {}", e.is_enabled());
    window.does(Event::Edited("search".into(), "mer".into()));
    println!("R8 text {:?}", window.element("search").unwrap().content());
}

#[test]
fn r9_escape_held() {
    let mut window = Window::new(&["a.pdf"]);
    window.press("tool.protect");
    let key = window.home.desk.options()[0].key;
    window.does(Event::PasswordEdited(
        format!("option.{key}").into(),
        Secret::new("secret"),
    ));
    println!("R9 {:?}", window.home.desk.options()[0].value);
    window.pressing(ShortcutKey::Escape, NONE);
    println!("R9 stage {:?}", window.home.desk.stage());
    window.press("tool.protect");
    println!("R9 {:?}", window.home.desk.options()[0].value);
    let _ = point(0.0, 0.0);
}

#[test]
fn r10_the_list_changes_during_a_drag() {
    let mut window = Window::new(&["a.pdf", "b.pdf", "c.pdf"]);
    window.press("tool.merge");
    let ids: Vec<_> = window
        .view
        .children(Some(&FILES.into()))
        .into_iter()
        .cloned()
        .collect();
    let at = |w: &Window, i: usize| w.view.item(&ids[i]).unwrap().visible().center();
    let (first, third) = (at(&window, 0), at(&window, 2));
    window.view.pointer_down(first, NONE);
    window.settle();
    window
        .view
        .pointer_moved(point(third.x + 30.0, third.y), NONE);
    println!("R10 mark {:?}", window.view.drop_mark());
    let new = place(&window.folder, "n.pdf");
    window.does(Event::Dropped(vec![new.clone(), new], Some(0)));
    println!(
        "R10 {:?} mark {:?}",
        window.files(),
        window.view.drop_mark()
    );
    window.view.pointer_up(window.view_pointer(), NONE);
    window.settle();
    println!("R10 {:?}", window.files());
}

#[test]
fn r13_three_clicks_and_a_hand_that_moves() {
    let mut window = Window::new(&["a.pdf"]);
    window.press("tool.rotate");
    let at = middle(&window, "start");
    window.click(at, false);
    window.click(at, true);
    println!(
        "R13 two clicks: stopping {}",
        window.home.desk.is_stopping()
    );
    window.click(at, false);
    println!(
        "R13 three clicks: stopping {}",
        window.home.desk.is_stopping()
    );
    let mut window = Window::new(&["a.pdf"]);
    window.press("tool.rotate");
    window.click(at, false);
    // Too far for Windows to call it a double click.
    window.click(point(at.x + 8.0, at.y), false);
    println!(
        "R13 the hand moves: stopping {}",
        window.home.desk.is_stopping()
    );
}

#[test]
fn r14_removing_one_after_the_other() {
    let mut window = Window::new(&["a.pdf", "b.pdf", "c.pdf", "d.pdf"]);
    let badge = |window: &Window| {
        let items = window
            .view
            .items()
            .iter()
            .filter_map(|item| Some((item, item.element()?)));
        let mut badges = items.filter(|(_, e)| e.id().as_str().starts_with("file.remove"));
        badges.next().unwrap().0.visible().center()
    };
    let at = badge(&window);
    window.click(at, false);
    window.click(at, true);
    println!("R14 {:?}", window.files());
}

#[test]
fn r11_focus_on_start_while_files_arrive() {
    let mut window = Window::new(&["a.pdf"]);
    window.press("tool.compress");
    window.view.set_focus(&"start".into());
    window.settle();
    let new = place(&window.folder, "b.pdf");
    window.home.handle(Event::Handed(vec![new]));
    window.show();
    println!("R11 while it arrives {:?}", window.view.focus());
    window.settle();
    println!("R11 after {:?}", window.view.focus());
}

#[test]
fn r12_a_file_that_changed_before_starting() {
    let mut window = Window::new(&["a.pdf"]);
    window.press("tool.rotate");
    window.view.set_focus(&"start".into());
    window.settle();
    std::fs::write(window.folder.path().join("a.pdf"), "something longer").unwrap();
    window.tasks.clear();
    window.key(Key::Enter);
    println!(
        "R12 said {:?} focus {:?}",
        window.tasks,
        window.view.focus()
    );
    window.tasks.clear();
    window.key(Key::Enter);
    println!("R12 again: running {}", window.has("stop"));
}
