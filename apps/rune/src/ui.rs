//! The window: a header with the window buttons, tabs and actions; the sidebar; and the document
//! on a rounded card of paper, with find floating over it.

use crate::app::{App, Cmd, DRAWN_DARK, FindState, Sheet, Toast};
use crate::icons;
use crate::platform::{self, label};
use crate::reader;
use crate::theme::{self, GUTTER, HEADER_HEIGHT, Palette, TRAFFIC_LIGHTS_WIDTH};
use rune::{
    Color, Cx, El, Icon, Key, KeyEvent, Spring, SpringPair, Transition, Tx, col, el, icon, row,
    text,
};
use rune_kit::shell::{TabItem, TabOrientation, TabOverflow, TabReorder, TabStrip};

pub fn view(s: &App, cx: &mut Cx<App>) -> El {
    // Return presses the focused button, as Space does.
    cx.press_on_return();
    // Tab from outside the document starts at what's in view.
    cx.tab_into_view();
    // AppKit applies the setting to the app, and Rune reports it back; elsewhere it is ours.
    let dark = if rune::is_headless() || !platform::MAC {
        match s.prefs.appearance {
            crate::prefs::Appearance::Dark => true,
            crate::prefs::Appearance::Light => false,
            crate::prefs::Appearance::System => cx.system_dark(),
        }
    } else {
        cx.system_dark()
    };
    // With Automatic on Omarchy this is the theme's palette, whichever way the system leans.
    let p = theme::current(s.prefs.appearance, dark);
    DRAWN_DARK.with(|d| d.set(p.dark));
    cx.focus_ring(2.0, 1.0, p.accent);
    let k = p.kit();
    // The Mac draws its own tooltips. Elsewhere they float like the rest, and once one shows,
    // its neighbours follow at once.
    if !platform::MAC {
        cx.help_look(
            rune::HelpLook::system(p.dark)
                .fill(p.elevated)
                .ink(p.text)
                .ring(1.0, p.float_line())
                .radius(p.r(5.0))
                .shadows([rune::Shadow {
                    y: 2.0,
                    blur: 8.0,
                    color: p.shadow,
                    ..Default::default()
                }])
                .delay(0.5)
                .skip_delay(0.3),
        );
    }
    s.window_width.set(cx.layout_size("window").map_or(f32::INFINITY, |z| z[0]));
    let mut layer: Vec<El> = Vec::new();
    if let Some(kind) = s.panel {
        let body = crate::sheets::window_view(s, kind, &p, &k, &mut layer);
        return rune_kit::root(
            body.on_window_focus(|s: &mut App, focused, _tx: &mut Tx| {
                s.focused = focused;
                crate::windows::set_focused(&s.key, focused);
            }),
            layer,
        );
    }

    let header = header(s, cx, &p, &k, &mut layer);
    let mut body = row().key("body").w_full().grow(1.0).min_h(0.0);
    if s.sidebar_shown() {
        body = body.child(crate::sidebar::view(s, &p, &k)).child(sidebar_handle(s, &p));
    }
    body = body.child(card(s, cx, &p, &k));
    if s.companion.open {
        body = body.child(crate::companion::panel(s, &p, &k));
    }

    let mut root = col()
        .key("window")
        .w_full()
        .h_full()
        .fill(p.chrome)
        .child(header)
        .child(body)
        .on_window_focus(|s: &mut App, focused, _tx: &mut Tx| {
            s.focused = focused;
            crate::windows::set_focused(&s.key, focused);
        })
        .on_drop_files(|s: &mut App, files: &[std::path::PathBuf], tx: &mut Tx| {
            s.open_paths(files, tx);
        });

    if let Some(t) = &s.toast {
        root = root.child(toast(t, &p));
    }
    let height = cx.layout_size("window").map_or(800.0, |z| z[1]);
    if let Some(q) = &s.quick_open {
        layer.push(crate::quick_open::view(s, q, &p, &k, height));
    }
    if let Some(sheet) = s.sheet {
        let mut above = Vec::new();
        layer.push(crate::sheets::view(s, sheet, &p, &k, height, &mut above));
        layer.extend(above);
    }
    crate::zoom::view(s, cx, &p, &k, &mut layer);
    rune_kit::root(root, layer)
}

