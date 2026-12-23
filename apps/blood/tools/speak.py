#!/usr/bin/env python3
"""What a screen reader gets from the app, on a desktop of its own that yours doesn't notice.

  python3 -I tools/speak.py                        every scenario on this build
  python3 -I tools/speak.py --app rust find menu   two of them on the Rust release
  python3 -I tools/speak.py --compare              both, and where they differ
  python3 -I tools/speak.py --compare --cost       what each does while someone listens; --silent: while nobody does

It starts a session bus, an accessibility bus and a headless sway, runs the app in them with
folders of its own, and asks through Atspi, as Orca does: the tree, texts, actions, events. Each
scenario's answers go to OUT/<app>/<scenario>.txt.
"""

import argparse
import difflib
import os
from pathlib import Path
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import time

HERE = Path(__file__).resolve().parents[1]
CACHE = Path.home() / ".cache/mdow-blood-parity"
APPS = {"rust": CACHE / "rust-target/release/mdow", "blood": HERE / "bin/mdow"}
DOCS = HERE / "parity/docs"
BUS = """<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig><type>session</type><listen>unix:dir={0}</listen><servicedir>{0}/services</servicedir>
<policy context="default"><allow send_destination="*" eavesdrop="true"/><allow eavesdrop="true"/><allow own="*"/></policy>
</busconfig>"""


# ---------------------------------------------------------------- outside: the desktop

def outside(args, app, scenarios):
    """These scenarios on one app, in a session of their own."""
    work = Path(tempfile.mkdtemp(prefix="mdow-speak."))
    try:
        for d in ["run", "config", "data", "cache", "state", "services"]:
            (work / d).mkdir(mode=0o700)
        (work / "bus.conf").write_text(BUS.format(work))
        (work / "services/org.a11y.Bus.service").write_text(
            "[D-BUS Service]\nName=org.a11y.Bus\nExec=/usr/lib/at-spi-bus-launcher\n")
        (work / "sway.cfg").write_text("output HEADLESS-1 resolution 2360x1600 scale 2\n"
                                       "default_border none\nfocus_on_window_activation focus\n")
        env = {k: v for k, v in os.environ.items() if k not in
               {"WAYLAND_DISPLAY", "DISPLAY", "SWAYSOCK", "HYPRLAND_INSTANCE_SIGNATURE", "DBUS_SESSION_BUS_ADDRESS",
                "AT_SPI_BUS_ADDRESS", "OPENCODE_PASSWORD"}}
        env.update(XDG_RUNTIME_DIR=str(work / "run"), XDG_CONFIG_HOME=str(work / "config"), XDG_DATA_HOME=str(work / "data"),
                   XDG_CACHE_HOME=str(work / "cache"), XDG_STATE_HOME=str(work / "state"),
                   # The bus launcher keeps its switch in GSettings: in memory, not in yours.
                   GSETTINGS_BACKEND="memory",
                   # dbus-broker would have systemd start the registry: that's the user's.
                   ATSPI_DBUS_IMPLEMENTATION="dbus-daemon", WLR_BACKENDS="headless", WLR_LIBINPUT_NO_DEVICES="1",
                   LD_LIBRARY_PATH=str(HERE / "bin/lib"), NO_AT_BRIDGE="1", MDOW_SPEAK_WORK=str(work))
        return subprocess.run(["dbus-run-session", f"--config-file={work}/bus.conf", "--", sys.executable, "-I",
                               __file__, "--inside", *sys.argv[1:], "--app", app, "--only", *scenarios], env=env, timeout=args.timeout).returncode
    finally:
        shutil.rmtree(work, ignore_errors=True)


# ---------------------------------------------------------------- inside: the reader

def number(x):
    return f"{x:g}" if abs(x) < 1e300 else ("max" if x > 0 else "min")


