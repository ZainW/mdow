"""A private org.freedesktop.secrets for pkg/secrets tests. Never run on a session bus of a person.

Usage: fake_secret_service.py FOLDER [mode]
Writes the bus address to FOLDER/address once the name is owned.
"""
import os
from pathlib import Path
import sys
import time

import dbus
import dbus.mainloop.glib
import dbus.service
from gi.repository import GLib

SERVICE = "org.freedesktop.Secret.Service"
COLLECTION = "org.freedesktop.Secret.Collection"
ITEM = "org.freedesktop.Secret.Item"
PROMPT = "org.freedesktop.Secret.Prompt"
SESSION = "org.freedesktop.Secret.Session"
PROPS = "org.freedesktop.DBus.Properties"
SCHEMA = "dev.rune.Credential"
SERVICE_PATH = "/org/freedesktop/secrets"
COLLECTION_PATH = "/org/freedesktop/secrets/collection/login"
SESSION_PATH = "/org/freedesktop/secrets/session/s1"


class Properties:
    def props(self):
        return {}

    @dbus.service.method(PROPS, in_signature="ss", out_signature="v")
    def Get(self, interface, name):
        return self.props()[str(name)]

    @dbus.service.method(PROPS, in_signature="s", out_signature="a{sv}")
    def GetAll(self, interface):
        return {k: v for k, v in self.props().items()}

    @dbus.service.method(PROPS, in_signature="ssv", out_signature="")
    def Set(self, interface, name, value):
        raise dbus.exceptions.DBusException("read only", name="org.freedesktop.DBus.Error.PropertyReadOnly")


class Prompt(dbus.service.Object):
    def __init__(self, bus, path, action, dismissed=False):
        super().__init__(bus, path)
        self.action = action
        self.dismissed = dismissed
        self.pending = True

    @dbus.service.method(PROMPT, in_signature="s", out_signature="")
    def Prompt(self, window_id):
        if not self.pending:
            return
        self.pending = False
        GLib.timeout_add(10, self.finish)

    def finish(self):
        result = self.action()
        self.Completed(dbus.Boolean(self.dismissed), result)
        GLib.timeout_add(5, self.retire)
        return False

    def retire(self):
        self.remove_from_connection()
        return False

    @dbus.service.signal(PROMPT, signature="bv")
    def Completed(self, dismissed, result):
        pass


class Item(dbus.service.Object, Properties):
    def __init__(self, bus, path, service, account, secret, attrs, locked=False):
        super().__init__(bus, path)
        self.item_path = path
        self.service = service
        self.account = account
        self.secret = bytes(secret)
        self.attrs = dict(attrs)
        self.locked = locked
        self.modified = 0

    def props(self):
        return {
            "Attributes": dbus.Dictionary(self.attrs, signature="ss"),
            "Label": self.label(),
            "Locked": dbus.Boolean(self.locked or self.service.collection.locked_flag),
            "Created": dbus.UInt64(0),
            "Modified": dbus.UInt64(self.modified),
        }

    def label(self):
        return self.attrs.get("label", self.account + " @ " + self.service_name())

    def service_name(self):
        return self.attrs.get("service", "")

    @dbus.service.method(ITEM, in_signature="", out_signature="o")
    def Delete(self):
        if self.service.mode in ("delete-prompt", "delete-denied"):
            denied = self.service.mode == "delete-denied"
            path = self.service.new_prompt(lambda: dbus.ObjectPath("/"), after=None if denied else self.remove, dismissed=denied)
            return dbus.ObjectPath(path)
        self.remove()
        return dbus.ObjectPath("/")

    def remove(self):
        self.service.remove_item(self)

    @dbus.service.method(ITEM, in_signature="o", out_signature="(oayays)")
    def GetSecret(self, session):
        assert not self.locked and not self.service.collection.locked_flag
        return (dbus.ObjectPath(session), dbus.Array([], signature="y"),
                dbus.ByteArray(self.secret), "application/octet-stream")


