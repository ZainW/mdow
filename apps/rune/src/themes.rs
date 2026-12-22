//! Choosing a theme: the picker (⇧⌘L), which tries each one on the open document, and the galleries
//! in Settings, which set the one for light and the one for dark.
//!
//! The picker stands where the sidebar does, so the document it dresses stays in view and still
//! scrolls. The highlighted theme is worn but not saved: Return keeps it, Escape goes back.

use crate::app::{App, Cmd};
use crate::icons;
use crate::prefs::{self, Appearance, Prefs};
use crate::sheets::setting;
use crate::theme::{self, GUTTER, HEADER_HEIGHT, Palette};
use rune::{El, Family, Key, KeyEvent, TextEdit, TextStyle, Tx, col, el, row, text};
use rune_kit::ScrollBar;
use rune_kit::headless::{Disclosure, RadioGroup, RadioItem};

/// How long the pointer rests on a theme, or typing pauses, before the window wears it. The
/// arrows don't wait: each press asks for the next theme.
const REST: f64 = 0.12;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Choice {
    /// Omarchy's theme where there is one, else the pair picked for the system's light and dark.
    Automatic,
    Theme {
        dark: bool,
        id: &'static str,
        name: &'static str,
    },
}

impl Choice {
    /// What the settings have on now.
    fn saved(prefs: &Prefs, system_dark: bool) -> Choice {
        let omarchy = crate::omarchy::palette().is_some();
        let dark = match prefs.appearance {
            Appearance::System if omarchy => return Choice::Automatic,
            Appearance::System => system_dark,
            other => other == Appearance::Dark,
        };
        let (id, name) = theme::picked(prefs, dark);
        Choice::Theme { dark, id, name }
    }

    fn name(self) -> &'static str {
        match self {
            Choice::Automatic => "Automatic",
            Choice::Theme { name, .. } => name,
        }
    }

    fn key(self) -> String {
        match self {
            Choice::Automatic => "try-automatic".into(),
            Choice::Theme { dark, id, .. } => format!("try-{id}-{}", side(dark)),
        }
    }

    fn palette(self, prefs: &Prefs, system_dark: bool) -> Palette {
        match self {
            Choice::Automatic => theme::worn(prefs, Appearance::System, system_dark),
            Choice::Theme { dark, id, .. } => theme::named(dark, id),
        }
    }

    /// Whether every word typed is in the theme's name, or says which side it's on.
    fn matches(self, words: &[String]) -> bool {
        let said = match self {
            Choice::Automatic => "automatic system omarchy".to_string(),
            Choice::Theme { dark, name, .. } => format!("{} {}", name.to_lowercase(), side(dark)),
        };
        words.iter().all(|w| said.split(' ').any(|s| s.starts_with(w.as_str())))
    }
}

fn side(dark: bool) -> &'static str {
    if dark { "dark" } else { "light" }
}

pub struct ThemePicker {
    pub query: TextEdit,
    /// The choice Return keeps.
    highlighted: Choice,
    /// The theme the pointer is on, until it has rested there long enough to be chosen.
    hovered: Option<Choice>,
    worn: Choice,
    /// When what's lit is to be worn, once the pointer has rested on it or typing has paused.
    wear_at: Option<f64>,
    /// The side listed first: the one that was on when this opened, so that trying a theme from
    /// the other doesn't turn the list over.
    dark_first: bool,
}

impl ThemePicker {
    pub fn new(prefs: &Prefs, system_dark: bool, dark: bool) -> ThemePicker {
        let mut query = TextEdit::new("");
        query.focused = true;
        let saved = Choice::saved(prefs, system_dark);
        ThemePicker {
            query,
            highlighted: saved,
            hovered: None,
            worn: saved,
            wear_at: None,
            dark_first: dark,
        }
    }

    /// The choice under the pointer, else the one Return keeps: what the window is to wear next.
    fn next(&self) -> Choice {
        self.hovered.unwrap_or(self.highlighted)
    }

