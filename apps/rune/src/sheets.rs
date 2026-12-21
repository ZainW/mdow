//! Settings (⌘,) and Keyboard Shortcuts (⌘/): windows of their own in Mdow's style
//! (`window_view`), or sheets over the window in headless runs, which have one window.

use crate::app::{App, Sheet};
use crate::icons;
use crate::prefs::{self, Appearance, BodyFont, CodeFont, LineSpacing, ReadingWidth};
use crate::theme::{self, Palette};
use crate::ui::chrome_button;
use rune::{El, Tx, col, el, row, text};
use rune_kit::ScrollBar;
use std::time::Duration;

/// How long a stepper is held before it repeats, and how often after.
const REPEAT_DELAY: Duration = Duration::from_millis(400);
const REPEAT_EVERY: Duration = Duration::from_millis(60);

pub fn view(
    s: &App,
    sheet: Sheet,
    p: &Palette,
    k: &rune_kit::Kit,
    window_height: f32,
    above: &mut Vec<El>,
) -> El {
    let height = (window_height - 160.0).clamp(240.0, 600.0);
    let (title, body) = match sheet {
        Sheet::Settings => ("Settings", settings(s, p, k, above)),
        Sheet::Shortcuts => ("Keyboard Shortcuts", shortcuts(p)),
    };
    let radius = p.r(14.0);
    let panel = col()
        .key("sheet")
        .w(560.0)
        .radius(radius)
        .fill(p.elevated)
        .shadow(20.0, 60.0, p.shadow)
        // Clipped inside, so the panel's own shadow isn't.
        .child(
            col()
                .w_full()
                .clip_rounded(radius)
                .child(
                    row()
                        .w_full()
                        .h(48.0)
                        .center_y()
                        .px(20.0)
                        .border_sides([0.0, 0.0, 0.5, 0.0], p.line)
                        .child(text(title).font(theme::ui(15.0, 600.0)).color(p.text).grow(1.0))
                        .child(
                            chrome_button("sheet-close", &icons::CLOSE, "Close", p, true, None)
                                .on_press(|s: &mut App| s.sheet = None),
                        ),
                )
                .child(
                    col()
                        .key("sheet-body")
                        .w_full()
                        .h(height)
                        .scroll(rune::ScrollSpec { stick_bottom: false })
                        .child(body)
                        .scroll_bar(k),
                ),
        )
        .child(theme::ring(radius, p.float_line()))
        .transition(rune::Transition::opacity());
    col()
        .key("sheet-backdrop")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .center()
        .fill(rune::Color::BLACK.alpha(if p.dark { 0.35 } else { 0.12 }))
        .modal(true, |s: &mut App| s.sheet = None)
        .label(title)
        .child(panel)
}

/// Settings or Keyboard Shortcuts filling a window of their own.
pub fn window_view(
    s: &App,
    sheet: Sheet,
    p: &Palette,
    k: &rune_kit::Kit,
    above: &mut Vec<El>,
) -> El {
    let (title, body) = match sheet {
        Sheet::Settings => ("Settings", settings(s, p, k, above)),
        Sheet::Shortcuts => ("Keyboard Shortcuts", shortcuts(p)),
    };
    col()
        .key("panel-window")
        .w_full()
        .h_full()
        .fill(p.elevated)
        .child(
            row()
                .w_full()
                .h(theme::HEADER_HEIGHT)
                .center()
                .window_drag()
                .border_sides([0.0, 0.0, 0.5, 0.0], p.line)
                .child(text(title).font(theme::ui(13.0, 600.0)).color(p.text)),
        )
        .child(
            col()
                .key("sheet-body")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(rune::ScrollSpec { stick_bottom: false })
                .child(body)
                .scroll_bar(k),
        )
}

fn group(title: &str, p: &Palette, rows: Vec<El>) -> El {
    let mut box_ = col().w_full().radius(p.r(10.0)).fill(p.paper).border(1.0, p.line);
    let n = rows.len();
    for (i, r) in rows.into_iter().enumerate() {
        let r = r.px(14.0).py(10.0);
        box_ = box_.child(if i + 1 < n { r.border_sides([0.0, 0.0, 0.5, 0.0], p.line) } else { r });
    }
    col()
        .w_full()
        .gap(8.0)
        .child(
            text(title.to_uppercase())
                .font(rune::TextStyle { tracking: 0.5, ..theme::ui(10.5, 600.0) })
                .color(p.tertiary)
                .px(14.0),
        )
        .child(box_)
}