class Reader:
    """One app started, asked and listened to."""

    def __init__(self, app, binary, files, out, extra=()):
        import gi
        gi.require_version("Atspi", "2.0")
        from gi.repository import Atspi, Gio, GLib
        self.Atspi, self.GLib, self.Gio = Atspi, GLib, Gio
        self.out, self.events = out, []
        self.listener = Atspi.EventListener.new(self.heard)
        for kind in ["object", "window", "document", "focus"]:
            self.listener.register(kind)
        env = dict(os.environ)
        self.log = open(out.name + ".log", "w")
        self.process = subprocess.Popen([binary, *extra, *files], cwd=DOCS, env=env, stdout=self.log, stderr=self.log)
        self.app = self.wait_for(self.find_app)
        self.wait_for(lambda: self.app.get_child_count() and self.windows()[0].get_child_count())
        self.pump(1.5)

    def find_app(self):
        desktop = self.Atspi.get_desktop(0)
        for i in range(desktop.get_child_count()):
            child = desktop.get_child_at_index(i)
            if child and child.get_process_id() == self.process.pid:
                child.set_cache_mask(self.Atspi.Cache.NONE)
                return child
        return None

    def windows(self):
        return [self.app.get_child_at_index(i) for i in range(self.app.get_child_count())]

    def pump(self, seconds):
        """Lets events in for this long."""
        context = self.GLib.MainContext.default()
        until = time.monotonic() + seconds
        while time.monotonic() < until:
            if not context.iteration(False):
                time.sleep(0.005)

    def wait_for(self, what, seconds=30):
        until = time.monotonic() + seconds
        while time.monotonic() < until:
            if self.process.poll() is not None:
                raise RuntimeError(f"the app ended with {self.process.returncode}")
            try:
                found = what()
            except self.GLib.Error:
                found = None
            if found:
                return found
            self.pump(0.1)
        raise TimeoutError("nothing came of it")

    def heard(self, event):
        try:
            source = event.source
            if source is None or source.get_process_id() != self.process.pid:
                return
            try:
                who = f"{source.get_role_name()} {source.get_name()[:60]!r}"
            except self.GLib.Error:
                who = "(gone)"
            what = event.any_data
            if isinstance(what, self.Atspi.Accessible):
                try:
                    what = f"<{what.get_role_name()} {what.get_name()[:60]!r}>"
                except self.GLib.Error:
                    what = "<gone>"
            elif isinstance(what, str):
                what = repr(what[:80])
            else:
                what = ""
            self.events.append(f"{event.type} {event.detail1} {event.detail2} {what} from {who}".replace("  ", " "))
        except self.GLib.Error as why:
            self.events.append(f"{event.type} (failed: {why.message})")

    def say(self, text=""):
        self.out.write(text + "\n")
        self.out.flush()

    def told(self, title, skip=("object:bounds-changed",)):
        """The events since the last time."""
        self.say(f"\n== events: {title}")
        quiet = {}
        for e in self.events:
            kind = e.split(" ")[0]
            if kind.startswith(skip):
                quiet[kind] = quiet.get(kind, 0) + 1
            else:
                self.say("  " + e)
        for kind, n in quiet.items():
            self.say(f"  ({n} x {kind})")
        self.events.clear()

    # What one object says of itself, in one line.
    def line(self, node, where=True):
        A = self.Atspi
        states = node.get_state_set()
        shown = [s.value_nick for s in states.get_states()
                 if s.value_nick not in {"visible", "showing", "sensitive", "enabled"}]
        for wanted in ["visible", "showing", "enabled"]:
            if not states.contains(getattr(A.StateType, wanted.upper())):
                shown.append("not-" + wanted)
        parts = [node.get_role_name(), repr(node.get_name())]
        if shown:
            parts.append("[" + " ".join(shown) + "]")
        if node.get_description():
            parts.append(f"description={node.get_description()!r}")
        attributes = node.get_attributes() or {}
        if attributes:
            parts.append("{" + ", ".join(f"{k}={v}" for k, v in sorted(attributes.items())) + "}")
        faces = [f for f in node.get_interfaces() if f not in {"Accessible", "Component"}]
        if faces:
            parts.append("(" + " ".join(sorted(faces)) + ")")
        if "Component" in node.get_interfaces() and where:
            r = node.get_extents(A.CoordType.WINDOW)
            parts.append(f"@{r.x},{r.y},{r.width}x{r.height}")
        if "Action" in faces:
            parts.append("actions=" + ",".join(
                node.get_action_name(i) + (f"<{node.get_key_binding(i)}>" if node.get_key_binding(i) else "")
                for i in range(node.get_n_actions())))
        if "Value" in faces:
            parts.append(f"value={number(node.get_current_value())} of {number(node.get_minimum_value())}"
                         f"..{number(node.get_maximum_value())} by {number(node.get_minimum_increment())}")
        if "Text" in faces:
            n = node.get_character_count()
            whole = A.Text.get_text(node, 0, n)
            parts.append(f"text[{n}, caret {node.get_caret_offset()}]={whole[:160]!r}" + ("…" if n > 160 else ""))
            if A.Text.get_n_selections(node):
                chosen = A.Text.get_selection(node, 0)
                parts.append(f"selection={chosen.start_offset}..{chosen.end_offset}")
        if "Hypertext" in faces:
            links = [node.get_link(i) for i in range(node.get_n_links())]
            parts.append("links=" + ", ".join(f"{l.get_start_index()}..{l.get_end_index()}" for l in map(self.link, links) if l))
        if "Hyperlink" in faces:
            link = self.link(node.get_hyperlink())
            if link:
                parts.append(f"uri={link.get_uri(0)!r} span={link.get_start_index()}..{link.get_end_index()}")
        if "Table" in faces:
            parts.append(f"table={node.get_n_rows()}x{node.get_n_columns()}")
        if "TableCell" in faces:
            _, row, column = A.TableCell.get_position(node)
            heads = [h.get_name() or self.words(h) for h in node.get_column_header_cells()]
            parts.append(f"cell={row},{column} under={heads}")
        if "Selection" in faces:
            n = node.get_n_selected_children()
            parts.append(f"selected={[node.get_selected_child(i).get_name() for i in range(n)]}")
        for relation in node.get_relation_set():
            parts.append(f"{relation.get_relation_type().value_nick}->"
                         f"{[relation.get_target(i).get_name() for i in range(relation.get_n_targets())]}")
        return " ".join(parts)

    def link(self, it):
        """libatspi hands out the object it already has at a link's path, which may be of the other type."""
        return it.get_hyperlink() if it and not hasattr(it, "get_start_index") else it

    def words(self, node):
        if "Text" in node.get_interfaces():
            return self.Atspi.Text.get_text(node, 0, -1)
        return " ".join(filter(None, (self.words(node.get_child_at_index(i)) for i in range(node.get_child_count()))))

    def walk(self, node, depth=0):
        try:
            self.say("  " * depth + self.line(node))
            count = node.get_child_count()
            children = [node.get_child_at_index(i) for i in range(count)]
        except self.GLib.Error as why:
            self.say("  " * depth + f"(failed: {why.message})")
            return
        for i, child in enumerate(children):
            if child is None:
                self.say("  " * (depth + 1) + "(nothing)")
                continue
            if child.get_index_in_parent() != i:
                self.say("  " * (depth + 1) + f"(says it's child {child.get_index_in_parent()}, not {i})")
            self.walk(child, depth + 1)

    def tree(self, title, node=None):
        self.say(f"\n== tree: {title}")
        for w in [node] if node else self.windows():
            self.walk(w)

    def every(self, node=None):
        for w in [node] if node else self.windows():
            yield w
            for i in range(w.get_child_count()):
                child = w.get_child_at_index(i)
                if child:
                    yield from self.every(child)

    def find(self, role, name, node=None):
        """The first with this role whose name (or text) is or matches this."""
        for n in self.every(node):
            if n.get_role_name() == role and re.search(name, n.get_name() or self.words(n)):
                return n
        return None

    def key(self, *keys):
        subprocess.run(["wtype", *keys], check=True)
        self.pump(1.2)

    def press(self, role, name, node=None):
        node = self.find(role, name, node)
        if not node:
            self.say(f"  no {role} {name!r} to press")
            return
        self.say(f"\n== press: {role} {name!r}: {node.do_action(0)}")
        self.pump(1.2)

    def boundaries(self, node, offsets):
        """The text round each offset, by every measure, with where it is."""
        A = self.Atspi
        for at in offsets:
            for unit in ["CHAR", "WORD", "SENTENCE", "LINE", "PARAGRAPH"]:
                try:
                    r = A.Text.get_string_at_offset(node, at, getattr(A.TextGranularity, unit))
                    self.say(f"  {at} {unit.lower()}: {r.start_offset}..{r.end_offset} {r.content!r}")
                except self.GLib.Error as why:
                    self.say(f"  {at} {unit.lower()}: {why.message}")
            r = A.Text.get_character_extents(node, at, A.CoordType.WINDOW)
            run = A.Text.get_attribute_run(node, at, True)
            self.say(f"  {at}: at {r.x},{r.y},{r.width}x{r.height}, attributes {run[0]} {run[1]}..{run[2]}")

    def close(self):
        self.process.send_signal(signal.SIGTERM)
        try:
            self.process.wait(10)
        except subprocess.TimeoutExpired:
            self.say("the app didn't end")
            self.process.kill()
            self.process.wait()
        try:
            self.listener.deregister("object")
        except self.GLib.Error:
            pass  # `bus` leaves none to ask.
        self.log.close()


