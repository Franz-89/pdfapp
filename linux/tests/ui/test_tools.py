"""Every tool once, from adding a file to looking at the new one."""

import unittest

from uitest import Case, picture, read


class Tools(Case):
    def run_tool(self, tool, *files, fill=None, password=None, outcome="done"):
        before = {path: path.read_bytes() for path in files}
        app = self.open(*files)
        app.settle(*(path.name for path in files))
        app.choose(tool)
        if fill:
            fill(app)
        app.start(tool)
        if password:
            app.answer(password)
        app.result(outcome)
        app.settle()
        self.assertQuiet(app)
        for path, bytes_before in before.items():
            self.assertEqual(path.read_bytes(), bytes_before, "the original has changed")
        return sorted(set(self.files()) - {path.name for path in files})

    def read(self, name, password=None):
        return read(self.folder / name, password)

    def test_merge(self):
        files = self.make("plain", "a.pdf", 2), self.make("plain", "b.pdf", 1)
        photo = picture(self.folder / "photo.png")
        new = self.run_tool("merge", *files, photo)
        self.assertEqual(new, ["a-merged.pdf"])
        self.assertEqual(self.read(new[0]), ["1 0", "2 0", "1 0", " 0"])

    def test_split(self):
        def fill(app):
            app.type(app.field("option.split.ranges"), "1-2, 3")

        new = self.run_tool("split", self.make("plain", "a.pdf", 3), fill=fill)
        self.assertEqual(new, ["a-page-3.pdf", "a-pages-1-2.pdf"])
        self.assertEqual([self.read(name) for name in new], [["3 0"], ["1 0", "2 0"]])

    def test_split_every_so_many_pages(self):
        def fill(app):
            app.key("Down", "space")
            app.type(app.field("option.split.every"), "2")

        new = self.run_tool("split", self.make("plain", "a.pdf", 5), fill=fill)
        self.assertEqual([len(self.read(name)) for name in new], [1, 2, 2])

    def test_extract(self):
        def fill(app):
            app.type(app.field("option.extract.pages"), "3, 1")

        new = self.run_tool("extract", self.make("plain", "a.pdf", 3), fill=fill)
        self.assertEqual(new, ["a-extracted.pdf"])
        self.assertEqual(self.read(new[0]), ["3 0", "1 0"])

    def test_rotate(self):
        def fill(app):
            # The second angle, on one page.
            app.key("Down", "space")
            app.type(app.field("option.rotate.pages"), "2")

        new = self.run_tool("rotate", self.make("plain", "a.pdf", 2), fill=fill)
        self.assertEqual(self.read(new[0]), ["1 0", "2 180"])

    def test_compress(self):
        file = self.make("loose", "a.pdf", 2)
        [new] = self.run_tool("compress", file)
        self.assertLess((self.folder / new).stat().st_size, file.stat().st_size / 2)
        self.assertEqual(self.read(new), ["1 0", "2 0"])

    def test_images_to_pdf(self):
        photos = [picture(self.folder / name) for name in ("a.png", "b.png")]
        [new] = self.run_tool("images-to-pdf", *photos)
        self.assertEqual(len(self.read(new)), 2)

    def test_pdf_to_images(self):
        new = self.run_tool("pdf-to-images", self.make("plain", "a.pdf", 2))
        self.assertEqual(len(new), 2)
        for name in new:
            self.assertTrue((self.folder / name).read_bytes().startswith(b"\xff\xd8\xff"), name)

    def test_protect(self):
        def fill(app):
            app.type(app.field("option.protect.new-password"), "new one")

        [new] = self.run_tool("protect", self.make("plain", "a.pdf", 2), fill=fill)
        self.assertEqual(self.read(new, "new one"), ["1 0", "2 0"])
        with self.assertRaises(AssertionError):
            self.read(new)

    def test_unlock(self):
        [new] = self.run_tool("unlock", self.make("locked", "a.pdf", 2), password="secret")
        self.assertEqual(self.read(new), ["1 0", "2 0"])

    def test_repair(self):
        [new] = self.run_tool("repair", self.make("damaged", "a.pdf", 2))
        self.assertEqual(self.read(new), ["1 0", "2 0"])

    def test_organize_says_that_it_is_not_ready(self):
        app = self.open(self.make("plain", "a.pdf"))
        app.settle("a.pdf")
        app.choose("organize")
        app.find("label", app.text("error.not-implemented"))
        self.assertFalse(app.can_press("tool.organize.name"))
        self.assertQuiet(app)


if __name__ == "__main__":
    unittest.main()
