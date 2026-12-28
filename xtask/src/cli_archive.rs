//! The archive with the command line alone: the program, the worker and PDFium side by side,
//! with a note to read and the license texts. It is made for the system it runs on; on a Mac, for
//! both processors.

use std::env::consts::{ARCH, DLL_PREFIX, DLL_SUFFIX, EXE_SUFFIX, OS};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use pdfapp_core::{APP_NAME, Lang, texts};

use crate::{corpus, licenses, pdfium, worker};

const VERSION: &str = env!("CARGO_PKG_VERSION");

pub fn make() -> Result<(), String> {
    pdfium::fetch()?;
    let target = worker::target()?;
    let dist = target.join("dist");
    let name = folder_name(OS, ARCH)?;
    let stage = dist.join(&name);
    if stage.exists() {
        fs::remove_dir_all(&stage).map_err(|e| format!("{}: {e}", stage.display()))?;
    }
    fs::create_dir_all(&stage).map_err(|e| format!("{}: {e}", stage.display()))?;

    let targets = build(&target)?;
    let built = |folder: &str, program: &str| target.join(folder).join("release").join(program);
    for program in [APP_NAME, "pdfapp-worker"] {
        let file = format!("{program}{EXE_SUFFIX}");
        let dest = stage.join(&file);
        if OS == "macos" {
            let parts = targets.iter().map(|triple| built(triple, &file));
            run(Command::new("lipo")
                .arg("-create")
                .args(parts)
                .arg("-output")
                .arg(&dest))?;
        } else {
            copy(&built(&targets[0], &file), &dest)?;
        }
    }
    let library = format!("{DLL_PREFIX}pdfium{DLL_SUFFIX}");
    copy(
        &corpus::root().join("vendor/pdfium").join(&library),
        &stage.join(&library),
    )?;
    if OS == "macos" {
        // The library as it is downloaded tells where it was built.
        run(Command::new("strip").arg("-S").arg(stage.join(&library)))?;
        // Without an identity: Apple Silicon refuses programs with no signature at all.
        for file in [&library, "pdfapp-worker", APP_NAME] {
            run(Command::new("codesign")
                .args(["--force", "--sign", "-"])
                .arg(stage.join(file)))?;
        }
    }
    licenses::collect(Some(&stage.join("licenses")))?;
    fs::write(stage.join("README.txt"), readme(&name)).map_err(|e| format!("README.txt: {e}"))?;

    let archive = pack(&dist, &name)?;
    let size = fs::metadata(&archive).map_err(|e| e.to_string())?.len();
    println!("{} ({:.1} MB)", archive.display(), size as f64 / 1e6);
    Ok(())
}

/// `pdfapp-cli-<version>-<system>-<processor>`, with the names each system gives to processors.
fn folder_name(os: &str, arch: &str) -> Result<String, String> {
    let processor = match (os, arch) {
        ("macos", _) => "universal",
        ("windows", "x86_64") => "x64",
        ("windows", "aarch64") => "arm64",
        ("linux", "x86_64" | "aarch64") => arch,
        _ => return Err(format!("no archive for {os} on {arch}")),
    };
    Ok(format!("{APP_NAME}-cli-{VERSION}-{os}-{processor}"))
}

/// Builds the two programs and says for which targets.
fn build(target: &Path) -> Result<Vec<String>, String> {
    let targets: Vec<String> = match OS {
        "macos" => vec!["aarch64-apple-darwin".into(), "x86_64-apple-darwin".into()],
        "windows" => vec![format!("{ARCH}-pc-windows-msvc")],
        _ => vec![format!("{ARCH}-unknown-linux-gnu")],
    };
    for triple in &targets {
        let mut cargo = Command::new(env!("CARGO"));
        cargo
            .current_dir(corpus::root())
            .args(["build", "--release", "--locked"])
            .args(["--package", "pdfapp-cli", "--package", "pdfapp-worker"])
            .args(["--target", triple])
            .arg("--target-dir")
            .arg(target);
        if OS == "macos" {
            // The same oldest system as the app.
            cargo.env("MACOSX_DEPLOYMENT_TARGET", "14.0");
        }
        if OS != "windows" {
            hide_build_paths(&mut cargo);
        }
        run(&mut cargo)?;
    }
    Ok(targets)
}

