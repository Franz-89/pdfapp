"""A window of another program, from which some files can be dragged. It prints `begun` when a drag
begins, and `accepted` when what is under the pointer would take it."""

import sys

import gi

gi.require_version("Gdk", "4.0")
gi.require_version("Gtk", "4.0")
from gi.repository import Gdk, Gio, Gtk  # noqa: E402


def begun(_source, drag):
    print("begun", flush=True)

    def tell(drag, _property):
        if drag.get_selected_action():
            print("accepted", flush=True)

    drag.connect("notify::selected-action", tell)


def main():
    Gtk.init()
    files = [Gio.File.new_for_path(path) for path in sys.argv[1:]]
    label = Gtk.Label(label="Drag me")
    source = Gtk.DragSource(actions=Gdk.DragAction.COPY)
    if files:
        content = Gdk.ContentProvider.new_for_value(Gdk.FileList.new_from_list(files))
        source.connect("prepare", lambda *_: content)
        source.connect("drag-begin", begun)
        label.add_controller(source)
    window = Gtk.Window(title="Other program", child=label, decorated=False)
    window.set_default_size(200, 200)
    window.present()
    from gi.repository import GLib

    GLib.MainLoop().run()


if __name__ == "__main__":
    main()
