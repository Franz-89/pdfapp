//! What a person does in the window.

mod bench;
mod choosing;
mod editing;
mod pages;
mod pieces;
mod spoken;

use std::path::PathBuf;
use std::time::Duration;

use pdfapp_core::{Accepts, JobEvent, OptionKind, Secret, ToolId, tools};

use super::*;
use crate::ui::layout::metrics::LEAST_TARGET;
use crate::ui::{Content, Element, Held, Key, Moved, point};

use bench::{CTRL, NONE, Window, place};

#[test]
fn every_tool_is_offered_and_can_be_chosen() {
    for tool in pdfapp_core::catalog::all_tools() {
        let mut window = Window::new(&[]);
        let id = format!("tool.{}", tool.id.as_str());
        assert_eq!(window.name(&id), texts::tool_name(Lang::En, tool.id));
        window.press(&id);
        assert_eq!(window.name("page.title"), window.name("start"));
        // Every option that is shown now has its control.
        for option in window.home.desk.options() {
            assert!(window.has(&format!("option.{}", option.key)), "{option:?}");
        }
        window.press("back");
        assert!(window.has(&id));
    }
}

#[test]
fn nothing_is_cut_and_everything_can_be_reached() {
    let states: [&dyn Fn(&mut Window); 9] = [
        &|_| {},
        &|window| window.press("tool.split"),
        &|window| {
            window.press("tool.protect");
            window.press("start");
        },
        &|window| window.press("tool.compress"),
        &|window| window.press("tool.organize"),
        &|window| window.press("tool.extract"),
        &|window| window.press("tool.edit"),
        &|window| window.pressing(ShortcutKey::Function(1), NONE),
        &|window| {
            window.press("tool.rotate");
            window.does(Event::Pressing(Shortcut {
                key: ShortcutKey::Enter,
                held: CTRL,
                in_field: false,
            }));
        },
    ];
    for files in [&["a.pdf"][..], &["locked.pdf", "signed.pdf", "broken.pdf"]] {
        for lang in Lang::ALL {
            for (size, scale) in [
                (LEAST_WINDOW, 1.0),
                (LEAST_WINDOW, 1.5),
                (LEAST_WINDOW, 2.25),
                (WINDOW, 2.25),
            ] {
                for (number, state) in states.iter().enumerate() {
                    // To protect and to edit.
                    if matches!(number, 2 | 6) && files.len() > 1 {
                        continue;
                    }
                    let mut window = Window::sized(files, size, scale, *lang);
                    if number != 2 {
                        state(&mut window);
                    }
                    check_places(&window, &format!("{lang:?} {scale} {number}"));
                }
            }
        }
    }
}

/// What does not scroll is all in the window, and nothing has no room.
fn check_places(window: &Window, what: &str) {
    for item in window.view.items() {
        let Some(element) = item.element().filter(|_| !item.is_covered) else {
            continue;
        };
        assert!(!item.rect.is_empty(), "{what}: {element:?}");
        let least = item.rect.width.min(item.rect.height);
        assert!(
            !element.is_control() || least >= LEAST_TARGET,
            "{what}: {:?} is hard to click: {:?}",
            element.id(),
            item.rect
        );
        let mut up = item.parent;
        let mut scrolls = false;
        while let Some(parent) = up {
            let parent = &window.view.items()[parent];
            scrolls |= parent.element().is_some_and(Element::scrolls);
            up = parent.parent;
        }
        if !scrolls {
            let visible = item.visible();
            assert!(
                (visible.width - item.rect.width).abs() < 1.0
                    && (visible.height - item.rect.height).abs() < 1.0,
                "{what}: {:?} {:?} {visible:?}",
                element.id(),
                item.rect
            );
        }
    }
}

