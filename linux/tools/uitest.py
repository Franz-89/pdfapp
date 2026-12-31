"""Drives the app through its accessibility tree (AT-SPI), for the tests and the screenshots.

Elements are found by role and name and pressed through their actions, never at coordinates. Every
wait has a deadline and ends as soon as what it waits for is there.
"""

import json
import os
import re
import shutil
import subprocess
import struct
import tempfile
import time
import unittest
import zlib
from pathlib import Path

import pyatspi

# The first ones are for the tests, which take everything from here.
from uibasics import (  # noqa: F401
    ROOT,
    Keeper,
    OtherProgram,
    drag,
    has_state,
    pointer,
    role,
    wait,
    walk,
)
from uieditor import Editing
from uipages import Pages

SHOTS = Path(os.environ["PDFAPP_SHOTS"])
BINARY = os.environ["PDFAPP_BIN"]
PAPERS = os.environ["PDFAPP_PAPERS"]
LOCALES = {"en": "en_US.UTF-8", "it": "it_IT.UTF-8"}
# What GLib prints when a program or a library complains.
# GDK says this by itself on X11 without a compositor, when a menu goes away.
EXPECTED = "gdk_frame_timings_submitted() called on submitted frame"
COMPLAINT = re.compile(r"-(CRITICAL|WARNING|ERROR) \*\*|panicked at|^pdfapp: ")


def text(lang, key):
    """A text of the core, as the app must show it."""
    path = ROOT / "crates/pdfapp-core/src/texts" / f"{lang}.json"
    texts = json.loads(path.read_text(encoding="utf-8"))
    # Some texts have a variant that names this system.
    return texts.get(f"{key}@linux", texts[key])


def words(lang, key, *values):
    """A text of the core with its values."""
    filled = text(lang, key)
    for place, value in enumerate(values):
        filled = filled.replace(f"{{{place}}}", str(value))
    return filled


def make(kind, path, pages=3):
    """A PDF: see `linux/examples/papers.rs` for the kinds."""
    subprocess.run([PAPERS, "make", kind, os.fsencode(path), str(pages)], check=True)
    return Path(path)


def picture(path, width=640, height=400):
    """A PNG of some mountains."""
    rows = bytearray()
    for y in range(height):
        rows.append(0)
        for x in range(width):
            is_near = y > height * 0.55 + abs(x - width * 0.35) * 0.5
            is_far = y > height * 0.40 + abs(x - width * 0.75) * 0.6
            sky = (90 + y // 4, 120 + y // 5, 190)
            rows += bytes((44, 58, 92) if is_near else (62, 82, 124) if is_far else sky)
    head = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)

    def chunk(kind, data):
        checksum = zlib.crc32(kind + data)
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", checksum)

    parts = chunk(b"IHDR", head) + chunk(b"IDAT", zlib.compress(bytes(rows))) + chunk(b"IEND", b"")
    path = Path(path)
    path.write_bytes(b"\x89PNG\r\n\x1a\n" + parts)
    return path


def read(path, password=None):
    """The pages of a PDF, each with its label and its rotation. Fails if it is not a good one."""
    command = [PAPERS, "read", os.fsencode(path), *([password] if password else [])]
    done = subprocess.run(command, capture_output=True, text=True)
    assert done.returncode == 0, done.stderr
    return done.stdout.splitlines()


def environment(lang="en", scheme="light", scale=1, text_scale=1, contrast=False, home=None):
    env = dict(os.environ)
    # The habits of one run are not those of the next.
    env["XDG_CONFIG_HOME"] = str(Path(home or env["XDG_RUNTIME_DIR"]) / "config")
    # This is where a program without a desktop finds the size of the text.
    resources = ["-f", "RESOURCE_MANAGER", "8s", "-set", "RESOURCE_MANAGER"]
    dpi = f"Xft.dpi:\t{int(96 * text_scale)}\n"
    subprocess.run(["xprop", "-root", *resources, dpi], check=True)
    if contrast:
        env["ADW_DEBUG_HIGH_CONTRAST"] = "1"
    env.update(
        LANG=LOCALES[lang],
        LC_ALL=LOCALES[lang],
        LANGUAGE=lang,
        GDK_SCALE=str(scale),
        # Without a desktop, this is how libadwaita is told what the system prefers.
        ADW_DEBUG_COLOR_SCHEME=f"prefer-{scheme}",
    )
    return env


