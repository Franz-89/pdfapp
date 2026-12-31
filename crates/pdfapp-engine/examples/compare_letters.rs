//! Compares the letters that `content` finds on the pages of some files with those of PDFium, and
//! measures how long finding them takes.
//!
//! ```sh
//! PDFAPP_PDFIUM_DIR=vendor/pdfium cargo run --release -p pdfapp-engine --example compare_letters -- corpus/*.pdf
//! ```
//!
//! The files are strangers': each is opened by a process of its own, for no more than a minute.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::process::{Child, Command, ExitCode, Stdio};
use std::time::{Duration, Instant};
use std::{env, fs, io, thread};

use pdfapp_core::{InputFile, Secret};
use pdfapp_engine::content::budget::Budget;
use pdfapp_engine::content::font::Kind;
use pdfapp_engine::content::{ContentReader, PageContent, Stream};
use pdfapp_engine::open;
use pdfapp_page::{Quad, Rect};
use pdfium_render::prelude::{
    PdfDocument, PdfPageObjectCommon, PdfPageObjectType, PdfPageObjectsCommon, Pdfium,
};

const LIMIT: Duration = Duration::from_secs(60);

/// PDFium cuts the widths of the letters to thousandths, and what is after them on the line drifts.
const IN_PLACE: f64 = 0.5;

/// Pages of each document, or a long one would count more than all the others.
const MOST_PAGES: usize = 40;

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None => {
            eprintln!("Usage: compare_letters <file>...");
            ExitCode::from(2)
        }
        Some("--one") => match compare(Path::new(&args[1])) {
            Ok(()) => ExitCode::SUCCESS,
            Err(why) => {
                println!("refused\t{why}");
                ExitCode::SUCCESS
            }
        },
        Some(_) => {
            all(&args);
            ExitCode::SUCCESS
        }
    }
}

/// Each file in its process, and the sums.
fn all(files: &[String]) {
    let mut sums: BTreeMap<String, u64> = BTreeMap::new();
    let mut times = Vec::new();
    for file in files {
        let name = Path::new(file).file_name().unwrap_or_default();
        let name = name.to_string_lossy();
        let Some(output) = in_its_process(file) else {
            println!("{name}: CRASHED, or did not end");
            continue;
        };
        let mut said = Vec::new();
        for line in output.lines() {
            let Some((key, value)) = line.split_once('\t') else {
                continue;
            };
            match value.parse::<u64>() {
                Ok(time) if key == "microseconds" => times.push((time, name.to_string())),
                Ok(count) => {
                    *sums.entry(key.to_owned()).or_default() += count;
                    said.push(format!("{key} {count}"));
                }
                Err(_) => said.push(format!("{key} {value}")),
            }
        }
        println!("{name}: {}", said.join(", "));
    }
    println!();
    for (key, sum) in sums {
        println!("{sum:>8} {key}");
    }
    times.sort_unstable();
    if let Some((worst, name)) = times.last() {
        let at = |part: usize| times[(times.len() - 1) * part / 100].0 as f64 / 1000.0;
        println!(
            "{} pages: median {:.2} ms, 95% {:.2} ms, worst {:.2} ms in {name}",
            times.len(),
            at(50),
            at(95),
            *worst as f64 / 1000.0,
        );
    }
}

fn in_its_process(file: &str) -> Option<String> {
    let program = env::current_exe().ok()?;
    let mut child = Command::new(program)
        .args(["--one", file])
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .ok()?;
    let mut output = child.stdout.take()?;
    let reader = thread::spawn(move || io::read_to_string(&mut output).unwrap_or_default());
    let ended = ends_well(&mut child);
    let output = reader.join().ok()?;
    ended.then_some(output)
}

fn ends_well(child: &mut Child) -> bool {
    let start = Instant::now();
    while start.elapsed() < LIMIT {
        if let Ok(Some(status)) = child.try_wait() {
            return status.success();
        }
        thread::sleep(Duration::from_millis(2));
    }
    let _ = child.kill();
    let _ = child.wait();
    false
}

/// The public passwords of the files of `cargo xtask corpus`.
fn password(file: &Path) -> Option<Secret> {
    let list = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../xtask/corpus.json");
    let list: serde_json::Value = serde_json::from_slice(&fs::read(list).ok()?).ok()?;
    let name = file.file_name()?.to_str()?;
    let mut entries = list.as_array().or_else(|| list["files"].as_array())?.iter();
    let entry = entries.find(|entry| entry["name"] == name)?;
    Some(Secret::new(entry["password"].as_str()?))
}

/// A character of a letter and where it starts.
struct Seen {
    c: char,
    code: u32,
    x: f64,
    y: f64,
    /// Of our letters: why PDFium may not have it.
    kind: &'static str,
    is_matched: bool,
}

