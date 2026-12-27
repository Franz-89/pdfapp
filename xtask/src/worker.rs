//! The worker that the harnesses drive, built the way it would be shipped.

use std::path::PathBuf;
use std::process::Command;

use crate::corpus;

/// The build folder: xtask itself runs from `<target>/<profile>/`.
pub fn target() -> Result<PathBuf, String> {
    let program = std::env::current_exe().map_err(|e| e.to_string())?;
    program
        .parent()
        .and_then(|profile| profile.parent())
        .map(PathBuf::from)
        .ok_or_else(|| "cannot tell where the build folder is".into())
}

pub fn build() -> Result<PathBuf, String> {
    let target = target()?;
    let status = Command::new(env!("CARGO"))
        .current_dir(corpus::root())
        .args([
            "build",
            "--release",
            "--quiet",
            "--package",
            "pdfapp-worker",
        ])
        .arg("--target-dir")
        .arg(&target)
        .status()
        .map_err(|e| format!("cannot run cargo: {e}"))?;
    if !status.success() {
        return Err("the worker does not build".into());
    }
    let name = format!("pdfapp-worker{}", std::env::consts::EXE_SUFFIX);
    Ok(target.join("release").join(name))
}