# ---------------------------------------------------------------- the scenarios

def reader(r):
    r.told("the window opens")
    r.tree("README.md")
    page = r.find("document frame", ".")
    paragraph = next((n for n in r.every(page) if "Text" in n.get_interfaces() and n.get_character_count() > 60), None)
    if paragraph:
        r.say("\n== text: " + r.line(paragraph, False))
        r.boundaries(paragraph, [0, 9, paragraph.get_character_count() - 1])
    r.key("-k", "Tab")
    r.told("Tab")
    r.key("-k", "Tab")
    r.told("Tab again")
    r.key("-M", "ctrl", "-k", "a", "-m", "ctrl")
    r.told("everything selected")


def features(r):
    r.tree("features.md")
    r.key("-k", "End")
    r.told("End", skip=("object:bounds-changed", "object:children-changed", "object:state-changed", "object:property-change"))
    r.tree("features.md at its end")


def settings(r):
    r.events.clear()
    r.key("-M", "ctrl", "-k", "comma", "-m", "ctrl")
    r.told("Settings opens")
    r.say(f"\n{len(r.windows())} windows: {[w.get_name() for w in r.windows()]}")
    r.tree("Settings", r.windows()[-1])
    sheet = r.windows()[-1]
    r.press("combo box", ".", sheet)
    r.told("a choice opens")
    r.key("-k", "Escape")
    r.told("and closes")
    r.press("toggle button", ".", sheet)
    r.press("radio button", "Compact", sheet)
    r.told("a switch")
    r.key("-M", "ctrl", "-k", "w", "-m", "ctrl")
    r.told("Settings closes")
    r.key("-M", "ctrl", "-k", "slash", "-m", "ctrl")
    r.told("Shortcuts opens")
    r.say(f"\n{len(r.windows())} windows: {[w.get_name() for w in r.windows()]}")
    if len(r.windows()) > 1:
        r.tree("Shortcuts", r.windows()[-1])


