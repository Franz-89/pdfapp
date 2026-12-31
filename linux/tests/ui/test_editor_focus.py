"""Where the keys go, and where things are, after something else was used."""

import subprocess
import time
import unittest

import pyatspi

from uitest import PAPERS, Case, has_state, pointer, role, wait

RECTANGLE = ((100, 120), (260, 200))


class Focus(Case):
    def setUp(self):
        super().setUp()
        self.app = self.open(self.make("lease", "contract.pdf", 12))
        self.app.settle()
        self.app.resize(1200, 800)
        self.app.edit()
        self.app.draw("rectangle", *RECTANGLE)

    def tearDown(self):
        self.assertQuiet(self.app)

    def place(self, which=0):
        return self.app.bounds(self.app.added()[which])

    def assertKeysAreForThePages(self, after):
        """The arrows move what is selected, Ctrl+C and Ctrl+V copy it, Delete takes it away."""
        app = self.app
        app.wait_for_keyboard(app.added()[0])
        before = self.place()
        self.type("shift+Right", "shift+Right")
        wait(f"it moves after {after}", lambda: self.place()[0] > before[0] + 15)
        self.type("ctrl+c", "ctrl+v")
        wait(f"a copy after {after}", lambda: len(app.added()) == 2)
        self.type("Delete")
        wait(f"one less after {after}", lambda: len(app.added()) == 1)
        self.type("ctrl+a")
        wait("it is selected", lambda: len(app.chosen()) == 1)

    def type(self, *keys):
        # Not `App.key`, which gives the keyboard to the window first: here it must be there already.
        self.app.key(*keys)

    def small_picture(self, page):
        pages = self.app.find("list", self.app.text("app.editor.pages"))
        name = self.app.text("app.editor.page-of", page, 12)
        return next(n for n in pages if n is not None and n.name == name)

    def test_after_a_small_picture(self):
        """The page is another, so that nothing is as it was before the click."""
        app = self.app
        app.point_and_click(self.small_picture(2))
        app.find("button", app.text("app.editor.page-of", 2, 12))
        app.wait_for_keyboard(app.added()[0])
        app.point_and_click(self.small_picture(1))
        app.find("button", app.text("app.editor.page-of", 1, 12))
        self.assertKeysAreForThePages("a small picture")

    def test_after_the_controls_of_the_panel(self):
        app = self.app
        # The button for a step more is the right end of the field.
        width = app.find("spin button", app.text("app.editor.property.width"))
        left, top, across, down = app.bounds(width)
        # With the padding of the panel and of the row, which GTK leaves out.
        before = app.read(self.number())
        pointer("mousemove", left + across - 16 + 20, top + down // 2 + 8, "click", 1)
        wait("a thicker line", lambda: app.read(self.number()) != before)
        self.assertKeysAreForThePages("a step more")
        fill = app.find("grouping", app.text("app.editor.property.fill"))
        blue = app.text("app.editor.color.blue")
        button = next(n for n in fill if n is not None and n.name == blue)
        app.point_and_click(button, padding=20, below=8)
        wait("the color", lambda: has_state(button, pyatspi.STATE_PRESSED))
        self.assertKeysAreForThePages("a color")

    def test_after_the_other_buttons(self):
        app = self.app
        app.point_and_click(app.button("app.editor.command.zoom-in"), padding=18)
        self.assertKeysAreForThePages("the zoom")
        app.point_and_click(app.button("app.menu.undo"))
        wait("the copy again", lambda: len(app.added()) == 2)
        app.point_and_click(app.button("app.menu.undo"))
        wait("no copy", lambda: len(app.added()) == 1)
        app.key("ctrl+a")
        self.assertKeysAreForThePages("undo")
        menu = next(n for n in app.all("button") if n.name.endswith("%"))
        app.point_and_click(menu, padding=18)
        app.press(app.find("menu item", "100%"))
        self.assertKeysAreForThePages("the menu of the zoom")

    def type_width(self, typed):
        """Types a number and leaves it there, without Enter."""
        field = self.app.field("app.editor.property.width")
        self.app.click_on(field)
        self.app.wait_for_keyboard(field)
        self.app.key("ctrl+a", *typed)

    def width(self):
        """How thick the line of the rectangle is on the screen, in pixels."""
        x, y = self.app.on_screen(1, 150, 105)
        _, below = self.app.on_screen(1, 150, 135)
        return self.red(["import", "-window", "root", "-crop", f"1x{below - y}+{x}+{y}"])

    def width_in(self, file):
        """The same in a file, as the engine draws it: a pixel is a point."""
        picture = self.folder / "page.ppm"
        subprocess.run([PAPERS, "draw", str(file), "842", str(picture)], check=True)
        return self.red(["magick", str(picture), "-crop", "1x30+150+105"])

    def red(self, command):
        line = subprocess.run([*command, "-depth", "8", "rgb:-"], capture_output=True, check=True)
        line = line.stdout
        return sum(line[i : i + 3] == b"\xd6\x2b\x2b" for i in range(0, len(line), 3))

    def test_a_number_typed_is_not_lost(self):
        """Without Enter, whatever is done next: with the pointer, a shortcut, a button."""
        app = self.app

        def another():
            app.click_at(400, 450)

        def tool():
            app.tool("ellipse")
            app.tool("select")

        for what, typed, leave in (
            ("selecting something else", "9", another),
            ("choosing a tool", "12", tool),
            ("saving with the keys", "6", lambda: app.key("ctrl+s")),
            ("saving with the button", "15", lambda: app.click("app.editor.unsaved.save")),
        ):
            with self.subTest(what):
                app.click_at(100, 160)
                wait("selected", lambda: len(app.chosen()) == 1)
                self.type_width(typed)
                files = len(list(self.folder.glob("*.pdf")))
                leave()
                if "saving" in what:
                    wait("the new file", lambda: len(list(self.folder.glob("*.pdf"))) == files + 1)
                    app.find("button", app.text("app.action.continue"))
                    app.key("Escape")
                # 85% and 96 pixels for 72 points, less the soft edge on both sides.
                wanted = int(typed) * 1.133
                wait(f"{typed} pt", lambda: abs(self.width() - wanted) <= 2)
                if "saving" in what:
                    # What is in the file, and not only on the screen.
                    new = max(self.folder.glob("*edited*.pdf"), key=lambda path: path.stat().st_mtime)
                    self.assertAlmostEqual(self.width_in(new), int(typed), delta=2)

    def reach_and_press(self, node):
        """From the pages, with what is selected on them: Tab alone would leave it."""
        app = self.app
        app.key("ctrl+Tab")
        app.reach(node, steps=60)
        app.key("Return")

    def test_buttons_that_go_away(self):
        """Pressed with the keyboard, they leave it to the pages and not to nobody."""
        app = self.app
        canvas = app.find("grouping", "contract.pdf")
        self.reach_and_press(app.button("app.editor.did.duplicate"))
        wait("a copy", lambda: len(app.added()) == 2)
        self.reach_and_press(app.button("app.menu.remove"))
        wait("one less", lambda: len(app.added()) == 1)
        app.wait_for_keyboard(canvas)
        app.key("ctrl+s")
        # The one that sends the results away is after the other three.
        last = app.find("button", app.text("app.action.continue"))
        app.reach(last, "shift+Tab")
        app.key("Tab", "Return")
        wait("no results", lambda: not app.is_shown("button", app.text("app.action.continue")))
        app.wait_for_keyboard(canvas)
        app.key("ctrl+a", "Delete")
        wait("nothing", lambda: app.added() == [])

    def test_a_narrower_window_leaves_the_keyboard_where_it_is(self):
        """What goes away takes nothing with it: the space bar would undo the work."""
        app = self.app
        app.wait_for_keyboard(app.added()[0])
        for width in (880, 660, 880, 1200):
            with self.subTest(width=width):
                app.resize(width, 700)
                wait("the window", lambda: app.width() == width)
                app.wait_until_still(0, 0, width, 700)
                app.wait_for_keyboard(app.added()[0])
                before = self.place()
                # Down and up again, as wide as it is.
                app.key("space", "shift+space")
                self.assertEqual(len(app.added()), 1)
                app.key("shift+Down")
                wait("it moves", lambda: self.place()[1] != before[1])
        # Also when nothing is selected.
        app.key("Escape")
        app.resize(880, 700)
        wait("the window", lambda: app.width() == 880)
        app.wait_until_still(0, 0, 880, 700)
        app.wait_for_keyboard(app.find("grouping", "contract.pdf"))

    def test_a_narrower_window_takes_the_panel_away_with_the_keyboard(self):
        """It goes to the pages, and not to the first button, which undoes."""
        app = self.app

        def in_the_field():
            app.click_on(self.number())
            app.wait_for_keyboard(self.number())
            app.key("ctrl+a", "9")

        def in_the_search():
            app.key("ctrl+f")
            search = app.find("entry", app.text("app.search"))
            wait("the search", lambda: app.is_in(search))

        for begin in (in_the_field, in_the_search):
            with self.subTest(begin.__name__):
                app.resize(1300, 700)
                wait("the window", lambda: app.width() == 1300)
                app.wait_until_still(0, 0, 1300, 700)
                begin()
                app.resize(880, 700)
                wait("the window", lambda: app.width() == 880)
                app.wait_for_keyboard(app.added()[0])
                # The panel slides away, and it is after that that it would go elsewhere.
                time.sleep(0.8)
                app.wait_for_keyboard(app.added()[0])
                app.key("space")
                time.sleep(0.3)
                self.assertEqual(len(app.added()), 1)
                app.key("shift+space")
        app.resize(1300, 700)
        wait("what was typed is still there", lambda: app.read(self.number()) == "9 pt")

    def test_escape_closes_the_panel_over_the_pages(self):
        app = self.app
        app.resize(660, 600)
        wait("the window", lambda: app.width() == 660)
        opacity = app.text("app.editor.property.opacity")
        wait("the panel away", lambda: not app.is_shown("spin button", opacity))
        for name, role_, inside in (
            (app.text("app.editor.panel"), "spin button", opacity),
            (app.text("app.editor.pages"), "list", app.text("app.editor.pages")),
        ):
            with self.subTest(name):
                app.press(app.find("toggle button", name))
                app.find(role_, inside)
                app.key("Escape")
                wait("it is away", lambda: not app.is_shown(role_, inside))
                app.wait_for_keyboard(app.added()[0])

    def number(self, name="width"):
        return self.app.field(f"app.editor.property.{name}")

    def test_what_is_not_a_number_changes_nothing(self):
        app = self.app
        app.set_number("app.editor.property.width", "8")
        self.assertEqual(app.read(self.number()), "8 pt")
        for typed in ("Delete", "x", "minus"):
            for leave in ("Return", "a click"):
                with self.subTest(typed=typed, leave=leave):
                    app.click_at(100, 160)
                    wait("selected", lambda: len(app.chosen()) == 1)
                    field = self.number()
                    app.click_on(field)
                    app.wait_for_keyboard(field)
                    app.key("ctrl+a", typed)
                    if leave == "Return":
                        app.key(leave)
                    else:
                        app.click_at(400, 450)
                    app.click_at(100, 160)
                    wait("selected", lambda: len(app.chosen()) == 1)
                    wait("8 pt again", lambda: app.read(self.number()) == "8 pt")
                    self.assertAlmostEqual(self.width(), 8 * 1.133, delta=2)

    def test_the_keys_of_a_number(self):
        app = self.app
        field = self.number()
        app.click_on(field)
        app.wait_for_keyboard(field)
        steps = ("Up", "2 pt"), ("Up", "2.5 pt"), ("Down", "2 pt"), ("Page_Up", "7 pt"), ("Page_Down", "2 pt")
        for key, value in steps:
            app.key(key)
            wait(f"{value} after {key}", lambda: app.read(field) == value)
        self.assertTrue(app.is_in(field))

    def page_field(self):
        name = self.app.text("app.editor.page-of", 1, 12)
        self.app.press(self.app.find("button", name))
        return self.app.find("text", name)

    def test_the_small_pictures_are_one_stop(self):
        """On the page in sight. Going in changes nothing: the arrows go from one to the next."""
        app = self.app
        app.type(self.page_field(), "7")
        app.key("Return")
        app.find("button", app.text("app.editor.page-of", 7, 12))
        pages = app.find("list", app.text("app.editor.pages"))
        app.key("ctrl+shift+Tab")
        wait("the small pictures", lambda: app.is_in(pages))
        self.assertEqual(app.focused().name, app.text("app.editor.page-of", 7, 12))
        self.assertTrue(app.is_shown("button", app.text("app.editor.page-of", 7, 12)))
        app.key("Down")
        app.find("button", app.text("app.editor.page-of", 8, 12))
        app.key("shift+Tab")
        wait("out in one step", lambda: not app.is_in(pages))
        app.key("Tab")
        wait("in again", lambda: app.is_in(pages))
        app.key("Tab")
        wait("out on the other side", lambda: not app.is_in(pages))

    def test_after_a_menu_is_sent_away(self):
        app = self.app
        zoom = next(n for n in app.all("button") if n.name.endswith("%"))
        shapes = app.find("button", app.text("app.editor.tool.shapes"))
        for button in (app.find("button", app.text("app.menu.main")), zoom, shapes):
            with self.subTest(button.name):
                app.press(button.getChildAtIndex(0))

                def is_open():
                    focus = app.focused()
                    return focus is not None and role(focus) in ("menu item", "toggle button")

                wait("the menu", is_open)
                app.key("Escape")
                app.wait_for_keyboard(app.added()[0])
        self.assertKeysAreForThePages("a menu sent away")

    def test_pasting_after_a_menu(self):
        """From the menu it goes where the menu was opened. From the keyboard it does not, also when a menu
        was opened there and sent away."""
        app = self.app
        app.key("ctrl+c")
        far = (420, 560)
        app.click_at(*far, button=3)
        app.find("menu item", app.text("app.menu.paste"))
        app.key("Escape")
        wait("no menu", lambda: not app.is_shown("menu item", app.text("app.menu.paste")))
        app.key("ctrl+v")
        wait("a copy", lambda: len(app.added()) == 2)

        def is_around(which):
            # The pages can scroll to show it all.
            x, y = app.on_screen(1, *far)
            left, top, width, height = self.place(which)
            return left < x < left + width and top < y < top + height

        self.assertFalse(is_around(0) or is_around(1))
        app.click_at(*far, button=3)
        app.press(app.find("menu item", app.text("app.menu.paste")))
        wait("another copy", lambda: len(app.added()) == 3)
        wait("it is there", lambda: any(is_around(which) for which in range(3)))

    def test_places_follow_the_pages(self):
        app = self.app
        before, page = self.place(), app.bounds(app.sheet(1))
        pointer("mousemove", *app.on_screen(1, 300, 400), "click", "--repeat", 3, 5)
        wait("the pages scrolled", lambda: app.bounds(app.sheet(1))[1] < page[1] - 100)
        # The wheel may still be turning.
        wait("the wheel done", lambda: app.bounds(app.sheet(1))[1] == page[1] - 180)
        now = self.place()
        self.assertEqual((now[0], now[1]), (before[0], before[1] - 180))


if __name__ == "__main__":
    unittest.main()
