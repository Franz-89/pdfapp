//! A second program that reads PDFs and has nothing to do with ours: Poppler.

use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::OnceLock;

/// `pdftoppm` or `pdftotext`, or `None` when Poppler is not installed. Then the tests do without it
/// and say so, also when they pass. With `PDFAPP_POPPLER=required` they fail instead: CI has it.
///
/// # Panics
///
/// When it is required and missing.
pub fn poppler(program: &str) -> Option<Command> {
    static IS_THERE: OnceLock<bool> = OnceLock::new();
    let is_there = *IS_THERE.get_or_init(|| {
        // Git for Windows brings a `pdftotext` of another program, which reads some texts wrong.
        let has = |program: &str| {
            let mut asked = Command::new(program);
            let asked = asked.arg("-v").stdin(Stdio::null()).output();
            asked.is_ok_and(|said| {
                let said = [said.stdout, said.stderr].concat();
                String::from_utf8_lossy(&said)
                    .to_lowercase()
                    .contains("poppler")
            })
        };
        let is_there = has("pdftoppm") && has("pdftotext");
        if !is_there {
            let required = std::env::var_os("PDFAPP_POPPLER").is_some_and(|v| v == "required");
            assert!(!required, "Poppler is required, and it is not installed");
            // Not with `eprintln!`, which the tests that pass do not show.
            let _ = writeln!(
                std::io::stderr(),
                "\nWARNING: Poppler is not installed. SKIPPED: what the second program sees.\n"
            );
        }
        is_there
    });
    is_there.then(|| Command::new(program))
}
