//! A person who does things in the editor in any order, and an app that passes them on. Whatever
//! they do, what was added can be drawn and saved, stays on its page, and undo finds the way back.

use std::time::Duration;

use pdfapp_core::{JobEvent, PageBoxes, PageLayers, ToolId};
use pdfapp_desk::Stage;
use pdfapp_desk::editor::*;
use pdfapp_page::{Color, Motion, PageKey, Point, Rect, draw, drawn_bounds};

use crate::bench::*;

pub struct Random(u64);

impl Random {
    pub fn new(seed: u64) -> Random {
        Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1)
    }

    pub fn below(&mut self, most: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % most as u64) as usize
    }

    pub fn one<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.below(of.len())]
    }

    /// A number between two, sometimes a strange one.
    fn number(&mut self, from: f64, to: f64) -> f64 {
        match self.below(400) {
            0 => f64::NAN,
            1 => f64::INFINITY,
            2 => -1e12,
            _ => from + (to - from) * self.below(1000) as f64 / 1000.0,
        }
    }

    fn point(&mut self) -> Point {
        Point::new(self.number(-100.0, 1100.0), self.number(-100.0, 900.0))
    }

    fn held(&mut self) -> Modifiers {
        Modifiers {
            shift: self.below(4) == 0,
            primary: self.below(4) == 0,
            alt: self.below(8) == 0,
        }
    }
}

const COMMANDS: [Command; 23] = [
    Command::Undo,
    Command::Undo,
    Command::Redo,
    Command::SelectAll,
    Command::Escape,
    Command::Delete,
    Command::Duplicate,
    Command::Arrange(Order::Front),
    Command::Arrange(Order::Back),
    Command::Arrange(Order::Forward),
    Command::Arrange(Order::Backward),
    Command::Nudge(-300.0, 40.0),
    Command::Nudge(1.0, 0.0),
    Command::Grow(30.0, -5.0),
    Command::Grow(-1000.0, 0.0),
    Command::Turn(33.0),
    Command::Next,
    Command::Previous,
    Command::EditText,
    Command::Bold,
    Command::Insert,
    Command::ZoomIn,
    Command::FitPage,
];

const KEYS: [Key; 15] = [
    Key::Left,
    Key::Right,
    Key::Up,
    Key::Down,
    Key::Home,
    Key::End,
    Key::PageUp,
    Key::PageDown,
    Key::Backspace,
    Key::Delete,
    Key::Enter,
    Key::Escape,
    Key::Tab,
    Key::Character('z'),
    Key::Character('a'),
];

const WORDS: [&str; 7] = ["a", " ", "è\n", "uno due", "日本", "👩‍👧", "\u{1}"];

#[test]
fn anything_in_any_order() {
    let sessions = std::env::var("PDFAPP_STRESS").ok();
    let sessions = sessions.and_then(|count| count.parse().ok()).unwrap_or(25);
    for seed in 1..=sessions {
        play(seed);
    }
}

