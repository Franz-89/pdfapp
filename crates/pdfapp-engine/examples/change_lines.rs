//! Changes lines of the pages of some files, each in every way, and looks with PDFium at what came of
//! it: the letters where they must be, whole, and nothing else changed.
//!
//! ```sh
//! PDFAPP_PDFIUM_DIR=vendor/pdfium cargo run --release -p pdfapp-engine --example change_lines -- corpus/*.pdf
//! ```
//!
//! Each file is opened by a process of its own, for some minutes at most. `KEEP=<folder>` keeps the
//! files that are not right, `ONLY=<kind>` tries one kind of change.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant};
use std::{env, fs, io, thread};

use pdfapp_core::{InputFile, Secret};
use pdfapp_engine::changes::letters;
use pdfapp_engine::content::lines::Line;
use pdfapp_engine::content::pieces::{Original, Pieces};
use pdfapp_engine::content::{ContentReader, PageContent};
use pdfapp_engine::{edits, open, save};
use pdfapp_page::{Change, Color, EditList, Fonts, LineChange, Matrix, Piece, Point, To};
use pdfium_render::prelude::{PdfDocument, PdfRenderConfig, Pdfium};

const LIMIT: Duration = Duration::from_secs(400);
const MOST_PAGES: u32 = 2;
const MOST_LINES: usize = 6;
/// Pixels in a point.
const SCALE: f64 = 2.0;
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
            match line.strip_prefix("+ ") {
                Some(what) => *sums.entry(what.to_owned()).or_default() += 1,
                None => println!("{name}: {line}"),
            }
        }
    }
    println!();
    for (what, count) in sums {
        println!("{count:>6} {what}");
    }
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

/// A page as PDFium shows it.
struct Shown {
    width: usize,
    height: usize,
    pixels: Vec<u8>,
    letters: Vec<Letter>,
}

struct Letter {
    c: char,
    /// On the page as it is seen, in points.
    at: Point,
    color: Color,
}

fn shown(
    library: &Pdfium,
    input: &InputFile,
    page: u32,
    to_view: pdfapp_page::Matrix,
) -> Option<Shown> {
    let document: PdfDocument = open::pdfium(library, input).ok()?;
    let page = document.pages().get(page as _).ok()?;
    let width = (f64::from(page.width().value) * SCALE).round() as i32;
    let config = PdfRenderConfig::new()
        .set_target_width(width.clamp(1, 4000))
        .render_form_data(false);
    let bitmap = page.render_with_config(&config).ok()?;
    let text = page.text().ok()?;
    let chars = text.chars();
    let letters = chars
        .iter()
        .filter(|one| !one.is_generated().unwrap_or(true));
    let letters = letters.filter_map(|one| {
        let (x, y) = one.origin().ok()?;
        let color = one.fill_color().ok()?;
        Some(Letter {
            // PDFium's mark for a hyphen, when it takes it for the end of a line.
            c: one
                .unicode_char()
                .map_or('\u{fffd}', |c| if c == '\u{2}' { '-' } else { c }),
            at: to_view.apply(Point::new(x.value.into(), y.value.into())),
            color: Color(color.red(), color.green(), color.blue()),
        })
    });
    Some(Shown {
        width: bitmap.width() as usize,
        height: bitmap.height() as usize,
        letters: letters.collect(),
        pixels: bitmap.as_rgba_bytes(),
    })
}

/// Boxes in pixels: left, top, right, bottom.
type Area = [f64; 4];

fn around(corners: &[Point], room: f64) -> Area {
    let side = |f: fn(f64, f64) -> f64, of: fn(&Point) -> f64| {
        corners.iter().map(of).reduce(f).unwrap_or(0.0) * SCALE
    };
    [
        side(f64::min, |p| p.x) - room,
        side(f64::min, |p| p.y) - room,
        side(f64::max, |p| p.x) + room,
        side(f64::max, |p| p.y) + room,
    ]
}

impl Shown {
    /// The pixels that are not as in another picture, by their number.
    fn changes<'a>(&'a self, other: &'a Shown) -> impl Iterator<Item = usize> + 'a {
        let pairs = self
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .zip(other.pixels.as_chunks::<4>().0);
        let changed = pairs
            .enumerate()
            .filter(|(_, (a, b))| a.iter().zip(b.iter()).any(|(a, b)| a.abs_diff(*b) > 8));
        changed.map(|(index, _)| index)
    }

