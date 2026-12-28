//! The PDF tools on the command line.
//!
//! Exit codes: 0 all done, 1 at least one file failed, 2 a mistake in the command, 130
//! cancelled.

mod args;
mod interrupt;
mod passwords;
mod patterns;
mod report;

use std::ffi::OsString;
use std::io::Write;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use pdfapp_core::{
    Engine, EngineConfig, ErrorCode, FileOutcome, InputFile, JobEvent, JobSpec, Lang, PdfError,
};

use args::{Mistake, Request, Source};
use interrupt::CANCELLED;
use passwords::NoPassword;
use report::Progress;

const FAILED: u8 = 1;
const MISTAKE: u8 = 2;

/// Something that had to be written was not: the exit code must not say that all went well.
static WRITE_FAILED: AtomicBool = AtomicBool::new(false);

fn main() -> ExitCode {
    let args: Vec<OsString> = if cfg!(windows) {
        patterns::expand(std::env::args_os())
    } else {
        std::env::args_os().collect()
    };
    let code = command(&args);
    if WRITE_FAILED.load(Ordering::Relaxed) && code == 0 {
        ExitCode::from(FAILED)
    } else {
        ExitCode::from(code)
    }
}

fn command(args: &[OsString]) -> u8 {
    let lang = args::language(args);
    let json = args
        .iter()
        .take_while(|arg| *arg != "--")
        .any(|arg| arg == "--json");
    if let Some(file) = args::file_as_option(args) {
        let name = file.to_string_lossy();
        let message = pdfapp_core::texts::format(lang, "cli.looks-like-option", &[&name]);
        return mistake(lang, json, &message, Some(args));
    }
    let matches = match args::command(lang).try_get_matches_from(args) {
        Ok(matches) => matches,
        Err(error) => match args::complaint(lang, &error) {
            // The help and the version are printed, and so is the help for a bare command.
            None => error.exit(),
            Some(message) => return mistake(lang, json, &message, Some(args)),
        },
    };
    let request = match args::request(lang, &matches) {
        Ok(request) => request,
        Err(Mistake(message)) => return mistake(lang, json, &message, None),
    };
    interrupt::listen();
    match run(lang, request) {
        Ok(code) => code,
        Err(Stop::Mistake(message)) => mistake(lang, json, &message, None),
        Err(Stop::Interrupted) => {
            eprintln!("{}", pdfapp_core::texts::get(lang, "cli.cancelled"));
            CANCELLED
        }
        Err(Stop::Error(error)) => {
            if json {
                print(lang, &report::json_error(lang, &error));
            } else {
                eprintln!("{}", report::failure(lang, &error));
            }
            match error.code {
                ErrorCode::WorkerUnavailable | ErrorCode::Internal => FAILED,
                _ => MISTAKE,
            }
        }
    }
}

/// A mistake in the command. With `args`, how to get help is said too.
fn mistake(lang: Lang, json: bool, message: &str, args: Option<&[OsString]>) -> u8 {
    let help = args.map(|args| args::see_help(lang, args));
    if json {
        let help = help.as_deref().unwrap_or_default();
        print(lang, &report::json_mistake(message, help));
    } else {
        eprintln!("{}: {message}", pdfapp_core::texts::get(lang, "cli.error"));
        if let Some(help) = help {
            eprintln!("{help}");
        }
    }
    MISTAKE
}

/// Why nothing was done.
enum Stop {
    Mistake(String),
    Error(PdfError),
    /// Ctrl+C at a question.
    Interrupted,
}

impl From<PdfError> for Stop {
    fn from(error: PdfError) -> Self {
        Stop::Error(error)
    }
}

impl From<NoPassword> for Stop {
    fn from(none: NoPassword) -> Self {
        match none {
            NoPassword::Interrupted => Stop::Interrupted,
            NoPassword::Refused(message) => Stop::Mistake(message),
        }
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
            Source::Stdin => passwords::from_stdin(lang).map_err(Stop::Mistake)?,
            Source::Terminal if passwords::can_ask() => passwords::ask_new(lang)?,
            // Going on without it would give a file that is not protected.
            Source::Terminal => return Err(Stop::Mistake(args::no_terminal(lang, key))),
        };
        options.set(key, secret);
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
            // After a Ctrl+C nothing more is asked or done: the rest is only reported.
            if cancelled {
                outcomes.push(outcome);
                continue;
            }
            match runner.ask_and_run(&spec, &outcome)? {
                Answer::Ran(more, stopped) => {
                    outcomes.extend(more);
                    cancelled |= stopped;
                }
                Answer::Skipped => {
                    runner.print(&spec, &outcome);
                    outcomes.push(outcome);
                }
                Answer::Interrupted => {
                    cancelled = true;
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
        print(lang, &report::json(lang, spec.tool, cancelled, &outcomes));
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

/// What came of asking for the passwords of a file.
enum Answer {
    /// The job ran again: its outcomes, and whether it was cancelled.
    Ran(Vec<FileOutcome>, bool),
    /// No right password was given.
    Skipped,
    Interrupted,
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
        interrupt::working(handle.clone());
        handle.wait();
        interrupt::done();
        let mut seen = lock(&seen);
        Ok((std::mem::take(&mut seen.outcomes), seen.cancelled))
    }

    /// Asks for the passwords of the files of a failed outcome and tries again.
    fn ask_and_run(&self, spec: &JobSpec, outcome: &FileOutcome) -> Result<Answer, PdfError> {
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
                let password = match passwords::ask(self.lang, &name) {
                    Ok(password) => password,
                    Err(NoPassword::Interrupted) => return Ok(Answer::Interrupted),
                    Err(NoPassword::Refused(_)) => return Ok(Answer::Skipped),
                };
                input.password = Some(password);
                state = self.engine.inspect(&input).map(drop);
            }
            if state.is_err() {
                return Ok(Answer::Skipped);
            }
            inputs.push(input);
        }
        let spec = JobSpec {
            inputs,
            ..spec.clone()
        };
        let (outcomes, cancelled) = self.run(spec)?;
        Ok(Answer::Ran(outcomes, cancelled))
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
    write(lang, &out);
}

fn print(lang: Lang, text: &str) {
    write(lang, &format!("{text}\n"));
}

/// To the standard output. `print!` would panic when it cannot be written.
fn write(lang: Lang, text: &str) {
    let mut out = std::io::stdout().lock();
    let Err(error) = out.write_all(text.as_bytes()).and_then(|()| out.flush()) else {
        return;
    };
    // A program that stops reading, such as `head`, has had what it wanted.
    if error.kind() != std::io::ErrorKind::BrokenPipe && !WRITE_FAILED.swap(true, Ordering::Relaxed)
    {
        let error = error.to_string();
        eprintln!(
            "{}",
            pdfapp_core::texts::format(lang, "cli.cannot-write", &[&error])
        );
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}
