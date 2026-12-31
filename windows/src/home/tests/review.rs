//! Tries of a reviewer without a window. They print.
#![allow(warnings, clippy::all)]

use std::time::Instant;

use pdfapp_desk::editor::{self, Command as Edit, Pointer, Tool};
use pdfapp_page::{PageKey, Point as At};

use super::bench::{CTRL, NONE, SHIFT, Window, place};
use super::editing::editing;
use super::*;
use crate::home::editor::BOARD;
use crate::ui::{Hand, Pasted, Pen, Point, Typed};

fn letters(window: &mut Window, text: &str) {
    window.does(Event::Typed(Typed::Letters(text.to_owned())));
}

/// As the window does: the input method is told to finish when it has to.
fn tend(window: &mut Window) {
    if window.editor().must_finish_input_method() {
        App::input_has_finished(&mut window.home);
    }
}

#[test]
fn w1_speed_of_a_letter_in_a_long_text() {
    for length in [100, 5_000, 50_000, 99_000] {
        let mut window = editing(1000.0);
        window.write_on_page("");
        let words = "The quick brown fox jumps over the lazy dog. ".repeat(length / 45 + 1);
        window
            .home
            .handle(Event::Pasted(Pasted::Text(words[..length].to_owned())));
        window.home.pump();
        let mut worst = 0.0_f64;
        let start = Instant::now();
        for _ in 0..20 {
            let one = Instant::now();
            window.home.handle(Event::Typed(Typed::Letters("a".into())));
            let seen = window.home.board();
            window.view.see(seen);
            let text = window.editor().typing().unwrap().text().to_owned();
            let head = window.editor().typing().unwrap().head().index;
            let quads = window.editor().text_quads(head..head);
            worst = worst.max(one.elapsed().as_secs_f64() * 1e3);
            std::hint::black_box((text, quads));
        }
        println!(
            "w1 {length} letters: {:.1} ms on average, worst {worst:.1}, written {}",
            start.elapsed().as_secs_f64() * 50.0,
            window.written().len()
        );
        let one = Instant::now();
        window.show();
        println!(
            "w1   the whole window {:.1} ms",
            one.elapsed().as_secs_f64() * 1e3
        );
    }
}

#[test]
fn w2_speed_of_a_line() {
    let mut window = editing(1000.0);
    window.press("editor.tool.ink");
    let on = |window: &Window, x: f64, y: f64| window.home.on_page(x, y);
    let start = on(&window, 300.0, 200.0);
    window.view.pointer_down(start, NONE);
    window.settle();
    let mut last = 0;
    for points in [100, 1_000, 5_000, 10_000, 19_000] {
        for step in last..points {
            let turn = step as f32 * 0.05;
            let far = 20.0 + (step % 700) as f32 * 0.2;
            let at = point(start.x + turn.cos() * far, start.y + turn.sin() * far);
            window.view.pointer_moved(at, NONE);
        }
        // Without a frame for each: only the last ones are timed.
        for event in window.view.take_events() {
            window.home.handle(event);
        }
        last = points;
        let begun = Instant::now();
        for step in 0..20 {
            window
                .view
                .pointer_moved(point(start.x + step as f32, start.y + 5.0), NONE);
            for event in window.view.take_events() {
                window.home.handle(event);
            }
            let seen = window.home.board();
            window.view.see(seen);
        }
        println!(
            "w2 {points} points: {:.2} ms a movement",
            begun.elapsed().as_secs_f64() * 50.0
        );
    }
}

#[test]
fn w3_an_image_that_comes_while_writing() {
    let mut window = editing(1000.0);
    window.write_on_page("Mario");
    // Pasted before, and turned into a file meanwhile by the thread of the window.
    window
        .home
        .handle(Event::Pasted(Pasted::Image(b"\x89PNG nothing".to_vec())));
    println!("w3 still writing {}", window.editor().is_writing());
}

#[test]
fn w4_a_dot_for_a_signature() {
    let mut window = editing(1000.0);
    window.press("editor.tool.signature");
    let place = window.view.item(&"dialog.pad".into()).unwrap().rect;
    let at = point(place.x + 100.0, place.y + 80.0);
    window.click(at, false);
    let can = window.element("dialog.sign").unwrap().is_enabled();
    println!("w4 a click: can sign {can}");
    if can {
        window.press("dialog.sign");
    }
    println!(
        "w4 dialog {} things {} tool {:?}",
        window.has("dialog"),
        window.objects().len(),
        window.editor().tool()
    );
}

