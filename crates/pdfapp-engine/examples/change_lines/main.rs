//! Changes lines of the pages of some files, each in every way, and looks with PDFium at what came of
//! it: the letters where they must be, whole, and nothing else changed.
//!
//! ```sh
//! PDFAPP_PDFIUM_DIR=vendor/pdfium cargo run --release -p pdfapp-engine --example change_lines -- corpus/*.pdf
//! ```
//!
//! Each file is opened by a process of its own, for some minutes at most. `KEEP=<folder>` keeps the
//! files that are not right, or with `KEEP_ALL=1` all, `ONLY=<kind>` tries one kind of change. `POPPLER=1` asks Poppler too.
//! `FAULTS=1` spoils what is right, to see that the measure notices.

mod faults;
mod judge;
mod poppler;
mod read;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant};
use std::{env, fs, io, thread};

use pdfapp_core::{InputFile, Secret};
use pdfapp_engine::content::ContentReader;
use pdfapp_engine::content::pieces::{Original, Pieces};
use pdfapp_engine::{edits, open, save};
use pdfapp_page::{Change, Color, EditList, Fonts, LineChange, Piece, Point, To};
use pdfium_render::prelude::Pdfium;

use self::judge::{Shown, Trial, Wrong, shown};

const LIMIT: Duration = Duration::from_secs(400);
const MOST_PAGES: u32 = 2;
const MOST_LINES: usize = 6;
const MOVE: Point = Point { x: 15.0, y: 11.0 };
const NEW: Color = Color(214, 20, 140);

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None => {
            eprintln!("Usage: change_lines <file>...");
            return ExitCode::from(2);
        }
        Some("--one") => {
            if let Err(why) = one(Path::new(&args[1])) {
                println!("- refused\t{why}");
            }
        }
        Some(_) => all(&args),
    }
    ExitCode::SUCCESS
}

fn all(files: &[String]) {
    let mut sums: BTreeMap<String, u64> = BTreeMap::new();
    let mut times: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    let files = std::sync::Mutex::new(files.iter());
    let said = std::sync::Mutex::new(Vec::new());
    thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                loop {
                    let Some(file) = files.lock().unwrap().next() else {
                        return;
                    };
                    let output = in_its_process(file);
                    said.lock().unwrap().push((file.clone(), output));
                }
            });
        }
    });
    let mut said = said.into_inner().unwrap();
    said.sort();
    for (file, output) in said {
        let name = Path::new(&file)
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let Some(output) = output else {
            println!("{name}: CRASHED, or did not end");
            continue;
        };
        for line in output.lines() {
            let time = line.strip_prefix("~ ").and_then(|it| it.split_once(' '));
            if let Some(what) = line.strip_prefix("+ ") {
                *sums.entry(what.to_owned()).or_default() += 1;
            } else if let Some((ms, what)) = time {
                let ms = ms.parse().unwrap_or(f64::NAN);
                times.entry(what.to_owned()).or_default().push(ms);
            } else {
                println!("{name}: {line}");
            }
        }
    }
    println!();
    for (what, count) in sums {
        println!("{count:>6} {what}");
    }
    for (what, mut times) in times {
        times.sort_by(f64::total_cmp);
        let part = |part: f64| times[((times.len() - 1) as f64 * part) as usize];
        let (median, most, worst) = (part(0.5), part(0.95), part(1.0));
        println!("{what}: median {median:.2} ms, 95 % {most:.2} ms, worst {worst:.2} ms");
    }
}

/// Says how long something took, to the process that sums.
fn took(what: &str, start: Instant) {
    println!("~ {} {what}", start.elapsed().as_secs_f64() * 1000.0);
}