fn setting(label: &str, detail: Option<&str>, control: El, p: &Palette) -> El {
    let mut left = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(text(label.to_string()).font(theme::ui(13.0, 500.0)).color(p.text));
    if let Some(d) = detail {
        left = left.child(
            text(d.to_string()).font(theme::ui(11.5, 400.0).lh(16.0)).color(p.tertiary).wrap(),
        );
    }
    row().w_full().gap(16.0).center_y().child(left).child(control)
}

/// A setting that's on or off. The whole row flips it, as its label would on a web page.
fn switch(
    key: &'static str,
    label: &str,
    detail: &str,
    on: bool,
    flip: fn(&mut prefs::Prefs),
    p: &Palette,
    k: &rune_kit::Kit,
) -> El {
    let control = rune_kit::Switch::new(on)
        .label(label)
        .hide_label()
        .on_toggle(move |s: &mut App| s.prefs = prefs::update(flip))
        .build(k)
        .key(key);
    setting(label, Some(detail), control, p)
        .key(format!("{key}-row"))
        .on_background_press(move |s: &mut App| s.prefs = prefs::update(flip))
}

fn text_size(pr: &prefs::Prefs) -> String {
    format!("{} pt", pr.text_size.round() as i32)
}

/// A value between a minus and a plus. `step` moves it, up or down; `value` words it.
fn stepper(
    less: (&'static str, &'static str, bool),
    more: (&'static str, &'static str, bool),
    value: fn(&prefs::Prefs) -> String,
    step: fn(&mut prefs::Prefs, bool),
    pr: &prefs::Prefs,
    p: &Palette,
) -> El {
    let run = move |s: &mut App, up: bool, tx: &mut Tx| {
        s.prefs = prefs::update(|pr| step(pr, up));
        tx.announce(value(&s.prefs), rune::LiveRegion::Polite);
    };
    let button = |(key, label, enabled): (&'static str, &'static str, bool), up: bool| {
        let glyph = if up { &icons::PLUS } else { &icons::MINUS };
        chrome_button(key, glyph, label, p, enabled, None)
            // Held, it steps again and again, as a stepper does.
            .on_drag(move |s: &mut App, d: &mut rune::Drag, tx: &mut Tx| {
                let wait = match d.phase {
                    rune::Phase::Down => REPEAT_DELAY,
                    rune::Phase::Move if tx.drag_repeat() => REPEAT_EVERY,
                    _ => return,
                };
                run(s, up, tx);
                tx.drag_repeat_after(wait);
            })
            // The pointer's step came with the press.
            .on_press_tx(move |s: &mut App, tx: &mut Tx| {
                if tx.press_point().is_none() {
                    run(s, up, tx);
                }
            })
    };
    row()
        .gap(4.0)
        .center_y()
        .child(button(less, false))
        .child(
            text(value(pr))
                .font(rune::TextStyle { features: "'tnum' 1", ..theme::ui(12.5, 500.0) })
                .color(p.text)
                .w(48.0)
                .align(rune::Align::Center),
        )
        .child(button(more, true))
}

/// A native pop-up menu button for the setting `name`, listing `options`. `shown` is the name of
/// the current one, which may be from another system and not in the list.
fn picker(
    key: &'static str,
    name: &str,
    current: usize,
    shown: &'static str,
    options: Vec<(String, String)>,
    p: &Palette,
    pick: fn(&mut App, &str),
) -> El {
    let current = current.to_string();
    row()
        .key(key)
        .h(28.0)
        .gap(6.0)
        .center_y()
        .px(10.0)
        .radius(p.r(6.0))
        .fill(p.well)
        .border(1.0, p.line)
        .hover(p.hover)
        .press(p.selected)
        .role("combobox")
        .label(format!("{name}: {shown}"))
        .has_popup(rune::HasPopup::Menu)
        .focusable(true)
        .child(text(shown).font(theme::ui(12.5, 500.0)).color(p.text))
        .child(rune::icon(&icons::CHEVRON_DOWN, 12.0).color(p.tertiary))
        .on_press_tx(move |_s: &mut App, tx: &mut Tx| {
            let menu = rune::PopupMenu::picker(options.clone(), &current);
            tx.popup_menu(menu, key, move |s: &mut App, picked: Option<&str>, _tx: &mut Tx| {
                if let Some(id) = picked {
                    pick(s, id);
                }
            });
        })
}