#[test]
fn a_file_goes_from_the_desk_to_its_result() {
    let mut window = Window::new(&["a.pdf", "wide.pdf"]);
    assert_eq!(window.name("desk.title"), "2 files");
    assert_eq!(window.name("desk.detail"), "6 pages");
    let first = window.view.children(Some(&FILES.into()))[0].clone();
    let Content::Cell(cell) = window.view.element(&first).unwrap().content() else {
        panic!("not a file");
    };
    assert!(cell.sheet.picture.is_some() && cell.title == "a.pdf");

    window.press("tool.rotate");
    assert_eq!(window.view.focus(), None, "nobody was using the keyboard");
    window.press("start");
    assert!(window.has("progress") && !window.has("start"));
    assert_eq!(window.home.progress(), Some(0.0));
    {
        let job = window.engine.job.lock().unwrap();
        let (job, on_event) = job.as_ref().unwrap();
        assert_eq!((job.tool, job.inputs.len()), (ToolId::Rotate, 2));
        on_event(JobEvent::Progress { done: 1, total: 3 });
    }
    window.settle();
    assert_eq!(window.name("progress.percent"), "33%");
    window.finish_job();
    assert_eq!(window.name("page.title"), "Done");
    let told = |task: &Task| matches!(task, Task::Say(words) if words.contains("2 new files"));
    assert!(window.tasks.iter().any(told));
    window.press("result.show");
    let shown = window.tasks.iter().rev().find_map(|task| match task {
        Task::ShowInFolder(files) => Some(files.len()),
        _ => None,
    });
    assert_eq!(shown, Some(2));
    window.press("result.continue");
    assert_eq!(window.files(), ["result 0.pdf", "result 1.pdf"]);
    assert!(window.has("tool.merge"));
}

#[test]
fn a_failed_file_is_told_beside_the_good_ones() {
    let mut window = Window::new(&["a.pdf", "broken.pdf"]);
    window.press("tool.repair");
    window.press("start");
    window.finish_job();
    assert_eq!(window.name("problem.0.title"), "broken.pdf");
    assert!(window.name("problem.0.text").contains("damaged"));
    // One result can be opened at once.
    assert!(window.has("result.open"));
}

#[test]
fn a_password_is_asked_for_until_it_is_right() {
    let mut window = Window::new(&["locked.pdf"]);
    window.press("tool.compress");
    window.press("start");
    assert_eq!(window.view.focus(), Some(&"dialog.password".into()));
    assert!(!window.element("dialog.open").unwrap().is_enabled());
    let type_it = |window: &mut Window, word: &str| {
        let secret = Secret::new(word);
        window.does(Event::PasswordEdited("dialog.password".into(), secret));
    };
    type_it(&mut window, "wrong");
    window.press("dialog.show");
    window.press("dialog.open");
    assert_eq!(window.name("dialog.problem"), "The password is wrong.");
    assert_eq!(window.view.focus(), Some(&"dialog.password".into()));
    let Content::Password { text, .. } = window.element("dialog.password").unwrap().content()
    else {
        panic!("not a password");
    };
    assert!(text.reveal().is_empty(), "ready for another");
    // What was typed is never in what describes the window.
    type_it(&mut window, "right");
    assert!(!format!("{:?}", window.view.items()).contains("right\""));
    assert!(!window.has("dialog.problem"));
    window.does(Event::Submitted("dialog.password".into()));
    assert!(!window.has("dialog"));
    assert!(window.has("progress"), "the job starts by itself");
}

#[test]
fn a_password_can_be_refused() {
    let mut window = Window::new(&["locked.pdf"]);
    let unlock = window
        .view
        .items()
        .iter()
        .filter_map(|item| item.element())
        .find(|element| element.id().as_str().starts_with("file.unlock"))
        .unwrap()
        .id()
        .clone();
    window.press(unlock.as_str());
    assert!(window.has("dialog"));
    window.pressing(ShortcutKey::Escape, NONE);
    assert!(!window.has("dialog"));
    // Enter on the file asks again.
    let file = Id::of_cell(&FILES.into(), window.home.keys.at(0).unwrap());
    window.view.set_focus(&file);
    window.key(Key::Enter);
    assert!(window.has("dialog"));
}

