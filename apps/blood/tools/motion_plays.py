"""The interactions tools/motion.py plays: every kind of motion in the Rust app, its reversals and its still form.

`at` is when the first thing worth comparing happens and `for` how long to go on, in seconds.
"""

AT = 0.5
README = ["README.md"]
PAGE = ["../motion/page.md"]
PICTURE = ["../motion/picture.md"]
TABS = ["README.md", "features.md", "notes/memo.md", "notes/plan.md"]


def click(key, t=AT, hold=0.08):
    return dict(t=t, type="click", key=key, hold=hold)


NAMES = {"escape": "Escape", "enter": "Enter", "tab": "Tab", "pagedown": "PageDown", "end": "End", "home": "Home", "comma": ",",
         "slash": "/", "backslash": "\\", "plus": "+", "minus": "-", "down": "ArrowDown", "up": "ArrowUp", "left": "ArrowLeft", "right": "ArrowRight"}


def press(chord, t=AT):
    *mods, name = chord.split("+")
    return dict(t=t, type="key", name=NAMES.get(name, name), **{"cmd" if m == "mod" else m: True for m in mods})


def at_point(x, y, t=AT):
    return dict(t=t, type="click", x=x, y=y, hold=0)


def move(x, y, t=AT):
    return dict(t=t, type="move", x=x, y=y)


def over(key, t=AT):
    return dict(t=t, type="move", key=key)


def wheel(x, y, dy, t=AT, dx=0):
    return dict(t=t, type="wheel", x=x, y=y, dx=dx, dy=dy)


def play(what, *script, at=AT, secs=0.7, docs=README, **more):
    return {"what": what, "script": sorted(script, key=lambda e: e["t"]), "at": at, "for": secs, "docs": docs, **more}


def drag(x0, y0, x1, y1, t=AT, secs=0.25, let_go=True, steps=15):
    out = [move(x0, y0, t - 0.1), dict(t=t, type="down", x=x0, y=y0)]
    for i in range(1, steps + 1):
        out.append(move(x0 + (x1 - x0) * i / steps, y0 + (y1 - y0) * i / steps, round(t + secs * i / steps, 4)))
    if let_go:
        out.append(dict(t=round(t + secs + 0.05, 4), type="up", x=x1, y=y1))
    return out


def hover(x, y, *before, t=AT, secs=0.5, **more):
    """The pointer comes over what's at a point, and is off it a quarter of a second later."""
    return play(f"over ({x}, {y}) and off", *before, move(x, y, t), move(1178, 797, t + 0.25), at=t, secs=secs, **more)


# Turns the settings to their last rows.
DOWN = [wheel(590, 500, -120, round(0.02 * i + 0.02, 3)) for i in range(4)]

# Sends a question from the companion.
ASKS = [click("companion-input", 0.1, hold=0), dict(t=0.2, paste="When does the harbour open?"), press("enter", 0.3)]
CURSOR = {"MDOW_COMPANION_AGENT": "cursor", "MDOW_COMPANION_STATE": "empty"}

# The Rust app drops a picture from the one frame in which something is first done to it.
BLANK = (0, "Rust draws no picture in that frame")