fn play(seed: u64) {
    let mut random = Random::new(seed);
    let service = FakeService::with(&[("a.pdf", document(5))]);
    {
        let mut says = service.says();
        let layers = PageLayers {
            multiply: true,
            above: true,
            exact: true,
        };
        says.layers.insert(1, layers);
        says.dead_pages.insert(3);
        says.boxes = vec![PageBoxes {
            page: 0,
            boxes: vec![Rect::new(100.0, 100.0, 300.0, 200.0)],
        }];
    }
    let mut bench = Bench::with(service);
    let path = bench.add_real("a.pdf", "one");
    bench.choose(ToolId::Edit);
    let logo = crate::editor::image(&bench, "logo.png");
    let screen = Screen {
        width: 1000.0,
        height: 800.0,
        pixels: 1.5,
        per_point: 4.0 / 3.0,
    };
    bench.desk.edit(|editor| editor.set_screen(screen));
    let mut clip: Option<Clip> = None;
    let mut before: Option<Frame> = None;
    for step in 0..150 {
        let what = random.below(29);
        let desk = &mut bench.desk;
        let pointer = Pointer {
            at: random.point(),
            held: random.held(),
            clicks: 1 + random.below(3) as u32,
        };
        desk.edit(|editor| match what {
            0..3 => editor.press(pointer),
            3..8 => editor.moved(pointer),
            8 => {
                let between = Pointer {
                    at: random.point(),
                    ..pointer
                };
                editor.moved_through(&[between, pointer]);
            }
            9..12 => editor.release(pointer),
            12 => editor.give_up(),
            13 => {
                let command = random.one(&COMMANDS);
                // Undo ends what was being dragged first, and these go on from it.
                let can = editor.is_dragging() || editor.can(command);
                let answer = editor.run(command);
                assert!(
                    can || answer == Answer::Ignored,
                    "{seed}, step {step}: {command:?}"
                );
            }
            14 => {
                let key = random.one(&KEYS);
                editor.key(key, pointer.held);
            }
            15 => editor.choose_tool(random.one(&Tool::ALL)),
            16 => editor.type_text(random.one(&WORDS)),
            17 => {
                let word = random.one(&WORDS);
                editor.compose(word, 0..random.below(5), None);
            }
            18 => editor.go(Motion::WordLeft, random.below(2) == 0),
            19 => {
                let change = random.one(&[
                    Change::Color(Color(1, 2, 3)),
                    Change::TextSize(30.0),
                    Change::Opacity(0.5),
                    Change::Fill(None),
                    Change::Border(None),
                    Change::Width(1e9),
                ]);
                editor.change(change);
            }
            20 => editor.scroll_by(random.number(-500.0, 500.0), random.number(-900.0, 900.0)),
            21 => editor.zoom_by(random.number(0.3, 3.0), pointer.at),
            22 => clip = editor.copy().or(clip.take()),
            23 => {
                if let Some(clip) = &clip {
                    let at = (random.below(2) == 0).then_some(pointer.at);
                    editor.paste(clip, at);
                }
            }
            24 => editor.paste_text(random.one(&WORDS)),
            26 => {
                let at = (random.below(2) == 0).then_some(pointer.at);
                editor.add_images(vec![logo.clone()], at);
            }
            27 => editor.open_menu(None).entries.clear(),
            28 => {}
            _ => editor.go_to(PageKey(random.below(6) as u32)),
        });
        // The input method is told to finish, and answers something.
        if desk.editor().unwrap().must_finish_input_method() {
            desk.edit(|editor| {
                let before = editor.objects();
                editor.type_text("late");
                assert_eq!(editor.objects(), before);
                editor.input_method_finished();
            });
        }
        if what == 28 && random.below(4) == 0 {
            // Another program writes the file, with other pages.
            let pages = 2 + random.below(5);
            let documents = &mut bench.service.says().documents;
            documents.insert("a.pdf".into(), document(pages));
            let length = std::fs::read(&path).unwrap().len();
            std::fs::write(&path, "x".repeat(length + 1)).unwrap();
            bench.desk.look_again();
            if random.below(2) == 0 {
                bench.desk.accept_new_document();
            }
        }
        if bench.desk.editor().unwrap().is_outdated() && random.below(3) == 0 {
            bench.desk.accept_new_document();
        }
        if random.below(3) == 0 {
            bench.background.run_next();
        }
        if random.below(4) == 0 {
            bench.settle();
        }
        if random.below(40) == 0 {
            bench.desk.start();
            bench.settle();
        } else if bench.desk.stage() == Stage::Running && random.below(4) == 0 {
            let made = outcome(&path, &["a-edited.pdf"]);
            bench.tell(JobEvent::File(made));
            bench.finish(false);
            check_saved(&bench);
        }
        if random.below(12) == 0 {
            undo_and_redo(&mut bench, &format!("{seed}, step {step}, {what}"));
        }
        check(&bench, &mut before, &format!("{seed}, step {step}, {what}"));
    }
    bench.desk.edit(|editor| editor.run(Command::Escape));
    bench.background.advance(Duration::from_secs(1));
    bench.settle();
    // All the way back, and all the way forward again.
    let editor = |bench: &mut Bench, command| {
        let answer = bench.desk.edit(|editor| editor.run(command));
        answer.map(Answer::is_for_us)
    };
    editor(&mut bench, Command::Escape);
    editor(&mut bench, Command::Escape);
    while editor(&mut bench, Command::Redo) == Some(true) {}
    let last = added(&bench);
    let mut steps = 0;
    while editor(&mut bench, Command::Undo) == Some(true) {
        steps += 1;
        assert!(steps < 1000, "{seed}: undo never ends");
    }
    assert_eq!(added(&bench), Vec::<String>::new(), "{seed}");
    while editor(&mut bench, Command::Redo) == Some(true) {}
    assert_eq!(added(&bench), last, "{seed}");
}

