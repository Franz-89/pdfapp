//! A window with the real engine and the real worker process: from the files to the results.
//!
//! The worker is another package: run the tests of the whole workspace to build it.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use pdfapp_core::{
    Engine, EngineConfig, InputFile, JobEvent, JobSpec, Lang, Notice, OptionValue, Options, Secret,
    TextLine, ToolId,
};
use pdfapp_desk::editor::{Command, Modifiers, Pointer, Screen, Tool};
use pdfapp_desk::{
    AdviceKind, Desk, DeskEvent, EngineService, FileId, FileState, Preferences, PreviewRequest,
    Service, Stage,
};
use pdfapp_page::{PageKey, Point, Quad, Rect};
use pdfapp_testkit::{Page, PdfBuilder, Permissions, RawPdf, check, encrypt, labels, rotations};
use tempfile::TempDir;

#[path = "../examples/existing.rs"]
mod existing;

/// `cargo` does not say where the worker is. It is beside some folder with this test.
fn worker() -> PathBuf {
    let name = format!("pdfapp-worker{}", std::env::consts::EXE_SUFFIX);
    std::env::current_exe()
        .unwrap()
        .ancestors()
        .map(|folder| folder.join(&name))
        .find(|path| path.is_file())
        .expect("the worker is not built: run cargo test --workspace")
}

/// For the tests that need pictures. Without PDFium the others pass, and these would only wait for
/// something that never comes: this says where it was looked for.
#[track_caller]
fn needs_pdfium() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("a.pdf");
    fs::write(&path, pdf("a", 1)).unwrap();
    let service = EngineService::with_worker(worker(), Lang::En);
    if let Err(error) = service.render(&InputFile::new(path), 0, 64) {
        panic!(
            "the worker cannot draw: {error:?}\nWhen the build folder is not in the repository, \
             set PDFAPP_PDFIUM_DIR to its vendor/pdfium"
        );
    }
}

/// Pages with the name of the file and their number.
fn pdf(name: &str, pages: u32) -> Vec<u8> {
    let add = |pdf: PdfBuilder, page| pdf.page(Page::new(format!("{name}{page}")));
    (1..=pages).fold(PdfBuilder::new(), add).build()
}

fn protected(name: &str, pages: u32, password: &str) -> Vec<u8> {
    encrypt(&pdf(name, pages), password, password, Permissions::All)
}

/// 60 by 40, all red.
fn png() -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, 60, 40);
    encoder.set_color(png::ColorType::Rgb);
    let mut writer = encoder.write_header().unwrap();
    let pixels: Vec<u8> = [220, 30, 30].repeat(60 * 40);
    writer.write_image_data(&pixels).unwrap();
    writer.finish().unwrap();
    bytes
}

struct Window {
    desk: Desk,
    woken: mpsc::Receiver<()>,
    events: Vec<DeskEvent>,
    folder: TempDir,
    originals: Vec<(PathBuf, Vec<u8>)>,
    _settings: TempDir,
}

impl Window {
    fn new() -> Window {
        let settings = tempfile::tempdir().unwrap();
        let service = EngineService::with_worker(worker(), Lang::En);
        let (wake, woken) = mpsc::channel();
        let desk = Desk::new(
            Arc::new(service),
            Preferences::load(settings.path().join("settings.json")),
            Lang::En,
            Arc::new(move || {
                let _ = wake.send(());
            }),
        );
        Window {
            desk,
            woken,
            events: Vec::new(),
            folder: tempfile::tempdir().unwrap(),
            originals: Vec::new(),
            _settings: settings,
        }
    }