/// What people download must not tell where it was built: the compilers write the paths of the
/// sources in the messages of the errors. The last rule that matches wins. Not on Windows, where
/// these flags would take the place of those in `.cargo/config.toml`.
fn hide_build_paths(cargo: &mut Command) {
    let home = std::env::var("HOME").unwrap_or_default();
    let cargo_home = std::env::var("CARGO_HOME").unwrap_or_else(|_| format!("{home}/.cargo"));
    let rules = [
        format!("{home}=home"),
        format!("{cargo_home}/registry/src=crates"),
        format!("{}={APP_NAME}", corpus::root().display()),
    ];
    let rust: Vec<String> = rules
        .iter()
        .map(|rule| format!("--remap-path-prefix={rule}"))
        .collect();
    let c: Vec<String> = rules
        .iter()
        .map(|rule| format!("'-ffile-prefix-map={rule}'"))
        .collect();
    // Not RUSTFLAGS and plain CFLAGS: they cannot hold a path with a space.
    cargo
        .env("CARGO_ENCODED_RUSTFLAGS", rust.join("\x1f"))
        .env("CC_SHELL_ESCAPED_FLAGS", "1")
        .env("CFLAGS", c.join(" "))
        .env("CXXFLAGS", c.join(" "));
}

/// The note in the archive, in every language.
fn readme(folder: &str) -> String {
    let command = if OS == "windows" {
        format!(".\\{APP_NAME} --help")
    } else {
        format!("./{APP_NAME} --help")
    };
    let how = match OS {
        "macos" => format!("xattr -dr com.apple.quarantine {folder}"),
        "linux" => format!("ln -s \"$PWD/{APP_NAME}\" ~/.local/bin/{APP_NAME}"),
        _ => String::new(),
    };
    let parts: Vec<String> = Lang::ALL
        .iter()
        .map(|&lang| {
            let say = |key| texts::format(lang, key, &[APP_NAME, VERSION]);
            [
                say("cli.readme.title"),
                say("cli.readme.privacy"),
                say("cli.readme.keep"),
                format!("{}\n\n    {command}", say("cli.readme.run")),
                format!("{}\n\n    {how}", say("cli.readme.system"))
                    .trim_end()
                    .to_owned(),
                say("cli.readme.licenses"),
            ]
            .join("\n\n")
        })
        .collect();
    parts.join("\n\n----\n\n") + "\n"
}

/// The folder in an archive of the usual kind of the system. It does not say who made it.
fn pack(dist: &Path, folder: &str) -> Result<PathBuf, String> {
    let (file, tar, options): (String, PathBuf, &[&str]) = match OS {
        "windows" => {
            // The tar of Windows writes zip files; that of Git, which may come first, does not.
            let system = std::env::var("SystemRoot").map_err(|e| format!("SystemRoot: {e}"))?;
            let tar = Path::new(&system).join("System32/tar.exe");
            (format!("{folder}.zip"), tar, &["-a", "-cf"])
        }
        "macos" => (
            format!("{folder}.tar.gz"),
            "tar".into(),
            &[
                "--uid", "0", "--gid", "0", "--uname", "", "--gname", "", "-czf",
            ],
        ),
        _ => (
            format!("{folder}.tar.gz"),
            "tar".into(),
            &["--owner=0", "--group=0", "--numeric-owner", "-czf"],
        ),
    };
    let archive = dist.join(&file);
    if archive.exists() {
        fs::remove_file(&archive).map_err(|e| format!("{}: {e}", archive.display()))?;
    }
    // Relative names: GNU tar takes `C:` for the name of a host.
    run(Command::new(tar)
        .current_dir(dist)
        // No files of the Finder's attributes beside the real ones.
        .env("COPYFILE_DISABLE", "1")
        .args(options)
        .args([&file, folder]))?;
    Ok(archive)
}

fn copy(from: &Path, to: &Path) -> Result<(), String> {
    fs::copy(from, to)
        .map(drop)
        .map_err(|e| format!("{}: {e}", from.display()))
}

fn run(command: &mut Command) -> Result<(), String> {
    let program = command.get_program().to_string_lossy().into_owned();
    match command.status() {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => Err(format!("{program} failed: {status}")),
        Err(error) => Err(format!("cannot run {program}: {error}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_system_names_the_processors_its_own_way() {
        let name = |os, arch| folder_name(os, arch).unwrap();
        let start = format!("{APP_NAME}-cli-{VERSION}");
        assert_eq!(name("macos", "aarch64"), format!("{start}-macos-universal"));
        assert_eq!(name("linux", "aarch64"), format!("{start}-linux-aarch64"));
        assert_eq!(name("windows", "x86_64"), format!("{start}-windows-x64"));
        assert_eq!(name("windows", "aarch64"), format!("{start}-windows-arm64"));
        assert!(folder_name("linux", "riscv64").is_err());
    }

    #[test]
    fn the_note_is_in_every_language() {
        let note = readme("folder");
        for &lang in Lang::ALL {
            let privacy = texts::get(lang, "cli.readme.privacy");
            assert!(note.contains(privacy), "{note}");
        }
        assert!(!note.contains('{'), "{note}");
    }
}