/// A line of news at the foot of the window. `App::poll` says it to screen readers.
fn toast(t: &Toast, p: &Palette) -> El {
    row()
        .key("toast")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .justify_center()
        .items_end()
        .pb(28.0)
        .inert()
        .a11y_hidden()
        .transition(
            Transition::offset(0.0, 8.0)
                .combined(Transition::opacity())
                .springs(SpringPair::new(Spring::new(0.25, 0.0), Spring::new(0.18, 0.0))),
        )
        .child(
            text(t.text.clone())
                .key("toast-text")
                .font(theme::ui(12.5, 500.0))
                .color(p.text)
                .px(14.0)
                .py(8.0)
                .radius(p.r(8.0))
                .fill(p.elevated)
                .border(1.0, p.float_line())
                .shadow(6.0, 20.0, p.shadow),
        )
}

/// A flat icon button in the header or sidebar.
pub fn chrome_button(
    key: &str,
    glyph: &'static Icon,
    label: &str,
    p: &Palette,
    enabled: bool,
    on: Option<bool>,
) -> El {
    let color = if !enabled {
        p.tertiary.alpha(0.6)
    } else if on == Some(true) {
        p.text
    } else {
        p.secondary
    };
    let mut b = row()
        .key(key.to_string())
        .size(28.0, 28.0)
        .center()
        .radius(p.r(6.0))
        .role("button")
        .label(label.to_string())
        .help(label.to_string())
        .child(icon(glyph, 17.0).color(color));
    if on == Some(true) {
        b = b.fill(p.selected);
    }
    if enabled {
        b = b.hover(p.hover).press(p.selected).focusable(true);
    } else {
        b = b.disabled(true);
    }
    if let Some(on) = on {
        b = b.checked(on);
    }
    b
}

