"""Images on the pages: chosen, dropped, pasted."""

import json
import subprocess
import sys
import time
import unittest
from pathlib import Path

import pyatspi

from uitest import Case, Keeper, OtherProgram, has_state, picture, pointer, read, wait

HERE = Path(__file__).parent


class Images(Case):
    def setUp(self):
        super().setUp()
        self.photo = picture(self.folder / "photo.png", 400, 200)

    def edit(self, **options):
        app = self.open(self.make("lease", "contract.pdf", 2), **options)
        app.settle()
        app.resize(1190, 800)
        app.edit()
        return app

    def image(self, app, page=1):
        name = app.text("app.editor.object.on-page", app.text("app.editor.object.image"), page)
        wait("the image", lambda: name in app.names())
        return app.added()[app.names().index(name)]

    def is_around(self, app, node, x, y):
        left, top, width, height = app.bounds(node)
        return left < x < left + width and top < y < top + height

    def converted(self, form):
        path = self.folder / f"pasted.{form}"
        subprocess.run(["magick", str(self.photo), str(path)], check=True)
        return path

    def test_chosen_and_saved(self):
        log, answers = self.folder / ".calls", self.folder / ".answers"
        answer = {"files": [self.photo.as_uri()], "folder": "", "delay": 0, "documents": {}}
        answers.write_text(json.dumps(answer))
        desktop = subprocess.Popen([sys.executable, HERE / "false_desktop.py", log, answers])
        self.addCleanup(lambda: (desktop.kill(), desktop.wait()))
        wait("the desktop", lambda: log.exists() and "ready" in log.read_text())
        app = self.edit(extra={"GDK_DEBUG": "portals"})
        app.tool_now("image")
        image = self.image(app)
        app.wait_for_keyboard(image)
        _, _, width, height = app.bounds(image)
        self.assertAlmostEqual(width / height, 2, delta=0.05)
        # What is saved is a copy: the file can go away.
        self.photo.unlink()
        app.key("ctrl+s")
        app.find("button", app.text("app.action.continue"))
        self.assertEqual(len(read(self.folder / "contract-edited.pdf")), 2)
        self.assertQuiet(app)

    def test_dropped_where_it_is_let_go(self):
        app = self.edit()
        x, y = app.on_screen(1, 300, 400)
        with OtherProgram(self.photo) as other:
            other.hold_over(x, y)
            pointer("mouseup", 1)
            image = self.image(app)
        wait("it is there", lambda: self.is_around(app, image, x, y))
        # What said "drop it here" is gone: the paper is white again.
        app.key("Escape")
        left, top = app.on_screen(1, 20, 20)
        command = ["import", "-window", "root", "-crop", f"1x1+{left}+{top}", "-depth", "8", "rgb:-"]
        wait("white paper", lambda: subprocess.run(command, capture_output=True).stdout[:3] == b"\xff" * 3)
        self.assertQuiet(app)

    def test_a_document_dropped_is_not_taken(self):
        app = self.edit()
        other = self.make("plain", "other.pdf")
        x, y = app.on_screen(1, 300, 400)
        with OtherProgram(self.photo, other) as program:
            program.hold_over(x, y)
            pointer("mouseup", 1)
            self.image(app)
            app.find("label", app.text("app.editor.one-file"))
        self.assertIn("contract.pdf", app.window.name)
        self.assertQuiet(app)

    def test_pasted_in_every_form(self):
        app = self.edit()
        uris = self.folder / "uris"
        uris.write_bytes(f"{self.photo.as_uri()}\r\n".encode())
        forms = (
            ("image/png", self.photo),
            ("image/jpeg", self.converted("jpg")),
            # One that the engine does not read, and a file copied in the file manager.
            ("image/bmp", self.converted("bmp")),
            ("text/uri-list", uris),
        )
        with Keeper() as keeper:
            for count, (form, path) in enumerate(forms, 1):
                with self.subTest(form):
                    keeper.give(form, path)
                    app.key("ctrl+v")
                    wait(f"{count} images", lambda: len(app.added()) == count)
        self.assertQuiet(app)

    def test_what_never_arrives_is_said(self):
        """The pages can be used meanwhile, and what is pasted after it arrives."""
        app = self.edit()
        said = app.text("app.editor.cannot-paste")
        for form in ("image/png", "image/bmp", "text/plain;charset=utf-8", "text/uri-list"):
            with self.subTest(form), Keeper() as keeper:
                keeper.promise(form)
                app.key("ctrl+v")
                app.draw("rectangle", (100, 120), (260, 200))
                app.find("label", said, timeout=25)
                self.assertEqual(len(app.added()), 1)
                app.key("Delete")
                wait("no message", lambda: not app.is_shown("label", said))
        with Keeper() as keeper:
            keeper.give("image/png", self.photo)
            time.sleep(0.5)
            app.key("ctrl+v")
            self.image(app)
        self.assertQuiet(app)

    def test_late_it_goes_where_it_was_asked_for(self):
        app = self.edit()
        app.zoom_to(150)
        with Keeper() as keeper:
            keeper.give("image/png", self.photo)
            time.sleep(1)
            keeper.hang(2)
            app.key("ctrl+v")
            pointer("mousemove", *app.on_screen(1, 200, 300), "click", "--repeat", 5, 5)
            image = self.image(app)
        page = app.bounds(app.sheet(1))
        left, top, width, height = app.bounds(image)
        middle = (top + height / 2 - page[1]) * 842 / page[3]
        self.assertTrue(100 < middle < 330, middle)
        self.assertQuiet(app)

    def test_a_picture_copied_with_its_address(self):
        """As the programs for the web do."""
        app = self.edit()
        address = self.folder / "address"
        address.write_bytes(b"https://example.org/picture.png\r\n")
        with Keeper() as keeper:
            keeper.give("text/uri-list", address, "image/png", self.photo)
            app.key("ctrl+v")
            self.image(app)
        self.assertQuiet(app)

    def test_cells_are_pasted_as_words(self):
        """A spreadsheet gives a picture of them too."""
        app = self.edit()
        cells = self.folder / "cells"
        cells.write_text("Rent\t650\nDeposit\t1300\n")
        with Keeper() as keeper:
            keeper.give("image/png", self.photo, "text/plain;charset=utf-8", cells)
            app.key("ctrl+v")

            def written():
                focus = app.focused()
                return focus if focus is not None and has_state(focus, pyatspi.STATE_MULTI_LINE) else None

            field = wait("a text", written)
            self.assertIn("Deposit", app.read(field))
        self.assertEqual(app.added(), [])
        self.assertQuiet(app)

    def test_what_is_not_an_image_is_told(self):
        app = self.edit()
        broken = self.folder / "broken"
        broken.write_bytes(b"\x89PNG\r\n\x1a\nnothing")
        before = {n.name for n in app.all("label")}
        with Keeper() as keeper:
            keeper.give("image/png", broken)
            app.key("ctrl+v")
            # A passing message, whatever its words.
            wait("a message", lambda: {n.name for n in app.all("label")} - before)
        self.assertEqual(app.added(), [])
        self.assertQuiet(app)


if __name__ == "__main__":
    unittest.main()