    fn is_in(&self, area: &Area, pixel: usize) -> bool {
        let (x, y) = (pixel % self.width, pixel / self.width);
        let (x, y) = (x as f64 + 0.5, y as f64 + 0.5);
        (area[0]..=area[2]).contains(&x) && (area[1]..=area[3]).contains(&y)
    }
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
        let Ok(content) = reader.page(index) else {
            continue;
        };
        let found = Pieces::of(&content);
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

struct Trial<'a> {
    library: &'a Pdfium,
    input: &'a InputFile,
    piece: &'a Piece,
    content: &'a PageContent,
    line: &'a Line,
    before: &'a Shown,
    /// Of the letters of the line, on the page as it is seen.
    starts: Vec<Point>,
    to_view: pdfapp_page::Matrix,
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
            match self.changed(&to) {
                Err(why) => println!("- {kind}: {} not written: {why}", self.name()),
                Ok((after, path)) => match self.wrong(&to, &after, &without.0) {
                    None => println!("+ {kind}: right"),
                    Some(why) => {
                        println!("+ {kind}: {}", why.0);
                        println!("- {kind}: {} {}, {}", self.name(), why.0, why.1);
                        if let Some(folder) = env::var_os("KEEP") {
                            let name = format!(
                                "{}-{}.pdf",
                                self.name(),
                                kind.replace([' ', ',', '%'], "")
                            );
                            let _ = fs::copy(&path, PathBuf::from(folder).join(name));
                        }
                    }
                },
            }
        }
    }

    /// Letters that PDFium gives in another way.
    fn is_ligature(&self, c: char) -> bool {
        !self.before.letters.iter().any(|one| one.c == c) && !"Zürich€ñ".contains(c)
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
        let path = env::temp_dir().join(format!("change-lines-{}.pdf", std::process::id()));
        let refused =
            |error: pdfapp_core::PdfError| format!("{} {}", error.code.as_str(), error.detail);
        let pdf = open::pdf(self.input).map_err(refused)?;
        let list =
            EditList::new(Vec::new()).with_changes(vec![Change::new(self.piece, to.clone())]);
        edits::write(&pdf, &list, &Fonts::new(), &BTreeMap::new(), &mut |_, _| {})
            .map_err(refused)?;
        save::save(&pdf, &path).map_err(refused)?;
        let input = InputFile {
            path: path.clone(),
            password: self.input.password.clone(),
        };
        let page = self.piece.id.page.0;
        let after =
            shown(self.library, &input, page, self.to_view).ok_or("PDFium does not open it")?;
        Ok((after, path))
    }

    /// What is wrong with a page after a change, and some numbers.
    fn wrong(&self, to: &To, after: &Shown, without: &Shown) -> Option<(&'static str, String)> {
        if (after.width, after.height) != (self.before.width, self.before.height) {
            return Some(("another size of the page", String::new()));
        }
        let old = around(&self.piece.quad.0, 6.0);
        // Where the line was in ink, which can go out of its box.
        let ink: HashSet<usize> = self.before.changes(without).collect();
        let stray = |areas: &[Area]| {
            let changes = after.changes(self.before);
            let outside = changes.filter(|&at| !areas.iter().any(|area| after.is_in(area, at)));
            outside.filter(|at| !ink.contains(at)).count()
        };
        let line = self.piece.line()?;
        let far = |a: Point, b: Point| (a - b).length();
        // PDFium cuts the widths of some fonts, and what is after them drifts.
        let is_of_line = |letter: &&Letter| {
            self.starts
                .iter()
                .any(|&start| far(start, letter.at) < 0.45)
        };
        let find = |c: char, at: Point, most: f64| {
            let mut all = after.letters.iter();
            all.find(|one| one.c == c && far(one.at, at) < most)
        };
        // The other letters are where they were, but for the widths that PDFium cuts.
        let others = self.before.letters.iter().filter(|one| !is_of_line(one));
        // It leaves out a space, or a copy, that is under another letter.
        let others = others.filter(|one| !one.c.is_whitespace());
        let mut lost = others
            .clone()
            .filter(|one| find(one.c, one.at, 0.5).is_none());
        if let Some(first) = lost.next() {
            let (more, at) = (lost.count(), first.at);
            let what = format!("{:?} at {:.1} {:.1} and {more} more", first.c, at.x, at.y);
            return Some(("other letters are lost", what));
        }
        let drifted = others
            .filter(|one| find(one.c, one.at, 0.06).is_none())
            .count();
        let change = match to {
            To::Gone => {
                let here = |all: &Shown| all.letters.iter().filter(is_of_line).count();
                let gone = self.before.letters.iter().filter(is_of_line);
                let left = gone
                    .filter(|one| find(one.c, one.at, 0.1).is_some())
                    .count();
                return if left > 0 {
                    // Another line can be in the same place.
                    Some((
                        "letters are left",
                        format!("{left} of {}", here(self.before)),
                    ))
                } else {
                    let stray = stray(&[old]);
                    (stray > 0).then(|| {
                        (
                            "pixels change elsewhere",
                            format!("{stray}, drifted {drifted}"),
                        )
                    })
                };
            }
            To::Line(change) => change,
            To::Picture(_) => return None,
        };
        let spot = self.piece.spot(Some(to), None)?;
        let mut new = vec![around(&spot.quad.0, 6.0 * change.scale)];
        // Its ink can go out of its box, there as here.
        let at = |&pixel: &usize| {
            let (x, y) = (pixel % self.before.width, pixel / self.before.width);
            Point::new(x as f64 / SCALE, y as f64 / SCALE)
        };
        let to_page = self.piece.to_page(to)?;
        let inked: Vec<Point> = ink.iter().map(at).map(|p| to_page.apply(p)).collect();
        if !inked.is_empty() {
            new.push(around(&inked, 4.0));
        }
        if let Some(text) = &change.text {
            let letters = letters::of(self.content, self.line, false).ok()?.letters;
            let written = letters.rewrite(text, &Fonts::new());
            let turn = Matrix::rotation(line.angle);
            let placed = written.letters.iter().filter(|one| !one.text.is_empty());
            let mut missing = Vec::new();
            for one in placed.clone() {
                let at = line.start + turn.apply(one.at);
                let c = text[one.text.clone()].chars().next().unwrap_or(' ');
                let is_there = c.is_whitespace() || find(c, at, 0.5).is_some();
                if !is_there && !self.is_ligature(c) {
                    missing.push(c);
                }
            }
            if !missing.is_empty() {
                let count = placed.count();
                let what = format!("{} of {count}, {:?}", missing.len(), missing[0]);
                return Some(("letters are missing", what));
            }
            let end = line.start + turn.apply(Point::new(written.width, 0.0));
            let across = turn.apply(Point::new(0.0, line.size));
            let corners = [
                line.start - across,
                line.start + across,
                end - across,
                end + across,
            ];
            new = vec![around(&corners, 6.0)];
        } else {
            let letters = self.before.letters.iter().filter(is_of_line);
            let letters = letters.filter(|one| !one.c.is_whitespace());
            let most = 0.5 * change.scale.max(1.0);
            let missing = letters
                .clone()
                .filter(|one| find(one.c, to_page.apply(one.at), most).is_none());
            let missing: Vec<&Letter> = missing.collect();
            let all = letters.clone().count();
            if let Some(first) = missing.first() {
                let at = to_page.apply(first.at);
                let same = after.letters.iter().filter(|one| one.c == first.c);
                let away = same
                    .map(|one| far(one.at, at))
                    .fold(f64::INFINITY, f64::min);
                let count = missing.len();
                let what = format!("{count} of {all}, {:?} is {away:.2} away", first.c);
                return Some(("letters out of place", what));
            }
            if let Some(color) = change.color {
                let near = |a: u8, b: u8| a.abs_diff(b) <= 1;
                let other = letters.filter(|one| {
                    let found = find(one.c, one.at, 0.5).map(|one| one.color);
                    !found.is_some_and(|c| {
                        near(c.0, color.0) && near(c.1, color.1) && near(c.2, color.2)
                    })
                });
                let other = other.count();
                if other > 0 {
                    return Some(("another color", format!("{other} of {all}")));
                }
            }
        }
        new.push(old);
        let stray = stray(&new);
        if stray > 0 {
            return Some((
                "pixels change elsewhere",
                format!("{stray}, drifted {drifted}"),
            ));
        }
        // As much ink as before, or something hides it.
        let inked = after.changes(without).count() as f64;
        let expected = ink.len() as f64 * change.scale * change.scale;
        let is_off = |area: &Area| {
            area[0] < 0.0
                || area[1] < 0.0
                || area[2] > after.width as f64
                || area[3] > after.height as f64
        };
        if change.text.is_none() && inked < 0.85 * expected - 20.0 {
            let what = if new.iter().any(is_off) {
                "less ink, near the edge"
            } else {
                "less ink"
            };
            return Some((what, format!("{inked} of {expected:.0}")));
        }
        None
    }
}
