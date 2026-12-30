//! Runs every tool over every file of the corpus, through the engine as an interface would, and
//! checks the results. xtask never reads a corpus file as a PDF: the workers do, and so does the
//! sacrificial process of [`check`](crate::check).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use pdfapp_testkit::{Page, PdfBuilder, Permissions, encrypt, poppler};

use pdfapp_core::{
    Area, Bitmap, DocInfo, EditList, Engine, EngineConfig, ErrorCode, FileOutcome, InputFile,
    JobEvent, JobSpec, Lang, Layer, Notice, Options, PageRef, PdfError, ToolId, all_tools,
};

use crate::corpus::{self, Entry};
use crate::{NOT_YET, areas, check, edited, inputs, pictures, worker};

const USAGE: &str = "Usage: cargo xtask corpus-test [--only <part of a name>] [--jobs <n>] \
                     [--limit <seconds>] [--pages]";

/// The password the harness protects files with.
const NEW_PASSWORD: &str = "corpus-secret";

/// Drawing every page of a longer document takes minutes and tells nothing new.
const MOST_PAGES_TO_IMAGES: u32 = 150;

/// How long a page is waited for when the manifest says that it never ends.
const ENDLESS: Duration = Duration::from_secs(5);

/// Longest side of the pages compared.
const DRAWN: u32 = 800;

/// The tag of the files whose images compression must make clearly smaller.
const COMPRESSIBLE: &str = "compressible";

/// The tag of the pages with little on them but note icons, which stay upright when turned.
const UPRIGHT_ICONS: &str = "upright-icons";

/// The tag of the forms whose pages only say to use Adobe Reader.
const DYNAMIC_FORM: &str = "dynamic-form";

/// What a tool may say about a damaged file.
const CLEAN: &[ErrorCode] = &[
    ErrorCode::NotAPdf,
    ErrorCode::DamagedPdf,
    ErrorCode::UnsupportedPdf,
    ErrorCode::UnsupportedForm,
    ErrorCode::EmptyPdf,
    ErrorCode::PasswordRequired,
    ErrorCode::WrongPassword,
    ErrorCode::NotProtected,
    ErrorCode::AlreadyProtected,
    ErrorCode::NothingToRecover,
    ErrorCode::NoImages,
    ErrorCode::UnsupportedImage,
    ErrorCode::DamagedImage,
    ErrorCode::PageOutOfRange,
    ErrorCode::PageNotEditable,
    ErrorCode::RenderFailed,
];

struct Settings {
    only: Option<String>,
    jobs: usize,
    limit: Duration,
    pages: bool,
}

fn settings(args: &[&str]) -> Result<Settings, String> {
    let processors = thread::available_parallelism().map_or(2, |n| n.get());
    let mut settings = Settings {
        only: None,
        jobs: (processors / 2).max(1),
        limit: Duration::from_secs(60),
        pages: false,
    };
    let mut args = args.iter();
    while let Some(&arg) = args.next() {
        let mut value = || args.next().copied().ok_or_else(|| USAGE.to_owned());
        let number = |text: &str| match text.parse::<u64>() {
            Ok(n) if n > 0 => Ok(n),
            _ => Err(USAGE.to_owned()),
        };
        match arg {
            "--only" => settings.only = Some(value()?.to_owned()),
            "--jobs" => settings.jobs = number(value()?)? as usize,
            "--limit" => settings.limit = Duration::from_secs(number(value()?)?),
            "--pages" => settings.pages = true,
            _ => return Err(USAGE.to_owned()),
        }
    }
    Ok(settings)
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Status {
    Passed,
    /// A clear error, where an error is right.
    Refused,
    NotImplemented,
    /// Nothing to try on this file.
    NotApplicable,
    /// Failed the way the manifest says it does.
    Known,
    Failed(String),
}

/// What a file with a known limit makes of a job: it must still fail, and only that way.
fn judge_known_limit(entry: &Entry, tool: &str, error: Option<&PdfError>) -> Option<Status> {
    let limit = entry.known_limit.as_ref()?;
    // Such a limit says nothing about what does not draw.
    if limit.drawing && !["render", ToolId::PdfToImages.as_str()].contains(&tool) {
        return None;
    }
    let excepted = limit.except.iter().any(|name| name == tool);
    match error {
        Some(error) if entry.known_to_fail(error) => Some(Status::Known),
        // These are checked like on any file.
        _ if excepted => None,
        None => Some(Status::Failed(
            "works now: remove the known limit from the manifest".into(),
        )),
        Some(error) => Some(Status::Failed(symptom(error))),
    }
}

/// What a job should do.
#[derive(Clone, Copy)]
enum Expect {
    Output,
    /// Also right to say there is nothing to do.
    OutputOr(ErrorCode),
    Refusal(ErrorCode),
}

/// Judges how a job ended. `None` when there are results to look at. `missing` are the tools
/// that may still say they are not implemented.
fn judge(
    tool: ToolId,
    missing: &[ToolId],
    error: Option<&PdfError>,
    expect: Expect,
    corrupt: bool,
) -> Option<Status> {
    let Some(error) = error else {
        return match expect {
            Expect::Refusal(code) if !corrupt => Some(Status::Failed(format!(
                "succeeded instead of saying {}",
                code.as_str()
            ))),
            _ => None,
        };
    };
    let code = error.code;
    let expected = matches!(expect, Expect::Refusal(c) | Expect::OutputOr(c) if c == code);
    Some(
        if code == ErrorCode::NotImplemented && missing.contains(&tool) {
            Status::NotImplemented
        } else if expected || (corrupt && CLEAN.contains(&code)) {
            Status::Refused
        } else {
            Status::Failed(symptom(error))
        },
    )
}

fn symptom(error: &PdfError) -> String {
    let detail: String = error.detail.chars().take(160).collect();
    format!("{}: {}", error.code.as_str(), detail.replace('\n', " "))
}

/// Whether a result made from the original says what it should about its damage. A damaged
/// file that is not marked so in the manifest may still be reported.
fn check_damage(entry: &Entry, tool: ToolId, notices: &[Notice]) -> Result<(), String> {
    let says = notices.contains(&Notice::OriginalDamaged);
    // Repair counts what it saved instead.
    let recovered = tool == ToolId::Repair
        && notices
            .iter()
            .any(|notice| matches!(notice, Notice::PagesRecovered(_)));
    if entry.damaged && !says && !recovered {
        Err("does not say that the original is damaged".into())
    } else if says && !entry.damaged && !entry.corrupt {
        Err("says that a healthy original is damaged".into())
    } else {
        Ok(())
    }
}

/// Every file under a folder, hidden ones included.
fn files_in(folder: &Path) -> BTreeSet<PathBuf> {
    let mut found = BTreeSet::new();
    let Ok(entries) = fs::read_dir(folder) else {
        return found;
    };
    for entry in entries.flatten() {
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            let inside = files_in(&entry.path());
            if inside.is_empty() {
                found.insert(entry.path());
            }
            found.extend(inside);
        } else {
            found.insert(entry.path());
        }
    }
    found
}

struct Record {
    tool: &'static str,
    file: String,
    status: Status,
}

struct Shared {
    records: Mutex<Vec<Record>>,
    /// Results that fail qpdf's check like their original.
    inherited: Mutex<BTreeSet<String>>,
    limit: Duration,
    /// A one page document to merge with.
    companion: PathBuf,
    /// Why each file with a known limit has it.
    limits: BTreeMap<String, String>,
    /// qpdf's check of a PDF.
    checker: fn(&Path, Option<&str>, Duration) -> Result<(), String>,
}

impl Shared {
    fn record(&self, tool: &'static str, file: &str, status: Status) {
        self.records
            .lock()
            .expect("no panic holds it")
            .push(Record {
                tool,
                file: file.to_owned(),
                status,
            });
    }
}