def quick(r):
    r.events.clear()
    r.key("-M", "ctrl", "-k", "k", "-m", "ctrl")
    r.told("Quick Open opens")
    r.tree("Quick Open")
    r.key("me")
    r.told("typing: me")
    r.key("-k", "Down")
    r.told("Down")
    field = r.find("entry", "")
    if field:
        r.say("\n== the field: " + r.line(field))
        r.boundaries(field, [0, 2])
        r.say(f"caret to 1: {field.set_caret_offset(1)}")
        r.pump(1)
        r.say(f"select 0..2: {r.Atspi.Text.set_selection(field, 0, 0, 2)}")
        r.pump(1)
        r.say(f"set text: {field.set_text_contents('feat')}")
        r.pump(1)
        r.told("caret, selection and text set from outside")
        r.say("the field: " + r.line(field))
    r.key("-k", "Escape")
    r.told("Escape")


def find(r):
    r.events.clear()
    r.key("-M", "ctrl", "-k", "f", "-m", "ctrl")
    r.told("Find opens")
    r.key("the")
    r.told("typing: the")
    r.tree("Find")
    r.key("-k", "Return")
    r.told("Return")
    r.key("-k", "Left")
    r.told("Left")
    r.key("-M", "shift", "-k", "Left", "-m", "shift")
    r.told("Shift+Left")
    r.key("-k", "BackSpace")
    r.told("Backspace")
    r.key("-k", "Escape")
    r.told("Escape")


def companion(r):
    r.events.clear()
    r.press("toggle button", "Companion")
    r.told("the companion opens")
    r.tree("the companion")


def demo(r):
    r.tree("a conversation")


def toast(r):
    r.events.clear()
    r.press("button", "More")
    r.events.clear()
    r.press("menu item", "Copy Path")
    r.told("a path copied")
    r.tree("the toast")
    r.pump(4)
    r.told("the toast goes")


def menu(r):
    r.events.clear()
    r.press("button", "More|menu|Menu")
    r.told("the menu opens")
    r.tree("the menu")
    r.key("-k", "Down")
    r.key("-k", "Down")
    r.told("Down twice")
    r.key("-k", "Escape")
    r.told("Escape")