    fn hover(&mut self, choice: Choice) {
        self.hovered = Some(choice).filter(|c| *c != self.highlighted);
        self.wear_at = None;
    }

    /// The pointer left `choice`'s row: if it was only passing, that comes to nothing.
    fn unhover(&mut self, choice: Choice) {
        if self.hovered == Some(choice) {
            self.hovered = None;
            self.wear_at = None;
        }
    }

    /// The key of the highlighted theme's row.
    pub fn shown_key(&self) -> String {
        self.highlighted.key()
    }

    pub fn palette(&self, prefs: &Prefs, system_dark: bool) -> Palette {
        self.worn.palette(prefs, system_dark)
    }

    fn choices(&self) -> Vec<Choice> {
        let typed = self.query.text.to_lowercase();
        let words: Vec<String> = typed.split_whitespace().map(str::to_string).collect();
        let side =
            |dark| theme::options(dark).map(move |(id, name)| Choice::Theme { dark, id, name });
        std::iter::once(Choice::Automatic)
            .chain(side(self.dark_first))
            .chain(side(!self.dark_first))
            .filter(|c| c.matches(&words))
            .collect()
    }

    pub fn poll(&mut self, now: f64, tx: &mut Tx) -> bool {
        if self.hovered.is_none() && self.highlighted == self.worn {
            self.wear_at = None;
            return false;
        }
        let due = *self.wear_at.get_or_insert(now + REST);
        if now < due {
            tx.wake_at(due);
            return false;
        }
        self.wear(tx);
        true
    }

    fn wear(&mut self, tx: &mut Tx) {
        self.highlighted = self.next();
        self.hovered = None;
        self.worn = self.highlighted;
        self.wear_at = None;
        tx.color_motion(rune::Spring::NONE);
    }

    fn step(&mut self, by: isize, tx: &mut Tx) {
        let choices = self.choices();
        if choices.is_empty() {
            return;
        }
        let n = choices.len() as isize;
        let at = choices.iter().position(|c| *c == self.highlighted).map_or(-by.min(0), |i| {
            // The arrows wrap at the ends; a page stops there.
            let next = i as isize + by;
            if by.abs() == 1 { next.rem_euclid(n) } else { next.clamp(0, n - 1) }
        });
        self.hovered = None;
        self.highlighted = choices[at.clamp(0, n - 1) as usize];
        self.wear(tx);
        tx.scroll_into_view(self.highlighted.key());
    }

    /// Keeps the highlight while it still matches, else moves it to the first that does.
    fn query_changed(&mut self, tx: &mut Tx) {
        let choices = self.choices();
        self.hovered = None;
        self.wear_at = None;
        if let Some(first) = choices.first().filter(|_| !choices.contains(&self.highlighted)) {
            self.highlighted = *first;
        }
        tx.scroll_into_view(self.highlighted.key());
    }
}

/// Saves the highlighted theme and closes the picker.
fn keep(s: &mut App, tx: &mut Tx) {
    let Some(picker) = &s.themes else { return };
    let choice = picker.highlighted;
    if !picker.choices().contains(&choice) {
        return;
    }
    let system_dark = s.system_dark();
    s.prefs = prefs::update(|p| match choice {
        Choice::Automatic => p.appearance = Appearance::System,
        Choice::Theme { dark, id, .. } => p.wear_theme(dark, id, system_dark),
    });
    crate::windows::set_appearance(s.prefs.appearance);
    close(s, tx);
}

/// Closes the picker: the window goes back to what the settings say.
pub fn close(s: &mut App, tx: &mut Tx) {
    if s.themes.take().is_some() {
        tx.color_motion(rune::Spring::NONE);
        tx.blur();
    }
}

