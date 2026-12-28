//! The installer and the zip for Windows, made for the processor they are built on. Both have
//! the same files:
//!
//! - the app, the worker and PDFium side by side;
//! - the command line alone in `bin`, the folder that goes on the PATH;
//! - a note to read and the license texts.

use std::env::consts::ARCH;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use pdfapp_core::{APP_NAME, Lang, texts};

use crate::{cli_archive, corpus, licenses, pdfium, windows_imports, worker};

#[path = "../../windows/src/identity.rs"]
mod identity;

use identity::{APP_PROGRAM, INSTALLER_ID, WINDOW_CLASS, WORKER_PROGRAM};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const ADDRESS: &str = env!("CARGO_PKG_REPOSITORY");
/// What the installer does; the names and the texts are written before it.
const SCRIPT: &str = "windows/installer/setup.iss";

pub fn make() -> Result<(), String> {
    if !cfg!(windows) {
        return Err("the Windows packages are made on Windows".into());
    }
    let (processor, allowed) = processor(ARCH)?;
    let compiler = compiler()?;
    pdfium::fetch()?;
    let target = worker::target()?;
    let dist = target.join("dist");
    let name = format!("{APP_NAME}-{VERSION}-windows-{processor}");
    let stage = dist.join(&name);
    if stage.exists() {
        fs::remove_dir_all(&stage).map_err(|e| format!("{}: {e}", stage.display()))?;
    }
    let bin = stage.join("bin");
    fs::create_dir_all(&bin).map_err(|e| format!("{}: {e}", bin.display()))?;

    let built = build(&target)?;
    let library = corpus::root().join("vendor/pdfium/pdfium.dll");
    let programs = [
        (built.join(exe(APP_PROGRAM)), stage.join(exe(APP_PROGRAM))),
        (
            built.join(exe(WORKER_PROGRAM)),
            stage.join(exe(WORKER_PROGRAM)),
        ),
        (built.join(exe(APP_NAME)), bin.join(exe(APP_NAME))),
        (library, stage.join("pdfium.dll")),
    ];
    for (from, to) in &programs {
        fs::copy(from, to).map_err(|e| format!("{}: {e}", from.display()))?;
        let file = fs::read(to).map_err(|e| format!("{}: {e}", to.display()))?;
        let names = windows_imports::check(&file).map_err(|e| format!("{}: {e}", to.display()))?;
        println!("{} imports {}", to.display(), names.join(" "));
        // PDFium is not built here.
        let private = cli_archive::private_folders();
        if let Some(place) = cli_archive::tells(&file, &private)
            && to.extension().is_some_and(|kind| kind == "exe")
        {
            return Err(format!(
                "{} tells where it was built: {place}",
                to.display()
            ));
        }
    }
    licenses::collect(Some(&stage.join("licenses")), licenses::Programs::Windows)?;
    let license = corpus::root().join("LICENSE");
    fs::copy(&license, stage.join("LICENSE.txt")).map_err(|e| format!("LICENSE: {e}"))?;
    write(&stage.join("README.txt"), &readme())?;

    let zip = zip(&dist, &name)?;
    let setup = format!("{name}-setup");
    let script = dist.join(format!("{name}.iss"));
    write(&script, &installer_script(&stage, &dist, &setup, allowed))?;
    run(Command::new(compiler).arg("/Qp").arg(&script))?;
    for file in [zip, dist.join(exe(&setup))] {
        let size = fs::metadata(&file).map_err(|e| e.to_string())?.len();
        println!("{} ({:.1} MB)", file.display(), size as f64 / 1e6);
    }
    Ok(())
}

fn exe(program: &str) -> String {
    format!("{program}.exe")
}

/// How the processor is called in the names of the files, and by the installer.
fn processor(arch: &str) -> Result<(&'static str, &'static str), String> {
    match arch {
        // Not on ARM, where it would run slowly: there is a build for it.
        "x86_64" => Ok(("x64", "x64os")),
        "aarch64" => Ok(("arm64", "arm64")),
        _ => Err(format!("no Windows package for {arch}")),
    }
}