fn compare(file: &Path) -> Result<(), String> {
    let input = InputFile {
        password: password(file),
        ..InputFile::new(file)
    };
    let pdf = open::pdf(&input).map_err(|error| error.code.as_str().to_owned())?;
    let folder = env::var("PDFAPP_PDFIUM_DIR").unwrap_or_else(|_| "vendor/pdfium".into());
    let library = Pdfium::pdfium_platform_library_name_at_path(&folder);
    let library = Pdfium::bind_to_library(library).map_err(|error| error.to_string())?;
    let library = Pdfium::new(library);
    let document = open::pdfium(&library, &input).ok();

    let mut reader = ContentReader::new(&pdf).map_err(|error| error.code.as_str().to_owned())?;
    let count = pdf.get_num_pages().unwrap_or(0) as usize;
    for index in 0..count.min(MOST_PAGES) {
        let start = Instant::now();
        let page = reader.page(index as u32);
        let time = start.elapsed();
        println!("pages\t1");
        let Ok(page) = page else {
            println!("pages not read\t1");
            continue;
        };
        println!("microseconds\t{}", time.as_micros());
        if !page.is_complete {
            println!("pages not complete\t1");
        }
        let changed = page.streams.iter().filter(|stream| {
            let same = stream.operations.iter();
            let same = same.map(|&one| (one, &stream.bytes[one.range()]));
            stream.rewritten(same) != stream.bytes
        });
        println!("contents changed\t{}", changed.count());
        let broken = page.streams.iter().filter(|stream| !can_be_cut(stream));
        println!("contents broken by a change\t{}", broken.count());
        println!("images\t{}", page.images.len());
        let alone = page.images.iter().filter(|image| {
            let blocks = page.stream(image.at).blocks();
            blocks.around(image.at.operation).is_some()
        });
        println!("images alone in a block\t{}", alone.count());
        if let Some(document) = &document {
            compare_images(&page, document, index);
            compare_page(&page, document, index);
        }
    }
    Ok(())
}

/// Takes some operations away and puts others in, here and there: all the others must stay.
fn can_be_cut(stream: &Stream) -> bool {
    const NEW: [&[u8]; 5] = [b"q", b"(a)Tj", b"5 w % why", b"/A gs", b""];
    let operators = |stream: &Stream| -> Vec<Vec<u8>> {
        let all = stream.operations.iter();
        all.map(|&one| stream.operator(one).to_vec()).collect()
    };
    let mut expected = Vec::new();
    let mut changes = Vec::new();
    // Not random, but nothing on a page follows it.
    let mut next = 7usize;
    for &operation in &stream.operations {
        next = next.wrapping_mul(1_103_515_245).wrapping_add(12_345) % (1 << 31);
        let range = operation.range();
        let (choice, new) = ((next >> 8) % 8, NEW[(next >> 16) % NEW.len()]);
        if choice < 2 {
            expected.extend(operators(&Stream::new(
                None,
                vec![(None, new.to_vec())],
                &Budget::default(),
            )));
        }
        if choice != 1 {
            expected.push(stream.operator(operation).to_vec());
        }
        match choice {
            0 => changes.push((range.start..range.start, new)),
            1 => changes.push((range, new)),
            _ => {}
        }
    }
    let after = stream.spliced(0..stream.bytes.len(), changes);
    operators(&Stream::new(None, vec![(None, after)], &Budget::default())) == expected
}

/// The images that the page draws itself: those of forms are inside other objects for PDFium.
fn compare_images(page: &PageContent, document: &PdfDocument, index: usize) -> Option<()> {
    let of_page = page.images.iter().filter(|image| image.at.run == 0);
    let ours: Vec<Rect> = of_page
        .filter_map(|image| {
            let corners = Quad::from(Rect::new(0.0, 0.0, 1.0, 1.0)).0;
            Rect::around(corners.map(|corner| image.to_page.apply(corner)))
        })
        .collect();
    let their_page = document.pages().get(index as _).ok()?;
    let objects = their_page.objects().iter();
    let theirs = objects.filter(|one| one.object_type() == PdfPageObjectType::Image);
    let theirs: Vec<_> = theirs.filter_map(|one| one.bounds().ok()).collect();
    if ours.len() != theirs.len() {
        println!("pages with another number of images\t1");
        return None;
    }
    let same = ours.iter().zip(&theirs).filter(|(ours, theirs)| {
        let theirs = [theirs.left(), theirs.bottom(), theirs.right(), theirs.top()];
        let ours = [ours.left, ours.top, ours.right, ours.bottom];
        let mut sides = ours.iter().zip(theirs);
        sides.all(|(a, b)| (a - f64::from(b.value)).abs() < 0.1)
    });
    println!("images of the page itself\t{}", ours.len());
    println!(
        "  of them, where PDFium has them, in the same order\t{}",
        same.count()
    );
    Some(())
}