pub fn view(s: &App, picker: &ThemePicker, p: &Palette, k: &rune_kit::Kit, height: f32) -> El {
    let saved = Choice::saved(&s.prefs, s.system_dark());
    let choices = picker.choices();
    let typed = !picker.query.text.trim().is_empty();
    let highlighted = choices.contains(&picker.highlighted).then_some(picker.highlighted);
    let field = rune_kit::TextInput::new(&picker.query)
        .placeholder("Search themes")
        .label("Search themes")
        .active_descendant(highlighted.map(Choice::key))
        .leading_icon(&icons::SEARCH)
        .plain()
        .text_style(theme::ui(13.5, 400.0))
        .on_edit(|s: &mut App| &mut s.themes.as_mut().expect("the picker is open").query)
        .on_change(|s: &mut App, tx: &mut Tx| {
            if let Some(picker) = s.themes.as_mut() {
                picker.query_changed(tx);
            }
        })
        .on_key(|s: &mut App, ev: &KeyEvent, tx: &mut Tx| {
            let Some(picker) = s.themes.as_mut() else { return false };
            match &ev.key {
                Key::Down => picker.step(1, tx),
                Key::Up => picker.step(-1, tx),
                Key::PageDown => picker.step(PAGE, tx),
                Key::PageUp => picker.step(-PAGE, tx),
                Key::Enter => keep(s, tx),
                Key::Escape => close(s, tx),
                _ => return false,
            }
            true
        })
        .build(k)
        .key("themes-field");

    let mut list = col().w_full().px(6.0).py(6.0).role("listbox").label("Themes");
    let mut above = None;
    for choice in choices.iter().copied() {
        if let Choice::Theme { dark, .. } = choice
            && above != Some(dark)
        {
            above = Some(dark);
            list = list.child(
                text(if dark { "Dark" } else { "Light" })
                    .font(theme::ui(11.5, 500.0))
                    .color(p.tertiary)
                    .px(8.0)
                    .pt(if typed && list_is_first(choice, &choices) { 4.0 } else { 12.0 })
                    .pb(4.0),
            );
        }
        list = list.child(option(
            choice,
            Some(choice) == highlighted,
            picker.hovered == Some(choice),
            choice == saved,
            s,
            p,
        ));
    }
    if choices.is_empty() {
        list = list.child(
            text("No themes by that name")
                .font(theme::ui(13.0, 400.0))
                .color(p.tertiary)
                .px(8.0)
                .py(10.0),
        );
    }

    let changes = highlighted.is_some_and(|c| c != saved);
    let footer = col()
        .w_full()
        .gap(8.0)
        .px(10.0)
        .py(10.0)
        .border_sides([0.5, 0.0, 0.0, 0.0], p.line)
        .child(
            text(consequence(s, highlighted))
                .font(theme::ui(11.5, 400.0).lh(16.0))
                .color(p.tertiary)
                .px(4.0)
                .truncate(),
        )
        .child(
            row()
                .w_full()
                .gap(6.0)
                .justify_end()
                .child(
                    rune_kit::Button::new(if changes { "Go Back" } else { "Close" })
                        .variant(rune_kit::ButtonVariant::Ghost)
                        .on_press(|s: &mut App, tx: &mut Tx| close(s, tx))
                        .build(k)
                        .key("themes-cancel"),
                )
                .child(
                    rune_kit::Button::new("Keep")
                        .variant(rune_kit::ButtonVariant::Submit)
                        .disabled(!changes)
                        .on_press(|s: &mut App, tx: &mut Tx| keep(s, tx))
                        .build(k)
                        .key("themes-keep"),
                ),
        );
    col()
        .key("themes")
        .ml(GUTTER)
        .w(s.sidebar_width() - GUTTER)
        .h((height - HEADER_HEIGHT - GUTTER).max(0.0))
        .role("dialog")
        .label("Change Theme")
        .radius(p.radius)
        .fill(p.elevated)
        .transition(rune::Transition::none())
        .child(
            // Clipped inside, so the panel's own shadow isn't.
            col()
                .w_full()
                .h_full()
                .border(1.0, p.float_line())
                .radius(p.radius)
                .clip_rounded(p.radius)
                .child(
                    row()
                        .w_full()
                        .px(8.0)
                        .py(4.0)
                        .border_sides([0.0, 0.0, 0.5, 0.0], p.line)
                        .child(field.grow(1.0)),
                )
                .child(
                    col()
                        .key("themes-list")
                        .w_full()
                        .grow(1.0)
                        .min_h(0.0)
                        .scroll(rune::ScrollSpec { stick_bottom: false })
                        .child(list)
                        .scroll_bar(k),
                )
                .child(footer),
        )
}