/// The compiler of Inno Setup.
fn compiler() -> Result<PathBuf, String> {
    if let Some(named) = std::env::var_os("ISCC") {
        return Ok(named.into());
    }
    ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"]
        .iter()
        .filter_map(std::env::var_os)
        .flat_map(|folder| {
            let folder = PathBuf::from(folder);
            [
                folder.join("Inno Setup 6"),
                folder.join("Programs/Inno Setup 6"),
            ]
        })
        .map(|folder| folder.join("ISCC.exe"))
        .find(|compiler| compiler.is_file())
        .ok_or_else(|| "Inno Setup 6 is not installed: set ISCC to its ISCC.exe".into())
}

/// Builds the three programs and says where they are.
fn build(target: &Path) -> Result<PathBuf, String> {
    let triple = format!("{ARCH}-pc-windows-msvc");
    let mut cargo = Command::new(env!("CARGO"));
    cargo
        .current_dir(corpus::root())
        .args(["build", "--release", "--locked"])
        .args(["--package", "pdfapp-windows"])
        .args(["--package", "pdfapp-cli", "--package", "pdfapp-worker"])
        .args(["--target", &triple])
        .arg("--target-dir")
        .arg(target);
    // Also sets the C runtime inside the programs, as `.cargo/config.toml` does.
    cli_archive::hide_build_paths(&mut cargo);
    run(&mut cargo)?;
    Ok(target.join(triple).join("release"))
}

/// The note in both packages, in every language.
fn readme() -> String {
    let parts: Vec<String> = Lang::ALL
        .iter()
        .map(|&lang| {
            let say = |key, values: &[&str]| texts::format(lang, key, values);
            [
                say("package.readme.title", &[APP_NAME, VERSION]),
                say("package.readme.privacy", &[]),
                format!(
                    "{}\n\n    bin\\{APP_NAME} --help",
                    say("package.readme.app", &[&exe(APP_PROGRAM)])
                ),
                say("package.readme.installed", &[APP_NAME]),
                say("package.readme.keep", &[]),
                say("package.readme.smartscreen", &[]),
                say("package.readme.licenses", &[]),
                ADDRESS.to_owned(),
            ]
            .join("\r\n\r\n")
            .replace("\n\n", "\r\n\r\n")
        })
        .collect();
    parts.join("\r\n\r\n----\r\n\r\n") + "\r\n"
}

