"""What is seen in the editor is what is saved.

A document is changed and saved. What was on the screen, pixel by pixel, is compared with the first page of the
new file as the engine draws it: the worker opens it and makes one picture of all of it, in which nothing is
painted by the app.
"""

import subprocess
import unittest

from uitest import PAPERS, SHOTS, Case, pointer, wait

A4 = (595, 842)
# The engine is told only how long the longest side is: at these the other one has as many pixels in both.
ZOOMS = (75, 150)
TURNED = (842, 595)
# How different they can be, of 255. Neither is to be made larger to let a test pass.
# A pixel, after mixing it with those around it: every program draws soft edges in its own way.
EDGES = 16
# The colors: what is different in at least 3 by 3 pixels, where the saved page is of one color. In small letters
# there is no such place, only soft edges. Two colors that show through each other are rounded at each step by
# both programs, which makes 2.
AREAS = 2.5


def largest(command, to):
    """The largest value in a picture made by a command, in any color."""
    # In 8 bits half a level is lost.
    subprocess.run(["magick", *command, "-depth", "16", str(to)], check=True)
    command = ["magick", str(to), "-format", "%[fx:maxima*255]", "info:"]
    return float(subprocess.run(command, capture_output=True, text=True, check=True).stdout)


def differences(seen, saved, name):
    """That of the edges, and that of the areas."""
    seen, saved = str(seen), str(saved)
    between = ["-compose", "difference", "-composite"]
    edges = ["(", seen, saved, "-blur", "0x1", ")", *between]
    # White where all the pixels around one are the same but for a few levels.
    flat = ["(", saved, "-morphology", "Edge", "Square:1", "-separate", "-evaluate-sequence", "max"]
    flat += ["-threshold", "2%", "-negate", ")"]
    areas = ["(", seen, saved, *between, "-morphology", "Erode", "Square:1", ")", *flat]
    areas += ["-compose", "multiply", "-composite"]
    return [
        largest(edges, SHOTS / f"{name}-edges.png"),
        largest(areas, SHOTS / f"{name}-areas.png"),
    ]


