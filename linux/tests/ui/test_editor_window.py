"""The editor and what is around it: saving, leaving, a narrow window, and what can go wrong."""

import subprocess
import unittest

import pyatspi

from uitest import Case, has_state, read, wait

RECTANGLE = ((100, 120), (260, 200))


class Around(Case):
    def edit(self, file, size=(1200, 800), **looks):
        app = self.open(file, **looks)
        app.settle()
        app.resize(*size)
        app.edit()
        return app

    def with_shape(self, kind="lease", **looks):
        app = self.edit(self.make(kind, "contract.pdf", 3), **looks)
        app.draw("rectangle", *RECTANGLE)
        return app

    def asked(self, app):
        """The question before losing what was added."""
        return app.find("label", app.text("app.editor.unsaved.title", "contract.pdf"))

    def is_asking(self, app):
        return app.is_shown("label", app.text("app.editor.unsaved.title", "contract.pdf"))

    def assertAllInTheWindow(self, app):
        """The bar with the zoom is the last thing of the window: something above it can push it out."""
        shell = subprocess.run(
            ["xdotool", "getwindowgeometry", "--shell", app._window_id()], capture_output=True, text=True
        ).stdout
        height = int(dict(line.split("=") for line in shell.splitlines())["HEIGHT"])
        zoom = app.button("app.editor.command.zoom-out")

        def is_inside():
            _, top, _, tall = app.bounds(zoom)
            return top + tall <= height

        try:
            wait("the zoom in the window", is_inside, 3.0)
        except AssertionError as error:
            raise AssertionError(f"{error}: it is at {app.bounds(zoom)} of {height}") from None

    def test_nothing_is_pushed_out(self):
        """By the results, and by the words about a document that has changed."""
        app = None
        for size in ((1200, 800), (660, 560)):
            for text_scale in (1, 1.5):
                with self.subTest(size=size, text=text_scale):
                    # A second start would only wake up the first.
                    if app is not None:
                        app.stop()
                    app = self.with_shape(text_scale=text_scale, lang="it")
                    app.resize(*size)
                    self.assertAllInTheWindow(app)
                    app.click("app.editor.unsaved.save")
                    app.find("button", app.text("app.action.continue"))
                    self.assertAllInTheWindow(app)
                    app.press(app.find("button", app.text("app.menu.back")))
                    again = app.text("app.action.continue")
                    wait("no results", lambda: not app.is_shown("button", again))
                    self.make("report", "contract.pdf", 4)
                    app.leave_and_come_back()
                    app.find("label", app.text("app.editor.outdated"))
                    self.assertAllInTheWindow(app)

    def test_saving_twice(self):
        original = self.make("lease", "contract.pdf", 3)
        before = original.read_bytes()
        app = self.edit(original)
        app.draw("rectangle", *RECTANGLE)
        app.key("ctrl+s")
        first = self.folder / "contract-edited.pdf"
        wait("the new file", first.exists)
        app.find("button", app.text("app.action.continue"))
        self.assertEqual(read(first), ["1 0", "2 0", "3 0"])
        wait("nothing left to save", lambda: not app.window.name.startswith("•"))
        # It goes on from beside the results.
        app.draw("ellipse", (320, 120), (480, 200))
        wait("something to save", lambda: app.window.name.startswith("•"))
        app.click("app.editor.unsaved.save")
        wait("another file", lambda: len(self.files()) == 3)
        app.find("button", app.text("app.action.continue"))
        self.assertEqual(original.read_bytes(), before)
        self.assertEqual(len(app.added()), 2)
        self.assertQuiet(app)

    def test_closing_asks_before_losing(self):
        app = self.with_shape()
        app.press(app.close_button())
        self.asked(app)
        app.key("Escape")
        wait("the question gone", lambda: not self.is_asking(app))
        self.assertEqual(len(app.added()), 1)
        app.key("ctrl+q")
        self.asked(app)
        app.click("app.editor.unsaved.discard")
        self.assertEqual(app.process.wait(timeout=20), 0)
        self.assertEqual(self.files(), ["contract.pdf"])
        self.assertQuiet(app)

    def test_closing_can_save_first(self):
        app = self.with_shape()
        app.key("ctrl+q")
        self.asked(app)
        # It is the usual answer.
        app.key("Return")
        self.assertEqual(app.process.wait(timeout=30), 0)
        self.assertEqual(self.files(), ["contract-edited.pdf", "contract.pdf"])
        self.assertQuiet(app)

    def test_closing_with_nothing_added_asks_nothing(self):
        app = self.edit(self.make("lease", "contract.pdf", 3))
        self.assertEqual(app.close(), 0)

    def test_back_at_the_tools_and_in_again(self):
        app = self.with_shape()
        app.click("app.menu.back")
        app.find("list item", app.text("tool.merge.name"))
        self.assertFalse(self.is_asking(app))
        app.edit()
        wait("the shape still there", lambda: len(app.added()) == 1)
        self.assertQuiet(app)

    def test_a_narrow_window(self):
        app = self.with_shape()
        opacity = app.text("app.editor.property.opacity")
        pages = app.text("app.editor.pages")
        self.assertTrue(app.is_shown("list", pages))
        app.resize(840, 700)
        wait("the panel away", lambda: not app.is_shown("spin button", opacity))
        # While the panel goes away nothing is said to be shown.
        app.find("list", pages)
        app.resize(660, 600)
        wait("the small pictures away", lambda: not app.is_shown("list", pages))
        # Each comes back over the pages with its button.
        app.press(app.find("toggle button", app.text("app.editor.panel")))
        app.find("spin button", opacity)
        app.press(app.find("toggle button", app.text("app.editor.panel")))
        wait("the panel away again", lambda: not app.is_shown("spin button", opacity))
        app.press(app.find("toggle button", pages))
        app.find("list", pages)
        app.press(app.find("toggle button", pages))
        app.resize(1200, 800)
        app.find("spin button", opacity)
        app.find("list", pages)
        # At the tools the panel is always there, also in a small window.
        app.resize(660, 600)
        wait("the panel away", lambda: not app.is_shown("spin button", opacity))
        app.click("app.menu.back")
        app.find("list item", app.text("tool.merge.name"))
        self.assertQuiet(app)

    def test_a_button_pressed_while_the_window_grows(self):
        """What it hides would have nothing to bring it back."""
        app = self.with_shape()
        for name, what in (
            (app.text("app.editor.pages"), ("list", app.text("app.editor.pages"))),
            (app.text("app.editor.panel"), ("spin button", app.text("app.editor.property.opacity"))),
        ):
            app.resize(660, 600)
            toggle = app.find("toggle button", name)
            wait("it is away", lambda: not app.is_shown(*what))
            app.press(toggle)
            app.find(*what)
            # GTK clicks a moment after, when the window is large.
            app.press(toggle)
            app.resize(1200, 800)
            wait("the button away", lambda: not app.is_shown("toggle button", name))
            app.find(*what)
            app.screenshot()
            self.assertTrue(app.is_shown(*what), name)
        self.assertQuiet(app)

    def test_the_keyboard_and_a_panel_over_the_pages(self):
        app = self.with_shape()
        app.resize(660, 600)
        toggle = app.find("toggle button", app.text("app.editor.panel"))
        canvas = app.find("grouping", "contract.pdf")
        for key in ("Return", "Escape"):
            app.press(toggle)
            opacity = app.find("spin button", app.text("app.editor.property.opacity"))
            app.reach(opacity, steps=60)
            app.key("ctrl+a", "5", "0", key)
            wait(f"the panel away after {key}", lambda: not app.is_shown("spin button", opacity.name))
            wait("the keyboard on the pages", lambda: app.is_in(canvas))
        self.assertTrue(app.is_shown("tool bar", app.text("app.tools")), "it has not left the editor")
        # A button that goes away leaves it in the panel, which has all of the window that can have it.
        app.press(toggle)
        delete = app.button("app.menu.remove")
        app.reach(delete, steps=60)
        app.key("Return")
        wait("nothing", lambda: app.added() == [])
        wait("somebody has the keyboard", lambda: app.focused() is not None)
        self.assertQuiet(app)

    def test_large_text_in_a_window_with_room(self):
        app = self.with_shape(text_scale=1.5)
        self.assertTrue(app.is_shown("spin button", app.text("app.editor.property.opacity")))
        app.resize(1000, 700)
        opacity = app.text("app.editor.property.opacity")
        wait("the panel away", lambda: not app.is_shown("spin button", opacity))
        self.assertQuiet(app)

    def test_the_page_has_most_of_the_room(self):
        """The small pictures do not grow with the text, and go away where the page would have less than half."""
        app = None
        for scale in (1, 1.5, 2):
            if app is not None:
                app.stop()
            app = self.with_shape(text_scale=scale)
            pages = app.text("app.editor.pages")
            for width in (1300, 1000, 760):
                with self.subTest(text=scale, width=width):
                    app.resize(width, 700)
                    wait("the window", lambda: app.width() == width)
                    app.wait_until_still(0, 0, width, 700)
                    pane = next(n for n in app.all("scroll pane") if app.has_pages(n))
                    page, small = app.bounds(pane)[2], 0
                    if app.is_shown("list", pages):
                        small = app.bounds(app.find("list", pages))[2]
                    print(f"text {scale} window {width}: small pictures {small}, page {page}")
                    self.assertLess(small, 200)
                    self.assertGreaterEqual(page, small)
                    self.assertGreaterEqual(page, 300)

    def test_searching_from_a_narrow_window(self):
        app = self.with_shape()
        app.resize(660, 600)
        opacity = app.text("app.editor.property.opacity")
        wait("the panel away", lambda: not app.is_shown("spin button", opacity))
        app.key("ctrl+f")
        search = app.find("entry", app.text("app.search"))
        wait("the search", lambda: app.is_in(search))
        self.assertQuiet(app)

    def test_a_page_chosen_in_a_narrow_window(self):
        app = self.with_shape()
        app.resize(660, 600)
        pages = app.text("app.editor.pages")
        wait("the small pictures away", lambda: not app.is_shown("list", pages))
        app.press(app.find("toggle button", pages))
        listed = app.find("list", pages)
        # They slide in.
        app.wait_until_still(0, 0, 660, 600)
        second = app.text("app.editor.page-of", 2, 3)
        app.point_and_click(next(n for n in listed if n is not None and n.name == second))
        app.find("button", second)
        wait("they go away", lambda: not app.is_shown("list", pages))
        wait("the keyboard on the pages", lambda: app.is_in(app.find("grouping", "contract.pdf")))
        self.assertQuiet(app)

    def test_the_document_changes_on_the_disk(self):
        app = self.with_shape()
        self.make("report", "contract.pdf", 4)
        app.leave_and_come_back()
        app.find("label", app.text("app.editor.outdated"))
        self.assertFalse(app.can_press("app.editor.unsaved.save"))
        app.click("app.editor.outdated.accept")
        wait("the new pages", lambda: app.is_shown("label", app.text("app.pages.many", 4)))
        wait("ready to save", lambda: app.can_press("app.editor.unsaved.save"))
        self.assertEqual(len(app.added()), 1)
        self.assertQuiet(app)

    def test_a_page_that_cannot_be_drawn(self):
        self.give_up_pages_soon()
        app = self.edit(self.make("torn", "contract.pdf", 3))
        app.press(app.find("button", app.text("app.editor.page-of", 1, 3)))
        app.type(app.find("text", app.text("app.editor.page-of", 1, 3)), "2")
        app.key("Return")
        app.find("label", app.text("app.editor.failed-page"))
        app.draw("rectangle", (100, 60), (260, 120), page=2)
        app.click("app.action.retry")
        app.find("label", app.text("app.editor.failed-page"))
        # The words on the page are made again, and something can go away while it is looked at.
        wait("what was added", lambda: len(app.added()) == 1)
        self.assertQuiet(app)

    def test_the_menu_of_the_window(self):
        app = self.with_shape()
        menu = app.find("button", app.text("app.menu.main"))
        app.press(menu.getChildAtIndex(0))
        app.press(app.find("menu item", app.text("app.editor.menu.view")))
        app.press(app.find("menu item", app.text("app.editor.command.actual-size")))
        app.find("button", "100%")
        self.assertQuiet(app)

    def test_the_small_pictures(self):
        app = self.edit(self.make("lease", "contract.pdf", 12))
        pages = app.find("list", app.text("app.editor.pages"))
        third = next(n for n in pages if n.name == app.text("app.editor.page-of", 3, 12))
        app.click_on(third)
        app.find("button", app.text("app.editor.page-of", 3, 12))
        wait("it is selected", lambda: has_state(third, pyatspi.STATE_SELECTED))
        self.assertQuiet(app)


if __name__ == "__main__":
    unittest.main()
