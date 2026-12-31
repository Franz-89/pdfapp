"""What is seen of the lines and images of a document, once they are changed, is what is saved.

At rest the engine has drawn them for the window with the same code that saves, so there is less room for a
difference than with what the app paints: see `test_editor_pixels.py`.
"""

import json
import shutil
import subprocess
import sys
import unittest
from pathlib import Path

import pyatspi

from test_editor_pixels import A4, AREAS, TURNED, Comparing, differences
from uitest import SHOTS, has_state, picture, role, wait

HERE = Path(__file__).parent
# Of 255. Each part of the window is drawn by itself, and the whole page of the new file at once.
EDGES = 3


class Pieces(Comparing):
    def write(self, app, at, keys, text, **where):
        app.click_at(*at, **where)
        wait("the line", lambda: (now := app.focused()) is not None and role(now) == "text")
        app.key(*keys)
        subprocess.run(["xdotool", "type", "--delay", "15", text], check=True)
        app.key("Escape")

    def image(self, app):
        return app.piece(app.text("app.editor.piece.picture"))

    def lines(self, app):
        """Corrected, moved, made larger, colored and deleted."""
        self.write(app, (120, 146), ["End", *["BackSpace"] * 3], "2500 euro")
        app.pull((150, 194), (290, 300))
        app.set_number("app.editor.property.size", "31.5")
        app.set_color("app.editor.property.color", "app.editor.color.purple")
        self.write(app, (120, 96), ["End"], "")
        app.key("Delete")
        wait("one less", lambda: not any("parties" in node.name for node in app.pieces()))

    def test_lines(self):
        self.compare("letter", self.lines, edges_to=EDGES, leaves=False)

    def test_lines_on_a_turned_page(self):
        def change(app):
            # The lines go down, and the first is on the right.
            self.write(app, (842 - 146, 120), ["End"], " euro", size=TURNED)
            app.pull((842 - 194, 150), (500, 220), size=TURNED)

        self.compare("letter-turned", change, size=TURNED, edges_to=EDGES)

    def test_lines_on_a_fine_screen(self):
        self.compare("letter", self.lines, zooms=(75,), scale=2, edges_to=EDGES, leaves=False)

    def test_an_image_moved_and_turned(self):
        def change(app):
            app.pull((150, 382), (260, 420))
            app.key(*["ctrl+shift+Left"] * 3, *["alt+Right"] * 4)

        self.compare("letter", change, zooms=(75,), edges_to=EDGES)

        def in_the_window(file, place, path, _finer):
            app = self.edit(file, 150)
            app.page_in_sight(1, 150, A4, path)
            app.stop()
            return path

        # From near there is more than one tile, and the engine rounds the sides of a turned image by where the
        # tile starts: so the new file is seen in the same window, with the same tiles.
        self.drawn = in_the_window
        self.compare("letter", change, zooms=(150,), edges_to=EDGES)

    def test_an_image_replaced(self):
        photo = picture(self.folder / "photo.png", 400, 200)
        log, answers = self.folder / ".calls", self.folder / ".answers"
        answer = {"files": [photo.as_uri()], "folder": "", "delay": 0, "documents": {}}
        answers.write_text(json.dumps(answer))
        desktop = subprocess.Popen([sys.executable, HERE / "false_desktop.py", log, answers])
        self.addCleanup(lambda: (desktop.kill(), desktop.wait()))
        wait("the desktop", lambda: log.exists() and "ready" in log.read_text())

        def change(app):
            left, top, width, height = app.bounds(self.image(app))
            app.click_at(150, 382)
            app.click("app.editor.command.replace-image")
            wait("the other image", lambda: app.bounds(self.image(app))[3] < height - 10)

        self.compare("letter", change, edges_to=EDGES, extra={"GDK_DEBUG": "portals"})

    def test_an_image_deleted(self):
        def change(app):
            app.click_at(150, 382)
            wait("the image", lambda: has_state(self.image(app), pyatspi.STATE_SELECTED))
            app.key("Delete")

        self.compare("letter", change, edges_to=EDGES, leaves=False)

    def test_faults_are_noticed(self):
        """What this comparison is worth: the picture of what is seen against files that are a little different."""
        seen, new = self.compare("letter", lambda app: self.write(app, (120, 146), ["End"], "0"), zooms=(75,))
        seen, place = seen[75]
        name = "piece-fault"
        seen = shutil.copy(seen, SHOTS / f"{name}-seen.png")
        # One letter, one point to the side, and a color.
        faults = {
            "a letter": lambda app: self.write(app, (120, 146), ["End"], "8"),
            "a place": lambda app: (
                self.write(app, (120, 146), ["End"], "0"),
                app.key("Right"),
            ),
            "a color": lambda app: (
                self.write(app, (120, 146), ["End"], "0"),
                app.set_color("app.editor.property.color", "app.editor.color.gray"),
            ),
        }
        for fault, change in faults.items():
            new.unlink()
            _, new = self.compare("letter", change, zooms=(75,))
            saved = self.drawn(new, place, SHOTS / f"{name}-saved.png")
            edges, areas = differences(seen, saved, name)
            print(f"{fault}: edges {edges:.1f}, areas {areas:.1f} of 255")
            with self.subTest(fault):
                self.assertTrue(edges > 4 * EDGES or areas > 4 * AREAS)


if __name__ == "__main__":
    unittest.main()