class Pixels(Case):
    # The whole page is in sight at 75%.
    size = (1600, 1300)

    def edit(self, file, zoom, **looks):
        app = self.open(file, **looks)
        app.settle()
        scale = looks.get("scale", 1)
        app.resize(self.size[0] * scale, self.size[1] * scale)
        app.edit()
        app.zoom_to(zoom)
        return app

    def compare(self, kind, draw, zooms=ZOOMS, size=A4, **looks):
        """Draws on a document, saves it, and compares what is seen with the new file."""
        file = self.make(kind, "a.pdf", 1)
        app = self.edit(file, zooms[0], **looks)
        draw(app)
        app.key("Escape")
        # A passing message is over the pages.
        covered = app.text("app.editor.covered")
        wait("no message", lambda: not app.is_shown("label", covered))
        wait("nothing selected", lambda: app.chosen() == [])
        seen = {zoom: self.look(app, zoom, size) for zoom in zooms}
        app.click("app.editor.unsaved.save")
        new = self.folder / "a-edited.pdf"
        wait("the new file", new.exists)
        app.find("button", app.text("app.action.continue"))
        self.assertQuiet(app)
        for zoom in zooms:
            picture, place = seen[zoom]
            name = f"{self.id().rsplit('.', 1)[-1]}-{zoom}"
            # Something was drawn, or all would be the same.
            before = self.drawn(file, place, SHOTS / f"{name}-before.png")
            self.assertGreater(differences(picture, before, name)[1], 20)
            saved = self.drawn(new, place, SHOTS / f"{name}-saved.png")
            edges, areas = differences(picture, saved, name)
            print(f"{name}%: edges {edges:.1f}, areas {areas:.1f} of 255")
            with self.subTest(zoom=zoom):
                self.assertLess(edges, EDGES)
                self.assertLess(areas, AREAS)
        return seen, new

    def look(self, app, zoom, size):
        """A picture of what is in sight of the page, and which part of the whole page it is: how large that
        is in pixels, and where the part starts."""
        app.zoom_to(zoom)
        # The pointer is not to be in the picture, nor what it changes.
        pointer("mousemove", 5, 5)
        path = SHOTS / f"{self.id().rsplit('.', 1)[-1]}-{zoom}-seen.png"
        return app.page_in_sight(1, zoom, size, path)

    def drawn(self, file, place, path, page=1):
        """The same part of the page, drawn by the engine from a file."""
        (width, height), (left, top), (across, down) = place
        whole = self.folder / "whole.ppm"
        longest = str(max(width, height))
        subprocess.run([PAPERS, "draw", str(file), longest, str(whole), str(page)], check=True)
        with open(whole, "rb") as picture:
            head = picture.readline().split()
        self.assertEqual((int(head[1]), int(head[2])), (width, height))
        crop = f"{across}x{down}+{left}+{top}"
        subprocess.run(["magick", str(whole), "-crop", crop, "+repage", str(path)], check=True)
        return path

    def test_after_the_first_page(self):
        """The one below is painted too, and what is on it."""
        app = self.edit(self.make("lease", "a.pdf", 2), 75)
        name = app.text("app.editor.page-of", 1, 2)
        app.press(app.find("button", name))
        app.type(app.find("text", name), "2")
        app.key("Return")
        app.find("button", app.text("app.editor.page-of", 2, 2))
        app.draw("rectangle", (60, 60), (200, 130), page=2)
        app.draw("arrow", (230, 160), (400, 230), page=2)
        app.key("Escape")
        wait("nothing selected", lambda: app.chosen() == [])
        pointer("mousemove", 5, 5)
        name = "test_after_the_first_page"
        picture, place = app.page_in_sight(2, 75, A4, SHOTS / f"{name}-seen.png")
        app.click("app.editor.unsaved.save")
        new = self.folder / "a-edited.pdf"
        wait("the new file", new.exists)
        app.find("button", app.text("app.action.continue"))
        saved = self.drawn(new, place, SHOTS / f"{name}-saved.png", page=2)
        edges, areas = differences(picture, saved, name)
        print(f"{name}-75%: edges {edges:.1f}, areas {areas:.1f} of 255")
        self.assertLess(edges, EDGES)
        self.assertLess(areas, AREAS)
        self.assertQuiet(app)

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
        self.compare("turned", lambda app: self.shapes(app, TURNED), size=TURNED)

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
        # The page is narrower than the window, so where it starts is seen to the pixel.
        self.compare("lease", self.shapes, zooms=(75,), scale=2)

    def test_faults_are_noticed(self):
        """What this comparison is worth: small faults, made in the picture of what was saved."""

        def draw(app):
            app.draw("rectangle", (100, 100), (300, 250))
            app.set_color("app.editor.property.fill", "app.editor.color.blue")

        seen, new = self.compare("lease", draw, zooms=(75,))
        picture, place = seen[75]
        saved = self.drawn(new, place, SHOTS / "fault-none.png")
        (left, top), box = (105, 105), "190x140"
        faults = {
            # Of the fill, in one of its three parts.
            "a color by 3 levels": ["-region", f"{box}+{left}+{top}", "-channel", "R"]
            + ["-evaluate", "add", f"{300 / 255}%", "+channel", "+region"],
            # The object with a little of what is around it.
            "moved by 2 pixels": ["(", "+clone", "-crop", "206x156+97+97", "+repage", ")"]
            + ["-geometry", "+99+97", "-compose", "over", "-composite"],
        }
        for fault, made in faults.items():
            path = SHOTS / f"fault-{fault.replace(' ', '-')}.png"
            subprocess.run(["magick", str(saved), *made, str(path)], check=True)
            edges, areas = differences(picture, path, path.stem)
            print(f"{fault}: edges {edges:.1f}, areas {areas:.1f} of 255")
            self.assertTrue(edges >= EDGES or areas >= AREAS, fault)


if __name__ == "__main__":
    unittest.main()
