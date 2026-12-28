"""Takes a picture of every screen, to look at them: `ui.sh gallery --lang it --scheme dark`."""

import argparse
import shutil
import tempfile
from pathlib import Path

from uitest import App, make, picture


class Gallery:
    def __init__(self, args):
        self.args = args
        self.looks = dict(
            lang=args.lang,
            scheme=args.scheme,
            scale=args.scale,
            text_scale=args.text,
            contrast=args.contrast,
        )
        self.folder = Path(tempfile.mkdtemp())

    def close(self):
        shutil.rmtree(self.folder)

    def make(self, *files):
        """`kind name pages` for each."""
        return [make(k, self.folder / name, pages) for k, name, pages in files]

    def show(self, name, walk, *files):
        if self.args.only and self.args.only not in name:
            return
        prefix = self.args.prefix or f"{self.args.lang}-{self.args.scheme}"
        app = App(f"{prefix}-{name}", files, **self.looks)
        try:
            if self.args.size:
                sides = (int(side) * self.args.scale for side in self.args.size.split("x"))
                app.resize(*sides)
            if files:
                app.settle()
            walk(app)
            print(app.screenshot())
            for line in app.complaints():
                print("  ", line)
        except AssertionError as error:
            print(name, "FAILED", error)
        finally:
            app.stop()


def tool(name, *then):
    def walk(app):
        app.choose(name)
        for step in then:
            step(app)

    return walk


def done(outcome="done"):
    return lambda app: (app.result(outcome), app.settle())


def start(name):
    return lambda app: app.start(name)


def press(key, *values):
    return lambda app: app.click(key, *values)


def fill(key, typed):
    return lambda app: app.type(app.field(key), typed)


def down(app):
    """The next choice of the first option."""
    app.key("Down")
    app.key("space")


def key(*keys):
    return lambda app: app.key(*keys)


def main():
    parser = argparse.ArgumentParser(prog="ui.sh gallery")
    parser.add_argument("--size", help="of the window, WIDTHxHEIGHT before scaling")
    parser.add_argument("--scale", type=int, default=1)
    parser.add_argument("--scheme", choices=["light", "dark"], default="light")
    parser.add_argument("--lang", choices=["en", "it"], default="en")
    parser.add_argument("--text", type=float, default=1, help="the size of the text")
    parser.add_argument("--contrast", action="store_true")
    parser.add_argument("--only", help="the screens with this in their name")
    parser.add_argument("--prefix", help="of the names of the pictures")
    gallery = Gallery(parser.parse_args())
    three = gallery.make(
        ("report", "Annual report.pdf", 12),
        ("lease", "Residential lease agreement.pdf", 3),
        ("slides", "Workshop slides.pdf", 24),
    )
    [locked] = gallery.make(("locked", "Payslips 2026.pdf", 12))
    [signed] = gallery.make(("signed", "Supply contract.pdf", 3))
    [damaged] = gallery.make(("damaged", "Old lease.pdf", 12))
    [broken] = gallery.make(("broken", "Notes.pdf", 1))
    [heavy] = gallery.make(("heavy", "Drawings.pdf", 400))
    photos = [picture(gallery.folder / name) for name in ("Beach.png", "Mountain.png")]
    many = [make("lease", gallery.folder / f"Letter {n:02}.pdf", 2) for n in range(1, 25)]
    show = gallery.show
    report = three[0]

    show("01-home", lambda app: None)
    show("02-files", lambda app: None, *three)
    show("03-merge", tool("merge"), *three, locked, photos[0])
    show("04-marks", tool("split", down), signed, damaged, report)
    show("05-many", lambda app: None, *many)
    show("06-search", lambda app: app.type(app.find("entry", app.text("app.search")), "password"))
    show("07-nothing", lambda app: app.type(app.find("entry", app.text("app.search")), "zebra"))
    show("08-one", lambda app: None, report)
    for name in ("organize", "extract", "rotate", "compress", "pdf-to-images"):
        show(f"10-{name}", tool(name), report)
    show("10-images-to-pdf", tool("images-to-pdf"), *photos)
    show("10-protect", tool("protect", fill("option.protect.new-password", "x")), report)
    show("10-unlock", tool("unlock"), locked)
    show("10-repair", tool("repair"), damaged)
    show("11-problem", tool("extract", fill("option.extract.pages", "8-3")), report)
    show("12-failed", tool("merge"), report, broken)
    ask = press("app.action.enter-password")
    show("13-password", tool("unlock", ask), locked)
    wrong = [fill("app.password", "guess"), press("app.password.open")]
    show(
        "14-password-wrong",
        tool("unlock", ask, *wrong, lambda app: app.find("label", app.text("error.wrong-password"))),
        locked,
    )
    running = lambda app: app.button("app.action.stop", timeout=30)
    show("15-progress", tool("pdf-to-images", start("pdf-to-images"), running), heavy)
    show(
        "16-stop",
        tool(
            "pdf-to-images",
            start("pdf-to-images"),
            running,
            lambda app: app.press(app.close_button()),
            lambda app: app.find("label", app.text("app.close.title")),
        ),
        heavy,
    )
    show("20-result", tool("rotate", start("rotate"), done()), report)
    show("21-saving", tool("compress", start("compress"), done()), *gallery.make(("loose", "Catalogue.pdf", 4)))
    show("22-partly", tool("repair", start("repair"), done("partly")), damaged, broken)
    show(
        "23-notices",
        tool("rotate", start("rotate"), done()),
        signed,
        damaged,
        report,
    )
    show("30-menu", key("F10"), report)
    show("31-context", key("shift+F10"), *three)
    show("32-shortcuts", key("ctrl+question"), report)
    about = lambda app: app.press(app.find("menu item", app.text("app.menu.about", "pdfapp")))
    show("33-about", lambda app: (app.key("F10"), about(app)), report)
    gallery.close()


if __name__ == "__main__":
    main()
