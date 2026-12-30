//! Measures the speed targets of the design that do not need the app.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use pdfapp_core::{
    Area, EditList, Engine, EngineConfig, ErrorCode, FileOutcome, InputFile, JobEvent, JobSpec,
    Lang, Layer, Options, ToolId,
};
use pdfapp_page::ObjectId;

use crate::inputs::{self, Inputs};
use crate::{NOT_YET, corpus, edited, worker};

const USAGE: &str = "Usage: cargo xtask bench [--runs <n>] [--save <file>] [--baseline <file>]";

/// A measure this much slower than the baseline is a regression.
const REGRESSION: f64 = 1.2;

/// How long a measured job may take before it counts as stuck.
const LIMIT: Duration = Duration::from_secs(600);

struct Settings {
    runs: usize,
    save: Option<PathBuf>,
    baseline: Option<PathBuf>,
}

fn settings(args: &[&str]) -> Result<Settings, String> {
    let mut settings = Settings {
        runs: 5,
        save: None,
        baseline: None,
    };
    let mut args = args.iter();
    while let Some(&arg) = args.next() {
        let value = args.next().copied().ok_or_else(|| USAGE.to_owned())?;
        match arg {
            "--runs" => {
                settings.runs = value
                    .parse()
                    .ok()
                    .filter(|&n| n > 0)
                    .ok_or_else(|| USAGE.to_owned())?;
            }
            "--save" => settings.save = Some(value.into()),
            "--baseline" => settings.baseline = Some(value.into()),
            _ => return Err(USAGE.to_owned()),
        }
    }
    Ok(settings)
}

#[derive(Debug)]
enum Failure {
    /// The tool is not there yet.
    NotMeasurable,
    Broken(String),
}

struct Measure {
    key: &'static str,
    name: &'static str,
    target_ms: f64,
}

const MEASURES: [Measure; 7] = [
    Measure {
        key: "first-page",
        name: "first page of 100, with worker start",
        target_ms: 200.0,
    },
    Measure {
        key: "area",
        name: "area at 800%, with worker start",
        target_ms: 200.0,
    },
    Measure {
        key: "area-1000",
        name: "the same, of 1,000 pages",
        target_ms: 200.0,
    },
    Measure {
        key: "area-moved",
        name: "another area of the same page",
        target_ms: 200.0,
    },
    Measure {
        key: "merge",
        name: "merge 10 PDFs",
        target_ms: 1000.0,
    },
    Measure {
        key: "compress",
        name: "compress 100 scanned pages",
        target_ms: 5000.0,
    },
    Measure {
        key: "edit",
        name: "write 20 objects on each of 100 pages",
        target_ms: 1000.0,
    },
];

fn engine(program: &Path) -> Result<Engine, Failure> {
    let mut config = EngineConfig::new(program);
    config.lang = Lang::En;
    Engine::new(config).map_err(|e| Failure::Broken(format!("{e:?}")))
}

/// From nothing to the pixels of the first page, as when a document is opened.
fn first_page(program: &Path, inputs: &Inputs) -> Result<Duration, Failure> {
    let broken = |e: pdfapp_core::PdfError| Failure::Broken(format!("{e:?}"));
    let file = InputFile::new(&inputs.text);
    let start = Instant::now();
    let engine = engine(program)?;
    let info = engine.inspect(&file).map_err(broken)?;
    let page = engine.render(&file, 0, 1600).map_err(broken)?;
    let took = start.elapsed();
    if info.page_count() != 100 || page.height != 1600 {
        return Err(Failure::Broken("the wrong page was drawn".into()));
    }
    Ok(took)
}

/// What an editor shows of a page at 800%.
fn view(x: u32) -> Area {
    Area {
        page: 0,
        scale: 8.0,
        x,
        y: 300,
        width: 2000,
        height: 1400,
        layer: Layer::Page,
    }
}

/// From nothing to the pixels of a part of the first page.
fn area(program: &Path, file: &Path) -> Result<Duration, Failure> {
    let broken = |e: pdfapp_core::PdfError| Failure::Broken(format!("{e:?}"));
    let file = InputFile::new(file);
    let start = Instant::now();
    let drawn = engine(program)?
        .render_area(&file, view(0))
        .map_err(broken)?;
    let took = start.elapsed();
    if drawn.height != 1400 {
        return Err(Failure::Broken("the wrong area was drawn".into()));
    }
    Ok(took)
}

/// A screen to the right of what was just drawn: the page is loaded already.
fn moved_area(program: &Path, file: &Path) -> Result<Duration, Failure> {
    let broken = |e: pdfapp_core::PdfError| Failure::Broken(format!("{e:?}"));
    let file = InputFile::new(file);
    let engine = engine(program)?;
    engine.render_area(&file, view(0)).map_err(broken)?;
    let start = Instant::now();
    engine.render_area(&file, view(2000)).map_err(broken)?;
    Ok(start.elapsed())
}