fn in_its_process(file: &str) -> Option<String> {
    let program = env::current_exe().ok()?;
    let mut child = Command::new(program);
    let mut child = child
        .args(["--one", file])
        .stdout(Stdio::piped())
        .spawn()
        .ok()?;
    let mut output = child.stdout.take()?;
    let reader = thread::spawn(move || io::read_to_string(&mut output).unwrap_or_default());
    let start = Instant::now();
    let ended = loop {
        if let Ok(Some(status)) = child.try_wait() {
            break status.success();
        }
        if start.elapsed() > LIMIT {
            let _ = child.kill();
            let _ = child.wait();
            break false;
        }
        thread::sleep(Duration::from_millis(20));
    };
    let output = reader.join().ok()?;
    ended.then_some(output)
}

fn password(file: &Path) -> Option<Secret> {
    let list = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../xtask/corpus.json");
    let list: serde_json::Value = serde_json::from_slice(&fs::read(list).ok()?).ok()?;
    let name = file.file_name()?.to_str()?;
    let entry = list
        .as_array()?
        .iter()
        .find(|entry| entry["name"] == name)?;
    Some(Secret::new(entry["password"].as_str()?))
}

/// One of the longer words is another, or there is one more.
fn other_texts(text: &str) -> Vec<(&'static str, String)> {
    let words: Vec<&str> = text.split(' ').collect();
    let Some(place) = words
        .iter()
        .position(|word| word.chars().count() >= 3 && word.chars().all(char::is_alphabetic))
    else {
        return Vec::new();
    };
    let with = |new: &str| {
        let mut words = words.clone();
        words[place] = new;
        words.join(" ")
    };
    let turned: String = words[place].chars().rev().collect();
    let mut shorter = words.clone();
    shorter.remove(place);
    // One sign for another, the most frequent correction.
    let signs: Vec<char> = text.chars().collect();
    let digit = signs.iter().rposition(char::is_ascii_digit);
    let sign = digit.or_else(|| signs.iter().rposition(char::is_ascii_lowercase));
    let corrected = sign.map(|at| {
        let mut signs = signs.clone();
        signs[at] = match signs[at].to_digit(10) {
            Some(digit) => char::from_digit((digit + 3) % 10, 10).unwrap_or('0'),
            None if signs[at] == 'e' => 'a',
            None => 'e',
        };
        signs.into_iter().collect::<String>()
    });
    let mut texts = vec![
        ("retype, letters turned", with(&turned)),
        (
            "retype, one word longer",
            with(&format!("{0} {0}", words[place])),
        ),
        ("retype, other letters", with("Zürich € ñ")),
    ];
    let shorter = shorter.join(" ");
    if !shorter.trim().is_empty() {
        texts.push(("retype, one word shorter", shorter));
    }
    texts.extend(corrected.map(|text| ("retype, one sign", text)));
    texts.retain(|(_, new)| new != text);
    texts
}

fn one(file: &Path) -> Result<(), String> {
    let input = InputFile {
        password: password(file),
        ..InputFile::new(file)
    };
    let folder = env::var("PDFAPP_PDFIUM_DIR").unwrap_or_else(|_| "vendor/pdfium".into());
    let library = Pdfium::bind_to_library(Pdfium::pdfium_platform_library_name_at_path(&folder));
    let library = Pdfium::new(library.map_err(|error| error.to_string())?);
    let refused =
        |error: pdfapp_core::PdfError| format!("{} {}", error.code.as_str(), error.detail);
    let pdf = open::pdf(&input).map_err(refused)?;
    let count = pdf.get_num_pages().unwrap_or(0);
    let mut reader = ContentReader::new(&pdf).map_err(refused)?;
    for index in 0..count.min(MOST_PAGES) {
        let start = Instant::now();
        let Ok(content) = reader.page(index) else {
            continue;
        };
        let found = Pieces::of(&content);
        took("a page read, with its pieces", start);
        let lines: Vec<&Piece> = found
            .seen
            .pieces
            .iter()
            .filter(|piece| piece.line().is_some())
            .collect();
        let Some(before) = shown(&library, &input, index, content.to_view) else {
            continue;
        };
        // Spread over the page, and always the same.
        let step = (lines.len() / MOST_LINES).max(1);
        for piece in lines.iter().skip(step / 2).step_by(step).take(MOST_LINES) {
            println!("+ lines");
            let Original::Line(line) = &found.originals[piece.id.index as usize] else {
                continue;
            };
            let letters = line
                .letters
                .iter()
                .map(|one| &content.letters[one.letter as usize]);
            let starts = letters.map(|one| content.to_view.apply(one.start));
            let trial = Trial {
                library: &library,
                input: &input,
                piece,
                content: &content,
                line,
                before: &before,
                starts: starts.collect(),
                to_view: content.to_view,
            };
            trial.all_changes();
        }
    }
    Ok(())
}