/// The names, then the script, then our texts in the languages of the installer.
fn installer_script(stage: &Path, output: &Path, file: &str, allowed: &str) -> String {
    let root = corpus::root();
    let settings = "settings.json";
    let defines = [
        ("AppName", APP_NAME.to_owned()),
        ("AppVersion", VERSION.to_owned()),
        ("Publisher", format!("The {APP_NAME} contributors")),
        ("AppUrl", ADDRESS.to_owned()),
        ("AppExe", exe(APP_PROGRAM)),
        ("WorkerExe", exe(WORKER_PROGRAM)),
        ("CliExe", exe(APP_NAME)),
        ("WindowClass", WINDOW_CLASS.to_owned()),
        ("SettingsFile", settings.to_owned()),
        ("Arch", allowed.to_owned()),
        ("Guid", INSTALLER_ID.to_owned()),
        ("Stage", stage.display().to_string()),
        ("Output", output.display().to_string()),
        ("OutputName", file.to_owned()),
        ("Icon", root.join("windows/app.ico").display().to_string()),
    ];
    // Inno Setup reads a file as UTF-8 only when it starts with this mark.
    let mut script = String::from("\u{feff}");
    for (name, value) in defines {
        script += &format!("#define {name} \"{value}\"\r\n");
    }
    // The question the installer asks Windows about its processor, and what it says if wrong.
    let (is_right, needs) = if allowed == "arm64" {
        ("IsArm64", "package.setup.needs-arm")
    } else {
        ("IsX64OS", "package.setup.needs-x64")
    };
    script += &format!("#define IsRightProcessor \"{is_right}\"\r\n");
    script += &format!(
        "#include \"{}\"\r\n\r\n[CustomMessages]\r\n",
        root.join(SCRIPT).display()
    );
    // `%1` is filled by the installer while it runs.
    let messages: [(&str, &str, &[&str]); 13] = [
        ("CommandLineGroup", "package.setup.command-line", &[]),
        ("AddToPath", "package.setup.add-to-path", &[APP_NAME]),
        ("AppOpen", "package.setup.close", &[APP_NAME]),
        ("StillRunning", "package.setup.running", &[APP_NAME]),
        (
            "DeleteSettings",
            "package.setup.delete-settings",
            &[APP_NAME],
        ),
        ("Waiting", "package.setup.waiting", &[APP_NAME]),
        ("NotResponding", "package.setup.not-responding", &[APP_NAME]),
        ("CannotReplace", "package.setup.cannot-replace", &["%1"]),
        ("CannotWrite", "package.setup.cannot-write", &["%1"]),
        ("Older", "package.setup.older", &[APP_NAME, VERSION, "%1"]),
        (
            "OtherFolder",
            "package.setup.other-folder",
            &[APP_NAME, "%1"],
        ),
        ("WrongProcessor", needs, &[]),
        ("TryAgain", "package.setup.try-again", &[]),
    ];
    let line = |lang: Lang, name: &str, key: &str, values: &[&str]| {
        // A `%` of ours is written twice, but for the places to fill.
        let text = texts::format(lang, key, values)
            .replace('%', "%%")
            .replace("%%1", "%1");
        format!("{}.{name}={text}\r\n", lang.code())
    };
    for &lang in Lang::ALL {
        for (name, key, values) in messages {
            script += &line(lang, name, key, values);
        }
    }
    // In the place of a text of Inno Setup that says to cancel, also when one can go back.
    script += "\r\n[Messages]\r\n";
    for &lang in Lang::ALL {
        script += &line(lang, "CannotContinue", "package.setup.try-again", &[]);
    }
    script
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

/// A zip with one folder, made by the tar of Windows; that of Git, which may come first, does
/// not write zip files.
fn zip(dist: &Path, folder: &str) -> Result<PathBuf, String> {
    let system = std::env::var("SystemRoot").map_err(|e| format!("SystemRoot: {e}"))?;
    let file = format!("{folder}.zip");
    let archive = dist.join(&file);
    if archive.exists() {
        fs::remove_file(&archive).map_err(|e| format!("{}: {e}", archive.display()))?;
    }
    run(Command::new(Path::new(&system).join("System32/tar.exe"))
        .current_dir(dist)
        .args(["-a", "-cf", &file, folder]))?;
    Ok(archive)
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

    fn script() -> String {
        installer_script(Path::new("stage"), Path::new("dist"), "setup", "x64os")
    }

    /// The name is in one place: the script gets it from there.
    #[test]
    fn the_installer_does_not_write_the_name_itself() {
        let written = include_str!("../../windows/installer/setup.iss");
        assert!(!written.to_lowercase().contains(APP_NAME));
        assert!(script().contains(&format!("#define AppName \"{APP_NAME}\"")));
    }

    #[test]
    fn the_installer_has_its_texts_in_every_language() {
        let script = script();
        for &lang in Lang::ALL {
            for message in ["AddToPath", "StillRunning", "DeleteSettings"] {
                let line = format!("\r\n{}.{message}=", lang.code());
                assert!(script.contains(&line), "{line}");
                let language = format!("Name: \"{}\"", lang.code());
                assert!(include_str!("../../windows/installer/setup.iss").contains(&language));
            }
        }
        assert!(!script.contains("{0}"));
        assert!(script.contains("%1"));
    }

    /// The test of the packages has nothing of the repository: what it repeats is checked here.
    #[test]
    fn the_test_of_the_packages_uses_the_same_names() {
        for test in [
            include_str!("../../windows/installer/test-packages.ps1"),
            include_str!("../../windows/installer/test-wizard.ps1"),
        ] {
            assert!(test.contains(&format!("'{WINDOW_CLASS}'")));
            assert!(test.contains(&format!("'{{{INSTALLER_ID}}}_is1'")));
        }
    }

    #[test]
    fn the_note_is_in_every_language() {
        let note = readme();
        for &lang in Lang::ALL {
            assert!(note.contains(texts::get(lang, "package.readme.smartscreen")));
        }
        assert!(!note.contains('{'), "{note}");
    }
}