fn header(s: &App, cx: &mut Cx<App>, p: &Palette, k: &rune_kit::Kit, layer: &mut Vec<El>) -> El {
    let leading = row()
        .gap(2.0)
        .center_y()
        .pl(if platform::MAC { TRAFFIC_LIGHTS_WIDTH } else { GUTTER })
        .child(
            chrome_button(
                "sidebar-toggle",
                &icons::SIDEBAR,
                label(if s.sidebar_shown() {
                    "Hide Sidebar (⌃⌘S)"
                } else {
                    "Show Sidebar (⌃⌘S)"
                }),
                p,
                true,
                Some(s.sidebar_shown()),
            )
            .on_press_tx(|s: &mut App, tx: &mut Tx| s.run(Cmd::ToggleSidebar, tx)),
        )
        .child(
            chrome_button("back", &icons::BACK, label("Back (⌘[)"), p, s.can_go(false), None)
                .on_press_tx(|s: &mut App, tx: &mut Tx| s.run(Cmd::Back, tx)),
        )
        .child(
            chrome_button(
                "forward",
                &icons::FORWARD,
                label("Forward (⌘])"),
                p,
                s.can_go(true),
                None,
            )
            .on_press_tx(|s: &mut App, tx: &mut Tx| s.run(Cmd::Forward, tx)),
        );

    // A tab whose document has a companion edit waiting for review gets a dot.
    let pending = s.companion.pending_review_paths();
    let titles: Vec<(String, String, bool)> = s
        .tabs
        .iter()
        .map(|t| {
            let waiting = t
                .pane()
                .path()
                .is_some_and(|p| pending.iter().any(|q| std::path::Path::new(q) == p));
            (t.id.to_string(), t.title(), waiting)
        })
        .collect();
    let active = s.tab().id.to_string();
    let items = titles.iter().map(|(id, title, waiting)| {
        TabItem::new(id.as_str(), title.as_str())
            .icon(&icons::DOC)
            .status(waiting.then_some(rune_kit::shell::TabItemStatus::Attention))
    });
    let strip = TabStrip::new("tabs", TabOrientation::Horizontal)
        .tabs(items)
        .active(Some(active.as_str()))
        .viewport_width(cx.layout_size("tabs").map(|z| z[0]))
        // Wide enough for a few letters of each title; past that the strip scrolls.
        .overflow(TabOverflow::ShrinkThenScroll {
            min_width: 112.0,
            max_width: 224.0,
            pinned_width: 36.0,
            fade_width: 24.0,
        })
        .drag_state(&s.tab_drag, |s: &mut App| &mut s.tab_drag)
        .close_icon(&icons::CLOSE)
        .fill(p.chrome)
        .trailing_action(
            chrome_button("new-tab", &icons::PLUS, label("New Tab (⌘T)"), p, true, None)
                .on_press_tx(|s: &mut App, tx: &mut Tx| s.run(Cmd::NewTab, tx)),
        )
        .on_select(|s: &mut App, id: &str, tx: &mut Tx| {
            if let Some(i) = s.tabs.iter().position(|t| t.id.to_string() == id) {
                s.select_tab(i, tx);
            }
        })
        .on_close(|s: &mut App, id: &str, tx: &mut Tx| {
            if let Some(i) = s.tabs.iter().position(|t| t.id.to_string() == id) {
                s.close_tab(i, tx);
            }
        })
        .on_reorder(|s: &mut App, r: TabReorder, _tx: &mut Tx| {
            if r.from < s.tabs.len() && r.to < s.tabs.len() {
                let active_id = s.tab().id;
                let t = s.tabs.remove(r.from);
                s.tabs.insert(r.to, t);
                s.active = s.tabs.iter().position(|t| t.id == active_id).unwrap_or(0);
            }
        })
        .build_layered(k, layer);

    let trailing = row()
        .gap(2.0)
        .center_y()
        .pr(GUTTER)
        .child(
            chrome_button(
                "quick-open",
                &icons::SEARCH,
                label("Quick Open (⌘K)"),
                p,
                true,
                Some(s.quick_open.is_some()),
            )
            .on_press_tx(|s: &mut App, tx: &mut Tx| s.run(Cmd::QuickOpen, tx)),
        )
        .child(
            chrome_button(
                "companion",
                &icons::SPARKLE,
                label(if s.companion.open {
                    "Hide Companion (⌥⌘0)"
                } else {
                    "Show Companion (⌥⌘0)"
                }),
                p,
                true,
                Some(s.companion.open),
            )
            .on_press_tx(|s: &mut App, tx: &mut Tx| s.run(Cmd::ToggleCompanion, tx)),
        )
        .child(
            chrome_button(
                "more",
                &icons::MORE,
                "More Actions",
                p,
                s.tab().pane().doc.is_some(),
                None,
            )
            .has_popup(rune::HasPopup::Menu)
            .on_press_tx(|s: &mut App, tx: &mut Tx| {
                let split = if s.tab().panes.len() > 1 { "Close Split View" } else { "Split View" };
                let mut menu = rune::PopupMenu::new()
                    .item(
                        rune::PopupItem::new("editor", "Open in Editor")
                            .symbol("square.and.pencil"),
                    )
                    .item(rune::PopupItem::new("finder", label("Show in Finder")).symbol("folder"))
                    .item(rune::PopupItem::new("copy", "Copy Path").symbol("doc.on.clipboard"));
                if platform::MAC {
                    menu = menu.item(
                        rune::PopupItem::new("share", "Share…").symbol("square.and.arrow.up"),
                    );
                }
                menu = menu
                    .separator()
                    .item(rune::PopupItem::new("split", split).symbol("rectangle.split.2x1"))
                    .item(rune::PopupItem::new("reload", "Reload").symbol("arrow.clockwise"));
                // Printing and PDFs go through WebKit, which only the Mac has.
                if platform::MAC {
                    menu = menu
                        .separator()
                        .item(rune::PopupItem::new("pdf", "Export as PDF…").symbol("doc.richtext"))
                        .item(rune::PopupItem::new("print", "Print…").symbol("printer"));
                }
                tx.popup_menu(menu, "more", |s: &mut App, picked: Option<&str>, tx: &mut Tx| {
                    let cmd = match picked {
                        Some("finder") => Cmd::ShowInFinder,
                        Some("editor") => Cmd::OpenInEditor,
                        Some("copy") => Cmd::CopyPath,
                        Some("reload") => Cmd::Reload,
                        Some("split") => Cmd::ToggleSplit,
                        Some("share") => Cmd::Share,
                        Some("pdf") => Cmd::ExportPdf,
                        Some("print") => Cmd::Print,
                        _ => return,
                    };
                    s.run(cmd, tx);
                });
            }),
        );

    row()
        .key("header")
        .w_full()
        .h(HEADER_HEIGHT)
        .center_y()
        .gap(8.0)
        .window_drag()
        .child(leading)
        .child(row().key("tabs").grow(1.0).min_w(0.0).h_full().center_y().child(strip))
        .child(trailing)
}