fn segmented<T: Copy + PartialEq + 'static>(
    label: &str,
    all: &'static [T],
    current: T,
    name: fn(T) -> &'static str,
    k: &rune_kit::Kit,
    set: fn(&mut prefs::Prefs, T),
) -> El {
    let labels: Vec<&str> = all.iter().map(|v| name(*v)).collect();
    let selected = all.iter().position(|v| *v == current);
    rune_kit::SegmentedControl::new(&labels, selected)
        .label(label)
        .fit()
        .on_pick(move |s: &mut App, i: usize, tx: &mut Tx| {
            if let Some(v) = all.get(i).copied() {
                let theme = s.prefs.appearance;
                s.prefs = prefs::update(|pr| set(pr, v));
                if s.prefs.appearance != theme {
                    // Text and paper would fade through the same grey.
                    tx.color_motion(rune::Spring::NONE);
                }
            }
        })
        .build(k)
}

fn settings(s: &App, p: &Palette, k: &rune_kit::Kit, above: &mut Vec<El>) -> El {
    let pr = &s.prefs;
    let appearance =
        segmented("Theme", &Appearance::ALL, pr.appearance, Appearance::name, k, |pr, v| {
            pr.appearance = v
        });
    let body_font = picker(
        "body-font",
        "Text font",
        BodyFont::ALL.iter().position(|f| *f == pr.body_font).unwrap_or(0),
        pr.body_font.name(),
        BodyFont::ALL
            .iter()
            .enumerate()
            .filter(|(_, f)| f.offered())
            .map(|(i, f)| (i.to_string(), f.name().to_string()))
            .collect(),
        p,
        |s, id| {
            if let Some(f) = id.parse::<usize>().ok().and_then(|i| BodyFont::ALL.get(i).copied()) {
                s.prefs = prefs::update(|pr| pr.body_font = f);
            }
        },
    );
    let code_font = picker(
        "code-font",
        "Code font",
        CodeFont::ALL.iter().position(|f| *f == pr.code_font).unwrap_or(0),
        pr.code_font.name(),
        CodeFont::ALL
            .iter()
            .enumerate()
            .filter(|(_, f)| f.offered())
            .map(|(i, f)| (i.to_string(), f.name().to_string()))
            .collect(),
        p,
        |s, id| {
            if let Some(f) = id.parse::<usize>().ok().and_then(|i| CodeFont::ALL.get(i).copied()) {
                s.prefs = prefs::update(|pr| pr.code_font = f);
            }
        },
    );
    let spacing = segmented(
        "Line spacing",
        &LineSpacing::ALL,
        pr.line_spacing,
        LineSpacing::name,
        k,
        |pr, v| pr.line_spacing = v,
    );
    let width = segmented(
        "Text width",
        &ReadingWidth::ALL,
        pr.reading_width,
        ReadingWidth::name,
        k,
        |pr, v| pr.reading_width = v,
    );
    let size = stepper(
        ("text-smaller", "Smaller Text", pr.text_size > prefs::TEXT_SIZES.0),
        ("text-larger", "Larger Text", pr.text_size < prefs::TEXT_SIZES.1),
        text_size,
        |pr, up| {
            let step = if up { 1.0 } else { -1.0 };
            pr.text_size = (pr.text_size + step).clamp(prefs::TEXT_SIZES.0, prefs::TEXT_SIZES.1);
        },
        pr,
        p,
    );
    let zoom = stepper(
        ("zoom-out", "Zoom Out", pr.can_zoom_out()),
        ("zoom-in", "Zoom In", pr.can_zoom_in()),
        |pr| format!("{}%", (pr.zoom * 100.0).round() as i32),
        |pr, up| if up { pr.zoom_in() } else { pr.zoom_out() },
        pr,
        p,
    );
    let reset = rune_kit::Button::new("Reset Reading Settings")
        .variant(rune_kit::ButtonVariant::Ghost)
        .disabled(pr.reading_is_default())
        .on_press(|s: &mut App| s.prefs = prefs::update(|pr| pr.reset_reading()))
        .build(k)
        .key("reset-reading");
    let theme_help = if crate::omarchy::palette().is_some() {
        "Automatic follows your Omarchy theme."
    } else {
        "Automatic follows your system."
    };
    let mut documents = vec![
        switch(
            "open-in-tabs",
            "Open documents in tabs",
            "When off, a document replaces the one you’re reading.",
            pr.open_in_tabs,
            |pr| pr.open_in_tabs = !pr.open_in_tabs,
            p,
            k,
        ),
        switch(
            "reload-on-change",
            "Reload when the file changes",
            "Updates the page and keeps your place.",
            pr.reload_on_change,
            |pr| pr.reload_on_change = !pr.reload_on_change,
            p,
            k,
        ),
    ];
    // Elsewhere an HTML page is drawn as a document, in the theme's colours already.
    if crate::platform::MAC {
        documents.push(switch(
            "darken-html",
            "Darken HTML pages",
            "Inverts pages that have no dark version when Mdow is dark.",
            pr.darken_html,
            |pr| pr.darken_html = !pr.darken_html,
            p,
            k,
        ));
    }

    col()
        .w_full()
        .gap(18.0)
        .p_all(20.0)
        .child(group("Appearance", p, vec![setting("Theme", Some(theme_help), appearance, p)]))
        .child(
            col()
                .w_full()
                .gap(8.0)
                .child(group(
                    "Reading",
                    p,
                    vec![
                        setting("Text font", None, body_font, p),
                        setting("Code font", None, code_font, p),
                        setting("Text size", None, size, p),
                        setting(
                            "Zoom",
                            Some("Multiplies the text size. Zoom In and Zoom Out change this."),
                            zoom,
                            p,
                        ),
                        setting("Line spacing", None, spacing, p),
                        setting("Text width", None, width, p),
                    ],
                ))
                .child(row().w_full().justify_end().child(reset)),
        )
        .child(group("Documents", p, documents))
        .child(crate::companion::settings_group_layered(s, p, k, above))
}