/// A job from the request to its end, workers included, then a look at the result.
fn job(
    program: &Path,
    tool: ToolId,
    files: &[PathBuf],
    options: Options,
    beside: &Path,
) -> Result<(Duration, FileOutcome, tempfile::TempDir), Failure> {
    let dest = tempfile::tempdir_in(beside).map_err(|e| Failure::Broken(e.to_string()))?;
    let (events, received) = mpsc::channel();
    let events = Mutex::new(events);
    let spec = JobSpec {
        tool,
        inputs: files.iter().map(InputFile::new).collect(),
        options,
        dest: Some(dest.path().to_owned()),
    };
    let start = Instant::now();
    let engine = engine(program)?;
    let handle = engine
        .submit(spec, move |event| {
            let _ = events.lock().expect("no panic holds it").send(event);
        })
        .map_err(|e| Failure::Broken(format!("{e:?}")))?;
    let mut outcome = None;
    let took = loop {
        match received.recv_timeout(LIMIT.saturating_sub(start.elapsed())) {
            Ok(JobEvent::File(file)) => outcome = Some(file),
            Ok(JobEvent::Finished { .. }) => break start.elapsed(),
            Ok(JobEvent::Progress { .. }) => {}
            Err(_) => {
                handle.cancel();
                handle.wait();
                return Err(Failure::Broken("the job did not end".into()));
            }
        }
    };
    let outcome = outcome.ok_or_else(|| Failure::Broken("no outcome".into()))?;
    match &outcome.error {
        Some(e) if e.code == ErrorCode::NotImplemented && NOT_YET.contains(&tool) => {
            Err(Failure::NotMeasurable)
        }
        Some(e) => Err(Failure::Broken(format!("{e:?}"))),
        None => Ok((took, outcome, dest)),
    }
}

fn merge(program: &Path, inputs: &Inputs, beside: &Path) -> Result<Duration, Failure> {
    let (took, outcome, _dest) = job(
        program,
        ToolId::Merge,
        &inputs.parts,
        Options::new(),
        beside,
    )?;
    let pages = outcome
        .outputs
        .first()
        .and_then(|output| engine(program).ok()?.inspect(&InputFile::new(output)).ok())
        .map(|info| info.page_count());
    if pages != Some(inputs::SCAN_PAGES as u32) {
        return Err(Failure::Broken(format!("the result has {pages:?} pages")));
    }
    Ok(took)
}

fn compress(program: &Path, inputs: &Inputs, beside: &Path) -> Result<Duration, Failure> {
    let (took, outcome, _dest) = job(
        program,
        ToolId::Compress,
        std::slice::from_ref(&inputs.scans),
        Options::new().with("level", "recommended"),
        beside,
    )?;
    if outcome.outputs.is_empty() || outcome.bytes_after >= outcome.bytes_before {
        return Err(Failure::Broken("nothing was compressed".into()));
    }
    let pages = engine(program)?
        .inspect(&InputFile::new(&outcome.outputs[0]))
        .map(|info| info.page_count());
    if pages != Ok(inputs::SCAN_PAGES as u32) {
        return Err(Failure::Broken(format!("the result has {pages:?} pages")));
    }
    Ok(took)
}

fn edit(program: &Path, inputs: &Inputs, beside: &Path) -> Result<Duration, Failure> {
    const ON_EACH: usize = 20;
    let broken = |e: pdfapp_core::PdfError| Failure::Broken(format!("{e:?}"));
    let info = engine(program)?
        .inspect(&InputFile::new(&inputs.text))
        .map_err(broken)?;
    let mut objects = Vec::new();
    for (page, &size) in (0..).zip(&info.pages) {
        let some = edited::objects(page, size);
        objects.extend(some.into_iter().cycle().take(ON_EACH));
    }
    for (object, id) in objects.iter_mut().zip(1..) {
        object.id = ObjectId(id);
    }
    let (took, outcome, _dest) = job(
        program,
        ToolId::Edit,
        std::slice::from_ref(&inputs.text),
        Options::new().with("edits", EditList::new(objects)),
        beside,
    )?;
    if outcome.bytes_after <= outcome.bytes_before {
        return Err(Failure::Broken("nothing was added".into()));
    }
    Ok(took)
}

fn megabytes(bytes: u64) -> f64 {
    bytes as f64 / 1_000_000.0
}