#[test]
fn w5_closing_while_signing() {
    let mut window = editing(1000.0);
    window.add_rectangle();
    window.press("editor.tool.signature");
    window.sign_on_pad();
    App::close(&mut window.home);
    window.settle();
    println!(
        "w5 dialog {:?}",
        window.element("dialog").map(|d| d.name().to_owned())
    );
    window.press("dialog.cancel");
    println!(
        "w5 after Cancel: signing {} tool {:?}",
        window.has("dialog.pad"),
        window.editor().tool()
    );
}

#[test]
fn w6_signing_with_the_keyboard() {
    let mut window = editing(1000.0);
    window.press("editor.tool.signature");
    let mut stops = Vec::new();
    for _ in 0..8 {
        stops.push(format!("{:?}", window.view.focus()));
        window.key(Key::Tab);
    }
    println!("w6 {stops:?}");
    window.sign_on_pad();
    println!("w6 focus after drawing {:?}", window.view.focus());
    // Escape in the middle of a line.
    let place = window.view.item(&"dialog.pad".into()).unwrap().rect;
    window
        .view
        .pointer_down(point(place.x + 50.0, place.y + 50.0), NONE);
    window.settle();
    window
        .view
        .pointer_moved(point(place.x + 90.0, place.y + 50.0), NONE);
    window.settle();
    window.view.pointer_cancelled();
    window.settle();
    println!("w6 after giving up a line {}", window.has("dialog.pad"));
    window.pressing(ShortcutKey::Escape, NONE);
    println!(
        "w6 after Escape {} focus {:?} tool {:?}",
        window.has("dialog"),
        window.view.focus(),
        window.editor().tool()
    );
}

#[test]
fn w7_an_input_method_and_commands() {
    let compose = |window: &mut Window, letters: &str| {
        window.does(Event::Typed(Typed::Composing(
            letters.to_owned(),
            letters.len(),
        )));
    };
    let ctrl = |c| (editor::Key::Character(c), CTRL);
    let what: Vec<(&str, Box<dyn Fn(&mut Window)>)> = vec![
        (
            "undo",
            Box::new(|w: &mut Window| {
                w.home.board_key(editor::Key::Character('z'), CTRL);
                w.settle();
            }),
        ),
        ("bold", Box::new(|w: &mut Window| w.press("property.bold"))),
        (
            "select all",
            Box::new(|w: &mut Window| {
                w.home.board_key(editor::Key::Character('a'), CTRL);
                w.settle();
            }),
        ),
        (
            "paste",
            Box::new(|w: &mut Window| w.does(Event::Pasted(Pasted::Text("P".into())))),
        ),
        ("zoom", Box::new(|w: &mut Window| w.press("editor.zoom-in"))),
        (
            "wheel",
            Box::new(|w: &mut Window| {
                let at = w.view.board_place().unwrap().center();
                w.view.wheel_on_board(at, 0.0, 30.0, NONE);
                w.settle();
            }),
        ),
        (
            "save",
            Box::new(|w: &mut Window| w.pressing(ShortcutKey::Letter('S'), CTRL)),
        ),
        (
            "another tool",
            Box::new(|w: &mut Window| w.press("editor.tool.ink")),
        ),
        (
            "number",
            Box::new(|w: &mut Window| {
                w.write("property.size", "20");
                w.does(Event::Submitted("property.size".into()));
            }),
        ),
        ("back", Box::new(|w: &mut Window| w.press("back"))),
    ];
    for (name, does) in what {
        let mut window = editing(1000.0);
        window.write_on_page("ab ");
        compose(&mut window, "xy");
        does(&mut window);
        let must = window
            .home
            .desk
            .editor()
            .map(|e| e.must_finish_input_method());
        if window.home.desk.editor().is_some() {
            tend(&mut window);
        }
        // What some input methods still say.
        window.does(Event::Typed(Typed::GivenUp));
        let text = window
            .home
            .desk
            .editor()
            .and_then(|e| e.typing().map(|t| t.text().to_owned()));
        println!(
            "w7 {name}: must finish {must:?}, text {text:?}, things {:?}",
            window
                .objects()
                .iter()
                .map(|o| o.name().to_owned())
                .collect::<Vec<_>>()
        );
    }
}

