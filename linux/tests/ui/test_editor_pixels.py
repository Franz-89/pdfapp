"""What is seen in the editor is what is saved.

A document is changed and saved. What was on the screen, pixel by pixel, is compared with the first page of the
new file as the engine draws it: the worker opens it and makes one picture of all of it, in which nothing is
painted by the app.
"""

import math
import subprocess
import unittest

from uitest import PAPERS, SHOTS, Case, Keeper, picture, pointer, role, wait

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
# For letters and images. When it draws for a screen the engine puts each small upright letter on a whole pixel,
# and does not soften the sides of an image that is turned: habits of its own, up to a pixel, that are not in
# the file. Drawn this many times larger and averaged, they are as many times smaller.
FINER = 6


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


class Comparing(Case):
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

    def compare(self, kind, draw, zooms=ZOOMS, size=A4, finer=1, edges_to=EDGES, leaves=True, **looks):
        """Draws on a document, saves it, and compares what is seen with the new file. The engine can draw it
        so many times larger, and then its pixels are averaged: see `FINER`. With `leaves` something is still
        selected at the end."""
        file = self.make(kind, "a.pdf", 1)
        app = self.edit(file, zooms[0], **looks)
        draw(app)
        if leaves:
            app.key("Escape")
        wait("no message", lambda: not self.is_told(app))
        wait("nothing selected", lambda: app.chosen() == [])
        seen = {zoom: self.look(app, zoom, size) for zoom in zooms}
        app.click("app.editor.unsaved.save")
        new = self.folder / "a-edited.pdf"
        wait("the new file", new.exists)
        app.find("button", app.text("app.action.continue"))
        self.assertQuiet(app)
        app.stop()
        for zoom in zooms:
            picture, place = seen[zoom]
            name = f"{self.id().rsplit('.', 1)[-1]}-{zoom}"
            # Something was drawn, or all would be the same.
            before = self.drawn(file, place, SHOTS / f"{name}-before.png", finer)
            self.assertGreater(max(differences(picture, before, name)), 20)
            saved = self.drawn(new, place, SHOTS / f"{name}-saved.png", finer)
            edges, areas = differences(picture, saved, name)
            print(f"{name}%: edges {edges:.1f}, areas {areas:.1f} of 255")
            with self.subTest(zoom=zoom):
                self.assertLess(edges, edges_to)
                self.assertLess(areas, AREAS)
        return seen, new

    def is_told(self, app):
        """A passing message is over the pages."""
        kinds = ("over-neighbor", "on-top", "off-page", "cut")
        messages = [app.text("app.editor.covered"), *(app.text(f"app.editor.foreseen.{kind}") for kind in kinds)]
        return any(message in label.name for label in app.all("label") for message in messages)

    def look(self, app, zoom, size):
        """A picture of what is in sight of the page, and which part of the whole page it is: how large that
        is in pixels, and where the part starts."""
        app.zoom_to(zoom)
        # The pointer is not to be in the picture, nor what it changes.
        pointer("mousemove", 5, 5)
        path = SHOTS / f"{self.id().rsplit('.', 1)[-1]}-{zoom}-seen.png"
        return app.page_in_sight(1, zoom, size, path)

    def drawn(self, file, place, path, finer=1, page=1):
        """The same part of the page, drawn by the engine from a file."""
        (width, height), (left, top), (across, down) = place
        whole = self.folder / "whole.ppm"
        longest = str(max(width, height) * finer)
        subprocess.run([PAPERS, "draw", str(file), longest, str(whole), str(page)], check=True)
        with open(whole, "rb") as picture:
            head = picture.readline().split()
        self.assertEqual((int(head[1]), int(head[2])), (width * finer, height * finer))
        crop = f"{across}x{down}+{left}+{top}"
        smaller = ["-scale", f"{width}x{height}!"]
        subprocess.run(["magick", str(whole), *smaller, "-crop", crop, "+repage", str(path)], check=True)
        return path


