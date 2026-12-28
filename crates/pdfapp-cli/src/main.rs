//! The PDF tools on the command line.
//!
//! Exit codes: 0 all done, 1 at least one file failed, 2 a mistake in the command, 130
//! cancelled.

mod args;
mod passwords;
mod report;

use std::ffi::OsString;
use std::io::Write;
use std::process::ExitCode;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use pdfapp_core::{
    Engine, EngineConfig, ErrorCode, FileOutcome, InputFile, JobEvent, JobHandle, JobSpec, Lang,
    PdfError,
};

use args::{Mistake, Request, Source};
use report::Progress;

const FAILED: u8 = 1;
const MISTAKE: u8 = 2;
const CANCELLED: u8 = 130;

fn main() -> ExitCode {
    let args: Vec<_> = wild::args_os().collect();
    let lang = args::language(&args);
    let matches = match args::command(lang).try_get_matches_from(&args) {
        Ok(matches) => matches,
        Err(error) => return refuse(lang, &args, error),
    };
    let request = match args::request(lang, &matches) {
        Ok(request) => request,
        Err(Mistake(message)) => return stop(lang, &message),
    };
    let json = request.json;
    match run(lang, request) {
        Ok(code) => ExitCode::from(code),
        Err(Stop::Mistake(message)) => stop(lang, &message),
        Err(Stop::Error(error)) => {
            if json {
                print(&report::json_error(lang, &error));
            } else {
                eprintln!("{}", report::failure(lang, &error));
            }
            ExitCode::from(match error.code {
                ErrorCode::WorkerUnavailable | ErrorCode::Internal => FAILED,
                _ => MISTAKE,
            })
        }
    }
}

/// A command line that clap did not accept, or the help it was asked for.
fn refuse(lang: Lang, args: &[OsString], error: clap::Error) -> ExitCode {
    match args::complaint(lang, &error) {
        // The help and the version are printed, and so is the help for a bare command.
        None => error.exit(),
        Some(message) => {
            let code = stop(lang, &message);
            eprintln!("{}", args::see_help(lang, args));
            code
        }
    }
}

fn stop(lang: Lang, message: &str) -> ExitCode {
    eprintln!("{}: {message}", pdfapp_core::texts::get(lang, "cli.error"));
    ExitCode::from(MISTAKE)
}

/// Why nothing was done.
enum Stop {
    Mistake(String),
    Error(PdfError),
}

impl From<PdfError> for Stop {
    fn from(error: PdfError) -> Self {
        Stop::Error(error)
    }
}

fn run(lang: Lang, request: Request) -> Result<u8, Stop> {
    let mut options = request.options;
    let password = if request.password_stdin {
        Some(passwords::from_stdin(lang).map_err(Stop::Mistake)?)
    } else {
        None
    };
    for (key, source) in request.secrets {
        let secret = match source {
            Source::Stdin => passwords::from_stdin(lang),
            Source::Terminal if passwords::can_ask() => passwords::ask_new(lang),
            // Going on without it would give a file that is not protected.
            Source::Terminal => Err(args::no_terminal(lang, key)),
        };
        options.set(key, secret.map_err(Stop::Mistake)?);
    }

    let spec = JobSpec {
        tool: request.tool,
        inputs: request
            .files
            .into_iter()
            .map(|path| InputFile {
                path,
                password: password.clone(),
            })
            .collect(),
        options,
        dest: request.output,
    };
    let engine = Engine::new(EngineConfig {
        lang,
        ..EngineConfig::beside_this_program()?
    })?;
    let runner = Runner {
        lang,
        json: request.json,
        // With `--password-stdin` the answer has already been given.
        ask: password.is_none() && passwords::can_ask(),
        engine,
    };

    let (mut outcomes, mut cancelled) = runner.run(spec.clone())?;
    if runner.ask && !cancelled {
        let (locked, done) = outcomes.into_iter().partition(needs_password);
        outcomes = done;
        for outcome in locked {
            match runner.ask_and_run(&spec, &outcome)? {
                Some((more, stopped)) => {
                    outcomes.extend(more);
                    cancelled |= stopped;
                }
                None => {
                    runner.print(&spec, &outcome);
                    outcomes.push(outcome);
                }
            }
        }
    }

    if request.json {
        // In the order of the command, not in that in which they ended.
        outcomes.sort_by_key(|outcome| {
            let first = outcome.inputs.first();
            spec.inputs
                .iter()
                .position(|input| Some(&input.path) == first)
        });
        print(&report::json(lang, spec.tool, cancelled, &outcomes));
    }
    if cancelled {
        eprintln!("{}", pdfapp_core::texts::get(lang, "cli.cancelled"));
        Ok(CANCELLED)
    } else if outcomes.iter().any(|outcome| outcome.error.is_some()) {
        Ok(FAILED)
    } else {
        Ok(0)
    }
}