    /// Does what an app does until something is so.
    #[track_caller]
    fn wait(&mut self, is_done: impl Fn(&Window) -> bool) {
        let limit = Instant::now() + Duration::from_secs(60);
        while !is_done(self) {
            let left = limit.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "it takes too long");
            // What was wanted may be so without anything new to take in.
            let _ = self.woken.recv_timeout(left.min(Duration::from_secs(1)));
            self.desk.pump();
            self.events.extend(self.desk.take_events());
        }
    }

    fn write(&mut self, name: &str, bytes: Vec<u8>) -> PathBuf {
        let path = self.folder.path().join(name);
        fs::write(&path, &bytes).unwrap();
        self.originals.push((path.clone(), bytes));
        path
    }

    /// Adds some files and waits until they are known.
    #[track_caller]
    fn open(&mut self, files: Vec<(&str, Vec<u8>)>) {
        let count = files.len();
        let paths = files
            .into_iter()
            .map(|(name, bytes)| self.write(name, bytes));
        let paths = paths.collect();
        self.desk.add(paths, None);
        self.wait(|window| window.states().len() == count && window.is_known());
    }

    fn states(&self) -> Vec<FileState> {
        let shown = self.desk.shown().iter();
        shown.map(|&id| self.desk.file(id).unwrap().state).collect()
    }

    fn is_known(&self) -> bool {
        !self.states().contains(&FileState::Checking)
    }

    #[track_caller]
    fn unlock(&mut self, file: FileId, password: &str) {
        self.desk.unlock(file, Secret::new(password));
        self.wait(|window| {
            let mut events = window.events.iter();
            events.any(|event| matches!(event, DeskEvent::PasswordTried { file: one, is_right: true } if *one == file))
        });
    }

    /// Starts and waits for the results. The originals must be as they were.
    #[track_caller]
    fn results(&mut self) -> Vec<PathBuf> {
        assert!(self.desk.can_run(), "{:?}", self.desk.what_is_missing());
        self.desk.start();
        self.wait(|window| window.desk.stage() == Stage::Results && window.is_known());
        let summary = self.desk.summary().unwrap();
        assert_eq!(summary.problems(), []);
        assert_eq!(self.states(), vec![FileState::Ready; self.states().len()]);
        for (path, bytes) in &self.originals {
            assert!(fs::read(path).unwrap() == *bytes, "{}", path.display());
        }
        summary.created().to_vec()
    }

    fn files(&self) -> BTreeSet<String> {
        let entries = fs::read_dir(self.folder.path()).unwrap();
        let name = |entry: fs::DirEntry| entry.file_name().into_string().unwrap();
        entries.map(|entry| name(entry.unwrap())).collect()
    }
}

fn name(path: &Path) -> &str {
    path.file_name().unwrap().to_str().unwrap()
}

#[test]
fn merging_puts_documents_images_and_protected_files_in_order() {
    needs_pdfium();
    let mut window = Window::new();
    window.open(vec![
        ("a.pdf", pdf("a", 3)),
        ("secret.pdf", protected("s", 2, "sesame")),
        ("drawing.png", png()),
    ]);
    window.desk.choose(ToolId::Merge);
    let [first, secret, image] = window.desk.shown()[..] else {
        panic!("three files");
    };
    let size = window.desk.file(image).unwrap().size.unwrap();
    assert_eq!(size.width / size.height, 1.5);
    let pictures = [first, image].map(|file| PreviewRequest {
        file,
        page: 0,
        pixels: 256,
    });
    window.desk.want_previews(&pictures);
    window.wait(|window| {
        pictures
            .iter()
            .all(|one| window.desk.preview(*one).is_some())
    });
    let picture = window.desk.preview(pictures[1]).unwrap();
    assert_eq!((picture.width, picture.height), (256, 171));

    window.unlock(secret, "sesame");
    window.wait(|window| !window.states().contains(&FileState::Locked));
    let advice = window.desk.advice();
    assert_eq!(advice[0].kind, AdviceKind::PasswordLost);
    window.desk.move_to(&[secret].into(), 0);
    let made = window.results();
    assert_eq!(made.len(), 1);
    assert_eq!(labels(&made[0], None), ["s1", "s2", "a1", "a2", "a3", ""]);
}

