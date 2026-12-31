"""The editor of the pages: shapes, the pointer, the keyboard, saving and leaving."""

import subprocess
import unittest

import pyatspi

from uitest import Case, Keeper, has_state, pointer, wait

RED = (0xD6, 0x2B, 0x2B)
SHAPES = {
    "rectangle": ((100, 120), (260, 200)),
    "ellipse": ((320, 120), (480, 200)),
    "line": ((100, 300), (260, 380)),
    "arrow": ((320, 300), (480, 380)),
}


class Editor(Case):
    def edit(self, *files, size=(1200, 800), **looks):
        app = self.open(*files, **looks)
        app.settle()
        scale = looks.get("scale", 1)
        app.resize(size[0] * scale, size[1] * scale)
        app.edit()
        return app

    def with_shape(self, tool="rectangle", **looks):
        app = self.edit(self.make("lease", "contract.pdf", 3), **looks)
        app.draw(tool, *SHAPES[tool])
        return app

    def settles(self, what, probe, wanted):
        try:
            wait(what, lambda: probe() == wanted)
        except AssertionError as error:
            raise AssertionError(f"{error}: {probe()} and not {wanted}") from None

    def test_shapes_are_drawn_said_and_undone(self):
        app = self.edit(self.make("lease", "contract.pdf", 3))
        self.assertFalse(app.can_press("app.editor.unsaved.save"))
        names = []
        for tool, (start, end) in SHAPES.items():
            app.draw(tool, start, end)
            kind = app.text(f"app.editor.object.{tool}")
            names.append(app.text("app.editor.object.on-page", kind, 1))
            self.assertEqual(app.names(), names)
            # It is selected, the keyboard is on it, and the tool is again the one that selects.
            self.settles("the selection", app.chosen, names[-1:])
            app.wait_for_keyboard(app.added()[-1])
            select = app.find("toggle button", app.text("app.editor.tool.select"))
            self.assertTrue(has_state(select, pyatspi.STATE_PRESSED))
        self.assertTrue(app.can_press("app.editor.unsaved.save"))
        self.assertTrue(app.window.name.startswith("• contract.pdf"))
        app.key("ctrl+z", "ctrl+z")
        self.settles("two undone", app.names, names[:2])
        app.key("ctrl+shift+z")
        self.settles("one again", app.names, names[:3])
        app.key("ctrl+a", "Delete")
        self.settles("nothing", app.names, [])
        self.assertQuiet(app)

    def test_dragging_moves_resizes_and_turns(self):
        app = self.with_shape()
        left, top, width, height = app.bounds(app.added()[0])
        self.assertEqual((left, top), app.on_screen(1, 100, 120))

        def place():
            return app.bounds(app.added()[0])

        def is_near(wanted):
            return all(abs(a - b) <= 1 for a, b in zip(place(), wanted))

        # Guides pull it to other things: Ctrl suspends them.
        app.key("Escape")
        app.pull((100, 160), (140, 220), held=["ctrl"])
        by = [b - a for a, b in zip(app.on_screen(1, 100, 160), app.on_screen(1, 140, 220))]
        # From its border, because it has no fill: a press beside a handle.
        moved = (left + by[0], top + by[1], width, height)
        wait("the move", lambda: is_near(moved))
        # The corner below on the right.
        app.pull((300, 260), (340, 300), held=["ctrl"])
        wait("the new size", lambda: place()[2] > width + 20 and place()[:2] == moved[:2])
        app.key("ctrl+z", "ctrl+z")
        wait("where it was", lambda: is_near((left, top, width, height)))
        self.assertQuiet(app)

    def test_escape_gives_up_a_drag(self):
        app = self.with_shape()
        before = app.bounds(app.added()[0])
        app.key("Escape")
        pointer("mousemove", *app.on_screen(1, 100, 180), "mousedown", 1)
        for step in range(1, 6):
            pointer("mousemove", *app.on_screen(1, 100 + step * 10, 180 + step * 10))
        app.key("Escape")
        pointer("mouseup", 1)
        self.settles("where it was", lambda: app.bounds(app.added()[0]), before)
        # Nothing is left to undo but the shape itself, and the editor is still there.
        app.key("ctrl+z")
        self.settles("no shape", app.names, [])
        self.assertQuiet(app)

    def test_everything_with_the_keyboard(self):
        app = self.edit(self.make("lease", "contract.pdf", 3))
        app.press(app.find("button", app.text("app.editor.tool.shapes")).getChildAtIndex(0))
        ellipse = app.find("toggle button", app.text("app.editor.tool.ellipse"))
        app.wait_for_keyboard(app.find("toggle button", app.text("app.editor.tool.rectangle")))
        app.reach(ellipse)
        app.key("space")
        app.wait_for_keyboard(app.find("grouping", "contract.pdf"))
        app.click("app.editor.command.insert")
        wait("the ellipse", lambda: len(app.added()) == 1)
        app.wait_for_keyboard(app.added()[0])

        def place():
            return app.bounds(app.added()[0])

        before = place()
        app.key(*["shift+Right"] * 3)
        wait("it moved", lambda: place()[0] > before[0] + 20)
        app.key(*["ctrl+shift+Right"] * 3)
        wait("it is wider", lambda: place()[2] > before[2] + 20)
        app.key("ctrl+d")
        wait("another", lambda: len(app.added()) == 2)
        second = app.added()[1]
        app.wait_for_keyboard(second)
        app.key("shift+Tab")
        app.wait_for_keyboard(app.added()[0])
        app.key("Tab")
        app.wait_for_keyboard(app.added()[1])
        # After what was added there is what was already on the page: here only its number.
        app.key("Tab")
        app.wait_for_keyboard(app.piece("1"))
        app.key("Tab")
        wait("out of the pages", lambda: not app.is_in(app.find("grouping", "contract.pdf")))
        app.key("shift+Tab")
        wait("back on the pages", lambda: app.is_in(app.find("grouping", "contract.pdf")))
        self.assertQuiet(app)

    def test_a_screen_reader_takes_an_object(self):
        app = self.edit(self.make("lease", "contract.pdf", 3))
        for tool in ("rectangle", "ellipse"):
            app.draw(tool, *SHAPES[tool])
        first, second = app.names()
        self.settles("the second", app.chosen, [second])
        app.give_keyboard()
        app.press(app.added()[0])
        self.settles("the first", app.chosen, [first])
        self.assertQuiet(app)

    def test_the_properties_change_what_is_selected(self):
        app = self.with_shape()
        # Inside the border, beside the outline of what is selected and its handles.
        x, y = app.on_screen(1, 145, 122.5)

        def shade():
            command = ["import", "-window", "root", "-crop", f"1x1+{x}+{y}", "-depth", "8", "rgb:-"]
            return tuple(subprocess.run(command, capture_output=True, check=True).stdout[:3])

        width = app.field("app.editor.property.width")
        app.click_on(width)
        app.wait_for_keyboard(width)
        app.key("ctrl+a", "8", "Return")
        # From a field that is typed in the keyboard goes back to the pages.
        app.wait_for_keyboard(app.added()[0])
        app.find("heading", app.text("app.editor.object.rectangle"))
        wait("a thick border", lambda: shade() == RED)
        fill = app.find("grouping", app.text("app.editor.property.fill"))
        blue = next(n for n in fill if n is not None and n.name == app.text("app.editor.color.blue"))
        app.press(blue)
        x, y = app.on_screen(1, 145, 160)
        wait("a blue fill", lambda: shade() == (0x1A, 0x3F, 0xB8))
        wait("the button pressed", lambda: has_state(blue, pyatspi.STATE_PRESSED))
        app.key("ctrl+z")
        wait("no fill", lambda: shade() != (0x1A, 0x3F, 0xB8))
        self.assertQuiet(app)

    def test_copied_to_another_page(self):
        first = self.with_shape()
        first.key("ctrl+c")
        first.type(self.page_field(first), "2")
        first.key("Return")
        first.sheet(2)
        first.key("ctrl+v")
        self.settles("a copy", lambda: len(first.names()), 2)
        self.assertTrue(first.names()[1].endswith("2"))
        self.assertQuiet(first)

    def test_paste_from_another_program(self):
        """The bytes of what was copied, held by a program that is not this one."""
        app = self.with_shape()
        app.key("ctrl+c")
        with Keeper() as keeper:
            keeper.take()
            app.key("ctrl+a", "Delete")
            self.settles("nothing", app.names, [])
            app.key("ctrl+v")
            self.settles("the shape again", lambda: len(app.names()), 1)
        self.assertQuiet(app)

    def page_field(self, app, now=1, count=3):
        """The field where the number of a page is typed."""
        name = app.text("app.editor.page-of", now, count)
        app.press(app.find("button", name))
        return app.find("text", name)


if __name__ == "__main__":
    unittest.main()
