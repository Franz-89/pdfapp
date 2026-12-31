"""A program that has the clipboard, for the tests of what is copied and pasted.

It does what it reads: `take` what is there and be the one that has it, `give FORM PATH ...`,
`promise FORM` and never give it, or say the `text` or the `size` of the picture.
"""

import json
import sys

import gi

gi.require_version("Gdk", "4.0")
gi.require_version("Gtk", "4.0")
from gi.repository import Gdk, Gio, GLib, Gtk  # noqa: E402

FORMS = ("application/x-pdfapp-objects", "text/plain;charset=utf-8", "image/png")


def read(clipboard, form):
    """The bytes in one form."""
    loop, found = GLib.MainLoop(), []

    def done(clipboard, result):
        stream, _ = clipboard.read_finish(result)
        into = Gio.MemoryOutputStream.new_resizable()
        both = Gio.OutputStreamSpliceFlags.CLOSE_SOURCE | Gio.OutputStreamSpliceFlags.CLOSE_TARGET

        def all_there(into, result):
            into.splice_finish(result)
            found.append(into.steal_as_bytes())
            loop.quit()

        into.splice_async(stream, both, GLib.PRIORITY_DEFAULT, None, all_there)

    clipboard.read_async([form], GLib.PRIORITY_DEFAULT, None, done)
    loop.run()
    return found[0]


def settle(clipboard):
    """What another program has put there is known only after the events have been looked at."""
    while GLib.MainContext.default().iteration(False):
        pass
    return clipboard.get_formats()


class Promise(Gdk.ContentProvider):
    """Says that it has something in a form, and never gives it."""

    def __init__(self, form):
        super().__init__()
        self.form = form

    def do_ref_formats(self):
        return Gdk.ContentFormats.new([self.form])

    def do_write_mime_type_async(self, *_):
        pass


def main():
    Gtk.init()
    clipboard = Gdk.Display.get_default().get_clipboard()
    loop = GLib.MainLoop()

    def obey(*_):
        words = sys.stdin.readline().split()
        if not words:
            loop.quit()
            return False
        formats = settle(clipboard)
        if words[0] == "take":
            there = [form for form in FORMS if formats.contain_mime_type(form)]
            kept = [Gdk.ContentProvider.new_for_bytes(form, read(clipboard, form)) for form in there]
            clipboard.set_content(Gdk.ContentProvider.new_union(kept))
            print(" ".join(there), flush=True)
        elif words[0] == "give":
            given = []
            for form, path in zip(words[1::2], words[2::2]):
                with open(path, "rb") as file:
                    content = GLib.Bytes.new(file.read())
                given.append(Gdk.ContentProvider.new_for_bytes(form, content))
            clipboard.set_content(Gdk.ContentProvider.new_union(given))
            print("given", flush=True)
        elif words[0] == "promise":
            clipboard.set_content(Promise(words[1]))
            print("given", flush=True)
        elif words[0] == "size":
            picture = Gdk.Texture.new_from_bytes(read(clipboard, "image/png"))
            print(picture.get_width(), picture.get_height(), flush=True)
        else:
            print(json.dumps(read(clipboard, FORMS[1]).get_data().decode()), flush=True)
        return True

    # Whoever waits for an answer that does not come reads the end instead.
    GLib.timeout_add_seconds(30, loop.quit)
    GLib.io_add_watch(sys.stdin.fileno(), GLib.PRIORITY_DEFAULT, GLib.IO_IN, obey)
    loop.run()


if __name__ == "__main__":
    main()
