//! Reading passwords from the terminal or from the standard input. Never from the arguments:
//! every program on the computer can read those.

use std::io::{self, BufRead, IsTerminal};

use pdfapp_core::{Lang, Secret, texts};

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

/// Asks for the password of a file.
pub fn ask(lang: Lang, file: &str) -> Result<Secret, String> {
    prompt(&texts::format(lang, "cli.password-of", &[file]))
}

/// Asks for a new password, twice: a typing mistake would lock the file for ever.
pub fn ask_new(lang: Lang) -> Result<Secret, String> {
    let first = prompt(texts::get(lang, "cli.new-password"))?;
    let second = prompt(texts::get(lang, "cli.repeat-password"))?;
    if first == second {
        Ok(first)
    } else {
        Err(texts::get(lang, "cli.passwords-differ").to_owned())
    }
}

fn prompt(text: &str) -> Result<Secret, String> {
    rpassword::prompt_password(text)
        .map(Secret::new)
        .map_err(|error| error.to_string())
}
