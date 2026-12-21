//! Mdow's colours and type, shared by the reader and the window around it. The palette is warm
//! paper in light mode, neutral ink in dark, one clay accent.

use rune::{Color, Family, TextStyle};
use std::cell::RefCell;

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
    /// light and dark, anything else an Omarchy theme.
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
    /// What a segmented control's selected segment, in `elevated`, stands out from.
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

/// The palette for a setting: Mdow's own light or dark, or with Automatic the Omarchy theme
/// where there is one, else the system's light or dark.
pub fn current(appearance: crate::prefs::Appearance, system_dark: bool) -> Palette {
    use crate::prefs::Appearance;
    match appearance {
        Appearance::Dark => Palette::get(true),
        Appearance::Light => Palette::get(false),
        Appearance::System => {
            crate::omarchy::palette().unwrap_or_else(|| Palette::get(system_dark))
        }
    }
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
            // Mdow's two, and the Omarchy theme: a theme change replaces the last.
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
            // The companion's pills, and the buttons in the window's bars.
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
