//! The window: a header with the window buttons, tabs and actions; the sidebar; and the document
//! on a rounded card of paper, with find floating over it.

use crate::app::{App, Cmd, DRAWN_DARK, FindState, SYSTEM_DARK};
use crate::icons;
use crate::platform::{self, SHOW_IN_FILES, keys};
use crate::reader;
use crate::theme::{self, GUTTER, HEADER_HEIGHT, Palette, TRAFFIC_LIGHTS_WIDTH};
use rune::{Cx, El, Icon, Key, KeyEvent, Spring, SpringPair, Transition, Tx, col, el, row, text};
use rune_kit::headless::{DragDirection, SplitDragConfig, SplitDragEffect, SplitDragEvent};
use rune_kit::shell::{TabItem, TabOrientation, TabOverflow, TabReorder, TabStrip};
use rune_kit::{ControlSize, IconButton, IconButtonVariant, headless};

pub fn view(s: &App, cx: &mut Cx<App>) -> El {
    cx.press_on_return();
    cx.tab_into_view();
    SYSTEM_DARK.with(|d| d.set(cx.system_dark()));
    let p = s.palette();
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
    let width = cx.window_width();
    if s.window_width.replace(width) != width
        && let Some(waker) = &s.waker
    {
        // Pictures may need more pixels, which `poll` asks for.
        waker();
    }
    let mut layer: Vec<El> = Vec::new();
    if let Some(kind) = s.panel {
        let mut body = crate::sheets::window_view(s, kind, &p, &k, &mut layer);
        if let Some(t) = s.toasts.front() {
            body = body.child(toast(&t.options, &p));
        }
        return window_root(s, body, &k, layer);
    }

    let header = header(s, cx, &p, &k, &mut layer);
    let mut body = row().key("body").w_full().grow(1.0).min_h(0.0);
    // The theme picker takes the sidebar's place, so the document it dresses is never under it.
    let sidebar = match &s.themes {
        Some(picker) => Some(crate::themes::view(s, picker, &p, &k, cx.window_height())),
        None => s.sidebar_shown().then(|| crate::sidebar::view(s, &p, &k)),
    };
    if let Some(sidebar) = sidebar {
        body = body.child(sidebar).child(SIDEBAR_EDGE.view(s, &p).w(8.0));
    }
    body = body.child(card(s, cx, &p, &k));
    if s.companion.open && !(s.themes.is_some() && s.companion_hides_sidebar()) {
        body = body.child(crate::companion::panel(s, &p, &k, &mut layer));
    }

    let mut root = col()
        .key("window")
        .w_full()
        .h_full()
        .fill(p.chrome)
        .child(header)
        .child(body)
        .on_drop_files(|s: &mut App, files: &[std::path::PathBuf], tx: &mut Tx| {
            s.open_paths(files, tx);
        });

    if let Some(t) = s.toasts.front() {
        root = root.child(toast(&t.options, &p));
    }
    let height = cx.window_height();
    if let Some(q) = &s.quick_open {
        crate::quick_open::view(s, q, &p, &k, height, &mut layer);
    }
    if let Some(sheet) = s.sheet {
        crate::sheets::view(s, sheet, &p, &k, height, &mut layer);
    }
    crate::zoom::view(s, cx, &p, &k, &mut layer);
    window_root(s, root, &k, layer)
}

/// Draws the pop-up menus the system doesn't: every one, on Linux.
pub fn draw_menus(app: rune::App<App>) -> rune::App<App> {
    app.on_popup_menu(show_menu)
}

pub fn show_menu(s: &mut App, request: rune::PopupMenuRequest, _tx: &mut Tx) {
    s.popup = Some(request);
}

/// The window's outermost element, the only one Rune tells of the window's focus.
fn window_root(s: &App, content: El, k: &rune_kit::Kit, mut layer: Vec<El>) -> El {
    if let Some(request) = &s.popup {
        let _ = rune_kit::Menu::from_popup_menu(
            "popup",
            request,
            |s: &mut App, picked, tx: &mut Tx| {
                s.popup = None;
                tx.resolve_popup_menu(picked);
            },
        )
        .build(k, &mut layer);
    }
    rune_kit::root(content, layer).on_window_focus(|s: &mut App, focused, _tx: &mut Tx| {
        s.focused = focused;
        crate::windows::set_focused(&s.key, focused);
    })
}