#[test]
fn one_file_can_be_skipped_when_there_are_more() {
    let mut window = Window::new(&["locked 1.pdf", "locked 2.pdf", "a.pdf"]);
    window.press("tool.compress");
    window.press("start");
    assert!(window.name("dialog").contains("locked 1.pdf"));
    window.press("dialog.skip");
    assert!(window.name("dialog").contains("locked 2.pdf"));
    assert!(!window.has("dialog.skip"), "nothing else is asked for");
    let right = Secret::new("right");
    window.does(Event::PasswordEdited("dialog.password".into(), right));
    window.press("dialog.open");
    assert!(window.has("progress"), "it goes on without the one skipped");
    window.finish_job();

    let mut window = Window::new(&["locked 1.pdf", "locked 2.pdf"]);
    window.press("tool.compress");
    window.press("start");
    window.press("dialog.cancel");
    assert!(!window.has("dialog") && window.has("start"));
}

#[test]
fn what_is_still_empty_is_said_beside_the_button() {
    let mut window = Window::new(&["a.pdf"]);
    window.press("tool.protect");
    assert!(!window.element("start").unwrap().is_enabled());
    let options = window.home.desk.options();
    assert!(window.name("needs").contains(options[0].label));
    let key = options[0].key;
    let secret = Secret::new("new");
    window.does(Event::PasswordEdited(
        format!("option.{key}").into(),
        secret,
    ));
    assert!(!window.has("needs") && window.element("start").unwrap().is_enabled());
}

#[test]
fn files_are_removed_and_come_back() {
    let mut window = Window::new(&["a.pdf", "b.pdf", "c.pdf"]);
    window.select(&[0, 1]);
    window.pressing(ShortcutKey::Delete, NONE);
    assert_eq!(window.files(), ["c.pdf"]);
    window.pressing(ShortcutKey::Letter('Z'), CTRL);
    assert_eq!(window.files(), ["a.pdf", "b.pdf", "c.pdf"]);
    assert_eq!(window.home.selected.len(), 2, "what came back is selected");
    window.pressing(ShortcutKey::Letter('Y'), CTRL);
    assert_eq!(window.files(), ["c.pdf"]);
    let ctrl_shift = Held {
        shift: true,
        ..CTRL
    };
    window.pressing(ShortcutKey::Letter('Z'), CTRL);
    window.pressing(ShortcutKey::Letter('Z'), ctrl_shift);
    assert_eq!(window.files(), ["c.pdf"]);
}

#[test]
fn the_order_changes_only_when_it_matters() {
    let mut window = Window::new(&["a.pdf", "b.pdf", "c.pdf"]);
    let later = Held {
        shift: true,
        alt: true,
        ..NONE
    };
    window.select(&[0]);
    window.press("tool.rotate");
    window.pressing(ShortcutKey::Right, later);
    assert_eq!(window.files(), ["a.pdf", "b.pdf", "c.pdf"]);
    window.press("back");
    window.press("tool.merge");
    window.select(&[0]);
    window.pressing(ShortcutKey::Right, later);
    assert_eq!(window.files(), ["b.pdf", "a.pdf", "c.pdf"]);
    let position = |task: &Task| matches!(task, Task::Say(words) if words == "Position 2 of 3");
    assert!(window.tasks.iter().any(position));
    let first = window.home.keys.at(0).unwrap();
    let moved = Moved {
        keys: [first].into(),
        to: 3,
        is_copy: false,
    };
    window.does(Event::Moved(FILES.into(), moved));
    assert_eq!(window.files(), ["a.pdf", "c.pdf", "b.pdf"]);
}

#[test]
fn menus_do_what_they_say() {
    let mut window = Window::new(&["a.pdf", "broken.pdf"]);
    window.press("desk.menu");
    let menu = window.menu();
    let undo = menu.iter().find(|(_, name, _)| name.starts_with("Undo"));
    assert!(undo.is_some());
    let (all, ..) = menu
        .iter()
        .find(|(_, name, _)| name == "Select all" || name == "Select All")
        .unwrap();
    window.does(Event::MenuPicked(*all));
    assert_eq!(window.home.selected.len(), 2);

    let id = Id::of_cell(&FILES.into(), window.home.keys.at(1).unwrap());
    window.does(Event::MenuAsked(Some(id), MenuPlace::Pointer));
    let menu = window.menu();
    let (remove, ..) = menu.iter().find(|(_, name, _)| name == "Remove").unwrap();
    assert!(
        menu.iter()
            .any(|(_, name, _)| name.eq_ignore_ascii_case("try again"))
    );
    window.does(Event::MenuPicked(*remove));
    assert!(window.files().is_empty());
    // A number of a menu that is no longer there.
    window.does(Event::MenuPicked(99));
}

