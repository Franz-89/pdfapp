//! The license texts to give out together with the command line and the worker.

use std::path::Path;
use std::process::Command;

use crate::{corpus, worker};

/// The one list of what goes where: the Mac app is built with it too.
const COLLECTOR: &str = "macos/tools/collect-licenses.py";

/// Which programs the texts travel with.
#[derive(Clone, Copy)]
pub enum Programs {
    CommandLine,
    /// The app, the command line and the worker.
    Windows,
}

pub fn collect(folder: Option<&Path>, programs: Programs) -> Result<(), String> {
    let folder = match folder {
        Some(folder) => folder.to_owned(),
        None => worker::target()?.join("licenses"),
    };
    // The usual name of Python 3 is not the same on every system.
    let python = if cfg!(windows) { "python" } else { "python3" };
    let status = Command::new(python)
        .arg(corpus::root().join(COLLECTOR))
        .arg(corpus::root())
        .arg(&folder)
        .arg(match programs {
            Programs::CommandLine => "--command-line",
            Programs::Windows => "--windows",
        })
        .status()
        .map_err(|e| format!("cannot run {python}, which this needs: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err("the license texts were not collected".into())
    }
}
