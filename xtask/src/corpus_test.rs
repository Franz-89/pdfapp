//! Runs every tool over every file of the corpus, through the engine as an interface would, and
//! checks the results. xtask never reads a corpus file as a PDF: the workers do, and so does the
//! sacrificial process of [`check`](crate::check).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use pdfapp_core::{
    Bitmap, DocInfo, Engine, EngineConfig, ErrorCode, FileOutcome, InputFile, JobEvent, JobSpec,
    Lang, Notice, Options, PageRef, PdfError, ToolId, tools,
};

use crate::corpus::{self, Entry};
use crate::{check, pictures, worker};

const USAGE: &str = "Usage: cargo xtask corpus-test [--only <part of a name>] [--jobs <n>] \
                     [--limit <seconds>] [--pages]";

/// The password the harness protects files with.
const NEW_PASSWORD: &str = "corpus-secret";

/// Drawing every page of a longer document takes minutes and tells nothing new.
const MOST_PAGES_TO_IMAGES: u32 = 150;

/// Longest side of the pages compared.
const DRAWN: u32 = 800;

/// What a tool may say about a damaged file.
const CLEAN: &[ErrorCode] = &[
    ErrorCode::NotAPdf,
    ErrorCode::DamagedPdf,
    ErrorCode::UnsupportedPdf,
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
    Failed(String),
}

/// What a job should do.
#[derive(Clone, Copy)]
enum Expect {
    Output,
    /// Also right to say there is nothing to do.
    OutputOr(ErrorCode),
    Refusal(ErrorCode),
}

/// Judges how a job ended. `None` when there are results to look at.
fn judge(error: Option<&PdfError>, expect: Expect, corrupt: bool) -> Option<Status> {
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
    Some(if code == ErrorCode::NotImplemented {
        Status::NotImplemented
    } else if expected || (corrupt && CLEAN.contains(&code)) {
        Status::Refused
    } else {
        Status::Failed(symptom(error))
    })
}

