"""The pages one by one, for the driver of the app: see `uitest.py`."""

import pyatspi

from uibasics import OtherProgram, has_state, pointer, wait


class Pages:
    def page_cells(self):
        """The elements of the pages that exist now, each with its place. The grid makes only those
        near what is in sight."""
        table = self.find("table", self.text("app.group.pages"))
        table.clearCache()
        found = {}
        for node in table:
            if node is not None and node.name:
                node.clearCache()
                about = dict(pair.split(":", 1) for pair in node.getAttributes())
                found[int(about["posinset"])] = node
        return dict(sorted(found.items()))

    def page(self, place):
        """The element of the page at a place, from 1."""
        return wait(f"page {place}", lambda: self.page_cells().get(place))

    def pages(self):
        """What is said of each page, in order."""
        return [node.name for node in self.page_cells().values()]

    def settle_pages(self, *names):
        """Waits for exactly these words, in this order."""
        try:
            return wait(f"the pages {names}", lambda: self.pages() == list(names))
        except AssertionError as error:
            raise AssertionError(f"{error}: {self.pages()}") from None

    def selected_pages(self):
        cells = self.page_cells().items()
        return [place for place, node in cells if has_state(node, pyatspi.STATE_SELECTED)]

    def select_settles(self, *places):
        try:
            wait(f"{places} selected", lambda: self.selected_pages() == list(places))
        except AssertionError as error:
            raise AssertionError(f"{error}: {self.selected_pages()}") from None

    def page_with_keyboard(self):
        cells = self.page_cells().items()
        focused = [place for place, node in cells if has_state(node, pyatspi.STATE_FOCUSED)]
        return focused[0] if focused else None

    def is_in_sight(self, place):
        """The whole page at a place is over the line at the bottom."""
        _, y, _, height = self.place(self.page(place))
        _, bottom, _, _ = self.place(self.find("slider", self.text("app.pages.zoom")))
        return y + height // 2 < bottom

    def leave_and_come_back(self):
        """To another program and back, as after changing a file there."""
        with OtherProgram():
            wait("the window left", lambda: not has_state(self.window, pyatspi.STATE_ACTIVE))
        self.key("shift")
        wait("the window back", lambda: has_state(self.window, pyatspi.STATE_ACTIVE))

    def to_the_pages(self):
        self.key("ctrl+f")
        self.reach(self.find("table", self.text("app.group.pages")), "shift+Tab")

    def click_page(self, place, *held):
        """With the pointer, holding some keys."""
        x, y, _, _ = self.place(self.page(place))
        for key in held:
            pointer("keydown", key)
        pointer("mousemove", x, y - 20, "click", 1)
        for key in held:
            pointer("keyup", key)
