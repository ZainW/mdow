//! The Companion section of Settings: what it runs on, whether it's connected, and the model new
//! conversations start with. Drawn in the look of `crate::sheets`' groups.

use super::agents::Agent;
use super::picker::{self, PickerFor};
use super::types::Availability;
use crate::app::App;
use crate::sheets::{dropdown, group, setting};
use crate::theme::{self, Palette};
use rune::{El, HasPopup, Tx, el, row, text};

/// The section, with the searchable model picker mounted in `layer`. Push `layer` after the
/// Settings sheet, so the picker sits above it: inside the sheet its scroll view would clip it.
pub fn settings_group_layered(s: &App, p: &Palette, k: &rune_kit::Kit, layer: &mut Vec<El>) -> El {
    picker::overlay(s, PickerFor::Settings, p, k, layer);
    companion_group(s, p, k)
}

fn companion_group(s: &App, p: &Palette, k: &rune_kit::Kit) -> El {
    let c = &s.companion;
    let agent = c.agent;
    let saved = s.prefs.companion_model.clone();
    let available = c.status.as_ref().is_some_and(|st| st.availability == Availability::Available);
    let status_text = match &c.status {
        None => "Not started".to_string(),
        Some(st) if st.availability == Availability::Available => {
            format!("Connected to {} {}", agent.name(), st.version.clone().unwrap_or_default())
                .trim()
                .to_string()
        }
        Some(st) => st.detail.clone().unwrap_or_else(|| "Not connected".into()),
    };
    let status = row()
        .gap(8.0)
        .center_y()
        .max_w(280.0)
        .child(el().size(6.0, 6.0).radius(3.0).fill(if available { p.accent } else { p.tertiary }))
        .child(
            text(status_text)
                .font(theme::ui(12.5, 400.0))
                .color(p.secondary)
                .wrap()
                .align(rune::Align::End)
                .shrink(),
        );

    let model_name = match &saved {
        None => "OpenCode’s default".to_string(),
        Some(v) => c
            .models
            .options
            .iter()
            .find(|o| &o.value == v)
            .map(|o| o.name.clone())
            .unwrap_or_else(|| v.clone()),
    };
    let model = if c.models.options.is_empty() {
        text(model_name).font(theme::mono(11.5, 400.0)).color(p.secondary)
    } else {
        dropdown("companion-default-model", "Default model", &model_name, HasPopup::Dialog, p, k)
            .expanded(c.picker == Some(PickerFor::Settings))
            .on_press(|s: &mut App, tx: &mut Tx| picker::open(s, PickerFor::Settings, tx))
    };

    let agent_menu =
        dropdown("companion-settings-agent", "Agent", agent.name(), HasPopup::Menu, p, k).on_press(
            |s: &mut App, tx: &mut Tx| {
                let current = s.companion.agent;
                let mut menu = rune::PopupMenu::new();
                for a in Agent::ALL {
                    menu = menu
                        .item(rune::PopupItem::new(a.raw(), a.menu_label()).checked(a == current));
                }
                tx.popup_menu(
                    menu,
                    "companion-settings-agent",
                    |s: &mut App, picked: Option<&str>, _tx: &mut Tx| {
                        if let Some(a) = picked.and_then(Agent::from_raw) {
                            s.companion.choose_agent(a);
                        }
                    },
                );
            },
        );
    let mut rows = vec![
        setting("Agent", Some("New chats use this agent."), agent_menu, p),
        setting("Status", None, status, p),
    ];
    if !agent.is_acp() {
        rows.push(setting("Default model", Some("New chats start with this model."), model, p));
    }
    group("Companion", p, rows)
        .key("companion-settings")
        .child(
            text(match agent {
                Agent::OpenCode => "OpenCode runs on this computer with the providers you’ve signed in to. You can also switch models in the companion.".to_string(),
                _ => format!("{} runs on this computer with your own plan. Choose its model in the companion.", agent.process()),
            })
                .font(theme::ui(12.0, 400.0).lh(17.0))
                .color(p.tertiary)
                .wrap()
                .px(14.0)
                .pt(2.0),
        )
}
