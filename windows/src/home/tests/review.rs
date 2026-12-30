use super::bench::{CTRL, NONE, Window};
use super::editing::editing;
use super::*;
use crate::home::editor::BOARD;
use pdfapp_page::Content as Added;

fn width_in_job(window: &Window) -> String {
    let job = window.engine.job.lock().unwrap();
    let text = format!("{:?}", job.as_ref().expect("a job").0);
    let at = text
        .find("width: ")
        .map(|at| text[at..].chars().take(400).collect::<String>());
    at.unwrap_or(text.chars().take(1500).collect())
}

fn width(window: &Window, id: pdfapp_page::ObjectId) -> f64 {
    match &window.editor().object(id).unwrap().content {
        Added::Shape(shape) => shape.stroke.expect("a border").width,
        _ => panic!(),
    }
}

#[test]
fn r1_typed_number_then_ctrl_s() {
    let mut window = editing(1000.0);
    let id = window.add_rectangle();
    window.write("property.width", "12");
    let shortcut = Shortcut {
        key: ShortcutKey::Letter('S'),
        held: CTRL,
        in_field: true,
    };
    assert!(window.home.takes(shortcut));
    window.does(Event::Pressing(shortcut));
    println!(
        "r1 focus {:?} width now {} job {}",
        window.view.focus(),
        width(&window, id),
        width_in_job(&window)
    );
    window.finish_job();
    println!("r1 title after save {}", window.home.title());
}

#[test]
fn r1b_typed_number_then_close() {
    let mut window = editing(1000.0);
    let id = window.add_rectangle();
    window.pressing(ShortcutKey::Letter('S'), CTRL);
    window.finish_job();
    window.write("property.width", "12");
    App::close(&mut window.home);
    window.settle();
    println!(
        "r1b dialog {} leaves {} width {}",
        window.has("dialog"),
        window.tasks.contains(&Task::Leave),
        width(&window, id)
    );
}

#[test]
fn r2_edge_scroll_inside_band() {
    let mut window = editing(1000.0);
    window.add_rectangle();
    let place = window.view.board_place().unwrap();
    let from = window.home.on_page(150.0, 100.0);
    for inside in [true, false] {
        window.view.pointer_down(from, NONE);
        window.settle();
        let y = if inside {
            place.bottom() - 2.0
        } else {
            place.bottom() + 2.0
        };
        window
            .view
            .pointer_moved(point(from.x, from.y + 40.0), NONE);
        window.settle();
        window.view.pointer_moved(point(from.x, y), NONE);
        window.settle();
        let before = window.editor().view().scroll();
        let wanted = window.editor().drag_scroll();
        for _ in 0..20 {
            window.view.drag_further(NONE);
            window.settle();
        }
        let after = window.editor().view().scroll();
        println!("r2 inside={inside} editor wants {wanted:?}, scroll {before:?} -> {after:?}");
        window.view.pointer_cancelled();
        window.settle();
    }
}

#[test]
fn r3_measure_circle() {
    let mut window = Window::sized(&["100 a.pdf"], size(1000.0, 700.0), 1.0, Lang::En);
    window.press("tool.edit");
    let place = window.view.board_place().unwrap();
    let middle = place.center();
    let mut last = middle;
    for number in 0..20 {
        let (c, r) = ((number % 5) as f32, (number / 5) as f32);
        let from = point(middle.x - 170.0 + c * 60.0, middle.y - 130.0 + r * 60.0);
        window.does(Event::Pressed("editor.tool.ellipse".into()));
        window.drag(from, point(from.x + 50.0, from.y + 40.0));
        last = point(from.x + 25.0, from.y);
    }
    let id = window.editor().selected()[0];
    println!("r3 before {:?}", window.box_of(id));
    window.view.pointer_down(last, NONE);
    window.settle();
    let mut frame = window.home.board().unwrap();
    let (mut run, mut longest) = (0, 0);
    let mut boxes = Vec::new();
    // 2 ms a step, 4 radians a second, two turns
    for step in 0..1600 {
        let turn = step as f32 * 0.002 * 4.0;
        let at = point(middle.x + turn.cos() * 160.0, middle.y + turn.sin() * 160.0);
        window.view.pointer_moved(at, NONE);
        for event in window.view.take_events() {
            window.home.handle(event);
        }
        let now = window.home.board().unwrap();
        if now.changes_from(Some(&frame), place).is_empty() {
            run += 1;
        } else {
            run = 0;
        }
        longest = longest.max(run);
        frame = now;
        if step % 200 == 0 {
            boxes.push(format!("{:?}", window.home.board_cursor(at)));
        }
    }
    window.view.pointer_up(middle, NONE);
    window.settle();
    println!(
        "r3 longest still {} ms; cursors {boxes:?}; after {:?}; undo {:?}",
        longest * 2,
        window.box_of(id),
        window.editor().undo_name()
    );
}

