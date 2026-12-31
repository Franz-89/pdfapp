"""The editor of the pages, for the driver of the app: see `uitest.py`.

What is done with the pointer is said in points of the page, as the page is seen, from its top left corner.
"""

import re
import subprocess
import time

import pyatspi

from uibasics import drag, has_state, pointer, role, wait


SHAPES = ("rectangle", "ellipse", "line", "arrow")


class Editing:
    def edit(self):
        """Chooses the tool that edits, and waits for the first page to be there."""
        name = self.text("tool.edit.name")
        self.find("list item", name)
        place = [row.name for row in self.all("list item")].index(name)
        self.key("ctrl+f")
        self.key(*["Down"] * (place + 1), "Return")
        self.sheet(1)

    def sheet(self, number):
        """The element of a page, once it is in sight. It holds what was added to it."""

        def probe():
            pages = (n for n in self.all("list") if n.name.split(" ")[1:2] == [str(number)])
            return next(pages, None)

        return wait(f"page {number}", probe)

    def on_screen(self, number, x, y, size=(595, 842)):
        """Where a point of a page is on the screen."""
        left, top, width, height = self.bounds(self.sheet(number))
        return round(left + x * width / size[0]), round(top + y * height / size[1])

    def tool(self, tool):
        """Presses the button of a tool, also when it is under the one of its group."""
        name = self.text(f"app.editor.tool.{tool}")
        if tool in SHAPES:
            shapes = self.text("app.editor.tool.shapes")

            def opened():
                buttons = [n for n in self.all("toggle button") if n.name.startswith(shapes)]
                return next(iter(buttons), None)

            self.press(wait("the button of the shapes", opened))
        self.press(self.find("toggle button", name))
        if tool in SHAPES:
            wait("the menu gone", lambda: not self.is_shown("toggle button", name))
        else:
            # GTK lets a moment pass before the click of a button pressed in this way.
            chosen = self.find("toggle button", name)
            wait(f"the tool {tool}", lambda: has_state(chosen, pyatspi.STATE_PRESSED))

    def tool_now(self, tool):
        """Presses the button of a tool that does something at once, and is not chosen after it."""
        self.press(self.find("toggle button", self.text(f"app.editor.tool.{tool}")))

    def draw(self, tool, start, end, page=1, size=(595, 842), held=()):
        """Chooses a tool and drags with it from a point of a page to another."""
        before = len(self.added())
        self.tool(tool)
        self.pull(start, end, page, size, held)
        wait(f"the {tool}", lambda: len(self.added()) == before + 1)

    def pull(self, start, end, page=1, size=(595, 842), held=()):
        """Drags with the pointer from a point of a page to another."""
        self.give_keyboard()
        for key in held:
            pointer("keydown", key)
        drag(self.on_screen(page, *start, size), self.on_screen(page, *end, size))
        pointer("mouseup", 1)
        for key in held:
            pointer("keyup", key)

    def draw_by_hand(self, points, page=1, size=(595, 842), pause=0.004):
        """A line through some points of a page. Without a pause it is quicker than the frames of the window."""
        before = len(self.added())
        self.tool("ink")
        self.give_keyboard()
        places = [self.on_screen(page, *point, size) for point in points]
        moves = [["mousemove", str(x), str(y)] + (["sleep", str(pause)] if pause else []) for x, y in places]
        command = [*moves[0], "mousedown", "1", *sum(moves[1:], []), "mouseup", "1"]
        subprocess.run(["xdotool", *command], check=True)
        wait("the line", lambda: len(self.added()) == before + 1)

    def click_at(self, x, y, page=1, size=(595, 842), button=1, times=1):
        self.give_keyboard()
        pointer("mousemove", *self.on_screen(page, x, y, size))
        pointer("click", "--repeat", times, "--delay", 60, button)

    def width(self):
        """Of the window, in pixels."""
        shell = ["xdotool", "getwindowgeometry", "--shell", self._window_id()]
        shell = subprocess.run(shell, capture_output=True, text=True, check=True).stdout
        return int(dict(line.split("=") for line in shell.splitlines())["WIDTH"])

    def point_and_click(self, node, padding=0, below=0):
        """A real click in the middle of something small: see `bounds`. GTK leaves out of the places that it
        tells the `padding` of what is around it, on the left and, with `below`, above."""
        left, top, width, height = self.bounds(node)
        self.give_keyboard()
        pointer("mousemove", left + width // 2 + padding, top + height // 2 + below, "click", 1)

    def is_piece(self, name):
        """By the name of an element, whether it is a line or an image of the document."""
        line, picture = (self.text(f"app.editor.piece.{kind}") for kind in ("line", "picture"))
        line = re.escape(line.replace("{0}", "")).replace(r"\ ", " ").rstrip()
        # Among others that say the same it has a number: "Line 2: Total".
        return re.match(line.replace(":", r"( \d+)?:"), name) is not None or name.startswith(picture)

    def added(self):
        """The elements of what was added, in the order in which they are read."""
        return [node for node in self.elements() if not self.is_piece(node.name)]

    def pieces(self):
        """The elements of the lines and images of the document."""
        return [node for node in self.elements() if self.is_piece(node.name)]

    def piece(self, words):
        """The element of the line, or of the image, with these words in its name."""

        def probe():
            return next((n for n in self.pieces() if words in n.name), None)

        return wait(f"the piece {words!r}", probe)

    def elements(self):
        found = []
        for page in self.all("list"):
            # The list of the small pictures has no number in its name.
            if any(word.isdigit() for word in page.name.split(" ")):
                page.clearCache()
                found += [n for n in page if n is not None and role(n) == "list item"]
        return found

    def names(self):
        return [node.name for node in self.added()]

    def chosen(self):
        return [n.name for n in self.elements() if has_state(n, pyatspi.STATE_SELECTED)]

    def bounds(self, node):
        """The box of an element on the screen: left, top, width, height."""
        x, y, width, height = self.place(node)
        # GTK counts the shadow of the window the wrong way round: the window itself is out of place by as
        # much, on the other side. It is a few pixels, which matter only where something is drawn.
        window = self.window.queryComponent().getExtents(pyatspi.WINDOW_COORDS)
        scale = int(self.env["GDK_SCALE"])
        left, top = (-2 * side * scale for side in (window.x, window.y))
        return x - width // 2 + left, y - height // 2 + top, width, height

    def picture_of(self, number, path):
        """What is on the screen where a page is, in a file."""
        x, y, width, height = self.bounds(self.sheet(number))
        self.save_part(path, x, y, width, height)
        return path

    def save_part(self, path, x, y, width, height):
        # What the window hides of it is not on the screen.
        crop = f"{width}x{height}+{x}+{y}"
        command = ["import", "-window", "root", "-crop", crop, "+repage", str(path)]
        subprocess.run(command, check=True)

    def page_in_sight(self, number, zoom, size, path):
        """Saves what is on the screen of a page. Gives, in pixels, the size of the whole page, where in it
        the picture starts, and how large the picture is."""

        def pane():
            return next((n for n in self.all("scroll pane") if self.has_pages(n)), None)

        x, y, width, height = self.bounds(wait("the pages", pane))
        # Without the bars that scroll.
        width, height = width - 20, height - 20
        self.wait_until_still(x, y, width, height)
        scale = int(self.env["GDK_SCALE"])
        whole = [round(side * 96 / 72 * zoom / 100 * scale) for side in size]
        left, top, _, _ = self.bounds(self.sheet(number))
        if scale > 1:
            # The accessibility tree counts in whole units, and a page starts at a pixel.
            left = x + self.first_white(x, y + height // 2, width, 1)
            top = y + self.first_white(x + width // 2, y, 1, height)
        start = [max(left, x), max(top, y)]
        end = [min(left + whole[0], x + width), min(top + whole[1], y + height)]
        part = [b - a for a, b in zip(start, end)]
        self.save_part(path, *start, *part)
        return path, (tuple(whole), (start[0] - left, start[1] - top), tuple(part))

    def first_white(self, x, y, width, height):
        """Where the sheet starts along a line of the screen: around it there is a gray."""
        crop = f"{width}x{height}+{x}+{y}"
        command = ["import", "-window", "root", "-crop", crop, "-depth", "8", "rgb:-"]
        line = subprocess.run(command, capture_output=True, check=True).stdout
        return next(i for i in range(len(line) // 3) if line[i * 3 : i * 3 + 3] == b"\xff\xff\xff")

    def has_pages(self, pane):
        inside = pane.getChildAtIndex(0)
        return inside is not None and role(inside) == "grouping"

    def wait_until_still(self, x, y, width, height):
        """The sharp pieces of the pages come one after the other. Gives what is seen then."""
        crop = f"{width}x{height}+{x}+{y}"
        command = ["import", "-window", "root", "-crop", crop, "-depth", "8", "rgb:-"]
        before, since = [None], [0.0]

        def still():
            now = subprocess.run(command, capture_output=True, check=True).stdout
            if now != before[0]:
                before[0], since[0] = now, time.monotonic()
            # Before them there is a stretched picture, which does not move either.
            return now if time.monotonic() - since[0] > 1.5 else None

        return wait("the pages to be still", still)

    def zoom_to(self, percent):
        """With the menu below the pages."""
        name = f"{percent}%"

        def button():
            return next((n for n in self.all("button") if n.name.endswith("%")), None)

        menu = wait("the button of the zoom", button)
        if menu.name != name:
            self.press(menu.getChildAtIndex(0))
            self.press(self.find("menu item", name))
            wait(f"the zoom {name}", lambda: self.is_shown("button", name))

    def panel(self, is_shown):
        """Where the window is narrow the panel is away, and a button shows it over the pages."""
        buttons = self.all("toggle button", self.text("app.editor.panel"))
        button = next((n for n in buttons if has_state(n, pyatspi.STATE_SHOWING)), None)
        if button is not None and has_state(button, pyatspi.STATE_PRESSED) != is_shown:
            self.press(button)
            wait("the panel", lambda: has_state(button, pyatspi.STATE_PRESSED) == is_shown)

    def set_number(self, key, typed):
        """Types in the field of a property, and goes back to the pages."""
        self.panel(True)
        field = self.field(key)
        self.click_on(field)
        self.wait_for_keyboard(field)
        self.key("ctrl+a")
        subprocess.run(["xdotool", "type", typed], check=True)
        self.key("Return")
        wait("the keyboard on the pages", lambda: not self.is_in(field))
        self.panel(False)

    def set_color(self, key, color):
        """Presses one of the colors of a property."""
        self.panel(True)
        colors = self.find("grouping", self.text(key))
        name = self.text(color)
        button = next(n for n in colors if n is not None and n.name == name)
        self.press(button)
        # GTK lets a moment pass before the click of a button pressed in this way.
        wait(f"the color {name!r}", lambda: has_state(button, pyatspi.STATE_PRESSED))
        self.panel(False)