fn symptom(error: &PdfError) -> String {
    let detail: String = error.detail.chars().take(160).collect();
    format!("{}: {}", error.code.as_str(), detail.replace('\n', " "))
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
    drawn: HashMap<u32, Option<Bitmap>>,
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

impl Subject<'_> {
    fn input(&self) -> InputFile {
        with_password(&self.path, self.entry.password.as_deref())
    }

    /// The page count, only for files where it can be relied on.
    fn count(&self) -> Option<u32> {
        let info = self.info.as_ref()?;
        (!self.entry.corrupt).then(|| info.page_count())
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
        let status = match self.engine.inspect(&self.input()) {
            Ok(info) => {
                let found = info.page_count();
                self.info = Some(info);
                match self.entry.pages {
                    Some(pages) if pages != found && !self.entry.corrupt => {
                        Status::Failed(format!("{found} pages instead of {pages}"))
                    }
                    _ => Status::Passed,
                }
            }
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

    /// Draws the original pages that results are compared with.
    fn draw(&mut self) {
        let Some(info) = &self.info else {
            return;
        };
        let mut pages: BTreeSet<u32> = self.sample().into_iter().collect();
        pages.insert(0);
        pages.retain(|&page| page < info.page_count());
        let mut status = Status::Passed;
        for page in pages {
            let bitmap = match self.engine.render(&self.input(), page, DRAWN) {
                Ok(bitmap) => Some(bitmap),
                Err(e) => {
                    status = if self.entry.corrupt && CLEAN.contains(&e.code) {
                        Status::Refused
                    } else {
                        Status::Failed(format!("page {}: {}", page + 1, symptom(&e)))
                    };
                    None
                }
            };
            self.drawn.insert(page, bitmap);
        }
        self.record("render", status);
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
                match judge(outcome.error.as_ref(), expect, self.entry.corrupt) {
                    Some(status) => status,
                    None => match inspect(self, &outcome) {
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
        for look in looks {
            let Some(Some(original)) = self.drawn.get(&look.original) else {
                continue;
            };
            let Some(output) = outputs.get(look.output) else {
                return Err(format!("there is no result number {}", look.output + 1));
            };
            let drawn = self
                .engine
                .render(&with_password(output, password), look.page, DRAWN)
                .map_err(|e| format!("a result cannot be drawn: {}", symptom(&e)))?;
            let turned;
            let original = if look.turned {
                turned = pictures::turned(original);
                &turned
            } else {
                original
            };
            if let Some(why) = pictures::difference(original, &drawn, look.tolerance) {
                return Err(format!("page {} {why}", look.original + 1));
            }
        }
        Ok(())
    }

    fn check_pdf(&mut self, output: &Path, password: Option<&str>) -> Result<(), String> {
        let limit = self.shared.limit;
        let Err(why) = check::check(output, password, limit) else {
            return Ok(());
        };
        let password = self.entry.password.as_deref();
        let original = *self
            .original_passes
            .get_or_insert_with(|| check::check(&self.path, password, limit).is_ok());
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
            Expect::Output,
            |this, outcome| this.verify(&outcome.outputs, None, count.map(|n| n + 1), &looks),
        );

        // Split, in at most three parts.
        let every = count.map_or(1000, |n| n.div_ceil(3).max(1));
        let parts = count.map(|n| n.div_ceil(every) as usize);
        let looks: Vec<Look> = (0..parts.unwrap_or(0))
            .map(|part| same(part, 0, part as u32 * every))
            .collect();
        let options = Options::new()
            .with("mode", "every")
            .with("every", i64::from(every));
        self.try_tool(
            ToolId::Split,
            vec![self.input()],
            options,
            Expect::Output,
            |this, outcome| {
                if let Some(parts) = parts
                    && parts != outcome.outputs.len()
                {
                    return Err(format!(
                        "{} parts instead of {parts}",
                        outcome.outputs.len()
                    ));
                }
                this.verify(&outcome.outputs, password, count, &looks)
            },
        );

        // Organize: the pages backwards.
        match self.info.as_ref().map(DocInfo::page_count) {
            Some(pages) => {
                let list: Vec<PageRef> = (0..pages)
                    .rev()
                    .map(|page| PageRef {
                        source: 0,
                        page,
                        rotate: 0,
                    })
                    .collect();
                let looks: Vec<Look> = sample.iter().map(|&p| same(0, pages - 1 - p, p)).collect();
                self.try_tool(
                    ToolId::Organize,
                    vec![self.input()],
                    Options::new().with("pages", list),
                    Expect::Output,
                    |this, outcome| this.verify(&outcome.outputs, password, count, &looks),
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
        let mut looks = vec![same(0, 0, 0)];
        if last > 0 {
            looks.push(same(0, 1, last));
        }
        self.try_tool(
            ToolId::Extract,
            vec![self.input()],
            Options::new().with("pages", range),
            Expect::Output,
            |this, outcome| this.verify(&outcome.outputs, password, count.map(|_| pages), &looks),
        );

        // Rotate every page.
        let looks: Vec<Look> = sample
            .iter()
            .map(|&p| Look {
                turned: true,
                ..same(0, p, p)
            })
            .collect();
        self.try_tool(
            ToolId::Rotate,
            vec![self.input()],
            Options::new().with("angle", "90"),
            Expect::Output,
            |this, outcome| this.verify(&outcome.outputs, password, count, &looks),
        );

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
                if outcome.outputs.is_empty() && outcome.notices.contains(&Notice::AlreadySmall) {
                    return Ok(());
                }
                if outcome.bytes_after >= outcome.bytes_before {
                    return Err(format!(
                        "the result is not smaller: {} bytes from {}",
                        outcome.bytes_after, outcome.bytes_before
                    ));
                }
                this.verify(&outcome.outputs, password, count, &looks)
            },
        );

        self.images(count);
        self.protection(count, encrypted, &sample);

        // Repair.
        let looks: Vec<Look> = sample.iter().map(|&p| same(0, p, p)).collect();
        self.try_tool(
            ToolId::Repair,
            vec![self.input()],
            Options::new(),
            Expect::Output,
            |this, outcome| this.verify(&outcome.outputs, password, count, &looks),
        );
    }

    /// PDF to images, and the images back to a PDF.
    fn images(&mut self, count: Option<u32>) {
        let pages = self.info.as_ref().map(DocInfo::page_count);
        let mut images = None;
        if pages.is_some_and(|pages| pages > MOST_PAGES_TO_IMAGES) {
            self.record(ToolId::PdfToImages.as_str(), Status::NotApplicable);
        } else {
            let sizes = self.info.as_ref().map(|info| info.pages.clone());
            images = Some(self.try_tool(
                ToolId::PdfToImages,
                vec![self.input()],
                Options::new().with("mode", "pages").with("dpi", "150"),
                Expect::Output,
                |_, outcome| {
                    if let Some(count) = count
                        && count as usize != outcome.outputs.len()
                    {
                        return Err(format!(
                            "{} images instead of {count}",
                            outcome.outputs.len()
                        ));
                    }
                    for (index, output) in outcome.outputs.iter().enumerate() {
                        let bytes = fs::read(output).map_err(|e| e.to_string())?;
                        let size = pictures::size(&bytes)
                            .ok_or_else(|| format!("image {} is not an image", index + 1))?;
                        let Some(page) = sizes.as_ref().and_then(|sizes| sizes.get(index)) else {
                            continue;
                        };
                        let expected =
                            [page.width, page.height].map(|points| points * 150.0 / 72.0);
                        let actual = [size.0, size.1];
                        // Huge pages may be drawn smaller.
                        let huge = expected.iter().any(|&side| side > 10_000.0);
                        let off = expected
                            .iter()
                            .zip(actual)
                            .any(|(&e, a)| (e - a as f32).abs() > 2.0);
                        if count.is_some() && off && !huge {
                            return Err(format!(
                                "image {} is {size:?} instead of {expected:?}",
                                index + 1
                            ));
                        }
                    }
                    Ok(())
                },
            ));
        }

        // The pictures inside the document, when it has any.
        self.try_tool(
            ToolId::PdfToImages,
            vec![self.input()],
            Options::new().with("mode", "embedded"),
            Expect::OutputOr(ErrorCode::NoImages),
            |_, outcome| {
                if outcome.outputs.is_empty() {
                    return Err("no result and no reason".into());
                }
                Ok(())
            },
        );

        let pictures: Vec<InputFile> = images
            .as_ref()
            .map(|(_, outputs)| outputs.iter().take(3).map(InputFile::new).collect())
            .unwrap_or_default();
        if pictures.is_empty() {
            self.record(ToolId::ImagesToPdf.as_str(), Status::NotApplicable);
            return;
        }
        let expected = pictures.len() as u32;
        self.try_tool(
            ToolId::ImagesToPdf,
            pictures,
            Options::new(),
            Expect::Output,
            |this, outcome| this.verify(&outcome.outputs, None, Some(expected), &[]),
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
                Ok(info) if info.encrypted => Err("the result is still protected".into()),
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
    Engine::new(config).map_err(|e| symptom(&e))
}

/// Images to PDF does not depend on the corpus alone: it is always tried on some pictures.
fn sample_images(shared: &Shared, program: &Path) -> Result<(), String> {
    let engine = engine(program, shared.limit)?;
    let folder = tempfile::tempdir().map_err(|e| e.to_string())?;
    let mut inputs = Vec::new();
    for (name, width, height) in [("wide.png", 640, 360), ("tall.png", 300, 900)] {
        let rgb: Vec<u8> = (0..width * height)
            .flat_map(|i| [(i % width % 256) as u8, (i / width % 256) as u8, 160])
            .collect();
        let path = folder.path().join(name);
        fs::write(&path, pictures::png(width, height, &rgb)).map_err(|e| e.to_string())?;
        inputs.push(InputFile::new(path));
    }
    let dest = tempfile::tempdir().map_err(|e| e.to_string())?;
    let status = match run_job(
        &engine,
        ToolId::ImagesToPdf,
        inputs,
        Options::new(),
        dest.path(),
        shared.limit,
    ) {
        Err(why) => Status::Failed(why),
        Ok(outcome) => judge(outcome.error.as_ref(), Expect::Output, false).unwrap_or_else(|| {
            let sound = outcome.outputs.len() == 1
                && check::check(&outcome.outputs[0], None, shared.limit).is_ok()
                && engine
                    .inspect(&InputFile::new(&outcome.outputs[0]))
                    .is_ok_and(|info| info.page_count() == 2);
            if sound {
                Status::Passed
            } else {
                Status::Failed("no sound PDF with two pages".into())
            }
        }),
    };
    shared.record(ToolId::ImagesToPdf.as_str(), "(two generated PNGs)", status);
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
    let program = worker::build()?;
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
    };

    // The largest first, so that the last ones to finish are quick.
    entries.sort_by_key(|entry| std::cmp::Reverse(entry.bytes));
    let queue = Mutex::new(entries.iter());
    let jobs = settings.jobs.min(entries.len());
    thread::scope(|scope| -> Result<(), String> {
        for _ in 0..jobs {
            let engine = engine(&program, settings.limit)?;
            let (shared, queue, folder) = (&shared, &queue, &folder);
            scope.spawn(move || {
                loop {
                    let Some(entry) = queue.lock().expect("no panic holds it").next() else {
                        break;
                    };
                    let mut subject = Subject {
                        shared,
                        engine: &engine,
                        entry,
                        path: folder.join(&entry.name),
                        info: None,
                        drawn: HashMap::new(),
                        original_passes: None,
                    };
                    subject.open();
                    subject.draw();
                    subject.run_tools();
                }
            });
        }
        Ok(())
    })?;
    sample_images(&shared, &program)?;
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

/// What the corpus says about itself, to fill in the manifest when files are added.
fn list_pages(entries: &[Entry], engine: &Engine) -> Result<(), String> {
    for entry in entries {
        let path = corpus::folder().join(&entry.name);
        match engine.inspect(&with_password(&path, entry.password.as_deref())) {
            Ok(info) => println!(
                "{}\t{}\t{}",
                entry.name,
                info.page_count(),
                if info.encrypted { "encrypted" } else { "" }
            ),
            Err(error) => println!("{}\t-\t{}", entry.name, symptom(&error)),
        }
    }
    Ok(())
}

/// Prints the table and returns the number of failures.
fn report(shared: &Shared, files: usize, took: Duration) -> usize {
    let records = shared.records.lock().expect("no panic holds it");
    let mut table: BTreeMap<&str, [usize; 5]> = BTreeMap::new();
    for record in records.iter() {
        let column = match record.status {
            Status::Passed => 0,
            Status::Refused => 1,
            Status::NotImplemented => 2,
            Status::NotApplicable => 3,
            Status::Failed(_) => 4,
        };
        table.entry(record.tool).or_default()[column] += 1;
    }
    println!(
        "{:<14} {:>6} {:>8} {:>13} {:>5} {:>7}",
        "tool", "passed", "refused", "unimplemented", "n/a", "FAILED"
    );
    let order = ["inspect", "render"]
        .into_iter()
        .chain(tools().iter().map(|spec| spec.id.as_str()))
        .chain(["(all)"]);
    for tool in order {
        if let Some([passed, refused, unimplemented, na, failed]) = table.get(tool) {
            println!("{tool:<14} {passed:>6} {refused:>8} {unimplemented:>13} {na:>5} {failed:>7}");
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

    fn error(code: ErrorCode) -> PdfError {
        PdfError::new(code, "detail")
    }

    #[test]
    fn a_crash_or_a_hang_is_a_failure_even_on_a_damaged_file() {
        for code in [
            ErrorCode::WorkerCrashed,
            ErrorCode::TimedOut,
            ErrorCode::WorkerUnavailable,
        ] {
            let status = judge(Some(&error(code)), Expect::Output, true);
            assert!(matches!(status, Some(Status::Failed(_))), "{code:?}");
        }
    }

    #[test]
    fn a_clear_error_is_right_only_where_expected() {
        let damaged = error(ErrorCode::DamagedPdf);
        assert_eq!(
            judge(Some(&damaged), Expect::Output, true),
            Some(Status::Refused)
        );
        assert!(matches!(
            judge(Some(&damaged), Expect::Output, false),
            Some(Status::Failed(_))
        ));
        let none = error(ErrorCode::NoImages);
        assert_eq!(
            judge(Some(&none), Expect::OutputOr(ErrorCode::NoImages), false),
            Some(Status::Refused)
        );
        let todo = error(ErrorCode::NotImplemented);
        assert_eq!(
            judge(Some(&todo), Expect::Output, false),
            Some(Status::NotImplemented)
        );
        assert_eq!(judge(None, Expect::Output, false), None);
        assert!(matches!(
            judge(None, Expect::Refusal(ErrorCode::NotProtected), false),
            Some(Status::Failed(_))
        ));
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