/// How many themes Page Up and Page Down pass.
const PAGE: isize = 8;

fn list_is_first(choice: Choice, choices: &[Choice]) -> bool {
    choices.first() == Some(&choice)
}

/// What keeping a theme does beyond its colours, or how to go about it. Short enough for one line
/// of the narrowest sidebar.
fn consequence(s: &App, choice: Option<Choice>) -> &'static str {
    let automatic = s.prefs.appearance == Appearance::System;
    match choice {
        None => "",
        Some(Choice::Automatic) if crate::omarchy::palette().is_some() => "Follows Omarchy",
        Some(Choice::Automatic) => "Follows your system",
        Some(Choice::Theme { dark, .. })
            if automatic && !prefs::shows_in_automatic(dark, s.system_dark()) =>
        {
            "Turns Automatic off"
        }
        _ => "↑ ↓ to try, Return to keep",
    }
}

/// `on` is the choice Return keeps; `hovered` has the pointer on it but isn't chosen yet.
fn option(choice: Choice, on: bool, hovered: bool, saved: bool, s: &App, p: &Palette) -> El {
    let t = choice.palette(&s.prefs, s.system_dark());
    let name = choice.name();
    let mut option = row()
        .key(choice.key())
        .w_full()
        .h(40.0)
        .gap(10.0)
        .center_y()
        .px(8.0)
        .radius(p.r(6.0))
        .role("option")
        .label(name)
        .checked(on)
        .fill(match (on, hovered) {
            (true, _) => p.accent_soft,
            (_, true) => p.hover,
            _ => rune::Color::TRANSPARENT,
        })
        .press(p.selected)
        .motion(rune::Spring::NONE)
        .on_pointer_move_local(move |s: &mut App, _, tx: &mut Tx| match s.themes.as_mut() {
            Some(picker) if picker.next() != choice => picker.hover(choice),
            _ => tx.live_only(),
        })
        .on_hover_change(move |s: &mut App, over, _: &mut Tx| {
            if let Some(picker) = s.themes.as_mut().filter(|_| !over) {
                picker.unhover(choice);
            }
        })
        .on_press(move |s: &mut App, tx: &mut Tx| {
            if let Some(picker) = s.themes.as_mut() {
                picker.highlighted = choice;
            }
            keep(s, tx);
        })
        .child(chip(&t, p))
        .child(
            text(name)
                .font(theme::ui(13.0, 500.0))
                .color(p.text)
                .truncate()
                .help_when_truncated(name)
                .min_w(0.0)
                .grow(1.0),
        );
    if saved {
        option = option.child(rune::icon(&icons::CHECK, 13.0).color(p.accent_text));
    }
    option
}

/// Text in the reading face, for the "Aa" of a miniature.
fn specimen(size: f32) -> TextStyle {
    TextStyle { family: Family::Named("Charter"), ..TextStyle::new(size, 700.0) }
}

/// A theme at the size of an icon: its window, and the corner of a page with a letter on it.
fn chip(t: &Palette, p: &Palette) -> El {
    let radius = p.r(5.0);
    let page = row()
        .absolute(9.0, 5.0)
        .w(31.0)
        .h(23.0)
        .gap(3.0)
        .center_y()
        .justify_center()
        .radius(p.r(3.0))
        .fill(t.paper)
        .border(1.0, t.line)
        .child(text("A").font(specimen(12.0)).color(t.text))
        .child(el().size(6.0, 6.0).radius(3.0).fill(t.accent));
    row()
        .w(40.0)
        .h(28.0)
        .fill(t.chrome)
        .border(1.0, p.line)
        .radius(radius)
        .clip_rounded(radius)
        .inert()
        .child(page)
}