/// All the way back and all the way forward again goes through the same documents.
fn undo_and_redo(bench: &mut Bench, said: &str) {
    let editor = bench.desk.editor().unwrap();
    if editor.is_writing() || editor.is_dragging() {
        return;
    }
    let run = |bench: &mut Bench, command| {
        let answer = bench.desk.edit(|editor| editor.run(command));
        answer == Some(Answer::Done)
    };
    let mut steps = 0;
    let mut back = vec![added(bench)];
    while run(bench, Command::Undo) {
        steps += 1;
        assert!(steps < 1000, "{said}: undo never ends");
        back.push(added(bench));
    }
    assert_eq!(back.last(), Some(&Vec::new()), "{said}");
    let mut forward = vec![added(bench)];
    for _ in 0..steps {
        assert!(run(bench, Command::Redo), "{said}");
        forward.push(added(bench));
    }
    back.reverse();
    assert_eq!(back, forward, "{said}");
}

/// What there is, wherever the window is scrolled.
fn added(bench: &Bench) -> Vec<String> {
    let editor = bench.desk.editor().unwrap();
    let objects = editor.objects().into_iter();
    let one = |object: ObjectView| {
        let placement = editor.object(object.id).unwrap().placement;
        format!("{} {placement:?}", object.name)
    };
    objects.map(one).collect()
}

fn check_saved(bench: &Bench) {
    let says = bench.service.says();
    let list = says.job.as_ref().unwrap().options.edits("edits");
    list.validate().unwrap();
}

fn check(bench: &Bench, before: &mut Option<Frame>, said: &str) {
    let editor = bench.desk.editor().unwrap();
    let frame = editor.frame();
    if let Some(before) = before.replace(frame.clone()) {
        let damage = frame.changes_from(&before);
        // What is out of the sheet changes nothing that is seen.
        assert!(damage == Damage::Nothing || frame != before, "{said}");
    }
    let view = editor.view();
    let (least, most) = view.zooms();
    assert!((least..=most).contains(&view.zoom()), "{said}");
    assert!(view.scroll().is_finite(), "{said}");
    for page in &frame.pages {
        assert!(page.place.bottom > 0.0 && page.place.top < 800.0, "{said}");
    }
    let mut ids = Vec::new();
    for object in editor.objects() {
        assert!(!ids.contains(&object.id), "{said}: twice");
        ids.push(object.id);
        let Some(placed) = editor.object(object.id) else {
            assert!(object.is_writing, "{said}");
            continue;
        };
        placed.validate().unwrap();
        // The letters of a text can go out of a box that is too narrow for them.
        let bounds = placed.bounds().grown(60.0);
        let is_near = bounds.right > -1.0
            && bounds.left < 596.0
            && bounds.bottom > -1.0
            && bounds.top < 843.0;
        // Of several being dragged together one can be out, until they are released.
        assert!(is_near || object.is_selected, "{said}: {bounds:?}");
    }
    // What is seen is what would be saved.
    for mark in frame
        .pages
        .iter()
        .flat_map(|page| editor.marks_on(page.page))
    {
        let Mark::Object { id, look, by } = mark else {
            continue;
        };
        let is_writing = editor
            .objects()
            .iter()
            .any(|one| one.id == id && one.is_writing);
        let Some(object) = editor.object(id).filter(|_| !is_writing) else {
            continue;
        };
        let expected = drawn_bounds(&draw(&object, fonts()), fonts());
        let seen = look.bounds.map(|bounds| bounds.moved(by));
        let sides = |r: Option<Rect>| r.map(|r| [r.left, r.top, r.right, r.bottom]);
        match (sides(seen), sides(expected)) {
            (Some(seen), Some(expected)) => {
                let mut pairs = seen.iter().zip(expected);
                assert!(
                    pairs.all(|(one, other)| (one - other).abs() < 1e-6),
                    "{said}"
                );
            }
            (seen, expected) => assert_eq!(seen, expected, "{said}"),
        }
    }
    for id in editor.selected() {
        assert!(ids.contains(id), "{said}: selected and not there");
    }
}
