"""The lines of text and the images that are already in a document: written in, moved, replaced, deleted."""

import ctypes
import json
import subprocess
import sys
import time
import unittest
from pathlib import Path

import pyatspi

from uitest import (
    BINARY,
    Case,
    Keeper,
    OtherProgram,
    has_state,
    picture,
    pointer,
    read,
    role,
    wait,
)

HERE = Path(__file__).parent
TURNED = (842, 595)
# In the kind `letter`: the middle of each line, and what it says.
PARTIES = ((120, 96), "The parties agree")
PRICE = ((120, 146), "on the price of 100")
MAY = ((150, 194), "before the end of May")
IMAGE = (150, 382)


def pointer_name():
    """What the pointer on the screen is called."""

    class Image(ctypes.Structure):
        _fields_ = [
            *((name, ctypes.c_short) for name in ("x", "y")),
            *((name, ctypes.c_ushort) for name in ("width", "height", "across", "down")),
            ("serial", ctypes.c_ulong),
            ("pixels", ctypes.c_void_p),
            ("atom", ctypes.c_ulong),
            ("name", ctypes.c_char_p),
        ]

    x11, xfixes = ctypes.CDLL("libX11.so.6"), ctypes.CDLL("libXfixes.so.3")
    x11.XOpenDisplay.restype = ctypes.c_void_p
    xfixes.XFixesGetCursorImage.argtypes = [ctypes.c_void_p]
    xfixes.XFixesGetCursorImage.restype = ctypes.POINTER(Image)
    screen = x11.XOpenDisplay(None)
    events = ctypes.byref(ctypes.c_int()), ctypes.byref(ctypes.c_int())
    xfixes.XFixesQueryExtension(ctypes.c_void_p(screen), *events)
    name = xfixes.XFixesGetCursorImage(screen).contents.name.decode()
    x11.XCloseDisplay(ctypes.c_void_p(screen))
    return name


class Pieces(Case):
    def edit(self, kind="letter", pages=1, lang="en", size=(1200, 800), **looks):
        self.file = kind if isinstance(kind, Path) else self.make(kind, "a.pdf", pages)
        app = self.open(self.file, lang=lang, **looks)
        app.settle()
        scale = looks.get("scale", 1)
        app.resize(size[0] * scale, size[1] * scale)
        app.edit()
        if kind != "lease":
            wait("the lines", app.pieces)
        return app

    def field(self, app):
        """The line being written, with the keyboard in it."""

        def probe():
            focus = app.focused()
            return focus if focus is not None and role(focus) == "text" else None

        return wait("the line being written", probe)

    def type(self, text):
        subprocess.run(["xdotool", "type", "--delay", "30", text], check=True)

    def content(self, field):
        field.clearCache()
        words = field.queryText()
        return words.getText(0, words.characterCount)

    def holds(self, field, text):
        try:
            wait(f"the text {text!r}", lambda: self.content(field) == text)
        except AssertionError as error:
            raise AssertionError(f"{error}: it is {self.content(field)!r}") from None

    def select(self, app, at, **where):
        """Takes a line without writing in it."""
        app.click_at(*at, **where)
        self.field(app)
        app.key("Escape")
        wait("the line selected", lambda: len(app.chosen()) == 1)

    def save(self, app):
        """Saves, and gives the words of the new file, line by line."""
        new = self.file.with_name(f"{self.file.stem}-edited.pdf")
        app.click("app.editor.unsaved.save")
        wait("the new file", new.exists)
        app.find("button", app.text("app.action.continue"))
        read(new)
        return self.words(new)

    def words(self, file):
        command = ["pdftotext", "-layout", str(file), "-"]
        found = subprocess.run(command, capture_output=True, text=True, check=True).stdout
        return [" ".join(line.split()) for line in found.splitlines() if line.strip()]