#[test]
fn r4_another_file_while_editing() {
    let mut window = editing(1000.0);
    window.add_rectangle();
    let other = place(&window.folder, "b.pdf");
    window.does(Event::Handed(vec![other]));
    println!(
        "r4 files {:?} board {} dialog {} toast {:?} said {:?}",
        window.files(),
        window.has(BOARD),
        window.has("dialog"),
        window.home.toast,
        window
            .tasks
            .iter()
            .filter(|t| matches!(t, Task::Say(_)))
            .collect::<Vec<_>>()
            .len()
    );
    println!(
        "r4 start {:?}",
        window
            .element("start")
            .map(|e| (e.is_enabled(), e.tip().map(str::to_owned)))
    );
    println!("r4 title {}", window.home.title());
}

#[test]
fn r5_right_button_while_dragging() {
    let mut window = editing(1000.0);
    let id = window.add_rectangle();
    let from = window.home.on_page(150.0, 100.0);
    window.view.pointer_down(from, NONE);
    window.settle();
    window
        .view
        .pointer_moved(point(from.x + 60.0, from.y + 60.0), NONE);
    window.settle();
    window.view.menu_at(point(from.x + 60.0, from.y + 60.0));
    window.settle();
    println!("r5 menu {:?}", window.menu().len());
    window.view.pointer_cancelled();
    window.settle();
    println!(
        "r5 box {:?} selected {:?}",
        window.box_of(id),
        window.editor().selected()
    );
}

#[test]
fn r6_shortcuts_dialog() {
    let mut window = editing(1000.0);
    window.pressing(ShortcutKey::Function(1), NONE);
    let mut all = Vec::new();
    for n in 0..80 {
        if window.has(&format!("shortcut.{n}")) {
            all.push(format!(
                "{}={}",
                window.name(&format!("shortcut.{n}")),
                window.name(&format!("shortcut.{n}.keys"))
            ));
        }
    }
    println!("r6 {all:#?}");
}

#[test]
fn r7_save_fails_when_leaving() {
    let mut window = editing(1000.0);
    window.add_rectangle();
    App::close(&mut window.home);
    window.settle();
    window.press("dialog.save");
    let (job, on_event) = window.engine.job.lock().unwrap().take().unwrap();
    on_event(JobEvent::File(pdfapp_core::FileOutcome {
        inputs: vec![job.inputs[0].path.clone()],
        outputs: vec![],
        error: Some(pdfapp_core::PdfError::new(
            pdfapp_core::ErrorCode::DamagedPdf,
            "",
        )),
        notices: vec![],
        bytes_before: 0,
        bytes_after: 0,
    }));
    on_event(JobEvent::Finished { cancelled: false });
    window.settle();
    println!(
        "r7 leaves {} dialog {} result {:?} detail {:?} title {} takes {}",
        window.tasks.contains(&Task::Leave),
        window.has("dialog"),
        window.element("result.title").map(|e| e.name().to_owned()),
        window
            .element("result.detail.0")
            .map(|e| e.name().to_owned()),
        window.home.title(),
        window.home.takes_files()
    );
}

#[test]
fn r8_page_words_during_wheel() {
    let mut window = Window::sized(&["100 a.pdf"], size(1000.0, 700.0), 1.0, Lang::En);
    window.press("tool.edit");
    let at = window.view.board_place().unwrap().center();
    for _ in 0..40 {
        window.view.wheel_on_board(at, 0.0, 300.0, NONE);
        for event in window.view.take_events() {
            window.home.handle(event);
        }
        window.home.pump();
        assert!(window.home.has_only_board_news());
    }
    println!(
        "r8 in sight {:?}, written {}",
        window.editor().view().current_page(),
        window.name("editor.page")
    );
}