fn card(s: &App, cx: &mut Cx<App>, p: &Palette, k: &rune_kit::Kit) -> El {
    let tab = s.tab();
    let width = cx.layout_size("card").map(|z| z[0]).unwrap_or(900.0);
    let split = tab.panes.len() > 1;
    let mut panes = Vec::new();
    for (i, pane) in tab.panes.iter().enumerate() {
        let share = match (split, i) {
            (false, _) => 1.0,
            (true, 0) => tab.split,
            (true, _) => 1.0 - tab.split,
        };
        // Less the 1 point divider between split panes.
        let pane_width = if split { (width - 1.0) * share } else { width };
        let id = pane.id;
        let content = match &pane.doc {
            None => {
                let height = cx.layout_size(&format!("pane-{id}")).map_or(0.0, |z| z[1]);
                crate::welcome::view(s, p, height)
            }
            Some(d) if d.error.is_some() => reader::error(d.error.unwrap(), &d.path, p),
            // WebKit draws the page in a native view laid over this one.
            Some(d) if d.html => {
                let dark = p.dark;
                col()
                    .key(format!("web-{id}"))
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .fill(p.paper)
                    .on_drawn_layout_tx(move |s: &mut App, r: [f32; 4], tx: &mut Tx| {
                        s.web_rects.insert(id, (r, dark));
                        s.place_web(id);
                        tx.live_only();
                    })
            }
            Some(d) => reader::document(s, id, d, pane_width, p),
        };
        let mut c = col()
            .key(format!("pane-{id}"))
            // Switching tabs shows the other document, not both at once.
            .transition(Transition::none())
            .w_full()
            .min_w(0.0)
            .h_full()
            .min_h(0.0)
            .on_press(move |s: &mut App| {
                let tab = s.tab_mut();
                if let Some(i) = tab.panes.iter().position(|p| p.id == id) {
                    tab.focus = i;
                }
            })
            // A press only picks the pane: not a button.
            .role("group")
            .child(content);
        if split && i == tab.focus {
            // Under the card's outline, and clear of its rounded corners.
            c = c.child(
                el().pin(Some(p.radius), Some(1.0), Some(p.radius), None)
                    .h(2.0)
                    .fill(p.accent)
                    .inert(),
            );
        }
        if let Some(f) = s.find.as_ref().filter(|f| f.pane == id) {
            c = c.child(find_bar(f, s.finds_in_html(), pane_width, k));
        }
        panes.push(c);
    }
    let mut panes = panes.into_iter();
    let first = panes.next().unwrap_or_else(el);
    let inner = match panes.next() {
        // Drag or arrow the line between them to share the width differently; double-click
        // evens it.
        Some(second) => rune_kit::SplitPane::horizontal(tab.split, first, second)
            .key("split")
            .min_sizes(200.0, 200.0)
            .handle_size(7.0)
            .divider_color(p.line)
            .label("Resize panes")
            .tab_stop(true)
            .on_change(|s: &mut App, r| s.tab_mut().split = r)
            .on_double_press(|s: &mut App| s.tab_mut().split = 0.5)
            .build(k),
        None => first,
    };
    // The clip is on a box inside: on the card itself it would cut the card's shadow off.
    let card = col()
        .key("card")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .radius(p.radius)
        .fill(p.paper)
        .shadow(1.0, 3.0, p.shadow.alpha(p.shadow.a * 0.5))
        .child(col().w_full().grow(1.0).min_h(0.0).clip_rounded(p.radius).child(inner))
        .child(theme::ring(p.radius, p.line));
    col()
        // Keyed, so the document stays the same element, at the same place, when the sidebar
        // before it comes and goes.
        .key("card-column")
        .grow(1.0)
        .w(0.0)
        .min_w(0.0)
        .h_full()
        .min_h(0.0)
        .pl(if s.sidebar_shown() { 0.0 } else { GUTTER })
        .pr(GUTTER)
        .pb(GUTTER)
        .child(card)
}

