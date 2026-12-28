//! Many things done in no particular order, while the background answers a piece at a time. What
//! must always be true is checked after each of them.

use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::sync::atomic::Ordering;
use std::time::Duration;

use pdfapp_core::{ErrorCode, JobEvent, OptionValue, PdfError, Secret, ToolId};
use pdfapp_desk::{FileId, FileState, PageCommand, Stage};

use crate::bench::*;

const NAMES: [&str; 9] = [
    "a.pdf",
    "b.pdf",
    "c.pdf",
    "d.pdf",
    "broken.pdf",
    "locked.pdf",
    "other.pdf",
    "i.png",
    "j.png",
];

/// The same numbers for the same seed.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % limit.max(1)
    }

    fn one<T: Copy>(&mut self, among: &[T]) -> T {
        among[self.below(among.len())]
    }

    fn some<T: Copy + Ord>(&mut self, among: &[T]) -> BTreeSet<T> {
        let chosen = among.iter().filter(|_| self.below(3) == 0);
        chosen.copied().collect()
    }
}

fn bench() -> Bench {
    let documents = [
        ("b.pdf", document(2)),
        ("c.pdf", document(3)),
        ("d.pdf", document(4)),
    ];
    let service = FakeService::with(&documents)
        .lock(&[("locked.pdf", "x"), ("other.pdf", "y")])
        .breaks(&["broken.pdf"]);
    let bench = Bench::with(service);
    for name in NAMES {
        fs::write(bench.folder.path().join(name), name).unwrap();
    }
    bench
}

/// Something a person, or another program, does. Gives its name.
fn act(bench: &mut Bench, random: &mut Random) -> String {
    let shown: Vec<FileId> = bench.desk.shown().to_vec();
    let desk = &mut bench.desk;
    match random.below(12) {
        0 | 1 => {
            let count = 1 + random.below(3);
            let names: Vec<&str> = (0..count).map(|_| random.one(&NAMES)).collect();
            let paths = names.iter().map(|name| bench.folder.path().join(name));
            let position = (random.below(2) == 0).then(|| random.below(6));
            desk.add(paths.collect(), position);
            format!("add {names:?} at {position:?}")
        }
        2 => {
            let some = random.some(&shown);
            if random.below(2) == 0 {
                desk.remove(&some);
                return format!("remove {some:?}");
            }
            let position = random.below(6);
            desk.move_to(&some, position);
            format!("move {some:?} to {position}")
        }
        3 => {
            let is_choosing = desk.page_chooser().is_some();
            let files = desk.shown().to_vec();
            let is_undo = random.below(2) == 0;
            if is_undo {
                desk.undo();
            } else {
                desk.redo();
            }
            // It never reaches the files under the pages.
            assert!(!is_choosing || desk.shown() == files);
            if is_undo { "undo" } else { "redo" }.to_owned()
        }
        4 | 5 => {
            let tool = random.one(&[
                ToolId::Merge,
                ToolId::Compress,
                ToolId::Organize,
                ToolId::Organize,
                ToolId::Rotate,
                ToolId::Split,
                ToolId::ImagesToPdf,
            ]);
            desk.choose(tool);
            format!("choose {tool}")
        }
        6 | 7 if desk.page_chooser().is_some() => {
            let count = desk.page_chooser().unwrap().page_count();
            let pages: Vec<u32> = (0..count).collect();
            let some = random.some(&pages);
            let page = random.below(count as usize) as u32;
            match random.below(7) {
                0 => desk.choose_pages(|pages| pages.choose(&some)),
                1 => desk.sweep_pages(|pages| pages.choose(&some)),
                2 => desk.end_sweep(),
                3 => desk.give_up_sweep(),
                4 => drop(desk.toggle_cut(page)),
                5 => desk.type_option("pages", random.one(&["1", "1-2", "9, x", ""])),
                _ => desk.type_option("ranges", random.one(&["1", "1, 2-3", "9, x", ""])),
            }
            format!("choose {some:?}, {page}")
        }
        6 | 7 => {
            let pages: Vec<_> = desk.page_tiles().iter().map(|tile| tile.id).collect();
            let command = random.one(&[
                PageCommand::RotateLeft,
                PageCommand::Duplicate,
                PageCommand::Delete,
                PageCommand::Later,
                PageCommand::Reset,
            ]);
            let some = random.some(&pages);
            desk.do_with_pages(command, &some);
            format!("{command:?} {some:?}")
        }
        8 => {
            let name = random.one(&NAMES[..7]);
            let path = bench.folder.path().join(name);
            let size = fs::metadata(&path).unwrap().len() as usize;
            fs::write(&path, "x".repeat(size + 1)).unwrap();
            let mut says = bench.service.says();
            let pages = document(1 + random.below(5));
            says.documents.insert(name.to_owned(), pages);
            if random.below(4) == 0 {
                says.passwords.insert(name.to_owned(), "x".to_owned());
            }
            says.broken.remove(name);
            drop(says);
            desk.look_again();
            format!("{name} changes")
        }
        9 => match desk.password_asked_for() {
            Some(_) if random.below(3) == 0 => match random.below(3) {
                0 => {
                    desk.give_up_password();
                    "give up".to_owned()
                }
                1 => {
                    desk.skip_password();
                    "skip".to_owned()
                }
                _ => {
                    desk.stop_passwords();
                    "stop asking".to_owned()
                }
            },
            Some(file) => {
                let password = random.one(&["x", "y", "z"]);
                desk.unlock(file, Secret::new(password));
                format!("unlock {file:?} with {password}")
            }
            None => {
                desk.ask_passwords();
                "ask".to_owned()
            }
        },
        10 => {
            desk.start();
            "start".to_owned()
        }
        _ => match random.below(4) {
            0 => {
                desk.stop();
                "stop".to_owned()
            }
            1 => {
                desk.retry();
                "retry".to_owned()
            }
            2 => {
                desk.go_back();
                "back".to_owned()
            }
            _ => {
                desk.continue_with_results();
                "continue".to_owned()
            }
        },
    }
}

