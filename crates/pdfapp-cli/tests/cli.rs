//! The command as people use it, with the real worker.
//!
//! The worker is another package: run the tests of the whole workspace to build it.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use pdfapp_testkit::{Permissions, encrypt, labels, numbered, rotations};
use serde_json::Value;
use tempfile::TempDir;

struct Desk(TempDir);

struct Said {
    code: i32,
    out: String,
    err: String,
}

impl Desk {
    fn new() -> Desk {
        let program = Path::new(env!("CARGO_BIN_EXE_pdfapp"));
        let worker = format!("pdfapp-worker{}", std::env::consts::EXE_SUFFIX);
        assert!(
            program.with_file_name(worker).is_file(),
            "the worker is not built: run cargo build -p pdfapp-worker, or cargo test --workspace"
        );
        Desk(tempfile::tempdir().unwrap())
    }

    fn at(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    fn write(&self, name: &str, bytes: impl AsRef<[u8]>) {
        fs::write(self.at(name), bytes).unwrap();
    }

    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(self.0.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    /// Runs the command in the folder, in English, with this standard input.
    fn run(&self, args: &str, input: &str) -> Said {
        self.run_in("en", args, input)
    }

    fn run_in(&self, lang: &str, args: &str, input: &str) -> Said {
        let mut child = Command::new(env!("CARGO_BIN_EXE_pdfapp"))
            .args(["--lang", lang])
            .args(args.split_whitespace())
            .current_dir(self.0.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // It may not read it.
        let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
        let output = child.wait_with_output().unwrap();
        Said {
            code: output.status.code().unwrap(),
            out: String::from_utf8(output.stdout).unwrap(),
            err: String::from_utf8(output.stderr).unwrap(),
        }
    }
}

#[test]
fn rotate_two_files() {
    let desk = Desk::new();
    desk.write("a.pdf", numbered(3));
    desk.write("b.pdf", numbered(1));
    let said = desk.run("rotate --angle 270 --pages 1 a.pdf b.pdf", "");
    assert_eq!(said.code, 0, "{}", said.err);
    assert_eq!(said.err, "");
    assert!(said.out.contains("a.pdf -> a-rotated.pdf"), "{}", said.out);
    assert_eq!(rotations(&desk.at("a-rotated.pdf"), None), [270, 0, 0]);
    assert_eq!(
        desk.names(),
        ["a-rotated.pdf", "a.pdf", "b-rotated.pdf", "b.pdf"]
    );
}

#[test]
fn results_in_another_folder() {
    let desk = Desk::new();
    desk.write("a.pdf", numbered(1));
    fs::create_dir(desk.at("out")).unwrap();
    let said = desk.run("--lang it rotate a.pdf --output out", "");
    assert_eq!(said.code, 2, "--lang twice: {}", said.err);
    assert_eq!(desk.run("rotate a.pdf --output out", "").code, 0);
    assert!(desk.at("out").join("a-rotated.pdf").is_file());
    let said = desk.run("rotate a.pdf --output missing", "");
    assert_eq!(said.code, 1);
    assert!(said.err.contains("destination folder"), "{}", said.err);
}

#[test]
fn json_describes_every_file() {
    let desk = Desk::new();
    desk.write("a.pdf", numbered(1));
    desk.write("b.pdf", "not a pdf");
    let said = desk.run("rotate --json b.pdf missing.pdf a.pdf", "");
    assert_eq!(said.code, 1);
    let json: Value = serde_json::from_str(&said.out).unwrap();
    assert_eq!(json["tool"], "rotate");
    assert_eq!(json["cancelled"], false);
    let files = json["files"].as_array().unwrap();
    assert_eq!(files.len(), 3);
    assert_eq!(files[0]["inputs"][0], "b.pdf");
    assert_eq!(files[0]["error"]["code"], "not-a-pdf");
    assert_eq!(files[1]["error"]["code"], "file-not-found");
    assert_eq!(files[2]["error"], Value::Null);
    let output = files[2]["outputs"][0].as_str().unwrap();
    assert!(output.ends_with("a-rotated.pdf"));
    assert!(files[2]["bytes_after"].as_u64().unwrap() > 0);
}

#[test]
fn a_protected_file_needs_its_password() {
    let desk = Desk::new();
    let bytes = encrypt(&numbered(2), "hunter2", "owner", Permissions::All);
    desk.write("a.pdf", bytes);

    let said = desk.run("rotate a.pdf", "");
    assert_eq!(said.code, 1);
    assert!(said.err.contains("password is needed"), "{}", said.err);

    let said = desk.run("rotate --password-stdin a.pdf", "wrong-one\n");
    assert_eq!(said.code, 1);
    assert!(said.err.contains("password is wrong"), "{}", said.err);
    assert!(!said.err.contains("wrong-one"));

    let said = desk.run("rotate --password-stdin a.pdf", "hunter2\r\n");
    assert_eq!(said.code, 0, "{}", said.err);
    let result = desk.at("a-rotated.pdf");
    assert_eq!(labels(&result, Some("hunter2")), ["1", "2"]);
    assert!(!format!("{}{}", said.out, said.err).contains("hunter2"));

    let said = desk.run("rotate --password-stdin a.pdf", "");
    assert_eq!(said.code, 2);
}

#[test]
fn mistakes_have_their_own_exit_code() {
    let desk = Desk::new();
    desk.write("a.pdf", numbered(1));
    for (args, expected) in [
        ("rotate --pages 8-3 a.pdf", "3-8"),
        ("rotate --angle 45 a.pdf", "90, 180, 270"),
        ("explode a.pdf", "explode"),
        ("merge a.pdf", "at least 2"),
        ("protect a.pdf", "new-password"),
        ("rotate", "at least one file"),
    ] {
        let said = desk.run(args, "");
        assert_eq!(said.code, 2, "{args}: {}", said.err);
        assert!(said.err.contains(expected), "{args}: {}", said.err);
        assert_eq!(said.out, "");
    }
    // Only the document knows how many pages there are.
    let said = desk.run("rotate --pages 1-999 a.pdf", "");
    assert_eq!(said.code, 1);
    assert!(said.err.contains("Page 999 does not exist"), "{}", said.err);
    assert_eq!(desk.names(), ["a.pdf"]);
}

#[test]
fn the_help_lists_every_tool() {
    let desk = Desk::new();
    let said = desk.run("--help", "");
    assert_eq!(said.code, 0);
    for spec in pdfapp_core::all_tools() {
        assert!(said.out.contains(spec.id.as_str()), "{}", spec.id);
    }
}

/// The example of the README, as someone who copies it would run it.
#[test]
fn the_edits_of_the_readme_are_written() {
    const README: &str = include_str!("../../../README.md");
    // On Windows git may write the ends of line of that system.
    let readme = README.replace("\r\n", "\n");
    let (_, after) = readme.split_once("```json\n").unwrap();
    let (example, _) = after.split_once("```").unwrap();

    let desk = Desk::new();
    desk.write("contract.pdf", numbered(2));
    fs::create_dir(desk.at("stamps")).unwrap();
    desk.write("stamps/approved.json", example);
    let mut stamp = Vec::new();
    let mut encoder = png::Encoder::new(&mut stamp, 1, 1);
    encoder.set_color(png::ColorType::Rgba);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&[200, 0, 0, 128]).unwrap();
    writer.finish().unwrap();
    desk.write("stamps/stamp.png", stamp);

    // The image is found from the folder of the list, not from where the command runs.
    let said = desk.run("edit contract.pdf --edits stamps/approved.json", "");
    assert_eq!((said.code, said.err.as_str()), (0, ""));
    let result = desk.at("contract-edited.pdf");
    assert_eq!(labels(&result, None), ["1", "2"]);
    let pdf = pdfapp_testkit::open(&result, None);
    let content = pdf.get_page(0).unwrap().get_page_content_data().unwrap();
    let content = String::from_utf8(content.to_vec()).unwrap();
    for operator in [" TJ", " Do", " rg", " gs"] {
        assert!(content.contains(operator), "{operator} in {content}");
    }
}

#[test]
fn a_mistake_in_the_edits_says_where_it_is_and_not_what_was_written() {
    let desk = Desk::new();
    desk.write("a.pdf", numbered(1));
    let place = r#""placement": {"center": {"x": 9, "y": 9}, "size": {"width": 90, "height": 9}}"#;
    let with = |content: &str| {
        format!(r#"{{"version": 1, "objects": [{{"page": 1, {place}, "content": {content}}}]}}"#)
    };
    let of_page_9 = with(r#"{"text": {"text": "secret"}}"#).replace("\"page\": 1", "\"page\": 9");
    for (list, code, expected) in [
        (
            "{\n \"version\": 1,\n secret".to_owned(),
            2,
            "line 3, column 2",
        ),
        (with(r#"{"text": {"secret": "a"}}"#), 2, "line 1, column"),
        (
            with(r#"{"text": {"text": "secret", "size": 0}}"#),
            2,
            "object 1: “content.text.size”",
        ),
        (with(r#"{"image": 0}"#), 2, "object 1: “content.image”"),
        (r#"{"version": 2}"#.to_owned(), 2, "version 2"),
        (
            with(r#"{"text": {"text": "secret 漢"}}"#),
            1,
            "漢 (object 1)",
        ),
        (of_page_9, 1, "Object 1 is on page 9"),
    ] {
        desk.write("list.json", &list);
        let said = desk.run("edit a.pdf --edits list.json", "");
        assert_eq!(said.code, code, "{list}: {}", said.err);
        assert!(said.err.contains(expected), "{list}: {}", said.err);
        assert!(!said.err.contains("secret"), "{}", said.err);
        assert_eq!(desk.names(), ["a.pdf", "list.json"]);
    }
    let said = desk.run("edit a.pdf --edits missing.json", "");
    assert_eq!(said.code, 2);
    assert!(said.err.contains("missing.json"), "{}", said.err);
    // The reason is in the language of the person too.
    desk.write("list.json", with(r#"{"text": {"text": 3}}"#));
    let said = desk.run_in("it", "edit a.pdf --edits list.json", "");
    assert!(said.err.contains("qui serve un testo"), "{}", said.err);
    let said = desk.run("edit a.pdf b.pdf --edits list.json", "");
    assert_eq!(said.code, 2);
    assert!(
        said.err.contains("“b.pdf” is one file too many"),
        "{}",
        said.err
    );
    let said = desk.run("edit a.pdf", "");
    assert_eq!(said.code, 2);
    assert!(said.err.contains("--edits"), "{}", said.err);
    let list =
        with(r#"{"image": 0}"#).replace("\"objects\"", "\"images\": [\"gone.png\"], \"objects\"");
    desk.write("list.json", list);
    let said = desk.run("edit --json a.pdf --edits list.json", "");
    let json: Value = serde_json::from_str(&said.out).unwrap();
    assert_eq!(json["files"][0]["error"]["code"], "file-not-found");
    assert_eq!(json["files"][0]["error"]["input"], "gone.png");
}

/// Ctrl+C, as the terminal sends it: to the whole group of processes.
#[cfg(unix)]
#[test]
fn ctrl_c_leaves_nothing_behind() {
    use std::os::unix::process::CommandExt;
    use std::time::{Duration, Instant};

    let desk = Desk::new();
    desk.write("a.pdf", numbered(60_000));
    let mut child = Command::new(env!("CARGO_BIN_EXE_pdfapp"))
        .args(["rotate", "a.pdf"])
        .current_dir(desk.0.path())
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .unwrap();
    let start = Instant::now();
    while desk.names().len() < 2 {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "it did not start"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    let killed = Command::new("kill")
        .args(["-INT", "--", &format!("-{}", child.id())])
        .status()
        .unwrap();
    assert!(killed.success());
    assert_eq!(child.wait().unwrap().code(), Some(130));
    assert_eq!(desk.names(), ["a.pdf"]);
}

/// The pages of a long document are shared among several workers: each sees the damage.
#[test]
fn a_damaged_original_is_told_once_for_all_its_pages() {
    let desk = Desk::new();
    let mut pdf = numbered(40);
    // The table of objects is not where the file says.
    let end = pdf.windows(9).rposition(|w| w == b"startxref").unwrap();
    pdf.truncate(end);
    pdf.extend(b"startxref\n9\n%%EOF\n");
    desk.write("a.pdf", pdf);
    let said = desk.run("pdf-to-images a.pdf", "");
    assert_eq!(said.code, 0, "{}", said.err);
    let both = format!("{}{}", said.out, said.err);
    assert_eq!(both.matches("original is damaged").count(), 1, "{both}");
}

#[test]
fn a_name_that_starts_with_a_hyphen_follows_two_hyphens() {
    let desk = Desk::new();
    desk.write("-draft.pdf", numbered(1));
    let said = desk.run("rotate -- -draft.pdf", "");
    assert_eq!(said.code, 0, "{}", said.err);
    assert!(
        desk.at("-draft-rotated.pdf").is_file(),
        "{:?}",
        desk.names()
    );

    let said = desk.run("rotate -draft.pdf", "");
    assert_eq!(said.code, 2, "{}", said.err);
    assert!(said.err.contains("write --"), "{}", said.err);
    assert!(said.err.contains("pdfapp rotate --help"), "{}", said.err);
}

#[test]
fn a_password_that_nobody_can_type_is_not_left_out() {
    let desk = Desk::new();
    desk.write("a.pdf", numbered(1));
    desk.write("b.pdf", numbered(1));
    let said = desk.run("merge a.pdf b.pdf --new-password", "");
    assert_eq!(said.code, 2, "{}", said.out);
    assert!(said.err.contains("--new-password-stdin"), "{}", said.err);
    assert_eq!(desk.names(), ["a.pdf", "b.pdf"]);
}

/// The shell of Windows passes `*.pdf` as it is written: the program expands it.
#[cfg(windows)]
#[test]
fn patterns_are_expanded_by_the_program() {
    let desk = Desk::new();
    desk.write("one.pdf", numbered(1));
    desk.write("two words.pdf", numbered(1));
    desk.write("notes.txt", "not for us");
    let said = desk.run("rotate *.pdf", "");
    assert_eq!(said.code, 0, "{}", said.err);
    assert!(desk.at("one-rotated.pdf").is_file(), "{:?}", desk.names());
    assert!(
        desk.at("two words-rotated.pdf").is_file(),
        "{:?}",
        desk.names()
    );
}

/// The command on a terminal of its own, where passwords can be typed.
#[cfg(unix)]
mod terminal {
    use std::fs::File;
    use std::io::Read;
    use std::os::fd::{FromRawFd, OwnedFd};
    use std::os::unix::process::CommandExt;
    use std::sync::mpsc;
    use std::thread;
    use std::time::{Duration, Instant};

    use super::*;

    /// Types each answer when its question has appeared. Returns the exit code and what was on
    /// the screen.
    fn typing(desk: &Desk, args: &str, dialogue: &[(&str, &str)]) -> (i32, String) {
        let (mut ours, mut theirs) = (0, 0);
        // SAFETY: the two numbers are places for the descriptors; the rest may be null.
        let opened = unsafe {
            libc::openpty(
                &mut ours,
                &mut theirs,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        assert_eq!(opened, 0);
        // SAFETY: both were just opened and belong to nobody else.
        let (ours, theirs) = unsafe { (OwnedFd::from_raw_fd(ours), OwnedFd::from_raw_fd(theirs)) };
        let mut command = Command::new(env!("CARGO_BIN_EXE_pdfapp"));
        command
            .args(["--lang", "en"])
            .args(args.split_whitespace())
            .current_dir(desk.0.path())
            .stdin(theirs.try_clone().unwrap())
            .stdout(theirs.try_clone().unwrap())
            .stderr(theirs);
        // SAFETY: only calls that are allowed between fork and exec.
        unsafe {
            command.pre_exec(|| {
                // The terminal becomes that of the process, which is what `/dev/tty` opens.
                if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY as _, 0) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let mut child = command.spawn().unwrap();
        drop(command);

        let mut keyboard = File::from(ours);
        let mut reader = keyboard.try_clone().unwrap();
        let (sender, shown) = mpsc::channel();
        thread::spawn(move || {
            let mut bytes = [0; 256];
            while let Ok(read @ 1..) = reader.read(&mut bytes) {
                if sender.send(bytes[..read].to_vec()).is_err() {
                    break;
                }
            }
        });
        let deadline = Instant::now() + Duration::from_secs(60);
        let mut screen = String::new();
        let mut seen = 0;
        for (question, answer) in dialogue {
            while !screen[seen..].contains(question) {
                let left = deadline.saturating_duration_since(Instant::now());
                let bytes = shown
                    .recv_timeout(left)
                    .unwrap_or_else(|_| panic!("no {question:?} in {screen:?}"));
                screen += &String::from_utf8_lossy(&bytes);
            }
            seen = screen.len();
            // The question is written a moment before the terminal stops showing what is typed.
            thread::sleep(Duration::from_millis(200));
            keyboard.write_all(answer.as_bytes()).unwrap();
        }
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            if Instant::now() > deadline {
                let _ = child.kill();
                panic!("still running: {screen:?}");
            }
            while let Ok(bytes) = shown.try_recv() {
                screen += &String::from_utf8_lossy(&bytes);
            }
            thread::sleep(Duration::from_millis(10));
        };
        while let Ok(bytes) = shown.recv_timeout(Duration::from_millis(200)) {
            screen += &String::from_utf8_lossy(&bytes);
        }
        (status.code().unwrap_or(-1), screen)
    }

    #[test]
    fn an_empty_new_password_writes_nothing() {
        let desk = Desk::new();
        desk.write("a.pdf", numbered(1));
        desk.write("b.pdf", numbered(1));
        let (code, screen) = typing(
            &desk,
            "merge a.pdf b.pdf --new-password",
            &[("New password", "\n"), ("Repeat", "\n")],
        );
        assert_eq!(code, 2, "{screen}");
        assert!(screen.contains("empty"), "{screen}");
        assert_eq!(desk.names(), ["a.pdf", "b.pdf"]);
    }

    #[test]
    fn ctrl_c_at_a_password_question_stops_everything() {
        let desk = Desk::new();
        for name in ["a.pdf", "b.pdf"] {
            desk.write(
                name,
                encrypt(&numbered(1), "secret", "secret", Permissions::All),
            );
        }
        let (code, screen) = typing(&desk, "rotate a.pdf b.pdf", &[("Password of", "\x03")]);
        assert_eq!(code, 130, "{screen}");
        assert_eq!(screen.matches("Password of").count(), 1, "{screen}");
        assert_eq!(desk.names(), ["a.pdf", "b.pdf"]);

        let (code, screen) = typing(&desk, "protect a.pdf", &[("New password", "\x03")]);
        assert_eq!(code, 130, "{screen}");
    }
}

#[cfg(target_os = "linux")]
#[test]
fn an_output_that_cannot_be_written_is_a_failure() {
    let desk = Desk::new();
    desk.write("a.pdf", numbered(1));
    for args in [&["rotate", "--json", "a.pdf"][..], &["rotate", "a.pdf"]] {
        let status = Command::new(env!("CARGO_BIN_EXE_pdfapp"))
            .args(args)
            .current_dir(desk.0.path())
            .stdout(fs::File::options().write(true).open("/dev/full").unwrap())
            .stderr(Stdio::piped())
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(1), "{args:?}");
    }
}

#[test]
fn a_file_whose_name_looks_like_an_option_is_never_help() {
    let desk = Desk::new();
    desk.write("-hello.pdf", numbered(1));
    let said = desk.run("rotate -hello.pdf", "");
    assert_eq!((said.code, said.out.as_str()), (2, ""), "{}", said.err);
    assert!(said.err.contains("write --"), "{}", said.err);
    let said = desk.run("rotate --json -hello.pdf", "");
    let json: Value = serde_json::from_str(&said.out).unwrap();
    assert_eq!((said.code, &json["error"]["code"]), (2, &"usage".into()));
    assert_eq!(desk.names(), ["-hello.pdf"]);
}

#[test]
fn mistakes_are_json_too_when_json_is_asked() {
    let desk = Desk::new();
    desk.write("a.pdf", numbered(1));
    for args in [
        "rotate --json --angle 45 a.pdf",
        "rotate --json --bogus a.pdf",
        "rotate --json",
        "explode --json a.pdf",
        "merge --json a.pdf",
        "merge --json a.pdf a.pdf --new-password",
    ] {
        let said = desk.run(args, "");
        assert_eq!(said.code, 2, "{args}: {}", said.err);
        let json: Value = serde_json::from_str(&said.out)
            .unwrap_or_else(|error| panic!("{args}: {error}: {}", said.out));
        assert!(json["error"]["message"].is_string(), "{args}");
    }
}