#[test]
fn the_results_go_where_the_person_says() {
    let mut window = Window::new(&["a.pdf"]);
    window.press("tool.rotate");
    let in_folder = |name: &str| format!("{}: {name}", texts::get(Lang::En, "app.destination"));
    let beside = in_folder(texts::get(Lang::En, "app.destination.beside"));
    assert_eq!(window.name("destination.choose"), beside);
    window.press("destination.choose");
    let menu = window.menu();
    assert_eq!(menu.len(), 2);
    window.does(Event::MenuPicked(menu[1].0));
    assert!(matches!(
        window.tasks.last(),
        Some(Task::ChooseFolder { .. })
    ));
    let folder = window.folder.path().join("out");
    std::fs::create_dir(&folder).unwrap();
    window.does(Event::FolderChosen(folder.clone()));
    assert_eq!(window.name("destination.choose"), in_folder("out"));
    std::fs::remove_dir(&folder).unwrap();
    window.does(Event::CameToFront);
    window.press("back");
    window.press("tool.rotate");
    assert!(window.has("destination.problem"));
    window.press("destination.choose");
    let menu = window.menu();
    assert_eq!(menu.len(), 3);
    window.does(Event::MenuPicked(menu[0].0));
    assert_eq!(window.name("destination.choose"), beside);
}

#[test]
fn a_number_is_changed_with_the_arrows_too() {
    let mut window = Window::new(&["a.pdf"]);
    window.press("tool.split");
    let every = window
        .home
        .desk
        .options()
        .into_iter()
        .find(|option| matches!(option.kind, OptionKind::Choice { .. }))
        .unwrap();
    for choice in every.choices {
        window.press(&format!("option.{}.{}", every.key, choice.value));
        let options = window.home.desk.options();
        let number = options
            .iter()
            .find(|option| matches!(option.kind, OptionKind::Int { .. }));
        let Some(number) = number else { continue };
        let id = format!("option.{}", number.key);
        window.does(Event::Edited(id.clone().into(), "7".into()));
        window.does(Event::Stepped(id.clone().into(), true));
        window.press(&format!("more.{}", number.key));
        window.press(&format!("less.{}", number.key));
        let Content::Edit { text, .. } = window.element(&id).unwrap().content() else {
            panic!("not a field");
        };
        assert_eq!(text, "8");
        window.does(Event::Edited(id.clone().into(), "many".into()));
        assert!(window.has(&format!("{id}.problem")));
        assert!(!window.element("start").unwrap().is_enabled());
        return;
    }
    panic!("no number");
}

#[test]
fn closing_during_a_job_asks_first() {
    let mut window = Window::new(&["a.pdf"]);
    window.press("tool.rotate");
    window.press("start");
    window.home.close();
    window.settle();
    assert_eq!(window.view.focus(), Some(&"dialog.cancel".into()));
    assert!(!window.tasks.contains(&Task::Leave));
    window.press("dialog.cancel");
    assert!(window.has("progress") && !window.has("dialog"));

    let Ending::Busy(why) = window.home.ending() else {
        panic!("it can end during a job");
    };
    assert!(!why.is_empty());
    window.settle();
    window.press("dialog.stop");
    assert!(!window.tasks.contains(&Task::Leave));
    assert!(!window.element("stop").unwrap().is_enabled());
    window.finish_job();
    assert!(window.tasks.contains(&Task::Leave));
}

#[test]
fn the_question_goes_when_the_job_ends_by_itself() {
    let mut window = Window::new(&["a.pdf"]);
    window.press("tool.rotate");
    window.press("start");
    window.home.close();
    window.settle();
    window.finish_job();
    assert!(!window.has("dialog") && window.has("result.show"));
    window.home.close();
    window.settle();
    assert!(window.tasks.contains(&Task::Leave));
}