const SWATCH_WIDTH: f32 = 118.0;
/// Around a swatch's picture and name, inside the card that takes its hover and its ring.
const SWATCH_PAD: f32 = 4.0;

/// The theme for light or for dark in Settings: a row that names it and unfolds the others.
pub fn gallery(s: &App, dark: bool, p: &Palette) -> El {
    let title = if dark { "Dark theme" } else { "Light theme" };
    let key = if dark { "dark-theme" } else { "light-theme" };
    let (id, name) = theme::picked(&s.prefs, dark);
    let shown = s.themes_shown == Some(dark);
    let turn = if shown { std::f32::consts::FRAC_PI_2 } else { 0.0 };
    let shows = row()
        .gap(8.0)
        .center_y()
        .h(28.0)
        .child(text(name).font(theme::ui(12.5, 500.0)).color(p.secondary))
        .child(chip(&theme::named(dark, id), p))
        .child(rune::icon(&icons::CHEVRON_RIGHT, 12.0).color(p.tertiary).rotate(turn));
    Disclosure::new(key, shown)
        .trigger_key(key)
        .trigger(setting(title, None, shows, p).label(format!("{title}: {name}")))
        .content_with(|| swatches(dark, id, p).transition(rune::Transition::opacity()))
        .on_toggle(move |s: &mut App| {
            s.themes_shown = if s.themes_shown == Some(dark) { None } else { Some(dark) }
        })
        .build()
        .w_full()
        .gap(8.0)
}

/// The way from Settings to the picker.
pub fn try_them(p: &Palette, k: &rune_kit::Kit) -> El {
    let button = rune_kit::Button::new("Try Themes")
        .variant(rune_kit::ButtonVariant::Outline)
        .on_press(|s: &mut App, tx: &mut Tx| s.run(Cmd::Themes, tx))
        .build(k)
        .key("try-themes");
    let keys = crate::platform::keys("mod+shift+l");
    let detail = format!("See each one on the page you’re reading. {keys} from any document.");
    setting("Try them on", Some(&detail), button, p)
}

/// The themes for light or for dark, each drawn in its own colours. One Tab stop: the arrows
/// walk them.
fn swatches(dark: bool, picked: &str, p: &Palette) -> El {
    let items = theme::options(dark).map(|(id, name)| {
        let chosen = id == picked;
        RadioItem::new(id, name).checked(chosen).visual(swatch(dark, id, name, chosen, p))
    });
    RadioGroup::new(if dark { "dark-themes" } else { "light-themes" })
        .label(if dark { "Dark themes" } else { "Light themes" })
        .container(row().w_full().flex_wrap().gaps(4.0, 4.0))
        .items(items)
        .on_select_tx(move |s: &mut App, _: usize, id: &str, tx: &mut Tx| {
            s.prefs = prefs::update(|pr| pr.pick_theme(dark, id));
            tx.color_motion(rune::Spring::NONE);
            // The arrows choose as they go, on past the edge of what's in view.
            tx.scroll_into_view(swatch_key(dark, id));
        })
        .build()
        // The pictures line up under the row's title, not the cards around them.
        .ml(-SWATCH_PAD)
}

fn swatch_key(dark: bool, id: &str) -> String {
    format!("theme-{id}-{}", side(dark))
}