fn toast(message: &str, p: &Palette) -> El {
    let bubble = text(message.to_string())
        .font(theme::ui(12.5, 500.0))
        .color(p.text)
        .px(14.0)
        .py(8.0)
        .radius(p.r(8.0))
        .fill(p.elevated)
        .border(1.0, p.float_line())
        .shadow(6.0, 20.0, p.shadow);
    let toast = headless::Toast::new("toast-text")
        .label(message)
        .live_region(rune::LiveRegion::Polite)
        .content(bubble)
        .build();
    row()
        .key("toast")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .justify_center()
        .items_end()
        .pb(28.0)
        .inert()
        .transition(
            Transition::offset(0.0, 8.0)
                .combined(Transition::opacity())
                .springs(SpringPair::new(Spring::new(0.25, 0.0), Spring::new(0.18, 0.0))),
        )
        .child(toast)
}

pub fn chrome_button(glyph: &'static Icon, label: &str) -> IconButton {
    IconButton::new(glyph)
        .variant(IconButtonVariant::GhostMuted)
        .control_size(ControlSize::Large)
        .help(label)
}

fn header(s: &App, cx: &mut Cx<App>, p: &Palette, k: &rune_kit::Kit, layer: &mut Vec<El>) -> El {
    // Where Rune draws the window's own buttons: always on Windows, and on a Linux desktop that
    // leaves them to the app.
    let insets = cx.chrome_insets();
    let leading = row()
        .gap(2.0)
        .center_y()
        .pl(if platform::MAC { TRAFFIC_LIGHTS_WIDTH } else { GUTTER + insets.leading })
        .child(
            chrome_button(
                &icons::SIDEBAR,
                if s.sidebar_shown() { "Hide Sidebar" } else { "Show Sidebar" },
            )
            .shortcut(keys("mod+ctrl+s"))
            .pressed(s.sidebar_shown())
            .on_press(|s: &mut App, tx: &mut Tx| s.run(Cmd::ToggleSidebar, tx))
            .build(k)
            .key("sidebar-toggle"),
        )
        .child(
            chrome_button(&icons::BACK, "Back")
                .shortcut(keys("mod+["))
                .disabled(!s.can_go(false))
                .on_press(|s: &mut App, tx: &mut Tx| s.run(Cmd::Back, tx))
                .build(k)
                .key("back"),
        )
        .child(
            chrome_button(&icons::FORWARD, "Forward")
                .shortcut(keys("mod+]"))
                .disabled(!s.can_go(true))
                .on_press(|s: &mut App, tx: &mut Tx| s.run(Cmd::Forward, tx))
                .build(k)
                .key("forward"),
        );

    // A tab whose document has a companion edit waiting for review gets a dot.
    let pending = s.companion.pending_review_paths();
    let titles: Vec<(String, String, &'static rune::Icon, bool)> = s
        .tabs
        .iter()
        .map(|t| {
            let waiting = t
                .pane()
                .path()
                .is_some_and(|p| pending.iter().any(|q| std::path::Path::new(q) == p));
            let page = t.pane().path().is_some_and(|p| crate::notion::page_id(p).is_some());
            let glyph = if page { &icons::NOTION } else { &icons::DOC };
            (t.id.to_string(), t.title(), glyph, waiting)
        })
        .collect();
    let active = s.tab().id.to_string();
    let items = titles.iter().map(|(id, title, glyph, waiting)| {
        TabItem::new(id.as_str(), title.as_str())
            .icon(glyph)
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
            chrome_button(&icons::PLUS, "New Tab")
                .shortcut(keys("mod+t"))
                .on_press(|s: &mut App, tx: &mut Tx| s.run(Cmd::NewTab, tx))
                .build(k)
                .key("new-tab"),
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
        .pr(GUTTER + insets.trailing)
        .child(
            chrome_button(&icons::SEARCH, "Quick Open")
                .shortcut(keys("mod+k"))
                .pressed(s.quick_open.is_some())
                .on_press(|s: &mut App, tx: &mut Tx| s.run(Cmd::QuickOpen, tx))
                .build(k)
                .key("quick-open"),
        )
        .child(
            chrome_button(
                &icons::CHAT,
                if s.companion.open { "Hide Companion" } else { "Show Companion" },
            )
            .shortcut(keys("mod+alt+0"))
            .pressed(s.companion.open)
            .on_press(|s: &mut App, tx: &mut Tx| s.run(Cmd::ToggleCompanion, tx))
            .build(k)
            .key("companion"),
        )
        .child(
            chrome_button(&icons::MORE, "More Actions")
                .disabled(s.tab().pane().doc.is_none())
                .build(k)
                .key("more")
                .has_popup(rune::HasPopup::Menu)
                .on_press(|s: &mut App, tx: &mut Tx| {
                    let split =
                        if s.tab().panes.len() > 1 { "Close Split View" } else { "Split View" };
                    let mut menu = rune::PopupMenu::new();
                    menu = if s.notion_page().is_some() {
                        menu.item(
                            rune::PopupItem::new("finder", "Open in Notion")
                                .symbol("arrow.up.right.square"),
                        )
                        .item(rune::PopupItem::new("copy", "Copy Link").symbol("link"))
                    } else {
                        menu.item(
                            rune::PopupItem::new("editor", "Open in Editor")
                                .symbol("square.and.pencil"),
                        )
                        .item(rune::PopupItem::new("finder", SHOW_IN_FILES).symbol("folder"))
                        .item(rune::PopupItem::new("copy", "Copy Path").symbol("doc.on.clipboard"))
                    };
                    if platform::MAC {
                        menu = menu.item(
                            rune::PopupItem::new("share", "Share…").symbol("square.and.arrow.up"),
                        );
                    }
                    menu = menu
                        .separator()
                        .item(rune::PopupItem::new("split", split).symbol("rectangle.split.2x1"))
                        .item(rune::PopupItem::new("reload", "Reload").symbol("arrow.clockwise"));
                    if platform::MAC {
                        menu = menu
                            .separator()
                            .item(
                                rune::PopupItem::new("pdf", "Export as PDF…")
                                    .symbol("doc.richtext"),
                            )
                            .item(rune::PopupItem::new("print", "Print…").symbol("printer"));
                    }
                    tx.popup_menu(
                        menu,
                        "more",
                        |s: &mut App, picked: Option<&str>, tx: &mut Tx| {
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
                        },
                    );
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
            Some(d) if d.error.is_some() => reader::error(d.error.unwrap(), &d.path, id, p),
            // WebKit draws the page, in a native view.
            Some(d) if d.html => {
                let mut page = el().w_full().grow(1.0).min_h(0.0);
                if let Some(slot) = s.web_slots.get(&id) {
                    page = page.native_view(slot);
                }
                let finding = s.find.as_ref().is_some_and(|f| f.pane == id);
                col()
                    .key(format!("web-{id}"))
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .fill(p.paper)
                    .pt(if finding { 56.0 } else { 0.0 })
                    .child(page)
            }
            Some(d) => reader::document(s, id, d, pane_width, p),
        };
        let mut c = col()
            .key(format!("pane-{id}"))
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
        .child(
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .border(1.0, p.line)
                .radius(p.radius)
                .clip_rounded(p.radius)
                .child(inner),
        );
    col()
        // Keyed, so the document stays the same element, at the same place, when the sidebar
        // before it comes and goes.
        .key("card-column")
        .grow(1.0)
        .w(0.0)
        .min_w(0.0)
        .h_full()
        .min_h(0.0)
        .pl(if s.sidebar_shown() || s.themes.is_some() { 0.0 } else { GUTTER })
        .pr(GUTTER)
        .pb(GUTTER)
        .child(card)
}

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

fn leave_find(s: &mut App, tx: &mut Tx) {
    s.close_find();
    tx.blur();
}

const LINE: f32 = 40.0;

/// Keys the menus don't cover: Escape closes whatever floats, and ⌘1–9 pick tabs when the
/// native menu isn't there (headless runs).
pub fn on_key(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let mods = crate::menu::chord_mods(ev);
    let plain = !mods.shift && !mods.alt && !mods.ctrl;
    match &ev.key {
        Key::Command('a') if plain && !s.covered() => s.select_all(tx),
        Key::Escape => {
            if let Some(z) = s.zoomed.take() {
                tx.focus_when_shown(z.id(), tx.focus_visible());
            } else if s.sheet.is_some() {
                s.sheet = None;
            } else if s.quick_open.is_some() {
                s.quick_open = None;
            } else if s.themes.is_some() {
                crate::themes::close(s, tx);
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

pub enum EdgeWidth {
    Live(f32),
    Save(f32),
    Restore,
    Default,
}

pub struct PanelEdge {
    pub key: &'static str,
    pub label: &'static str,
    pub grows: DragDirection,
    pub min: f32,
    pub max: fn(&App) -> f32,
    pub width: fn(&App) -> f32,
    pub set: fn(&mut App, EdgeWidth),
}

impl PanelEdge {
    pub fn view(&self, s: &App, p: &Palette) -> El {
        const STEP: f32 = 8.0;
        let PanelEdge { key, label, grows, min, max, width, set } = *self;
        el().key(key)
            .h_full()
            .cursor(rune::Cursor::ResizeColumn)
            .role("separator")
            .orientation(rune::Orientation::Vertical)
            .label(label)
            .focusable(true)
            .focus_ring(2.0, -2.0, p.accent)
            .range_value(width(s).into(), min.into(), max(s).into())
            .range_step(STEP.into())
            .on_step(move |s: &mut App, n, tx: &mut Tx| {
                let next = (width(s) + grows.apply(n as f32 * STEP)).clamp(min, max(s)).round();
                if next != width(s) {
                    set(s, EdgeWidth::Save(next));
                    tx.instant();
                }
            })
            .on_drag(move |s: &mut App, d: &mut rune::Drag, _tx: &mut Tx| {
                let config = SplitDragConfig::points().direction(grows);
                if d.phase == rune::Phase::Down {
                    let press = SplitDragEvent::press(0.0, width(s), min, max(s));
                    s.edge_drag.step(press, &config);
                    return;
                }
                let moved = s.edge_drag.step(SplitDragEvent::Moved { position: d.dx }, &config);
                if let Some(width) = moved.live() {
                    set(s, EdgeWidth::Live(width.round()));
                }
                if d.phase != rune::Phase::Up || !s.edge_drag.is_dragging() {
                    return;
                }
                let end =
                    if d.cancelled() { SplitDragEvent::Cancel } else { SplitDragEvent::Release };
                match s.edge_drag.step(end, &config).effect {
                    Some(SplitDragEffect::Commit { value, changed: true }) => {
                        set(s, EdgeWidth::Save(value.round()))
                    }
                    _ => set(s, EdgeWidth::Restore),
                }
            })
            .on_double_press(move |s: &mut App| set(s, EdgeWidth::Default))
    }
}

const SIDEBAR_EDGE: PanelEdge = PanelEdge {
    key: "sidebar-resize",
    label: "Sidebar width",
    grows: DragDirection::Forward,
    min: crate::prefs::SIDEBAR_WIDTHS.0,
    max: App::sidebar_max_width,
    width: App::sidebar_width,
    set: |s, width| match width {
        EdgeWidth::Live(w) => s.prefs.sidebar_width = w,
        EdgeWidth::Restore => s.prefs.sidebar_width = crate::prefs::get().sidebar_width,
        EdgeWidth::Save(w) => s.prefs = crate::prefs::update(|p| p.sidebar_width = w),
        EdgeWidth::Default => s.prefs = crate::prefs::update(|p| p.sidebar_width = 240.0),
    },
};