/// Submits a job and waits for its only outcome, for no longer than the limit.
fn run_job(
    engine: &Engine,
    tool: ToolId,
    inputs: Vec<InputFile>,
    options: Options,
    dest: &Path,
    limit: Duration,
) -> Result<FileOutcome, String> {
    let (events, received) = mpsc::channel();
    let events = Mutex::new(events);
    let spec = JobSpec {
        tool,
        inputs,
        options,
        dest: Some(dest.to_owned()),
    };
    let handle = engine
        .submit(spec, move |event| {
            let _ = events.lock().expect("no panic holds it").send(event);
        })
        .map_err(|error| format!("the job was not accepted: {}", symptom(&error)))?;
    let deadline = Instant::now() + limit;
    let mut outcome = None;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match received.recv_timeout(left) {
            Ok(JobEvent::File(file)) => outcome = Some(file),
            Ok(JobEvent::Finished { .. }) => break,
            Ok(JobEvent::Progress { .. }) => {}
            Err(mpsc::RecvTimeoutError::Timeout) => {
                handle.cancel();
                handle.wait();
                return Err(format!("no answer in {}s", limit.as_secs()));
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    outcome.ok_or_else(|| "the job ended without an outcome".into())
}

/// One corpus file and what is known about it.
struct Subject<'a> {
    shared: &'a Shared,
    engine: &'a Engine,
    entry: &'a Entry,
    path: PathBuf,
    info: Option<DocInfo>,
    drawn: HashMap<u32, Result<Bitmap, String>>,
    /// Whether the original itself passes qpdf's check, once somebody needed to know.
    original_passes: Option<bool>,
}

/// How a page of a result must look.
struct Look {
    output: usize,
    page: u32,
    original: u32,
    turned: bool,
    tolerance: pictures::Tolerance,
}

impl<'a> Subject<'a> {
    fn new(shared: &'a Shared, engine: &'a Engine, entry: &'a Entry, path: PathBuf) -> Self {
        Subject {
            shared,
            engine,
            entry,
            path,
            info: None,
            drawn: HashMap::new(),
            original_passes: None,
        }
    }

    fn input(&self) -> InputFile {
        with_password(&self.path, self.entry.password.as_deref())
    }

    /// The pages the program finds in the file: every result must have them all, also when
    /// the file is damaged.
    fn count(&self) -> Option<u32> {
        self.info.as_ref().map(DocInfo::page_count)
    }

    fn record(&self, tool: &'static str, status: Status) {
        self.shared.record(tool, &self.entry.name, status);
    }

    fn open(&mut self) {
        if self.entry.password.is_some() {
            let without = self.engine.inspect(&InputFile::new(&self.path));
            let status = match without {
                Err(e) if e.code == ErrorCode::PasswordRequired => Status::Refused,
                Err(e) => Status::Failed(format!("without the password: {}", symptom(&e))),
                Ok(_) => Status::Failed("opened without its password".into()),
            };
            self.record("inspect", status);
        }
        let inspected = self.engine.inspect(&self.input());
        if let Some(status) = judge_known_limit(self.entry, "inspect", inspected.as_ref().err()) {
            self.info = inspected.ok();
            self.record("inspect", status);
            return;
        }
        let status = match inspected {
            Ok(info) => {
                let found = info.page_count();
                let damaged = info.damaged;
                self.info = Some(info);
                match self.entry.pages {
                    Some(pages) if pages != found && !self.entry.corrupt => {
                        Status::Failed(format!("{found} pages instead of {pages}"))
                    }
                    _ if self.entry.damaged && !damaged => {
                        Status::Failed("not reported as damaged".into())
                    }
                    _ if damaged && !self.entry.damaged && !self.entry.corrupt => {
                        Status::Failed("a healthy file is reported as damaged".into())
                    }
                    _ => Status::Passed,
                }
            }
            Err(e) if self.entry.declines(&e) => Status::Refused,
            Err(e) if self.entry.corrupt && CLEAN.contains(&e.code) => Status::Refused,
            Err(e) => Status::Failed(symptom(&e)),
        };
        self.record("inspect", status);
    }

    fn sample(&self) -> Vec<u32> {
        let Some(count) = self.count() else {
            return Vec::new();
        };
        let pages: BTreeSet<u32> = [0, 1, count / 2, count.saturating_sub(1)]
            .into_iter()
            .filter(|&page| page < count)
            .collect();
        pages.into_iter().collect()
    }

    /// A page of the original as it looks, drawn once.
    fn original(&mut self, page: u32) -> Result<Bitmap, String> {
        if let Some(drawn) = self.drawn.get(&page) {
            return drawn.clone();
        }
        let drawn = self
            .engine
            .render(&self.input(), page, DRAWN)
            .map_err(|e| format!("page {}: {}", page + 1, symptom(&e)));
        self.drawn.insert(page, drawn.clone());
        drawn
    }

    /// Whether the pages that most results are compared with can be drawn.
    fn draw(&mut self) {
        let Some(info) = &self.info else {
            return;
        };
        // Only tried: it says when the page can be drawn at last.
        if self.entry.never_drawn() {
            let drawn = self.engine.render(&self.input(), 0, DRAWN);
            if let Some(status) = judge_known_limit(self.entry, "render", drawn.as_ref().err()) {
                self.record("render", status);
            }
            return;
        }
        let mut pages = self.sample();
        if pages.is_empty() && info.page_count() > 0 {
            pages.push(0);
        }
        let mut status = Status::Passed;
        for page in pages {
            if let Err(why) = self.original(page) {
                status = if self.entry.corrupt {
                    Status::Refused
                } else {
                    Status::Failed(why)
                };
            }
        }
        self.record("render", status);
    }

    /// The layers, tiles and lines of text of the pages that are sampled.
    fn areas(&mut self) {
        let Some(info) = &self.info else {
            return;
        };
        let input = self.input();
        // A page that never ends is given up, and nothing more is asked of it.
        if self.entry.never_drawn() {
            let area = Area {
                page: 0,
                scale: 1.0,
                x: 0,
                y: 0,
                width: DRAWN,
                height: DRAWN,
                layer: Layer::Page,
            };
            let status = match self.engine.render_area(&input, area) {
                Ok(_) => Status::Passed,
                Err(e) if self.entry.known_to_fail(&e) => Status::Known,
                Err(e) => Status::Failed(symptom(&e)),
            };
            self.record("areas", status);
            return;
        }
        let checked = self.sample().into_iter().try_for_each(|page| {
            let size = info.pages[page as usize];
            areas::check(self.engine, &input, page, size)
        });
        let status = match checked {
            Ok(()) => Status::Passed,
            Err(_) if self.entry.corrupt => Status::Refused,
            Err(why) => Status::Failed(why),
        };
        self.record("areas", status);
    }

    /// Runs a tool on `inputs` and looks at what it did. The results stay in the returned folder.
    fn try_tool(
        &mut self,
        tool: ToolId,
        inputs: Vec<InputFile>,
        options: Options,
        expect: Expect,
        inspect: impl FnOnce(&mut Self, &FileOutcome) -> Result<(), String>,
    ) -> (tempfile::TempDir, Vec<PathBuf>) {
        let dest = tempfile::tempdir().expect("a temporary folder");
        // Not so for a copy the harness has already had the program make.
        let from_original = inputs.first().is_some_and(|input| input.path == self.path);
        // Whether a limit in drawing can show here.
        let draws = (tool.spec().draws_pages).is_some_and(|when| options.holds(when));
        let limited = from_original && (draws || !self.entry.never_drawn());
        let result = run_job(
            self.engine,
            tool,
            inputs,
            options,
            dest.path(),
            self.shared.limit,
        );
        let mut outputs = Vec::new();
        let mut status = match result {
            Err(why) => Status::Failed(why),
            Ok(outcome) => {
                outputs.clone_from(&outcome.outputs);
                let corrupt = self.entry.corrupt;
                let declined = outcome
                    .error
                    .as_ref()
                    .is_some_and(|error| self.entry.declines(error));
                let judged = if declined {
                    Some(Status::Refused)
                } else if let Some(known) = limited
                    .then(|| judge_known_limit(self.entry, tool.as_str(), outcome.error.as_ref()))
                    .flatten()
                {
                    Some(known)
                } else {
                    judge(tool, NOT_YET, outcome.error.as_ref(), expect, corrupt)
                };
                match judged {
                    Some(status) => status,
                    None => match inspect(self, &outcome).and_then(|()| {
                        if from_original {
                            check_damage(self.entry, tool, &outcome.notices)
                        } else {
                            Ok(())
                        }
                    }) {
                        Ok(()) => Status::Passed,
                        Err(why) => Status::Failed(why),
                    },
                }
            }
        };
        let left = files_in(dest.path());
        let extra: Vec<_> = left.iter().filter(|path| !outputs.contains(path)).collect();
        if !extra.is_empty() {
            status = Status::Failed(format!("left behind {extra:?}"));
        }
        if !corpus::is_intact(&self.path, &self.entry.sha256) {
            status = Status::Failed("changed the original".into());
        }
        self.record(tool.as_str(), status);
        (dest, outputs)
    }

    /// The results are sound PDFs with `pages` pages among them, and look as expected.
    fn verify(
        &mut self,
        outputs: &[PathBuf],
        password: Option<&str>,
        pages: Option<u32>,
        looks: &[Look],
    ) -> Result<(), String> {
        if outputs.is_empty() {
            return Err("no result".into());
        }
        let mut total = 0;
        for output in outputs {
            self.check_pdf(output, password)?;
            let info = self
                .engine
                .inspect(&with_password(output, password))
                .map_err(|e| format!("the result does not open: {}", symptom(&e)))?;
            total += info.page_count();
        }
        if let Some(pages) = pages
            && pages != total
        {
            return Err(format!("{total} pages instead of {pages}"));
        }
        let looks = if self.entry.never_drawn() { &[] } else { looks };
        for look in looks {
            let mut original = match self.original(look.original) {
                Ok(original) => original,
                // Of a damaged file, a page that cannot be drawn has nothing to compare with.
                Err(_) if self.entry.corrupt => continue,
                Err(why) => return Err(why),
            };
            if look.turned {
                original = pictures::turned(&original);
            }
            let Some(output) = outputs.get(look.output) else {
                return Err(format!("there is no result number {}", look.output + 1));
            };
            let drawn = self
                .engine
                .render(&with_password(output, password), look.page, DRAWN)
                .map_err(|e| format!("a result cannot be drawn: {}", symptom(&e)))?;
            if let Some(why) = pictures::difference(&original, &drawn, look.tolerance) {
                return Err(format!("page {} {why}", look.original + 1));
            }
        }
        Ok(())
    }

    /// Writes on the sampled pages: the rest of them must not change at all.
    fn additions(&mut self, count: Option<u32>, password: Option<&str>, sample: &[u32]) {
        let Some(info) = self.info.clone() else {
            self.record(ToolId::Edit.as_str(), Status::NotApplicable);
            return;
        };
        let added: Vec<_> = sample
            .iter()
            .map(|&page| {
                let size = info.pages[page as usize];
                (page, size, edited::objects(page, size))
            })
            .collect();
        let all = added.iter().flat_map(|(_, _, objects)| objects.clone());
        self.try_tool(
            ToolId::Edit,
            vec![self.input()],
            Options::new().with("edits", EditList::new(all.collect())),
            self.when_rebuilt(),
            |this, outcome| {
                this.verify(&outcome.outputs, password, count, &[])?;
                this.verify_protection(&outcome.outputs)?;
                let says = |notice: &Notice| outcome.notices.contains(notice);
                if says(&Notice::AddedNotDescribed) != info.tagged {
                    return Err("does not say well what happens to the tags".into());
                }
                let mut notices = outcome.notices.iter();
                let is_covered = notices.any(|notice| matches!(notice, Notice::ObjectsCovered(_)));
                let output = &outcome.outputs[0];
                for (page, size, objects) in &added {
                    let mut pictures = Vec::new();
                    if !this.entry.never_drawn()
                        && let Ok(before) = this.original(*page)
                    {
                        let file = with_password(output, password);
                        let after = this.engine.render(&file, *page, DRAWN);
                        let after =
                            after.map_err(|e| format!("cannot be drawn: {}", symptom(&e)))?;
                        pictures.push(("PDFium", before, after));
                    }
                    let draw = |file| edited::by_poppler(file, *page, password, this.shared.limit);
                    if poppler("pdftoppm").is_some()
                        && let Some(before) = draw(&this.path)
                        && edited::is_of(&before, *size)
                    {
                        let after = draw(output).ok_or("Poppler cannot draw the result")?;
                        pictures.push(("Poppler", before, after));
                    }
                    for (program, before, after) in pictures {
                        let wrong = edited::difference(&before, &after, *size, objects, is_covered);
                        if let Some(why) = wrong {
                            return Err(format!("page {} {why} ({program})", page + 1));
                        }
                    }
                }
                Ok(())
            },
        );
    }

    /// Images of the sampled pages show what those pages show, and every one can be read.
    fn verify_pages_as_images(&mut self, images: &[PathBuf]) -> Result<(), String> {
        let sizes = self.info.as_ref().map(|info| info.pages.clone());
        let count = self.count();
        if let Some(count) = count
            && count as usize != images.len()
        {
            return Err(format!("{} images instead of {count}", images.len()));
        }
        let sample = self.sample();
        for (index, path) in images.iter().enumerate() {
            let image = read_image(path, index)?;
            let Some(page) = sizes.as_ref().and_then(|sizes| sizes.get(index)) else {
                continue;
            };
            let expected = [page.width, page.height].map(|points| points * 150.0 / 72.0);
            // Huge pages may be drawn smaller.
            let huge = expected.iter().any(|&side| side > 8000.0);
            let off = expected
                .iter()
                .zip([image.width, image.height])
                .any(|(&e, a)| (e - a as f32).abs() > 2.0);
            if count.is_some() && off && !huge {
                return Err(format!(
                    "image {} is {}x{} instead of {expected:?}",
                    index + 1,
                    image.width,
                    image.height
                ));
            }
            if sample.contains(&(index as u32)) {
                // A page smaller than what is drawn for comparisons is drawn at the size of
                // its image: enlarging a few pixels would not show the same thing.
                let side = image.width.max(image.height);
                let original = if side < DRAWN {
                    self.engine
                        .render(&self.input(), index as u32, side)
                        .map_err(|e| format!("page {}: {}", index + 1, symptom(&e)))
                } else {
                    self.original(index as u32)
                };
                let original = match original {
                    Ok(original) => original,
                    Err(_) if self.entry.corrupt => continue,
                    Err(why) => return Err(why),
                };
                let image = pictures::resized(&image, original.width, original.height);
                let tolerance = pictures::COMPRESSED;
                if let Some(why) = pictures::difference(&original, &image, tolerance) {
                    return Err(format!("image {} {why}", index + 1));
                }
            }
        }
        Ok(())
    }

    /// A PDF made of images, one a page and as large as the image, shows them in order.
    fn verify_images_as_pages(
        &mut self,
        outputs: &[PathBuf],
        images: &[PathBuf],
    ) -> Result<(), String> {
        self.verify(outputs, None, Some(images.len() as u32), &[])?;
        for (index, path) in images.iter().enumerate() {
            let image = read_image(path, index)?;
            let drawn = self
                .engine
                .render(&InputFile::new(&outputs[0]), index as u32, DRAWN)
                .map_err(|e| format!("a result cannot be drawn: {}", symptom(&e)))?;
            let image = pictures::resized(&image, drawn.width, drawn.height);
            if let Some(why) = pictures::difference(&image, &drawn, pictures::COMPRESSED) {
                return Err(format!("page {} {why}", index + 1));
            }
        }
        Ok(())
    }

    /// What the tools that take pages to a new document should do.
    fn when_rebuilt(&self) -> Expect {
        if self.entry.tags.iter().any(|tag| tag == DYNAMIC_FORM) {
            Expect::Refusal(ErrorCode::UnsupportedForm)
        } else {
            Expect::Output
        }
    }

    /// Files with images that can be made smaller must come out smaller.
    fn verify_compressed(
        &mut self,
        outcome: &FileOutcome,
        password: Option<&str>,
        pages: Option<u32>,
        looks: &[Look],
    ) -> Result<(), String> {
        let tagged = |wanted| self.entry.tags.iter().any(|tag| tag == wanted);
        let compressible = tagged(COMPRESSIBLE);
        if outcome.outputs.is_empty() && outcome.notices.contains(&Notice::AlreadySmall) {
            // Scans are all made smaller, even when it is only their structure.
            return if compressible || tagged("scan") {
                Err("says it is already small, but it can be made smaller".into())
            } else {
                Ok(())
            };
        }
        if compressible && outcome.bytes_after * 5 > outcome.bytes_before * 4 {
            return Err(format!(
                "its images were not made smaller: {} bytes from {}",
                outcome.bytes_after, outcome.bytes_before
            ));
        }
        if outcome.bytes_after >= outcome.bytes_before {
            return Err(format!(
                "the result is not smaller: {} bytes from {}",
                outcome.bytes_after, outcome.bytes_before
            ));
        }
        self.verify(&outcome.outputs, password, pages, looks)
    }

    /// The page after those of the original is the one merged with it.
    fn verify_companion(&mut self, output: &Path, page: u32) -> Result<(), String> {
        let draw = |file: &Path, page| {
            self.engine
                .render(&InputFile::new(file), page, DRAWN)
                .map_err(|e| format!("the added page cannot be drawn: {}", symptom(&e)))
        };
        let expected = draw(&self.shared.companion, 0)?;
        match pictures::difference(&expected, &draw(output, page)?, pictures::SAME) {
            Some(why) => Err(format!("the added page {why}")),
            None => Ok(()),
        }
    }

    /// Results are protected as the original is: the design lets only Merge and Remove
    /// password drop it.
    fn verify_protection(&mut self, outputs: &[PathBuf]) -> Result<(), String> {
        let Some(info) = &self.info else {
            return Ok(());
        };
        let (encrypted, restricted) = (info.encrypted, info.restricted);
        let password = self.entry.password.clone();
        for output in outputs {
            let without = self.engine.inspect(&InputFile::new(output));
            if password.is_some() {
                if !matches!(&without, Err(e) if e.code == ErrorCode::PasswordRequired) {
                    return Err("the result lost the password of the original".into());
                }
                continue;
            }
            let found = without.map_err(|e| format!("the result: {}", symptom(&e)))?;
            if found.encrypted != encrypted || found.restricted != restricted {
                return Err(format!(
                    "the protection changed: encrypted {} and restricted {}, were {encrypted} \
                     and {restricted}",
                    found.encrypted, found.restricted
                ));
            }
        }
        Ok(())
    }

    fn check_pdf(&mut self, output: &Path, password: Option<&str>) -> Result<(), String> {
        let limit = self.shared.limit;
        let checker = self.shared.checker;
        let Err(why) = checker(output, password, limit) else {
            return Ok(());
        };
        let password = self.entry.password.as_deref();
        let original = *self
            .original_passes
            .get_or_insert_with(|| checker(&self.path, password, limit).is_ok());
        if original {
            Err(format!("qpdf's check fails on the result: {why}"))
        } else {
            let mut inherited = self.shared.inherited.lock().expect("no panic holds it");
            inherited.insert(self.entry.name.clone());
            Ok(())
        }
    }

    fn run_tools(&mut self) {
        let count = self.count();
        let encrypted = self.info.as_ref().is_some_and(|info| info.encrypted);
        let password = self.entry.password.clone();
        let password = password.as_deref();
        let sample = self.sample();
        let same = |output, page, original| Look {
            output,
            page,
            original,
            turned: false,
            tolerance: pictures::SAME,
        };

        // Merge.
        let looks: Vec<Look> = sample.iter().map(|&p| same(0, p, p)).collect();
        let companion = InputFile::new(&self.shared.companion);
        self.try_tool(
            ToolId::Merge,
            vec![self.input(), companion],
            Options::new(),
            self.when_rebuilt(),
            |this, outcome| {
                this.verify(&outcome.outputs, None, count.map(|n| n + 1), &looks)?;
                match count {
                    Some(count) => this.verify_companion(&outcome.outputs[0], count),
                    None => Ok(()),
                }
            },
        );

        // Split, in at most three parts.
        let every = count.map_or(1000, |n| n.div_ceil(3).max(1));
        let parts = count.map(|n| n.div_ceil(every) as usize);
        let looks: Vec<Look> = (0..parts.unwrap_or(0) as u32)
            .flat_map(|part| {
                let first = part * every;
                let last = (first + every).min(count.unwrap_or(0)) - 1;
                [
                    same(part as usize, 0, first),
                    same(part as usize, last - first, last),
                ]
            })
            .collect();
        let options = Options::new()
            .with("mode", "every")
            .with("every", i64::from(every));
        self.try_tool(
            ToolId::Split,
            vec![self.input()],
            options,
            self.when_rebuilt(),
            |this, outcome| {
                if let Some(parts) = parts
                    && parts != outcome.outputs.len()
                {
                    return Err(format!(
                        "{} parts instead of {parts}",
                        outcome.outputs.len()
                    ));
                }
                this.verify(&outcome.outputs, password, count, &looks)?;
                this.verify_protection(&outcome.outputs)
            },
        );

        // Organize: the pages backwards.
        match self.info.as_ref().map(DocInfo::page_count) {
            Some(pages) => {
                // Backwards, and the one that comes first also turned.
                let list: Vec<PageRef> = (0..pages)
                    .rev()
                    .map(|page| PageRef {
                        source: 0,
                        page,
                        rotate: if page == pages - 1 { 90 } else { 0 },
                    })
                    .collect();
                let looks: Vec<Look> = sample
                    .iter()
                    .map(|&p| {
                        let look = same(0, pages - 1 - p, p);
                        if p == pages - 1 {
                            self.turned(look)
                        } else {
                            look
                        }
                    })
                    .collect();
                self.try_tool(
                    ToolId::Organize,
                    vec![self.input()],
                    Options::new().with("pages", list),
                    self.when_rebuilt(),
                    |this, outcome| {
                        this.verify(&outcome.outputs, password, count, &looks)?;
                        this.verify_protection(&outcome.outputs)
                    },
                );
            }
            None => self.record(ToolId::Organize.as_str(), Status::NotApplicable),
        }

        // Extract the first and the last page.
        let last = count.unwrap_or(1).saturating_sub(1);
        let (range, pages) = if last == 0 {
            ("1".to_owned(), 1)
        } else {
            (format!("1,{}", last + 1), 2)
        };
        let mut looks = Vec::new();
        if count.is_some() {
            looks.push(same(0, 0, 0));
        }
        if last > 0 {
            looks.push(same(0, 1, last));
        }
        for separate in [false, true] {
            let looks: Vec<Look> = looks
                .iter()
                .enumerate()
                .map(|(index, look)| {
                    let (output, page) = if separate { (index, 0) } else { (0, look.page) };
                    same(output, page, look.original)
                })
                .collect();
            let options = Options::new()
                .with("pages", range.clone())
                .with("separate", separate);
            self.try_tool(
                ToolId::Extract,
                vec![self.input()],
                options,
                self.when_rebuilt(),
                |this, outcome| {
                    let files = if separate { pages } else { 1 };
                    if outcome.outputs.len() != files as usize {
                        return Err(format!(
                            "{} files instead of {files}",
                            outcome.outputs.len()
                        ));
                    }
                    this.verify(&outcome.outputs, password, count.map(|_| pages), &looks)?;
                    this.verify_protection(&outcome.outputs)
                },
            );
        }

        self.rotation(count, password, &sample);
        self.additions(count, password, &sample);

        // Compress at the recommended level.
        let looks: Vec<Look> = sample
            .iter()
            .map(|&p| Look {
                tolerance: pictures::COMPRESSED,
                ..same(0, p, p)
            })
            .collect();
        self.try_tool(
            ToolId::Compress,
            vec![self.input()],
            Options::new().with("level", "recommended"),
            Expect::Output,
            |this, outcome| {
                this.verify_compressed(outcome, password, count, &looks)?;
                this.verify_protection(&outcome.outputs)
            },
        );

        self.images();
        self.protection(count, encrypted, &sample);

        // Repair: of a damaged file, at least the pages the manifest says can be saved.
        let looks: Vec<Look> = sample.iter().map(|&p| same(0, p, p)).collect();
        // A damaged file must give at least what the manifest says, which is what `count` is
        // when the file opens.
        let pages = self.entry.pages.or(count);
        self.try_tool(
            ToolId::Repair,
            vec![self.input()],
            Options::new(),
            Expect::Output,
            |this, outcome| {
                this.verify(&outcome.outputs, password, pages, &looks)?;
                this.verify_protection(&outcome.outputs)
            },
        );
    }

    /// The comparison of a page that was turned.
    fn turned(&self, look: Look) -> Look {
        let upright_icons = self.entry.tags.iter().any(|tag| tag == UPRIGHT_ICONS);
        Look {
            turned: true,
            tolerance: if upright_icons {
                pictures::ICONS
            } else {
                pictures::TURNED
            },
            ..look
        }
    }

    /// Turns every page, then back: once turned the pages must look turned, and turned back
    /// they must look exactly as before.
    fn rotation(&mut self, count: Option<u32>, password: Option<&str>, sample: &[u32]) {
        let same = |p| Look {
            output: 0,
            page: p,
            original: p,
            turned: false,
            tolerance: pictures::SAME,
        };
        let turned: Vec<Look> = sample.iter().map(|&p| self.turned(same(p))).collect();
        let back: Vec<Look> = sample.iter().map(|&p| same(p)).collect();
        let (_keep, outputs) = self.try_tool(
            ToolId::Rotate,
            vec![self.input()],
            Options::new().with("angle", "90"),
            Expect::Output,
            |this, outcome| {
                this.verify(&outcome.outputs, password, count, &turned)?;
                this.verify_protection(&outcome.outputs)
            },
        );
        if let [rotated] = &outputs[..] {
            self.try_tool(
                ToolId::Rotate,
                vec![with_password(rotated, password)],
                Options::new().with("angle", "270"),
                Expect::Output,
                |this, outcome| this.verify(&outcome.outputs, password, count, &back),
            );
        }
    }

    /// PDF to images, and the images back to a PDF.
    fn images(&mut self) {
        let pages = self.info.as_ref().map(DocInfo::page_count);
        let mut images = None;
        if pages.is_some_and(|pages| pages > MOST_PAGES_TO_IMAGES) {
            self.record(ToolId::PdfToImages.as_str(), Status::NotApplicable);
        } else {
            images = Some(self.try_tool(
                ToolId::PdfToImages,
                vec![self.input()],
                Options::new().with("mode", "pages").with("dpi", "150"),
                Expect::Output,
                |this, outcome| this.verify_pages_as_images(&outcome.outputs),
            ));
        }

        // The pictures inside the document, when it has any.
        let tagged = |name: &str| self.entry.tags.iter().any(|tag| tag == name);
        let embedded = Expect::OutputOr(if tagged("damaged-image") {
            ErrorCode::DamagedImage
        } else if tagged("inline-image") {
            // Pictures written inside the drawing instructions are not extracted.
            ErrorCode::UnsupportedPdf
        } else {
            ErrorCode::NoImages
        });
        self.try_tool(
            ToolId::PdfToImages,
            vec![self.input()],
            Options::new().with("mode", "embedded"),
            embedded,
            |_, outcome| {
                if outcome.outputs.is_empty() {
                    return Err("no result and no reason".into());
                }
                for (index, path) in outcome.outputs.iter().enumerate() {
                    read_image(path, index)?;
                }
                Ok(())
            },
        );

        let pictures: Vec<PathBuf> = images
            .as_ref()
            .map(|(_, outputs)| outputs.iter().take(3).cloned().collect())
            .unwrap_or_default();
        if pictures.is_empty() || !pictures.iter().all(|path| path.is_file()) {
            self.record(ToolId::ImagesToPdf.as_str(), Status::NotApplicable);
            return;
        }
        self.try_tool(
            ToolId::ImagesToPdf,
            pictures.iter().map(InputFile::new).collect(),
            Options::new().with("page-size", "image"),
            Expect::Output,
            |this, outcome| this.verify_images_as_pages(&outcome.outputs, &pictures),
        );
    }

    /// Protect and remove the password, on the original and on a protected copy.
    fn protection(&mut self, count: Option<u32>, encrypted: bool, sample: &[u32]) {
        let looks: Vec<Look> = sample
            .iter()
            .map(|&p| Look {
                output: 0,
                page: p,
                original: p,
                turned: false,
                tolerance: pictures::SAME,
            })
            .collect();
        let unlocked = |this: &mut Self, outcome: &FileOutcome| {
            this.verify(&outcome.outputs, None, count, &looks)?;
            let info = this.engine.inspect(&InputFile::new(&outcome.outputs[0]));
            match info {
                Ok(info) if info.encrypted || info.restricted => {
                    Err("the result is still protected".into())
                }
                _ => Ok(()),
            }
        };
        let expect = if encrypted {
            Expect::Output
        } else {
            Expect::Refusal(ErrorCode::NotProtected)
        };
        self.try_tool(
            ToolId::Unlock,
            vec![self.input()],
            Options::new(),
            expect,
            unlocked,
        );

        let expect = if encrypted {
            Expect::Refusal(ErrorCode::AlreadyProtected)
        } else {
            Expect::Output
        };
        let options = Options::new().with("new-password", pdfapp_core::Secret::new(NEW_PASSWORD));
        let (_keep, outputs) = self.try_tool(
            ToolId::Protect,
            vec![self.input()],
            options,
            expect,
            |this, outcome| {
                this.verify(&outcome.outputs, Some(NEW_PASSWORD), count, &looks)?;
                match this.engine.inspect(&InputFile::new(&outcome.outputs[0])) {
                    Err(e) if e.code == ErrorCode::PasswordRequired => Ok(()),
                    _ => Err("the result opens without the new password".into()),
                }
            },
        );
        if let [protected] = &outputs[..]
            && !encrypted
        {
            self.try_tool(
                ToolId::Unlock,
                vec![with_password(protected, Some(NEW_PASSWORD))],
                Options::new(),
                Expect::Output,
                unlocked,
            );
        }
    }
}

fn with_password(path: &Path, password: Option<&str>) -> InputFile {
    let input = InputFile::new(path);
    match password {
        Some(password) => input.with_password(password),
        None => input,
    }
}

fn engine(program: &Path, limit: Duration) -> Result<Engine, String> {
    let mut config = EngineConfig::new(program);
    // Two, so that the tools that divide their pages do so.
    config.max_workers = Some(2);
    config.lang = Lang::En;
    config.query_timeout = limit;
    config.page_timeout = limit;
    Engine::new(config).map_err(|e| symptom(&e))
}

fn read_image(path: &Path, index: usize) -> Result<Bitmap, String> {
    let number = index + 1;
    let bytes = fs::read(path).map_err(|e| format!("image {number} cannot be read: {e}"))?;
    pictures::decode(&bytes).map_err(|e| format!("image {number} cannot be decoded: {e}"))
}

/// Images to PDF and compression do not depend on the corpus alone: they are always tried on
/// made documents, whose right result is known.
fn made_samples(shared: &Shared, program: &Path) -> Result<(), String> {
    let engine = engine(program, shared.limit)?;
    let folder = tempfile::tempdir().map_err(|e| e.to_string())?;
    let mut images = Vec::new();
    for (name, width, height) in [("wide.png", 640, 360), ("tall.png", 300, 900)] {
        let rgb: Vec<u8> = (0..width * height)
            .flat_map(|i| [(i % width % 200) as u8, (i / width % 200) as u8, 160])
            .collect();
        let path = folder.path().join(name);
        fs::write(&path, pictures::png(width, height, &rgb)).map_err(|e| e.to_string())?;
        images.push(path);
    }
    protected_samples(shared, &engine, folder.path())?;
    let scan = folder.path().join("scan-300-dpi.pdf");
    fs::write(&scan, inputs::scanned_page()).map_err(|e| e.to_string())?;
    let entry = Entry {
        name: "(made scan at 300 dpi)".into(),
        url: String::new(),
        sha256: crate::pdfium::sha256_hex(&fs::read(&scan).map_err(|e| e.to_string())?),
        bytes: 0,
        tags: vec![COMPRESSIBLE.into()],
        pages: Some(1),
        password: None,
        corrupt: false,
        damaged: false,
        unsupported: None,
        known_limit: None,
    };
    let mut subject = Subject::new(shared, &engine, &entry, scan);
    subject.open();
    let looks = [Look {
        output: 0,
        page: 0,
        original: 0,
        turned: false,
        tolerance: pictures::COMPRESSED,
    }];
    subject.try_tool(
        ToolId::Compress,
        vec![subject.input()],
        Options::new().with("level", "recommended"),
        Expect::Output,
        |this, outcome| this.verify_compressed(outcome, None, Some(1), &looks),
    );

    subject.try_tool(
        ToolId::ImagesToPdf,
        images.iter().map(InputFile::new).collect(),
        Options::new().with("page-size", "image"),
        Expect::Output,
        |this, outcome| this.verify_images_as_pages(&outcome.outputs, &images),
    );
    // On A4 pages the picture is centred and keeps its proportions.
    subject.try_tool(
        ToolId::ImagesToPdf,
        images.iter().map(InputFile::new).collect(),
        Options::new(),
        Expect::Output,
        |this, outcome| {
            this.verify(&outcome.outputs, None, Some(2), &[])?;
            for (index, path) in images.iter().enumerate() {
                let image = read_image(path, index)?;
                let page = this
                    .engine
                    .render(&InputFile::new(&outcome.outputs[0]), index as u32, DRAWN)
                    .map_err(|e| format!("a result cannot be drawn: {}", symptom(&e)))?;
                let shown = pictures::drawn_part(&page)
                    .ok_or_else(|| format!("page {} is white", index + 1))?;
                let shape = |b: &Bitmap| b.width as f32 / b.height as f32;
                if (shape(&shown) / shape(&image) - 1.0).abs() > 0.02 {
                    return Err(format!("page {} distorts the image", index + 1));
                }
                let image = pictures::resized(&image, shown.width, shown.height);
                if let Some(why) = pictures::difference(&image, &shown, pictures::COMPRESSED) {
                    return Err(format!("page {} {why}", index + 1));
                }
            }
            Ok(())
        },
    );
    Ok(())
}

/// The corpus has only one page long protected files: a longer one, with a password and with
/// restrictions only, goes through every tool too.
fn protected_samples(shared: &Shared, engine: &Engine, folder: &Path) -> Result<(), String> {
    let builder = (0..7).fold(PdfBuilder::new(), |builder, n| {
        let bar = format!("{} {} 200 20 re f", 40 + n * 40, 700 - n * 90);
        builder.page(Page::new(format!("page {}", n + 1)).draw(&bar))
    });
    let plain = builder.build();
    for (name, user) in [
        ("(made file with a password)", Some("corpus-user")),
        ("(made file with restrictions)", None),
    ] {
        let bytes = encrypt(
            &plain,
            user.unwrap_or(""),
            "corpus-owner",
            Permissions::None,
        );
        let path = folder.join(format!("{}.pdf", user.map_or("restricted", |_| "locked")));
        fs::write(&path, &bytes).map_err(|e| e.to_string())?;
        let entry = Entry {
            name: name.into(),
            url: String::new(),
            sha256: crate::pdfium::sha256_hex(&bytes),
            bytes: 0,
            tags: Vec::new(),
            pages: Some(7),
            password: user.map(str::to_owned),
            corrupt: false,
            damaged: false,
            unsupported: None,
            known_limit: None,
        };
        let mut subject = Subject::new(shared, engine, &entry, path);
        subject.open();
        subject.draw();
        subject.run_tools();
    }
    Ok(())
}

pub fn run(args: &[&str]) -> Result<(), String> {
    let settings = settings(args)?;
    let folder = corpus::folder();
    let mut entries = corpus::manifest()?;
    entries.retain(|entry| {
        settings
            .only
            .as_ref()
            .is_none_or(|only| entry.name.contains(only.as_str()))
    });
    if entries.is_empty() {
        return Err("no file of the corpus has that in its name".into());
    }
    for entry in &entries {
        if !corpus::is_intact(&folder.join(&entry.name), &entry.sha256) {
            return Err(format!(
                "corpus/{} is missing or different: run cargo xtask corpus",
                entry.name
            ));
        }
    }
    // The harness runs again as a child whose temporary folder is its own, so that anything a
    // worker leaves in the system's one can be seen.
    let Some(program) = std::env::var_os(WORKER).map(PathBuf::from) else {
        return isolated(args, &worker::build()?);
    };
    if settings.pages {
        return list_pages(&entries, &engine(&program, settings.limit)?);
    }

    let start = Instant::now();
    let listing = files_in(&folder);
    let scratch = tempfile::tempdir().map_err(|e| e.to_string())?;
    let companion = scratch.path().join("companion.pdf");
    fs::write(&companion, pdfapp_testkit::numbered(1)).map_err(|e| e.to_string())?;
    let shared = Shared {
        records: Mutex::new(Vec::new()),
        inherited: Mutex::new(BTreeSet::new()),
        limit: settings.limit,
        companion,
        limits: entries
            .iter()
            .filter_map(|e| Some((e.name.clone(), e.known_limit.as_ref()?.why.clone())))
            .collect(),
        checker: check::check,
    };

    // The largest first, so that the last ones to finish are quick.
    entries.sort_by_key(|entry| std::cmp::Reverse(entry.bytes));
    let queue = Mutex::new(entries.iter());
    let jobs = settings.jobs.min(entries.len());
    thread::scope(|scope| -> Result<(), String> {
        for _ in 0..jobs {
            let engine = engine(&program, settings.limit)?;
            let (shared, queue, folder, program) = (&shared, &queue, &folder, &program);
            scope.spawn(move || {
                loop {
                    let Some(entry) = queue.lock().expect("no panic holds it").next() else {
                        break;
                    };
                    let path = folder.join(&entry.name);
                    let impatient = (entry.never_drawn())
                        .then(|| self::engine(program, shared.limit.min(ENDLESS)));
                    let engine = match &impatient {
                        Some(Ok(impatient)) => impatient,
                        Some(Err(why)) => {
                            shared.record("(all)", &entry.name, Status::Failed(why.clone()));
                            continue;
                        }
                        None => &engine,
                    };
                    let mut subject = Subject::new(shared, engine, entry, path);
                    subject.open();
                    subject.draw();
                    subject.areas();
                    subject.run_tools();
                }
            });
        }
        Ok(())
    })?;
    made_samples(&shared, &program)?;
    if files_in(&folder) != listing {
        shared.record(
            "(all)",
            "corpus/",
            Status::Failed("files appeared or disappeared beside the originals".into()),
        );
    }

    let failed = report(&shared, entries.len(), start.elapsed());
    if failed == 0 {
        Ok(())
    } else {
        Err(format!("{failed} failures"))
    }
}

/// Set in the child that does the work, with the worker to use.
const WORKER: &str = "PDFAPP_CORPUS_WORKER";

/// Runs the harness with a temporary folder that must be empty at the end.
fn isolated(args: &[&str], program: &Path) -> Result<(), String> {
    let temporary = tempfile::tempdir().map_err(|e| e.to_string())?;
    let status = Command::new(std::env::current_exe().map_err(|e| e.to_string())?)
        .arg("corpus-test")
        .args(args)
        .env(WORKER, program)
        // Unix, then Windows.
        .env("TMPDIR", temporary.path())
        .env("TMP", temporary.path())
        .env("TEMP", temporary.path())
        .status()
        .map_err(|e| format!("cannot start the harness: {e}"))?;
    let left = left_in(temporary.path())?;
    if !left.is_empty() {
        return Err(format!(
            "left in the system temporary folder: {}",
            left.join(", ")
        ));
    }
    if status.success() {
        Ok(())
    } else {
        Err("the corpus test failed".into())
    }
}

/// The names of what is in a folder.
fn left_in(folder: &Path) -> Result<Vec<String>, String> {
    let entries = fs::read_dir(folder).map_err(|e| e.to_string())?;
    Ok(entries
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect())
}

/// What the corpus says about itself, to fill in the manifest when files are added.
fn list_pages(entries: &[Entry], engine: &Engine) -> Result<(), String> {
    for entry in entries {
        let path = corpus::folder().join(&entry.name);
        match engine.inspect(&with_password(&path, entry.password.as_deref())) {
            Ok(info) => println!(
                "{}\t{}\t{}",
                entry.name,
                info.page_count(),
                [(info.encrypted, "encrypted"), (info.damaged, "damaged")]
                    .iter()
                    .filter_map(|&(holds, word)| holds.then_some(word))
                    .collect::<Vec<_>>()
                    .join(" ")
            ),
            Err(error) => println!("{}\t-\t{}", entry.name, symptom(&error)),
        }
    }
    Ok(())
}

/// Prints the table and returns the number of failures.
fn report(shared: &Shared, files: usize, took: Duration) -> usize {
    let records = shared.records.lock().expect("no panic holds it");
    let mut table: BTreeMap<&str, [usize; 6]> = BTreeMap::new();
    for record in records.iter() {
        let column = match record.status {
            Status::Passed => 0,
            Status::Refused => 1,
            Status::NotImplemented => 2,
            Status::NotApplicable => 3,
            Status::Known => 4,
            Status::Failed(_) => 5,
        };
        table.entry(record.tool).or_default()[column] += 1;
    }
    println!(
        "{:<14} {:>6} {:>8} {:>13} {:>5} {:>6} {:>7}",
        "tool", "passed", "refused", "unimplemented", "n/a", "known", "FAILED"
    );
    let order = ["inspect", "render"]
        .into_iter()
        .chain(all_tools().map(|spec| spec.id.as_str()))
        .chain(["(all)"]);
    for tool in order {
        if let Some([passed, refused, unimplemented, na, known, failed]) = table.get(tool) {
            println!(
                "{tool:<14} {passed:>6} {refused:>8} {unimplemented:>13} {na:>5} {known:>6} \
                 {failed:>7}"
            );
        }
    }
    let missing: Vec<&str> = table
        .iter()
        .filter(|(_, row)| row[2] > 0)
        .map(|(tool, _)| *tool)
        .collect();
    if !missing.is_empty() {
        println!("\nSkipped, not implemented yet: {}", missing.join(", "));
    }
    let inherited = shared.inherited.lock().expect("no panic holds it");
    if !inherited.is_empty() {
        println!(
            "\nResults that fail qpdf's check like their original, not counted: {}",
            inherited.iter().cloned().collect::<Vec<_>>().join(", ")
        );
    }
    let known: BTreeSet<&str> = records
        .iter()
        .filter(|record| record.status == Status::Known)
        .map(|record| record.file.as_str())
        .collect();
    if !known.is_empty() {
        println!("\nKnown limits, tried and still failing:");
        for file in known {
            let why = shared.limits.get(file).map_or("", String::as_str);
            println!("  {file}  {why}");
        }
    }
    if poppler("pdftoppm").is_none() {
        println!("\nPoppler is not installed: the edited pages were drawn only by PDFium.");
    }
    // One line for each thing wrong with a file, with all the tools that show it.
    let mut failures: BTreeMap<(&str, &str), BTreeSet<&str>> = BTreeMap::new();
    let mut count = 0;
    for record in records.iter() {
        if let Status::Failed(why) = &record.status {
            let key = (record.file.as_str(), why.as_str());
            failures.entry(key).or_default().insert(record.tool);
            count += 1;
        }
    }
    if !failures.is_empty() {
        println!("\nFailures:");
        for ((file, why), tools) in &failures {
            let tools: Vec<&str> = tools.iter().copied().collect();
            println!("  {file}  [{}]  {why}", tools.join(" "));
        }
    }
    println!("\n{files} files in {:.0}s", took.as_secs_f64());
    count
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::corpus::KnownLimit;

    fn error(code: ErrorCode) -> PdfError {
        PdfError::new(code, "detail")
    }

    fn judged(code: Option<ErrorCode>, expect: Expect, corrupt: bool) -> Option<Status> {
        let error = code.map(error);
        judge(
            ToolId::Merge,
            &[ToolId::Merge],
            error.as_ref(),
            expect,
            corrupt,
        )
    }

    #[test]
    fn a_limit_in_drawing_says_nothing_about_what_does_not_draw() {
        let mut entry = corpus::manifest()
            .unwrap()
            .into_iter()
            .find(Entry::never_drawn)
            .expect("the file whose page never ends");
        let timed_out = error(ErrorCode::PageTimedOut);
        for tool in ["render", "pdf-to-images"] {
            let known = judge_known_limit(&entry, tool, Some(&timed_out));
            assert_eq!(known, Some(Status::Known), "{tool}");
            let works = judge_known_limit(&entry, tool, None);
            assert!(matches!(works, Some(Status::Failed(_))), "{tool}");
        }
        for tool in ["inspect", "compress"] {
            assert_eq!(judge_known_limit(&entry, tool, None), None, "{tool}");
        }
        entry.known_limit = None;
        assert!(!entry.never_drawn());
    }

    #[test]
    fn a_crash_or_a_hang_is_a_failure_even_on_a_damaged_file() {
        for code in [
            ErrorCode::WorkerCrashed,
            ErrorCode::TimedOut,
            ErrorCode::WorkerUnavailable,
        ] {
            let status = judged(Some(code), Expect::Output, true);
            assert!(matches!(status, Some(Status::Failed(_))), "{code:?}");
        }
    }

    #[test]
    fn a_clear_error_is_right_only_where_expected() {
        let damaged = Some(ErrorCode::DamagedPdf);
        assert_eq!(judged(damaged, Expect::Output, true), Some(Status::Refused));
        assert!(matches!(
            judged(damaged, Expect::Output, false),
            Some(Status::Failed(_))
        ));
        assert_eq!(
            judged(
                Some(ErrorCode::NoImages),
                Expect::OutputOr(ErrorCode::NoImages),
                false
            ),
            Some(Status::Refused)
        );
        assert_eq!(judged(None, Expect::Output, false), None);
        assert!(matches!(
            judged(None, Expect::Refusal(ErrorCode::NotProtected), false),
            Some(Status::Failed(_))
        ));
    }

    #[test]
    fn not_implemented_is_right_only_for_the_tools_still_missing() {
        let todo = error(ErrorCode::NotImplemented);
        let status =
            |missing: &[ToolId]| judge(ToolId::Merge, missing, Some(&todo), Expect::Output, false);
        assert_eq!(status(&[ToolId::Merge]), Some(Status::NotImplemented));
        assert!(matches!(status(&[ToolId::Split]), Some(Status::Failed(_))));
    }

    /// The harness looking at results made up by the test, with the real worker.
    struct Bench {
        folder: tempfile::TempDir,
        shared: Shared,
        engine: Engine,
        entry: Entry,
    }

    fn trusted_check(path: &Path, _: Option<&str>, _: Duration) -> Result<(), String> {
        qpdf::QPdf::read(path)
            .and_then(|pdf| pdf.check_pdf())
            .map_err(|e| e.to_string())
    }

    /// Three sparse pages that are not alike.
    fn pages() -> [Page; 3] {
        let bar = |x, y| Page::new("").draw(&format!("{x} {y} 180 14 re f"));
        [bar(60, 760), bar(300, 420), bar(120, 140)]
    }

    impl Bench {
        fn new() -> Bench {
            // This test is somewhere under <target>/<profile>, the worker directly in it.
            let test = std::env::current_exe().unwrap();
            let name = format!("pdfapp-worker{}", std::env::consts::EXE_SUFFIX);
            let program = test
                .ancestors()
                .map(|folder| folder.join(&name))
                .find(|path| path.is_file())
                .expect(
                    "the worker is not built: run cargo build -p pdfapp-worker, \
                     or cargo test --workspace",
                );
            let folder = tempfile::tempdir().unwrap();
            let entry = Entry {
                name: "original.pdf".into(),
                url: String::new(),
                sha256: String::new(),
                bytes: 0,
                tags: vec![COMPRESSIBLE.into()],
                pages: Some(3),
                password: None,
                corrupt: false,
                damaged: false,
                unsupported: None,
                known_limit: None,
            };
            let shared = Shared {
                records: Mutex::new(Vec::new()),
                inherited: Mutex::new(BTreeSet::new()),
                limit: Duration::from_secs(30),
                companion: PathBuf::new(),
                limits: BTreeMap::new(),
                checker: trusted_check,
            };
            let bench = Bench {
                engine: engine(&program, shared.limit).unwrap(),
                folder,
                shared,
                entry,
            };
            bench.document("original.pdf", &[0, 1, 2]);
            bench
        }

        /// A document with these pages of the original; `None` is not among them: 3 is blank.
        fn document(&self, name: &str, chosen: &[usize]) -> PathBuf {
            let builder = chosen.iter().fold(PdfBuilder::new(), |builder, &n| {
                let page = pages().get(n).cloned().unwrap_or_else(|| Page::new(""));
                builder.page(page)
            });
            let path = self.folder.path().join(name);
            fs::write(&path, builder.build()).unwrap();
            path
        }

        fn subject(&self) -> Subject<'_> {
            let path = self.folder.path().join("original.pdf");
            let mut subject = Subject::new(&self.shared, &self.engine, &self.entry, path);
            subject.open();
            subject
        }

        fn image(&self, name: &str, page: Option<u32>) -> PathBuf {
            let mut bitmap = self
                .engine
                .render(
                    &InputFile::new(self.folder.path().join("original.pdf")),
                    page.unwrap_or(0),
                    1754,
                )
                .unwrap();
            if page.is_none() {
                bitmap.rgba.fill(255);
            }
            let rgb: Vec<u8> = bitmap
                .rgba
                .chunks(4)
                .flat_map(|p| p[..3].to_vec())
                .collect();
            let path = self.folder.path().join(name);
            fs::write(&path, pictures::png(bitmap.width, bitmap.height, &rgb)).unwrap();
            path
        }
    }

    fn look(page: u32, original: u32) -> Look {
        Look {
            output: 0,
            page,
            original,
            turned: false,
            tolerance: pictures::SAME,
        }
    }

    #[test]
    fn made_up_wrong_documents_are_caught() {
        let bench = Bench::new();
        let mut subject = bench.subject();
        let looks = [look(0, 0), look(1, 1), look(2, 2)];
        let mut verify = |outputs: &[PathBuf]| subject.verify(outputs, None, Some(3), &looks);

        let right = bench.document("right.pdf", &[0, 1, 2]);
        verify(&[right]).unwrap();
        for (name, chosen, says) in [
            ("blank.pdf", &[0, 3, 2][..], "page 2 looks different"),
            ("swapped.pdf", &[1, 0, 2][..], "looks different"),
            ("short.pdf", &[0, 1][..], "2 pages instead of 3"),
        ] {
            let why = verify(&[bench.document(name, chosen)]).unwrap_err();
            assert!(why.contains(says), "{name}: {why}");
        }
        let gone = bench.folder.path().join("gone.pdf");
        assert!(verify(&[gone]).is_err());
        assert!(verify(&[]).is_err());

        // A part whose original page nothing has drawn yet is drawn, not skipped.
        let other = bench.document("other.pdf", &[0]);
        let why = subject
            .verify(&[other], None, Some(1), &[look(0, 2)])
            .unwrap_err();
        assert!(why.contains("page 3 looks different"), "{why}");
        // An original page that cannot be drawn is a failure.
        let right = bench.folder.path().join("right.pdf");
        assert!(subject.verify(&[right], None, None, &[look(0, 7)]).is_err());
    }

    #[test]
    fn made_up_wrong_images_are_caught() {
        let bench = Bench::new();
        let mut subject = bench.subject();
        let pages: Vec<PathBuf> = (0..3)
            .map(|n| bench.image(&format!("{n}.png"), Some(n)))
            .collect();
        subject.verify_pages_as_images(&pages).unwrap();

        let with = |index: usize, path: PathBuf| {
            let mut wrong = pages.clone();
            wrong[index] = path;
            wrong
        };
        let blank = bench.image("blank.png", None);
        let broken = bench.folder.path().join("broken.png");
        fs::write(&broken, &fs::read(&pages[1]).unwrap()[..100]).unwrap();
        for wrong in [
            with(1, blank),
            with(1, pages[2].clone()),
            with(2, bench.folder.path().join("gone.png")),
            with(1, broken),
            pages[..2].to_vec(),
        ] {
            assert!(subject.verify_pages_as_images(&wrong).is_err(), "{wrong:?}");
        }

        // The same pictures, as the pages of a PDF made from them.
        let right = bench.document("right.pdf", &[0, 1, 2]);
        subject
            .verify_images_as_pages(std::slice::from_ref(&right), &pages)
            .unwrap();
        for chosen in [&[0, 3, 2][..], &[1, 0, 2], &[0, 1]] {
            let wrong = bench.document("wrong.pdf", chosen);
            assert!(
                subject.verify_images_as_pages(&[wrong], &pages).is_err(),
                "{chosen:?}"
            );
        }
    }

    #[test]
    fn damage_must_be_told_and_only_when_there() {
        let mut entry = Bench::new().entry;
        let told = [Notice::OriginalDamaged];
        let check = |entry: &Entry, tool, notices: &[Notice]| check_damage(entry, tool, notices);
        assert!(check(&entry, ToolId::Rotate, &[]).is_ok());
        assert!(check(&entry, ToolId::Rotate, &told).is_err());
        entry.damaged = true;
        assert!(check(&entry, ToolId::Rotate, &told).is_ok());
        assert!(check(&entry, ToolId::Rotate, &[]).is_err());
        assert!(check(&entry, ToolId::Repair, &[Notice::PagesRecovered(3)]).is_ok());
        assert!(check(&entry, ToolId::Rotate, &[Notice::PagesRecovered(3)]).is_err());
    }

    #[test]
    fn a_known_limit_must_still_be_one() {
        let mut entry = Bench::new().entry;
        let judge = |entry: &Entry, code: Option<ErrorCode>| {
            judge_known_limit(entry, "rotate", code.map(error).as_ref())
        };
        assert_eq!(judge(&entry, None), None);
        entry.known_limit = Some(KnownLimit {
            why: "a test".into(),
            errors: vec!["damaged-pdf".into()],
            except: vec!["pdf-to-images".into()],
            drawing: false,
        });
        assert_eq!(judge_known_limit(&entry, "pdf-to-images", None), None);
        assert_eq!(
            judge(&entry, Some(ErrorCode::DamagedPdf)),
            Some(Status::Known)
        );
        for code in [None, Some(ErrorCode::WorkerCrashed)] {
            assert!(matches!(judge(&entry, code), Some(Status::Failed(_))));
        }
    }

    #[test]
    fn a_result_that_lost_its_protection_is_caught() {
        let mut bench = Bench::new();
        bench.entry.password = Some("secret".into());
        let plain = fs::read(bench.folder.path().join("original.pdf")).unwrap();
        let locked = encrypt(&plain, "secret", "owner", Permissions::All);
        fs::write(bench.folder.path().join("original.pdf"), &locked).unwrap();
        let mut subject = bench.subject();
        let kept = bench.folder.path().join("kept.pdf");
        fs::write(&kept, locked).unwrap();
        subject.verify_protection(&[kept]).unwrap();
        let lost = bench.document("lost.pdf", &[0, 1, 2]);
        assert!(subject.verify_protection(&[lost]).is_err());
    }

    #[test]
    fn giving_up_on_a_file_that_can_be_compressed_is_caught() {
        let bench = Bench::new();
        let mut subject = bench.subject();
        let outcome = FileOutcome {
            inputs: Vec::new(),
            outputs: Vec::new(),
            error: None,
            notices: vec![Notice::AlreadySmall],
            bytes_before: 100,
            bytes_after: 0,
        };
        assert!(
            subject
                .verify_compressed(&outcome, None, Some(3), &[])
                .is_err()
        );
    }

    #[test]
    fn leftovers_are_found_however_deep() {
        let folder = tempfile::tempdir().unwrap();
        assert!(files_in(folder.path()).is_empty());
        fs::create_dir_all(folder.path().join(".staging/empty")).unwrap();
        fs::write(folder.path().join("out.pdf"), "x").unwrap();
        assert_eq!(files_in(folder.path()).len(), 2);
    }

    #[test]
    fn the_settings_are_read() {
        let read = settings(&["--only", "arabic", "--jobs", "2", "--limit", "5"]).unwrap();
        assert_eq!(read.only.as_deref(), Some("arabic"));
        assert_eq!((read.jobs, read.limit.as_secs()), (2, 5));
        assert!(settings(&["--jobs", "0"]).is_err());
        assert!(settings(&["--jobs"]).is_err());
        assert!(settings(&["everything"]).is_err());
    }
}