class Case(unittest.TestCase):
    """A test with a folder of its own, which is checked at the end."""

    def setUp(self):
        self.folder = Path(tempfile.mkdtemp(prefix="pdfapp-files-"))
        self.addCleanup(shutil.rmtree, self.folder, ignore_errors=True)

    def open(self, *files, name="", **options):
        name = "-".join(part for part in (self.id().rsplit(".", 1)[-1], name) if part)
        app = App(name, files, **options)
        self.addCleanup(app.stop)
        # The pictures stay, whether the test passes or not.
        self.addCleanup(lambda: app.process.poll() is None and app.screenshot())
        return app

    def give_up_pages_soon(self):
        """A page that cannot be drawn is given up after some seconds, and not after a minute."""
        os.environ["PDFAPP_PAGE_SECONDS"] = "5"
        self.addCleanup(os.environ.pop, "PDFAPP_PAGE_SECONDS")

    def make(self, kind, name, pages=3):
        return make(kind, self.folder / name, pages)

    def preloaded(self, source):
        """The environment that loads a C file of the tests before the libraries."""
        library = self.folder.with_suffix(".so")
        self.addCleanup(library.unlink)
        command = ["gcc", "-shared", "-fPIC", "-o", library, ROOT / "linux/tests/ui" / source]
        subprocess.run(command, check=True)
        return {"LD_PRELOAD": str(library)}

    def files(self):
        """What is in the folder, also what is hidden."""
        return sorted(path.name for path in self.folder.rglob("*"))

    def assertQuiet(self, app):
        self.assertEqual(app.complaints(), [])