#[test]
fn files_that_come_during_a_job_wait() {
    let mut window = Window::new(&["a.pdf"]);
    window.press("tool.rotate");
    window.press("start");
    let more = place(&window.folder, "b.pdf");
    window.does(Event::Handed(vec![more]));
    assert_eq!(
        window.name("desk.toast"),
        texts::get(Lang::En, "app.adding.later")
    );
    window.does(Event::TimeIsUp);
    assert!(!window.has("desk.toast"));
    assert_eq!(window.files(), ["a.pdf"]);
    window.finish_job();
    // The results are not taken away from who has just waited for them.
    assert!(window.has("result.show"));
    window.press("back");
    assert_eq!(window.files(), ["a.pdf", "b.pdf"]);
}

#[test]
fn what_is_dragged_over_is_judged_by_its_name() {
    let mut window = Window::new(&["a.pdf", "b.pdf"]);
    let paths = |name: &str| vec![PathBuf::from(name)];
    assert_eq!(
        window.home.could_drop(&paths("c.pdf")),
        Some(DropKind::Anywhere)
    );
    assert_eq!(window.home.could_drop(&paths("c.exe")), None);
    window.press("tool.merge");
    assert_eq!(
        window.home.could_drop(&paths("c.pdf")),
        Some(DropKind::Between)
    );
    let dropped = place(&window.folder, "c.pdf");
    window.does(Event::Dropped(vec![dropped], Some(1)));
    assert_eq!(window.files(), ["a.pdf", "c.pdf", "b.pdf"]);
    window.pressing(ShortcutKey::Function(1), NONE);
    assert_eq!(window.home.could_drop(&paths("d.pdf")), None);
}

#[test]
fn the_search_finds_and_enter_chooses() {
    let mut window = Window::new(&[]);
    window.does(Event::Edited("search".into(), "zzz".into()));
    assert!(window.has("tools.nothing"));
    window.does(Event::Edited("search".into(), "rota".into()));
    window.does(Event::Stepped("search".into(), false));
    // Organize also speaks of rotating, but this is the one with the name.
    assert_eq!(window.view.focus(), Some(&"tool.rotate".into()));
    window.does(Event::Submitted("search".into()));
    assert_eq!(window.name("page.title"), "Rotate");
    // Escape goes back, one thing at a time.
    window.pressing(ShortcutKey::Escape, NONE);
    assert!(window.has("tool.rotate"));
}

#[test]
fn choosing_files_offers_what_the_tool_takes() {
    let mut window = Window::new(&[]);
    window.press("tool.images-to-pdf");
    window.press("desk.choose");
    let kinds = Accepts {
        pdf: false,
        images: true,
    };
    assert!(window.tasks.contains(&Task::ChooseFiles(kinds)));
    window.pressing(ShortcutKey::Letter('O'), CTRL);
    let asked = window.tasks.iter();
    assert_eq!(
        asked
            .filter(|task| matches!(task, Task::ChooseFiles(_)))
            .count(),
        2
    );
}

#[test]
fn a_disk_that_does_not_answer_can_be_given_up() {
    let mut window = Window::new(&[]);
    let slow = place(&window.folder, "slow.pdf");
    window.home.handle(Event::FilesChosen(vec![slow]));
    window.home.pump();
    window.background.advance(Duration::from_millis(500));
    window.home.pump();
    window.show();
    assert_eq!(window.name("desk.title"), "Adding files…");
    window.press("desk.stop-adding");
    assert_eq!(window.name("desk.title"), "Drop PDFs or images here");
}

#[test]
fn the_list_of_the_keys_has_every_command_with_keys() {
    let mut window = Window::new(&[]);
    window.pressing(ShortcutKey::Function(1), NONE);
    assert!(window.has("shortcut.0"));
    assert_eq!(window.name("shortcut.0.keys"), "Ctrl+O");
    assert_eq!(window.view.focus(), Some(&"dialog.cancel".into()));
    window.press("dialog.cancel");
    assert!(!window.has("shortcut.0"));
}

