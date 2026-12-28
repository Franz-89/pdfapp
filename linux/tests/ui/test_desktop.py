"""What the app asks of the desktop: the chooser, the portals, the file manager."""

import json
import os
import subprocess
import sys
import unittest
from pathlib import Path

from uitest import Case, read, wait

HERE = Path(__file__).parent


class Desktop(Case):
    def setUp(self):
        super().setUp()
        self.log = self.folder / ".calls"
        self.answers = self.folder / ".answers"
        self.answer()
        program = [sys.executable, HERE / "false_desktop.py", self.log, self.answers]
        desktop = subprocess.Popen(program)
        self.addCleanup(lambda: (desktop.kill(), desktop.wait()))
        wait("the desktop", lambda: self.calls("ready"))

    def answer(self, files=(), folder=None, documents=None):
        answers = {
            "files": [Path(file).as_uri() for file in files],
            "folder": Path(folder or self.folder).as_uri(),
            "documents": {one: str(path) for one, path in (documents or {}).items()},
        }
        self.answers.write_text(json.dumps(answers))

    def calls(self, method):
        lines = self.log.read_text().splitlines() if self.log.exists() else []
        calls = [json.loads(line) for line in lines]
        return [call[1:] for call in calls if call[0] == method]

    def in_portal(self, name, kind="plain"):
        """A file as the document portal shows it: alone in a folder of its own."""
        folder = Path(os.environ["XDG_RUNTIME_DIR"]) / "doc" / f"id-{name.split('.')[0]}"
        folder.mkdir(parents=True, exist_ok=True)
        self.addCleanup(folder.rmdir)
        path = self.make(kind, folder / name)
        self.addCleanup(path.unlink)
        return path

    def open_with_portals(self, *files):
        return self.open(*files, extra={"GDK_DEBUG": "portals"})

    def test_files_chosen_are_where_they_really_are(self):
        real = self.make("plain", "a.pdf")
        self.answer(files=[self.in_portal("a.pdf")], documents={"id-a": real})
        app = self.open_with_portals()
        app.key("ctrl+o")
        app.settle("a.pdf")
        app.choose("rotate")
        app.start("rotate")
        app.result()
        self.assertEqual(read(self.folder / "a-rotated.pdf")[0], "1 90")
        self.assertQuiet(app)

    def test_without_the_real_folder_it_asks_where_to_save(self):
        there = self.folder / "elsewhere"
        there.mkdir()
        self.answer(folder=there)
        app = self.open_with_portals(self.in_portal("b.pdf"))
        app.settle("b.pdf")
        app.choose("rotate")
        app.find("label", app.text("app.destination.unreachable"))
        app.screenshot("no-folder")
        app.start("rotate")
        app.result()
        self.assertEqual(self.calls("ChooseFolder"), [[app.text("app.destination")]])
        self.assertEqual(read(there / "b-rotated.pdf")[0], "1 90")
        self.assertQuiet(app)

    def test_the_results_are_shown_in_the_file_manager_and_opened(self):
        app = self.open_with_portals(self.make("plain", "a.pdf"))
        app.settle("a.pdf")
        app.choose("rotate")
        app.start("rotate")
        app.result()
        app.click("app.menu.reveal")
        new = (self.folder / "a-rotated.pdf").as_uri()
        wait("the file manager", lambda: self.calls("ShowItems") == [[[new]]])
        app.click("app.menu.open")
        wait("the other program", lambda: self.calls("OpenFile"))
        self.assertQuiet(app)

    def test_a_folder_for_the_results(self):
        there = self.folder / "elsewhere"
        there.mkdir()
        self.answer(folder=there)
        app = self.open_with_portals(self.make("plain", "a.pdf"))
        app.settle("a.pdf")
        app.choose("rotate")
        app.reach(app.find("list item", app.text("app.destination")))
        app.key("Return")
        app.find("label", "elsewhere")
        there.rmdir()
        app.start("rotate")
        app.find("label", app.text("app.destination.missing", "elsewhere"))
        app.screenshot("folder-gone")
        app.click("app.destination.beside")
        app.start("rotate")
        app.result()
        self.assertTrue((self.folder / "a-rotated.pdf").exists())
        self.assertQuiet(app)


if __name__ == "__main__":
    unittest.main()
