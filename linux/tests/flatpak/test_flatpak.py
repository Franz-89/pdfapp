"""The installed Flatpak, with the real portals: run by linux/tools/flatpak-test.sh."""

import json
import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

from uitest import App, Case, read, wait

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
        # In the home: the sandbox has a /tmp of its own.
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
        app.find("button", app.text("app.destination.beside"))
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
            "filesystems": ["host"],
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

    def command_line(self, *words):
        """The command line of the package, started in the folder of the files."""
        command = ["flatpak", "run", "--command=pdfapp-cli", ID, *words]
        return subprocess.run(
            command, cwd=self.folder, capture_output=True, text=True, timeout=120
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

    def test_a_file_named_on_the_command_line(self):
        original = self.make("plain", "a.pdf", 2)
        self.rotate(self.open(original), original)

    def test_a_file_forwarded_by_the_desktop(self):
        original = self.make("plain", "a.pdf", 2)
        self.rotate(self.open(original, kind=Forwarded), original)

    def test_a_path_of_the_document_portal_is_turned_into_the_real_one(self):
        original = self.make("plain", "a.pdf", 2)
        self.rotate(self.open(self.export(original)), original)

    def test_a_file_the_sandbox_cannot_reach_asks_where_to_save(self):
        hidden = Path(tempfile.mkdtemp(prefix="pdfapp-hidden-", dir="/tmp"))
        self.addCleanup(shutil.rmtree, hidden, ignore_errors=True)
        original = self.folder / "a.pdf"
        self.make("plain", "a.pdf", 2).rename(hidden / "a.pdf")
        original = hidden / "a.pdf"
        app = self.open(self.export(original))
        app.settle("a.pdf")
        app.choose("rotate")
        app.find("button", app.text("app.destination.choose"))
        self.assertEqual(app.complaints(), [])

    def test_opening_over_d_bus_starts_the_app(self):
        original = self.make("plain", "a.pdf", 2)
        self.rotate(self.open(original, kind=Activated), original)


if __name__ == "__main__":
    unittest.main()
