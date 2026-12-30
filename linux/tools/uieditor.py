"""The editor of the pages, for the driver of the app: see `uitest.py`.

What is done with the pointer is said in points of the page, as the page is seen, from its top left corner.
"""

import subprocess
import time

import pyatspi

from uibasics import drag, has_state, pointer, role, wait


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
        if tool in ("rectangle", "ellipse", "line", "arrow"):
            shapes = self.text("app.editor.tool.shapes")

            def opened():
                buttons = [n for n in self.all("toggle button") if n.name.startswith(shapes)]
                return next(iter(buttons), None)

            self.press(wait("the button of the shapes", opened))
        self.press(self.find("toggle button", name))
        wait("the menu gone", lambda: not self.is_shown("toggle button", name) or tool == "select")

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

    def click_at(self, x, y, page=1, size=(595, 842), button=1, times=1):
        self.give_keyboard()
        pointer("mousemove", *self.on_screen(page, x, y, size))
        pointer("click", "--repeat", times, "--delay", 60, button)

    def added(self):
        """The elements of what was added, in the order in which they are read."""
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
        return [n.name for n in self.added() if has_state(n, pyatspi.STATE_SELECTED)]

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

    def pages_in_sight(self, path):
        """What is on the screen where the pages are, without the bars that scroll."""

        def pane():
            return next((n for n in self.all("scroll pane") if self.has_pages(n)), None)

        canvas = wait("the pages", pane)
        x, y, width, height = self.bounds(canvas)
        self.wait_until_still(x, y, width - 20, height - 20)
        self.save_part(path, x, y, width - 20, height - 20)
        return path

    def has_pages(self, pane):
        inside = pane.getChildAtIndex(0)
        return inside is not None and role(inside) == "grouping"

    def wait_until_still(self, x, y, width, height):
        """The sharp pieces of the pages come one after the other."""
        crop = f"{width}x{height}+{x}+{y}"
        command = ["import", "-window", "root", "-crop", crop, "-depth", "8", "rgb:-"]
        before, since = [None], [0.0]

        def still():
            now = subprocess.run(command, capture_output=True, check=True).stdout
            if now != before[0]:
                before[0], since[0] = now, time.monotonic()
            # Before them there is a stretched picture, which does not move either.
            return time.monotonic() - since[0] > 1.5

        wait("the pages to be still", still)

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

    def set_number(self, key, typed):
        """Types in the field of a property, and goes back to the pages."""
        field = self.field(key)
        self.click_on(field)
        self.wait_for_keyboard(field)
        self.key("ctrl+a")
        subprocess.run(["xdotool", "type", typed], check=True)
        self.key("Return")
        wait("the keyboard on the pages", lambda: not self.is_in(field))

    def set_color(self, key, color):
        """Presses one of the colors of a property."""
        colors = self.find("grouping", self.text(key))
        name = self.text(color)
        self.press(next(n for n in colors if n is not None and n.name == name))
