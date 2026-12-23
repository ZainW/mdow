"""Private fixture, started inside dbus-run-session by files_tests.blood."""

import os
from pathlib import Path
import sys

import dbus
import dbus.mainloop.glib
import dbus.service
from gi.repository import GLib

CHOOSER = "org.freedesktop.portal.FileChooser"
OPEN_URI = "org.freedesktop.portal.OpenURI"
SETTINGS = "org.freedesktop.portal.Settings"
FILE_MANAGER = "org.freedesktop.FileManager1"
APPLICATION = "org.freedesktop.Application"
PORTAL_PATH = "/org/freedesktop/portal/desktop"


class Request(dbus.service.Object):
    @dbus.service.signal("org.freedesktop.portal.Request", signature="ua{sv}")
    def Response(self, code, results):
        pass


class Portal(dbus.service.Object):
    def respond(self, options, sender, code=0, uris=None):
        part = sender[1:].replace(".", "_")
        path = f"{PORTAL_PATH}/request/{part}/{options['handle_token']}"
        request = Request(self.connection, path)
        result = {} if uris is None else {"uris": dbus.Array(uris, signature="s")}
        # Deliberately early to exercise the method-reply/Response race.
        request.Response(code, result)
        request.remove_from_connection()
        return dbus.ObjectPath(path)

    @dbus.service.method(CHOOSER, in_signature="ssa{sv}", out_signature="o", sender_keyword="sender")
    def OpenFile(self, parent, title, options, sender):
        if title == "Cancel":
            return self.respond(options, sender, code=1)
        if title == "Open Folder":
            assert not parent and options["directory"]
            return self.respond(options, sender, uris=["file://localhost/fictional"])
        assert parent == "wayland:fixture" and title == "Open"
        assert bytes(options["current_folder"]) == b"/fictional\0"
        name, patterns = options["filters"][0]
        assert name == "Documents" and patterns == [(0, "*.md"), (0, "*.html")]
        return self.respond(options, sender, uris=["file:///fictional/one%20file.md"])

    @dbus.service.method(CHOOSER, in_signature="ssa{sv}", out_signature="o", sender_keyword="sender")
    def SaveFile(self, parent, title, options, sender):
        assert not parent and title == "Save"
        assert options["current_name"] == "notes.md"
        return self.respond(options, sender, uris=["file:///fictional/notes.md"])

    @dbus.service.method(OPEN_URI, in_signature="ssa{sv}", out_signature="o", sender_keyword="sender")
    def OpenURI(self, parent, uri, options, sender):
        assert not parent and uri == "https://example.invalid/guide"
        return self.respond(options, sender)

    @dbus.service.method(SETTINGS, in_signature="as", out_signature="a{sa{sv}}")
    def ReadAll(self, namespaces):
        assert "org.freedesktop.appearance" in namespaces
        # Dark now, and light soon after.
        GLib.timeout_add(100, self.go_light)
        return {"org.freedesktop.appearance": {"color-scheme": dbus.UInt32(1), "reduced-motion": dbus.UInt32(1)}}

    @dbus.service.signal(SETTINGS, signature="ssv")
    def SettingChanged(self, namespace, key, value):
        pass

    def go_light(self):
        self.SettingChanged("org.freedesktop.appearance", "color-scheme", dbus.UInt32(2))
        return False


class Files(dbus.service.Object):
    @dbus.service.method(FILE_MANAGER, in_signature="ass", out_signature="")
    def ShowItems(self, uris, startup_id):
        assert not startup_id and uris == ["file:///fictional/a%20%23%2B.md"]


class Instance(dbus.service.Object):
    def __init__(self, bus, path, marker):
        super().__init__(bus, path)
        self.marker = marker

    @dbus.service.method(APPLICATION, in_signature="a{sv}", out_signature="")
    def Activate(self, platform_data):
        assert platform_data["mdow-arguments"] == ["--new-window", "a b.md"]
        assert platform_data["mdow-working-directory"] == "/fictional/launch"
        assert platform_data["activation-token"] == "fake-token"
        self.marker.write_text("handed over")


def main():
    folder = Path(sys.argv[1])
    dbus.mainloop.glib.DBusGMainLoop(set_as_default=True)
    bus = dbus.bus.BusConnection(os.environ["DBUS_SESSION_BUS_ADDRESS"])
    portal = Portal(dbus.service.BusName("org.freedesktop.portal.Desktop", bus=bus), PORTAL_PATH)
    files = Files(dbus.service.BusName(FILE_MANAGER, bus=bus), "/org/freedesktop/FileManager1")
    app = Instance(dbus.service.BusName("com.example.Existing", bus=bus), "/com/example/Existing", folder / "handover")
    (folder / "address.tmp").write_text(os.environ["DBUS_SESSION_BUS_ADDRESS"])
    (folder / "address.tmp").rename(folder / "address")
    loop = GLib.MainLoop()

    def finish(_source, _condition):
        loop.quit()
        return False

    GLib.io_add_watch(0, GLib.PRIORITY_DEFAULT, GLib.IO_HUP | GLib.IO_ERR, finish)
    loop.run()
    portal.remove_from_connection()
    files.remove_from_connection()
    app.remove_from_connection()


if __name__ == "__main__":
    main()