/// Every command with a shortcut, grouped as the menus are.
pub const SHORTCUTS: &[(&str, &[(&str, &str)])] = &[
    (
        "File",
        &[
            ("New Window", "⌘N"),
            ("New Tab", "⌘T"),
            ("Open…", "⌘O"),
            ("Open Folder…", "⇧⌘O"),
            ("Close Tab", "⌘W"),
            ("Close Window", "⇧⌘W"),
            ("Reload", "⌘R"),
            ("Show in Finder", "⌥⌘R"),
            ("Open in Editor", "⇧⌘E"),
            ("Copy Path", "⌥⌘C"),
        ],
    ),
    (
        "Find",
        &[
            ("Find in Document…", "⌘F"),
            ("Find in Folder…", "⇧⌘F"),
            ("Find Next", "⌘G"),
            ("Find Previous", "⇧⌘G"),
            ("Use Selection for Find", "⌘E"),
            ("Quick Open…", "⌘K"),
        ],
    ),
    (
        "View",
        &[
            ("Toggle Sidebar", "⌃⌘S"),
            ("Show Outline", "⌃⌘1"),
            ("Show Files", "⌃⌘2"),
            ("Show Recents", "⌃⌘3"),
            ("Show Search", "⌃⌘4"),
            ("Toggle Companion", "⌥⌘0"),
            ("Toggle Split View", "⌘\\"),
            ("Actual Size", "⌘0"),
            ("Zoom In", "⌘+"),
            ("Zoom Out", "⌘-"),
            ("Enter Full Screen", "⌃⌘F"),
        ],
    ),
    (
        "Go",
        &[("Back", "⌘["), ("Forward", "⌘]"), ("Previous Heading", "⌥⌘↑"), ("Next Heading", "⌥⌘↓")],
    ),
    (
        "Window",
        &[
            ("Previous Tab", "⇧⌘[ or ⌃⇧⇥"),
            ("Next Tab", "⇧⌘] or ⌃⇥"),
            ("Go to Tab 1–8 or Last Tab", "⌘1–⌘9"),
        ],
    ),
    ("App", &[("Settings…", "⌘,"), ("Keyboard Shortcuts", "⌘/"), ("Quit", "⌘Q")]),
];

/// Shortcuts for things only the Mac build does.
const MAC_ONLY_KEYS: &[&str] = &["⌃⌘F"];

