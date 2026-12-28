//! What who cannot see the window is told of what happens in it.

use super::bench::{CTRL, NONE, Window};
use super::*;
use crate::ui::{Landmark, Role};

impl Window {
    /// What was said since the last call: at once, and after the rest.
    fn said(&mut self) -> Vec<String> {
        let tasks = std::mem::take(&mut self.tasks).into_iter();
        tasks
            .filter_map(|task| match task {
                Task::Say(words) => Some(words),
                Task::Mention(words) => Some(format!("({words})")),
                _ => None,
            })
            .collect()
    }

    fn help(&self, id: &str) -> &str {
        self.element(id).unwrap().help().unwrap_or_default()
    }
}

#[test]
fn who_searches_hears_what_there_is() {
    let mut window = Window::new(&[]);
    window.does(Event::Edited("search".into(), "rot".into()));
    let said = window.said();
    let [count] = &said[..] else {
        panic!("{said:?}");
    };
    assert!(count.ends_with(" tools)"), "{count}");
    // The same ones.
    window.does(Event::Edited("search".into(), "rot".into()));
    assert_eq!(window.said(), [""; 0]);
    window.does(Event::Edited("search".into(), "zzz".into()));
    // What is waiting to be said about the letters before is not true any more.
    let is_taken_back = |task: &Task| matches!(task, Task::Unmention);
    assert!(window.tasks.iter().any(is_taken_back));
    assert_eq!(window.said(), [""; 0]);
    assert!(window.element("tools.nothing").unwrap().is_told());
}

#[test]
fn a_job_that_stops_says_so() {
    let mut window = Window::new(&["a.pdf"]);
    window.press("tool.rotate");
    window.press("start");
    window.said();
    {
        let job = window.engine.job.lock().unwrap().take();
        let (_, on_event) = job.unwrap();
        on_event(JobEvent::Finished { cancelled: true });
    }
    window.settle();
    assert!(window.has("start"));
    assert_eq!(window.said(), ["Stopped"]);
}

#[test]
fn the_keys_that_cannot_start_say_why() {
    let start = |window: &mut Window| {
        window.said();
        window.pressing(ShortcutKey::Enter, CTRL);
        window.said()
    };
    let mut window = Window::new(&[]);
    window.press("tool.compress");
    assert_eq!(start(&mut window), ["Add a file to start."]);

    let mut window = Window::new(&["a.pdf"]);
    window.press("tool.split");
    window.does(Event::Edited("option.ranges".into(), "1-9".into()));
    let problem = window.name("option.ranges.problem").to_owned();
    assert_eq!(start(&mut window), [format!("Pages: {problem}")]);
    assert_eq!(window.view.focus(), Some(&"option.ranges".into()));
    let field = window.element("option.ranges").unwrap();
    assert!(field.is_wrong());
    assert_eq!(field.help(), Some(problem.as_str()));
    assert!(window.element("option.ranges.problem").unwrap().is_told());
}

#[test]
fn a_number_says_its_limits_and_what_it_becomes() {
    let mut window = Window::new(&["a.pdf"]);
    window.press("tool.split");
    window.press("option.mode.every");
    assert!(
        window
            .help("option.every")
            .starts_with("Write a number from 1 to")
    );
    assert_eq!(window.help("more.every"), window.name("option.every"));
    window.said();
    window.press("more.every");
    window.does(Event::Stepped("option.every".into(), true));
    assert_eq!(window.said(), ["2", "3"]);
}

#[test]
fn the_first_files_get_the_keyboard_and_the_others_are_told() {
    let mut window = Window::new(&[]);
    let first = window.home.first_focus().unwrap();
    assert_eq!(first, "desk.choose".into());
    assert!(window.view.begin(&first));
    let files = |window: &Window, names: &[&str]| {
        let files = names.iter().map(|name| bench::place(&window.folder, name));
        files.collect()
    };
    window.said();
    let chosen = files(&window, &["a.pdf", "b.pdf"]);
    window.does(Event::FilesChosen(chosen));
    // The list says how many when the keyboard enters it.
    assert_eq!(window.said(), [""; 0]);
    let (grid, at) = window
        .view
        .place_in_grid(window.view.focus().unwrap())
        .unwrap();
    assert_eq!((grid, at), (FILES.into(), 0));

    window.view.set_focus(&"desk.add".into());
    let chosen = files(&window, &["c.pdf"]);
    window.does(Event::FilesChosen(chosen));
    assert_eq!(window.said(), ["(3 files)"]);
    assert_eq!(window.view.focus(), Some(&"desk.add".into()));

    let window = Window::new(&["a.pdf"]);
    assert_eq!(window.home.first_focus(), Some(FILES.into()));
}