#[test]
fn splitting_makes_the_files_shown() {
    let mut window = Window::new();
    window.open(vec![("a.pdf", pdf("a", 10))]);
    window.desk.choose(ToolId::Split);
    window.desk.choose_pages(|pages| pages.toggle_cut(3));
    window.desk.choose_pages(|pages| pages.toggle_cut(7));
    let made = window.results();
    let counts: Vec<usize> = made.iter().map(|path| labels(path, None).len()).collect();
    assert_eq!(counts, [3, 4, 3]);
    assert_eq!(labels(&made[1], None), ["a4", "a5", "a6", "a7"]);

    // Every four pages, in the same document.
    window.desk.go_back();
    window.desk.set_option("mode", "every");
    window.desk.set_option("every", OptionValue::Int(4));
    let chooser = window.desk.page_chooser().unwrap();
    let shown: Vec<usize> = chooser
        .selection()
        .parts()
        .iter()
        .map(|p| p.clone().count())
        .collect();
    let made = window.results();
    let counts: Vec<usize> = made.iter().map(|path| labels(path, None).len()).collect();
    assert_eq!(counts, shown);
}

#[test]
fn organizing_writes_the_pages_of_the_grid() {
    let mut window = Window::new();
    window.open(vec![("a.pdf", pdf("a", 4))]);
    window.desk.choose(ToolId::Organize);
    let tiles = window.desk.page_tiles();
    let ids = |places: &[usize]| places.iter().map(|&at| tiles[at].id).collect();
    window.desk.edit_pages(|pages| pages.move_to(&ids(&[3]), 0));
    window.desk.edit_pages(|pages| pages.rotate(&ids(&[1]), 90));

    let added = [
        window.write("secret.pdf", protected("s", 2, "sesame")),
        window.write("photo.png", png()),
    ];
    window.desk.add(added.to_vec(), Some(1));
    window.wait(|window| window.desk.password_asked_for().is_some());
    window.unlock(window.desk.password_asked_for().unwrap(), "sesame");
    window.wait(|window| !window.desk.is_inserting());
    window.desk.edit_pages(|pages| pages.remove(&ids(&[2])));
    window.desk.undo();
    window.desk.redo();

    let made = window.results();
    assert_eq!(made.len(), 1);
    assert_eq!(name(&made[0]), "a-organized.pdf");
    // The protection is that of the first file.
    check(&made[0], None);
    assert_eq!(labels(&made[0], None), ["a4", "s1", "s2", "", "a1", "a2"]);
    assert_eq!(rotations(&made[0], None)[5], 90);
    let files = window.files();
    let expected = ["a-organized.pdf", "a.pdf", "photo.png", "secret.pdf"];
    assert_eq!(files, expected.map(str::to_owned).into());
}

#[test]
fn protecting_and_then_unlocking() {
    let mut window = Window::new();
    window.open(vec![("a.pdf", pdf("a", 2))]);
    window.desk.choose(ToolId::Protect);
    window.desk.type_option("new-password", "sesame");
    let made = window.results();
    assert_eq!(labels(&made[0], Some("sesame")), ["a1", "a2"]);

    // The result opens by itself, with the password just chosen, and so does the next job.
    window.desk.continue_with_results();
    window.desk.choose(ToolId::Unlock);
    let made = window.results();
    assert_eq!(labels(&made[0], None), ["a1", "a2"]);
    assert_eq!(window.files().len(), 3);
}

#[test]
fn a_file_replaced_meanwhile_is_not_used_unseen() {
    let mut window = Window::new();
    window.open(vec![("a.pdf", pdf("a", 4))]);
    window.desk.choose(ToolId::Organize);
    let last = window.desk.page_tiles()[3].id;
    window
        .desk
        .edit_pages(|pages| pages.move_to(&[last].into(), 0));
    window.originals.clear();
    fs::remove_file(window.folder.path().join("a.pdf")).unwrap();
    window.write("a.pdf", pdf("other", 4));
    window.desk.start();
    window.wait(|window| window.desk.stage() == Stage::Options && window.desk.can_run());
    assert_eq!(window.desk.notes()[0].kind, AdviceKind::NotStarted);
    assert_eq!(window.files().len(), 1);
    // With the same number of pages the changes stay, and are about what is there now.
    let made = window.results();
    let expected = ["other4", "other1", "other2", "other3"];
    assert_eq!(labels(&made[0], None), expected);
}

