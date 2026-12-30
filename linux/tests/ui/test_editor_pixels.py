"""What is seen in the editor is what is saved.

A document is changed, looked at and saved. The new file is then opened in the editor, at the same zoom: now
the engine draws what was painted by the app, and the two pictures must be the same.
"""

import subprocess
import unittest

from uitest import SHOTS, Case, pointer, wait

A4 = (595, 842)
TURNED = (842, 595)
# How different a pixel can be, of 255, after mixing each with those around it: every program draws soft
# edges in its own way. It is not to be made larger to let a test pass.
TOLERANCE = 24


def difference(one, other, to):
    """The largest difference between two pictures, in any color, after mixing near pixels."""
    mixed = ["(", str(one), str(other), "-blur", "0x1", ")"]
    command = ["magick", *mixed, "-compose", "difference", "-composite", str(to)]
    subprocess.run(command, check=True)
    command = ["magick", str(to), "-format", "%[fx:maxima*255]", "info:"]
    return float(subprocess.run(command, capture_output=True, text=True, check=True).stdout)


class Pixels(Case):
    # The whole page is in sight at 100%.
    size = (1600, 1300)

    def edit(self, file, name, zoom, **looks):
        app = self.open(file, name=name, **looks)
        app.settle()
        scale = looks.get("scale", 1)
        app.resize(self.size[0] * scale, self.size[1] * scale)
        app.edit()
        app.zoom_to(zoom)
        return app

    def compare(self, kind, draw, zooms=(100, 200), size=A4, **looks):
        """Draws on a document, saves it, and compares what was seen with the new file."""
        file = self.make(kind, "a.pdf", 1)
        app = self.edit(file, "app", zooms[0], **looks)
        draw(app)
        app.key("Escape")
        # A passing message is over the pages, and the new file has no reason for it.
        covered = app.text("app.editor.covered")
        wait("no message", lambda: not app.is_shown("label", covered))
        wait("nothing selected", lambda: app.chosen() == [])
        seen = self.look(app, zooms, "app")
        app.click("app.editor.unsaved.save")
        new = self.folder / "a-edited.pdf"
        wait("the new file", new.exists)
        app.find("button", app.text("app.action.continue"))
        self.assertQuiet(app)
        app.stop()
        saved = self.reopened(new, zooms, "engine", looks)
        plain = self.reopened(file, zooms, "plain", looks)
        for zoom in zooms:
            to = SHOTS / f"{self.id().rsplit('.', 1)[-1]}-{zoom}-difference.png"
            # Something was drawn, or all would be the same.
            self.assertGreater(difference(seen[zoom], plain[zoom], to), 60)
            found = difference(seen[zoom], saved[zoom], to)
            print(f"{self.id().rsplit('.', 1)[-1]} at {zoom}%: {found:.1f} of 255")
            self.assertLess(found, TOLERANCE, f"at {zoom}%")

    def reopened(self, file, zooms, name, looks):
        """As the engine draws it. One at a time: a second start only wakes up the first."""
        app = self.edit(file, name, zooms[0], **looks)
        pictures = self.look(app, zooms, name)
        app.stop()
        return pictures

    def look(self, app, zooms, name):
        pictures = {}
        for zoom in zooms:
            app.zoom_to(zoom)
            # The pointer is not to be in the picture, nor what it changes.
            pointer("mousemove", 5, 5)
            path = SHOTS / f"{self.id().rsplit('.', 1)[-1]}-{zoom}-{name}.png"
            pictures[zoom] = app.pages_in_sight(path)
        return pictures

    def shapes(self, app, size=A4):
        """One of each, plain and then with a fill, thick and see-through."""
        app.draw("rectangle", (60, 60), (200, 130), size=size)
        app.draw("ellipse", (230, 60), (400, 130), size=size)
        app.draw("line", (60, 160), (200, 230), size=size)
        app.draw("arrow", (230, 160), (400, 230), size=size)
        app.draw("rectangle", (60, 260), (200, 330), size=size)
        self.dress(app)
        app.draw("ellipse", (120, 290), (260, 360), size=size)
        app.draw("arrow", (280, 260), (420, 360), size=size)

    def dress(self, app):
        app.set_number("app.editor.property.width", "7.5")
        app.set_number("app.editor.property.opacity", "55")
        app.set_color("app.editor.property.fill", "app.editor.color.blue")

    def test_shapes(self):
        self.compare("lease", self.shapes)

    def test_shapes_on_a_turned_page(self):
        self.compare("turned", lambda app: self.shapes(app, TURNED))

    def test_shapes_turned(self):
        def draw(app):
            self.shapes(app)
            app.key("ctrl+a", *["alt+shift+Right"] * 2, *["alt+Right"] * 3)

        self.compare("lease", draw)

    def test_shapes_moved(self):
        """After a move they start anywhere in a pixel."""

        def draw(app):
            self.shapes(app)
            app.key("ctrl+a", "Right", "Right", "Right", "Down")
            app.key("Escape")
            app.pull((63, 95), (90, 112), held=["ctrl"])

        self.compare("lease", draw)

    def test_under_the_annotations(self):
        def draw(app):
            app.draw("rectangle", (80, 120), (200, 420))
            self.dress(app)
            app.draw("ellipse", (180, 130), (380, 400))

        self.compare("noted", draw)

    def test_on_a_fine_screen(self):
        self.size = (1200, 850)
        self.compare("lease", self.shapes, zooms=(75, 150), scale=2)


if __name__ == "__main__":
    unittest.main()
