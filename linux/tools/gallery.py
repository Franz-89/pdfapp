"""Takes a picture of every screen, to look at them: `ui.sh gallery --lang it --scheme dark`."""

import argparse
import math
import os
import shutil
import subprocess
import tempfile
from pathlib import Path

from uitest import App, Keeper, OtherProgram, drag, make, picture, pointer, role, wait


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
            # What was held in the picture would still be held in the next one.
            pointer("mouseup", 1)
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


def grid(*steps):
    """With the keyboard among the pages."""

    def walk(app):
        app.page(1)
        app.to_the_pages()
        for step in steps:
            step(app)

    return walk


def insert(*files):
    """Drops some files after the third page."""

    def walk(app):
        x, y, width, _ = app.place(app.page(3))
        with OtherProgram(*files) as other:
            other.hold_over(x + width // 2, y)
            pointer("mouseup", 1)
            app.select_settles(4, 5)
        app.key("shift")

    return walk


def carry(first, last, to):
    """Holds some pages over the space after another."""

    def walk(app):
        app.click_page(first)
        app.click_page(last, "shift")
        app.select_settles(*range(first, last + 1))
        x, y, _, _ = app.place(app.page(first))
        end_x, end_y, width, _ = app.place(app.page(to))
        drag((x, y - 10), (end_x + width // 2 - 12, end_y + 20))

    return walk


def edited(*steps):
    """The editor of the pages, with some things on the first one."""

    def walk(app):
        app.edit()
        for step in steps:
            step(app)

    return walk


def shapes(app):
    app.draw("rectangle", (70, 110), (230, 190))
    app.draw("ellipse", (270, 110), (430, 190))
    app.set_color("app.editor.property.fill", "app.editor.color.yellow")
    app.set_number("app.editor.property.opacity", "50")
    app.draw("arrow", (90, 330), (300, 250))


def write(app, text, at):
    app.tool("text")
    app.click_at(*at)
    wait("the text", lambda: app.focused() is not None and role(app.focused()) == "text")
    subprocess.run(["xdotool", "type", "--delay", "20", text], check=True)


def writing(app):
    write(app, "Mario Rossi", (70, 40))
    app.key("ctrl+a")


def not_written(app):
    write(app, "Mario Rossi \u65e5\u672c", (70, 40))
    said = app.text("app.editor.missing", "\u672c")
    app.find("label", said)


def several_texts(app):
    write(app, "Mario Rossi", (70, 40))
    app.key("Escape")
    write(app, "Bologna, 31/12/2026", (330, 40))
    app.key("Escape")
    # With larger text the panel is away.
    if app.is_shown("spin button", app.text("app.editor.property.size")):
        app.set_number("app.editor.property.size", "20")
    app.key("ctrl+a")


def in_a_line(app):
    app.piece("before the end")
    app.click_at(150, 194)
    wait("the line", lambda: (now := app.focused()) is not None and role(now) == "text")
    app.key("End")
    subprocess.run(["xdotool", "type", "--delay", "20", " 2027"], check=True)
    app.key(*["ctrl+shift+Left"])


def with_line(app):
    in_a_line(app)
    app.key("Escape")
    app.set_color("app.editor.property.color", "app.editor.color.red")


def with_old_image(app):
    app.click_at(150, 382)
    wait("the image of the document", app.chosen)


def its_menu(app):
    with_old_image(app)
    app.key("shift+F10")
    app.find("menu item", app.text("app.editor.command.replace-image"))


def over_the_image(app):
    """It says that the line covers something."""
    app.pull((150, 194), (200, 380))


def with_image(app):
    folder = Path(tempfile.mkdtemp())
    with Keeper() as keeper:
        keeper.give("image/png", picture(folder / "photo.png", 480, 300))
        app.key("ctrl+v")
        wait("the image", lambda: app.added())
    shutil.rmtree(folder)


def by_hand(app):
    app.draw_by_hand([(80 + 6 * n, 60 + 22 * math.sin(n / 3)) for n in range(70)])
    app.draw("highlight", (70, 160), (420, 240))


def signing(app):
    app.tool_now("signature")
    left, top, _, _ = app.bounds(app.find("image", app.text("app.editor.signature.draw")))
    app.wait_until_still(left, top, 480, 180)
    places = [(left + 90 + 4 * n, top + 90 + int(45 * math.sin(n / 4))) for n in range(70)]
    pointer("mousemove", *places[0], "mousedown", 1)
    for place in places[1:]:
        pointer("mousemove", *place)
    pointer("mouseup", 1)


def with_signature(app):
    signing(app)
    app.click("app.editor.signature.use")
    wait("the signature", lambda: app.added())
    app.tool("signature")


def saved(app):
    app.click("app.editor.unsaved.save")
    app.find("button", app.text("app.action.continue"))


def leaving(app):
    app.press(app.close_button())
    app.find("button", app.text("app.editor.unsaved.discard"))


def shapes_open(app):
    app.press(app.find("button", app.text("app.editor.tool.shapes")).getChildAtIndex(0))
    app.find("toggle button", app.text("app.editor.tool.arrow"))


def menu_open(app):
    app.click_at(150, 110, button=3)
    app.find("menu item", app.text("app.menu.cut"))


def fallen(app):
    """The second page of that document cannot be drawn."""
    name = app.text("app.editor.page-of", 1, 5)
    app.press(app.find("button", name))
    app.type(app.find("text", name), "2")
    app.key("Return")
    app.find("label", app.text("app.editor.failed-page"))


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
    mixed = gallery.make(("report", "Yearly report.pdf", 6), ("slides", "Workshop slides.pdf", 9))
    os.environ["PDFAPP_PAGE_SECONDS"] = "5"
    [torn] = gallery.make(("torn", "Old lease.pdf", 5))
    [sizes] = gallery.make(("sizes", "Mixed sizes.pdf", 14))
    [long] = gallery.make(("lease", "Long agreement.pdf", 1200))
    new = gallery.make(("slides", "New slides.pdf", 2))
    show("40-organize", tool("organize", grid(key("Home", "shift+Right", "alt+Down", "ctrl+r"))), sizes)
    show("41-dragging", tool("organize", carry(2, 4, 6)), sizes)
    show("42-files", tool("organize", grid(key("End", "alt+Up", "alt+Up"))), *mixed)
    show("43-inserted", tool("organize", insert(*new)), report)
    show("44-no-pages", tool("organize", grid(key("ctrl+a", "Delete"))), report)
    show("45-not-drawn", tool("organize"), torn)
    show("46-page-menu", tool("organize", grid(key("Home", "Right", "shift+F10"))), report)
    show(
        "47-extract",
        tool("extract", lambda app: (app.click_page(2), app.click_page(4, "shift"))),
        sizes,
    )
    show("48-rotate", tool("rotate", fill("option.rotate.pages", "2-4")), sizes)
    show("49-split", tool("split", fill("option.split.ranges", "1-3, 4-8, 11-")), report)
    show("50-split-every", tool("split", down), sizes)
    cut = key("Home", "ctrl+Right", "ctrl+Right", "ctrl+a", "ctrl+x", "ctrl+Right")
    show("51-split-keyboard", tool("split", grid(cut)), report)
    show("52-long", tool("organize", grid(key("End", "alt+Home", "End"))), long)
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
    [lease] = gallery.make(("lease", "Lease agreement.pdf", 6))
    show("60-editor", edited(), lease)
    show("61-editor-shape", edited(shapes), lease)
    show("62-editor-several", edited(shapes, key("ctrl+a")), lease)
    show("63-editor-tools", edited(shapes_open), lease)
    show("64-editor-menu", edited(shapes, menu_open), lease)
    show("65-editor-saved", edited(shapes, saved), lease)
    show("66-editor-leaving", edited(shapes, leaving), lease)
    show("67-editor-not-drawn", edited(fallen), torn)
    show("68-editor-signed", edited(shapes), signed)
    show("69-editor-window-menu", edited(shapes, key("F10")), lease)
    show("70-writing", edited(writing), lease)
    show("71-writing-not-written", edited(not_written), lease)
    show("72-editor-texts", edited(several_texts), lease)
    show("73-editor-image", edited(with_image), lease)
    show("74-editor-shortcuts", edited(shapes, key("ctrl+question")), lease)
    show("75-editor-by-hand", edited(by_hand), lease)
    show("76-editor-signing", edited(signing), lease)
    show("77-editor-signed", edited(with_signature), lease)
    [letter] = gallery.make(("letter", "Agreement.pdf", 2))
    show("80-in-a-line", edited(in_a_line), letter)
    show("81-line", edited(with_line), letter)
    show("82-old-image", edited(with_old_image), letter)
    show("83-old-image-menu", edited(its_menu), letter)
    show("84-line-over-image", edited(over_the_image), letter)
    show("30-menu", key("F10"), report)
    show("31-context", key("shift+F10"), *three)
    show("32-shortcuts", key("ctrl+question"), report)
    about = lambda app: app.press(app.find("menu item", app.text("app.menu.about", "pdfapp")))
    show("33-about", lambda app: (app.key("F10"), about(app)), report)
    gallery.close()


if __name__ == "__main__":
    main()