/// The document and what is wrong with it are read one after the other, and in the middle there
/// can be fewer pages.
#[test]
fn a_file_being_written_never_loses_pages_in_silence() {
    const PAGES: u32 = 60;
    let whole = pdf("a", PAGES);
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("a.pdf");
    fs::write(&path, &whole).unwrap();
    let engine = Engine::new(EngineConfig::new(worker())).unwrap();
    let is_over = AtomicBool::new(false);
    let count = |cut: usize| {
        let (sender, outcomes) = mpsc::channel();
        let spec = JobSpec {
            tool: ToolId::Rotate,
            inputs: vec![InputFile::new(path.clone())],
            options: Options::new(),
            dest: None,
        };
        let job = engine.submit(spec, move |event| {
            if let JobEvent::File(outcome) = event {
                let _ = sender.send(outcome);
            }
        });
        job.unwrap().wait();
        let outcome = outcomes.try_recv().unwrap();
        let Some(made) = outcome.outputs.first() else {
            let error = outcome.error.expect("a result or an error");
            return format!("{:?}", error.code);
        };
        let pages = labels(made, None).len();
        fs::remove_file(made).unwrap();
        let is_told = outcome.notices.contains(&Notice::OriginalDamaged);
        assert!(
            is_told || pages == PAGES as usize,
            "{pages} pages, cut at {cut}"
        );
        format!("{pages} pages, told {is_told}")
    };
    // At the end of the tables, and in the middle of the pages.
    for cut in [whole.len() * 2 / 3, whole.len() / 3] {
        is_over.store(false, Ordering::Relaxed);
        let counts = std::thread::scope(|scope| {
            scope.spawn(|| {
                let mut file = fs::OpenOptions::new().write(true).open(&path).unwrap();
                let start = Instant::now();
                // Some time passes between the two, as when a file is saved or copied.
                let pause = Duration::from_millis(2);
                while !is_over.load(Ordering::Relaxed) && start.elapsed().as_secs() < 60 {
                    file.set_len(cut as u64).unwrap();
                    std::thread::sleep(pause);
                    file.seek(SeekFrom::Start(cut as u64)).unwrap();
                    file.write_all(&whole[cut..]).unwrap();
                    std::thread::sleep(pause);
                }
            });
            let _over = Over(&is_over);
            let mut counts = BTreeMap::<String, u32>::new();
            for _ in 0..100 {
                *counts.entry(count(cut)).or_default() += 1;
            }
            counts
        });
        println!("cut at {cut} of {}: {counts:?}", whole.len());
    }
}

/// Also when the test fails: the other thread is waited for.
struct Over<'a>(&'a AtomicBool);

impl Drop for Over<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

#[test]
fn closing_in_the_middle_of_a_job_leaves_nothing_behind() {
    needs_pdfium();
    let mut window = Window::new();
    window.open(vec![("a.pdf", pdf("a", 1500))]);
    window.desk.choose(ToolId::PdfToImages);
    window.desk.start();
    window.wait(|window| window.desk.progress() > 0.0);
    assert!(window.desk.must_ask_to_close());
    window.desk.close();
    window.wait(|window| window.events.contains(&DeskEvent::CanClose));
    assert_eq!(window.desk.stage(), Stage::Options, "nothing was done");
    assert_eq!(window.files(), ["a.pdf".to_owned()].into());
}

/// Old Linux disks have such names. The Mac does not allow them.
#[cfg(target_os = "linux")]
#[test]
fn a_file_whose_name_is_not_unicode_is_like_the_others() {
    use std::os::unix::ffi::OsStringExt;
    let mut window = Window::new();
    let name = std::ffi::OsString::from_vec(b"caf\xe9.pdf".to_vec());
    let path = window.folder.path().join(name);
    fs::write(&path, pdf("a", 2)).unwrap();
    window.desk.add(vec![path.clone()], None);
    window.wait(|window| !window.states().is_empty() && window.is_known());
    window.desk.choose(ToolId::Rotate);
    let made = window.results();
    assert_eq!(rotations(&made[0], None), [90, 90]);
    let expected = std::ffi::OsString::from_vec(b"caf\xe9-rotated.pdf".to_vec());
    assert_eq!(made[0].file_name(), Some(expected.as_os_str()));
}