#[test]
fn quick_clicks_on_what_was_there_all_count() {
    let mut window = Window::new(&["a.pdf"]);
    window.press("tool.rotate");
    let place = |id: &str, window: &Window| window.view.item(&id.into()).unwrap().visible();
    let angle = |window: &Window| format!("{:?}", window.home.desk.options());
    let [half, back] = ["option.angle.180", "option.angle.270"].map(|id| place(id, &window));
    // From the edge of one to that of the next, as near as an impatient hand moves.
    let from = point(half.x + 20.0, half.bottom() - 1.0);
    let to = point(back.x + 20.0, back.y + 1.0);
    assert!((0.0..20.0).contains(&(to.y - from.y)), "{half:?} {back:?}");
    window.click(from, false);
    let first = angle(&window);
    window.click_again(to);
    assert_ne!(angle(&window), first);
    window.click(from, true);
    assert_eq!(angle(&window), first);
}

#[test]
fn a_second_click_is_only_for_what_the_first_was_on() {
    // On "Start", where "Stop" comes, and then what is under the results.
    let mut window = Window::new(&["a.pdf"]);
    window.press("tool.rotate");
    let at = window.middle("start");
    window.click(at, false);
    assert_eq!(window.view.element_at(at), Some(&"stop".into()));
    window.click(at, true);
    assert!(!window.home.desk.is_stopping());
    window.finish_job();
    let title = window.name("page.title").to_owned();
    let tasks = window.tasks.len();
    window.click(at, true);
    assert_eq!(
        (window.name("page.title"), window.tasks.len()),
        (&*title, tasks)
    );

    // Three and four times, and with a hand that shakes.
    let mut window = Window::new(&["a.pdf"]);
    window.press("tool.rotate");
    let at = window.middle("start");
    window.click(at, false);
    window.click(at, true);
    for by in [0.0, 3.0, -8.0] {
        window.click_again(point(at.x + by, at.y + by / 2.0));
        assert!(!window.home.desk.is_stopping(), "{by}");
    }
    // Later the person has seen it.
    window.click(at, false);
    assert!(window.home.desk.is_stopping());

    // On a tool, where an option or the button that starts can come.
    for tool in tools() {
        for size in [WINDOW, LEAST_WINDOW] {
            let mut window = Window::sized(&["a.pdf"], size, 1.0, Lang::En);
            let id = format!("tool.{}", tool.id.as_str());
            if !window.has(&id) {
                continue;
            }
            window.view.show_element(&id.as_str().into());
            let at = window.middle(&id);
            window.click(at, false);
            let options = format!("{:?}", window.home.desk.options());
            window.click(at, true);
            window.click_again(at);
            assert_eq!(window.home.desk.stage(), Stage::Options, "{id}");
            assert_eq!(format!("{:?}", window.home.desk.options()), options, "{id}");
        }
    }
}

#[test]
fn enter_twice_on_start_does_not_stop() {
    let mut window = Window::new(&["a.pdf"]);
    window.press("tool.rotate");
    window.view.set_focus(&"start".into());
    window.key(Key::Enter);
    assert_eq!(window.view.focus(), Some(&"stop".into()));
    window.key_at_once(Key::Enter, NONE);
    window.key_at_once(Key::Space, NONE);
    assert!(!window.home.desk.is_stopping());
    // When it is over at once the results do not hear it either.
    window.finish_job();
    let tasks = window.tasks.len();
    window.key_at_once(Key::Enter, NONE);
    assert_eq!(window.tasks.len(), tasks);
    // After a moment they do.
    window.key(Key::Enter);
    assert!(matches!(window.tasks.last(), Some(Task::ShowInFolder(_))));
}