#[test]
fn r10_typed_then_x_then_save() {
    let mut window = editing(1000.0);
    let id = window.add_rectangle();
    window.write("property.width", "12");
    App::close(&mut window.home);
    window.settle();
    println!(
        "r10 dialog {} focus {:?} width {}",
        window.has("dialog"),
        window.view.focus(),
        width(&window, id)
    );
    window.press("dialog.save");
    println!(
        "r10 at the saving: width {} job {}",
        width(&window, id),
        window.engine.job.lock().unwrap().is_some()
    );
}

#[test]
fn r11_alt_left_and_ctrl_enter() {
    let mut window = editing(1000.0);
    let id = window.add_rectangle();
    window.view.set_focus(&BOARD.into());
    let alt = Held { alt: true, ..NONE };
    let used = window.home.board_key(pdfapp_desk::editor::Key::Left, alt);
    window.settle();
    println!(
        "r11 used {used} angle {}",
        window.editor().object(id).unwrap().placement.angle
    );
    window.pressing(ShortcutKey::Escape, NONE);
    println!("r11 selected {:?}", window.editor().selected());
    let _ = window
        .home
        .board_key(pdfapp_desk::editor::Key::Escape, NONE);
    window.settle();
    let used = window.home.board_key(pdfapp_desk::editor::Key::Left, alt);
    println!("r11 nothing selected: used {used}");
    window.pressing(ShortcutKey::Left, alt);
    println!("r11 editing {}", window.has(BOARD));
}

#[test]
fn r12_failed_page_while_scrolling() {
    let mut window = Window::sized(&["100 a.pdf"], size(1000.0, 700.0), 1.0, Lang::En);
    window.engine.cannot_draw.lock().unwrap().push(1);
    window.press("tool.edit");
    window.background.advance(Duration::from_secs(1));
    window.settle();
    let at = window.view.board_place().unwrap().center();
    window.view.wheel_on_board(at, 0.0, 500.0, NONE);
    window.settle();
    window.background.advance(Duration::from_secs(1));
    window.settle();
    let words = |window: &Window| {
        window
            .view
            .item(&"editor.failed.2".into())
            .map(|i| i.rect.y)
    };
    let page = |window: &Window| {
        let frame = window.home.board().unwrap().frame;
        frame
            .pages
            .iter()
            .find(|p| p.page.0 == 1)
            .map(|p| p.place.top)
    };
    println!("r12 before {:?} {:?}", words(&window), page(&window));
    window.view.wheel_on_board(at, 0.0, 60.0, NONE);
    for event in window.view.take_events() {
        window.home.handle(event);
    }
    println!(
        "r12 only board {} words {:?} page {:?}",
        window.home.has_only_board_news(),
        words(&window),
        page(&window)
    );
}

/// What WM_MOUSEMOVE gives with no button down, after a release that never came.
#[test]
fn r13_a_release_that_is_lost() {
    let mut window = editing(1000.0);
    let id = window.add_rectangle();
    let from = window.home.on_page(120.0, 100.0);
    window.view.pointer_down(from, NONE);
    window.settle();
    window
        .view
        .pointer_moved(point(from.x + 30.0, from.y + 30.0), NONE);
    window.settle();
    // The release does not come. Much later the mouse moves with nothing pressed.
    for step in 1..=3 {
        for _ in 0..100 {
            window.view.drag_further(NONE);
            window.settle();
        }
        let to = point(from.x + 30.0 + step as f32 * 60.0, from.y + 30.0);
        window.view.pointer_moved(to, NONE);
        window.settle();
        println!(
            "r13 still dragging {} going on {}",
            window.view.is_on_board(),
            window.editor().is_dragging()
        );
    }
    let used = window
        .home
        .board_key(pdfapp_desk::editor::Key::Delete, NONE);
    window.settle();
    println!("r13 Delete used {used}, things {}", window.objects().len());
    // The next click anywhere on the pages.
    window.click_page_at(400.0, 600.0);
    println!("r13 after a click {:?}", window.box_of(id));
}
