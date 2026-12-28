"""The main window: what it shows, where the keyboard goes, how it closes."""

import subprocess
import unittest

import pyatspi

from uitest import BINARY, App, environment, has_state, role, text, wait


class Window(unittest.TestCase):
    def open(self, **options):
        name = self.id().rsplit(".", 1)[-1]
        if options:
            name += "-" + "-".join(str(value) for value in options.values())
        app = App(name, **options)
        self.addCleanup(app.stop)
        # The pictures stay, whether the test passes or not.
        self.addCleanup(lambda: app.process.poll() is None and app.screenshot())
        return app

    def test_shows_the_empty_desk_and_the_panel(self):
        for lang in ("en", "it"):
            for scheme in ("light", "dark"):
                with self.subTest(lang=lang, scheme=scheme):
                    app = self.open(lang=lang, scheme=scheme)
                    self.assertEqual(app.window.name, "pdfapp")
                    app.find("label", text(lang, "app.empty.any"))
                    app.find("label", text(lang, "app.empty.detail"))
                    app.find("entry", text(lang, "app.search"))
                    tools = app.find("list", text(lang, "app.tools"))
                    self.assertEqual(tools.childCount, 0)
                    app.screenshot()
                    self.assertEqual(app.complaints(), [])
                    app.stop()

    def test_keyboard_focus_moves_from_the_desk_to_the_search(self):
        app = self.open()
        desk = app.find("grouping", text("en", "app.desk"))
        search = app.find("entry", text("en", "app.search"))
        wait("the desk to have the focus", lambda: has_state(desk, pyatspi.STATE_FOCUSED))

        def within(container):
            focused = app.focused()
            while focused is not None and role(focused) != "frame":
                if focused == container:
                    return True
                focused = focused.parent
            return False

        # The empty state can be scrolled with the keyboard, so it may be a stop of its own.
        for _ in range(2):
            before = app.focused()
            app.key("Tab")
            wait("the focus to move", lambda: app.focused() not in (None, before))
            if within(search):
                break
            self.assertTrue(within(desk), app.tree())
        self.assertTrue(within(search), app.tree())
        app.screenshot()
        self.assertEqual(app.complaints(), [])

    def test_closing_ends_with_success(self):
        app = self.open()
        self.assertEqual(app.close(), 0)
        self.assertEqual(app.complaints(), [])

    def test_starting_again_keeps_one_window(self):
        app = self.open()
        second = subprocess.run([BINARY], env=environment(), capture_output=True, timeout=20)
        self.assertEqual(second.returncode, 0, second.stderr)
        self.assertEqual(app.windows(), 1)
        self.assertEqual(app.close(), 0)

    def test_measures_its_start(self):
        env = environment()
        env["PDFAPP_MEASURE_LAUNCH"] = "1"
        run = subprocess.run([BINARY], env=env, capture_output=True, text=True, timeout=30)
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertRegex(run.stdout, r"^launch-ms \d+\n$")


if __name__ == "__main__":
    unittest.main()