#[test]
fn who_leaves_a_tool_is_back_on_it_in_the_list() {
    let mut window = Window::new(&["a.pdf"]);
    window.view.set_focus(&"tool.compress".into());
    window.press("tool.compress");
    assert_ne!(window.view.focus(), Some(&"tool.compress".into()));
    window.pressing(ShortcutKey::Escape, NONE);
    assert_eq!(window.view.focus(), Some(&"tool.compress".into()));
}

/// Every screen can be gone through by its titles, its parts and its lists, and nothing on it is
/// said by a name that does not say it.
#[test]
fn the_window_has_titles_and_parts() {
    let mut window = Window::new(&["a.pdf", "locked.pdf"]);
    let titles = |window: &Window| -> Vec<(String, u8)> {
        let elements = window
            .view
            .items()
            .iter()
            .filter_map(crate::ui::Item::element);
        elements
            .filter(|element| element.role() == Role::Heading)
            .map(|element| (element.name().to_owned(), element.level().unwrap()))
            .collect()
    };
    let all = titles(&window);
    assert_eq!(all[0], ("2 files".into(), 1));
    assert!(
        all[1..].iter().all(|(_, level)| *level == 2) && all.len() > 3,
        "{all:?}"
    );
    let part = |id: &str| window.element(id).unwrap().landmark();
    assert_eq!(part("desk"), Some(Landmark::Main));
    assert_eq!(part("panel"), Some(Landmark::Navigation));
    window.press("tool.merge");
    assert_eq!(
        titles(&window),
        [("2 files".into(), 1), ("Merge".into(), 1)]
    );
    assert!(
        window
            .element("option.new-password.label")
            .unwrap()
            .is_silent()
    );

    window.pressing(ShortcutKey::Function(1), NONE);
    let written = window.element("shortcut.0").unwrap().written();
    assert_eq!(window.name("shortcut.0"), format!("{written}: Ctrl+O"));
}

fn told(window: &mut Window) -> Vec<String> {
    window
        .said()
        .into_iter()
        .chain([format!("focus {:?}", window.view.focus())])
        .collect()
}

#[test]
fn trial_the_same_search_twice() {
    let mut window = Window::new(&["a.pdf"]);
    window.does(Event::Edited("search".into(), "rot".into()));
    println!("first {:?}", told(&mut window));
    window.press("tool.rotate");
    window.press("back");
    println!("search now {:?}", window.home.desk.search());
    window.said();
    window.does(Event::Edited("search".into(), "rot".into()));
    println!("again {:?}", told(&mut window));
}

#[test]
fn trial_the_last_file_goes_after_a_tool() {
    for leaves in [false, true] {
        let mut window = Window::new(&["a.pdf"]);
        if leaves {
            window.press("tool.compress");
            window.press("back");
        }
        let grid = window.home.first_focus().unwrap();
        window.view.focus_for_trial(&grid);
        window.settle();
        println!("in the grid {:?}", window.view.focus());
        window.pressing(ShortcutKey::Letter('A'), CTRL);
        window.pressing(ShortcutKey::Delete, NONE);
        window.settle();
        println!(
            "leaves {leaves}: files {} {:?}",
            window.home.keys.len(),
            told(&mut window)
        );
    }
}

#[test]
fn trial_start_when_wrong() {
    let mut window = Window::new(&["a.pdf"]);
    window.press("tool.split");
    window.does(Event::Edited("option.ranges".into(), "1-9".into()));
    window.view.set_focus(&"back".into());
    window.view.take_changes();
    window.said();
    window.pressing(ShortcutKey::Enter, CTRL);
    println!(
        "{:?} help {:?}",
        told(&mut window),
        window.help("option.ranges")
    );
    println!("changes {:?}", window.view.take_changes());
}

#[test]
fn trial_names_cost() {
    use std::time::Instant;
    let names: Vec<String> = (0..300).map(|n| format!("f{n}.pdf")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut window = Window::new(&names);
    let start = Instant::now();
    for _ in 0..200 {
        window.show();
    }
    println!("300 files: {:?} a frame", start.elapsed() / 200);
    let start = Instant::now();
    for _ in 0..2000 {
        std::hint::black_box(window.home.desk.title());
    }
    println!("title: {:?}", start.elapsed() / 2000);
}
