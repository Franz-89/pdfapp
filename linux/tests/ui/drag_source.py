"""A window of another program, from which some files can be dragged."""

import sys

import gi

gi.require_version("Gdk", "4.0")
gi.require_version("Gtk", "4.0")
from gi.repository import Gdk, Gio, Gtk  # noqa: E402


def main():
    Gtk.init()
    files = [Gio.File.new_for_path(path) for path in sys.argv[1:]]
    label = Gtk.Label(label="Drag me")
    source = Gtk.DragSource(actions=Gdk.DragAction.COPY)
    if files:
        content = Gdk.ContentProvider.new_for_value(Gdk.FileList.new_from_list(files))
        source.connect("prepare", lambda *_: content)
        label.add_controller(source)
    window = Gtk.Window(title="Other program", child=label, decorated=False)
    window.set_default_size(200, 200)
    window.present()
    from gi.repository import GLib

    GLib.MainLoop().run()


if __name__ == "__main__":
    main()
