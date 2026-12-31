"""Drawing by hand and highlighting, as a hand does them."""

import subprocess
import unittest

from uitest import SHOTS, Case, wait


class Ink(Case):
    def edit(self, **looks):
        app = self.open(self.make("lease", "a.pdf", 2), **looks)
        app.settle()
        app.resize(1200, 900)
        app.edit()
        return app

    def is_drawn_near(self, app, picture, x, y, around=7):
        """Something red is near a point of the first page."""
        left, top = app.on_screen(1, x, y)
        crop = f"{2 * around}x{2 * around}+{left - around}+{top - around}"
        # How much more red than green there is, where there is most.
        command = ["magick", str(picture), "-crop", crop, "+repage", "-format", "%[fx:maxima.r-minima.g]", "info:"]
        return float(subprocess.run(command, capture_output=True, text=True, check=True).stdout) > 0.4

    def screen(self, name):
        path = SHOTS / f"{name}.png"
        subprocess.run(["import", "-window", "root", str(path)], check=True)
        return path

    def test_a_quick_line_keeps_its_corners(self):
        """All its movements come before the next frame of the window."""
        app = self.edit()
        points = [(80 + 25 * n, 330 if n % 2 else 280) for n in range(17)]
        app.draw_by_hand(points, pause=0)
        app.key("Escape")
        picture = self.screen("ink-quick")
        missing = [point for point in points[1:-1] if not self.is_drawn_near(app, picture, *point)]
        self.assertEqual(missing, [])
        self.assertQuiet(app)

    def test_lines_are_drawn_one_after_the_other(self):
        app = self.edit()
        for top in (100, 160, 220):
            app.draw_by_hand([(100 + 10 * n, top + 3 * (n % 3)) for n in range(20)])
        # The tool stays, and each of them is undone alone.
        self.assertEqual(len(app.added()), 3)
        app.key("ctrl+z")
        wait("two of them", lambda: len(app.added()) == 2)
        app.key("ctrl+z", "ctrl+z", "ctrl+shift+z")
        wait("one", lambda: len(app.added()) == 1)
        self.assertQuiet(app)

    def test_escape_in_the_middle_of_a_line(self):
        app = self.edit()
        app.tool("ink")
        x, y = app.on_screen(1, 100, 200)
        moves = [f"mousemove {x + 8 * n} {y + n}".split() for n in range(20)]
        subprocess.run(["xdotool", *moves[0], "mousedown", "1", *sum(moves[1:], []), "key", "Escape"], check=True)
        subprocess.run(["xdotool", "mousemove", str(x), str(y + 90), "mouseup", "1"], check=True)
        app.draw_by_hand([(100, 400), (150, 430), (200, 400)])
        self.assertEqual(len(app.added()), 1)
        self.assertQuiet(app)

    def half_a_line(self, app):
        """With the button still down."""
        app.tool("ink")
        x, y = app.on_screen(1, 100, 200)
        moves = [f"mousemove {x + 8 * n} {y + n % 5} sleep 0.004".split() for n in range(30)]
        subprocess.run(["xdotool", *moves[0], "mousedown", "1", *sum(moves[1:], [])], check=True)

    def test_another_button_ends_the_line_and_keeps_it(self):
        app = self.edit()
        for count, button in enumerate(("2", "8", "3"), 1):
            with self.subTest(button):
                self.half_a_line(app)
                subprocess.run(["xdotool", "click", button, "mouseup", "1"], check=True)
                wait("the line", lambda: len(app.added()) == count)
                app.key("Escape")
        self.assertQuiet(app)

    def test_told_to_end_in_the_middle_of_a_line(self):
        app = self.edit()
        self.half_a_line(app)
        app.process.terminate()
        self.assertEqual(app.process.wait(timeout=20), 0)
        subprocess.run(["xdotool", "mouseup", "1"], check=True)
        self.assertIn("a-edited.pdf", self.files())


if __name__ == "__main__":
    unittest.main()