class Lines(Pieces):
    def test_a_line_is_corrected_and_saved(self):
        app = self.edit()
        app.click_at(*PRICE[0])
        field = self.field(app)
        self.holds(field, PRICE[1])
        self.assertFalse(has_state(field, pyatspi.STATE_MULTI_LINE))
        app.key("End", *["BackSpace"] * 3)
        self.type("250 euro")
        self.holds(field, "on the price of 250 euro")
        # A line stays one: Enter ends it.
        app.key("Return")
        app.piece("on the price of 250 euro")
        app.key("ctrl+z")
        app.piece(PRICE[1])
        app.key("ctrl+shift+z")
        app.piece("on the price of 250 euro")
        words = self.save(app)
        self.assertIn("on the price of 250 euro", words)
        self.assertNotIn(PRICE[1], words)
        self.assertQuiet(app)

    def test_a_line_is_dragged_made_larger_colored_and_deleted(self):
        for lang in ("en", "it"):
            with self.subTest(lang):
                app = self.edit(lang=lang, scheme="dark" if lang == "it" else "light")
                line = app.piece(MAY[1])
                left, top, width, height = app.bounds(line)
                app.pull(MAY[0], (MAY[0][0] + 60, MAY[0][1] + 300))
                by = [b - a for a, b in zip(app.on_screen(1, 0, 0), app.on_screen(1, 60, 300))]

                def is_moved():
                    now = app.bounds(app.piece(MAY[1]))
                    wanted = (left + by[0], top + by[1], width, height)
                    # It can be drawn a little to the side, to be in line with something.
                    return all(abs(a - b) <= 8 for a, b in zip(now, wanted))

                wait("the line in its new place", is_moved)
                app.set_number("app.editor.property.size", "36")
                wait("a larger line", lambda: app.bounds(app.piece(MAY[1]))[2] > width * 1.4)
                app.set_color("app.editor.property.color", "app.editor.color.red")
                app.screenshot(f"line-changed-{lang}")
                app.key("ctrl+z", "ctrl+z", "ctrl+z")
                wait("as it was", lambda: app.bounds(app.piece(MAY[1])) == (left, top, width, height))
                app.key("Delete")
                wait("no line", lambda: not any(MAY[1] in name for name in self.names(app)))
                self.assertNotIn(MAY[1], self.save(app))
                self.assertQuiet(app)
                app.stop()

    def names(self, app):
        return [node.name for node in app.pieces()]

    def test_on_a_turned_page_at_twice_the_size(self):
        app = self.edit("letter-turned", scale=2)
        # The lines go down, and the first one is on the right.
        app.click_at(842 - 96, 120, size=TURNED)
        field = self.field(app)
        self.holds(field, PARTIES[1])
        app.key("End")
        self.type("d")
        self.holds(field, PARTIES[1] + "d")
        app.screenshot("line-turned-writing", is_still=False)
        # The caret is where the text ends: below, and lying down.
        text = field.queryText()
        x, y, width, height = text.getCharacterExtents(len(PARTIES[1]), pyatspi.WINDOW_COORDS)
        self.assertGreater(width, height)
        app.key("Escape")
        self.assertIn(PARTIES[1] + "d", self.save(app))
        self.assertQuiet(app)

    def test_the_clipboard_inside_a_line(self):
        app = self.edit()
        app.click_at(*PARTIES[0])
        field = self.field(app)
        self.holds(field, PARTIES[1])
        with Keeper() as keeper:
            app.key("Home", *["shift+Right"] * 3, "ctrl+c")
            wait("a copy", lambda: "text/plain;charset=utf-8" in keeper.take())
            self.assertEqual(keeper.text(), "The")
            app.key("End", "space", "ctrl+v")
            self.holds(field, PARTIES[1] + " The")
            # More lines become one.
            some = self.folder / "some.txt"
            some.write_text("one\ntwo")
            app.key("ctrl+a")
            keeper.give("text/plain;charset=utf-8", some)
            app.key("ctrl+v")
            self.holds(field, "one two")
            app.key("ctrl+a", "ctrl+x")
            self.holds(field, "")
        app.key("ctrl+z")
        self.holds(field, "one two")
        self.assertQuiet(app)

    def test_what_is_typed_before_the_letters_come(self):
        """With an engine that is slow the person does not wait."""
        real = Path(BINARY).with_name("pdfapp-worker")
        extra = {"PDFAPP_WORKER": str(HERE / "slow_worker.py"), "REAL_WORKER": str(real)}
        app = self.edit(extra={**extra, "WORKER_DELAY": "0.4"})
        app.click_at(*PARTIES[0])
        app.key("End")
        self.type("ment")
        # And goes on with another line before the first has its letters.
        app.click_at(*PRICE[0])
        app.key("End")
        self.type(" euro")
        app.piece(PARTIES[1] + "ment")
        field = self.field(app)
        self.holds(field, PRICE[1] + " euro")
        words = self.save(app)
        self.assertIn(PARTIES[1] + "ment", words)
        self.assertIn(PRICE[1] + " euro", words)
        self.assertQuiet(app)

    def test_saved_before_the_letters_come(self):
        """The new file has what was typed: the save waits for it."""
        real = Path(BINARY).with_name("pdfapp-worker")
        extra = {"PDFAPP_WORKER": str(HERE / "slow_worker.py"), "REAL_WORKER": str(real)}
        app = self.edit(extra={**extra, "WORKER_DELAY": "0.4"})
        app.click_at(*PARTIES[0])
        app.key("End", "d")
        # As a hand does. In the same moment the letter would not be known to the button yet.
        time.sleep(0.1)
        app.key("ctrl+s")
        new = self.folder / "a-edited.pdf"
        wait("the new file", new.exists, 40)
        app.find("button", app.text("app.action.continue"))
        self.assertIn(PARTIES[1] + "d", self.words(new))
        self.assertQuiet(app)

    def test_a_letter_that_the_font_does_not_have(self):
        """The app itself writes in a file only the letters that are used."""
        app = self.edit("lease")
        app.tool("text")
        app.click_at(80, 120)
        self.field(app)
        self.type("Total 100")
        app.key("Escape")
        self.save(app)
        app.stop()
        app = self.edit(self.folder / "a-edited.pdf")
        app.click_at(95, 128)
        field = self.field(app)
        # What the app writes ends with a space, for who copies more lines in a reader.
        self.holds(field, "Total 100 ")
        app.key("End")
        self.type("kg")
        self.holds(field, "Total 100 kg")
        app.find("label", app.text("app.editor.similar-letters"))
        app.screenshot("line-similar-letters", is_still=False)
        app.key("Escape")
        self.assertIn("Total 100 kg", self.save(app))
        self.assertQuiet(app)

    def test_leaving_in_the_middle_of_a_line(self):
        app = self.edit()
        app.click_at(*PARTIES[0])
        self.holds(self.field(app), PARTIES[1])
        app.key("End")
        self.type("d")
        app.key("ctrl+q")
        app.button("app.editor.unsaved.discard")
        # It is the usual answer.
        app.key("Return")
        self.assertEqual(app.process.wait(timeout=30), 0)
        self.assertIn(PARTIES[1] + "d", self.words(self.folder / "a-edited.pdf"))
        self.assertQuiet(app)

    def test_told_to_end_in_the_middle_of_a_line(self):
        app = self.edit()
        app.click_at(*PARTIES[0])
        self.holds(self.field(app), PARTIES[1])
        app.key("End")
        self.type("d")
        app.process.terminate()
        self.assertEqual(app.process.wait(timeout=20), 0)
        self.assertIn(PARTIES[1] + "d", self.words(self.folder / "a-edited.pdf"))
        self.assertQuiet(app)


