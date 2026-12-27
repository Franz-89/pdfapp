//! qpdf's check of a PDF, in a process of its own: the file comes from a stranger's document, so
//! a crash or a loop while reading it must not take the harness with it.

use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use qpdf::QPdf;

/// The hidden chore that does the check.
pub const CHORE: &str = "check-pdf";

/// What the child does. The password arrives on the standard input, never as an argument.
pub fn run(path: &Path) -> Result<(), String> {
    let mut password = String::new();
    std::io::stdin()
        .read_to_string(&mut password)
        .map_err(|e| e.to_string())?;
    let pdf = if password.is_empty() {
        QPdf::read(path)
    } else {
        QPdf::read_encrypted(path, &password)
    }
    .map_err(|e| e.to_string())?;
    pdf.check_pdf().map_err(|e| e.to_string())?;
    if pdf.more_warnings() {
        Err("qpdf has warnings".into())
    } else {
        Ok(())
    }
}

/// Checks a PDF in a child process.
pub fn check(path: &Path, password: Option<&str>, limit: Duration) -> Result<(), String> {
    let program = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut child = Command::new(program)
        .arg(CHORE)
        .arg(path)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot start the check: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        // A child that has already stopped says why below.
        let _ = stdin.write_all(password.unwrap_or_default().as_bytes());
    }
    let mut stderr = child.stderr.take().expect("it is piped");
    // Read while waiting: a child with many warnings would fill the pipe and stop.
    let reader = thread::spawn(move || {
        let mut text = Vec::new();
        let _ = stderr.read_to_end(&mut text);
        String::from_utf8_lossy(&text).into_owned()
    });
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            break status;
        }
        if start.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("the check did not end in {}s", limit.as_secs()));
        }
        thread::sleep(Duration::from_millis(2));
    };
    let said = reader.join().unwrap_or_default();
    if status.success() {
        Ok(())
    } else {
        let why = said.lines().last().unwrap_or("").trim();
        let why = why.strip_prefix("xtask: ").unwrap_or(why);
        if why.is_empty() {
            Err(format!("the check crashed: {status}"))
        } else {
            Err(why.to_owned())
        }
    }
}