class Pixels(Comparing):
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

    def write(self, app, text, at, size=A4):
        app.tool("text")
        app.click_at(*at, size=size)
        wait("the text", lambda: app.focused() is not None and role(app.focused()) == "text")
        subprocess.run(["xdotool", "type", "--delay", "15", text], check=True)
        app.key("Escape")

    def texts(self, app, size=A4):
        """Of each family, thin and thick, small and large, on more lines, and see-through."""
        self.write(app, "Mario Rossi, 31/12/2026: fi ffi AV To", (60, 60), size)
        self.write(app, "Perche' no? 1.250,00 EUR", (60, 100), size)
        app.set_number("app.editor.property.size", "31")
        self.write(app, "The quick brown fox jumps over the lazy dog, and goes on", (60, 180), size)
        app.press(app.find("toggle button", app.text("app.editor.property.bold")))
        app.press(app.find("toggle button", app.text("app.editor.align.right")))
        app.set_color("app.editor.property.color", "app.editor.color.purple")
        app.set_number("app.editor.property.opacity", "60")

    def test_texts(self):
        self.compare("lease", self.texts, finer=FINER)

    def test_texts_on_a_turned_page(self):
        self.compare("turned", lambda app: self.texts(app, TURNED), size=TURNED, finer=FINER)

    def test_texts_turned_and_moved(self):
        def draw(app):
            self.texts(app)
            app.key("ctrl+a", *["alt+Right"] * 7, "Right", "Down", "Down")

        self.compare("lease", draw, finer=FINER)

    def add_photo(self, app):
        photo = picture(self.folder / "photo.png", 900, 600)
        with Keeper() as keeper:
            keeper.give("image/png", photo)
            app.key("ctrl+v")
            wait("the image", lambda: len(app.added()) == 1)

    def test_images(self):
        """Smaller than they are, one over the other and see-through."""

        def draw(app):
            self.add_photo(app)
            app.key(*["ctrl+shift+Left"] * 8)
            app.key("ctrl+d", *["shift+Down"] * 14, *["ctrl+shift+Right"] * 12)
            app.set_number("app.editor.property.opacity", "50")

        self.compare("lease", draw, finer=FINER)

    def test_images_turned(self):
        """The engine puts a turned image out of its place by a third of a point, whatever its size: measured on
        a file written by hand, where poppler is right. So the judge here is poppler."""

        def by_poppler(file, place, path, _finer):
            (width, height), (left, top), (across, down) = place
            size = ["-scale-to-x", str(width), "-scale-to-y", str(height)]
            whole = self.folder / "whole"
            subprocess.run(["pdftocairo", "-png", "-singlefile", *size, str(file), str(whole)], check=True)
            crop = f"{across}x{down}+{left}+{top}"
            subprocess.run(["magick", f"{whole}.png", "-crop", crop, "+repage", str(path)], check=True)
            return path

        self.drawn = by_poppler

        def draw(app):
            self.add_photo(app)
            app.key(*["ctrl+shift+Left"] * 8)
            app.key("ctrl+d", *["alt+Right"] * 12, *["shift+Down"] * 14)
            app.set_number("app.editor.property.opacity", "50")

        # Two programs draw the page itself here. Its number, at the end, has another font in poppler and is out of
        # sight, and at these zooms its lines are on whole pixels for both.
        self.compare("lease", draw, zooms=(150, 300))

    def wave(self, left, top, count=60):
        return [(left + 4 * n, top + 30 * math.sin(n / 5)) for n in range(count)]

    def test_drawn_by_hand(self):
        """A line, a thick one that is see-through where it goes over itself, and a very quick one."""

        def draw(app):
            app.draw_by_hand(self.wave(60, 100))
            app.draw_by_hand([*self.wave(60, 200), *reversed(self.wave(60, 230))])
            app.set_number("app.editor.property.width", "12")
            app.set_number("app.editor.property.opacity", "50")
            app.key("Escape")
            app.draw_by_hand([(340, 60), (380, 220), (420, 60), (460, 220), (500, 60)], pause=0)

        self.compare("lease", draw)

    def test_highlights(self):
        """Over the lines of the page, which stay as dark as they are, and one over the other."""

        def draw(app):
            app.draw("highlight", (60, 150), (400, 230))
            app.draw("highlight", (200, 190), (500, 300))
            app.draw("rectangle", (100, 170), (300, 280))

        self.compare("lease", draw)

    def test_a_signature(self):
        def draw(app):
            app.tool_now("signature")
            paper = app.find("image", app.text("app.editor.signature.draw"))
            left, top, _, _ = app.bounds(paper)
            app.wait_until_still(left, top, 480, 180)
            places = [(left + 60 + 4 * n, top + 90 + int(50 * math.sin(n / 4))) for n in range(80)]
            pointer("mousemove", *places[0], "mousedown", 1)
            for place in places[1:]:
                pointer("mousemove", *place)
            pointer("mouseup", 1)
            app.click("app.editor.signature.use")
            wait("the signature", lambda: len(app.added()) == 1)

        # On the page its line is thinner than a point: from near, a difference in it is seen too.
        self.compare("lease", draw, zooms=(150, 300))

    def test_on_a_fine_screen(self):
        # The page is narrower than the window, so where it starts is seen to the pixel.
        def draw(app):
            self.texts(app)
            app.draw("ellipse", (120, 300), (260, 370))
            app.draw("arrow", (280, 300), (420, 370))

        self.compare("lease", draw, zooms=(75,), scale=2, finer=FINER)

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