PLAYS = {
    # The window's parts
    "sidebar-close": play("the sidebar goes, by its button", click("sidebar-toggle", hold=0)),
    "sidebar-open": play("the sidebar comes", click("sidebar-toggle", hold=0), scene="no-sidebar"),
    "sidebar-key": play("the sidebar goes, by its keys", press("mod+b")),
    "sidebar-reverse": play("the sidebar is called back halfway", click("sidebar-toggle", hold=0), click("sidebar-toggle", 0.6, hold=0)),
    "sidebar-reverse-open": play("the sidebar is sent away halfway in", click("sidebar-toggle", hold=0), click("sidebar-toggle", 0.58, hold=0), scene="no-sidebar"),
    "sidebar-thrice": play("the sidebar is toggled three times in a fifth of a second", click("sidebar-toggle", hold=0), click("sidebar-toggle", 0.6, hold=0), click("sidebar-toggle", 0.7, hold=0)),
    "sidebar-still-open": play("the sidebar comes, with less motion", click("sidebar-toggle", hold=0), scene="no-sidebar", still=True),
    "companion-still-open": play("the companion comes, with less motion", click("companion", hold=0), still=True),
    "companion-still": play("the companion goes, with less motion", click("companion", hold=0), scene="companion-demo", still=True),
    "find-still": play("the find bar comes, with less motion", press("mod+f"), still=True),
    "split-still": play("Split View goes, with less motion", press("mod+backslash"), scene="split", still=True),
    "details-still": play("a disclosure closes, with less motion", at_point(450, 148, 0.1), at_point(450, 148, 1.0), at=1.0, docs=PAGE, still=True),
    "sidebar-still": play("the sidebar goes, with less motion", click("sidebar-toggle", hold=0), still=True),
    "sidebar-mode": play("another list in the sidebar", click("sidebar-files", hold=0)),
    "companion-open": play("the companion comes", click("companion", hold=0)),
    "companion-close": play("the companion goes", click("companion", hold=0), scene="companion-demo"),
    "companion-reverse": play("the companion is sent away halfway in", click("companion", hold=0), click("companion", 0.6, hold=0)),
    "companion-key": play("the companion comes, by its keys", press("mod+alt+0")),
    # An answer: a made-up agent's, in one piece, from the frame it's first in.
    "spinner": play("the agent is at work", move(600, 400), scene="companion-demo", env={"MDOW_COMPANION_STATE": "working"}, secs=1.2),
    "ask": play("a first question is asked", *[dict(e, t=e["t"] + 0.2) for e in ASKS], scene="companion-demo", env=CURSOR, agent=True),
    "ask-still": play("a first question is asked, with less motion", *[dict(e, t=e["t"] + 0.2) for e in ASKS], scene="companion-demo", env=CURSOR, agent=True, still=True),
    "chat-new": play("a new chat", click("companion-new-chat", hold=0), scene="companion-demo"),
    "chat-new-still": play("a new chat, with less motion", click("companion-new-chat", hold=0), scene="companion-demo", still=True),
    "answer": play("an answer comes", *ASKS, scene="companion-demo", env=CURSOR, agent=True, since=("harbour opens", 1.0), secs=6),
    "answer-still": play("an answer comes, with less motion", *ASKS, scene="companion-demo", env=CURSOR, agent=True, since=("harbour opens", 1.0), secs=6, still=True),
    "sidebar-drag": play("the sidebar's edge is dragged", *drag(243, 400, 330, 400)),
    # Tabs
    "tab-new": play("a new tab", press("mod+t")),
    "tab-new-many": play("a new tab beside four", press("mod+t"), docs=TABS),
    "tab-select": play("another tab", click("t-2", hold=0), docs=TABS),
    "tab-close": play("the tab in front closes", press("mod+w"), docs=TABS),
    "tab-close-two": play("a tab closes while another still does", press("mod+w"), press("mod+w", 0.58), docs=TABS),
    "tab-press": play("another tab, held a while", click("t-2", hold=0.2), docs=TABS),
    "tab-hover-out": play("and leaves it", over("t-2", 0.3), move(600, 400, 0.5), docs=TABS, secs=0.4),
    "tab-close-press": play("a tab closes, by its button", over("t-2", 0.3), dict(t=0.5, type="click", x=314, y=20, hold=0), docs=TABS),
    "tab-hover": play("the pointer comes over a tab", over("t-2"), docs=TABS, secs=0.4),
    "tab-drag": play("a tab is dragged past two others", *drag(160, 20, 600, 20, secs=0.4), docs=TABS, secs=1.0),
    "tab-drag-back": play("a dragged tab is let go near its place", *drag(160, 20, 230, 20, secs=0.2), docs=TABS, secs=0.8),
    # What floats
    "quick-open": play("Quick Open comes, by its keys", press("mod+k")),
    "quick-open-close": play("Quick Open goes", press("escape"), scene="quick-open"),
    "quick-open-type": play("typing in Quick Open", dict(t=AT, type="type", text="mem", every=0.05), scene="quick-open"),
    "settings-open": play("Settings comes", press("mod+comma")),
    "settings-close": play("Settings goes", press("escape"), scene="settings"),
    "settings-reverse": play("Escape while Settings comes", press("mod+comma"), press("escape", 0.58)),
    "shortcuts-open": play("Keyboard Shortcuts comes", press("mod+slash")),
    "sheet-still": play("Settings comes, with less motion", press("mod+comma"), still=True),
    "menu-open": play("More Actions opens", click("more", hold=0)),
    "menu-close": play("More Actions closes, by Escape", click("more", 0.1, hold=0), press("escape", 0.9), at=0.9),
    # What had the keyboard gets it back, with its ring only if the keyboard was in use before.
    "menu-close-keys": play("More Actions closes, that the keyboard opened", click("more", 0.1, hold=0), press("escape", 0.3), press("tab", 0.5), press("shift+tab", 0.6), press("enter", 0.8), press("escape", 1.2), at=1.2),
    "quick-open-click-close": play("Quick Open goes, that a click opened", click("quick-open", 0.1, hold=0), press("escape", 0.9), at=0.9),
    "settings-click-close": play("Settings goes, that a click opened", click("settings", 0.1, hold=0), press("escape", 0.9), at=0.9),
    "menu-reverse": play("Escape while a menu opens", click("more", hold=0), press("escape", 0.56)),
    "menu-hover": play("the pointer goes down a menu", click("more", 0.1, hold=0), move(1050, 60, 0.9), move(1050, 90, 0.95), move(1050, 150, 1.0), at=0.9),
    "menu-leave": play("the pointer leaves an open menu", click("more", 0.1, hold=0), move(1050, 90, 0.9), move(600, 500, 1.0), at=0.9),
    "menu-keys": play("the arrows, after the pointer", click("more", 0.1, hold=0), move(1050, 90, 0.7), press("down", 0.9), press("down", 1.0), press("up", 1.1), at=0.9),
    "menu-context": play("a menu at the pointer", dict(t=AT, type="click", button="secondary", x=700, y=330)),
    "tooltip": play("a tip after a wait", over("companion", 0.2), at=0.5, secs=0.8),
    "tooltip-next": play("the next button's tip, at once", over("companion", 0.1), over("quick-open", 0.9), at=0.9, secs=0.5),
    "tooltip-leave": play("a tip goes", over("companion", 0.1), move(600, 400, 0.9), at=0.9, secs=0.5),
    "tooltip-brief": play("the pointer only passes", over("companion", 0.2), move(600, 400, 0.6), at=0.4, secs=0.8),
    "themes-open": play("the theme picker takes the sidebar's place", press("mod+shift+l")),
    "themes-close": play("the theme picker goes", press("escape"), scene="themes"),
    "find-open": play("the find bar comes", press("mod+f")),
    "find-close": play("the find bar goes", press("mod+f", 0.1), press("escape", 0.9), at=0.9),
    "find-next": play("find goes to the next one", press("mod+f", 0.1), dict(t=0.3, type="type", text="the", every=0.03), press("enter", 1.2), press("enter", 1.4), at=1.2, secs=1.2),
    "toast": play("a word at the bottom, and its end", press("mod+alt+c"), secs=2.6),
    # Buttons
    "hover-in": play("the pointer comes over a button", over("companion"), secs=0.3),
    "hover-out": play("and leaves it", over("companion", 0.3), move(600, 400, 0.5), secs=0.3),
    "hover-quick": play("over three buttons in a tenth of a second", over("quick-open"), over("companion", 0.55), over("more", 0.6), secs=0.4),
    "press-hold": play("a button is held and let go", over("quick-open", 0.2), dict(t=0.5, type="down", key="quick-open"), move(600, 400, 0.7), dict(t=0.8, type="up", x=600, y=400), secs=0.6),
    "press-quick": play("a button is held for a twentieth of a second and left", over("quick-open", 0.2), dict(t=0.5, type="down", key="quick-open"), move(600, 400, 0.55), dict(t=0.7, type="up", x=600, y=400), secs=0.6),
    "press-back": play("a held button is left and come back to", over("quick-open", 0.2), dict(t=0.5, type="down", key="quick-open"), move(600, 400, 0.65), over("quick-open", 0.72), move(600, 400, 0.9), dict(t=1.0, type="up", x=600, y=400), secs=0.8),
    "row-hover": play("the pointer goes down the outline", over("outline-1"), over("outline-3", 0.56), over("outline-5", 0.62), secs=0.4),
    "row-select": play("a heading in the outline", click("outline-3", hold=0), secs=1.0),
    "focus-ring": play("Tab, twice", press("tab"), press("tab", 0.7), secs=0.5),
    # The page
    "wheel": play("one turn of the wheel", wheel(700, 400, -120), secs=0.8),
    "wheel-many": play("five turns of the wheel", *[wheel(700, 400, -120, round(AT + i * 0.04, 3)) for i in range(5)], secs=1.0),
    "wheel-end": play("the wheel past the top", wheel(700, 400, 200), secs=0.6),
    "page-down": play("Page Down", click("card", 0.1, hold=0), press("pagedown"), secs=0.9),
    "line-down": play("Down, three times, with the keys on nothing", press("down"), press("down", 0.6), press("down", 0.7), secs=0.8),
    "line-held": play("Down in a clicked page", dict(t=0.1, type="click", x=700, y=330, hold=0), press("down"), press("down", 0.6), secs=0.8),
    "page-end": play("End, and Home on its way", click("card", 0.1, hold=0), press("end"), press("home", 0.65), secs=1.4, without=BLANK),
    "scroll-bar": play("the scroll bar comes and goes", wheel(700, 400, -60), secs=2.0, crop=[1140, 40, 1180, 800]),
    "scroll-bar-hover": play("the pointer comes to the scroll bar", wheel(1168, 400, -60, 0.4), move(1167, 500, 0.6), at=0.6, secs=0.6, crop=[1140, 40, 1180, 800]),
    "caret": play("the caret blinks", press("mod+f", 0.1), at=0.5, secs=2.2),
    "zoom-text": play("larger text", press("mod+plus"), secs=0.5),
    "split-open": play("Split View", press("mod+backslash"), secs=0.6),
    "split-drag": play("the divider between two panes", *drag(710, 400, 850, 400), scene="split", secs=0.6),
    "page-other": play("another document in the same tab", click("sidebar-files", 0.1, hold=0), dict(t=0.5, type="click", x=100, y=145, hold=0), secs=0.6),
    # A document of its own, for what opens in one
    "details-open": play("a disclosure opens", at_point(450, 148), docs=PAGE),
    "details-close": play("a disclosure closes", at_point(450, 148, 0.1), at_point(450, 148, 1.0), at=1.0, docs=PAGE),
    "details-reverse": play("a disclosure is closed as it opens", at_point(450, 148), at_point(450, 148, 0.6), docs=PAGE),
    # Pictures
    "picture-open": play("a picture opens", at_point(700, 400), docs=PICTURE, without=BLANK),
    "picture-close": play("a picture goes back", at_point(700, 400, 0.1), press("escape", 1.1), at=1.1, docs=PICTURE, without=BLANK),
    "picture-reverse": play("Escape while a picture opens", at_point(700, 400), press("escape", 0.6), docs=PICTURE, without=BLANK),
    "picture-pinch": play("two fingers spread over a picture", at_point(700, 400, 0.1), *[dict(t=round(1.1 + i / 60, 4), type="magnify", x=600, y=300, delta=0.05) for i in range(10)], at=1.1, docs=PICTURE, without=BLANK),
    "picture-step": play("a picture is zoomed by its keys, twice", at_point(700, 400, 0.1), press("mod+=", 1.1), press("mod+=", 1.2), at=1.1, docs=PICTURE, without=BLANK),
    "picture-twice": play("a double click on a picture", at_point(700, 400, 0.1), at_point(600, 380, 1.1), at_point(600, 380, 1.2), at=1.1, secs=0.9, docs=PICTURE, without=BLANK),
    "picture-pan": play("a drag over a picture that's zoomed", at_point(700, 400, 0.1), at_point(600, 380, 1.1), at_point(600, 380, 1.2), *drag(600, 380, 420, 300, 1.9), at=1.9, secs=0.9, docs=PICTURE, without=BLANK),
    # Settings
    "settings-segment": play("another of three", at_point(794, 200), scene="settings"),
    "settings-stepper": play("a stepper is held", dict(t=AT, type="down", x=822, y=561), dict(t=1.3, type="up", x=822, y=561), scene="settings", secs=1.1),
    "settings-switch": play("a switch is pressed", *DOWN, click("reload-on-change", 1.0, hold=0), at=1.0, scene="settings"),
    # The pointer over every other kind of control, and off it again
    "over-close": hover(836, 100, scene="settings"),
    "over-segment": hover(707, 200, scene="settings"),
    "over-segment-on": hover(622, 200, scene="settings"),
    "over-theme": hover(500, 259, scene="settings"),
    "over-button": hover(787, 366, scene="settings"),
    "over-dropdown": hover(794, 464, scene="settings"),
    "over-stepper": hover(822, 561, scene="settings"),
    "over-switch-on": hover(818, 407, *DOWN, t=1.0, scene="settings"),
    "over-switch-off": hover(818, 729, *DOWN, t=1.0, scene="settings"),
    "over-mode": hover(92, 56),
    "over-mode-on": hover(35, 56),
    "over-foot": hover(218, 778),
    "over-file": hover(120, 141, scene="files"),
    "over-recent": hover(120, 100, scene="recents"),
    "over-find": hover(1108, 68, press("mod+f", 0.1), dict(t=0.3, type="type", text="the", every=0.03), t=0.95, secs=0.37),
    "over-quick-open": hover(590, 300, scene="quick-open"),
    "over-theme-row": hover(120, 300, scene="themes"),
    "over-zoom": hover(621, 772, at_point(700, 400, 0.05), docs=PICTURE, without=BLANK),
    "over-link": hover(460, 175),
    "over-code": hover(700, 560, scene="companion-demo"),
    # What a scroll or another motion cuts across
    "scroll-in-fade": play("the wheel while a page fades in", click("t-2", hold=0), wheel(700, 400, -120, 0.58), docs=TABS),
    "split-close": play("Split View goes", press("mod+backslash"), scene="split"),
    # With less motion
    "menu-still": play("More Actions opens and closes, with less motion", click("more", hold=0), press("escape", 0.8), still=True),
    "tab-close-still": play("a tab closes, with less motion", press("mod+w"), docs=TABS, still=True),
    "tab-select-still": play("another tab, with less motion", click("t-2", hold=0), docs=TABS, still=True),
    "wheel-still": play("one turn of the wheel, with less motion", wheel(700, 400, -120), still=True),
    "picture-still": play("a picture opens, with less motion", at_point(700, 400), docs=PICTURE, without=BLANK, still=True),
}
