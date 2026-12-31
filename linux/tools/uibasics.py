"""What the driver of the app is made of: waiting, the elements of the accessibility tree, the
pointer."""

import itertools
import json
import signal
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

from gi.repository import GLib

ROOT = Path(__file__).resolve().parents[2]


def wait(what, probe, timeout=20.0):
    """The first true value of `probe`, asked until the deadline."""
    deadline = time.monotonic() + timeout
    while True:
        try:
            value = probe()
        except GLib.GError:
            # An element has gone while it was being looked at.
            value = None
        if value:
            return value
        if time.monotonic() > deadline:
            raise AssertionError(f"timed out waiting for {what}")
        time.sleep(0.05)


def walk(node):
    # What was read before may have changed, and nobody tells it without a main loop.
    node.clear_cache_single()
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


def pointer(*orders):
    """Moves and presses with the pointer, as xdotool says it."""
    subprocess.run(["xdotool", *map(str, orders)], check=True)


def drag(start, end):
    """Takes something with the pointer and holds it at the end: `mouseup` lets it go."""
    pointer("mousemove", *start, "mousedown", 1)
    # A drag begins after some movement, and the window under it hears of it step by step.
    for step in range(1, 11):
        there = [a + (b - a) * step // 10 for a, b in zip(start, end)]
        pointer("mousemove", *there)
        # As a hand does: movements in the same frame would be one.
        time.sleep(0.03)
    # A hand stops before letting go, and the two programs tell each other what will happen.
    time.sleep(0.2)


class OtherProgram:
    """A window beside the one of the app, from which some files can be dragged. It has the keyboard
    while it is there."""

    def __init__(self, *files):
        self.files = files

    def __enter__(self):
        program = ROOT / "linux/tests/ui/drag_source.py"
        self.said = tempfile.TemporaryFile("w+")
        command = [sys.executable, program, *self.files]
        self.process = subprocess.Popen(command, stdout=self.said)

        def window():
            command = ["xdotool", "search", "--onlyvisible", "--name", "Other program"]
            return subprocess.run(command, capture_output=True, text=True).stdout.split()

        [window] = wait("the other program", window)
        pointer("windowmove", "--sync", window, 1200, 300)
        pointer("windowfocus", "--sync", window)
        return self

    def has_said(self, word):
        self.said.seek(0)
        return word in self.said.read().split()

    def hold_over(self, x, y):
        """Drags the files to a point and holds them there, once the app would take them:
        `mouseup` lets them go."""
        pointer("mousemove", 1300, 400, "mousedown", 1)
        steps = itertools.count(1)

        def move(to, word):
            # A little further each time, until it is noticed.
            pointer("mousemove", to[0] + next(steps) % 4, to[1])
            return self.has_said(word)

        for step in range(1, 5):
            pointer("mousemove", 1300 + step * 6, 400)
        wait("the drag", lambda: move((1330, 400), "begun"))
        wait("the app to take the files", lambda: move((x, y), "accepted"))

    def __exit__(self, *_):
        self.process.kill()
        self.process.wait()
        self.said.close()


class Keeper:
    """Another program that takes what is in the clipboard, and from then on is the one that has it."""

    def __enter__(self):
        program = ROOT / "linux/tests/ui/clipboard_keeper.py"
        self.process = subprocess.Popen(
            [sys.executable, program], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True
        )
        return self

    def _ask(self, order):
        self.process.stdin.write(f"{order}\n")
        self.process.stdin.flush()
        return self.process.stdout.readline().strip()

    def take(self):
        """Gives the forms of what it took."""
        return self._ask("take").split()

    def give(self, *forms_and_files):
        """Puts the content of some files in the clipboard, each in its form: `give(form, path, ...)`."""
        order = " ".join(str(word).replace(" ", "%20") for word in forms_and_files)
        assert self._ask(f"give {order}") == "given"

    def promise(self, form):
        """Says that there is something in a form, and never gives it."""
        assert self._ask(f"promise {form}") == "given"

    def hang(self, seconds):
        """The program does nothing for some seconds, and then answers."""
        self.process.send_signal(signal.SIGSTOP)
        threading.Timer(seconds, self.process.send_signal, [signal.SIGCONT]).start()

    def size(self):
        """Of the picture in the clipboard, in pixels."""
        return tuple(int(side) for side in self._ask("size").split())

    def text(self):
        """The text in the clipboard now."""
        return json.loads(self._ask("text"))

    def __exit__(self, *_):
        self.process.kill()
        self.process.wait()
        self.process.stdin.close()
        self.process.stdout.close()