#[test]
fn the_keyboard_goes_back_to_start_after_stopping() {
    let mut window = Window::new(&["a.pdf"]);
    window.press("tool.rotate");
    window.view.set_focus(&"start".into());
    window.key(Key::Enter);
    window.key(Key::Enter);
    assert!(window.home.desk.is_stopping());
    assert_eq!(
        window.view.focus(),
        Some(&"stop".into()),
        "also while it stops"
    );
    window.key(Key::Enter);
    let (_, on_event) = window.engine.job.lock().unwrap().take().unwrap();
    on_event(JobEvent::Finished { cancelled: true });
    window.settle();
    assert_eq!(window.view.focus(), Some(&"start".into()));
}

#[test]
fn a_job_that_does_not_start_is_told_and_leaves_the_keyboard() {
    let mut window = Window::new(&["a.pdf"]);
    let gone = window.folder.path().join("gone");
    std::fs::create_dir(&gone).unwrap();
    window.does(Event::FolderChosen(gone.clone()));
    window.press("tool.rotate");
    window.view.set_focus(&"start".into());
    std::fs::remove_dir(&gone).unwrap();
    window.tasks.clear();
    window.key(Key::Enter);
    let reason = window.name("note.0.text").to_owned();
    assert!(reason.contains("gone"));
    let told = window
        .tasks
        .iter()
        .filter(|task| **task == Task::Say(reason.clone()));
    assert_eq!(told.count(), 1);
    assert_eq!(window.view.focus(), Some(&"start".into()));
}

#[test]
fn start_keeps_the_keyboard_while_a_file_is_read() {
    let mut window = Window::new(&["a.pdf"]);
    window.press("tool.rotate");
    window.view.set_focus(&"start".into());
    let new = place(&window.folder, "b.pdf");
    window.home.handle(Event::Handed(vec![new]));
    window.show();
    assert!(!window.element("start").unwrap().is_enabled());
    assert_eq!(window.view.focus(), Some(&"start".into()));
    assert!(window.view.stops().contains(&"start".into()));
    window.key_at_once(Key::Enter, NONE);
    assert!(window.has("start"), "nothing starts");
    window.settle();
    assert!(window.element("start").unwrap().is_enabled());
}

#[test]
fn only_a_change_of_the_list_changes_what_is_selected() {
    let mut window = Window::new(&["a.pdf", "b.pdf", "c.pdf", "d.pdf", "e.pdf"]);
    window.press("tool.merge");
    window.select(&[0]);
    window.pressing(ShortcutKey::Delete, NONE);
    window.select(&[2, 3]);
    let chosen = window.home.selected.clone();
    window.press("back");
    assert_eq!(window.home.selected, chosen);
    // Another program changes a file, and the person comes back.
    std::fs::write(window.folder.path().join("b.pdf"), "changed a lot").unwrap();
    window.does(Event::CameToFront);
    assert_eq!(window.home.selected, chosen);
    let new = place(&window.folder, "f.pdf");
    window.does(Event::Dropped(vec![new], None));
    assert_eq!(window.home.selected, chosen);
    window.pressing(ShortcutKey::Delete, NONE);
    assert_eq!(window.files(), ["b.pdf", "c.pdf", "f.pdf"]);
}

#[test]
fn enter_twice_in_the_password_only_tries_it() {
    let mut window = Window::new(&["locked.pdf"]);
    window.press("tool.compress");
    window.press("start");
    let field: Id = "dialog.password".into();
    let shown = |window: &Window| match window.element("dialog.password").unwrap().content() {
        Content::Password { is_shown, text, .. } => (*is_shown, text.reveal().to_owned()),
        other => panic!("{other:?}"),
    };
    window
        .home
        .handle(Event::PasswordEdited(field.clone(), Secret::new("wrong")));
    window.home.handle(Event::Submitted(field.clone()));
    window.show();
    // The answer has not come yet.
    assert_eq!(window.view.focus(), Some(&field));
    assert!(!window.element("dialog.open").unwrap().is_enabled());
    window.home.handle(Event::Submitted(field.clone()));
    window.tasks.clear();
    window.settle();
    assert_eq!(shown(&window), (false, String::new()));
    let wrong = texts::get(Lang::En, "error.wrong-password").to_owned();
    assert!(window.tasks.contains(&Task::Say(wrong)));

    // What is written meanwhile is not lost.
    window
        .home
        .handle(Event::PasswordEdited(field.clone(), Secret::new("wrong")));
    window.press("dialog.show");
    window.home.handle(Event::Submitted(field.clone()));
    window
        .home
        .handle(Event::PasswordEdited(field, Secret::new("right")));
    window.settle();
    assert_eq!(
        shown(&window),
        (false, "right".to_owned()),
        "and it is covered again"
    );
}