/// The example of a whole session, which checks the saved file.
#[test]
fn a_document_is_edited_and_saved() {
    needs_pdfium();
    let folder = tempfile::tempdir().unwrap();
    assert!(existing::session::session(&worker(), folder.path()).is_file());
}

/// The other example: what was already on the page is changed, and the saved file shows what was seen.
#[test]
fn what_is_in_a_document_is_changed_and_saved() {
    needs_pdfium();
    let folder = tempfile::tempdir().unwrap();
    let words = |text: &str, y: u32| format!("BT /F1 18 Tf 60 {y} Td ({text}) Tj ET\n");
    let content = [
        words("The parties agree", 700),
        words("on the price of 100", 660),
        words("before the end of May", 620),
        "q 120 0 0 80 300 300 cm /Im Do Q\n".to_owned(),
    ];
    let mut pdf = RawPdf::new();
    let image = "/Type /XObject /Subtype /Image /Width 8 /Height 8 /ColorSpace /DeviceRGB \
                 /BitsPerComponent 8";
    let colors: Vec<u8> = (0..8 * 8 * 3).collect();
    let image = pdf.add_stream(image, &colors);
    let font = pdf
        .add("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>");
    let content = pdf.add_stream("", content.concat().as_bytes());
    let pages = pdf.reserve();
    let page = pdf.add(format!(
        "<< /Type /Page /Parent {pages} 0 R /MediaBox [0 0 595 842] /Contents {content} 0 R \
         /Resources << /Font << /F1 {font} 0 R >> /XObject << /Im {image} 0 R >> >> >>"
    ));
    pdf.set(
        pages,
        format!("<< /Type /Pages /Kids [{page} 0 R] /Count 1 >>"),
    );
    let root = pdf.add(format!("<< /Type /Catalog /Pages {pages} 0 R >>"));
    let document = folder.path().join("a.pdf");
    fs::write(&document, pdf.finish(root)).unwrap();
    let played = existing::play(&worker(), &document, 0, folder.path(), 3).expect("four pieces");
    assert_eq!(played.difference, None, "{:?}", played.done);
    let done = played.done.join(", ");
    for one in [
        "written",
        "moved",
        "deleted",
        "copied 12 x 8 ",
        "image turned",
        "image replaced",
    ] {
        assert!(done.contains(one), "{one} in {done}");
    }
    assert!(!done.contains("NOTHING IS SEEN"), "{done}");
}

/// How many drags were tried, and how many lines go both ways.
struct Tried {
    drags: u32,
    both_ways: u32,
}

