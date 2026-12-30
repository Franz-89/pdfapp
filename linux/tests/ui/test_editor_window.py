"""The editor and what is around it: saving, leaving, a narrow window, and what can go wrong."""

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
        self.assertTrue(app.is_shown("list", pages))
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
        app = self.edit(self.make("torn", "contract.pdf", 3))
        app.press(app.find("button", app.text("app.editor.page-of", 1, 3)))
        app.type(app.find("text", app.text("app.editor.page-of", 1, 3)), "2")
        app.key("Return")
        app.find("label", app.text("app.editor.failed-page"))
        app.draw("rectangle", (100, 60), (260, 120), page=2)
        app.click("app.action.retry")
        app.find("label", app.text("app.editor.failed-page"))
        self.assertEqual(len(app.added()), 1)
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
