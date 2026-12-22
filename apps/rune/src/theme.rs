//! Mdow's colours and type, shared by the reader and the window around it. The palette is warm
//! paper in light mode, neutral ink in dark, one clay accent.

use crate::prefs::{Appearance, Prefs};
use crate::rex_themes::{self, RexTheme, Rgba};
use rune::{Color, Family, TextStyle};
use rune_kit::{legible_on_all, over};
use std::cell::RefCell;
use std::collections::HashMap;

pub const HEADER_HEIGHT: f32 = 40.0;
/// The margin between the document card and the window's edges.
pub const GUTTER: f32 = 8.0;
pub const CARD_RADIUS: f32 = 12.0;
/// Room for the close, minimise and zoom buttons at the left of the header.
pub const TRAFFIC_LIGHTS_WIDTH: f32 = 86.0;

/// The interface and code families, embedded from `assets/fonts`.
pub const UI_FAMILY: &str = "Inter Variable";
pub const MONO_FAMILY: &str = "Geist Mono";

pub static FONTS: &[&[u8]] = &[
    include_bytes!("../assets/fonts/Inter-400.ttf"),
    include_bytes!("../assets/fonts/Inter-500.ttf"),
    include_bytes!("../assets/fonts/Inter-600.ttf"),
    include_bytes!("../assets/fonts/Inter-700.ttf"),
    include_bytes!("../assets/fonts/Inter-Italic-400.ttf"),
    include_bytes!("../assets/fonts/Inter-Italic-600.ttf"),
    include_bytes!("../assets/fonts/GeistMono-400.ttf"),
    include_bytes!("../assets/fonts/GeistMono-500.ttf"),
    include_bytes!("../assets/fonts/GeistMono-700.ttf"),
    include_bytes!("../assets/fonts/GeistMono-Italic-400.ttf"),
    include_bytes!("../assets/fonts/Charter-Regular.ttf"),
    include_bytes!("../assets/fonts/Charter-Bold.ttf"),
    include_bytes!("../assets/fonts/Charter-Italic.ttf"),
    include_bytes!("../assets/fonts/Charter-BoldItalic.ttf"),
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    /// Which palette this is, for caches of things drawn in its colours: 0 and 1 are Mdow's
    /// light and dark, anything else a Rex or Omarchy theme.
    pub id: u32,
    pub dark: bool,
    /// The corner radius of the document card and the cards like it.
    pub radius: f32,
    /// The window itself: sidebar, tab bar and the margin around the document.
    pub chrome: Color,
    /// The card the document sits on.
    pub paper: Color,
    /// Things that float: the active tab, menus, the command palette.
    pub elevated: Color,
    /// Recessed areas inside the paper, like code blocks.
    pub well: Color,
    pub track: Color,
    pub text: Color,
    pub secondary: Color,
    pub tertiary: Color,
    pub line: Color,
    pub strong_line: Color,
    pub hover: Color,
    pub selected: Color,
    pub accent: Color,
    pub accent_text: Color,
    pub on_accent: Color,
    pub accent_soft: Color,
    pub selection: Color,
    pub inline_code_bg: Color,
    pub quote_bar: Color,
    pub mark: Color,
    pub find_match: Color,
    pub find_current: Color,
    pub on_find_current: Color,
    pub added: Color,
    pub removed: Color,
    pub shadow: Color,
    /// Syntax colours: comments, keywords, strings, entities and constants.
    pub syntax: [Color; 5],
    /// Alert colours: note, tip, important, warning and caution.
    pub alerts: [Color; 5],
}

/// The id of Mdow's own theme, the default for both light and dark.
pub const MDOW_THEME: &str = "mdow";

/// The themes offered for light or for dark, as (id, name): Mdow's own, then Rex's.
pub fn options(dark: bool) -> impl Iterator<Item = (&'static str, &'static str)> {
    let rex = rex_themes::THEMES.iter().filter(move |t| t.dark == dark).map(|t| (t.id, t.name));
    std::iter::once((MDOW_THEME, "Mdow")).chain(rex)
}

