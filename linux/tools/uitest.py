"""Drives the app through its accessibility tree (AT-SPI), for the tests and the screenshots.

Elements are found by role and name and pressed through their actions, never at coordinates. Every
wait has a deadline and ends as soon as what it waits for is there.
"""

import json
import os
import re
import subprocess
import time
from pathlib import Path

import pyatspi

ROOT = Path(__file__).resolve().parents[2]
SHOTS = Path(os.environ["PDFAPP_SHOTS"])
BINARY = os.environ["PDFAPP_BIN"]
LOCALES = {"en": "en_US.UTF-8", "it": "it_IT.UTF-8"}
# What GLib prints when a program or a library complains.
COMPLAINT = re.compile(r"-(CRITICAL|WARNING|ERROR) \*\*|panicked at|^pdfapp: ")


def text(lang, key):
    """A text of the core, as the app must show it."""
    path = ROOT / "crates/pdfapp-core/src/texts" / f"{lang}.json"
    texts = json.loads(path.read_text(encoding="utf-8"))
    # Some texts have a variant that names this system.
    return texts.get(f"{key}@linux", texts[key])


def environment(lang="en", scheme="light", scale=1):
    env = dict(os.environ)
    env.update(
        LANG=LOCALES[lang],
        LC_ALL=LOCALES[lang],
        LANGUAGE=lang,
        GDK_SCALE=str(scale),
        # Without a desktop, this is how libadwaita is told what the system prefers.
        ADW_DEBUG_COLOR_SCHEME=f"prefer-{scheme}",
    )
    return env


def wait(what, probe, timeout=20.0):
    """The first true value of `probe`, asked until the deadline."""
    deadline = time.monotonic() + timeout
    while True:
        value = probe()
        if value:
            return value
        if time.monotonic() > deadline:
            raise AssertionError(f"timed out waiting for {what}")
        time.sleep(0.05)


def walk(node):
    yield node
    for index in range(node.childCount):
        child = node.getChildAtIndex(index)
        if child is not None:
            yield from walk(child)


def has_state(node, state):
    node.clearCache()
    return node.getState().contains(state)


def role(node):
    return node.getRoleName()


class App:
    """One run of the app."""

    def __init__(self, name="app", lang="en", scheme="light", scale=1):
        self.name = name
        SHOTS.mkdir(parents=True, exist_ok=True)
        self.log_path = SHOTS / f"{name}.log"
        with open(self.log_path, "w") as log:
            self.process = subprocess.Popen(
                [BINARY],
                env=environment(lang, scheme, scale),
                stdout=log,
                stderr=subprocess.STDOUT,
            )
        try:
            self.window = wait("the window", self._window)
        except BaseException:
            self.stop()
            raise

    def _window(self):
        if self.process.poll() is not None:
            raise AssertionError(f"the app ended with {self.process.returncode}:\n{self.log()}")
        desktop = pyatspi.Registry.getDesktop(0)
        desktop.clearCache()
        for app in desktop:
            if app is not None and app.get_process_id() == self.process.pid:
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
        def probe():
            found = subprocess.run(
                ["xdotool", "search", "--onlyvisible", "--pid", str(self.process.pid)],
                capture_output=True,
                text=True,
            )
            return found.stdout.split()[-1:]

        return wait("the window on the screen", probe)[0]

    def key(self, *keys):
        # There is no window manager to give the window the keyboard.
        subprocess.run(["xdotool", "windowfocus", "--sync", self._window_id()], check=True)
        subprocess.run(["xdotool", "key", *keys], check=True)

    def resize(self, width, height):
        window = self._window_id()
        subprocess.run(
            ["xdotool", "windowsize", "--sync", window, str(width), str(height)], check=True
        )

    def screenshot(self, name=None):
        """A picture of the window, once it has stopped changing."""
        window = self._window_id()
        path = SHOTS / f"{name or self.name}.png"

        def capture():
            return subprocess.run(
                ["import", "-window", window, "png:-"], capture_output=True, check=True
            ).stdout

        previous = [None]

        def still():
            now = capture()
            # A window that has not painted yet is a few hundred bytes of one colour.
            same = now == previous[0] and len(now) > 2000
            previous[0] = now
            time.sleep(0.2)
            return same and now

        path.write_bytes(wait("a still picture", still))
        return path

    def log(self):
        return self.log_path.read_text(errors="replace")

    def complaints(self):
        return [line for line in self.log().splitlines() if COMPLAINT.search(line)]

    def close(self):
        """Closes the window with its button and returns the exit code."""
        buttons = [
            n
            for n in walk(self.window)
            if role(n) in ("button", "push button") and n.name in ("Close", "Chiudi")
        ]
        assert buttons, f"no close button\n{self.tree()}"
        self.press(buttons[-1])
        return self.process.wait(timeout=10)

    def stop(self):
        """Ends the app whatever happened."""
        if self.process.poll() is None:
            self.process.kill()
            self.process.wait()
