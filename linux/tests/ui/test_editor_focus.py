"""Where the keys go, and where things are, after something else was used."""

import subprocess
import unittest

from uitest import PAPERS, Case, pointer, wait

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

    def test_after_a_small_picture(self):
        pages = self.app.find("list", self.app.text("app.editor.pages"))
        name = self.app.text("app.editor.page-of", 1, 12)
        self.app.point_and_click(next(n for n in pages if n.name == name))
        self.assertKeysAreForThePages("a small picture")

    def test_after_the_controls_of_the_panel(self):
        app = self.app
        # The button for a step more is the right end of the field.
        width = app.find("spin button", app.text("app.editor.property.width"))
        left, top, across, down = app.bounds(width)
        # With the padding of the panel and of the row, which GTK leaves out.
        pointer("mousemove", left + across - 16 + 20, top + down // 2 + 8, "click", 1)
        self.assertKeysAreForThePages("a step more")
        fill = app.find("grouping", app.text("app.editor.property.fill"))
        blue = app.text("app.editor.color.blue")
        app.point_and_click(next(n for n in fill if n is not None and n.name == blue))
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
