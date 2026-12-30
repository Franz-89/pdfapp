"""Writing on a page, with real keys, and what a screen reader is told of it."""

import subprocess
import unittest

import pyatspi

from uitest import Case, Keeper, has_state, pointer, role, wait


class Text(Case):
    def edit(self, lang="en", **looks):
        app = self.open(self.make("lease", "contract.pdf", 3), lang=lang, **looks)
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

    def holds(self, app, field, text):
        def content():
            field.clearCache()
            words = field.queryText()
            return words.getText(0, words.characterCount)

        try:
            wait(f"the text {text!r}", lambda: content() == text)
        except AssertionError as error:
            raise AssertionError(f"{error}: it is {content()!r}") from None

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
        second = words.getRangeExtents(23, 27, pyatspi.WINDOW_COORDS)
        self.assertGreater(second[1], first[1] + 8)
        self.assertAlmostEqual(second[0], first[0], delta=2)
        self.assertGreater(first[2], 15)
        # A screen reader moves the caret.
        self.assertTrue(words.setCaretOffset(2))
        self.type("X")
        self.holds(app, field, "MaXrio Rossi, via Roma\nBologna")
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


if __name__ == "__main__":
    unittest.main()