def hostile(r):
    """Calls no well-behaved reader makes. Each has to be answered, and the app has to go on."""
    Gio, GLib = r.Gio, r.GLib
    bus = r.Atspi.get_a11y_bus() if hasattr(r.Atspi, "get_a11y_bus") else None
    del bus
    session = Gio.bus_get_sync(Gio.BusType.SESSION, None)
    address = session.call_sync("org.a11y.Bus", "/org/a11y/bus", "org.a11y.Bus", "GetAddress", None, None, 0, 5000, None).unpack()[0]
    link = Gio.DBusConnection.new_for_address_sync(
        address, Gio.DBusConnectionFlags.AUTHENTICATION_CLIENT | Gio.DBusConnectionFlags.MESSAGE_BUS_CONNECTION, None, None)
    items = link.call_sync("org.a11y.atspi.Registry", "/org/a11y/atspi/accessible/root", "org.a11y.atspi.Accessible",
                           "GetChildren", None, None, 0, 5000, None).unpack()[0]
    names = [n for n, _ in items]
    name = next(n for n in names if link.call_sync(
        "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "GetConnectionUnixProcessID",
        GLib.Variant("(s)", (n,)), None, 0, 5000, None).unpack()[0] == r.process.pid)
    ROOT = "/org/a11y/atspi/accessible/root"
    Text, Props = "org.a11y.atspi.Text", "org.freedesktop.DBus.Properties"

    def call(path, face, member, args=None):
        try:
            answer = link.call_sync(name, path, face, member, args, None, 0, 5000, None).print_(True)
        except GLib.Error as why:
            answer = re.sub(r"/\d+/\d+", "/W/N", why.message.replace("GDBus.Error:", ""))
        answer = re.sub(r":1\.\d+", ":N", answer)
        r.say(f"  {face.split('.')[-1]}.{member}{args.print_(False) if args else '()'}: {answer[:200]}")

    cache = link.call_sync(name, "/org/a11y/atspi/cache", "org.a11y.atspi.Cache", "GetItems", None, None, 0, 5000, None).unpack()[0]
    r.say(f"\n== the cache has an item for each object: {len(cache) == 1 + sum(1 for _ in r.every())}")
    text = next(i[0][1] for i in cache if Text in i[5])
    v = GLib.Variant
    r.say("\n== hostile")
    for args in [(-1, 0), (0, 2**31 - 1), (2**31 - 1, 2**31 - 1), (-2**31, -2**31), (5, 2), (3, -1)]:
        call(text, Text, "GetText", v("(ii)", args))
    for args in [(-1, 0), (2**31 - 1, 1), (0, 99)]:
        call(text, Text, "GetStringAtOffset", v("(iu)", args))
    call(text, Text, "GetCharacterExtents", v("(iu)", (10**9, 0)))
    call(text, Text, "GetCharacterExtents", v("(iu)", (0, 77)))
    call(text, Text, "SetSelection", v("(iii)", (7, 0, 1)))
    call(text, Text, "SetSelection", v("(iii)", (0, -5, 10**9)))
    call(text, Text, "GetText", v("(s)", ("no",)))
    call(text, Text, "GetText")
    call(text, Text, "NoSuchThing")
    call(text, "org.a11y.atspi.Nothing", "GetText")
    call(text, Props, "Get", v("(ss)", (Text, "Nothing")))
    call(text, Props, "Set", v("(ssv)", (Text, "CaretOffset", v("i", 3))))
    call(text, Props, "GetAll", v("(s)", (Text,)))
    for path in ["/org/a11y/atspi/accessible/0/999999", "/org/a11y/atspi/accessible/99999999999999999999/1",
                 "/org/a11y/atspi/accessible/0/18446744073709551616", "/org/a11y/atspi/accessible", "/nothing"]:
        call(path, "org.a11y.atspi.Accessible", "GetRole")
    call(ROOT, "org.a11y.atspi.Accessible", "GetChildAtIndex", v("(i)", (-1,)))
    call(ROOT, "org.a11y.atspi.Accessible", "GetChildAtIndex", v("(i)", (10**9,)))
    window = link.call_sync(name, ROOT, "org.a11y.atspi.Accessible", "GetChildAtIndex", v("(i)", (0,)), None, 0, 5000, None).unpack()[0][1]
    call(window, "org.a11y.atspi.Component", "GetAccessibleAtPoint", v("(iiu)", (-2**31, 2**31 - 1, 1)))
    rule = ([-1, -1, -1, -1], 1, {"a": "b\\"}, 2, [-1] * 100, 2, ["x"] * 100, 3, True)
    call(window, "org.a11y.atspi.Collection", "GetMatches", v("((aiia{ss}iaiiasib)uib)", (rule, 1, 0, True)))
    call(window, "org.a11y.atspi.Collection", "GetMatches", v("((aiia{ss}iaiiasib)uib)", (rule, 77, -4, True)))
    r.say(f"\nstill there: {r.windows()[0].get_role_name()}")