/// A theme in little: its sidebar, and a page with a heading, a link and a block of code.
fn swatch(dark: bool, id: &str, name: &str, chosen: bool, p: &Palette) -> El {
    let t = theme::named(dark, id);
    let bar = |w: f32, color| el().w(w).h(3.0).radius(1.5).fill(color);
    let sidebar = col()
        .w(24.0)
        .h_full()
        .pt(9.0)
        .pl(6.0)
        .gap(5.0)
        .child(bar(12.0, t.accent))
        .child(bar(9.0, t.tertiary.alpha(0.6)))
        .child(bar(11.0, t.tertiary.alpha(0.6)));
    let code = row()
        .w_full()
        .h(13.0)
        .gap(3.0)
        .px(5.0)
        .center_y()
        .radius(p.r(3.0))
        .fill(t.well)
        .border(0.5, t.line)
        .child(bar(11.0, t.syntax[1]))
        .child(bar(14.0, t.syntax[3]))
        .child(bar(16.0, t.syntax[2]))
        .child(bar(6.0, t.syntax[4]));
    let page = col()
        .absolute(24.0, 7.0)
        .w(92.0)
        .h(72.0)
        .pt(6.0)
        .pl(8.0)
        // Its right edge is past the window's, as its bottom is.
        .pr(14.0)
        .gap(5.0)
        .radius(p.r(5.0))
        .fill(t.paper)
        .border(1.0, t.line)
        .child(
            row()
                .gap(5.0)
                .center_y()
                .h(15.0)
                .child(text("Aa").font(specimen(14.0)).color(t.text))
                .child(bar(22.0, t.secondary))
                .child(bar(14.0, t.accent_text)),
        )
        .child(code);
    let radius = p.r(8.0);
    let window = row()
        .w_full()
        .h(62.0)
        .radius(radius)
        .clip_rounded(radius)
        .fill(t.chrome)
        .border(1.0, p.line)
        .inert()
        .child(sidebar)
        .child(page);
    let label = row().w_full().h(16.0).center_y().px(2.0).child(
        text(name)
            .font(theme::ui(12.0, 400.0))
            .color(if chosen { p.text } else { p.secondary })
            .truncate()
            .shrink()
            .min_w(0.0)
            .help_when_truncated(name),
    );
    let card = col()
        .key(swatch_key(dark, id))
        .w(SWATCH_WIDTH)
        .p_all(SWATCH_PAD)
        .gap(5.0)
        .radius(p.r(12.0))
        .child(window)
        .child(label);
    if chosen { card.outline(2.0, 0.0, p.accent) } else { card.hover(p.hover) }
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
    use crate::media::Asset;
    use rune::{Env, Mods, Runtime};

    fn runtime(system_dark: bool, paths: Vec<std::path::PathBuf>) -> Runtime<App> {
        let app = App::new("test".into(), paths);
        let env = Env { system_dark, scale: 1.0 };
        let mut rt = Runtime::new(app, crate::ui::view, (1100.0, 800.0), env);
        rt.poll = Some(|s, now, tx| s.poll(now, tx));
        rt.frame(0.0);
        rt.frame(0.1);
        rt
    }

    fn open(rt: &mut Runtime<App>) {
        rt.update(|s, tx| s.run(Cmd::Themes, tx));
        rt.frame(1.0 / 60.0);
    }

    fn press(rt: &mut Runtime<App>, key: Key) {
        rt.key(KeyEvent { key, mods: Mods::default() });
        rt.frame(1.0 / 60.0);
    }

    fn search(rt: &mut Runtime<App>, query: &str) {
        rt.update(|s, tx| {
            let picker = s.themes.as_mut().unwrap();
            picker.query.replace_text(query);
            picker.query_changed(tx);
        });
        rt.frame(1.0 / 60.0);
    }

    fn highlighted(rt: &Runtime<App>) -> &'static str {
        rt.state.themes.as_ref().unwrap().next().name()
    }

    #[test]
    fn the_arrows_try_a_theme_on_and_escape_puts_the_old_one_back() {
        let mut rt = runtime(false, Vec::new());
        let before = rt.state.palette();
        open(&mut rt);
        assert_eq!(highlighted(&rt), "Mdow", "it opens on what's on");
        assert_eq!(rt.state.palette(), before);
        press(&mut rt, Key::Down);
        let (id, name) = theme::options(false).nth(1).unwrap();
        assert_eq!((highlighted(&rt), rt.state.palette()), (name, theme::named(false, id)));
        assert_eq!(prefs::get(), Prefs::default(), "nothing is saved");
        press(&mut rt, Key::Escape);
        assert!(rt.state.themes.is_none());
        assert_eq!(rt.state.palette(), before);
        assert_eq!(prefs::get(), Prefs::default());
    }

    #[test]
    fn what_is_kept_is_what_was_seen() {
        for system_dark in [false, true] {
            for appearance in Appearance::ALL {
                for (query, dark) in [("coastal", false), ("neon", true)] {
                    prefs::update(|p| *p = Prefs { appearance, ..Prefs::default() });
                    let mut rt = runtime(system_dark, Vec::new());
                    open(&mut rt);
                    search(&mut rt, query);
                    rt.frame(1.0);
                    let seen = rt.state.palette();
                    assert_ne!(seen.id, theme::current(&prefs::get(), system_dark).id);
                    press(&mut rt, Key::Enter);
                    assert!(rt.state.themes.is_none());
                    assert_eq!(rt.state.palette(), seen);
                    let stays = appearance == Appearance::System && dark == system_dark;
                    let expected = if stays { appearance } else { Appearance::of(dark) };
                    assert_eq!(prefs::get().appearance, expected, "Automatic stays if it can");
                }
            }
        }
    }

    #[test]
    fn a_theme_is_worn_once_the_pointer_rests_on_it() {
        let mut rt = runtime(false, Vec::new());
        let before = rt.state.palette();
        open(&mut rt);
        let at = |rt: &Runtime<App>, id: &str| rt.find(&format!("try-{id}-light")).unwrap();
        for id in ["alpine-milk", "buttercream-diner", "coastal-linen"] {
            let (x, y) = at(&rt, id);
            rt.pointer_move(x, y);
            rt.frame(1.0 / 60.0);
            assert_eq!(rt.state.palette(), before, "only passing");
        }
        assert_eq!(highlighted(&rt), "Coastal Linen", "the highlight doesn't wait");
        rt.frame(0.2);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.palette(), theme::named(false, "coastal-linen"));
        // Off the list to look at the page: it stays on.
        rt.pointer_move(800.0, 400.0);
        rt.frame(1.0);
        assert_eq!(rt.state.palette(), theme::named(false, "coastal-linen"));
        rt.click("try-glacier-mint-light");
        rt.frame(1.0 / 60.0);
        assert_eq!(prefs::get().light_theme, "glacier-mint", "a click keeps it");
    }

    #[test]
    fn the_picker_never_covers_the_document() {
        let rect = |rt: &Runtime<App>, key: &str| rt.presented(key).unwrap().0;
        let mut rt = runtime(false, Vec::new());
        for sidebar in [true, false] {
            rt.update(|s, _| s.prefs = prefs::update(|p| p.sidebar_open = sidebar));
            rt.frame(1.0);
            let before = rect(&rt, "card-column");
            open(&mut rt);
            rt.frame(1.0);
            let (panel, page) = (rect(&rt, "themes"), rect(&rt, "card-column"));
            assert!(panel[0] + panel[2] <= page[0]);
            assert!(!sidebar || page == before, "the page stays put where the sidebar was open");
            rt.update(|s, tx| s.run(Cmd::ToggleSidebar, tx));
            rt.frame(1.0);
            assert!(rt.state.themes.is_none());
            assert_eq!(rt.state.sidebar_shown(), !sidebar);
        }
    }

    #[test]
    fn a_theme_only_passed_over_is_neither_worn_nor_kept() {
        let mut rt = runtime(false, Vec::new());
        open(&mut rt);
        press(&mut rt, Key::Down);
        let chosen = rt.state.palette();
        let pass = |rt: &mut Runtime<App>| {
            let (x, y) = rt.find("try-coastal-linen-light").unwrap();
            rt.pointer_move(x, y);
            rt.frame(1.0 / 60.0);
            assert_eq!(highlighted(rt), "Coastal Linen");
        };
        pass(&mut rt);
        rt.pointer_move(800.0, 400.0);
        for _ in 0..30 {
            rt.frame(1.0 / 60.0);
        }
        assert_eq!(rt.state.palette(), chosen, "off it before it was worn");
        pass(&mut rt);
        press(&mut rt, Key::Enter);
        assert!(rt.state.themes.is_none());
        assert_eq!(rt.state.palette(), chosen, "Return keeps the one on the page");
    }

    #[test]
    fn the_arrows_bring_the_swatch_they_choose_into_view() {
        let app = App::new("test".into(), Vec::new());
        let env = Env { system_dark: true, scale: 1.0 };
        let mut rt = Runtime::new(app, crate::ui::view, (560.0, 680.0), env);
        rt.update(|s, _| {
            s.sheet = Some(crate::app::Sheet::Settings);
            s.themes_shown = Some(true);
        });
        rt.frame(0.0);
        rt.frame(1.0);
        rt.click("theme-mdow-dark");
        rt.frame(1.0);
        for _ in 0..20 {
            press(&mut rt, Key::Right);
            rt.frame(1.0);
            let key = swatch_key(true, &prefs::get().dark_theme);
            let (swatch, body) =
                (rt.presented(&key).unwrap().0, rt.presented("sheet-body").unwrap().0);
            assert!(swatch[1] >= body[1] && swatch[1] + swatch[3] <= body[1] + body[3], "{key}");
        }
        assert_eq!(prefs::get().dark_theme, theme::options(true).nth(20).unwrap().0);
    }

    #[test]
    fn typing_finds_themes_by_the_start_of_a_word_or_by_side() {
        let mut picker = ThemePicker::new(&Prefs::default(), false, false);
        let mut found = |query: &str| {
            picker.query.replace_text(query);
            picker.choices().into_iter().map(Choice::name).collect::<Vec<_>>()
        };
        assert_eq!(found("haze"), ["Heliotrope Haze"]);
        assert_eq!(found("mer li"), ["Merino Light"]);
        assert_eq!(found("dark").len(), theme::options(true).count());
        assert!(found("zzz").is_empty());

        let mut rt = runtime(false, Vec::new());
        open(&mut rt);
        search(&mut rt, "zzz");
        press(&mut rt, Key::Down);
        press(&mut rt, Key::Enter);
        assert!(rt.state.themes.is_some(), "nothing to keep");
        assert_eq!(prefs::get(), Prefs::default());
    }

    #[test]
    fn a_formula_never_shows_its_source_between_two_themes() {
        let dir = crate::tests::TempDir::new("themes");
        let path = dir.join("a.md");
        std::fs::write(&path, "Inline $x^2$.\n\n$$\ny^2\n$$\n").unwrap();
        let mut rt = runtime(false, Vec::new());
        rt.state.media.setup(std::sync::Arc::new(|| {}));
        rt.update(|s, tx| s.run(Cmd::Open(vec![path]), tx));
        let settle = |rt: &mut Runtime<App>| {
            for _ in 0..500 {
                rt.frame(1.0 / 60.0);
                if !rt.state.media.loading() {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(4));
            }
            panic!("the formulas were never drawn");
        };
        settle(&mut rt);
        open(&mut rt);
        for _ in 0..6 {
            press(&mut rt, Key::Down);
            let (s, mut wanted) = (&rt.state, Vec::new());
            for block in &s.tab().pane().doc.as_ref().unwrap().doc.blocks {
                crate::reader::blocks::wanted(block, &s.read_style(), &mut wanted);
            }
            assert_eq!(wanted.len(), 2);
            for formula in &wanted {
                let (_, asset) = s.media.formula(|p| formula.key(p), s.palette().id);
                assert!(matches!(asset, Some(Asset::Ready(..))), "drawn, in one or the other");
            }
        }
        settle(&mut rt);
    }
}
