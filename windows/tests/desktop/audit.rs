//! Every screen against the rules of Microsoft, with Axe.Windows: the same that Accessibility
//! Insights uses. It is only a tool of these tests, and `tools/axe-windows.ps1` gets it.

use std::cell::RefCell;
use std::path::PathBuf;
use std::process::Command;
use std::time::Instant;

use pdfapp_core::texts;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

use crate::harness::{App, Desktop, PICTURES, wait};
use crate::pages::GRID;
use crate::samples::*;
use crate::screen::HighContrast;
use crate::tools::{args, text};

pub struct Audit {
    program: PathBuf,
    faults: RefCell<Vec<String>>,
}

impl Audit {
    pub fn new() -> Audit {
        let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("axe-windows");
        let program = folder.join("2.4.2/AxeWindowsCLI.exe");
        if !program.is_file() {
            let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tools/axe-windows.ps1");
            let status = Command::new("powershell")
                .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", script])
                .arg("-Folder")
                .arg(&folder)
                .status()
                .unwrap();
            assert!(status.success(), "Axe.Windows did not come: {status}");
        }
        Audit {
            program,
            faults: RefCell::default(),
        }
    }

    pub fn look(&self, app: &App, screen: &str) {
        let start = Instant::now();
        let output = Command::new(&self.program)
            .args(["--processid", &app.process().to_string()])
            .args(["--scanid", screen, "--verbosity", "verbose"])
            .args(["--outputdirectory", &format!("{PICTURES}/axe")])
            // One is kept, to see that the elements of the window are really looked at.
            .args((screen == "empty").then_some("--alwayssavetestfile"))
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&output.stdout).into_owned();
        println!("{screen}: {:?}, {}", start.elapsed(), output.status);
        match output.status.code() {
            Some(0) => {}
            // There are faults, or it could not look at all.
            _ => self
                .faults
                .borrow_mut()
                .push(format!("== {screen}\n{said}")),
        }
    }
}

impl Drop for Audit {
    fn drop(&mut self) {
        let faults = self.faults.borrow().join("\n");
        let _ = std::fs::write(format!("{PICTURES}/axe.txt"), &faults);
    }
}

fn open<'a>(desktop: &'a Desktop, files: &[PathBuf]) -> App<'a> {
    let app = desktop.open(args(files));
    if !files.is_empty() {
        app.wait_files(files.len());
        wait("what is known of the files", || {
            let files = app.files();
            files
                .iter()
                .all(|file| file.name().contains(','))
                .then_some(())
        });
    }
    app
}

fn every_screen(desktop: &Desktop, audit: &Audit, look: &str) {
    let folder = Folder::new();
    let see = |app: &App, screen: &str| {
        app.settled();
        audit.look(app, &format!("{screen}{look}"));
    };
    let lease = folder.add("Lease agreement.pdf", &lease(6));
    let locked = folder.locked("Payslips 2026.pdf", "secret");
    let broken = folder.add("Scan broken.pdf", b"nothing");

    let app = open(desktop, &[]);
    see(&app, "empty");
    app.press(VK_F10);
    wait("the menu", || app.window_of_class("#32768"));
    audit.look(&app, &format!("menu{look}"));
    app.press(VK_ESCAPE);
    app.use_it("tool.images-to-pdf");
    app.by_id("start");
    see(&app, "images-to-pdf");
    app.use_it("back");
    app.press(VK_F1);
    app.by_id("dialog.title");
    see(&app, "shortcuts");
    app.press(VK_ESCAPE);
    app.wait_gone("dialog");
    app.press(VK_F10);
    app.pick(&texts::format(
        pdfapp_core::Lang::En,
        "app.menu.about",
        &["pdfapp"],
    ));
    app.by_id("about.version");
    see(&app, "about");
    app.close();

    let app = open(desktop, &[lease.clone(), locked, broken]);
    see(&app, "files");
    app.press_with(&[VK_CONTROL], VK_F);
    app.wait_for_focus("search");
    app.write("zzz");
    app.by_id("tools.nothing");
    see(&app, "nothing-found");
    app.press(VK_ESCAPE);
    app.use_it("tool.merge");
    app.by_id("option.new-password");
    see(&app, "merge");
    app.use_it("notes.unlock");
    app.wait_for_focus("dialog.password");
    app.write("wrong");
    app.press(VK_RETURN);
    app.wait_name("dialog.problem", text("error.wrong-password"));
    see(&app, "password");
    app.press(VK_ESCAPE);
    app.wait_gone("dialog");
    app.use_it("back");
    for tool in ["pdf-to-images", "protect", "rotate"] {
        app.use_it(&format!("tool.{tool}"));
        app.by_id("start");
        see(&app, tool);
        app.use_it("back");
    }
    app.use_it("tool.split");
    app.by_id("option.mode.every").select();
    app.by_id("option.every").set_value("0");
    app.by_id("option.every.problem");
    see(&app, "split-every");
    app.close();

    let app = open(desktop, std::slice::from_ref(&lease));
    for tool in ["organize", "split", "extract"] {
        app.use_it(&format!("tool.{tool}"));
        app.by_id(GRID);
        see(&app, &format!("pages-{tool}"));
        app.use_it("back");
    }
    app.use_it("tool.edit");
    app.by_id("editor.board");
    see(&app, "editor");
    app.use_it("editor.shapes");
    app.pick(text("app.editor.tool.rectangle"));
    app.use_it("property.do.Insert");
    app.by_id("property.fill.other");
    see(&app, "editor-shape");
    app.press(VK_ESCAPE);
    app.use_it("editor.tool.text");
    app.use_it("property.do.Insert");
    app.write("Mario Rossi 😀");
    app.by_id("editor.warning");
    see(&app, "editor-writing");
    app.press(VK_ESCAPE);
    app.use_it("editor.tool.signature");
    app.by_id("dialog.pad");
    see(&app, "editor-signing");
    app.press(VK_ESCAPE);
    app.wait_gone("dialog");
    app.press(VK_F1);
    app.by_id("dialog.title");
    see(&app, "editor-shortcuts");
    app.press(VK_ESCAPE);
    app.wait_gone("dialog");
    app.use_it("start");
    app.by_id("result.title");
    see(&app, "editor-saved");
    app.use_it("back");
    app.use_it("tool.compress");
    app.use_it("start");
    app.by_id("result.detail");
    see(&app, "result");
    app.close();

    let damaged = [
        lease,
        folder.add("Old lease.pdf", &damaged()),
        folder.add("Scan.pdf", b"nothing"),
    ];
    let app = open(desktop, &damaged);
    app.use_it("tool.rotate");
    app.use_it("start");
    app.by_id("problem.0.title");
    see(&app, "problems");
    app.close();

    let app = open(desktop, &[folder.numbered("long.pdf", 1500)]);
    app.use_it("tool.pdf-to-images");
    app.by_id("option.dpi.300").select();
    app.use_it("start");
    app.by_id("progress");
    audit.look(&app, &format!("progress{look}"));
    app.press(VK_ESCAPE);
    app.by_id("start");
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn every_screen_follows_the_rules_of_microsoft() {
    let desktop = Desktop::take();
    let audit = Audit::new();
    every_screen(&desktop, &audit, "");
    let contrast = HighContrast::on();
    every_screen(&desktop, &audit, "-contrast");
    drop(contrast);
    let faults = audit.faults.borrow().join("\n");
    assert!(faults.is_empty(), "{faults}");
}
