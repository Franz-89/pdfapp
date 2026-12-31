"""The pages of a document being put together: the result is read page by page."""

import time
import unittest

from uitest import Case, OtherProgram, drag, picture, pointer, read, wait


def was(app, *places):
    """What is said of the pages when the one here was at another place."""
    names = []
    for place, before in enumerate(places, 1):
        name = app.text("app.pages.label", place)
        names.append(name if place == before else f"{name}, {app.text('app.pages.was', before)}")
    return names


class Pages(Case):
    def organize(self, *files, **looks):
        app = self.open(*files, **looks)
        app.settle(*(file.name for file in files))
        app.choose("organize")
        return app

    def result(self, app, name):
        app.start("organize")
        app.result()
        self.assertQuiet(app)
        return [line.removesuffix(" 0") for line in read(self.folder / name)]

    def test_the_keyboard_is_enough(self):
        app = self.organize(self.make("named", "a.pdf", 9))
        app.settle_pages(*was(app, *range(1, 10)))
        self.assertFalse(app.can_press("tool.organize.name"))
        app.to_the_pages()
        self.assertEqual(app.selected_pages(), [], "arriving selects nothing")
        # The first two, after the third.
        app.key("Home", "shift+Right")
        app.select_settles(1, 2)
        app.key("alt+Right")
        app.settle_pages(*was(app, 3, 1, 2, 4, 5, 6, 7, 8, 9))
        app.select_settles(2, 3)
        # A row below, and the keyboard is still on one of them.
        app.key("alt+Down")
        app.settle_pages(*was(app, 3, 4, 5, 6, 7, 1, 2, 8, 9))
        app.select_settles(6, 7)
        self.assertIn(app.page_with_keyboard(), (6, 7))
        app.key("ctrl+r")
        wait("two turned", lambda: sum("90°" in name for name in app.pages()) == 2)
        app.key("End")
        app.select_settles(9)
        app.key("Delete")
        wait("eight pages", lambda: len(app.pages()) == 8)
        # Going on deleting needs no new selection.
        app.select_settles(8)
        self.assertEqual(app.page_with_keyboard(), 8)
        app.key("Delete")
        wait("seven pages", lambda: len(app.pages()) == 7)
        app.key("ctrl+d")
        wait("eight pages again", lambda: len(app.pages()) == 8)
        app.select_settles(8)
        app.key("ctrl+l")
        self.assertEqual(
            self.result(app, "a-organized.pdf"),
            ["a3", "a4", "a5", "a6", "a7", "a1 90", "a2 90", "a2"],
        )

    def test_space_adds_and_takes_away(self):
        app = self.organize(self.make("named", "a.pdf", 5))
        app.to_the_pages()
        app.key("Home", "ctrl+Right", "ctrl+Right", "ctrl+space")
        app.select_settles(1, 3)
        app.key("ctrl+space")
        app.select_settles(1)
        app.key("ctrl+a")
        app.select_settles(1, 2, 3, 4, 5)
        self.assertTrue(app.is_shown("label", app.text("app.pages.chosen.many", 5, 5)))
        self.assertQuiet(app)

    def test_the_first_keys_after_choosing_the_tool(self):
        app = self.organize(self.make("named", "a.pdf", 4))
        app.page(4)
        # Without going to the pages.
        app.key("ctrl+a")
        app.select_settles(1, 2, 3, 4)
        app.to_the_pages()
        app.key("End", "ctrl+a", "Delete")
        app.find("label", app.text("app.pages.none"))
        app.key("ctrl+z")
        app.settle_pages(*was(app, 1, 2, 3, 4))
        wait("the keyboard on a page", lambda: app.page_with_keyboard() is not None)
        app.key("End", "alt+Left")
        app.settle_pages(*was(app, 1, 2, 4, 3))
        self.assertQuiet(app)

    def test_the_same_keys_after_a_button_of_the_panel(self):
        app = self.organize(self.make("named", "a.pdf", 9))
        app.click_page(2)
        x, y, _, _ = app.place(app.button("app.pages.rotate-right"))
        pointer("mousemove", x, y, "click", 1)
        wait("it is turned", lambda: "90°" in app.pages()[1])
        self.assertEqual(app.page_with_keyboard(), 2)
        # Also when the keyboard is really there.
        app.reach(app.button("app.pages.rotate-right"))
        app.key("alt+Left")
        app.select_settles(1)
        app.key("alt+Down")
        app.select_settles(5)
        app.key("alt+Right")
        app.select_settles(6)
        self.assertTrue(app.is_shown("heading", app.text("tool.organize.name")))
        self.assertQuiet(app)

    def test_a_screen_at_a_time_and_shift_after_a_move(self):
        app = self.organize(self.make("named", "a.pdf", 40))
        app.to_the_pages()
        app.key("Home", "alt+Next")
        wait("some rows below", lambda: app.selected_pages() and app.selected_pages()[0] > 5)
        [place] = app.selected_pages()
        self.assertEqual(place % 4, 1, "whole rows")
        app.key("alt+Prior")
        app.select_settles(1)
        app.key("alt+Right", "alt+Right")
        app.select_settles(3)
        # It starts from where the page is now.
        app.key("shift+Right")
        app.select_settles(3, 4)
        self.assertQuiet(app)

    def test_going_back_finds_the_pages_as_they_were(self):
        app = self.organize(self.make("named", "a.pdf", 60))
        app.to_the_pages()
        app.key("End", "shift+Left", "ctrl+r")
        wait("two turned", lambda: sum("90°" in name for name in app.pages()) == 2)
        app.key("ctrl+Home")
        for _ in range(7):
            app.key("ctrl+Down")
        wait("the middle in sight", lambda: app.page_with_keyboard() == 29)
        x, y, _, _ = app.place(app.page(29))
        app.start("organize")
        app.result()
        app.key("alt+Left")
        wait("the pages", lambda: 29 in app.page_cells())
        wait("the same place", lambda: app.place(app.page(29))[:2] == (x, y))
        self.assertTrue(app.is_shown("label", app.text("app.pages.chosen.many", 2, 60)))
        self.assertQuiet(app)

    def test_the_view_does_not_jump_after_a_larger_window(self):
        app = self.organize(self.make("named", "a.pdf", 80))
        app.click_page(1)
        app.key("ctrl+r", "ctrl+End")
        wait("the end", lambda: 80 in app.page_cells() and app.is_in_sight(80))
        app.start("organize")
        app.result()
        # There is less to scroll than before.
        app.resize(1700, 1400)
        app.key("alt+Left")
        wait("the end again", lambda: 80 in app.page_cells() and app.is_in_sight(80))
        app.to_the_pages()
        app.key("ctrl+Home")
        wait("the first page", lambda: app.page_with_keyboard() == 1)
        app.click_page(2)
        for _ in range(3):
            app.key("ctrl+plus")
        app.screenshot("larger-window")
        self.assertTrue(app.is_in_sight(2))
        x, y, _, _ = app.place(app.page(2))
        self.assertGreater(y, 0)
        self.assertQuiet(app)

    def test_the_keyboard_leaves_a_button_that_can_do_nothing_more(self):
        app = self.organize(self.make("named", "a.pdf", 2))
        app.click_page(1)
        app.key("ctrl+r")
        app.reach(app.button("app.pages.reset"))
        app.key("Return")
        app.settle_pages(*was(app, 1, 2))
        wait("the keyboard on a page", lambda: app.page_with_keyboard() == 1)
        app.reach(app.button("app.pages.delete"))
        app.key("Return")
        app.settle_pages(*was(app, 2))
        app.key("Return")
        nothing = app.find("grouping", app.text("app.pages.none"))
        app.wait_for_keyboard(nothing)
        app.key("ctrl+z")
        wait("the keyboard on the page", lambda: app.page_with_keyboard() == 1)
        self.assertQuiet(app)

    def test_each_place_shows_its_own_page(self):
        app = self.organize(self.make("colors", "a.pdf", 36))
        app.to_the_pages()
        app.key("Home", "shift+Down", "shift+Down", "alt+End", "ctrl+Home")
        pointer("mousemove", 2, 2)
        order = [*range(10, 37), *range(1, 10)]

        def differences():
            wrong = {}
            for place, node in app.page_cells().items():
                if not app.is_in_sight(place) or app.place(node)[1] < 60:
                    continue
                page = order[place - 1]
                color = tuple(round(255 * (of % 6) / 5) for of in (page, page // 6))
                now = app.color(node)
                if any(abs(a - b) > 6 for a, b in zip(color, now)):
                    wrong[place] = (page, color, now)
            return wrong

        for keys in (["ctrl+Home"], ["ctrl+End"], ["ctrl+Home"]):
            app.key(*keys)
            place = 1 if keys == ["ctrl+Home"] else 36
            wait("the view", lambda: app.is_in_sight(place) and app.page_with_keyboard() == place)
            wait("each its own picture", lambda: not differences())
        self.assertQuiet(app)

    def test_undo_and_redo(self):
        app = self.organize(self.make("named", "a.pdf", 6))
        app.to_the_pages()
        app.key("Home", "shift+Right", "Delete")
        app.settle_pages(*was(app, 3, 4, 5, 6))
        app.select_settles(1)
        app.key("alt+End")
        app.settle_pages(*was(app, 4, 5, 6, 3))
        app.key("ctrl+z")
        app.settle_pages(*was(app, 3, 4, 5, 6))
        app.select_settles(1)
        app.key("ctrl+z")
        app.settle_pages(*was(app, 1, 2, 3, 4, 5, 6))
        app.select_settles(1, 2)
        app.key("ctrl+shift+z", "ctrl+shift+z")
        app.settle_pages(*was(app, 4, 5, 6, 3))
        app.click("app.pages.reset")
        app.settle_pages(*was(app, 1, 2, 3, 4, 5, 6))
        self.assertFalse(app.can_press("app.pages.reset"))
        # The keyboard is not lost with the button that has nothing more to do.
        app.key("ctrl+z")
        app.settle_pages(*was(app, 4, 5, 6, 3))
        self.assertEqual(self.result(app, "a-organized.pdf"), ["a4", "a5", "a6", "a3"])

    def test_without_pages_there_is_nothing_to_save(self):
        app = self.organize(self.make("named", "a.pdf", 3))
        app.to_the_pages()
        app.key("ctrl+a", "Delete")
        app.find("label", app.text("app.pages.none"))
        self.assertFalse(app.can_press("tool.organize.name"))
        app.key("ctrl+z")
        app.settle_pages(*was(app, 1, 2, 3))
        app.select_settles(1, 2, 3)
        self.assertQuiet(app)

    def test_pages_of_several_files(self):
        app = self.organize(self.make("named", "a.pdf", 2), self.make("named", "b.pdf", 2))
        wait("four pages", lambda: len(app.pages()) == 4)
        origin = app.text("app.pages.origin", 1, "b.pdf")
        self.assertIn(origin, app.pages()[2])
        app.click_page(3)
        app.click_page(4, "ctrl")
        app.select_settles(3, 4)
        app.key("alt+Up")
        wait("b before a", lambda: origin in app.pages()[0])
        self.assertEqual(self.result(app, "a-organized.pdf"), ["b1", "b2", "a1", "a2"])

    # ------------------------------------------------------------------------- the pointer

    def test_moving_with_the_pointer(self):
        app = self.organize(self.make("named", "a.pdf", 8))
        app.click_page(1)
        app.click_page(3, "shift")
        app.select_settles(1, 2, 3)
        x, y, _, _ = app.place(app.page(2))
        end_x, end_y, width, _ = app.place(app.page(6))
        drag((x, y - 20), (end_x + width // 2 - 8, end_y))
        app.screenshot("moving-pages")
        pointer("mouseup", 1)
        app.settle_pages(*was(app, 4, 5, 6, 1, 2, 3, 7, 8))
        app.select_settles(4, 5, 6)
        # One that is not selected goes alone.
        x, y, _, _ = app.place(app.page(8))
        end_x, end_y, width, _ = app.place(app.page(1))
        drag((x, y - 20), (end_x - width // 2 + 14, end_y))
        pointer("mouseup", 1)
        app.settle_pages(*was(app, 8, 4, 5, 6, 1, 2, 3, 7))
        app.select_settles(1)
        self.assertEqual(
            self.result(app, "a-organized.pdf"),
            ["a8", "a4", "a5", "a6", "a1", "a2", "a3", "a7"],
        )

    def test_a_page_just_clicked_can_be_dragged_at_once(self):
        app = self.organize(self.make("named", "a.pdf", 8))
        x, y, _, _ = app.place(app.page(2))
        end_x, end_y, _, _ = app.place(app.page(7))
        # The two presses are as near as those of a double click.
        app.click_page(2)
        drag((x, y - 20), (end_x - 40, end_y))
        pointer("mouseup", 1)
        app.settle_pages(*was(app, 1, 3, 4, 5, 6, 2, 7, 8))
        # Return on a page does nothing: it is the button of the panel that starts.
        app.key("Return")
        app.select_settles(6)
        self.assertTrue(app.can_press("tool.organize.name"))
        self.assertEqual(self.files(), ["a.pdf"])
        self.assertQuiet(app)

    def test_with_ctrl_the_pointer_copies(self):
        app = self.organize(self.make("named", "a.pdf", 3))
        x, y, _, _ = app.place(app.page(1))
        end_x, end_y, width, _ = app.place(app.page(3))
        pointer("keydown", "ctrl")
        drag((x, y - 20), (end_x + width // 2 - 8, end_y))
        pointer("mouseup", 1)
        pointer("keyup", "ctrl")
        app.settle_pages(*was(app, 1, 2, 3, 1))
        app.select_settles(4)
        self.assertQuiet(app)

    def test_escape_only_lets_go_of_what_is_dragged(self):
        app = self.organize(self.make("named", "a.pdf", 8))
        app.click_page(2)
        x, y, _, _ = app.place(app.page(2))
        end_x, end_y, _, _ = app.place(app.page(7))
        drag((x, y - 20), (end_x, end_y))
        app.key("Escape")
        pointer("mouseup", 1)
        app.settle_pages(*was(app, *range(1, 9)))
        self.assertTrue(app.is_shown("heading", app.text("tool.organize.name")))
        # The next one goes on as usual.
        drag((x, y - 20), (end_x - 40, end_y))
        pointer("mouseup", 1)
        app.settle_pages(*was(app, 1, 3, 4, 5, 6, 2, 7, 8))
        app.key("Escape")
        app.find("list", app.text("app.tools"))
        self.assertQuiet(app)

    def test_escape_before_a_drag_begins_does_not_leave_the_tool(self):
        app = self.organize(self.make("named", "a.pdf", 8))
        x, y, _, _ = app.place(app.page(2))
        end_x, end_y, _, _ = app.place(app.page(7))
        app.give_keyboard()
        # The button is down, and nothing has moved yet.
        pointer("mousemove", x, y - 20, "mousedown", 1, "key", "Escape")
        drag((x, y - 20), (end_x - 40, end_y))
        pointer("mouseup", 1)
        app.settle_pages(*was(app, *range(1, 9)))
        self.assertTrue(app.is_shown("heading", app.text("tool.organize.name")))
        self.assertFalse(app.can_press("app.pages.reset"))
        # Pressing again takes the page as usual.
        drag((x, y - 20), (end_x - 40, end_y))
        pointer("mouseup", 1)
        app.settle_pages(*was(app, 1, 3, 4, 5, 6, 2, 7, 8))
        self.assertQuiet(app)

    def test_pages_dragged_from_a_document_that_has_changed_stay(self):
        app = self.organize(self.make("named", "a.pdf", 10))
        x, y, _, _ = app.place(app.page(5))
        end_x, end_y, width, _ = app.place(app.page(1))
        end_x -= width // 2 - 14
        drag((x, y - 20), (end_x, end_y))
        # Another program writes the file meanwhile.
        self.make("named", "a.pdf", 6)
        with OtherProgram():
            pass
        app.give_keyboard()
        app.settle_pages(*was(app, *range(1, 7)))
        pointer("mousemove", end_x + 2, end_y, "mousemove", end_x + 4, end_y)
        app.screenshot("dragging-from-before", is_still=False)
        pointer("mouseup", 1)
        app.click_page(2)
        app.select_settles(2)
        app.settle_pages(*was(app, *range(1, 7)))
        self.assertFalse(app.can_press("app.pages.reset"))
        self.assertQuiet(app)

    def test_dragging_near_the_edge_scrolls(self):
        app = self.organize(self.make("named", "a.pdf", 80))
        x, y, _, _ = app.place(app.page(1))
        bar = app.find("slider", app.text("app.pages.zoom"))
        _, bottom, _, _ = app.place(bar)
        drag((x, y - 20), (x, bottom - 34))
        wait("the end of the document", lambda: 80 in app.page_cells() and app.is_in_sight(80))
        app.screenshot("scrolling-pages")
        end_x, end_y, width, _ = app.place(app.page(80))
        pointer("mousemove", end_x + width // 2, end_y)
        pointer("mousemove", end_x + width // 2 + 2, end_y)
        time.sleep(0.05)
        pointer("mouseup", 1)
        wait("the first page at the end", lambda: "was 1" in app.pages()[-1])
        app.select_settles(80)
        self.assertQuiet(app)

    def test_sweeping_selects(self):
        app = self.organize(self.make("named", "a.pdf", 8))
        x, y, width, height = app.place(app.page(1))
        end_x, end_y, _, _ = app.place(app.page(6))
        # From beside the first page.
        beside = x - width // 2 + 16, y - 30
        drag(beside, (end_x, end_y))
        pointer("mouseup", 1)
        app.select_settles(1, 2, 5, 6)
        # A click under the pages lets them go.
        end_x, end_y, _, height = app.place(app.page(8))
        pointer("mousemove", end_x, end_y + height // 2 + 60, "click", 1)
        app.select_settles()
        self.assertQuiet(app)

    # ----------------------------------------------------------------- files among the pages

    def test_dropping_files_among_the_pages(self):
        app = self.organize(self.make("named", "a.pdf", 4))
        x, y, width, _ = app.place(app.page(3))
        photo = picture(self.folder / "photo.png")
        with OtherProgram(self.make("named", "b.pdf", 1), photo) as other:
            other.hold_over(x - width // 2 + 14, y)
            app.screenshot("dropping-among-pages")
            pointer("mouseup", 1)
            wait("six pages", lambda: len(app.pages()) == 6)
        app.select_settles(3, 4)
        app.key("ctrl+z")
        app.settle_pages(*was(app, 1, 2, 3, 4))
        app.key("ctrl+shift+z")
        app.select_settles(3, 4)
        order = self.result(app, "a-organized.pdf")
        self.assertEqual(order, ["a1", "a2", "b1", "", "a3", "a4"])

    def test_a_menu_and_files_that_are_not_good(self):
        app = self.organize(self.make("named", "a.pdf", 3))
        app.to_the_pages()
        app.key("Home", "Right")
        app.key("shift+F10")
        item = app.find("menu item", app.text("app.pages.duplicate"))
        app.press(item)
        app.settle_pages(*was(app, 1, 2, 2, 3))
        # The keyboard is on the page of the menu, or on what the command has made.
        wait("the keyboard on the copy", lambda: app.page_with_keyboard() == 3)
        app.key("Left", "shift+F10")
        app.find("menu item", app.text("app.pages.duplicate"))
        app.key("Escape")
        wait("the keyboard on the page", lambda: app.page_with_keyboard() == 2)
        self.assertQuiet(app)

    def test_a_page_that_cannot_be_drawn_is_told(self):
        self.give_up_pages_soon()
        app = self.organize(self.make("torn", "a.pdf", 3))
        page = lambda place: app.text("app.pages.label", place)
        app.settle_pages(page(1), f"{page(2)}, {app.text('app.pages.no-preview')}", page(3))
        self.assertQuiet(app)

    def test_a_locked_file_shows_its_pages_once_open(self):
        app = self.organize(self.make("locked", "a.pdf", 3))
        app.settle("a.pdf")
        app.click("app.action.enter-password")
        app.answer("secret")
        app.settle_pages(*was(app, 1, 2, 3))
        # Another one among them asks too.
        with OtherProgram(self.make("locked", "b.pdf", 2)) as other:
            x, y, width, _ = app.place(app.page(1))
            other.hold_over(x - width // 2 + 14, y)
            pointer("mouseup", 1)
        app.answer("secret")
        wait("five pages", lambda: len(app.pages()) == 5)
        app.select_settles(1, 2)
        self.assertQuiet(app)

    def test_a_file_that_changes_on_the_disk(self):
        file = self.make("named", "a.pdf", 5)
        app = self.organize(file)
        app.to_the_pages()
        app.key("Home", "Delete")
        app.settle_pages(*was(app, 2, 3, 4, 5))
        self.make("named", "a.pdf", 3)
        app.leave_and_come_back()
        # The pages of before are no longer there: it starts again from those there are, and
        # none of them is selected.
        app.settle_pages(*was(app, 1, 2, 3))
        app.select_settles()
        app.key("Delete")
        self.assertFalse(app.can_press("app.pages.delete"))
        app.settle_pages(*was(app, 1, 2, 3))
        self.make("locked", "a.pdf", 2)
        app.leave_and_come_back()
        app.settle("a.pdf")
        app.click("app.action.enter-password")
        app.answer("secret")
        app.settle_pages(*was(app, 1, 2))
        self.assertQuiet(app)

    # ------------------------------------------------------------------------ many of them

    def test_a_thousand_pages(self):
        app = self.organize(self.make("named", "a.pdf", 1000))
        app.to_the_pages()
        app.key("End")
        app.select_settles(1000)
        app.key("ctrl+a")
        app.find("label", app.text("app.pages.chosen.many", "1,000", "1,000"))
        app.key("Home", "ctrl+shift+End")
        app.key("Home")
        app.select_settles(1)
        # Some rows at once.
        for _ in range(12):
            app.key("shift+Down")
        moved = app.page_with_keyboard()
        self.assertGreater(moved, 12)
        app.find("label", app.text("app.pages.chosen.many", moved, "1,000"))
        app.key("alt+End")
        first = app.text("app.pages.was", moved + 1)
        wait("them at the end", lambda: 1000 in app.page_cells())
        app.key("ctrl+Home")
        wait("another first page", lambda: first in app.pages()[0])
        order = self.result(app, "a-organized.pdf")
        expected = [*range(moved + 1, 1001), *range(1, moved + 1)]
        self.assertEqual(order, [f"a{page}" for page in expected])


if __name__ == "__main__":
    unittest.main()