#[test]
fn w8_undo_in_and_out() {
    let mut window = editing(1000.0);
    window.add_rectangle();
    window.write_on_page("one two");
    letters(&mut window, " three");
    let key = |window: &mut Window, c: char| {
        window.home.board_key(editor::Key::Character(c), CTRL);
        window.settle();
        let text = window.editor().typing().map(|t| t.text().to_owned());
        println!(
            "w8 Ctrl+{c}: text {text:?}, things {:?}",
            window
                .objects()
                .iter()
                .map(|o| o.name().to_owned())
                .collect::<Vec<_>>()
        );
    };
    for c in "zzzzyyyyyzz".chars() {
        key(&mut window, c);
    }
}

#[test]
fn w9_warning_near_the_edges() {
    let mut window = editing(1000.0);
    for (x, y) in [(560.0, 60.0), (100.0, 560.0)] {
        window.press("editor.tool.text");
        window.click_page_at(x, y);
        letters(&mut window, "a😀");
        let place = window
            .view
            .item(&"editor.warning".into())
            .map(|item| (item.rect, item.visible()));
        println!(
            "w9 at {x},{y}: {place:?} in {:?}",
            window.view.board_place()
        );
        window.home.board_key(editor::Key::Escape, NONE);
        window.settle();
    }
}

#[test]
fn w10_a_space_after_a_text_is_put_with_the_keyboard() {
    let mut window = editing(1000.0);
    window.press("editor.tool.text");
    window.view.set_focus(&"property.do.Insert".into());
    window.view.rested();
    window.view.key_down(Key::Enter, NONE);
    window.settle();
    println!(
        "w10 writing {} focus {:?}, a space is swallowed {}",
        window.editor().is_writing(),
        window.view.focus(),
        window.view.is_sudden()
    );
}

#[test]
fn w11_texts_of_other_programs() {
    for text in [
        "one\r\ntwo\r\n",
        "a\tb",
        "a\u{0}b",
        "a\u{b}b\u{c}c",
        "line\u{2028}next\u{a0}x",
        "e\u{301} ﬁ",
        "\u{feff}x",
        "a\rb",
    ] {
        let mut window = editing(1000.0);
        window.does(Event::Pasted(Pasted::Text(text.to_owned())));
        println!(
            "w11 {text:?} -> {:?} warning {:?}",
            window.editor().typing().map(|t| t.text().to_owned()),
            window
                .element("editor.warning")
                .map(|e| e.name().to_owned())
        );
    }
}

#[test]
fn w12_dropped_while_writing_and_signing() {
    let mut window = editing(1000.0);
    window.press("editor.tool.signature");
    window.sign_on_pad();
    let logo = place(&window.folder, "logo.png");
    println!(
        "w12 could drop while signing {:?}",
        window.home.could_drop(&[logo.clone()]).is_some()
    );
    let at = window.home.on_page(300.0, 300.0);
    window.does(Event::DroppedAt(vec![logo], at));
    println!("w12 {:?}", window.has("dialog.pad"));
}

/// The same as `walk` of the text for screen readers, which is only built on Windows.
fn walk(places: &[usize], from: usize, count: i32) -> (usize, i32) {
    let last = places.len() as i32 - 1;
    let now = if count > 0 {
        places.partition_point(|&place| place <= from) as i32 - 1
    } else {
        places.partition_point(|&place| place < from) as i32
    };
    let to = now.saturating_add(count).clamp(0, last);
    (places[to as usize], to - now)
}

#[test]
fn w13_moving_by_nothing() {
    println!(
        "w13 from the middle of a word, by none: {:?}",
        walk(&[0, 6, 12], 3, 0)
    );
}

#[test]
fn w14_undo_of_a_composition_after_letters() {
    for (name, apart) in [("each letter", true), ("all at once", false)] {
        for ends in [true, false] {
            let mut window = editing(1000.0);
            window.write_on_page("");
            if apart {
                for one in ["a", "b", " "] {
                    letters(&mut window, one);
                }
            } else {
                letters(&mut window, "ab ");
            }
            if ends {
                for one in ["ｓ", "す", "すｓ", "すし", "susi"] {
                    window.does(Event::Typed(Typed::Composing(one.to_owned(), 1)));
                }
            } else {
                for one in ["s", "u", "s", "i"] {
                    letters(&mut window, one);
                }
            }
            let mut seen = vec![window.written().to_owned()];
            for _ in 0..3 {
                window.press("desk.undo");
                tend(&mut window);
                seen.push(format!(
                    "{:?}",
                    window.editor().typing().map(|t| t.text().to_owned())
                ));
            }
            println!("w14 {name}, composed {ends}: {seen:?}");
        }
    }
}

