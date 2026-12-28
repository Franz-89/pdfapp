//! Reading passwords from the terminal or from the standard input. Never from the arguments:
//! every program on the computer can read those.

use std::io::{self, BufRead, IsTerminal};

use pdfapp_core::{Lang, Secret, texts};

use crate::interrupt;

/// Whether there is a person to ask.
pub fn can_ask() -> bool {
    io::stdin().is_terminal() && io::stderr().is_terminal()
}

/// The next line of the standard input, without the end of line.
pub fn from_stdin(lang: Lang) -> Result<Secret, String> {
    let mut line = String::new();
    let read = io::stdin().lock().read_line(&mut line);
    line.truncate(line.trim_end_matches(['\r', '\n']).len());
    match read {
        Ok(_) if !line.is_empty() => Ok(Secret::new(line)),
        Ok(_) => Err(texts::get(lang, "cli.no-password-on-stdin").to_owned()),
        Err(error) => Err(error.to_string()),
    }
}

/// Why a password typed on the terminal was not given.
pub enum NoPassword {
    /// Ctrl+C: nothing else must be done.
    Interrupted,
    /// What to tell the person.
    Refused(String),
}

/// Asks for the password of a file.
pub fn ask(lang: Lang, file: &str) -> Result<Secret, NoPassword> {
    prompt(&texts::format(lang, "cli.password-of", &[file])).map(Secret::new)
}

/// Asks for a new password, twice: a typing mistake would lock the file for ever.
pub fn ask_new(lang: Lang) -> Result<Secret, NoPassword> {
    let first = prompt(texts::get(lang, "cli.new-password"))?;
    let second = prompt(texts::get(lang, "cli.repeat-password"))?;
    new_password(lang, first, &second).map_err(NoPassword::Refused)
}

/// An empty one is refused: some tools would read it as no password at all.
fn new_password(lang: Lang, first: String, second: &str) -> Result<Secret, String> {
    if first != second {
        Err(texts::get(lang, "cli.passwords-differ").to_owned())
    } else if first.is_empty() {
        Err(texts::get(lang, "cli.password-empty").to_owned())
    } else {
        Ok(Secret::new(first))
    }
}

fn prompt(text: &str) -> Result<String, NoPassword> {
    // While it waits, Ctrl+C is for whoever asked: see `interrupt`.
    let _asking = interrupt::asking();
    rpassword::prompt_password(text).map_err(|error| match error.kind() {
        io::ErrorKind::Interrupted => NoPassword::Interrupted,
        _ => NoPassword::Refused(error.to_string()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_password_is_never_empty() {
        let new = |first: &str, second| new_password(Lang::En, first.into(), second).is_ok();
        assert!(new("a", "a"));
        assert!(!new("", ""));
        assert!(!new("a", "b"));
    }
}
