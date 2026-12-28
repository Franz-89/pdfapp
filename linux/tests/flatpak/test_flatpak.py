"""The installed Flatpak, with the real portals: run by linux/tools/flatpak-test.sh."""

import json
import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

from uitest import App, Case, read, text, wait, walk

ID = os.environ["PDFAPP_ID"]
NAME = os.environ["PDFAPP_NAME"]


def flatpak(*words):
    done = subprocess.run(["flatpak", *words], capture_output=True, text=True, timeout=120)
    assert done.returncode == 0, f"flatpak {' '.join(words)}: {done.stderr}"
    return done.stdout


def is_running():
    return ID in flatpak("ps", "--columns=application").split()


class Packaged(App):
    """`flatpak run`, with the files as they are named."""

    def command(self, files):
        return ["flatpak", "run", ID, *map(os.fsencode, files)]

    def is_ours(self, app):
        # The process seen on the desktop is that of the proxy of the sandbox.
        return app.name in (NAME, ID)

    def search(self):
        # And the number the window carries is the one inside the sandbox. Its title follows
        # the documents, so it is found by its class, which does not.
        return ["--class", f"^({NAME}|{ID})$"]

    def stop(self):
        if is_running():
            subprocess.run(["flatpak", "kill", ID], check=False, timeout=30)
        wait("the app to end", lambda: not is_running())
        super().stop()


class Forwarded(Packaged):
    """As the launcher of the desktop starts it with a file."""

    def command(self, files):
        return ["flatpak", "run", "--file-forwarding", ID, "@@", *map(os.fsencode, files), "@@"]


class Activated(Packaged):
    """Asked over D-Bus, with nothing running."""

    may_end_with = 0

    def command(self, files):
        uris = ", ".join(f"'{Path(file).as_uri()}'" for file in files)
        path = "/" + ID.replace(".", "/")
        return [
            "gdbus", "call", "--session", "--timeout", "30", "--dest", ID, "--object-path", path,
            "--method", "org.freedesktop.Application.Open", f"[{uris}]", "{}",
        ]  # fmt: skip


