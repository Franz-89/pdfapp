"""The question about a protected file."""

import unittest

from uitest import Case, read, wait


class Passwords(Case):
    def test_a_wrong_password_and_then_the_right_one(self):
        app = self.open(self.make("locked", "a.pdf"), self.make("plain", "b.pdf", 1))
        app.settle("a.pdf, " + app.text("app.file.locked"), "b.pdf")
        app.choose("merge")
        app.start("merge")
        app.answer("guess")
        app.find("label", app.text("error.wrong-password"))
        app.answer("secret")
        app.result()
        self.assertEqual(len(read(self.folder / "a-merged.pdf")), 4)
        self.assertNotIn("secret", app.log())
        self.assertQuiet(app)

    def test_one_password_opens_all_the_files_that_have_it(self):
        app = self.open(*(self.make("locked", name) for name in ("a.pdf", "b.pdf")))
        app.settle("a.pdf", "b.pdf")
        app.choose("rotate")
        app.click("app.action.enter-password")
        app.answer("secret")
        app.settle("a.pdf, " + app.text("app.pages.many", 3), "b.pdf, " + app.text("app.pages.many", 3))
        app.start("rotate")
        app.result()
        # The results have the same password, and the desk knows it.
        app.settle("a-rotated.pdf, 3", "b-rotated.pdf, 3")
        self.assertEqual(read(self.folder / "b-rotated.pdf", "secret")[0], "1 90")

    def test_giving_up_leaves_everything_as_it_was(self):
        app = self.open(self.make("locked", "a.pdf"))
        app.settle("a.pdf")
        app.choose("unlock")
        app.start("unlock")
        app.field("app.password")
        app.key("Escape")
        wait("the question to go", lambda: not app.all("password text", app.text("app.password")))
        app.find("heading", app.text("tool.unlock.name"))
        self.assertEqual(self.files(), ["a.pdf"])
        self.assertQuiet(app)


if __name__ == "__main__":
    unittest.main()