def asks(r):
    """What a reader has the app do, beyond pressing things."""
    Atspi = r.Atspi

    def ask(title, what):
        r.events.clear()
        try:
            answer = what()
        except r.GLib.Error as why:
            answer = why.message.split(":")[-1].strip()
        r.pump(1)
        r.told(f"{title}: {answer}", skip=("object:bounds-changed", "object:children-changed", "object:state-changed:showing", "object:state-changed:defunct"))

    r.key("-M", "ctrl", "-k", "f", "-m", "ctrl")
    r.pump(0.5)
    field = r.find("entry", "Find")
    ask("the field's words", lambda: field.set_text_contents("harbour"))
    r.say(f"  {r.words(field)}")
    ask("its caret", lambda: field.set_caret_offset(2))
    r.say(f"  {field.get_caret_offset()}")
    ask("its selection", lambda: field.set_selection(0, 1, 4))
    span = Atspi.Text.get_selection(field, 0)
    r.say(f"  {span.start_offset}..{span.end_offset}, caret {field.get_caret_offset()}")
    edge = r.find("separator", "Sidebar width")
    for width in [300, 1e9, -5]:
        ask(f"the sidebar {width:g} wide", lambda: edge.set_current_value(width))
        r.say(f"  {edge.get_current_value():g}")
    page = r.find("document frame", ".")
    ask("the page's caret", lambda: page.set_caret_offset(5))
    ask("the page's selection", lambda: page.set_selection(0, 0, 5))
    r.say(f"  {page.get_n_selections()} selected")
    r.key("-k", "Escape")
    r.pump(1)

    def shown(node):
        return node.get_state_set().contains(Atspi.StateType.SHOWING)

    # Only what is near the window is in the tree, so the page is moved until a heading is just off it.
    for _ in range(12):
        away = [n for n in r.every() if n.get_role_name() == "heading" and not shown(n)]
        if away:
            break
        r.key("-k", "Down")
        r.pump(0.5)
    r.say(f"  {len(away) > 0}: a heading is off the page")
    if away:
        name = away[-1].get_name()
        ask("that heading to be seen", lambda: away[-1].scroll_to(Atspi.ScrollType.ANYWHERE))
        r.say(f"  {name}: {'seen' if shown(r.find('heading', name)) else 'not seen'}")
    ask("the keyboard on a button", lambda: r.find("button", "Settings").grab_focus())


def bus(r):
    """A bus that stalls, a reader that leaves and one that comes, a bus that dies. The window goes on."""
    import json

    def windows():
        tree = json.loads(subprocess.run(["swaymsg", "-s", next((Path(os.environ["XDG_RUNTIME_DIR"])).glob("sway-ipc.*")),
                                          "-t", "get_tree"], capture_output=True, text=True, check=True).stdout)
        found, more = 0, [tree]
        while more:
            node = more.pop()
            found += node.get("pid") == r.process.pid
            more += node["nodes"] + node["floating_nodes"]
        return found

    def turns(title):
        """Opens Settings and shuts it: how long until the window came."""
        start = time.monotonic()
        subprocess.run(["wtype", "-M", "ctrl", "-k", "comma", "-m", "ctrl"], check=True)
        while windows() == base and time.monotonic() - start < 20:
            time.sleep(0.02)
        took = time.monotonic() - start
        subprocess.run(["wtype", "-M", "ctrl", "-k", "w", "-m", "ctrl"], check=True)
        while windows() > base and time.monotonic() - start < 40:
            time.sleep(0.02)
        print(f"    {title}: Settings came in {took:.2f} s", flush=True)
        r.say(f"{title}: {'at once' if took < 3 else 'NOT AT ONCE'}{'' if windows() == base else ', and stayed'}")

    base = windows()
    daemon = [p for p in map(int, subprocess.run(["pgrep", "-u", str(os.getuid()), "-f", "accessibility.conf"],
                                                 capture_output=True, text=True).stdout.split())
              if os.environ["MDOW_SPEAK_WORK"].encode() in Path(f"/proc/{p}/environ").read_bytes()]
    turns("a bus that answers")
    os.kill(daemon[0], signal.SIGSTOP)
    for i in range(3):
        turns("a bus that hangs")
    os.kill(daemon[0], signal.SIGCONT)
    r.pump(3)
    r.app = r.wait_for(r.find_app)
    r.say(f"it goes on: {r.windows()[0].get_role_name()} with {sum(1 for _ in r.every()) > 50}")
    session = r.Gio.bus_get_sync(r.Gio.BusType.SESSION, None)
    for on in [False, True]:
        session.call_sync("org.a11y.Bus", "/org/a11y/bus", "org.freedesktop.DBus.Properties", "Set",
                          r.GLib.Variant("(ssv)", ("org.a11y.Status", "IsEnabled", r.GLib.Variant("b", on))), None, 0, 20000, None)
        turns(f"a reader that {'comes back' if on else 'leaves'}")
    r.app = r.wait_for(r.find_app)
    r.say(f"heard again: {sum(1 for _ in r.every()) > 50}")
    r.app = None
    os.kill(daemon[0], signal.SIGKILL)
    turns("a bus that died")
    start = time.monotonic()
    r.process.terminate()
    r.process.wait(20)
    r.say(f"it ends: {time.monotonic() - start < 2}")