class Collection(dbus.service.Object, Properties):
    def __init__(self, bus, service):
        super().__init__(bus, COLLECTION_PATH)
        self.service = service
        self.locked_flag = service.mode in ("locked-collection", "lock-denied", "unlock-empty", "unlock-partial", "locked-item")

    def unlock(self):
        self.locked_flag = False

    def props(self):
        return {
            "Label": "Login",
            "Locked": dbus.Boolean(self.locked_flag),
            "Created": dbus.UInt64(0),
            "Modified": dbus.UInt64(0),
            "Items": dbus.Array([dbus.ObjectPath(i.item_path) for i in self.service.items.values()], signature="o"),
        }

    @dbus.service.method(COLLECTION, in_signature="", out_signature="o")
    def Delete(self):
        return dbus.ObjectPath("/")

    def search(self, attributes):
        unlocked = []
        locked = []
        for item in self.service.find(attributes):
            if self.locked_flag or item.locked:
                locked.append(dbus.ObjectPath(item.item_path))
            else:
                unlocked.append(dbus.ObjectPath(item.item_path))
        return (dbus.Array(unlocked, signature="o"), dbus.Array(locked, signature="o"))

    @dbus.service.method(COLLECTION, in_signature="a{ss}", out_signature="aoao")
    def SearchItems(self, attributes):
        return self.search(attributes)

    @dbus.service.method(COLLECTION, in_signature="a{sv}(oayays)b", out_signature="oo")
    def CreateItem(self, properties, secret, replace):
        attrs = properties.get("org.freedesktop.Secret.Item.Attributes", {})
        attrs = {str(k): str(v) for k, v in attrs.items()}
        label = str(properties.get("org.freedesktop.Secret.Item.Label", attrs.get("service", "")))
        attrs["label"] = label
        secret_bytes = bytes(secret[2])
        existing = None
        for item in self.service.items.values():
            if (item.attrs.get("xdg:schema") == attrs.get("xdg:schema")
                    and item.attrs.get("service") == attrs.get("service")
                    and item.attrs.get("account") == attrs.get("account")):
                existing = item
                break
        if existing is not None and replace:
            existing.secret = secret_bytes
            existing.attrs = attrs
            existing.modified = self.service.clock()
            path = existing.item_path
        else:
            path = self.service.add_item(attrs, secret_bytes)
        if self.service.mode in ("create-prompt", "item-prompt"):
            prompt_path = self.service.new_prompt(lambda: dbus.ObjectPath(path))
            return (dbus.ObjectPath("/"), dbus.ObjectPath(prompt_path))
        return (dbus.ObjectPath(path), dbus.ObjectPath("/"))


class Session(dbus.service.Object):
    @dbus.service.method(SESSION, in_signature="", out_signature="")
    def Close(self):
        pass