/// What the job was asked is what is on screen.
fn check_job(bench: &Bench) -> Result<(), String> {
    let says = bench.service.says();
    let (Some(job), Stage::Running) = (&says.job, bench.desk.stage()) else {
        return Ok(());
    };
    // The page made from an image has another ending.
    let stem = |id| {
        let path = bench.desk.file(id).unwrap().path;
        path.file_stem().unwrap().to_owned()
    };
    let inputs = job.inputs.iter().map(|input| input.path.file_stem());
    let inputs: Vec<_> = inputs.map(|stem| stem.unwrap().to_owned()).collect();
    if job.tool != ToolId::Organize {
        let shown = bench.desk.shown().iter().map(|&id| stem(id));
        let is_same = shown.eq(inputs);
        return is_same.then_some(()).ok_or("other files".to_owned());
    }
    let editor = bench.desk.page_editor().ok_or("pages out of sight")?;
    let Some(OptionValue::Pages(pages)) = job.options.get("pages") else {
        return Err("no pages".to_owned());
    };
    let sent = pages.iter();
    let sent = sent.map(|page| (inputs[page.source as usize].clone(), page.page, page.rotate));
    let seen = editor.pages().iter().map(|page| {
        let file = editor.sources()[page.source as usize];
        (stem(file), page.page, page.rotation)
    });
    seen.eq(sent).then_some(()).ok_or("other pages".to_owned())
}

/// When there is nothing more to wait for.
fn check_rest(bench: &Bench) -> Result<(), String> {
    let desk = &bench.desk;
    let states = bench.states();
    if states.contains(&FileState::Checking) || desk.is_adding() {
        return Err("waiting for ever".to_owned());
    }
    if desk.is_inserting() && desk.password_asked_for().is_none() {
        return Err("inserting for ever".to_owned());
    }
    if let Some(file) = desk.password_asked_for() {
        let is_locked = desk
            .file(file)
            .is_some_and(|one| one.state == FileState::Locked);
        if !is_locked || !(desk.shown().contains(&file) || desk.is_inserting()) {
            return Err("a question about a file that is not here".to_owned());
        }
    }
    let is_ready = desk.stage() == Stage::Options && !desk.is_inserting();
    // What is typed badly says it beside its field.
    let is_told = !desk.notes().is_empty()
        || desk.what_is_missing().is_some()
        || desk.options().iter().any(|option| option.problem.is_some());
    if is_ready && !desk.can_run() && !is_told {
        return Err("it cannot start and nobody says why".to_owned());
    }
    Ok(())
}

fn end_job(bench: &mut Bench, random: &mut Random) {
    let on_event = bench.service.says().on_event.take();
    let (Some(on_event), Stage::Running) = (on_event, bench.desk.stage()) else {
        return;
    };
    let job = bench.service.says().job.take().unwrap();
    let mut outcome = outcome(&job.inputs[0].path, &["result.pdf"]);
    outcome.inputs = job.inputs.into_iter().map(|input| input.path).collect();
    if random.below(3) == 0 {
        outcome.outputs.clear();
        outcome.error = Some(PdfError::new(ErrorCode::DamagedPdf, ""));
    }
    on_event(JobEvent::File(outcome));
    let cancelled = random.below(4) == 0;
    on_event(JobEvent::Finished { cancelled });
}

#[test]
fn nothing_done_in_any_order_breaks_the_desk() {
    let runs = std::env::var("PDFAPP_STRESS").ok();
    let runs = runs.and_then(|runs| runs.parse().ok()).unwrap_or(150);
    for seed in 1..=runs {
        let mut random = Random(seed * 0x9E37_79B9);
        let mut bench = bench();
        let mut done = Vec::new();
        for _ in 0..60 {
            done.push(act(&mut bench, &mut random));
            let mut checked = Ok(());
            if random.below(3) == 0 {
                bench.settle();
                checked = check_rest(&bench);
            } else {
                for _ in 0..random.below(4) {
                    bench.background.run_next();
                }
                bench.background.advance(Duration::from_millis(30));
                // An app comes only when it is woken.
                if bench.wakes.swap(0, Ordering::SeqCst) > 0 {
                    bench.desk.pump();
                }
            }
            let different: HashSet<_> = bench.desk.shown().iter().collect();
            assert_eq!(different.len(), bench.desk.shown().len());
            if let Err(wrong) = checked.and_then(|()| check_job(&bench)) {
                panic!("{wrong}, with seed {seed}:\n{}", done.join("\n"));
            }
            if random.below(2) == 0 {
                end_job(&mut bench, &mut random);
            }
        }
    }
}
