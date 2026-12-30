"""The editor of the pages, for the driver of the app: see `uitest.py`.

What is done with the pointer is said in points of the page, as the page is seen, from its top left corner.
"""

import subprocess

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
        middle_x, middle_y, width, height = self.place(self.sheet(number))
        return (
            round(middle_x - width / 2 + x * width / size[0]),
            round(middle_y - height / 2 + y * height / size[1]),
        )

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
        return x - width // 2, y - height // 2, width, height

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