/// Highlights parts of the lines of the first page: what is taken is what is between the two points
/// on the sheet, whatever the order of the letters.
fn highlight_lines(name: &str, bytes: Vec<u8>) -> Tried {
    let (mut drags, mut lines_both_ways) = (0, 0);
    let mut window = Window::new();
    window.desk.offer_editor();
    window.open(vec![(name, bytes)]);
    let service = EngineService::with_worker(worker(), Lang::En);
    let path = window.originals[0].0.clone();
    let text = service.text_lines(&InputFile::new(path), 0).unwrap();
    window.desk.choose(ToolId::Edit);
    window.wait(|window| window.desk.editor().is_some());
    let screen = Screen {
        width: 1400.0,
        height: 1400.0,
        pixels: 1.0,
        per_point: 1.0,
    };
    window.desk.edit(|editor| {
        editor.set_screen(screen);
        editor.run(Command::FitPage);
        editor.choose_tool(Tool::Highlight);
    });
    // The words come by themselves. Before them a drag along a line makes nothing as high as it.
    let [start, end, _, below] = text.lines[0].quad.0;
    let (middle, high) = ((below - start) * 0.5, (below - start).length());
    let limit = Instant::now() + Duration::from_secs(20);
    loop {
        let made = window.highlighted(start + middle, end + middle).size();
        if made.width.min(made.height) > high * 0.9 {
            break;
        }
        assert!(Instant::now() < limit, "{name}: the words do not come");
        let _ = window.woken.recv_timeout(Duration::from_millis(50));
        window.desk.pump();
    }
    for line in text.lines.iter().filter(|line| line.chars.len() > 5) {
        // Where two lines are one over the other the drag may be about the other.
        let bounds = |line: &TextLine| Rect::around(line.quad.0).unwrap();
        let touches = |other: &&TextLine| {
            let (one, other) = (bounds(line), bounds(other));
            one.left < other.right
                && other.left < one.right
                && one.top < other.bottom
                && other.top < one.bottom
        };
        if text.lines.iter().filter(touches).count() > 1 {
            continue;
        }
        let [start, end, _, below] = line.quad.0;
        let way = end - start;
        let along = |point: Point| (point - start).dot(way) / way.dot(way);
        let is_arabic = |c: char| ('\u{600}'..='\u{6ff}').contains(&c) || c >= '\u{fb50}';
        let letters = || line.text.chars().filter(|c| c.is_alphabetic());
        lines_both_ways += u32::from(letters().any(is_arabic) && !letters().all(is_arabic));
        for (from, to) in [(0.1, 0.45), (0.3, 0.8), (0.62, 0.97), (0.001, 0.999)] {
            let reach = |quad: &Quad| {
                let places = quad.0.map(along);
                let least = places.into_iter().fold(f64::MAX, f64::min);
                (least, places.into_iter().fold(f64::MIN, f64::max))
            };
            let taken = line.text.chars().zip(&line.chars).filter(|(_, quad)| {
                let (least, most) = reach(quad);
                (from..to).contains(&f64::midpoint(least, most))
            });
            let taken: Vec<_> = taken.collect();
            if taken.iter().all(|(c, _)| c.is_whitespace()) {
                continue;
            }
            let least = taken.iter().map(|(_, quad)| reach(quad).0);
            let most = taken.iter().map(|(_, quad)| reach(quad).1);
            let expected = (
                least.fold(f64::MAX, f64::min),
                most.fold(f64::MIN, f64::max),
            );
            for (from, to) in [(from, to), (to, from)] {
                let place = |part: f64| start + way * part + (below - start) * 0.5;
                let made = window.highlighted(place(from), place(to));
                let corners = [
                    Point::new(made.left, made.top),
                    Point::new(made.right, made.top),
                    Point::new(made.right, made.bottom),
                    Point::new(made.left, made.bottom),
                ];
                let made = reach(&Quad(corners));
                let far = (made.0 - expected.0).abs().max((made.1 - expected.1).abs());
                assert!(
                    far < 0.005,
                    "{name}: {from} to {to}: {made:?}, {expected:?}"
                );
                drags += 1;
            }
        }
    }
    Tried {
        drags,
        both_ways: lines_both_ways,
    }
}

/// A page with these lines, each letter at its place counted from the left. The letters are given in
/// the order of the text, and the drawings are those of other letters.
fn placed_letters(lines: &[Vec<(char, usize)>]) -> Vec<u8> {
    let letters: BTreeSet<char> = lines.iter().flatten().map(|(letter, _)| *letter).collect();
    let codes: BTreeMap<char, u8> = letters.into_iter().zip(b'!'..=b'~').collect();
    let mut map = String::from("1 begincodespacerange <00> <FF> endcodespacerange\n");
    map += &format!("{} beginbfchar\n", codes.len());
    for (letter, code) in &codes {
        map += &format!("<{code:02X}> <{:04X}>\n", u32::from(*letter));
    }
    map += "endbfchar\n";
    let mut content = String::from("BT /F1 20 Tf\n");
    for (number, line) in lines.iter().enumerate() {
        for (letter, place) in line {
            let (x, y) = (60 + place * 12, 700 - number * 60);
            content += &format!("1 0 0 1 {x} {y} Tm <{:02X}> Tj\n", codes[letter]);
        }
    }
    content += "ET";
    let mut pdf = RawPdf::new();
    let (catalog, pages) = (pdf.reserve(), pdf.reserve());
    let map = pdf.add_stream("", map.as_bytes());
    let content = pdf.add_stream("", content.as_bytes());
    let font = pdf.add(format!(
        "<< /Type /Font /Subtype /Type1 /BaseFont /Courier /ToUnicode {map} 0 R >>"
    ));
    let page = pdf.add(format!(
        "<< /Type /Page /Parent {pages} 0 R /MediaBox [0 0 595 842] /Contents {content} 0 R \
         /Resources << /Font << /F1 {font} 0 R >> >> >>"
    ));
    pdf.set(
        pages,
        format!("<< /Type /Pages /Kids [{page} 0 R] /Count 1 >>"),
    );
    pdf.set(catalog, format!("<< /Type /Catalog /Pages {pages} 0 R >>"));
    pdf.finish(catalog)
}