def cost(app, binary, listening):
    """Instructions the app runs (all its threads, outside the kernel) as it starts, scrolls, types and
    sits still. A listener here takes every event and asks nothing."""
    reader = subprocess.Popen([sys.executable, "-I", "-c", """
import gi
gi.require_version("Atspi", "2.0")
from gi.repository import Atspi
listener = Atspi.EventListener.new(lambda e: None)
for kind in ["object", "window", "document", "focus"]:
    listener.register(kind)
Atspi.event_main()"""]) if listening else None
    if reader:
        time.sleep(1.5)
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import bench
    run = bench.Run([str(binary), "README.md"], os.environ, DOCS, os.devnull)
    counts, before = {}, 0

    def reached(what):
        nonlocal before
        now = run.minstr()
        counts[what], before = now - before, now

    time.sleep(5)
    reached("start")
    subprocess.run(["wtype", "-M", "ctrl", "-k", "f", "-m", "ctrl"], check=True)
    for k in "the harbou":
        subprocess.run(["wtype", k], check=True)
        time.sleep(0.15)
    time.sleep(3)
    reached("find, 10 letters")
    time.sleep(10)
    reached("10 s still")
    subprocess.run(["wtype", "-k", "Escape"], check=True)
    time.sleep(1)
    for key in ["Down"] * 8 + ["Up"] * 8:
        subprocess.run(["wtype", "-M", "ctrl", "-M", "alt", "-k", key, "-m", "alt", "-m", "ctrl"], check=True)
        time.sleep(0.5)
    time.sleep(2)
    reached("16 headings")
    run.stop()
    if reader:
        reader.terminate()
    print(f"{app:6} {'heard' if listening else 'alone':6}" + "".join(f" {what}: {n:7.1f} M;" for what, n in counts.items()), flush=True)


SCENARIOS = {f.__name__: f for f in [reader, features, settings, quick, find, companion, demo, toast, menu, asks, hostile, bus]}
FILES = {"features": ["features.md"], "demo": ["README.md"]}
FLAGS = {"demo": ["--scene", "companion-demo"]}


def inside(args):
    work = Path(os.environ["MDOW_SPEAK_WORK"])
    run = work / "run"
    sway = subprocess.Popen(["sway", "-c", str(work / "sway.cfg")], stdout=open(work / "sway.log", "w"), stderr=subprocess.STDOUT)
    failed = 0
    keyboard = None
    try:
        for _ in range(200):
            if (run / "wayland-1").exists():
                break
            time.sleep(0.1)
        os.environ["WAYLAND_DISPLAY"] = "wayland-1"
        # A keyboard that stays, or each key would take the focus from the window as it leaves.
        keyboard = subprocess.Popen(["wtype", "-s", "100000000"])
        from gi.repository import Gio, GLib
        session = Gio.bus_get_sync(Gio.BusType.SESSION, None)
        if not args.silent:
            session.call_sync("org.a11y.Bus", "/org/a11y/bus", "org.freedesktop.DBus.Properties", "Set",
                              GLib.Variant("(ssv)", ("org.a11y.Status", "IsEnabled", GLib.Variant("b", True))), None, 0, 20000, None)
        app = args.app
        if args.cost:
            for kept in ["config", "data", "cache", "state"]:
                shutil.rmtree(work / kept, ignore_errors=True)
                (work / kept).mkdir(mode=0o700)
            cost(app, args.binary if args.binary and app == "blood" else APPS[app], not args.silent)
            return 0
        folder = args.out / app
        folder.mkdir(parents=True, exist_ok=True)
        for name in args.only:
            with open(folder / f"{name}.txt", "w") as out:
                print(f"{app} {name}", flush=True)
                r = None
                # What the last run kept (recents, the sidebar) isn't this one's.
                for kept in ["config", "data", "cache", "state"]:
                    shutil.rmtree(work / kept, ignore_errors=True)
                    (work / kept).mkdir(mode=0o700)
                try:
                    r = Reader(app, args.binary if args.binary and app == "blood" else APPS[app],
                               FILES.get(name, ["README.md"]), out, FLAGS.get(name, ()))
                    SCENARIOS[name](r)
                except Exception as why:
                    failed += 1
                    out.write(f"\nFAILED: {type(why).__name__}: {why}\n")
                    print(f"  {type(why).__name__}: {why}", flush=True)
                finally:
                    if r:
                        r.close()
    finally:
        if keyboard:
            keyboard.terminate()
        sway.terminate()
        sway.wait()
    return int(failed > 0)