impl Trial<'_> {
    fn all_changes(&self) {
        let line = self.piece.line().expect("only lines are tried");
        let change = LineChange::default;
        let mut changes = vec![
            ("delete", To::Gone),
            (
                "move",
                To::Line(LineChange {
                    moved: MOVE,
                    ..change()
                }),
            ),
            (
                "color",
                To::Line(LineChange {
                    color: Some(NEW),
                    ..change()
                }),
            ),
            (
                "size 80 %",
                To::Line(LineChange {
                    scale: 0.8,
                    ..change()
                }),
            ),
            (
                "size 125 %",
                To::Line(LineChange {
                    scale: 1.25,
                    ..change()
                }),
            ),
        ];
        for (kind, text) in other_texts(&line.text) {
            changes.push((
                kind,
                To::Line(LineChange {
                    text: Some(text),
                    ..change()
                }),
            ));
        }
        let only = env::var("ONLY").ok();
        // What the page looks like without it: what differs from this is the line.
        let Ok(without) = self.changed(&To::Gone) else {
            println!("+ delete: not possible");
            return;
        };
        let password = self.input.password.as_ref();
        let ask = |file: &Path| poppler::page(file, password, self.piece.id.page.0);
        let others = env::var_os("POPPLER").and_then(|_| {
            let others = [ask(&self.input.path)?, ask(&without.1)?];
            println!("+ lines with Poppler");
            Some(others)
        });
        for (kind, to) in changes {
            if only
                .as_ref()
                .is_some_and(|only| !kind.contains(only.as_str()))
            {
                continue;
            }
            if !self.piece.accepts(&to) {
                println!("+ {kind}: not offered");
                continue;
            }
            let judged = match self.changed(&to) {
                Err(why) => Err(("not written", why)),
                Ok((after, path)) => self.judged(&to, &after, &path, &without.0, others.as_ref()),
            };
            if let Err(why) = &judged {
                println!("- {kind}: {} {}, {}", self.name(), why.0, why.1);
            }
            println!(
                "+ {kind}: {}",
                judged.as_ref().err().map_or("right", |why| why.0)
            );
            let keeps = judged.is_err() || env::var_os("KEEP_ALL").is_some();
            if let Some(folder) = env::var_os("KEEP").filter(|_| keeps) {
                let kind = kind.replace([' ', ',', '%'], "");
                let name = format!("{}-{kind}.pdf", self.name());
                let letters = self
                    .line
                    .all_letters()
                    .map(|one| &self.content.letters[one as usize]);
                let codes: u32 = letters.map(|one| u32::from(one.code.length)).sum();
                println!("- kept: {name}, a line of {codes} bytes");
                let _ = fs::copy(changed_file(), PathBuf::from(folder).join(name));
            }
        }
    }

    /// By PDFium, by qpdf, and by Poppler if it is asked too.
    fn judged(
        &self,
        to: &To,
        shown: &Shown,
        path: &Path,
        without: &Shown,
        others: Option<&[poppler::Page; 2]>,
    ) -> Result<(), Wrong> {
        let areas = self.wrong(to, shown, without)?;
        if env::var_os("FAULTS").is_some() {
            for (name, page) in faults::of(self, to, [shown, without], &areas) {
                let is_noticed = self.wrong(to, &page, without).is_err();
                let said = if is_noticed { "noticed" } else { "NOT NOTICED" };
                println!("+ fault, {name}: {said}");
                if !is_noticed {
                    println!("- fault, {name}: {}", self.name());
                }
            }
        }
        let told = pdfapp_engine::changes::foresee(
            &open::pdf(self.input).map_err(|_| ("not opened", String::new()))?,
            self.piece.id.page.0,
            &[Change::new(self.piece, to.clone())],
        );
        let told = told.map_err(|error| ("not foreseen", error.detail))?;
        let told: Vec<_> = told.into_iter().map(|one| one.what).collect();
        if matches!(to, To::Line(_)) {
            for said in self.foreseen(to, &told, shown, without) {
                println!("+ {said}");
                if said.ends_with("NOT TOLD") {
                    println!("- {said}: {} {to:?}", self.name());
                }
            }
        }
        if is_sound(self.input) && !is_sound(&self.input_at(path)) {
            return Err(("qpdf finds faults in the file", String::new()));
        }
        let is_mixed = matches!(to, To::Line(_)) && self.is_mixed(shown);
        if matches!(to, To::Line(_)) {
            if self.have_ink(shown, without).is_none() {
                println!("+ not judged: the ink of each letter");
            }
            let line = &self.piece.line().expect("only lines are tried").text;
            let read = read::compare(&self.before.text, &shown.text, line, to);
            if is_mixed || read == read::Reading::Unknown {
                println!("+ not judged: the order in which PDFium reads");
            }
        }
        let (old, new) = (self.boxes(self.before), self.boxes(shown));
        if let Some([before, without]) = others {
            let page = self.piece.id.page.0;
            let after = poppler::page(path, self.input.password.as_ref(), page);
            let after = after.ok_or(("Poppler: nothing", String::new()))?;
            let text = &self.piece.line().expect("only lines are tried").text;
            poppler::wrong(
                to,
                text,
                [before, without, &after],
                &areas,
                is_mixed,
                [&old, &new],
            )?;
        }
        Ok(())
    }

    fn input_at(&self, path: &Path) -> InputFile {
        InputFile {
            path: path.to_owned(),
            password: self.input.password.clone(),
        }
    }

    fn name(&self) -> String {
        let file = self
            .input
            .path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy();
        format!(
            "{file}-{}-{}",
            self.piece.id.page.0 + 1,
            self.piece.id.index
        )
    }

    /// The page after a change, and the file.
    fn changed(&self, to: &To) -> Result<(Shown, PathBuf), String> {
        let path = changed_file();
        let refused =
            |error: pdfapp_core::PdfError| format!("{} {}", error.code.as_str(), error.detail);
        let pdf = open::pdf(self.input).map_err(refused)?;
        let list =
            EditList::new(Vec::new()).with_changes(vec![Change::new(self.piece, to.clone())]);
        let start = Instant::now();
        edits::write(&pdf, &list, &Fonts::new(), &BTreeMap::new(), &mut |_, _| {})
            .map_err(refused)?;
        took("a line changed, with its page read again", start);
        save::save(&pdf, &path).map_err(refused)?;
        let input = self.input_at(&path);
        let page = self.piece.id.page.0;
        let start = Instant::now();
        let after = shown(self.library, &input, page, self.to_view);
        took(
            "the file opened by PDFium, its page drawn and its letters read",
            start,
        );
        Ok((after.ok_or("PDFium does not open it")?, path))
    }
}

fn changed_file() -> PathBuf {
    env::temp_dir().join(format!("change-lines-{}.pdf", std::process::id()))
}

/// Whether qpdf finds nothing wrong in a file.
fn is_sound(input: &InputFile) -> bool {
    open::pdf(input).is_ok_and(|pdf| pdf.check_pdf().is_ok() && !pdf.more_warnings())
}