class App(Pages, Editing):
    """One run of the app."""

    # A program that only asks for the app to be started ends with this, and the app stays.
    may_end_with = None

    def __init__(self, name="app", files=(), extra=None, **looks):
        self.name = name
        self.window_id = None
        self.lang = looks.get("lang", "en")
        self.home = tempfile.mkdtemp(prefix="pdfapp-ui-")
        self.env = {**environment(home=self.home, **looks), **(extra or {})}
        SHOTS.mkdir(parents=True, exist_ok=True)
        self.log_path = SHOTS / f"{name}.log"
        with open(self.log_path, "w") as log:
            self.process = subprocess.Popen(
                self.command(files),
                env=self.env,
                stdout=log,
                stderr=subprocess.STDOUT,
            )
        try:
            self.window = wait("the window", self._window)
            self._window_id()
        except BaseException:
            self.stop()
            raise

    # The package runs the app through other programs: its tests change these three.
    def command(self, files):
        return [BINARY, *map(os.fsencode, files)]

    def is_ours(self, app):
        return app.get_process_id() == self.process.pid

    def search(self):
        """How `xdotool` finds the window."""
        return ["--pid", str(self.process.pid)]

    def _window(self):
        if self.process.poll() not in (None, self.may_end_with):
            raise AssertionError(f"the app ended with {self.process.returncode}:\n{self.log()}")
        desktop = pyatspi.Registry.getDesktop(0)
        desktop.clearCache()
        for app in desktop:
            if app is not None and self.is_ours(app):
                return next((child for child in app if child is not None), None)
        return None

    def windows(self):
        self.window.parent.clearCache()
        return self.window.parent.childCount

    def all(self, wanted_role, name=None):
        return [
            node
            for node in walk(self.window)
            if role(node) == wanted_role and (name is None or node.name == name)
        ]

    def find(self, wanted_role, name=None, timeout=10.0):
        """The element with this role and name, once it shows."""

        def probe():
            return next(
                (n for n in self.all(wanted_role, name) if has_state(n, pyatspi.STATE_SHOWING)),
                None,
            )

        try:
            return wait(f"{wanted_role} {name!r}", probe, timeout)
        except AssertionError as error:
            raise AssertionError(f"{error}\n{self.tree()}") from None

    # ------------------------------------------------------- what a person does and sees

    def text(self, key, *values):
        return words(self.lang, key, *values)

    def documents(self):
        """What is said of each document on the desk, in order."""
        table = next(iter(self.all("table", self.text("app.desk"))), None)
        if table is None:
            return []
        table.clearCache()
        # The grid keeps some cells ready with nothing in them.
        return [node.name for node in table if node is not None and node.name]

    def settle(self, *names):
        """Waits for these documents, in this order, with something known of each."""

        def probe():
            now = self.documents()
            known = [name for name in now if ", " in name]
            if len(known) != len(now) or not now:
                return False
            matching = len(names) == len(now) and all(n in d for n, d in zip(names, now))
            return now if matching or not names else False

        try:
            return wait(f"the documents {names}", probe)
        except AssertionError as error:
            raise AssertionError(f"{error}: {self.documents()}\n{self.tree()}") from None

    def button(self, key, *values, timeout=10.0):
        """The button with this text, once it can be pressed."""
        name = self.text(key, *values)

        def probe():
            found = self.all("button", name)
            return next((n for n in found if has_state(n, pyatspi.STATE_SENSITIVE)), None)

        try:
            return wait(f"the button {name!r}", probe, timeout)
        except AssertionError as error:
            raise AssertionError(f"{error}\n{self.tree()}") from None

    def click(self, key, *values):
        self.press(self.button(key, *values))

    def choose(self, tool):
        """Chooses a tool by its identifier, from the list with the keyboard."""
        name = self.text(f"tool.{tool}.name")
        self.find("list item", name)
        place = [row.name for row in self.all("list item")].index(name)
        self.key("ctrl+f")
        self.key(*["Down"] * (place + 1), "Return")
        self.find("heading", name)

    def field(self, key):
        """Where something is typed, by the text of its name."""

        def probe():
            fields = (n for n in walk(self.window) if n.name == self.text(key))
            return next((n for n in fields if has_state(n, pyatspi.STATE_EDITABLE)), None)

        try:
            return wait(f"the field {key}", probe)
        except AssertionError as error:
            raise AssertionError(f"{error}\n{self.tree()}") from None

    def type(self, node, typed):
        """Writes in a field, in the place of what it holds."""
        node.queryEditableText().setTextContents(typed)

    def cells(self):
        """The elements of the documents on the desk, in order."""
        table = self.find("table", self.text("app.desk"))
        return [node for node in table if node is not None and node.name]

    def is_shown(self, wanted_role, name):
        def answer():
            found = self.all(wanted_role, name)
            # In a list, because "no" is an answer too. Something else can go away while it is looked at.
            return [any(has_state(node, pyatspi.STATE_SHOWING) for node in found)]

        return wait(f"an answer about {name!r}", answer)[0]

    def can_press(self, key):
        buttons = self.all("button", self.text(key))
        return any(has_state(button, pyatspi.STATE_SENSITIVE) for button in buttons)

    def reach(self, wanted, key="Tab", steps=20):
        """Takes the keyboard to an element, or inside it, one step after the other."""

        for _ in range(steps):
            if self.is_in(wanted):
                return
            before = self.focused()
            self.key(key)
            wait("the keyboard to move", lambda: self.focused() not in (None, before))
        raise AssertionError(f"the keyboard does not reach {wanted.name!r}\n{self.tree()}")

    def is_in(self, wanted):
        """The keyboard is on an element or inside it."""
        node = self.focused()
        while node is not None and node != wanted:
            node = node.parent if role(node) != "frame" else None
        return node is not None

    def wait_for_keyboard(self, wanted):
        try:
            wait(f"the keyboard on {wanted.name!r}", lambda: self.is_in(wanted), 10.0)
        except AssertionError as error:
            focus = self.focused()
            now = focus and (role(focus), focus.name)
            raise AssertionError(f"{error}: it is on {now}\n{self.tree()}") from None

    def click_on(self, node, *held):
        """A real click, with some keys held down."""
        x, y, _, _ = self.place(node)
        self.give_keyboard()
        pointer("mousemove", x, y)
        for key in held:
            pointer("keydown", key)
        pointer("click", 1)
        for key in held:
            pointer("keyup", key)

    def selected(self):
        cells = self.cells()
        return [has_state(cell, pyatspi.STATE_SELECTED) for cell in cells]

    def to_the_desk(self):
        """Takes the keyboard to the documents, going back from the search."""
        self.key("ctrl+f")
        self.reach(self.find("table", self.text("app.desk")), "shift+Tab")

    def answer(self, password):
        """Answers the question about a password."""
        self.type(self.field("app.password"), password)
        self.click("app.password.open")

    def start(self, tool):
        """Presses the button that starts, and waits for the results."""
        self.click(f"tool.{tool}.name")

    def result(self, outcome="done"):
        self.find("heading", self.text(f"app.result.{outcome}"), timeout=60)

    # -----------------------------------------------------------------------------------------


    def press(self, node):
        action = node.queryAction()
        assert action.nActions > 0, f"{role(node)} {node.name!r} has nothing to press"
        action.doAction(0)

    def read(self, node):
        """The text of an element: what it holds if it holds text, or its name."""
        node.clearCache()
        try:
            content = node.queryText()
        except NotImplementedError:
            return node.name
        return content.getText(0, content.characterCount) or node.name

    def focused(self):
        return next((n for n in walk(self.window) if has_state(n, pyatspi.STATE_FOCUSED)), None)

    def tree(self):
        def depth(node):
            count = 0
            while node is not None and node != self.window:
                node, count = node.parent, count + 1
            return count

        return "\n".join(f"{'  ' * depth(n)}{role(n)} {n.name!r}" for n in walk(self.window))

    def _window_id(self):
        # The first one is that of the app: the menus come later.
        self.window_id = self.window_id or self._find_window_id()
        return self.window_id

    def _find_window_id(self):
        def probe():
            found = subprocess.run(
                ["xdotool", "search", "--onlyvisible", *self.search()],
                capture_output=True,
                text=True,
            )
            return found.stdout.split()[-1:]

        return wait("the window on the screen", probe)[0]

    def give_keyboard(self):
        # There is no window manager to do it.
        subprocess.run(["xdotool", "windowfocus", "--sync", self._window_id()], check=True)

    def key(self, *keys):
        self.give_keyboard()
        subprocess.run(["xdotool", "key", *keys], check=True)

    def place(self, node):
        """The middle of an element on the screen. Only for what is done with the pointer."""
        node.clearCache()
        inside = node.queryComponent().getExtents(pyatspi.WINDOW_COORDS)
        shell = ["xdotool", "getwindowgeometry", "--shell", self._window_id()]
        shell = subprocess.run(shell, capture_output=True, text=True, check=True).stdout
        side = dict(line.split("=") for line in shell.splitlines())
        scale = int(self.env["GDK_SCALE"])
        width, height = inside.width * scale, inside.height * scale
        x = int(side["X"]) + inside.x * scale + width // 2
        y = int(side["Y"]) + inside.y * scale + height // 2
        return x, y, width, height

    def color(self, node):
        """What is on the screen in the middle of an element."""
        x, y, _, _ = self.place(node)
        command = ["import", "-window", "root", "-crop", f"1x1+{x}+{y}", "-depth", "8", "rgb:-"]
        return tuple(subprocess.run(command, capture_output=True, check=True).stdout[:3])

    def has_ink(self, node):
        """Something can be seen in an element: words of the color behind them cannot."""
        x, y, width, height = self.place(node)
        crop = f"{width}x{height}+{x - width // 2}+{y - height // 2}"
        command = ["import", "-window", "root", "-crop", crop, "-depth", "8", "gray:-"]
        shades = subprocess.run(command, capture_output=True, check=True).stdout
        return max(shades) - min(shades) > 100

    def resize(self, width, height):
        window = self._window_id()
        subprocess.run(
            ["xdotool", "windowsize", "--sync", window, str(width), str(height)], check=True
        )

    def screenshot(self, name=None, is_still=True):
        """A picture of the window, once it has stopped changing if it is going to."""
        window = self._window_id()
        path = SHOTS / f"{name or self.name}.png"
        # From the whole screen: the menus are windows of their own.
        shell = ["xdotool", "getwindowgeometry", "--shell", window]
        shell = subprocess.run(shell, capture_output=True, text=True, check=True).stdout
        side = dict(line.split("=") for line in shell.splitlines())
        place = f"{side['WIDTH']}x{side['HEIGHT']}+{side['X']}+{side['Y']}"

        def capture():
            return subprocess.run(
                ["import", "-window", "root", "-crop", place, "+repage", "png:-"],
                capture_output=True,
                check=True,
            ).stdout

        previous = [None]

        def still():
            now = capture()
            # A window that has not painted yet is a few hundred bytes of one colour.
            same = now == previous[0] and len(now) > 2000
            previous[0] = now
            time.sleep(0.2)
            return same and now

        path.write_bytes(wait("a still picture", still) if is_still else capture())
        return path

    def log(self):
        return self.log_path.read_text(errors="replace")

    def complaints(self):
        lines = (line for line in self.log().splitlines() if EXPECTED not in line)
        return [line for line in lines if COMPLAINT.search(line)]

    def close(self):
        """Closes the window with its button and returns the exit code."""
        self.press(self.close_button())
        return self.process.wait(timeout=20)

    def close_button(self):
        buttons = [
            n
            for n in walk(self.window)
            if role(n) in ("button", "push button") and n.name in ("Close", "Chiudi")
        ]
        assert buttons, f"no close button\n{self.tree()}"
        return buttons[-1]

    def stop(self):
        """Ends the app whatever happened."""
        if self.process.poll() is None:
            self.process.kill()
            self.process.wait()
        shutil.rmtree(self.home, ignore_errors=True)