class Images(Pieces):
    def image(self, app):
        return app.piece(app.text("app.editor.piece.picture"))

    def take(self, app):
        app.click_at(*IMAGE)
        wait("the image selected", lambda: len(app.chosen()) == 1)
        app.wait_for_keyboard(self.image(app))

    def test_an_image_is_moved_turned_and_deleted(self):
        app = self.edit()
        left, top, width, height = app.bounds(self.image(app))
        app.pull(IMAGE, (IMAGE[0] + 100, IMAGE[1] + 50))
        wait("the image moved", lambda: app.bounds(self.image(app))[0] > left + 60)
        now = app.bounds(self.image(app))
        # The corner below on the right.
        app.pull((340, 492), (300, 465))
        wait("a smaller image", lambda: app.bounds(self.image(app))[2] < width - 20)
        app.key("ctrl+z")
        wait("as large as before", lambda: app.bounds(self.image(app)) == now)
        menu = self.menu(app, (250, 432))
        self.assertIn(app.text("app.pages.rotate-right"), menu)
        app.press(app.find("menu item", app.text("app.pages.rotate-right")))
        wait("the image turned", lambda: app.bounds(self.image(app))[3] > height * 1.2)
        # With the keyboard the menu opens beside it.
        app.key("shift+F10")
        x, y, _, _ = app.bounds(app.find("menu item", app.text("app.editor.command.replace-image")))
        left, top, width, height = app.bounds(self.image(app))
        self.assertTrue(left - 20 < x < left + width + 20 and top - 20 < y < top + height + 40)
        app.key("Escape")
        app.wait_for_keyboard(self.image(app))
        app.key("Delete")
        name = app.text("app.editor.piece.picture")
        wait("no image", lambda: not any(n.name.startswith(name) for n in app.pieces()))
        self.save(app)
        self.assertQuiet(app)

    def menu(self, app, at):
        app.click_at(*at, button=3)

        def entries():
            shown = [n for n in app.all("menu item") if has_state(n, pyatspi.STATE_SHOWING)]
            return [n.name for n in shown]

        return wait("the menu", entries)

    def test_an_image_is_replaced_from_the_panel(self):
        photo = picture(self.folder / "photo.png", 400, 200)
        log, answers = self.folder / ".calls", self.folder / ".answers"
        answer = {"files": [photo.as_uri()], "folder": "", "delay": 0, "documents": {}}
        answers.write_text(json.dumps(answer))
        desktop = subprocess.Popen([sys.executable, HERE / "false_desktop.py", log, answers])
        self.addCleanup(lambda: (desktop.kill(), desktop.wait()))
        wait("the desktop", lambda: log.exists() and "ready" in log.read_text())
        app = self.edit(extra={"GDK_DEBUG": "portals"})
        x, y = app.on_screen(1, *IMAGE)
        before = self.color(x, y)
        self.take(app)
        app.click("app.editor.command.replace-image")
        # The same place, with other proportions.
        wait("the other image", lambda: self.color(x, y) != before)
        _, _, width, height = app.bounds(self.image(app))
        self.assertAlmostEqual(width / height, 2, delta=0.05)
        self.assertEqual(app.added(), [])
        self.save(app)
        self.assertQuiet(app)

    def test_dropped_on_the_image_that_is_selected(self):
        """It takes its place. Anywhere else, and on one that is not selected, it is added."""
        photo = picture(self.folder / "photo.png", 400, 200)
        app = self.edit()
        x, y = app.on_screen(1, *IMAGE)
        before = self.color(x, y)
        with OtherProgram(photo) as other:
            other.hold_over(x, y)
            pointer("mouseup", 1)
            wait("the image added", lambda: len(app.added()) == 1)
        app.give_keyboard()
        app.key("ctrl+z")
        wait("no image added", lambda: not app.added())
        self.take(app)
        left, top, width, _ = app.bounds(self.image(app))
        with OtherProgram(photo) as other:
            edge = (left + width // 4, top + 1)
            plain = self.color(*edge)
            other.hold_over(x, y)
            wait("the mark", lambda: self.color(*edge) != plain)
            app.screenshot("image-held-over")
            accent = self.color(*edge)
            pointer("mousemove", x + 250, y, "mousemove", x + 260, y)
            wait("the mark gone", lambda: self.color(*edge) != accent)
            pointer("mousemove", x + 10, y, "mousemove", x, y)
            wait("the mark again", lambda: self.color(*edge) == accent)
            pointer("mouseup", 1)
            wait("the other image", lambda: self.color(x, y) != before)
        self.assertEqual(app.added(), [])
        _, _, width, height = app.bounds(self.image(app))
        self.assertAlmostEqual(width / height, 2, delta=0.05)
        self.save(app)
        self.assertQuiet(app)

    def slow(self):
        """An engine that gives the image some time after the key."""
        real = Path(BINARY).with_name("pdfapp-worker")
        return {"PDFAPP_WORKER": str(HERE / "slow_worker.py"), "REAL_WORKER": str(real), "WORKER_DELAY": "1"}

    def test_what_is_copied_meanwhile_stays(self):
        """An image that comes late does not take the place of something newer, and is not cut."""
        app = self.edit(extra=self.slow())
        some = self.folder / "some.txt"
        some.write_text("newer")
        said = app.text("app.editor.image-not-copied")
        with Keeper() as keeper:
            keeper.give("text/plain;charset=utf-8", some)
            self.take(app)
            for key in ("ctrl+c", "ctrl+x"):
                with self.subTest(key):
                    app.key(key)
                    keeper.give("text/plain;charset=utf-8", some)
                    app.find("label", said)
                    self.assertEqual(keeper.text(), "newer")
                    self.assertEqual(app.chosen(), [self.image(app).name])
                    wait("the message gone", lambda: not app.is_shown("label", said))
        self.assertQuiet(app)

    def test_pasted_right_after_the_copy(self):
        """It waits for the image, and does not paste what was there before."""
        app = self.edit(extra=self.slow())
        some = self.folder / "some.txt"
        some.write_text("older")
        with Keeper() as keeper:
            keeper.give("text/plain;charset=utf-8", some)
            self.take(app)
            app.key("ctrl+c", "ctrl+v")
            wait("the copy", lambda: len(app.added()) == 1)
            name = app.text("app.editor.object.on-page", app.text("app.editor.object.image"), 1)
            self.assertEqual(app.names(), [name])
            app.give_keyboard()
            app.key("ctrl+z")
            wait("no copy", lambda: not app.added())
            self.take(app)
            app.key("ctrl+x", "ctrl+v")
            wait("the copy", lambda: len(app.added()) == 1)
        words = app.text("app.editor.piece.picture")
        self.assertFalse(any(node.name.startswith(words) for node in app.pieces()))
        self.assertQuiet(app)

    def test_copied_for_other_programs(self):
        app = self.edit()
        with Keeper() as keeper:
            self.select(app, PRICE[0])
            app.key("ctrl+c")
            wait("the words", lambda: "text/plain;charset=utf-8" in keeper.take())
            self.assertEqual(keeper.text(), PRICE[1])
            self.take(app)
            app.key("ctrl+x")
            wait("the picture", lambda: "image/png" in keeper.take())
            # As large as it is in the document, and not as it is seen.
            self.assertEqual(keeper.size(), (120, 80))
            name = app.text("app.editor.piece.picture")
            wait("no image", lambda: not any(n.name.startswith(name) for n in app.pieces()))
            # It comes back as something added.
            app.key("ctrl+v")
            wait("the image added", lambda: len(app.added()) == 1)
        self.assertQuiet(app)

    def color(self, x, y):
        command = ["import", "-window", "root", "-crop", f"1x1+{x}+{y}", "-depth", "8", "rgb:-"]
        return tuple(subprocess.run(command, capture_output=True, check=True).stdout[:3])

    def test_the_pointer_says_what_a_press_does(self):
        app = self.edit()
        app.give_keyboard()

        def is_seen(at, *names):
            pointer("mousemove", *app.on_screen(1, *at))
            try:
                wait(f"the pointer {names[0]!r}", lambda: pointer_name() in names)
            except AssertionError as error:
                raise AssertionError(f"{error}: it is {pointer_name()!r}") from None

        # Or what each is called in the older themes.
        is_seen(PARTIES[0], "text", "xterm")
        is_seen(IMAGE, "move", "all-scroll", "fleur")
        is_seen((450, 300), "default", "left_ptr")
        self.take(app)
        is_seen((240, 442), "nwse-resize", "bd_double_arrow", "size_fdiag")
        self.assertQuiet(app)

    def test_a_scan_is_taken_only_on_purpose(self):
        app = self.edit("scan")
        app.click_at(300, 200)
        time.sleep(0.5)
        self.assertEqual(app.chosen(), [])
        app.click_at(300, 200, times=2)
        name = app.text("app.editor.piece.picture")
        wait("the scan", lambda: [n.split(",")[0] for n in app.chosen()] == [name])
        app.screenshot("scan-taken")
        self.assertQuiet(app)


class Reached(Pieces):
    """Without the pointer, and without seeing the screen."""

    def test_each_has_its_name_and_its_place(self):
        # The number at the end of the page is out of sight, and is not told.
        app = self.edit(pages=2, lang="it")
        names = [node.name for node in app.pieces() if node.name.endswith("1")]
        words = [PARTIES[1], PRICE[1], MAY[1], "in two copies, one for each"]
        lines = [app.text("app.editor.piece.line", word) for word in words]
        lines.append(app.text("app.editor.piece.picture"))
        wanted = {app.text("app.editor.object.on-page", line, 1) for line in lines}
        self.assertEqual(set(names), wanted)
        self.assertEqual(len(names), len(wanted))
        for zoom in (50, 200):
            app.zoom_to(zoom)
            app.key("Home")
            wait("the places", lambda: self.is_around(app, app.piece(PARTIES[1]), *PARTIES[0]))
        pages = [node.name for node in app.all("list") if any(w.isdigit() for w in node.name.split())]
        self.assertEqual(len(pages), len(set(pages)), pages)
        self.assertQuiet(app)

    def is_around(self, app, node, x, y):
        left, top, width, height = app.bounds(node)
        x, y = app.on_screen(1, x, y)
        return left < x < left + width and top < y < top + height

    def test_with_the_keyboard_alone(self):
        app = self.edit()
        app.draw("rectangle", (300, 80), (500, 200))
        app.wait_for_keyboard(app.added()[0])
        app.key("ctrl+j")
        app.wait_for_keyboard(app.pieces()[0])
        first = app.focused().name
        app.key("Tab")
        wait("the next line", lambda: app.focused() and app.focused().name not in ("", first))
        name = app.focused().name
        self.assertEqual(app.chosen(), [name])
        before = app.bounds(app.focused())
        app.key(*["shift+Down"] * 3)
        wait("the line moved", lambda: app.bounds(app.focused())[1] > before[1] + 20)
        app.key("Return")
        field = self.field(app)
        app.key("End")
        self.type("X")
        wait("the letter", lambda: self.content(field).endswith("X"))
        app.key("Escape")
        wait("the line again", lambda: role(app.focused()) == "list item")
        app.key("ctrl+j")
        app.wait_for_keyboard(app.added()[0])
        self.assertQuiet(app)

    def test_what_a_screen_reader_hears_of_a_line(self):
        app = self.edit()
        app.press(app.piece(PRICE[1]))
        app.wait_for_keyboard(app.piece(PRICE[1]))
        app.key("Return")
        field = self.field(app)
        self.assertIn(PRICE[1], field.name)
        text = field.queryText()
        app.key("Home", "ctrl+Right", "shift+Right")

        def selection():
            field.clearCache()
            return text.getNSelections() and text.getSelection(0)

        start, end = wait("a letter selected", selection)
        self.assertEqual((start, end - start), (2, 1))
        word = text.getStringAtOffset(8, pyatspi.TEXT_GRANULARITY_WORD)
        self.assertEqual(word[0].strip(), "price")
        # Each letter has its place, one after the other along the line.
        places = [text.getCharacterExtents(at, pyatspi.WINDOW_COORDS) for at in (0, 5, 10)]
        self.assertTrue(places[0][0] < places[1][0] < places[2][0], places)
        self.assertQuiet(app)

    def test_two_thousand_lines(self):
        """Only those in sight are elements."""
        app = self.edit("crowded", pages=2)
        app.zoom_to(200)
        app.key("Home")

        def names():
            return {node.name for node in app.pieces()}

        app.piece("at 0.50")
        few = wait("some lines", lambda: 0 < len(names()) < 500 and names())
        app.key("Page_Down", "Page_Down")
        wait("others", lambda: (now := names()) and not now & few and len(now) < 500)
        app.key("Home")
        wait("the first ones again", lambda: names() == few)
        # The keyboard goes also where nothing has been made yet.
        app.key("ctrl+j")
        app.wait_for_keyboard(app.piece(app.text("app.editor.piece.line", "1") + ","))
        self.assertQuiet(app)


if __name__ == "__main__":
    unittest.main()