fn milliseconds(duration: &Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

fn median(sorted: &[f64]) -> f64 {
    let middle = sorted.len() / 2;
    if sorted.len() % 2 == 1 {
        sorted[middle]
    } else {
        (sorted[middle - 1] + sorted[middle]) / 2.0
    }
}

/// The measures of the baseline that are slower than it allows, or were not taken.
fn regressions(baseline: &BTreeMap<String, f64>, now: &BTreeMap<String, f64>) -> Vec<String> {
    baseline
        .iter()
        .filter_map(|(key, &before)| {
            let Some(&ms) = now.get(key) else {
                return Some(format!("{key}: in the baseline, not measured now"));
            };
            (ms > before * REGRESSION).then(|| {
                format!(
                    "slower than the baseline, {key}: {ms:.0} ms, was {before:.0} ms (+{:.0}%)",
                    (ms / before - 1.0) * 100.0
                )
            })
        })
        .collect()
}

/// Measures the optimized program, building it first when this one is not.
fn in_release(args: &[&str]) -> Result<(), String> {
    let status = Command::new(env!("CARGO"))
        .current_dir(corpus::root())
        .args(["run", "--release", "--quiet", "--package", "xtask"])
        .arg("--target-dir")
        .arg(worker::target()?)
        .args(["--", "bench"])
        .args(args)
        .status()
        .map_err(|e| format!("cannot run cargo: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err("the measures failed".into())
    }
}

pub fn run(args: &[&str]) -> Result<(), String> {
    let settings = settings(args)?;
    if cfg!(debug_assertions) {
        return in_release(args);
    }
    let baseline: Option<BTreeMap<String, f64>> = match &settings.baseline {
        Some(path) => {
            let text = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
            Some(serde_json::from_slice(&text).map_err(|e| format!("{}: {e}", path.display()))?)
        }
        None => None,
    };
    let program = worker::build()?;
    let beside = worker::target()?.join("bench");
    let inputs = inputs::prepare(&beside)?;
    let size = |path: &Path| fs::metadata(path).map_or(0, |m| m.len());
    println!(
        "text: {:.0} MB; scans: {:.0} MB; ten parts: {:.0} MB",
        megabytes(size(&inputs.text)),
        megabytes(size(&inputs.scans)),
        megabytes(inputs.parts.iter().map(|p| size(p)).sum()),
    );

    let mut medians = BTreeMap::new();
    let mut rows = Vec::new();
    let mut broken = Vec::new();
    for measure in &MEASURES {
        let once = || match measure.key {
            "first-page" => first_page(&program, &inputs),
            "area" => area(&program, &inputs.text),
            "area-1000" => area(&program, &inputs.long),
            "area-moved" => moved_area(&program, &inputs.text),
            "merge" => merge(&program, &inputs, &beside),
            "edit" => edit(&program, &inputs, &beside),
            _ => compress(&program, &inputs, &beside),
        };
        let times: Result<Vec<Duration>, Failure> = (0..settings.runs).map(|_| once()).collect();
        let row = match times {
            Ok(times) => {
                let mut ms: Vec<f64> = times.iter().map(milliseconds).collect();
                ms.sort_by(f64::total_cmp);
                let middle = median(&ms);
                medians.insert(measure.key.to_owned(), middle);
                let verdict = if middle < measure.target_ms {
                    "met"
                } else {
                    "MISSED"
                };
                format!(
                    "{middle:>6.0} ms {:>6.0}-{:<6.0} < {:>5.0} ms  {verdict}",
                    ms[0],
                    ms[ms.len() - 1],
                    measure.target_ms
                )
            }
            Err(Failure::NotMeasurable) => "not measurable yet: not implemented".into(),
            Err(Failure::Broken(why)) => {
                broken.push(format!("{}: {why}", measure.key));
                "failed".into()
            }
        };
        rows.push(format!("{:<38} {row}", measure.name));
    }
    rows.push(format!(
        "{:<38} measured by the Mac app itself: see docs/bench.md",
        "start to usable window"
    ));
    println!("\n{:<38} median of {}  range  target", "", settings.runs);
    for row in rows {
        println!("{row}");
    }

    if let Some(path) = &settings.save {
        let text = serde_json::to_string_pretty(&medians).map_err(|e| e.to_string())?;
        fs::write(path, text + "\n").map_err(|e| format!("{}: {e}", path.display()))?;
    }
    if let Some(baseline) = baseline {
        broken.extend(regressions(&baseline, &medians));
    }
    if broken.is_empty() {
        Ok(())
    } else {
        Err(broken.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_median_ignores_one_slow_run() {
        assert_eq!(median(&[1.0, 2.0, 90.0]), 2.0);
        assert_eq!(median(&[1.0, 2.0, 4.0, 90.0]), 3.0);
        assert_eq!(median(&[5.0]), 5.0);
    }

    #[test]
    fn only_more_than_a_fifth_slower_is_a_regression() {
        let map = |pairs: &[(&str, f64)]| -> BTreeMap<String, f64> {
            pairs.iter().map(|&(k, v)| (k.to_owned(), v)).collect()
        };
        let before = map(&[("a", 100.0), ("b", 100.0), ("gone", 1.0)]);
        let now = map(&[("a", 119.0), ("b", 130.0), ("new", 500.0)]);
        assert_eq!(
            regressions(&before, &now),
            [
                "slower than the baseline, b: 130 ms, was 100 ms (+30%)",
                "gone: in the baseline, not measured now"
            ]
        );
    }

    #[test]
    fn the_settings_are_read() {
        assert_eq!(settings(&[]).unwrap().runs, 5);
        let read = settings(&["--runs", "3", "--save", "a.json"]).unwrap();
        assert_eq!((read.runs, read.save), (3, Some("a.json".into())));
        assert!(settings(&["--runs", "0"]).is_err());
        assert!(settings(&["--baseline"]).is_err());
    }
}
