"""The signature: the sheet where it is drawn, what is kept of it, and what never gets lost."""

import signal
import time
import unittest

import pyatspi

from uitest import Case, has_state, pointer, wait


class Signature(Case):
    def edit(self, *files, **looks):
        app = self.open(*(files or [self.make("lease", "a.pdf", 2)]), **looks)
        app.settle()
        app.resize(1200, 800)
        app.edit()
        return app

    def paper(self, app):
        return app.find("image", app.text("app.editor.signature.draw"))

    def sheet(self, app):
        """Chooses the tool: there is no signature yet, so it asks for one."""
        app.tool_now("signature")
        return self.paper(app)

    def button(self, app, key):
        return app.find("button", app.text(f"app.editor.signature.{key}"))

    def is_on(self, app, key):
        return has_state(self.button(app, key), pyatspi.STATE_SENSITIVE)

    def draw(self, app, *points):
        """A line from each point of the sheet to the next."""
        left, top, _, _ = app.bounds(self.paper(app))
        app.wait_until_still(left, top, 480, 180)
        places = [(left + x, top + y) for x, y in points]
        pointer("mousemove", *places[0], "mousedown", 1)
        for place in places[1:]:
            pointer("mousemove", *place)
        pointer("mouseup", 1)

    def sign(self, app, remember=False):
        self.sheet(app)
        if remember:
            tick = app.find("check box", app.text("app.editor.signature.remember"))
            app.click_on(tick)
            wait("the tick", lambda: has_state(tick, pyatspi.STATE_CHECKED))
        self.draw(app, (60, 60), (120, 130), (180, 50), (240, 130), (300, 60))
        wait("the button", lambda: self.is_on(app, "use"))
        app.click("app.editor.signature.use")
        wait("the signature", lambda: len(app.added()) == 1)

    def is_open(self, app):
        return app.is_shown("image", app.text("app.editor.signature.draw"))

    def name(self, app, page=1):
        return app.text("app.editor.object.on-page", app.text("app.editor.tool.signature"), page)

    def test_a_signature_is_drawn_and_put_again(self):
        app = self.edit()
        self.sheet(app)
        for key in ("undo", "clear", "use"):
            self.assertFalse(self.is_on(app, key), key)
        self.draw(app, (60, 60), (120, 130), (180, 60))
        wait("a line", lambda: self.is_on(app, "use"))
        app.screenshot("signature-drawn", is_still=False)
        # Two lines, and back to none with the key and with the button.
        self.draw(app, (200, 60), (260, 130))
        app.key("ctrl+z")
        self.assertTrue(self.is_on(app, "undo"))
        app.click("app.editor.signature.undo")
        wait("an empty sheet", lambda: not self.is_on(app, "use"))
        self.draw(app, (60, 60), (120, 130), (180, 50), (240, 130))
        wait("a line", lambda: self.is_on(app, "use"))
        # From the paper, which has the keyboard.
        app.key("Return")
        wait("the signature", lambda: len(app.added()) == 1)
        wait("no sheet", lambda: not self.is_open(app))
        self.assertEqual(app.names(), [self.name(app)])
        app.wait_for_keyboard(app.added()[0])
        # From now on a click puts the same one, and shows it.
        app.tool("signature")
        app.find("image", app.text("app.editor.tool.signature"))
        app.screenshot("signature-again", is_still=False)
        app.click_at(400, 480)
        wait("two of them", lambda: len(app.added()) == 2)
        self.assertFalse(self.is_open(app))
        first, second = (app.bounds(one) for one in app.added())
        self.assertAlmostEqual(first[2], second[2], delta=2)
        x, y = app.on_screen(1, 400, 480)
        self.assertAlmostEqual(second[0] + second[2] / 2, x, delta=3)
        self.assertAlmostEqual(second[1] + second[3] / 2, y, delta=3)
        self.assertQuiet(app)

    def test_the_sheet_is_sent_away(self):
        app = self.edit()
        for leave in (lambda: app.key("Escape"), lambda: app.click("app.action.cancel")):
            self.sheet(app)
            self.draw(app, (60, 60), (120, 130))
            leave()
            wait("no sheet", lambda: not self.is_open(app))
            self.assertEqual(app.added(), [])
        # Nothing of the lines of before is on the next one.
        self.sheet(app)
        self.assertFalse(self.is_on(app, "use"))
        self.assertQuiet(app)

    def start_again(self, app):
        app.key("ctrl+q")
        app.click("app.editor.unsaved.discard")
        self.assertEqual(app.process.wait(timeout=30), 0)

    def test_only_what_is_to_be_remembered_is_kept(self):
        home = self.folder / "home"
        home.mkdir()
        file = self.make("lease", "a.pdf", 2)
        settings = {"XDG_CONFIG_HOME": str(home)}
        app = self.edit(file, extra=settings)
        self.sign(app, remember=True)
        self.start_again(app)
        kept = [path for path in home.rglob("*") if path.is_file() and "signature" in path.name.lower()]
        self.assertEqual(len(kept), 1, [str(path) for path in home.rglob("*")])
        self.assertEqual(kept[0].stat().st_mode & 0o077, 0)
        app = self.edit(file, extra=settings)
        app.tool("signature")
        self.assertFalse(self.is_open(app))
        app.click_at(200, 300)
        wait("the one of before", lambda: len(app.added()) == 1)
        # Another one takes its place, and without the tick nothing is kept.
        app.tool("signature")
        app.click("app.editor.signature.new")
        self.draw(app, (60, 60), (200, 130))
        app.key("Return")
        wait("the new one", lambda: len(app.added()) == 2)
        wait("nothing kept", lambda: not kept[0].exists())
        self.start_again(app)
        app = self.edit(file, extra=settings)
        self.sheet(app)
        self.assertQuiet(app)

    def test_the_signature_is_deleted(self):
        app = self.edit()
        self.sign(app, remember=True)
        app.tool("signature")
        app.click("app.editor.signature.forget")
        wait("it is not shown", lambda: not app.is_shown("image", app.text("app.editor.tool.signature")))
        # The one on the page stays.
        self.assertEqual(len(app.added()), 1)
        self.sheet(app)
        self.assertQuiet(app)

    def test_closing_the_window_does_not_throw_the_lines_away(self):
        app = self.edit()
        self.sheet(app)
        self.draw(app, (60, 60), (200, 130))
        wait("a line", lambda: self.is_on(app, "use"))
        app.key("alt+F4")
        app.press(app.close_button())
        time.sleep(1)
        self.assertTrue(self.is_open(app))
        self.assertIsNone(app.process.poll())
        self.assertTrue(self.is_on(app, "use"))
        app.key("Return")
        wait("the signature", lambda: len(app.added()) == 1)
        self.assertQuiet(app)

    def test_told_to_end_it_signs_first(self):
        app = self.edit()
        self.sheet(app)
        self.draw(app, (60, 60), (200, 130))
        wait("a line", lambda: self.is_on(app, "use"))
        app.process.send_signal(signal.SIGTERM)
        self.assertEqual(app.process.wait(timeout=30), 0)
        self.assertIn("a-edited.pdf", self.files())


if __name__ == "__main__":
    unittest.main()