#[test]
fn a_shown_password_is_covered_for_the_next_one() {
    let mut window = Window::new(&["a.pdf"]);
    window.press("tool.protect");
    let key = window.home.desk.options()[0].key;
    window.press(&format!("show.{key}"));
    let is_shown = |window: &Window| {
        let field = window.element(&format!("option.{key}")).unwrap();
        matches!(field.content(), Content::Password { is_shown: true, .. })
    };
    assert!(is_shown(&window));
    window.press("back");
    window.press("tool.protect");
    assert!(!is_shown(&window));
}

#[test]
fn a_window_that_closes_takes_no_files() {
    let mut window = Window::new(&["a.pdf"]);
    window.press("tool.rotate");
    window.press("start");
    window.home.close();
    window.settle();
    assert!(window.home.takes_files(), "it only asks");
    window.press("dialog.stop");
    assert!(!window.home.takes_files());
}

#[test]
fn when_everything_ends_the_habits_are_written() {
    let mut window = Window::new(&["a.pdf"]);
    window.press("tool.rotate");
    window.press("option.angle.180");
    window.press("start");
    let settings = window.folder.path().join("settings.json");
    assert!(!window.home.stop_now(), "the job is still stopping");
    window.finish_job();
    assert!(window.home.stop_now());
    let written = std::fs::read_to_string(settings).unwrap();
    assert!(written.contains("180"), "{written}");
}

#[test]
fn the_keys_of_a_field_stay_in_the_field() {
    let window = Window::new(&["a.pdf"]);
    let takes = |key, held, in_field| {
        window.home.takes(Shortcut {
            key,
            held,
            in_field,
        })
    };
    for (key, held) in [
        (ShortcutKey::Delete, NONE),
        (ShortcutKey::Letter('Z'), CTRL),
        (ShortcutKey::Letter('Y'), CTRL),
        (ShortcutKey::Letter('A'), CTRL),
    ] {
        assert!(
            takes(key, held, false) && !takes(key, held, true),
            "{key:?}"
        );
    }
    assert!(takes(ShortcutKey::Letter('F'), CTRL, true));
}

#[test]
fn under_a_dialog_only_escape_answers() {
    let mut window = Window::new(&["a.pdf", "b.pdf"]);
    window.select(&[0]);
    window.pressing(ShortcutKey::Function(1), NONE);
    window.pressing(ShortcutKey::Delete, NONE);
    window.pressing(ShortcutKey::Letter('A'), CTRL);
    assert_eq!((window.files().len(), window.home.selected.len()), (2, 1));
    window.pressing(ShortcutKey::Escape, NONE);
    assert!(!window.has("dialog"));
}

#[test]
fn only_so_many_files_are_opened_at_once() {
    let names: Vec<String> = (0..16).map(|number| format!("{number}.pdf")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut window = Window::new(&names);
    window.pressing(ShortcutKey::Letter('A'), CTRL);
    let first = Id::of_cell(&FILES.into(), window.home.keys.at(0).unwrap());
    let can_open = |window: &mut Window| {
        window.does(Event::MenuAsked(Some(first.clone()), MenuPlace::Pointer));
        let menu = window.menu();
        let line = menu.iter().find(|(_, name, _)| name == "Open").unwrap();
        line.2
    };
    assert!(!can_open(&mut window));
    window.select(&(0..15).collect::<Vec<_>>());
    assert!(can_open(&mut window));
}

#[test]
fn the_search_waits_for_the_end_of_a_job() {
    let mut window = Window::new(&["a.pdf"]);
    window.press("tool.rotate");
    window.press("start");
    assert!(!window.element("search").unwrap().is_enabled());
    window.finish_job();
    assert!(window.element("search").unwrap().is_enabled());
}
