"""The documents on the desk: adding, order, undo, dropping, many of them."""

import os
import subprocess
import time
import unittest
from pathlib import Path

from pyatspi import STATE_SELECTED

from uitest import BINARY, Case, OtherProgram, drag, has_state, make, picture, pointer, read, wait

HERE = Path(__file__).parent


class Desk(Case):
    def three(self):
        return [self.make("plain", name, 1 + place) for place, name in enumerate(("a.pdf", "b.pdf", "c.pdf"))]

    def test_order_and_undo_with_the_keyboard(self):
        app = self.open(*self.three())
        app.settle("a.pdf", "b.pdf", "c.pdf")
        app.choose("merge")
        app.settle("1. a.pdf", "2. b.pdf", "3. c.pdf")
        app.to_the_desk()
        app.key("End")
        app.key("alt+Up")
        app.settle("1. a.pdf", "2. c.pdf", "3. b.pdf")
        app.key("alt+Up")
        app.settle("1. c.pdf", "2. a.pdf", "3. b.pdf")
        app.key("ctrl+z", "ctrl+z")
        app.settle("1. a.pdf", "2. b.pdf", "3. c.pdf")
        app.key("ctrl+shift+z")
        app.settle("1. a.pdf", "2. c.pdf", "3. b.pdf")
        app.start("merge")
        app.result()
        self.assertEqual(len(read(self.folder / "a-merged.pdf")), 6)
        self.assertQuiet(app)

    def test_remove_some_and_bring_them_back(self):
        app = self.open(*self.three())
        app.settle("a.pdf", "b.pdf", "c.pdf")
        app.to_the_desk()
        app.key("Home")
        app.key("shift+Right")
        app.key("Delete")
        app.settle("c.pdf")
        app.key("ctrl+z")
        app.settle("a.pdf", "b.pdf", "c.pdf")
        app.key("ctrl+a")
        app.key("Delete")
        app.find("label", app.text("app.empty.any"))
        app.click("app.menu.undo")
        app.settle("a.pdf", "b.pdf", "c.pdf")
        self.assertQuiet(app)

    def test_a_menu_with_the_keyboard(self):
        app = self.open(*self.three())
        app.settle("a.pdf", "b.pdf", "c.pdf")
        app.to_the_desk()
        app.key("End")
        app.key("shift+F10")
        app.press(app.find("menu item", app.text("app.action.remove")))
        app.settle("a.pdf", "b.pdf")
        self.assertQuiet(app)

    def test_a_file_that_fails_among_good_ones(self):
        app = self.open(
            self.make("plain", "a.pdf"), self.make("broken", "bad.pdf"), self.make("plain", "z.pdf")
        )
        app.settle("a.pdf", "bad.pdf, " + app.text("error.not-a-pdf"), "z.pdf")
        app.choose("rotate")
        app.find("label", app.text("app.advice.failed.one", 1))
        app.start("rotate")
        app.result("partly")
        app.find("label", "bad.pdf")
        app.settle("a-rotated.pdf", "z-rotated.pdf", "bad.pdf, " + app.text("error.not-a-pdf"))
        self.assertEqual(
            self.files(), ["a-rotated.pdf", "a.pdf", "bad.pdf", "z-rotated.pdf", "z.pdf"]
        )
        self.assertQuiet(app)

    def test_the_results_go_to_another_tool_and_back(self):
        app = self.open(self.make("plain", "a.pdf"))
        app.settle("a.pdf")
        app.choose("rotate")
        app.start("rotate")
        app.result()
        app.key("alt+Left")
        app.find("heading", app.text("tool.rotate.name"))
        # The only document is there page by page.
        app.page(3)
        app.start("rotate")
        app.result()
        app.click("app.action.continue")
        app.settle("a-rotated (2).pdf")
        app.choose("rotate")
        app.start("rotate")
        app.result()
        self.assertEqual(read(self.folder / "a-rotated (2)-rotated.pdf")[0], "1 180")
        self.assertQuiet(app)

    def test_a_name_that_is_not_text(self):
        path = Path(os.fsdecode(os.fsencode(self.folder) + b"/caff\xe8.pdf"))
        app = self.open(make("plain", path, 2))
        app.settle("caff")
        app.choose("rotate")
        app.start("rotate")
        app.result()
        new = Path(os.fsdecode(os.fsencode(self.folder) + b"/caff\xe8-rotated.pdf"))
        self.assertEqual(read(new), ["1 90", "2 90"])
        self.assertQuiet(app)

    def test_three_hundred_files_at_once(self):
        first = self.make("report", "000.pdf", 1).read_bytes()
        files = [self.folder / f"{number:03}.pdf" for number in range(300)]
        for path in files:
            path.write_bytes(first)
        app = self.open(*files)
        app.find("label", app.text("app.files.many", 300))
        app.find("label", app.text("app.pages.many", 300), timeout=60)
        app.to_the_desk()
        app.key("End")
        wait("the last one", lambda: any("299.pdf" in name for name in app.documents()))
        app.screenshot("three-hundred-files")
        app.choose("rotate")
        app.start("rotate")
        app.result()
        self.assertEqual(len(self.files()), 600)
        self.assertQuiet(app)

    def test_a_folder_gives_its_files_and_the_others_are_told(self):
        self.make("plain", "a.pdf")
        (self.folder / "notes.txt").write_text("no")
        picture(self.folder / "b.png")
        app = self.open(self.folder)
        app.settle("a.pdf", "b.png")
        app.find("label", app.text("app.skipped.one", 1))
        self.assertQuiet(app)

    def test_files_that_take_long_can_be_given_up(self):
        # A disk that does not answer: opening one of its folders never ends.
        slow = self.folder / "slow.so"
        command = ["gcc", "-shared", "-fPIC", "-o", slow, HERE / "slow_disk.c"]
        subprocess.run(command, check=True)
        there = self.folder / "slow-disk"
        there.mkdir()
        app = self.open(there, extra={"LD_PRELOAD": str(slow)})
        app.find("label", app.text("app.adding"))
        app.screenshot("adding", is_still=False)
        app.click("app.action.cancel")
        wait("the message to go", lambda: not app.is_shown("label", app.text("app.adding")))
        # The rest goes on, and the window closes.
        subprocess.run([BINARY, self.make("plain", "a.pdf")], env=app.env, check=True, timeout=20)
        app.settle("a.pdf")
        self.assertQuiet(app)
        self.assertEqual(app.close(), 0)

    # ------------------------------------------------------------------------- the pointer

    def test_dropping_files_from_another_program(self):
        app = self.open(*self.three()[:2])
        app.settle("a.pdf", "b.pdf")
        app.choose("merge")
        app.settle("1. a.pdf", "2. b.pdf")
        [_, second] = app.cells()
        x, y, width, _ = app.place(second)
        # Between the two that are there.
        with OtherProgram(self.folder / "c.pdf") as start:
            drag(start, (x - width // 2 + 8, y))
            app.screenshot("dropping")
            pointer("mouseup", 1)
            app.settle("1. a.pdf", "2. c.pdf", "3. b.pdf")
        self.assertQuiet(app)

    def test_selecting_with_the_pointer(self):
        app = self.open(*self.three())
        app.settle("a.pdf", "b.pdf", "c.pdf")
        [first, second, _] = app.cells()
        x, y, width, height = app.place(first)
        end_x, end_y, _, _ = app.place(second)
        # From the desk, under the documents, over two of them.
        drag((x, y + height // 2 + 30), (end_x, end_y))
        pointer("mouseup", 1)
        app.key("Delete")
        app.settle("c.pdf")
        self.assertQuiet(app)

    def test_a_click_selects_and_one_beside_does_not(self):
        app = self.open(*self.three())
        app.settle("a.pdf", "b.pdf", "c.pdf")
        [first, second, _] = app.cells()
        x, y, _, height = app.place(first)
        end_x, end_y, _, _ = app.place(second)

        def selected():
            return [cell.name.split(",")[0] for cell in app.cells() if has_state(cell, STATE_SELECTED)]

        pointer("mousemove", end_x, end_y, "click", 1)
        wait("the second selected", lambda: selected() == ["b.pdf"])
        pointer("mousemove", x, y + height // 2 + 30, "click", 1)
        wait("none selected", lambda: selected() == [])
        pointer("mousemove", x, y, "click", 1)
        wait("the first selected", lambda: selected() == ["a.pdf"])
        app.key("Delete")
        app.settle("b.pdf", "c.pdf")
        self.assertQuiet(app)

    def test_putting_in_order_with_the_pointer(self):
        app = self.open(*self.three())
        app.settle("a.pdf", "b.pdf", "c.pdf")
        app.choose("merge")
        app.settle("1. a.pdf", "2. b.pdf", "3. c.pdf")
        [first, _, last] = app.cells()
        x, y, width, _ = app.place(first)
        end_x, end_y, _, _ = app.place(last)
        drag((x, y - 20), (end_x + width // 2 - 12, end_y))
        app.screenshot("moving")
        pointer("mouseup", 1)
        app.settle("1. b.pdf", "2. c.pdf", "3. a.pdf")
        self.assertQuiet(app)


if __name__ == "__main__":
    unittest.main()