#[test]
fn w15_the_mouse_while_a_pen_draws() {
    let mut window = editing(1000.0);
    window.press("editor.tool.ink");
    let on = |window: &Window, x: f64, y: f64| window.home.on_page(x, y);
    let (a, b, c) = (
        on(&window, 100.0, 100.0),
        on(&window, 150.0, 120.0),
        on(&window, 200.0, 100.0),
    );
    let mouse = on(&window, 500.0, 700.0);
    window.view.finger_down(7, a, NONE, (false, true));
    window.settle();
    window.view.finger_moved(7, b, NONE);
    window.settle();
    // A mouse that lies still is told now and then; what the window does with it.
    window.view.moved_under_pointer(mouse);
    window.view.pointer_moved(mouse, NONE);
    window.settle();
    window.view.finger_moved(7, c, NONE);
    window.settle();
    window.view.finger_up(7, c, NONE);
    window.settle();
    let id = window.editor().objects()[0].id;
    println!(
        "w15 left, top, width, height of the line: {:?}",
        window.box_of(id)
    );
}

/// Out and back between two frames: a press of one place, or a rectangle?
#[test]
fn x1_out_and_back_at_once() {
    for together in [false, true] {
        let mut window = editing(1000.0);
        window.choose_shape("Rectangle");
        let at = |window: &Window, x: f64, y: f64| window.home.on_page(x, y);
        window.view.pointer_down(at(&window, 100.0, 100.0), NONE);
        window.settle();
        for (x, y) in [(200.0, 180.0), (100.5, 100.5)] {
            window.view.pointer_moved(at(&window, x, y), NONE);
            if !together {
                window.settle();
            }
        }
        window.view.pointer_up(at(&window, 100.5, 100.5), NONE);
        window.settle();
        println!(
            "x1 together {together}: things {} {:?}",
            window.objects().len(),
            window
                .editor()
                .objects()
                .first()
                .map(|one| window.box_of(one.id))
        );
    }
}

/// Of a line drawn with movements that come together, and one by one: the same.
#[test]
fn x2_together_and_apart_are_the_same_line() {
    let line = |many: usize| {
        let mut window = editing(1000.0);
        window.press("editor.tool.ink");
        let start = window.home.on_page(100.0, 200.0);
        window.view.pointer_down(start, NONE);
        window.settle();
        for step in 1..400_usize {
            let turn = step as f32 * 0.1;
            window.view.pointer_moved(
                point(start.x + step as f32 * 0.7, start.y + turn.sin() * 60.0),
                NONE,
            );
            if step % many == 0 {
                window.settle();
            }
        }
        window
            .view
            .pointer_up(point(start.x + 280.0, start.y), NONE);
        window.settle();
        let id = window.editor().objects()[0].id;
        format!("{:?}", window.editor().object(id).unwrap().content)
    };
    let one = line(1);
    for many in [2, 7, 50, 1000] {
        println!("x2 {many} together: the same {}", line(many) == one);
    }
}

/// Nothing on the pages, and a signature begun: the button that closes the window, again and again.
#[test]
fn x3_closing_with_only_a_signature_begun() {
    let mut window = editing(1000.0);
    window.press("editor.tool.signature");
    window.sign_on_pad();
    for time in 1..=3 {
        window.tasks.clear();
        App::close(&mut window.home);
        window.settle();
        let said: Vec<String> = window
            .tasks
            .iter()
            .filter_map(|task| match task {
                Task::Say(words) | Task::Mention(words) => Some(words.clone()),
                _ => None,
            })
            .collect();
        println!(
            "x3 time {time}: leaves {} dialog {:?} pad {} focus {:?} toast {:?} said {said:?}",
            window.tasks.contains(&Task::Leave),
            window.element("dialog").map(|one| one.name().to_owned()),
            window.has("dialog.pad"),
            window.view.focus(),
            window.home.toast
        );
    }
    window.press("dialog.cancel");
    println!(
        "x3 after Cancel: dialog {} leaves {}",
        window.has("dialog"),
        window.tasks.contains(&Task::Leave)
    );
}