/// The palette of a light or a dark theme. An id that isn't offered there is Mdow's own.
pub fn named(dark: bool, id: &str) -> Palette {
    thread_local! {
        static CACHE: RefCell<HashMap<&'static str, Palette>> = RefCell::new(HashMap::new());
    }
    match rex_themes::THEMES.iter().find(|t| t.id == id && t.dark == dark) {
        Some(t) => {
            CACHE.with(|c| *c.borrow_mut().entry(t.id).or_insert_with(|| Palette::from_rex(t)))
        }
        None => Palette::get(dark),
    }
}

/// The theme picked for light or for dark, as (id, name).
pub fn picked(prefs: &Prefs, dark: bool) -> (&'static str, &'static str) {
    let picked = if dark { &prefs.dark_theme } else { &prefs.light_theme };
    options(dark).find(|(id, _)| id == picked).unwrap_or((MDOW_THEME, "Mdow"))
}

/// The palette for the settings: the theme picked for light or for dark, or with Automatic the
/// Omarchy theme where there is one, else the one picked for the system's light or dark.
pub fn current(prefs: &Prefs, system_dark: bool) -> Palette {
    worn(prefs, prefs.appearance, system_dark)
}

/// The palette for the settings if the appearance were `appearance`.
pub fn worn(prefs: &Prefs, appearance: Appearance, system_dark: bool) -> Palette {
    let own = |dark: bool| named(dark, picked(prefs, dark).0);
    match appearance {
        Appearance::Dark => own(true),
        Appearance::Light => own(false),
        Appearance::System => crate::omarchy::palette().unwrap_or_else(|| own(system_dark)),
    }
}

/// A colour's lightness, chroma and hue, in OKLCH.
fn lch(color: Color) -> (f32, f32, f32) {
    let [l, a, b, _] = color.to_oklab();
    (l, a.hypot(b), b.atan2(a).to_degrees().rem_euclid(360.0))
}

/// How many degrees of hue lie between `color` and the nearest of `others`; none for a grey.
fn apart(color: Color, others: &[Color]) -> f32 {
    let (_, chroma, hue) = lch(color);
    let turn = |c: &Color| ((lch(*c).2 - hue + 540.0).rem_euclid(360.0) - 180.0).abs();
    if chroma < 0.02 { 0.0 } else { others.iter().map(turn).fold(180.0, f32::min) }
}

/// Far enough apart in hue to be told from one another at a glance.
const APART: f32 = 35.0;

/// A light theme's highlighter: its yellow, dark enough there to be read as text, at the
/// lightness of ink on paper that's read through.
fn marker(yellow: Color) -> Color {
    let (_, chroma, hue) = lch(yellow);
    rune::color::oklch_mapped(0.88, chroma, hue)
}

/// The colour of an alert that says "Important": the accent, or where another alert has that hue
/// already, a violet or a pink as strong as the theme's blue. A theme with no blue is drawn in
/// one hue on purpose, and keeps its accent.
fn important(accent: Color, blue: Color, others: &[Color]) -> Color {
    let (l, chroma, hue) = lch(blue);
    if apart(accent, others) >= APART || chroma < 0.02 || !(200.0..310.0).contains(&hue) {
        return accent;
    }
    let made = [305.0, 322.0, 340.0].map(|hue| rune::color::oklch_mapped(l, chroma, hue));
    let best = made.into_iter().max_by(|a, b| apart(*a, others).total_cmp(&apart(*b, others)));
    best.unwrap_or(accent)
}