/// Find, floating at the top of the pane it searches, `width` points wide.
fn find_bar(f: &FindState, html: bool, width: f32, k: &rune_kit::Kit) -> El {
    let mut bar = rune_kit::FindBar::new(&f.query)
        .placeholder("Find")
        .label("Find in document")
        .width(Some((width - 28.0).clamp(160.0, 380.0)))
        .control_size(rune_kit::ControlSize::Large)
        .previous_shortcut("mod+shift+g")
        .next_shortcut("mod+g")
        .close_shortcut("escape")
        .on_edit(|s: &mut App| &mut s.find.as_mut().expect("find is open").query)
        .on_change(|s: &mut App, tx: &mut Tx| s.find_changed(tx))
        .on_step(|s: &mut App, forward, tx: &mut Tx| s.find_step(forward, tx))
        .on_close(|s: &mut App, tx: &mut Tx| leave_find(s, tx));
    bar = if html {
        // WebKit says only whether a page has the text, not how often.
        let missing = f.web_found == Some(false) && !f.query.text.is_empty();
        bar.status_text(if missing { "No matches" } else { "" })
    } else {
        bar.matches(f.current, f.matches.len())
    };
    row()
        .key("find-bar")
        .absolute(0.0, 10.0)
        .w_full()
        .justify_end()
        .pr(14.0)
        .transition(Transition::none())
        .child(bar.build(k).transition(Transition::none()))
}

/// Closes find and gives the keys back to the document; focus would land on its first link.
fn leave_find(s: &mut App, tx: &mut Tx) {
    s.close_find();
    tx.blur();
}

/// How far ↑ and ↓ move the document.
const LINE: f32 = 40.0;

/// Keys the menus don't cover: Escape closes whatever floats, and ⌘1–9 pick tabs when the
/// native menu isn't there (headless runs).
pub fn on_key(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let mods = crate::menu::chord_mods(ev);
    let plain = !mods.shift && !mods.alt && !mods.ctrl;
    match &ev.key {
        Key::Command('a') if plain && !s.covered() => s.select_all(tx),
        Key::Command('c') if plain && s.select_all.is_some() && !s.covered() => s.copy_all(tx),
        Key::Escape => {
            if s.sheet.is_some() {
                s.sheet = None;
            } else if s.quick_open.is_some() {
                s.quick_open = None;
            } else if s.find.is_some() {
                leave_find(s, tx);
            } else {
                return s.companion.escape();
            }
            true
        }
        _ if s.companion.open && !s.covered() && crate::companion::window_key(s, ev, tx) => true,
        // Reached only when what has focus doesn't use them. PageUp, PageDown, Home and End are
        // Rune's.
        Key::Up | Key::Down if plain && !mods.cmd && !s.covered() => {
            s.scroll_document(if ev.key == Key::Up { -LINE } else { LINE }, tx)
        }
        _ if !crate::menu::installed() => crate::menu::fallback_key(s, ev, tx),
        _ => false,
    }
}

#[allow(dead_code)]
fn unused(_: Color, _: Sheet) {}

/// The sidebar's trailing edge: drag or arrow it to resize, double-click to reset it.
fn sidebar_handle(s: &App, p: &Palette) -> El {
    const STEP: f32 = 8.0;
    let (min, _) = crate::prefs::SIDEBAR_WIDTHS;
    el().key("sidebar-resize")
        .w(8.0)
        .h_full()
        .cursor(rune::Cursor::ResizeColumn)
        .role("separator")
        .orientation(rune::Orientation::Vertical)
        .label("Sidebar width")
        .range_value(s.sidebar_width() as f64, min as f64, s.sidebar_max_width() as f64)
        .range_step(STEP as f64)
        .focus_ring(2.0, -2.0, p.accent)
        .on_step(move |s: &mut App, n, tx: &mut Tx| {
            let width = s.sidebar_width() + n as f32 * STEP;
            let width = width.clamp(min, s.sidebar_max_width()).round();
            s.prefs = crate::prefs::update(|p| p.sidebar_width = width);
            tx.instant();
        })
        .on_drag(move |s: &mut App, d: &mut rune::Drag, _tx: &mut Tx| {
            if d.phase == rune::Phase::Down {
                // A press alone leaves the preference as it is, though it may draw narrower.
                d.data = s.sidebar_width();
                return;
            }
            let width = (d.data + d.dx).clamp(min, s.sidebar_max_width()).round();
            if d.phase != rune::Phase::Up {
                s.prefs.sidebar_width = width;
            } else if d.cancelled() || d.dx == 0.0 {
                s.prefs.sidebar_width = crate::prefs::get().sidebar_width;
            } else {
                s.prefs = crate::prefs::update(|p| p.sidebar_width = width);
            }
        })
        .on_double_press(|s: &mut App| s.prefs = crate::prefs::update(|p| p.sidebar_width = 240.0))
}