BARE = re.compile(r"^panel ''(?: \[not-showing\])?(?: \{setsize=\d+\})?(?: \(\w+\))?(?: @\S+)?(?: actions=click)?$")
PLACE = re.compile(r" @(-?\d+),(-?\d+),(-?\d+)x(-?\d+)")


def plain(text):
    """What was said, without what only one of the toolkits has: boxes with nothing to say, a list's
    length on what isn't in it, libatspi's own events. Its lines, and where each object stands."""
    lines, places, stack, tree = [], [], [], False
    for line in text.splitlines():
        if line.startswith("=="):
            tree = line.startswith("== tree")
            stack = []
        elif ":defunct" in line or "(n x" in line or re.match(r"  \(\d+ x ", line):
            continue
        elif tree and line.strip():
            depth = (len(line) - len(line.lstrip())) // 2
            while stack and stack[-1] >= depth:
                stack.pop()
            if BARE.match(line.strip()):
                continue
            line = "  " * len(stack) + line.strip()
            stack.append(depth)
        if "posinset" not in line:
            line = re.sub(r", setsize=\d+|setsize=\d+, | ?\{setsize=\d+\}", "", line)
        place = PLACE.search(line)
        places.append([int(n) for n in place.groups()] if place else None)
        lines.append(PLACE.sub("", line))
    return lines, places


def compare(args):
    for name in args.scenarios or SCENARIOS:
        (a, at), (b, bt) = (plain((args.out / app / f"{name}.txt").read_text()) for app in ["rust", "blood"])
        diff = list(difflib.unified_diff(a, b, "rust", "blood", lineterm="", n=1))
        same, off, far = 0, 0, []
        for m in difflib.SequenceMatcher(None, a, b, False).get_matching_blocks():
            for k in range(m.size):
                same += 1
                p, q = at[m.a + k], bt[m.b + k]
                if p and q:
                    d = max(abs(x - y) for x, y in zip(p, q))
                    off = max(off, d)
                    if d > 8:
                        far.append(f"{a[m.a + k].strip()[:80]}: {p} {q}")
        (args.out / f"{name}.diff").write_text("\n".join([*diff, "", "more than 8 pixels apart:", *far]) + "\n")
        print(f"{name:10} {len(a):5} lines from Rust, {len(b):5} from Blood, {same:5} the same; places {off} pixels apart at most")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("scenarios", nargs="*", help=", ".join(SCENARIOS))
    parser.add_argument("--app", choices=APPS, default="blood")
    parser.add_argument("--binary", type=Path, help="another build of this app")
    parser.add_argument("--compare", action="store_true")
    parser.add_argument("--diff", action="store_true", help="only compare what earlier runs left in OUT")
    parser.add_argument("--silent", action="store_true", help="leave accessibility off, as without a screen reader")
    parser.add_argument("--cost", action="store_true", help="count instructions instead; with --silent, those with nobody listening")
    parser.add_argument("--out", type=Path, default=CACHE / "scratch/speak")
    parser.add_argument("--timeout", type=int, default=900)
    parser.add_argument("--inside", action="store_true", help=argparse.SUPPRESS)
    parser.add_argument("--only", nargs="+", help=argparse.SUPPRESS)
    args = parser.parse_args()
    unknown = [s for s in args.scenarios if s not in SCENARIOS]
    if unknown:
        parser.error(f"no scenario {unknown[0]!r}; there are {', '.join(SCENARIOS)}")
    if args.diff:
        return compare(args)
    if args.inside:
        return inside(args)
    if args.cost:
        for app in ["rust", "blood"] if args.compare else [args.app]:
            outside(args, app, ["cost"])
        return 0
    failed = 0
    names = args.scenarios or list(SCENARIOS)
    for app in ["rust", "blood"] if args.compare else [args.app]:
        # `bus` kills its bus, so nothing can come after it there.
        for some in [[n for n in names if n != "bus"], [n for n in names if n == "bus"]]:
            if some:
                failed |= outside(args, app, some)
    if args.compare:
        compare(args)
    return failed


if __name__ == "__main__":
    sys.exit(main())