/// WCAG contrast: 1 for none, 21 for black on white.
pub fn contrast(a: Color, b: Color) -> f64 {
    let (a, b): (f64, f64) = (a.luminance().into(), b.luminance().into());
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// `color` made to read at `target` on surfaces tinted with the colour itself, which shift as it
/// does. Like `legible_on_all`, leaves a colour alone that already reads.
fn legible_on(color: Color, surfaces: impl Fn(Color) -> Vec<Color>, target: f32) -> Color {
    (0..8).fold(color, |c, _| legible_on_all(c, &surfaces(c), target))
}

fn rgb(hex: u32) -> Color {
    rgba(hex, 1.0)
}

fn rgba(hex: u32, alpha: f32) -> Color {
    rune::color::hex(&format!("#{hex:06x}")).unwrap_or(Color::BLACK).alpha(alpha)
}

fn srgb(r: f32, g: f32, b: f32, a: f32) -> Color {
    let byte = |c: f32| (c * 255.0).round() as u32;
    rgba((byte(r) << 16) | (byte(g) << 8) | byte(b), a)
}

impl Palette {
    pub fn get(dark: bool) -> Palette {
        thread_local! {
            static CACHE: RefCell<[Option<Palette>; 2]> = const { RefCell::new([None, None]) };
        }
        CACHE.with(|c| *c.borrow_mut()[dark as usize].get_or_insert_with(|| Palette::build(dark)))
    }

    fn build(dark: bool) -> Palette {
        let pair = |l: u32, d: u32| if dark { rgb(d) } else { rgb(l) };
        // The light theme's warm near-black, and white, at an opacity.
        let ink = |a: f32| if dark { rgba(0xFFFFFF, a) } else { rgba(0x3C2D1E, a) };
        Palette {
            id: dark as u32,
            dark,
            radius: CARD_RADIUS,
            chrome: pair(0xF3F1EB, 0x131313),
            paper: pair(0xFDFCF9, 0x1B1B1B),
            elevated: pair(0xFFFFFF, 0x242424),
            well: pair(0xF5F3ED, 0x161616),
            track: pair(0xF5F3ED, 0x161616),
            text: pair(0x1E1C19, 0xECECEC),
            secondary: pair(0x5C5750, 0xA8A8A8),
            tertiary: pair(0x6C675E, 0x8B8B8B),
            line: if dark { ink(0.08) } else { ink(0.1) },
            strong_line: if dark { ink(0.14) } else { ink(0.16) },
            hover: ink(0.05),
            selected: ink(0.085),
            accent: pair(0xB95A33, 0xE08A66),
            accent_text: pair(0xA3461E, 0xE08A66),
            on_accent: pair(0xFFFFFF, 0x1B1B1B),
            accent_soft: if dark { rgba(0xE08A66, 0.16) } else { rgba(0xB95A33, 0.12) },
            selection: if dark { rgba(0xE08A66, 0.3) } else { rgba(0xD97757, 0.24) },
            inline_code_bg: if dark { rgba(0xFFFFFF, 0.08) } else { srgb(0.24, 0.18, 0.12, 0.07) },
            quote_bar: if dark { rgba(0xFFFFFF, 0.18) } else { srgb(0.24, 0.18, 0.12, 0.18) },
            mark: if dark { srgb(0.95, 0.75, 0.25, 0.35) } else { srgb(1.0, 0.85, 0.35, 0.55) },
            find_match: if dark { srgb(1.0, 0.8, 0.3, 0.22) } else { srgb(1.0, 0.8, 0.3, 0.35) },
            find_current: if dark {
                srgb(1.0, 0.72, 0.25, 0.85)
            } else {
                srgb(1.0, 0.72, 0.2, 0.85)
            },
            on_find_current: pair(0x1E1C19, 0x1B1B1B),
            added: pair(0x247346, 0x74C48F),
            removed: pair(0xB03E37, 0xEC7A70),
            shadow: if dark { rgba(0x000000, 0.5) } else { rgba(0x3C2D1E, 0.12) },
            // Soft enough for paper and ink.
            syntax: [
                pair(0x736E65, 0x808080),
                pair(0xA3456B, 0xE38CB0),
                pair(0x4F7A3A, 0x9CC48A),
                pair(0x7A5AA8, 0xB9A0E8),
                pair(0xA65A1E, 0xE5A574),
            ],
            alerts: [
                pair(0x0969DA, 0x4493F8),
                pair(0x1A7F37, 0x3FB950),
                pair(0x8250DF, 0xAB7DF8),
                pair(0x9A6700, 0xD29922),
                pair(0xCF222E, 0xF85149),
            ],
        }
    }

    /// A Rex theme's colours in Mdow's roles. A light theme's page is its own background, in the
    /// sidebar's tone. A dark one's is a step up from it: a page is lighter than its window.
    fn from_rex(t: &RexTheme) -> Palette {
        let c = |(hex, alpha): Rgba| rune::color::hex(hex).unwrap_or(Color::BLACK).alpha(alpha);
        let (bg, sidebar) = (c(t.bg), c(t.sidebar));
        let (chrome, paper, elevated) = if t.dark {
            (bg, sidebar, c(t.raised))
        } else {
            // Rex's raised tone is half as colourful as its background, so it isn't used here.
            (sidebar, bg, bg.mix(Color::WHITE, 0.6))
        };
        let (text, accent) = (c(t.text), c(t.accent));
        let (red, green, yellow, blue) = (c(t.danger), c(t.success), c(t.warning), c(t.info));
        let marker = if t.dark { yellow } else { marker(yellow) };
        // Keywords wear the accent where it can be told from the other colours of code.
        let keyword = if apart(accent, &[green, blue, yellow]) >= APART { accent } else { red };
        let important = important(accent, blue, &[blue, green, yellow, red]);
        let mut p = Palette {
            id: 0,
            dark: t.dark,
            radius: CARD_RADIUS,
            chrome,
            paper,
            elevated,
            well: chrome,
            track: chrome,
            text,
            secondary: c(t.text_secondary),
            tertiary: c(t.text_tertiary),
            line: c(t.border),
            strong_line: c(t.border_strong),
            hover: c(t.hover),
            selected: c(t.selected),
            accent,
            accent_text: accent,
            on_accent: Color::WHITE,
            accent_soft: c(t.accent_dim),
            selection: accent.alpha(if t.dark { 0.3 } else { 0.24 }),
            inline_code_bg: text.alpha(0.08),
            quote_bar: text.alpha(0.2),
            mark: marker.alpha(if t.dark { 0.28 } else { 0.75 }),
            find_match: marker,
            find_current: accent,
            on_find_current: Color::WHITE,
            added: green,
            removed: red,
            shadow: if t.dark { Color::BLACK.alpha(0.5) } else { text.alpha(0.12) },
            syntax: [c(t.text_tertiary), keyword, green, blue, yellow],
            alerts: [blue, green, important, yellow, red],
        };
        // Rex's quieter text is for a terminal's edges, too faint to read a page's in.
        let surfaces = p.surfaces();
        let least = surfaces.iter().map(|s| contrast(text, *s)).fold(f64::INFINITY, f64::min);
        let secondary = (4.5 * least).sqrt().clamp(4.5, 5.5) as f32;
        p.secondary = legible_on_all(p.secondary, &surfaces, secondary);
        p.tertiary = legible_on_all(p.tertiary, &surfaces, 4.5);
        p.legible()
    }

    /// What the interface's text lies on, plain and under the pointer.
    fn surfaces(&self) -> Vec<Color> {
        let plain = [self.paper, self.chrome, self.elevated];
        plain.into_iter().chain(plain.map(|s| over(self.hover, s))).collect()
    }

    /// This palette with its accent, code, alert and diff colours moved as far as they must be
    /// to read where Mdow puts them, what's drawn on or made from those to match, and an id of
    /// its own.
    pub fn legible(self) -> Palette {
        let Palette { paper, chrome, elevated, well, text, .. } = self;
        let tint = |c: Color| over(c.alpha(if self.dark { 0.09 } else { 0.06 }), paper);
        let alerts = self.alerts.map(|c| legible_on(c, |c| vec![tint(c)], 4.5));
        let diff = |color: Color| {
            let on =
                |c: Color| vec![paper, well, over(c.alpha(0.12), paper), over(c.alpha(0.12), well)];
            legible_on(color, on, 4.5)
        };
        let accent = legible_on_all(self.accent, &[paper, chrome, elevated], 4.5);
        let accent_soft = accent.alpha(self.accent_soft.a);
        let mut linked = self.surfaces();
        linked.extend([well, over(accent_soft, paper)]);
        linked.extend(alerts.map(tint));
        let on_accent = if contrast(Color::BLACK, accent) >= contrast(Color::WHITE, accent) {
            Color::BLACK
        } else {
            Color::WHITE
        };
        let reads = |c: Color| [paper, well].iter().all(|s| contrast(text, over(c, *s)) >= 4.5);
        let find_match = (0..=12)
            .map(|step| self.find_match.alpha(0.4 - step as f32 * 0.02))
            .find(|c| reads(*c))
            .unwrap_or(self.find_match.alpha(0.16));
        let palette = Palette {
            id: 0,
            accent,
            accent_text: legible_on_all(accent, &linked, 4.5),
            on_accent,
            accent_soft,
            find_match,
            find_current: accent,
            on_find_current: on_accent,
            added: diff(self.added),
            removed: diff(self.removed),
            syntax: self.syntax.map(|c| legible_on_all(c, &[well, paper], 4.5)),
            alerts,
            ..self
        };
        // The id names this exact palette to the caches of things drawn in its colours, so it is
        // made from every colour in it. Ids 0 and 1 are Mdow's own light and dark.
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        std::hash::Hash::hash(&format!("{palette:?}"), &mut hasher);
        Palette { id: (std::hash::Hasher::finish(&hasher) as u32).max(2), ..palette }
    }

    pub fn r(&self, pt: f32) -> f32 {
        pt * (self.radius / CARD_RADIUS).min(1.0)
    }

    fn flat(&self) -> bool {
        self.shadow.a == 0.0
    }

    pub fn float_line(&self) -> Color {
        if self.flat() { self.strong_line } else { self.line }
    }

    /// Alert colours: (accent, label) by kind.
    pub fn alert(&self, kind: crate::doc::AlertKind) -> (Color, &'static str) {
        use crate::doc::AlertKind::*;
        let (i, label) = match kind {
            Note => (0, "Note"),
            Tip => (1, "Tip"),
            Important => (2, "Important"),
            Warning => (3, "Warning"),
            Caution => (4, "Caution"),
        };
        (self.alerts[i], label)
    }

    /// Syntax colours for the highlighter's six roles.
    pub fn syntax(&self, tok: crate::highlight::Tok) -> Option<Color> {
        use crate::highlight::Tok::*;
        Some(match tok {
            Plain => return None,
            Comment => self.syntax[0],
            Keyword => self.syntax[1],
            String => self.syntax[2],
            Entity => self.syntax[3],
            Constant => self.syntax[4],
        })
    }

    pub fn kit(&self) -> rune_kit::Kit {
        thread_local! {
            static KIT: RefCell<Vec<(u32, rune_kit::Kit)>> = const { RefCell::new(Vec::new()) };
        }
        let p = *self;
        KIT.with(|c| {
            let mut kits = c.borrow_mut();
            if let Some((_, kit)) = kits.iter().find(|(id, _)| *id == p.id) {
                return kit.clone();
            }
            // Mdow's two, and one other theme: a theme change replaces the last.
            kits.retain(|(id, _)| *id < 2);
            let mut kit = rune_kit::Kit::from_palette(rune_kit::PaletteSeed {
                bg: p.elevated,
                fg: p.text,
                accent: p.accent,
            });
            // The kit makes the rest of its colours up from those three; these are the palette's.
            kit.c.border_focus = p.accent;
            kit.c.border_base = p.line;
            kit.c.surface_raised = p.elevated;
            kit.c.layer_01 = p.track;
            kit.c.text_muted = p.secondary;
            kit.c.text_faint = p.tertiary;
            kit.c.icon_muted = p.secondary;
            kit.c.icon_faint = p.tertiary;
            let knob = if p.id < 2 { Color::WHITE } else { p.paper };
            kit.c.knob = knob;
            kit.c.knob_on = knob;
            kit.c.depth_top = Color::TRANSPARENT;
            kit.c.depth_bottom = Color::TRANSPARENT;
            let mut switch = rune_kit::SwitchLook::flat(&kit);
            if p.id >= 2 {
                // Off, a switch's track is the theme's lines; the kit would tint it more than
                // the theme does.
                kit.c.layer_04 = p.line;
                switch.track_border = 1.0;
                switch.track_border_off = p.strong_line;
            }
            kit.metrics.switch_look = Some(switch);
            kit.metrics.menu = Some(rune_kit::MenuMetrics {
                fill: Some(p.elevated),
                border_color: Some(p.float_line()),
                ..rune_kit::MenuMetrics::kit(&kit)
            });
            kit.metrics.popover = Some(rune_kit::PopoverMetrics {
                border_color: Some(p.float_line()),
                ..rune_kit::PopoverMetrics::kit(&kit)
            });
            kit.radius = rune_kit::Radius {
                xs: p.r(2.0),
                sm: p.r(4.0),
                md: p.r(6.0),
                lg: p.r(8.0),
                xl: p.r(10.0),
            };
            kit.c.danger.bg = p.removed.alpha(0.07);
            kit.c.danger.border = p.removed.alpha(0.22);
            kit.c.danger.icon = p.removed;
            kit.metrics.callout = Some(rune_kit::CalloutMetrics {
                radius: p.r(10.0),
                ..rune_kit::CalloutMetrics::kit(&kit)
            });
            kit.glyph.copy = &crate::icons::COPY;
            kit.glyph.check = &crate::icons::CHECK;
            kit.c.hover = p.hover;
            kit.c.pressed = p.selected;
            kit.c.bg_icon_button_contrast = p.accent;
            kit.c.submit_fg = p.on_accent;
            kit.c.submit_icon = p.on_accent;
            kit.c.submit_highlight = Color::TRANSPARENT;
            kit.c.submit_hover = if p.on_accent.luminance() > 0.5 {
                Color::BLACK.alpha(0.1)
            } else {
                Color::WHITE.alpha(0.12)
            };
            kit.elevation.button_contrast = Vec::new();
            kit.ty.small_medium = ui(12.0, 500.0);
            kit.metrics.button = Some(rune_kit::BySize {
                small: rune_kit::ButtonMetrics {
                    height: 24.0,
                    padding_x: 10.0,
                    radius: p.r(12.0),
                    icon: 11.0,
                },
                ..rune_kit::ButtonMetrics::kit(&kit)
            });
            let icon_button =
                |size, icon| rune_kit::IconButtonMetrics { size, radius: p.r(6.0), icon };
            kit.metrics.icon_button = Some(rune_kit::BySize {
                small: icon_button(24.0, 13.0),
                regular: icon_button(28.0, 15.0),
                large: icon_button(28.0, 17.0),
                ..rune_kit::IconButtonMetrics::kit(&kit)
            });
            kit.metrics.keybind = Some(rune_kit::KeybindMetrics {
                height: 19.0,
                padding_x: 7.0,
                radius: p.r(5.0),
                label: ui(12.0, 500.0),
                fill: Some(p.well),
                text_color: Some(p.secondary),
                border_width: 1.0,
                border_color: p.line,
            });
            if p.flat() {
                let outline = rune::Shadow { spread: 0.5, color: p.line, ..Default::default() };
                kit.elevation.floating = vec![outline];
            }
            kits.push((p.id, kit.clone()));
            kit
        })
    }
}

/// A UI style in Inter.
pub fn ui(size: f32, weight: f32) -> TextStyle {
    TextStyle { family: Family::Named(UI_FAMILY), ..TextStyle::new(size, weight) }
}

/// Geist Mono, for paths, key hints and code.
pub fn mono(size: f32, weight: f32) -> TextStyle {
    TextStyle {
        family: Family::Named(MONO_FAMILY),
        features: "'liga' 0, 'calt' 0",
        ..TextStyle::new(size, weight)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn reads_everywhere(name: &str, p: &Palette) {
        let check = |role: &str, color: Color, surface: Color| {
            let ratio = contrast(color, surface);
            assert!(ratio >= 4.5, "{role} on {}: {ratio:.2} in {name}", surface.hex());
        };
        for surface in [p.paper, p.chrome, p.elevated] {
            check("accent", p.accent, surface);
            for surface in [surface, over(p.hover, surface)] {
                check("text", p.text, surface);
                check("secondary", p.secondary, surface);
                check("tertiary", p.tertiary, surface);
                check("accent text", p.accent_text, surface);
            }
        }
        check("ink on the accent", p.on_accent, p.accent);
        check("the current match", p.on_find_current, p.find_current);
        check("another match", p.text, over(p.find_match, p.paper));
        for color in p.alerts {
            let tint = over(color.alpha(if p.dark { 0.09 } else { 0.06 }), p.paper);
            check("an alert's label", color, tint);
            check("a link in an alert", p.accent_text, tint);
        }
        for color in [p.added, p.removed] {
            check("a diff's mark", color, over(color.alpha(0.12), p.well));
        }
        for token in p.syntax {
            check("code", token, p.well);
            check("code", token, p.paper);
        }
        let step = contrast(p.secondary, p.paper) - contrast(p.tertiary, p.paper);
        assert!(step > 0.4, "secondary stays above tertiary: {step:.2} in {name}");
    }

    #[test]
    fn rex_themes_read_everywhere_and_are_told_apart() {
        let mut ids = std::collections::HashSet::from([MDOW_THEME]);
        let mut palettes = std::collections::HashSet::from([0, 1]);
        for t in rex_themes::THEMES {
            assert!(ids.insert(t.id), "{} is there twice", t.id);
            for (hex, _) in [
                t.bg,
                t.sidebar,
                t.raised,
                t.border,
                t.border_strong,
                t.hover,
                t.selected,
                t.text,
                t.text_secondary,
                t.text_tertiary,
                t.accent,
                t.accent_dim,
                t.danger,
                t.success,
                t.warning,
                t.info,
            ] {
                assert!(rune::color::hex(hex).is_some(), "{hex} in {}", t.id);
            }
            let p = named(t.dark, t.id);
            assert_eq!(p.dark, t.dark);
            assert!(palettes.insert(p.id), "{} has another palette's id", t.id);
            reads_everywhere(t.id, &p);
            let [note, tip, important, warning, caution] = p.alerts;
            let (_, chroma, hue) = lch(note);
            if chroma >= 0.02 && (200.0..310.0).contains(&hue) {
                let near = apart(important, &[note, tip, warning, caution]);
                assert!(near >= 25.0, "Important is {near:.0}° from another alert in {}", t.id);
            }
            let marked = contrast(p.text, over(p.mark, p.paper));
            assert!(marked >= 4.5, "highlighted text: {marked:.2} in {}", t.id);
        }
    }

    #[test]
    fn a_theme_is_only_for_its_own_appearance() {
        assert_eq!(named(true, "alpine-milk"), Palette::get(true), "a light theme");
        assert_eq!(named(false, "no-such-theme"), Palette::get(false));
        assert_eq!(options(false).count() + options(true).count(), rex_themes::THEMES.len() + 2);
    }

    #[test]
    fn mdow_text_stays_readable_too() {
        for p in [Palette::get(false), Palette::get(true)] {
            for surface in [p.paper, p.chrome, p.elevated] {
                for color in [p.secondary, p.tertiary, p.accent_text] {
                    assert!(contrast(color, surface) >= 4.5, "{} {}", color.hex(), surface.hex());
                }
            }
            assert!(contrast(p.on_accent, p.accent) >= 4.5);
            assert!(contrast(p.on_find_current, over(p.find_current, p.paper)) >= 4.5);
            assert!(contrast(p.syntax[0], p.well) >= 4.5);
        }
    }
}
