"""A desktop that only writes down what it is asked: the file manager, the portals of Flatpak and
their choosers. It runs as a program of its own, on the bus of the tests.

    false_desktop.py LOG ANSWERS

ANSWERS is a JSON file: `files` and `folder` are what a person would choose, as URIs, `documents`
the real path of each document of the portal, `delay` how long the portal takes to say it, in
milliseconds. Each line of LOG is a call, in JSON.
"""

import json
import sys

import gi

gi.require_version("Gio", "2.0")
from gi.repository import Gio, GLib  # noqa: E402

INTERFACES = """
<node>
  <interface name="org.freedesktop.FileManager1">
    <method name="ShowItems">
      <arg type="as" direction="in"/><arg type="s" direction="in"/>
    </method>
  </interface>
  <interface name="org.freedesktop.portal.Documents">
    <method name="GetHostPaths">
      <arg type="as" direction="in"/><arg type="a{say}" direction="out"/>
    </method>
    <property name="version" type="u" access="read"/>
  </interface>
  <interface name="org.freedesktop.portal.Inhibit">
    <method name="Inhibit">
      <arg type="s" direction="in"/><arg type="u" direction="in"/>
      <arg type="a{sv}" direction="in"/><arg type="o" direction="out"/>
    </method>
    <method name="CreateMonitor">
      <arg type="s" direction="in"/><arg type="a{sv}" direction="in"/>
      <arg type="o" direction="out"/>
    </method>
    <property name="version" type="u" access="read"/>
  </interface>
  <interface name="org.freedesktop.portal.Request">
    <method name="Close"/>
  </interface>
  <interface name="org.freedesktop.portal.FileChooser">
    <method name="OpenFile">
      <arg type="s" direction="in"/><arg type="s" direction="in"/>
      <arg type="a{sv}" direction="in"/><arg type="o" direction="out"/>
    </method>
    <property name="version" type="u" access="read"/>
  </interface>
  <interface name="org.freedesktop.portal.OpenURI">
    <method name="OpenFile">
      <arg type="s" direction="in"/><arg type="h" direction="in"/>
      <arg type="a{sv}" direction="in"/><arg type="o" direction="out"/>
    </method>
    <method name="OpenDirectory">
      <arg type="s" direction="in"/><arg type="h" direction="in"/>
      <arg type="a{sv}" direction="in"/><arg type="o" direction="out"/>
    </method>
    <property name="version" type="u" access="read"/>
  </interface>
</node>
"""

NAMES = {
    "org.freedesktop.FileManager1": ("/org/freedesktop/FileManager1", ["FileManager1"]),
    "org.freedesktop.portal.Documents": (
        "/org/freedesktop/portal/documents",
        ["portal.Documents"],
    ),
    "org.freedesktop.portal.Desktop": (
        "/org/freedesktop/portal/desktop",
        ["portal.FileChooser", "portal.Inhibit", "portal.OpenURI"],
    ),
}


def main():
    log, answers = sys.argv[1:]
    node = Gio.DBusNodeInfo.new_for_xml(INTERFACES)
    bus = Gio.bus_get_sync(Gio.BusType.SESSION)

    def write(method, *details):
        with open(log, "a", encoding="utf-8") as out:
            out.write(json.dumps([method, *details]) + "\n")

    def request(sender, options, results, is_cancelled=False):
        """The answer to a question comes later, from an object made for it."""
        token = options.get("handle_token", "t")
        name = sender.lstrip(":").replace(".", "_")
        path = f"/org/freedesktop/portal/desktop/request/{name}/{token}"

        def answer():
            values = GLib.Variant("(ua{sv})", (int(is_cancelled), results))
            bus.emit_signal(sender, path, "org.freedesktop.portal.Request", "Response", values)
            return False

        # Nobody chooses in no time, and GTK 4.24 stumbles on its own dialog if they do: it is
        # still reading the folder it starts from when the dialog goes away.
        GLib.timeout_add(300, answer)
        return GLib.Variant("(o)", (path,))

    def call(_bus, sender, _path, interface, method, values, invocation):
        with open(answers, encoding="utf-8") as file:
            known = json.load(file)
        values = values.unpack()
        if method == "ShowItems":
            write(method, values[0])
            invocation.return_value(None)
        elif method == "GetHostPaths":
            write(method, values[0])
            paths = {one: known["documents"][one] for one in values[0] if one in known["documents"]}
            paths = {one: path.encode() + b"\0" for one, path in paths.items()}
            answer = GLib.Variant("(a{say})", (paths,))
            GLib.timeout_add(known["delay"], lambda: invocation.return_value(answer))
        elif interface.endswith("FileChooser"):
            is_folder = values[2].get("directory", False)
            write("ChooseFolder" if is_folder else "ChooseFiles", values[1])
            uris = [known["folder"]] if is_folder else known["files"]
            is_cancelled = known.get("cancels", False)
            # The real one gives an empty list then: GTK does not look whether there is one.
            results = {"uris": GLib.Variant("as", [] if is_cancelled else uris)}
            invocation.return_value(request(sender, values[2], results, is_cancelled))
        elif method == "Inhibit":
            write(method, values[1], values[2]["reason"])
            # It lasts until its object is closed.
            name = sender.lstrip(":").replace(".", "_")
            number = invocation.get_message().get_serial()
            path = f"/org/freedesktop/portal/desktop/inhibit/{name}/{number}"
            info = node.lookup_interface("org.freedesktop.portal.Request")
            bus.register_object(path, info, call, None, None)
            invocation.return_value(GLib.Variant("(o)", (path,)))
        elif method == "Close":
            write(method)
            invocation.return_value(None)
        elif method == "CreateMonitor":
            invocation.return_value(request(sender, values[1], {}))
        else:
            write(method)
            invocation.return_value(request(sender, values[2], {}))

    def version(*_):
        return GLib.Variant("u", 4)

    for name, (path, interfaces) in NAMES.items():
        for interface in interfaces:
            info = node.lookup_interface(f"org.freedesktop.{interface}")
            bus.register_object(path, info, call, version, None)
        Gio.bus_own_name_on_connection(bus, name, Gio.BusNameOwnerFlags.NONE, None, None)
    GLib.timeout_add(0, lambda: write("ready"))
    GLib.MainLoop().run()


if __name__ == "__main__":
    main()