fn compare_page(page: &PageContent, document: &PdfDocument, index: usize) {
    let mut ours = ours(page);
    let Some(theirs) = theirs(document, index) else {
        println!("pages PDFium does not read\t1");
        return;
    };
    let cell = |x: f64, y: f64| (x.floor() as i64, y.floor() as i64);
    let mut cells: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (index, one) in ours.iter().enumerate() {
        cells.entry(cell(one.x, one.y)).or_default().push(index);
    }
    let mut counts: BTreeMap<String, u64> = BTreeMap::new();
    let mut count = |what: String| *counts.entry(what).or_default() += 1;
    for (c, x, y) in theirs {
        let (column, row) = cell(x, y);
        let near = (-1..=1).flat_map(|i| (-1..=1).map(move |j| (column + i, row + j)));
        let near = near.filter_map(|cell| cells.get(&cell)).flatten().copied();
        let distance = |index: usize| (ours[index].x - x).hypot(ours[index].y - y);
        let near = near.filter(|&i| !ours[i].is_matched && distance(i) <= IN_PLACE);
        let best = near.min_by(|&a, &b| {
            let key = |i: usize| (ours[i].c != c, distance(i));
            let (a, b) = (key(a), key(b));
            a.0.cmp(&b.0).then(a.1.total_cmp(&b.1))
        });
        let Some(best) = best else {
            count("only PDFium".into());
            show("only PDFium", c, None, (x, y), index);
            continue;
        };
        let away = distance(best);
        ours[best].is_matched = true;
        if ours[best].c == c {
            count("same place and character".into());
            if away > 0.05 {
                count("  of them, 0.05 to 0.5 points away".into());
            }
        } else if ours[best].code == u32::from(c) {
            count("same place, for PDFium the character is the code".into());
        } else if ours[best].c == char::REPLACEMENT_CHARACTER {
            count("same place, character only for PDFium".into());
            show("unknown to us", c, None, (x, y), index);
        } else {
            count("same place, other character".into());
            show("other", c, Some(ours[best].c), (x, y), index);
        }
    }
    for one in ours.iter().filter(|one| !one.is_matched) {
        count(format!("only ours: {}", one.kind));
        show(one.kind, one.c, None, (one.x, one.y), index);
    }
    for (what, count) in counts {
        println!("{what}\t{count}");
    }
}

/// The differences one by one, when asked.
fn show(what: &str, c: char, other: Option<char>, (x, y): (f64, f64), page: usize) {
    if env::var_os("SHOW_DIFFERENCES").is_some() {
        let other = other.map_or(String::new(), |c| format!(" ours U+{:04X}", u32::from(c)));
        let code = u32::from(c);
        eprintln!(
            "page {} {what}: U+{code:04X}{other} at {x:.2} {y:.2}",
            page + 1
        );
    }
}

fn ours(page: &PageContent) -> Vec<Seen> {
    let mut seen: Vec<Seen> = Vec::new();
    let mut before: HashMap<(char, i64, i64), ()> = HashMap::new();
    for letter in &page.letters {
        let show = page.show(letter);
        let font = page.font(show);
        let characters = letter.characters.as_deref().unwrap_or("\u{fffd}");
        for c in characters.chars().filter(|c| !is_blank(*c)) {
            let (x, y) = (letter.start.x, letter.start.y);
            let place = (c, (x / 2.0).round() as i64, (y / 2.0).round() as i64);
            let is_again = before.insert(place, ()).is_some();
            let kind = if show.is_hidden {
                "on a hidden layer"
            } else if !font.is_known {
                "without its font"
            } else if c == char::REPLACEMENT_CHARACTER {
                "character unknown"
            } else if show.size() == 0.0 || letter.width == 0.0 {
                "without a size"
            } else if is_again {
                "drawn twice"
            } else if font.kind == Kind::Drawn {
                "drawn by a content"
            } else {
                "other"
            };
            seen.push(Seen {
                c,
                code: letter.code.value,
                x,
                y,
                kind,
                is_matched: false,
            });
        }
    }
    seen
}

fn is_blank(c: char) -> bool {
    c.is_whitespace() || c.is_control() || c == '\u{ad}'
}

fn theirs(document: &PdfDocument, index: usize) -> Option<Vec<(char, f64, f64)>> {
    let page = document.pages().get(index as _).ok()?;
    let text = page.text().ok()?;
    let chars = text.chars();
    // Of a character that takes two units of UTF-16, which PDFium gives one after the other.
    let mut high = None;
    let seen = chars.iter().filter_map(|one| {
        if one.is_generated().unwrap_or(false) {
            return None;
        }
        // PDFium's mark for a hyphen at the end of a line.
        let c = match one.unicode_value() {
            2 => '-',
            unit @ 0xd800..0xdc00 => {
                high = Some(unit);
                return None;
            }
            unit @ 0xdc00..0xe000 => {
                char::from_u32(0x10000 + ((high.take()? - 0xd800) << 10) + (unit - 0xdc00))?
            }
            code => char::from_u32(code)?,
        };
        let (x, y) = one.origin().ok()?;
        (!is_blank(c)).then_some((c, x.value.into(), y.value.into()))
    });
    Some(seen.collect())
}
