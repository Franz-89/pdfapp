"""The main window: what it shows, where the keyboard goes, how it closes."""

import re
import subprocess
import sys
import unittest
from pathlib import Path

import pyatspi

from uitest import BINARY, Case, environment, has_state, role, text, wait

HERE = Path(__file__).parent


class Window(Case):
    def test_shows_the_empty_desk_and_the_panel(self):
        for lang in ("en", "it"):
            for scheme in ("light", "dark"):
                with self.subTest(lang=lang, scheme=scheme):
                    app = self.open(name=f"{lang}-{scheme}", lang=lang, scheme=scheme)
                    self.assertEqual(app.window.name, "pdfapp")
                    app.find("label", text(lang, "app.empty.any"))
                    app.find("label", text(lang, "app.empty.detail"))
                    app.find("entry", text(lang, "app.search"))
                    tools = app.find("list", text(lang, "app.tools"))
                    names = [row.name for row in app.all("list item")]
                    self.assertEqual(len(names), 12)
                    self.assertIn(text(lang, "tool.organize.name"), names)
                    self.assertEqual(role(tools), "list")
                    app.screenshot()
                    self.assertEqual(app.complaints(), [])
                    app.stop()

    def test_the_keyboard_starts_on_the_desk_and_reaches_the_search(self):
        app = self.open()
        choose = app.button("app.action.choose-files")
        wait("the keyboard on the desk", lambda: has_state(choose, pyatspi.STATE_FOCUSED))
        search = app.field("app.search")

        def in_search():
            node = app.focused()
            while node is not None and node != search:
                node = node.parent if role(node) != "frame" else None
            return node is not None

        for _ in range(8):
            if in_search():
                break
            before = app.focused()
            app.key("Tab")
            wait("the keyboard to move", lambda: app.focused() not in (None, before))
        self.assertTrue(in_search(), app.tree())
        self.assertQuiet(app)

    def test_searching_and_choosing_with_the_keyboard(self):
        app = self.open(lang="it")
        app.key("ctrl+f")
        app.type(app.field("app.search"), "comprimi pdf")
        wait("one tool", lambda: len(app.all("list item")) == 1)
        app.key("Return")
        app.find("heading", app.text("tool.compress.name"))
        app.wait_for_keyboard(app.find("list item", app.text("option.compress.level.recommended")))
        app.find("label", app.text("app.needs.files"))
        app.key("Down", "space")
        strong = app.find("radio button", app.text("option.compress.level.strong"))
        wait("the other choice", lambda: has_state(strong, pyatspi.STATE_CHECKED))
        app.type(app.field("app.search"), "zebra")
        app.find("label", app.text("app.search.nothing"))
        # First it clears the search, then it goes back.
        app.key("ctrl+f", "Escape")
        wait("all the tools", lambda: len(app.all("list item")) == 12)
        self.assertQuiet(app)

    def test_the_menu_tells_the_shortcuts_and_the_licenses(self):
        app = self.open()
        app.key("F10")
        app.press(app.find("menu item", app.text("app.menu.shortcuts")))
        app.find("label", app.text("app.menu.find-tool"))
        app.key("Escape")
        app.key("F10")
        app.press(app.find("menu item", app.text("app.menu.about", "pdfapp")))
        app.reach(app.find("list item", "Legal"))
        app.key("Return")
        app.find("label", "PDFium")
        self.assertQuiet(app)

    def test_closing_ends_with_success(self):
        app = self.open()
        self.assertEqual(app.close(), 0)
        self.assertEqual(app.complaints(), [])

    def test_starting_again_keeps_one_window(self):
        app = self.open()
        second = subprocess.run([BINARY], env=app.env, capture_output=True, timeout=20)
        self.assertEqual(second.returncode, 0, second.stderr)
        self.assertEqual(app.windows(), 1)
        self.assertEqual(app.close(), 0)

    def test_a_second_start_adds_its_files(self):
        app = self.open(self.make("plain", "a.pdf"))
        app.settle("a.pdf")
        second = [BINARY, self.make("plain", "b.pdf")]
        subprocess.run(second, env=app.env, check=True, timeout=20)
        app.settle("a.pdf", "b.pdf")
        self.assertEqual(app.windows(), 1)
        self.assertQuiet(app)

    def test_stopping_a_long_job_leaves_nothing(self):
        app = self.open(self.make("heavy", "a.pdf", 400))
        app.settle("a.pdf")
        app.choose("pdf-to-images")
        app.start("pdf-to-images")
        app.click("app.action.stop")
        # Nothing of a file that is not finished is kept.
        app.find("heading", app.text("tool.pdf-to-images.name"))
        app.button("tool.pdf-to-images.name", timeout=30)
        self.assertEqual(self.files(), ["a.pdf"])
        self.assertQuiet(app)

    def test_a_screen_reader_says_how_far_a_long_job_is(self):
        said = self.folder / ".said"
        with open(said, "w") as out:
            listener = subprocess.Popen([sys.executable, HERE / "listener.py"], stdout=out)
        self.addCleanup(lambda: (listener.kill(), listener.wait()))
        wait("the listener", lambda: "ready" in said.read_text())
        app = self.open(self.make("heavy", "a.pdf", 1500))
        app.settle("a.pdf")
        app.choose("pdf-to-images")
        app.start("pdf-to-images")
        wait("the percent", lambda: re.search(r"^\d+%$", said.read_text(), re.M), timeout=30)
        app.click("app.action.stop")
        app.button("tool.pdf-to-images.name", timeout=30)
        self.assertQuiet(app)

    def test_closing_during_a_job_asks_and_leaves_nothing(self):
        app = self.open(self.make("heavy", "a.pdf", 400))
        app.settle("a.pdf")
        app.choose("pdf-to-images")
        app.start("pdf-to-images")
        app.button("app.action.stop")
        app.press(app.close_button())
        app.find("label", app.text("app.close.title"))
        app.screenshot("closing", is_still=False)
        app.click("app.close.continue")
        wait("the question to go", lambda: not app.is_shown("label", app.text("app.close.title")))
        app.button("app.action.stop")
        app.key("ctrl+q")
        app.find("label", app.text("app.close.title"))
        app.press(app.all("button", app.text("app.close.stop"))[-1])
        self.assertEqual(app.process.wait(timeout=20), 0)
        self.assertEqual(self.files(), ["a.pdf"])
        self.assertQuiet(app)

    def test_the_keyboard_follows_the_job(self):
        app = self.open(self.make("heavy", "a.pdf", 60))
        app.settle("a.pdf")
        app.choose("pdf-to-images")
        app.reach(app.button("tool.pdf-to-images.name"))
        app.key("Return")
        app.wait_for_keyboard(app.button("app.action.stop"))
        app.result()
        app.wait_for_keyboard(app.button("app.menu.reveal"))
        app.key("alt+Left")
        app.wait_for_keyboard(app.find("list", app.text("option.pdf-to-images.mode")))
        app.key("alt+Left")
        app.wait_for_keyboard(app.find("list", app.text("app.tools")))
        self.assertQuiet(app)

    def test_escape_twice_stops_and_does_not_go_back(self):
        app = self.open(self.make("heavy", "a.pdf", 400))
        app.settle("a.pdf")
        app.choose("pdf-to-images")
        start = app.button("tool.pdf-to-images.name")
        app.reach(start)
        app.key("Return")
        app.wait_for_keyboard(app.button("app.action.stop"))
        app.key("Escape")
        # Where it was, as soon as the job has stopped.
        start = app.button("tool.pdf-to-images.name", timeout=30)
        app.key("Escape")
        app.wait_for_keyboard(start)
        self.assertFalse(app.is_shown("list", app.text("app.tools")))
        # Going back is still possible.
        app.key("alt+Left")
        app.find("list", app.text("app.tools"))
        self.assertEqual(self.files(), ["a.pdf"])
        self.assertQuiet(app)

    def test_files_opened_during_a_job_wait_for_the_results_to_be_left(self):
        app = self.open(self.make("heavy", "a.pdf", 60))
        app.settle("a.pdf")
        app.choose("pdf-to-images")
        app.start("pdf-to-images")
        app.button("app.action.stop")
        second = [BINARY, self.make("plain", "b.pdf")]
        subprocess.run(second, env=app.env, check=True, timeout=20)
        app.find("label", app.text("app.added-later"))
        app.screenshot("added-later", is_still=False)
        app.result()
        app.find("label", app.text("app.files.many", 60))
        app.key("alt+Left")
        app.settle("a.pdf", "b.pdf")
        self.assertQuiet(app)

    def long_job(self):
        app = self.open(self.make("heavy", "a.pdf", 400))
        app.settle("a.pdf")
        app.choose("pdf-to-images")
        app.reach(app.button("tool.pdf-to-images.name"))
        app.key("Return")
        app.wait_for_keyboard(app.button("app.action.stop"))
        return app

    def open_again(self, app, *what):
        subprocess.run([BINARY, *what], env=app.env, check=True, timeout=20)

    def test_escape_stops_also_with_a_message_on_screen(self):
        app = self.long_job()
        self.open_again(app, self.make("plain", "b.pdf"))
        app.find("label", app.text("app.added-later"))
        app.key("Escape")
        # The file that was waiting is looked at meanwhile, and the keyboard is still there.
        app.settle("a.pdf", "b.pdf")
        app.wait_for_keyboard(app.button("tool.pdf-to-images.name", timeout=30))
        self.assertEqual(self.files(), ["a.pdf", "b.pdf"])
        self.assertQuiet(app)

    def test_an_address_opened_during_a_job_adds_nothing(self):
        app = self.long_job()
        self.open_again(app, "https://example.org/a.pdf")
        # Escape is of the menu while it is open, and then of the job.
        app.key("F10")
        item = app.text("app.menu.shortcuts")
        app.find("menu item", item)
        self.assertFalse(app.is_shown("label", app.text("app.added-later")))
        app.key("Escape")
        wait("the menu to go", lambda: not app.is_shown("menu item", item))
        app.button("app.action.stop")
        app.key("Escape")
        app.button("tool.pdf-to-images.name", timeout=30)
        self.assertQuiet(app)

    def test_a_file_that_arrives_leaves_the_keyboard_on_start(self):
        app = self.open(self.make("plain", "a.pdf"))
        app.settle("a.pdf")
        app.choose("rotate")
        app.reach(app.button("tool.rotate.name"))
        self.open_again(app, self.make("plain", "b.pdf"))
        app.settle("a.pdf", "b.pdf")
        app.wait_for_keyboard(app.button("tool.rotate.name"))
        app.key("Return")
        app.result()
        self.assertQuiet(app)

    def test_after_a_quick_job_the_keyboard_opens_the_result(self):
        app = self.open(self.make("plain", "a.pdf"))
        app.settle("a.pdf")
        app.choose("rotate")
        app.reach(app.button("tool.rotate.name"))
        app.key("Return")
        app.result()
        app.wait_for_keyboard(app.button("app.menu.open"))
        self.assertQuiet(app)

    def test_starting_from_the_search_leaves_the_keyboard_somewhere(self):
        for kind, pages in (("plain", 3), ("heavy", 60)):
            app = self.open(self.make(kind, f"{kind}.pdf", pages), name=kind)
            app.settle(f"{kind}.pdf")
            app.choose("pdf-to-images")
            app.key("ctrl+f")
            app.wait_for_keyboard(app.find("entry", app.text("app.search")))
            app.key("ctrl+Return")
            app.result()
            app.wait_for_keyboard(app.button("app.menu.reveal"))
            app.key("alt+Left")
            app.wait_for_keyboard(app.find("list", app.text("option.pdf-to-images.mode")))
            self.assertQuiet(app)
            app.stop()

    def test_the_keys_of_a_tool_never_lose_the_work(self):
        app = self.open(self.make("plain", "a.pdf"), self.make("plain", "b.pdf"))
        app.settle("a.pdf", "b.pdf")
        app.choose("merge")
        app.settle("1. a.pdf", "2. b.pdf")
        app.to_the_desk()
        app.key("End", "alt+Up")
        app.settle("1. b.pdf", "2. a.pdf")
        # A tool for images.
        app.key("alt+7")
        app.find("label", app.text("app.choose.none", app.text("tool.images-to-pdf.name")))
        app.settle("1. b.pdf", "2. a.pdf")
        app.key("ctrl+z")
        app.settle("1. a.pdf", "2. b.pdf")
        app.key("alt+2")
        app.type(app.field("option.split.ranges"), "1-2, 3")
        app.key("alt+2")
        app.key("ctrl+f")
        self.assertEqual(app.read(app.field("option.split.ranges")), "1-2, 3")
        self.assertQuiet(app)

    def test_a_tool_has_its_keys(self):
        app = self.open()
        app.key("alt+5")
        app.find("heading", app.text("tool.rotate.name"))
        app.key("alt+0")
        app.find("heading", app.text("tool.unlock.name"))
        self.assertQuiet(app)

    def test_the_question_goes_away_with_the_job(self):
        app = self.open(self.make("heavy", "a.pdf", 60))
        app.settle("a.pdf")
        app.choose("pdf-to-images")
        app.start("pdf-to-images")
        app.button("app.action.stop")
        app.press(app.close_button())
        app.find("label", app.text("app.close.title"))
        app.result()
        wait("the question to go", lambda: not app.is_shown("label", app.text("app.close.title")))
        self.assertEqual(len(self.files()), 61)
        self.assertEqual(app.close(), 0)
        self.assertQuiet(app)

    def test_measures_its_start(self):
        env = environment()
        env["PDFAPP_MEASURE_LAUNCH"] = "1"
        run = subprocess.run([BINARY], env=env, capture_output=True, text=True, timeout=30)
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertRegex(run.stdout, r"^launch-ms \d+\n$")


if __name__ == "__main__":
    unittest.main()