class Service(dbus.service.Object, Properties):
    def __init__(self, bus, mode):
        super().__init__(bus, SERVICE_PATH)
        self.bus = bus
        self.mode = mode
        self.clock_value = 100
        self.items = {}
        self.next_id = 1
        self.prompt_id = 0
        self.collection = Collection(bus, self)
        self.session = Session(bus, SESSION_PATH)
        if self.mode in ("locked-collection", "lock-denied", "unlock-empty", "unlock-partial", "locked-item"):
            self.seed()
        elif self.mode == "newest":
            attrs = {"xdg:schema": SCHEMA, "service": "svc"}
            self.add_item(dict(attrs, account="old"), b"older-secret", path="/org/freedesktop/secrets/collection/login/old")
            self.add_item(dict(attrs, account="new"), b"newer-secret", path="/org/freedesktop/secrets/collection/login/new")
        elif self.mode == "duplicate":
            attrs = {"xdg:schema": SCHEMA, "service": "svc", "account": "me"}
            self.add_item(attrs, b"stale-one", path="/org/freedesktop/secrets/collection/login/one")
            self.add_item(attrs, b"stale-two", path="/org/freedesktop/secrets/collection/login/two")

    def clock(self):
        self.clock_value += 1
        return self.clock_value

    def seed(self):
        attrs = {"xdg:schema": SCHEMA, "service": "svc", "account": "me"}
        locked = self.mode == "locked-item"
        self.add_item(attrs, b"old-secret", locked, path="/org/freedesktop/secrets/collection/login/seed")
        self.add_item({"xdg:schema": SCHEMA, "service": "svc", "account": "other"}, b"other-secret", locked, path="/org/freedesktop/secrets/collection/login/other")

    def add_item(self, attrs, secret, locked=False, path=None):
        if path is None:
            path = f"{COLLECTION_PATH}/{self.next_id}"
            self.next_id += 1
        item = Item(self.bus, path, self, attrs.get("account", ""), secret, dict(attrs), locked)
        item.modified = self.clock()
        self.items[path] = item
        return path

    def remove_item(self, item):
        if item.item_path in self.items:
            del self.items[item.item_path]
        item.remove_from_connection()

    def find(self, attributes):
        query = {str(k): str(v) for k, v in attributes.items()}
        out = []
        for item in self.items.values():
            ok = True
            for k, v in query.items():
                if item.attrs.get(k) != v:
                    ok = False
                    break
            if ok:
                out.append(item)
        return out

    def new_prompt(self, action, after=None, dismissed=False):
        self.prompt_id += 1
        path = f"/org/freedesktop/secrets/prompt/p{self.prompt_id}"

        def run():
            result = action()
            if after is not None:
                after()
            return result

        Prompt(self.bus, path, run, dismissed)
        return path

    @dbus.service.method(SERVICE, in_signature="sv", out_signature="vo")
    def OpenSession(self, algorithm, input):
        if self.mode == "never-answers":
            time.sleep(1)
        if str(algorithm) != "plain":
            raise dbus.exceptions.DBusException("unsupported algorithm", name="org.freedesktop.DBus.Error.NotSupported")
        return (dbus.String(""), dbus.ObjectPath(SESSION_PATH))

    @dbus.service.method(SERVICE, in_signature="a{ss}", out_signature="aoao")
    def SearchItems(self, attributes):
        return self.collection.search(attributes)

    @dbus.service.method(SERVICE, in_signature="ao", out_signature="aoo")
    def Unlock(self, objects):
        wanted = [str(o) for o in objects]
        if self.mode == "lock-denied":
            prompt = self.new_prompt(lambda: dbus.String(""), dismissed=True)
            return (dbus.Array([], signature="o"), dbus.ObjectPath(prompt))
        if self.mode == "unlock-empty":
            return (dbus.Array([], signature="o"), dbus.ObjectPath("/"))
        if self.mode == "unlock-partial":
            prompt = self.new_prompt(lambda: dbus.Array([], signature="o"))
            return (dbus.Array([], signature="o"), dbus.ObjectPath(prompt))
        immediate = []
        locked = []
        for o in wanted:
            if o == COLLECTION_PATH:
                (locked if self.collection.locked_flag else immediate).append(o)
            elif o in self.items:
                (locked if (self.items[o].locked or self.collection.locked_flag) else immediate).append(o)
            else:
                locked.append(o)
        if not locked:
            return (dbus.Array(immediate, signature="o"), dbus.ObjectPath("/"))

        def accept():
            for o in locked:
                if o == COLLECTION_PATH:
                    self.collection.unlock()
                elif o in self.items:
                    self.items[o].locked = False
            self.collection.unlock()
            return dbus.Array([dbus.ObjectPath(o) for o in wanted], signature="o")

        prompt = self.new_prompt(accept)
        return (dbus.Array(immediate, signature="o"), dbus.ObjectPath(prompt))

    @dbus.service.method(SERVICE, in_signature="s", out_signature="o")
    def ReadAlias(self, alias):
        if str(alias) == "default" and self.mode != "no-default":
            return dbus.ObjectPath(COLLECTION_PATH)
        return dbus.ObjectPath("/")

    @dbus.service.method(SERVICE, in_signature="a{sv}s", out_signature="oo")
    def CreateCollection(self, properties, alias):
        if self.mode == "create-prompt":
            prompt = self.new_prompt(lambda: dbus.ObjectPath(COLLECTION_PATH))
            return (dbus.ObjectPath("/"), dbus.ObjectPath(prompt))
        if self.mode == "create-denied":
            prompt = self.new_prompt(lambda: dbus.String(""), dismissed=True)
            return (dbus.ObjectPath("/"), dbus.ObjectPath(prompt))
        return (dbus.ObjectPath(COLLECTION_PATH), dbus.ObjectPath("/"))

    @dbus.service.method(SERVICE, in_signature="ss", out_signature="o")
    def SetAlias(self, alias, collection):
        return dbus.ObjectPath("/")


def main():
    folder = Path(sys.argv[1])
    mode = sys.argv[2] if len(sys.argv) > 2 else "normal"
    dbus.mainloop.glib.DBusGMainLoop(set_as_default=True)
    bus = None
    for _ in range(200):
        try:
            bus = dbus.bus.BusConnection(os.environ["DBUS_SESSION_BUS_ADDRESS"])
            break
        except Exception:
            time.sleep(0.02)
    if bus is None:
        sys.exit(2)
    service = Service(bus, mode)
    if mode != "absent":
        service.name = dbus.service.BusName("org.freedesktop.secrets", bus=bus)
    (folder / "address").write_text(os.environ["DBUS_SESSION_BUS_ADDRESS"])
    loop = GLib.MainLoop()

    def finish(_source, _condition):
        loop.quit()
        return False

    GLib.io_add_watch(0, GLib.PRIORITY_DEFAULT, GLib.IO_HUP | GLib.IO_ERR, finish)
    loop.run()


if __name__ == "__main__":
    main()
