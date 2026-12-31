"""Writing on a page, with real keys, and what a screen reader is told of it."""

import subprocess
import time
import unittest

import pyatspi

from uitest import Case, Keeper, has_state, pointer, role, wait


class Text(Case):
    def edit(self, lang="en", kind="lease", **looks):
        app = self.open(self.make(kind, "contract.pdf", 3), lang=lang, **looks)
        app.settle()
        app.resize(1200, 800)
        app.edit()
        return app

    def writing(self, app=None, at=(100, 140)):
        """The field of a new text, with the keyboard in it."""
        app = app or self.edit()
        app.tool("text")
        app.click_at(*at)
        return app, self.field(app)

    def field(self, app):
        def probe():
            focus = app.focused()
            return focus if focus is not None and role(focus) == "text" else None

        return wait("the text being written", probe)

    def type(self, text):
        # Each letter with its key, as a hand does.
        subprocess.run(["xdotool", "type", "--delay", "30", text], check=True)

    def content(self, field):
        field.clearCache()
        words = field.queryText()
        return words.getText(0, words.characterCount)

    def holds(self, app, field, text):
        try:
            wait(f"the text {text!r}", lambda: self.content(field) == text)
        except AssertionError as error:
            raise AssertionError(f"{error}: it is {self.content(field)!r}") from None

    def test_a_text_is_written_and_undone(self):
        app, field = self.writing()
        self.type("Mario Rossi")
        self.holds(app, field, "Mario Rossi")
        self.assertEqual(field.queryText().caretOffset, 11)
        app.key("ctrl+BackSpace")
        self.holds(app, field, "Mario ")
        app.key("ctrl+z")
        self.holds(app, field, "Mario Rossi")
        app.key("shift+Home")
        wait("all of the line selected", lambda: field.queryText().getNSelections() == 1)
        self.assertEqual(tuple(field.queryText().getSelection(0)), (0, 11))
        app.key("ctrl+b", "End", "Return")
        self.type("Bologna")
        self.holds(app, field, "Mario Rossi\nBologna")
        app.key("Escape")
        kind = app.text("app.editor.object.text", "Mario Rossi Bologna")
        name = app.text("app.editor.object.on-page", kind, 1)
        wait("the text on the page", lambda: app.names() == [name] or app.names())
        self.assertTrue(app.names()[0].startswith("Text: Mario Rossi"), app.names())
        app.wait_for_keyboard(app.added()[0])
        # Enter goes back in it, and Escape twice leaves it and then lets it go.
        app.key("Return")
        self.holds(app, self.field(app), "Mario Rossi\nBologna")
        app.key("Escape", "Delete")
        wait("nothing", lambda: app.names() == [])
        self.assertQuiet(app)

    def test_what_is_around_the_pages_follows_a_pause(self):
        """The small pictures show the text also while it is still being written."""
        app, field = self.writing()
        pages = app.find("list", app.text("app.editor.pages"))
        left, top, width, _ = app.bounds(pages)
        first = (left, top, width, 240)
        before = app.wait_until_still(*first)
        self.type("Mario Rossi, Bologna")
        self.holds(app, field, "Mario Rossi, Bologna")
        wait("the small picture", lambda: app.wait_until_still(*first) != before)
        self.assertEqual(role(app.focused()), "text")
        self.assertQuiet(app)

    def test_the_digits_of_a_french_keyboard(self):
        """They are written with Shift, and the shortcuts are of the keys."""
        self.addCleanup(subprocess.run, ["setxkbmap", "us"])
        subprocess.run(["setxkbmap", "fr"], check=True)
        app = self.edit()

        def zoom():
            return next(n.name for n in app.all("button") if n.name.endswith("%"))

        for keys, plain in (("ampersand", "1"), ("eacute", "2"), ("agrave", "0")):
            with self.subTest(keys):
                app.zoom_to(150)
                app.key(f"ctrl+{keys}")
                wait("another zoom", lambda: zoom() != "150%")
                reached = zoom()
                app.zoom_to(150)
                app.key(f"ctrl+shift+{plain}")
                wait("the same zoom", lambda: zoom() == reached)
        # In a text they are what is written on them.
        app, field = self.writing(app)
        app.key("ampersand", "eacute", "1")
        self.holds(app, field, "&é1")
        self.assertQuiet(app)

    def test_words_and_lines_are_told(self):
        app, field = self.writing()
        self.type("Mario Rossi, via Roma")
        app.key("Return")
        self.type("Bologna")
        words = field.queryText()
        line = words.getStringAtOffset(3, pyatspi.TEXT_GRANULARITY_LINE)
        self.assertEqual(line[0].rstrip("\n"), "Mario Rossi, via Roma")
        word = words.getStringAtOffset(8, pyatspi.TEXT_GRANULARITY_WORD)
        self.assertEqual(word[0].strip(" ,"), "Rossi")
        first = words.getRangeExtents(0, 5, pyatspi.WINDOW_COORDS)
        second = words.getRangeExtents(22, 26, pyatspi.WINDOW_COORDS)
        self.assertGreater(second[1], first[1] + 8)
        self.assertAlmostEqual(second[0], first[0], delta=2)
        self.assertGreater(first[2], 15)
        # A screen reader moves the caret.
        self.assertTrue(words.setCaretOffset(2))
        self.type("X")
        self.holds(app, field, "MaXrio Rossi, via Roma\nBologna")
        self.assertQuiet(app)

    def test_the_last_line_is_not_empty(self):
        """At the end of a text, where the caret is while writing, as in the fields of GTK."""
        app, field = self.writing()
        self.type("fine")
        self.holds(app, field, "fine")
        line = lambda at: tuple(field.queryText().getStringAtOffset(at, pyatspi.TEXT_GRANULARITY_LINE))
        self.assertEqual(line(4), ("fine", 0, 4))
        app.key("Return")
        self.holds(app, field, "fine\n")
        self.assertEqual(line(5), ("", 5, 5))
        self.type("ok")
        self.holds(app, field, "fine\nok")
        self.assertEqual(line(7), ("ok", 5, 7))
        self.assertQuiet(app)

    def test_accents_with_dead_keys_and_compose(self):
        app, field = self.writing()
        app.key("dead_grave", "a", "dead_tilde", "n", "dead_diaeresis", "o")
        self.holds(app, field, "àñö")
        app.key("Multi_key", "o", "c")
        self.holds(app, field, "àñö©")
        # The accent waits for its letter when a click ends the text: it does not land elsewhere.
        app.key("dead_grave")
        app.click_at(400, 500)
        wait("on the page", lambda: len(app.added()) == 1)
        self.assertIn("àñö©", app.names()[0])
        self.assertQuiet(app)

    def test_letters_that_cannot_be_written(self):
        app, field = self.writing()
        self.type("ab日")
        self.holds(app, field, "ab")
        app.find("label", app.text("app.editor.missing", "日"))
        self.type("c")
        wait("no warning", lambda: not app.is_shown("label", app.text("app.editor.missing", "日")))
        self.assertQuiet(app)

    def test_the_clipboard_while_writing(self):
        app, field = self.writing()
        self.type("uno due")
        app.key("ctrl+shift+Left", "ctrl+c", "End")
        self.type(" ")
        app.key("ctrl+v")
        self.holds(app, field, "uno due due")
        app.key("ctrl+a", "ctrl+x")
        self.holds(app, field, "")
        app.key("ctrl+v")
        self.holds(app, field, "uno due due")
        with Keeper() as keeper:
            self.assertEqual(keeper.text(), "uno due due")
            # Another program gives one with the ends of line of another system.
            path = self.folder / "text"
            path.write_bytes("tre\r\nquattro".encode())
            keeper.give("text/plain;charset=utf-8", path)
            app.key("ctrl+a", "ctrl+v")
            self.holds(app, field, "tre\nquattro")
        self.assertQuiet(app)

    def test_what_comes_late_does_not_land_in_another_text(self):
        """Nor in a new one, when the text that asked for it has been left."""
        app, field = self.writing()
        words = self.folder / "words"
        words.write_text("late")
        said = app.text("app.editor.cannot-paste")
        with Keeper() as keeper:
            keeper.give("text/plain;charset=utf-8", words)
            self.type("first")
            # The app has heard of what there is.
            time.sleep(1)
            keeper.hang(1.5)
            app.key("ctrl+v")
            # The same text, with another letter in the meantime.
            self.type("x")
            self.holds(app, field, "firstxlate")
            keeper.hang(1.5)
            app.key("ctrl+v")
            app.key("Escape")
            app.find("label", said)
            self.assertEqual(len(app.added()), 1)
            app, _ = self.writing(app, at=(100, 400))
            self.type("second")
            keeper.hang(2)
            app.key("ctrl+v")
            app, third = self.writing(app, at=(100, 550))
            self.type("third")
            time.sleep(3)
            self.assertEqual(self.content(third), "third")
        self.assertQuiet(app)

    def test_what_the_keyboard_selects_is_for_the_middle_button(self):
        app, field = self.writing()
        self.type("one two")
        app.key("ctrl+shift+Left")
        wait("a selection", lambda: field.queryText().getNSelections() == 1)
        app.key("End")
        pointer("mousemove", *app.on_screen(1, 102, 140), "click", 2)
        wait("the word", lambda: "twoone two" == self.content(field))
        self.assertQuiet(app)

    def test_the_middle_button_pastes_what_is_selected(self):
        app, field = self.writing()
        self.type("uno due")
        # Two clicks take a word, and it is at once what the middle button puts.
        x, y, width, height = field.queryText().getRangeExtents(0, 3, pyatspi.WINDOW_COORDS)
        app.click_at(105, 146, times=2)
        wait("a word", lambda: field.queryText().getNSelections() == 1)
        app.click_at(250, 146, button=2)
        self.holds(app, field, "uno dueuno")
        self.assertQuiet(app)

    def test_a_text_begun_with_the_keyboard(self):
        """The first letters go in it, also when they are spaces or the end of a line."""
        app = self.edit()
        app.tool("text")
        insert = app.button("app.editor.command.insert")
        app.key("ctrl+Tab")
        app.reach(insert, steps=60)
        # The button too is pressed with one of these keys.
        app.key("space")
        field = self.field(app)
        self.type("  a")
        app.key("Return", "Return", "space")
        self.type("b")
        self.holds(app, field, "  a\n\n b")
        app.key("Escape")
        # Enter goes in a text, and is not in it.
        app.key("Return")
        field = self.field(app)
        self.holds(app, field, "  a\n\n b")
        self.type(" c")
        self.holds(app, field, "  a\n\n b c")
        self.assertQuiet(app)

    def test_a_text_pasted_on_the_page(self):
        app = self.edit()
        with Keeper() as keeper:
            path = self.folder / "text"
            path.write_text("Incollato")
            keeper.give("text/plain;charset=utf-8", path)
            app.key("ctrl+v")
            self.holds(app, self.field(app), "Incollato")
        self.assertQuiet(app)

    def test_a_number_typed_before_another_tool(self):
        """It is about what was selected, and not about what the tool will make."""
        app, field = self.writing()
        self.type("Mario")
        app.key("Escape")
        app.wait_for_keyboard(app.added()[0])
        size = app.field("app.editor.property.size")
        app.click_on(size)
        app.wait_for_keyboard(size)
        app.key("ctrl+a", "3", "0")
        before = app.bounds(app.added()[0])
        button = app.find("toggle button", app.text("app.editor.tool.text"))
        left, top, width, height = app.bounds(button)
        # The padding of the bar is not in the places that GTK tells.
        pointer("mousemove", left + width // 2 + 12, top + height // 2 + 6, "click", 1)
        wait("the tool", lambda: has_state(button, pyatspi.STATE_PRESSED))
        wait("a larger text", lambda: app.bounds(app.added()[0])[3] > before[3] * 1.8)
        self.assertQuiet(app)


class Japanese(Text):
    """With the input method that a person in Japan has: the letters are composed, and chosen from a list."""

    # Only what is here: the others are of a keyboard without it.
    def setUp(self):
        super().setUp()
        self.daemon = subprocess.Popen(
            ["ibus-daemon", "--xim", "--replace"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL
        )
        self.addCleanup(self.daemon.wait)
        self.addCleanup(self.daemon.kill)

        def engine():
            # It says that it has failed also when it has not.
            subprocess.run(["ibus", "engine", "anthy"], capture_output=True)
            now = subprocess.run(["ibus", "engine"], capture_output=True, text=True)
            return now.stdout.strip() == "anthy"

        self.engine = engine

    def start(self, line=None):
        """In a new text, or at the end of the line of the document that is at a point."""
        # It is written among the settings, and the app has its own in the tests.
        def address():
            found = subprocess.run(["ibus", "address"], capture_output=True, text=True).stdout.strip()
            return found if found.startswith("unix:") else None

        where = wait("the address of ibus", address)
        kind = "letter" if line else "lease"
        app = self.edit(kind=kind, extra={"GTK_IM_MODULE": "ibus", "IBUS_ADDRESS": where})
        if line:
            app.click_at(*line)
            field = self.field(app)
            app.key("End")
        else:
            app, field = self.writing(app)
        before = self.content(field)
        wait("the Japanese input method", self.engine)

        def composes():
            """It starts a moment after it has been chosen: until then the letters are plain."""
            self.type("a")
            is_ready = self.content(field) == before + "あ"
            subprocess.run(["xdotool", "key", "Escape" if is_ready else "BackSpace"], check=True)
            return is_ready

        wait("letters being composed", composes)
        self.holds(app, field, before)
        return app, field

    def lists(self):
        """Where the window with the letters to choose from is."""
        found = subprocess.run(
            ["xdotool", "search", "--onlyvisible", "--class", "ibus-ui"], capture_output=True, text=True
        ).stdout.split()
        places = []
        for window in found:
            shell = ["xdotool", "getwindowgeometry", "--shell", window]
            side = subprocess.run(shell, capture_output=True, text=True).stdout
            places.append({k: int(v) for k, v in (line.split("=") for line in side.splitlines())})
        return [place for place in places if place["WIDTH"] > 40]

    def test_letters_are_composed_and_left_out(self):
        app, field = self.start()
        self.type("nihon")
        # The last one can still become another syllable.
        self.holds(app, field, "にほn")
        app.screenshot("japanese-composing", is_still=False)
        subprocess.run(["xdotool", "key", "space", "space"], check=True)
        [place] = wait("the list", self.lists)
        # Under the text, whose first line is there.
        x, y = app.on_screen(1, 100, 140)
        self.assertLess(abs(place["X"] - x), 60)
        self.assertTrue(0 <= place["Y"] - y < 60, place)
        subprocess.run(["xdotool", "key", "Return"], check=True)
        # The fonts of the app do not have them: they were seen while they were composed.
        self.holds(app, field, "")
        said = app.text("app.editor.missing", "").split("{")[0].strip()

        def warning():
            shown = [n for n in app.all("label") if n.name.startswith(said)]
            return next((n.name for n in shown if has_state(n, pyatspi.STATE_SHOWING)), None)

        # Which letters depends on the word that the list has second.
        self.assertRegex(wait("the warning", warning), "[\u3040-\u9fff]$")
        self.assertQuiet(app)

    def test_inside_a_line_of_the_document(self):
        app, field = self.start(line=(120, 146))
        said = "on the price of 100"
        self.type("nihon")
        self.holds(app, field, said + "にほn")
        app.screenshot("japanese-in-a-line", is_still=False)
        subprocess.run(["xdotool", "key", "space", "space"], check=True)
        [place] = wait("the list", self.lists)
        # Under the end of the line.
        x, y = app.on_screen(1, 215, 146)
        self.assertLess(abs(place["X"] - x), 60)
        self.assertTrue(0 <= place["Y"] - y < 60, place)
        subprocess.run(["xdotool", "key", "Return"], check=True)
        # No font of the app has them.
        self.holds(app, field, said)
        subprocess.run(["ibus", "engine", "xkb:us::eng"], check=True)
        self.type("0")
        self.holds(app, field, said + "0")
        self.assertQuiet(app)

    def test_told_to_end_with_nothing_that_can_be_written(self):
        app, field = self.start()
        self.type("ka")
        self.holds(app, field, "か")
        start = time.monotonic()
        app.process.terminate()
        self.assertEqual(app.process.wait(timeout=20), 0)
        self.assertLess(time.monotonic() - start, 2)
        self.assertNotIn("could not be saved", app.log())
        self.assertNotIn("contract-edited.pdf", self.files())

    def test_a_click_ends_what_is_being_composed(self):
        """What the input method answers after it does not land in another text."""
        app, field = self.start()
        self.type("ka")
        self.holds(app, field, "か")
        app.tool("text")
        app.click_at(100, 400)
        second = self.field(app)
        self.holds(app, second, "")
        subprocess.run(["ibus", "engine", "xkb:us::eng"], check=True)
        self.type("due")
        self.holds(app, second, "due")
        self.assertQuiet(app)


# The tests of `Text` are not to be done again.
for name in [name for name in dir(Text) if name.startswith("test_")]:
    setattr(Japanese, name, None)


if __name__ == "__main__":
    unittest.main()