#[test]
fn highlighting_arabic_takes_what_is_between_the_points() {
    needs_pdfium();
    let words = "مرحبا بكم في المكان";
    let count = words.chars().count();
    // As it is read, from the right.
    let read: Vec<_> = words.chars().zip((0..count).rev()).collect();
    // The same line, given as it is on the sheet.
    let on_sheet: Vec<_> = read.iter().rev().copied().collect();
    // With a Latin word that is read last, and goes from left to right.
    let latin = "Report";
    let mixed = words.chars().zip((0..count).map(|i| count + 6 - i));
    let mixed: Vec<_> = mixed.chain(latin.chars().zip(0..)).collect();
    // And one that is read from the left, with an Arabic word inside.
    let quoted = "The word سلام means peace";
    let is_arabic = |c: &char| !c.is_ascii();
    let start = quoted.chars().position(|c| is_arabic(&c)).unwrap();
    let end = start + quoted.chars().filter(is_arabic).count();
    let place = |i: usize| match (start..end).contains(&i) {
        true => start + end - 1 - i,
        false => i,
    };
    let quoted: Vec<_> = quoted.chars().zip((0..).map(place)).collect();
    let tried = highlight_lines(
        "arabic.pdf",
        placed_letters(&[read, on_sheet, mixed, quoted]),
    );
    assert!(tried.drags >= 32 && tried.both_ways >= 2, "{}", tried.drags);
}

/// The same with real documents. `cargo xtask corpus` downloads them, and `PDFAPP_CORPUS_DIR` says
/// where they are when they are not in the repository.
#[test]
#[ignore = "needs the documents of cargo xtask corpus"]
fn highlighting_real_arabic_documents() {
    needs_pdfium();
    let usual = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus");
    let corpus = std::env::var_os("PDFAPP_CORPUS_DIR").map_or(usual, PathBuf::from);
    let (mut drags, mut both_ways) = (0, 0);
    for name in [
        "pdfjs-arabic_rtl_logical_order.pdf",
        "pdfjs-ArabicCIDTrueType.pdf",
        "pdfjs-text_layer_arabic_forms.pdf",
        "pypdf-habibi.pdf",
        "pypdf-habibi-rotated.pdf",
    ] {
        let tried = highlight_lines(name, fs::read(corpus.join(name)).unwrap());
        drags += tried.drags;
        both_ways += tried.both_ways;
    }
    println!("{drags} drags, {both_ways} lines that go both ways");
    assert!(drags > 100 && both_ways > 0);
}

impl Window {
    /// Drags over the first page and gives where the highlight is. Then takes it back.
    fn highlighted(&mut self, from: Point, to: Point) -> Rect {
        let editor = self.desk.editor().unwrap();
        let to_window = editor.view().to_window(PageKey(0));
        let pointer = |point| Pointer {
            at: to_window.apply(point),
            held: Modifiers::default(),
            clicks: 1,
        };
        let made = self.desk.edit(|editor| {
            editor.press(pointer(from));
            editor.moved(pointer(to));
            editor.release(pointer(to));
            let object = editor.objects().pop().expect("a highlight");
            let bounds = editor.object(object.id).unwrap().bounds();
            editor.run(Command::Undo);
            editor.choose_tool(Tool::Highlight);
            bounds
        });
        made.unwrap()
    }
}
