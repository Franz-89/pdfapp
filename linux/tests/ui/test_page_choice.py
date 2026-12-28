"""Choosing the pages of a document in the grid, for the tools that take a range."""

import unittest

import pyatspi

from uitest import Case, drag, has_state, pointer, read, wait, walk


class Choice(Case):
    def choose(self, tool, pages=8, **looks):
        app = self.open(self.make("named", "a.pdf", pages), **looks)
        app.settle("a.pdf")
        app.choose(tool)
        app.page(1)
        return app

    def range_is(self, app, key, typed):
        field = app.field(key)
        wait(f"the range {typed!r}", lambda: app.read(field) == typed)

    def results(self, app, tool):
        app.start(tool)
        app.result()
        self.assertQuiet(app)
        new = [name for name in self.files() if name != "a.pdf"]
        return {name: [p.removesuffix(" 0") for p in read(self.folder / name)] for name in new}

    # --------------------------------------------------------------------------- extract

    def test_the_range_and_the_pages_are_the_same_thing(self):
        app = self.choose("extract")
        app.click_page(2)
        self.range_is(app, "option.extract.pages", "2")
        app.click_page(4, "shift")
        self.range_is(app, "option.extract.pages", "2-4")
        app.click_page(7, "ctrl")
        self.range_is(app, "option.extract.pages", "2-4, 7")
        app.click_page(3, "ctrl")
        self.range_is(app, "option.extract.pages", "2, 4, 7")
        # And the other way round. Something wrong chooses nothing.
        app.type(app.field("option.extract.pages"), "5-")
        app.select_settles(5, 6, 7, 8)
        app.type(app.field("option.extract.pages"), "5-3")
        app.select_settles()
        app.type(app.field("option.extract.pages"), "8, 1-2")
        app.select_settles(1, 2, 8)
        # The order that was typed stays as long as the pages are not chosen again.
        self.assertEqual(self.results(app, "extract"), {"a-extracted.pdf": ["a8", "a1", "a2"]})

    def test_choosing_with_the_keyboard(self):
        app = self.choose("extract")
        app.to_the_pages()
        app.key("Home")
        self.range_is(app, "option.extract.pages", "1")
        app.key("ctrl+Right", "ctrl+Right", "ctrl+space")
        self.range_is(app, "option.extract.pages", "1, 3")
        app.key("shift+Down")
        self.range_is(app, "option.extract.pages", "3-7")
        self.assertEqual(
            self.results(app, "extract"), {"a-extracted.pdf": ["a3", "a4", "a5", "a6", "a7"]}
        )

    def test_sweeping_over_the_pages_chooses_them(self):
        app = self.choose("extract")
        x, y, _, _ = app.place(app.page(2))
        end_x, end_y, _, _ = app.place(app.page(7))
        # From inside a page: here there is nothing to drag.
        drag((x, y), (end_x, end_y))
        pointer("mouseup", 1)
        self.range_is(app, "option.extract.pages", "2-3, 6-7")
        self.assertQuiet(app)

    def test_a_click_too_many_is_taken_back_and_the_file_stays(self):
        app = self.choose("extract")
        app.type(app.field("option.extract.pages"), "5, 1-2")
        app.select_settles(1, 2, 5)
        app.click_page(3)
        self.range_is(app, "option.extract.pages", "3")
        app.key("ctrl+z")
        self.range_is(app, "option.extract.pages", "5, 1-2")
        app.select_settles(1, 2, 5)
        app.key("ctrl+z")
        wait("nothing more to undo", lambda: not app.can_press("app.menu.undo"))
        app.select_settles()
        app.key("ctrl+z", "ctrl+shift+z", "ctrl+shift+z")
        self.range_is(app, "option.extract.pages", "3")
        self.assertEqual(len(app.pages()), 8)
        self.assertQuiet(app)

    # ---------------------------------------------------------------------------- rotate

    def test_only_the_chosen_pages_turn(self):
        app = self.choose("rotate", pages=3)
        turned = lambda: ["90°" in name for name in app.pages()]
        # Without a choice, all of them.
        wait("all turned", lambda: turned() == [True] * 3)
        app.click_page(2)
        self.range_is(app, "option.rotate.pages", "2")
        wait("one turned", lambda: turned() == [False, True, False])
        self.assertEqual(self.results(app, "rotate"), {"a-rotated.pdf": ["a1", "a2 90", "a3"]})

    # ----------------------------------------------------------------------------- split

    def cut(self, app, place, key="app.pages.cut"):
        """The button before a page."""
        page = app.page(place)
        name = app.text(key)

        def probe():
            found = [n for n in walk(page) if n.name == name]
            return next((n for n in found if has_state(n, pyatspi.STATE_SENSITIVE)), None)

        return wait(f"the cut before {place}", probe)

    def test_cutting_with_the_buttons(self):
        app = self.choose("split")
        app.press(self.cut(app, 4))
        self.range_is(app, "option.split.ranges", "1-3, 4-8")
        part = lambda place: app.text("app.pages.part", place)
        page = lambda place: app.text("app.pages.label", place)
        expected = [f"{page(n)}, {part(1 if n < 4 else 2)}" for n in range(1, 9)]
        app.settle_pages(*expected)
        app.press(self.cut(app, 7))
        self.range_is(app, "option.split.ranges", "1-3, 4-6, 7-8")
        app.press(self.cut(app, 4, "app.pages.join"))
        self.range_is(app, "option.split.ranges", "1-6, 7-8")
        results = self.results(app, "split")
        self.assertEqual([len(pages) for pages in results.values()], [6, 2])

    def test_a_stray_click_does_not_touch_the_parts(self):
        app = self.choose("split")
        app.type(app.field("option.split.ranges"), "1-2, 3-5")
        app.select_settles(1, 2, 3, 4, 5)
        app.click_page(7)
        wait("the keyboard on the page", lambda: app.page_with_keyboard() == 7)
        app.key("Left")
        wait("the keyboard on the one before", lambda: app.page_with_keyboard() == 6)
        x, y, _, _ = app.place(app.page(8))
        pointer("mousemove", x + 170, y, "click", 1)
        self.range_is(app, "option.split.ranges", "1-2, 3-5")
        # The space adds the page and takes it away, and so does a click with Ctrl.
        app.key("space")
        self.range_is(app, "option.split.ranges", "1-2, 3-6")
        app.key("space")
        self.range_is(app, "option.split.ranges", "1-2, 3-5")
        app.click_page(8, "ctrl")
        self.range_is(app, "option.split.ranges", "1-2, 3-5, 8")
        app.click_page(6, "shift")
        self.range_is(app, "option.split.ranges", "6-8")
        app.key("ctrl+z", "ctrl+z")
        self.range_is(app, "option.split.ranges", "1-2, 3-5")
        self.assertQuiet(app)

    def test_cutting_with_the_keyboard(self):
        app = self.choose("split")
        app.to_the_pages()
        app.key("Home", "ctrl+Right", "ctrl+Right")
        app.key("ctrl+a")
        app.key("ctrl+x")
        self.assertIn(app.page_with_keyboard(), range(2, 9))
        place = app.page_with_keyboard()
        self.range_is(app, "option.split.ranges", f"1-{place - 1}, {place}-8")
        self.assertEqual(app.page_with_keyboard(), place, "the keyboard stays there")
        app.key("ctrl+x")
        self.range_is(app, "option.split.ranges", "1-8")
        # One file of the pages chosen, and others of the rest.
        app.key("Home", "Right", "shift+Right", "ctrl+k")
        self.range_is(app, "option.split.ranges", "1, 2-3, 4-8")
        self.assertEqual(
            sorted(self.results(app, "split").values()),
            [["a1"], ["a2", "a3"], ["a4", "a5", "a6", "a7", "a8"]],
        )

    def test_cutting_from_the_menu_of_a_page(self):
        app = self.choose("split")
        app.to_the_pages()
        app.key("ctrl+Home", "ctrl+Right", "ctrl+Right", "ctrl+Right", "shift+F10")
        app.press(app.find("menu item", app.text("app.pages.cut-key")))
        self.range_is(app, "option.split.ranges", "1-3, 4-8")
        wait("the keyboard on the page", lambda: app.page_with_keyboard() == 4)
        x, y, _, _ = app.place(app.page(6))
        pointer("mousemove", x, y, "click", 3)
        app.press(app.find("menu item", app.text("app.pages.cut-key")))
        self.range_is(app, "option.split.ranges", "1-3, 4-5, 6-8")
        self.assertQuiet(app)

    def test_every_so_many_pages(self):
        app = self.choose("split", pages=5)
        # The second way of splitting.
        app.key("Down", "space")
        app.type(app.field("option.split.every"), "2")
        part = lambda place: app.text("app.pages.part", place)
        in_part = lambda: [part(1 + n // 2) in name for n, name in enumerate(app.pages())]
        wait("the parts", lambda: all(in_part()))
        # There is nothing to choose page by page.
        app.click_page(2)
        app.select_settles(1, 2, 3, 4, 5)
        self.assertFalse(app.can_press("app.pages.join"))
        results = self.results(app, "split")
        self.assertEqual(sorted(results.values()), [["a1", "a2"], ["a3", "a4"], ["a5"]])

    def test_pages_left_out(self):
        app = self.choose("split")
        app.type(app.field("option.split.ranges"), "1-2, 5-6")
        out = app.text("app.pages.left-out")
        wait("four left out", lambda: sum(out in name for name in app.pages()) == 4)
        self.assertQuiet(app)

    def test_removing_the_only_file(self):
        app = self.choose("extract")
        app.click("app.pages.remove-file")
        app.find("label", app.text("app.empty.pdf"))
        app.click("app.menu.undo")
        app.page(1)
        self.assertQuiet(app)


if __name__ == "__main__":
    unittest.main()