fn shortcuts(p: &Palette) -> El {
    let mut c = col().w_full().gap(18.0).p_all(20.0);
    for (title, items) in SHORTCUTS {
        let rows: Vec<El> = items
            .iter()
            .filter(|(_, keys)| crate::platform::MAC || !MAC_ONLY_KEYS.contains(keys))
            .map(|(label, keys)| {
                let (label, keys) = (crate::platform::label(label), crate::platform::label(keys));
                row()
                    .w_full()
                    .center_y()
                    .child(
                        text(label.to_string())
                            .font(theme::ui(13.0, 400.0))
                            .color(p.text)
                            .grow(1.0),
                    )
                    .child(
                        text(keys.to_string())
                            .font(theme::ui(12.0, 500.0))
                            .color(p.secondary)
                            .px(7.0)
                            .py(2.0)
                            .radius(p.r(5.0))
                            .fill(p.well)
                            .border(1.0, p.line),
                    )
            })
            .collect();
        c = c.child(group(title, p, rows));
    }
    c.child(el().h(4.0))
}

trait Pad {
    fn p_all(self, v: f32) -> Self;
}
impl Pad for El {
    fn p_all(self, v: f32) -> Self {
        self.px(v).py(v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Key, KeyEvent, Mods, Runtime};

    fn runtime() -> Runtime<App> {
        let env = Env { system_dark: false, scale: 2.0 };
        let app = App::new("test".into(), Vec::new());
        let mut rt = Runtime::new(app, crate::ui::view, (1100.0, 1400.0), env);
        rt.update(|s, _| s.sheet = Some(Sheet::Settings));
        rt.frame(0.0);
        rt.frame(1.0);
        rt
    }

    #[test]
    fn a_switch_flips_once_from_anywhere_in_its_row() {
        let mut rt = runtime();
        rt.click("open-in-tabs");
        rt.frame(1.0 / 60.0);
        assert!(!rt.state.prefs.open_in_tabs, "the switch itself");
        let row = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("open-in-tabs-row"));
        let [x, y, _, h] = row.expect("the row").rect;
        rt.pointer_down(x + 20.0, y + h / 2.0);
        rt.pointer_up(x + 20.0, y + h / 2.0);
        rt.frame(1.0 / 60.0);
        assert!(rt.state.prefs.open_in_tabs, "its label");
    }

    #[test]
    fn a_stepper_steps_once_a_press_and_again_while_held() {
        let mut rt = runtime();
        let size = |rt: &Runtime<App>| rt.state.prefs.text_size;
        rt.click("text-larger");
        rt.frame(1.0);
        assert_eq!(size(&rt), 17.0, "a click");
        rt.update(|_, tx| tx.focus("text-larger", true));
        rt.key(KeyEvent { key: Key::Enter, mods: Mods::default() });
        rt.frame(1.0 / 60.0);
        assert_eq!(size(&rt), 18.0, "the keyboard");

        let (x, y) = rt.find("text-larger").unwrap();
        rt.pointer_down(x, y);
        rt.frame(0.3);
        assert_eq!(size(&rt), 19.0, "not yet repeating");
        for _ in 0..240 {
            rt.frame(1.0 / 60.0);
        }
        assert_eq!(size(&rt), prefs::TEXT_SIZES.1, "stops at the end");
        rt.pointer_up(x, y);
        rt.frame(1.0);
        assert_eq!(size(&rt), prefs::TEXT_SIZES.1);
    }

    #[test]
    fn reset_waits_for_something_to_reset() {
        let mut rt = runtime();
        rt.click("reset-reading");
        assert!(rt.state.prefs.reading_is_default());
        rt.update(|s, _| s.prefs = prefs::update(|p| p.line_spacing = LineSpacing::Relaxed));
        rt.frame(1.0 / 60.0);
        assert!(!rt.state.prefs.reading_is_default());
        rt.click("reset-reading");
        assert!(rt.state.prefs.reading_is_default());
    }

    #[test]
    fn each_shortcut_has_one_row_and_one_name() {
        let mut seen = std::collections::HashSet::new();
        for (name, _) in SHORTCUTS.iter().flat_map(|(_, rows)| rows.iter()) {
            assert!(seen.insert(name), "{name} is listed twice");
        }
    }
}