fn needs_password(outcome: &FileOutcome) -> bool {
    matches!(&outcome.error, Some(error) if error.code == ErrorCode::PasswordRequired)
}

struct Runner {
    lang: Lang,
    json: bool,
    /// Whether to ask for the passwords that are missing.
    ask: bool,
    engine: Engine,
}

impl Runner {
    /// Runs a job to its end, printing each outcome as it arrives.
    fn run(&self, spec: JobSpec) -> Result<(Vec<FileOutcome>, bool), PdfError> {
        struct Seen {
            outcomes: Vec<FileOutcome>,
            cancelled: bool,
            progress: Progress,
        }
        let seen = Arc::new(Mutex::new(Seen {
            outcomes: Vec::new(),
            cancelled: false,
            progress: Progress::new(),
        }));
        let handle = {
            let seen = seen.clone();
            let (lang, tool, json, ask) = (self.lang, spec.tool, self.json, self.ask);
            self.engine.submit(spec, move |event| {
                let mut seen = lock(&seen);
                match event {
                    JobEvent::Progress { done, total } => seen.progress.show(done, total),
                    JobEvent::File(outcome) => {
                        // If the password will be asked, this is not the end of the story.
                        if !json && !(ask && needs_password(&outcome)) {
                            seen.progress.clear();
                            print_outcome(lang, tool, &outcome);
                        }
                        seen.outcomes.push(outcome);
                    }
                    JobEvent::Finished { cancelled } => {
                        seen.progress.clear();
                        seen.cancelled = cancelled;
                    }
                }
            })?
        };
        let handle = Arc::new(handle);
        cancel_with_ctrl_c(handle.clone());
        handle.wait();
        let mut seen = lock(&seen);
        Ok((std::mem::take(&mut seen.outcomes), seen.cancelled))
    }

    /// Asks for the passwords of the files of a failed outcome and tries again. `None` when no
    /// right password was given.
    fn ask_and_run(
        &self,
        spec: &JobSpec,
        outcome: &FileOutcome,
    ) -> Result<Option<(Vec<FileOutcome>, bool)>, PdfError> {
        const ATTEMPTS: usize = 3;
        let mut inputs = Vec::new();
        for path in &outcome.inputs {
            let mut input = InputFile::new(path);
            let mut state = self.engine.inspect(&input).map(drop);
            for _ in 0..ATTEMPTS {
                let Err(error) = &state else { break };
                if !matches!(
                    error.code,
                    ErrorCode::PasswordRequired | ErrorCode::WrongPassword
                ) {
                    // An image, for example: the job says if it is a problem.
                    state = Ok(());
                    break;
                }
                if error.code == ErrorCode::WrongPassword {
                    eprintln!("{}", error.message(self.lang));
                }
                let name = path.display().to_string();
                let Ok(password) = passwords::ask(self.lang, &name) else {
                    return Ok(None);
                };
                input.password = Some(password);
                state = self.engine.inspect(&input).map(drop);
            }
            if state.is_err() {
                return Ok(None);
            }
            inputs.push(input);
        }
        let spec = JobSpec {
            inputs,
            ..spec.clone()
        };
        self.run(spec).map(Some)
    }

    fn print(&self, spec: &JobSpec, outcome: &FileOutcome) {
        if !self.json {
            print_outcome(self.lang, spec.tool, outcome);
        }
    }
}

fn print_outcome(lang: Lang, tool: pdfapp_core::ToolId, outcome: &FileOutcome) {
    let (out, err) = report::text(lang, tool, outcome);
    eprint!("{err}");
    // `print!` would panic when the output goes to a program that stops reading.
    let _ = std::io::stdout().write_all(out.as_bytes());
}

fn print(text: &str) {
    let _ = writeln!(std::io::stdout(), "{text}");
}

/// The first Ctrl+C stops the job and cleans up. The second one does not wait: the workers
/// clean up by themselves when this program ends.
fn cancel_with_ctrl_c(handle: Arc<JobHandle>) {
    static CURRENT: OnceLock<Mutex<Option<Arc<JobHandle>>>> = OnceLock::new();
    let first_time = CURRENT.get().is_none();
    let current = CURRENT.get_or_init(Mutex::default);
    *lock(current) = Some(handle);
    if first_time {
        // Without the handler Ctrl+C still ends the program, only less cleanly.
        let _ = ctrlc::set_handler(move || match lock(current).take() {
            Some(handle) => handle.cancel(),
            None => std::process::exit(CANCELLED.into()),
        });
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}
