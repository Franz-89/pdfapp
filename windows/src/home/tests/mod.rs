//! What a person does in the window.

mod bench;
mod review;

use std::path::PathBuf;
use std::time::Duration;

use pdfapp_core::{Accepts, JobEvent, Secret, tools};

use super::*;
use crate::ui::{Content, Element, Held, Key};

use bench::{CTRL, NONE, Window, place};

#[test]
fn every_tool_is_offered_and_can_be_chosen() {
    for tool in tools() {
        let mut window = Window::new(&[]);
        let id = format!("tool.{}", tool.id.as_str());
        assert_eq!(window.name(&id), texts::tool_name(Lang::En, tool.id));
        if Home::needs_pages(tool.id) {
            let row = window.element(&id).unwrap();
            assert!(!row.is_enabled());
            assert_eq!(
                row.help(),
                Some(texts::get(Lang::En, "app.result.not-ready"))
            );
            continue;
        }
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
    let states: [&dyn Fn(&mut Window); 6] = [
        &|_| {},
        &|window| window.press("tool.split"),
        &|window| {
            window.press("tool.protect");
            window.press("start");
        },
        &|window| window.press("tool.compress"),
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
            for (size, scale) in [(LEAST_WINDOW, 1.0), (LEAST_WINDOW, 1.5), (WINDOW, 2.25)] {
                for (number, state) in states.iter().enumerate() {
                    if number == 2 && files.len() > 1 {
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
    window.does(Event::Moved(FILES.into(), [first].into(), 3));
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
    let beside = texts::get(Lang::En, "app.destination.beside");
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
    assert_eq!(window.name("destination.choose"), "out");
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