class Flatpak(Case):
    def setUp(self):
        # In the home, like the documents of a person.
        self.folder = Path(tempfile.mkdtemp(prefix="pdfapp-files-", dir=Path.home()))
        self.addCleanup(shutil.rmtree, self.folder, ignore_errors=True)

    def open(self, *files, kind=Packaged):
        app = kind(self.id().rsplit(".", 1)[-1], files)
        self.addCleanup(app.stop)
        self.addCleanup(app.screenshot)
        return app

    def rotate(self, app, original):
        """Rotates the document on the desk: the result is beside the original."""
        app.settle(original.name)
        app.choose("rotate")
        app.find("label", app.text("app.destination.beside"))
        before = original.read_bytes()
        app.start("rotate")
        app.result()
        [new] = [path for path in original.parent.iterdir() if path != original]
        self.assertEqual(read(new), ["1 90", "2 90"])
        self.assertEqual(original.read_bytes(), before)
        self.assertEqual(app.complaints(), [])

    def export(self, path):
        """The path of the document portal that stands for a file, as the app may be given it."""
        shown = Path(flatpak("document-export", f"--app={ID}", str(path)).strip())
        self.addCleanup(flatpak, "document-unexport", str(path))
        self.assertIn("/doc/", str(shown))
        self.assertTrue(str(shown).startswith("/run/user/"), shown)
        return shown

    def test_permissions(self):
        text = flatpak("info", "--user", "--show-permissions", ID)
        given = {}
        for line in text.splitlines():
            if line.startswith("["):
                section = given.setdefault(line.strip("[]"), {})
            elif line:
                key, value = line.split("=", 1)
                # The order inside a list is not the same in every version of flatpak.
                section[key] = sorted(value.rstrip(";").split(";"))
        context = {
            "shared": ["ipc"],
            "sockets": ["fallback-x11", "wayland"],
            "devices": ["dri"],
            "filesystems": ["/tmp", "/var/tmp", "host"],
        }
        bus = {"org.freedesktop.FileManager1": ["talk"]}
        self.assertEqual(given, {"Context": context, "Session Bus Policy": bus})
        # And from inside there is no way out: only the loopback is there.
        devices = flatpak("run", "--command=cat", ID, "/proc/net/dev").splitlines()[2:]
        self.assertEqual([line.split(":")[0].strip() for line in devices], ["lo"])

    def test_licenses_are_inside(self):
        folder = f"/app/share/licenses/{ID}"
        names = flatpak("run", "--command=ls", ID, folder, f"{folder}/PDFium").split()
        for name in ("LICENSE.txt", "README.txt", "Rust-standard-library.html", "pdfium.txt"):
            self.assertIn(name, names)
        self.assertTrue(any(name.startswith("qpdf-sys-") for name in names), names)

    def command_line(self, *words, started_in=None):
        """The command line of the package, started in the folder of the files."""
        command = ["flatpak", "run", "--command=pdfapp-cli", ID, *words]
        return subprocess.run(
            command, cwd=started_in or self.folder, capture_output=True, text=True, timeout=120
        )

    def test_the_command_line_writes_beside_the_original(self):
        (self.folder / "some scans").mkdir()
        original = self.make("plain", "some scans/a report.pdf", 2)
        done = self.command_line("rotate", "--json", "some scans/a report.pdf")
        self.assertEqual(done.returncode, 0, done.stderr)
        report = json.loads(done.stdout)
        self.assertEqual(report["tool"], "rotate")
        [new] = [path for path in original.parent.iterdir() if path != original]
        [file] = report["files"]
        self.assertIsNone(file.get("error"))
        self.assertEqual((self.folder / file["outputs"][0]).resolve(), new.resolve())
        self.assertEqual(read(new), ["1 90", "2 90"])

    def test_the_command_line_fails_on_a_broken_file(self):
        self.make("broken", "a.pdf")
        done = self.command_line("compress", "a.pdf")
        self.assertEqual(done.returncode, 1, done.stdout + done.stderr)
        self.assertIn("a.pdf: error:", done.stderr)
        self.assertEqual(self.files(), ["a.pdf"])

    def outside(self, parent):
        """A folder of the computer in `parent`, removed at the end."""
        folder = Path(tempfile.mkdtemp(prefix="pdfapp-test-", dir=parent))
        self.addCleanup(shutil.rmtree, folder, ignore_errors=True)
        return folder

    def test_the_command_line_writes_in_the_tmp_of_the_computer(self):
        original = self.make("plain", "a.pdf", 2)
        for parent in ("/tmp", "/var/tmp"):
            with self.subTest(parent):
                folder = self.outside(parent)
                done = self.command_line("rotate", "--output", str(folder), original.name)
                self.assertEqual(done.returncode, 0, done.stderr)
                [new] = folder.iterdir()
                self.assertEqual(read(new), ["1 90", "2 90"])

    def test_the_command_line_does_not_save_where_nothing_reaches_the_computer(self):
        original = self.make("plain", "a.pdf", 2)
        folder = self.outside("/dev/shm")
        refused = text("en", "error.destination-not-visible")
        for words, started_in in (
            (["--output", str(folder), str(original)], self.folder),
            # The sandbox has a folder of this name, so it is started there.
            (["--output", ".", str(original)], Path("/dev/shm")),
        ):
            with self.subTest(words[1]):
                before = set(Path("/dev/shm").iterdir())
                done = self.command_line("rotate", *words, started_in=started_in)
                self.assertEqual(done.returncode, 1, done.stdout + done.stderr)
                self.assertIn(refused, done.stderr)
                self.assertEqual(done.stdout, "")
                self.assertEqual(set(Path("/dev/shm").iterdir()), before)
                self.assertEqual(list(folder.iterdir()), [])

    def test_a_refusal_is_in_the_report_for_programs(self):
        original = self.make("plain", "a.pdf", 2)
        folder = self.outside("/dev/shm")
        done = self.command_line("rotate", "--json", "--output", str(folder), original.name)
        self.assertEqual(done.returncode, 1, done.stdout + done.stderr)
        [file] = json.loads(done.stdout)["files"]
        self.assertEqual(file["error"]["code"], "destination-not-visible")
        self.assertEqual(file["outputs"], [])

    def test_the_command_line_says_that_it_cannot_see_a_folder(self):
        folder = self.outside("/dev/shm")
        shutil.move(self.make("plain", "a.pdf", 2), folder / "a.pdf")
        done = self.command_line("rotate", str(folder / "a.pdf"))
        self.assertEqual(done.returncode, 1, done.stdout + done.stderr)
        self.assertIn(text("en", "error.file-not-visible"), done.stderr)
        self.assertEqual([path.name for path in folder.iterdir()], ["a.pdf"])

    def test_the_app_does_not_save_where_nothing_reaches_the_computer(self):
        # A folder chosen before, which the sandbox has but does not share.
        settings = Path.home() / ".var/app" / ID / "config" / ID / "settings.json"
        settings.parent.mkdir(parents=True, exist_ok=True)
        settings.write_text(json.dumps({"destination": "/dev/shm"}))
        self.addCleanup(settings.write_text, "{}")
        original = self.make("plain", "a.pdf", 2)
        app = self.open(original)
        app.settle("a.pdf")
        app.choose("rotate")
        app.start("rotate")
        app.result("nothing")
        refused = app.text("error.destination-not-visible")
        wait("the reason", lambda: any(refused in node.name for node in walk(app.window)))
        self.assertEqual(self.files(), ["a.pdf"])

    def test_another_file_of_the_sandbox_is_not_opened_in_the_place_of_one(self):
        # Both the computer and the sandbox have a /var/cache: the same path, not the same place.
        folder = Path("/var/cache/pdfapp-test")
        path = folder / "a.pdf"
        subprocess.run(["sudo", "-n", "install", "-d", str(folder)], check=True)
        self.addCleanup(subprocess.run, ["sudo", "-n", "rm", "-r", str(folder)], check=True)
        theirs = self.make("plain", "theirs.pdf", 2)
        subprocess.run(["sudo", "-n", "install", "-m", "644", theirs, path], check=True)
        other = self.make("plain", "other.pdf", 3).read_bytes()
        write = f"mkdir -p {folder} && cat > {path}"
        subprocess.run(
            ["flatpak", "run", "--command=sh", ID, "-c", write],
            input=other,
            check=True,
            timeout=60,
        )
        app = self.open(self.export(path))
        [shown] = app.settle("a.pdf")
        self.assertIn("2 pages", shown)
        app.choose("rotate")
        app.find("label", app.text("app.destination.choose"))
        self.assertEqual(app.complaints(), [])

    def test_a_file_named_on_the_command_line(self):
        original = self.make("plain", "a.pdf", 2)
        self.rotate(self.open(original), original)

    def test_a_file_forwarded_by_the_desktop(self):
        original = self.make("plain", "a.pdf", 2)
        self.rotate(self.open(original, kind=Forwarded), original)

    def test_a_file_of_the_tmp_of_the_computer_is_saved_beside(self):
        original = self.outside("/tmp") / "a.pdf"
        shutil.move(self.make("plain", "a.pdf", 2), original)
        self.rotate(self.open(self.export(original)), original)

    def test_a_path_of_the_document_portal_is_turned_into_the_real_one(self):
        original = self.make("plain", "a.pdf", 2)
        self.rotate(self.open(self.export(original)), original)

    def test_a_file_the_sandbox_cannot_reach_asks_where_to_save(self):
        hidden = self.outside("/dev/shm")
        shutil.move(self.make("plain", "a.pdf", 2), hidden / "a.pdf")
        original = hidden / "a.pdf"
        app = self.open(self.export(original))
        app.settle("a.pdf")
        app.choose("rotate")
        app.find("label", app.text("app.destination.choose"))
        self.assertEqual(app.complaints(), [])

    def test_opening_over_d_bus_starts_the_app(self):
        original = self.make("plain", "a.pdf", 2)
        self.rotate(self.open(original, kind=Activated), original)


if __name__ == "__main__":
    unittest.main()
