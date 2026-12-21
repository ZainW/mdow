//! The companion panel: setup states, the conversation and the composer.

use super::agents::Agent;
use super::icons as ci;
use super::logic::{self, DiffKind};
use super::picker::{self, PickerFor};
use super::types::*;
use crate::app::App;
use crate::files::LinkTarget;
use crate::icons;
use crate::theme::{self, GUTTER, Palette};
use rune::{
    Color, Cursor, Drag, El, Family, GrowthSpec, HasPopup, Icon, Key, KeyEvent, LiveRegion,
    LoopSpec, Orientation, PopupItem, PopupMenu, ScrollSpec, Span, Spring, TextStyle, Tx, col, el,
    icon, rich, row, text,
};
use rune_kit::ScrollBar;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Room the document card keeps when the panel is dragged wide.
pub const MIN_CARD: f32 = 360.0;
/// The widest a disclosure's row grows, inside the narrowest panel.
const ROW_MAX: f32 = super::MIN_WIDTH - 40.0;
/// Space between the panel's content and the document card (whose own gutter adds 8 points).
const LEADING: f32 = 4.0;
/// Space between the panel's content and the window's right edge, matching the card's gutter.
const TRAILING: f32 = GUTTER;

// MARK: Style

/// Charter, for the assistant's prose and the empty state's greeting.
fn serif(size: f32, weight: f32) -> TextStyle {
    TextStyle { family: Family::Named("Charter"), ..TextStyle::new(size, weight) }
}

#[derive(Clone, Copy, PartialEq)]
enum Pill {
    /// Filled with the accent.
    Primary,
    /// A hairline outline.
    Secondary,
    /// Text that gains a soft fill on hover.
    Quiet,
}

/// A small pill button.
fn pill(
    key: impl Into<String>,
    glyph: Option<&'static Icon>,
    label: &str,
    kind: Pill,
    p: &Palette,
) -> El {
    let fg = match kind {
        Pill::Primary => p.on_accent,
        Pill::Secondary => p.text,
        Pill::Quiet => p.secondary,
    };
    let mut b = row()
        .key(key.into())
        .h(24.0)
        .px(10.0)
        .gap(4.0)
        .center_y()
        .radius(p.r(12.0))
        .role("button")
        .label(label.to_string())
        .focusable(true)
        .press_scale(0.97);
    if let Some(g) = glyph {
        b = b.child(icon(g, 11.0).color(fg));
    }
    b = b.child(text(label.to_string()).font(theme::ui(12.0, 500.0)).color(fg));
    match kind {
        // Away from the label's own shade, so it stays readable.
        Pill::Primary if p.on_accent.luminance() > 0.5 => {
            b.fill(p.accent).hover(Color::BLACK.alpha(0.1))
        }
        Pill::Primary => b.fill(p.accent).hover(Color::WHITE.alpha(0.12)),
        Pill::Secondary => b.border(1.0, p.strong_line).hover(p.hover).press(p.selected),
        Pill::Quiet => b.hover(p.hover).press(p.selected),
    }
}

/// A square icon button with a soft rounded fill on hover, like the window's chrome buttons.
fn icon_button(
    key: impl Into<String>,
    glyph: &'static Icon,
    label: &str,
    side: f32,
    size: f32,
    p: &Palette,
    enabled: bool,
) -> El {
    let color = if enabled { p.secondary } else { p.tertiary.alpha(0.6) };
    let b = row()
        .key(key.into())
        .size(side, side)
        .center()
        .radius(p.r(7.0))
        .role("button")
        .label(label.to_string())
        .help(label.to_string())
        .child(icon(glyph, size).color(color));
    if enabled { b.hover(p.hover).press(p.selected).focusable(true) } else { b.disabled(true) }
}

/// A flat card: a fill and a hairline border.
fn card(radius: f32, fill: Color, border: Color, p: &Palette) -> El {
    col().radius(p.r(radius)).fill(fill).border(1.0, border)
}

/// Three dots that fade in turn (still under Reduce Motion).
fn activity_dots(p: &Palette) -> El {
    let mut r = row().gap(3.0).center_y().inert().a11y_hidden();
    for i in 0..3 {
        r = r.child(el().size(4.0, 4.0).radius(2.0).fill(p.accent).looping(LoopSpec::opacity(
            0.72,
            i as f64 * 0.13,
            0.25,
            1.0,
        )));
    }
    r
}

pub(super) fn hairline(p: &Palette) -> El {
    el().w_full().h(1.0).border_sides([0.0, 0.0, 0.5, 0.0], p.line)
}

/// A compact row that expands to show more: a label, a chevron, and the content below it. Used
/// for reasoning, tool calls and sources.
fn disclosure(
    id: String,
    expanded: bool,
    label: El,
    content: impl FnOnce() -> El,
    p: &Palette,
) -> El {
    let toggle = id.clone();
    let header = row()
        .key(format!("dis-{id}"))
        .self_start()
        .max_w(ROW_MAX)
        .min_w(0.0)
        .h(24.0)
        .px(6.0)
        .ml(-6.0)
        .gap(6.0)
        .center_y()
        .radius(p.r(6.0))
        .hover(p.hover)
        .press(p.selected)
        .role("button")
        .focusable(true)
        .expanded(expanded)
        .on_press(move |s: &mut App| s.companion.toggle_expanded(&toggle))
        .child(label)
        .child(icon(&icons::CHEVRON_RIGHT, 10.0).color(p.tertiary).rotate(if expanded {
            std::f32::consts::FRAC_PI_2
        } else {
            0.0
        }));
    let mut c = col().w_full().gap(4.0).child(header);
    if expanded {
        c = c.child(content().transition(rune::Transition::opacity()));
    }
    c
}

// MARK: Panel

/// The widest the panel may be: its own limit, or the room the window leaves the document.
fn max_width(s: &App) -> f32 {
    let sidebar = if s.sidebar_shown() { s.prefs.sidebar_width } else { 0.0 };
    let room = s.window_width.get() - sidebar - MIN_CARD;
    room.clamp(super::MIN_WIDTH, super::MAX_WIDTH).round()
}

/// The width the panel draws at: the dragged width, or less in a narrow window.
fn shown_width(s: &App) -> f32 {
    s.companion.width.clamp(super::MIN_WIDTH, max_width(s)).round()
}

/// The panel's leading edge: drag it or use the arrow keys to resize, double-click for the
/// default width. Escape puts a drag back. A setting wider than `max` stays until the panel
/// draws at another width.
fn resize_handle(width: f32, max: f32, p: &Palette) -> El {
    el().key("companion-resize")
        .absolute(-5.0, 0.0)
        .w(10.0)
        .h_full()
        .cursor(Cursor::ResizeColumn)
        .role("separator")
        .label("Companion width")
        .orientation(Orientation::Vertical)
        .focusable(true)
        .focus_ring(2.0, -2.0, p.accent)
        .range_value(width.into(), super::MIN_WIDTH.into(), max.into())
        .range_step(8.0)
        // Left moves the edge left, which widens the panel.
        .on_step(move |s: &mut App, n: i32, _tx: &mut Tx| {
            let next = (width - n as f32 * 8.0).clamp(super::MIN_WIDTH, max);
            if next != width {
                s.companion.width = next;
                super::save_width(next);
            }
        })
        .on_drag(move |s: &mut App, d: &mut Drag, _tx: &mut Tx| {
            if d.phase == rune::Phase::Down {
                d.data = width;
                s.companion.width_before = Some(s.companion.width);
                return;
            }
            let c = &mut s.companion;
            if d.dx != 0.0 {
                let next = (d.data - d.dx).clamp(super::MIN_WIDTH, max);
                c.width = c.width_before.filter(|_| next == d.data).unwrap_or(next);
            }
            if d.phase == rune::Phase::Up {
                let before = c.width_before.take();
                match before {
                    Some(before) if d.cancelled() => c.width = before,
                    _ => super::save_width(c.width),
                }
            }
        })
        .on_double_press(|s: &mut App| {
            s.companion.width = super::DEFAULT_WIDTH;
            super::save_width(super::DEFAULT_WIDTH);
        })
}

pub fn panel(s: &App, p: &Palette, k: &rune_kit::Kit) -> El {
    let c = &s.companion;
    let ready = c.is_available();
    let no_models = ready && !c.models.stale && c.models.options.is_empty();
    let width = shown_width(s);
    let mut root = col()
        .key("companion")
        .w(width)
        .h_full()
        .min_h(0.0)
        .fill(p.chrome)
        .role("complementary")
        .label("Companion")
        .on_key(panel_key)
        .transition(rune::Transition::opacity())
        .child(header(s, p));
    if !ready {
        root = root.child(setup(c.agent, c.status.as_ref(), p));
    } else if no_models && c.conversation.messages.is_empty() && !c.agent.is_acp() {
        root = root.child(setup_message(
            c.agent,
            "Connect a model provider",
            "OpenCode has no models yet. Sign in to a provider, then check again:",
            None,
            &["opencode auth login"],
            p,
        ));
    } else if c.conversation.messages.is_empty() {
        root = root.child(empty_state(s, p, k));
    } else {
        root = root.child(messages(s, p));
        if let Some(notice) = notice(c, p) {
            root = root.child(notice.pt(6.0));
        }
        if let Some(change) = c.conversation.pending_change() {
            root = root.child(review_bar(s, change, p));
        }
        root = root.child(composer(s, p, k, false));
    }
    root = root.child(resize_handle(width, max_width(s), p));
    // The model picker draws in the panel's own tree: it comes after the card in the window,
    // so it sits above it, and nothing here clips it.
    if let Some(popover) = picker::popover(s, PickerFor::Composer, p, k) {
        root = root.child(popover);
    }
    root
}

/// Something that failed outside a reply: an edit that couldn't be accepted, a model that
/// couldn't be switched. A reply's own failure shows in the transcript.
fn notice(c: &super::Companion, p: &Palette) -> Option<El> {
    let failed =
        c.conversation.messages.last().is_some_and(|m| m.status == Some(MessageStatus::Error));
    let error = c.conversation.error.as_deref().filter(|_| !failed)?;
    let note = note("companion-notice".into(), &ci::WARNING, error, p);
    Some(row().w_full().pl(LEADING).pr(TRAILING).child(note))
}

/// ⌘↩ accepts the pending edit and ⌘⌫ declines it (unless the composer has the keys); ⌘.
/// stops the response. A held key decides one edit, not the next to come.
pub fn panel_key(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if !ev.mods.cmd {
        return false;
    }
    let pending = s.companion.conversation.pending_change().and_then(|c| c.permission_id.clone());
    match (&ev.key, pending) {
        (Key::Enter, Some(id)) => {
            if !tx.key_repeat() {
                s.companion.review(&id, Decision::Approve);
            }
            true
        }
        (Key::Backspace, Some(id)) if !s.companion.composer.focused => {
            if !tx.key_repeat() {
                s.companion.review(&id, Decision::Reject);
            }
            true
        }
        (Key::Command('.'), _) if s.companion.conversation.streaming => {
            s.companion.stop();
            true
        }
        _ => false,
    }
}

/// The agent's name in the header, as a menu of agents: "Codex ▾". Another agent starts a
/// new chat.
fn header(s: &App, p: &Palette) -> El {
    let c = &s.companion;
    let agent = c.agent;
    let started = !c.conversation.messages.is_empty();
    let version = c
        .status
        .as_ref()
        .filter(|s| s.availability == Availability::Available)
        .and_then(|s| s.version.clone());
    let help = match (version, started) {
        (Some(v), _) => format!("Change Agent ({} {v})", agent.name()),
        (None, true) => "Change Agent (starts a new chat)".to_string(),
        (None, false) => "Change Agent".to_string(),
    };
    let chip = row()
        .key("companion-agent")
        .h(28.0)
        .ml(-6.0)
        .px(6.0)
        .gap(6.0)
        .center_y()
        .radius(p.r(7.0))
        .hover(p.hover)
        .press(p.selected)
        .role("button")
        .has_popup(HasPopup::Menu)
        .label(format!("Agent: {}", agent.name()))
        .help(help)
        .focusable(true)
        .child(text(agent.name()).font(theme::ui(13.0, 600.0)).color(p.text))
        .child(icon(&icons::CHEVRON_DOWN, 9.0).color(p.tertiary))
        .on_press_tx(|s: &mut App, tx: &mut Tx| open_agent_menu(s, tx));
    row()
        .key("companion-header")
        .w_full()
        .h(40.0)
        .gap(8.0)
        .center_y()
        .pl(LEADING)
        .pr(TRAILING)
        .child(chip)
        .child(el().grow(1.0))
        .child(
            icon_button("companion-new-chat", &ci::NEW_CHAT, "New Chat", 28.0, 15.0, p, started)
                .on_press(|s: &mut App| s.companion.new_chat()),
        )
}

fn open_agent_menu(s: &mut App, tx: &mut Tx) {
    let current = s.companion.agent;
    let mut menu = PopupMenu::new();
    for agent in Agent::ALL {
        menu = menu.item(PopupItem::new(agent.raw(), agent.menu_label()).checked(agent == current));
    }
    tx.popup_menu(menu, "companion-agent", |s: &mut App, picked: Option<&str>, _tx: &mut Tx| {
        if let Some(agent) = picked.and_then(Agent::from_raw) {
            s.companion.choose_agent(agent);
            s.companion.composer.focused = true;
        }
    });
}

// MARK: Setup

fn setup(agent: Agent, status: Option<&RuntimeStatus>, p: &Palette) -> El {
    let Some(status) = status else {
        return row()
            .key("companion-starting")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .center()
            .gap(8.0)
            .child(activity_dots(p))
            .child(
                text(format!("Starting {}…", agent.name()))
                    .font(theme::ui(12.5, 500.0))
                    .color(p.secondary),
            );
    };
    let name = agent.name();
    match status.availability {
        Availability::Missing => {
            let message = match agent {
                Agent::OpenCode => "Install OpenCode 2, then sign in to a provider:".to_string(),
                Agent::Claude => "Claude uses your Claude plan through Claude Code. Install it, then sign in with /login:".to_string(),
                Agent::Codex => "Codex uses your ChatGPT plan. Install it, then sign in:".to_string(),
                Agent::Cursor => "Cursor uses your Cursor plan and can’t edit documents here. Install it, then sign in:".to_string(),
            };
            let detail = status.detail.clone().filter(|_| agent.is_acp());
            setup_message(
                agent,
                &format!("Connect {name}"),
                &message,
                detail.as_deref(),
                agent.setup_commands(),
                p,
            )
        }
        Availability::Outdated => setup_message(
            agent,
            "Update OpenCode",
            &format!(
                "OpenCode {} is installed, but the companion needs OpenCode 2 or newer.",
                status.version.as_deref().unwrap_or("")
            ),
            None,
            &["opencode upgrade"],
            p,
        ),
        Availability::Failed | Availability::Available => setup_message(
            agent,
            &format!("{name} didn’t start"),
            status
                .detail
                .as_deref()
                .unwrap_or("It stopped before it was ready. Check again, or use another agent."),
            None,
            &[],
            p,
        ),
    }
}

fn setup_message(
    agent: Agent,
    title: &str,
    message: &str,
    detail: Option<&str>,
    commands: &[&str],
    p: &Palette,
) -> El {
    let mut c = col()
        .w_full()
        .gap(10.0)
        .pl(LEADING)
        .pr(TRAILING)
        .py(16.0)
        .child(text(title.to_string()).font(serif(19.0, 400.0)).color(p.text).wrap().pb(2.0))
        .child(
            text(message.to_string())
                .font(theme::ui(12.5, 400.0).lh(18.0))
                .color(p.secondary)
                .wrap()
                .selectable(true),
        );
    for (i, command) in commands.iter().enumerate() {
        c = c.child(command_line(i, command, p));
    }
    if let Some(d) = detail {
        c = c.child(
            text(d.to_string()).font(theme::ui(11.5, 400.0).lh(16.0)).color(p.tertiary).wrap(),
        );
    }
    let docs = agent.docs_url();
    let buttons = row()
        .w_full()
        .flex_wrap()
        .gap(6.0)
        .pt(4.0)
        .child(
            pill("companion-check-again", None, "Check Again", Pill::Secondary, p)
                .on_press(|s: &mut App| s.companion.connect()),
        )
        .child(
            pill("companion-docs", None, &format!("{} Docs", agent.name()), Pill::Quiet, p)
                .on_press_tx(move |_s: &mut App, tx: &mut Tx| {
                    let _ = tx.open_url(docs);
                }),
        )
        .child(
            pill("companion-other-agent", None, "Use Another Agent", Pill::Quiet, p)
                .on_press_tx(|s: &mut App, tx: &mut Tx| open_agent_menu(s, tx)),
        );
    col()
        .key("companion-setup")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(c.child(buttons))
        .scroll_bar(&p.kit())
}

fn command_line(i: usize, command: &str, p: &Palette) -> El {
    let copy = command.to_string();
    card(8.0, p.paper, p.line, p).key(format!("companion-command-{i}")).w_full().child(
        row()
            .w_full()
            .gap(6.0)
            .center_y()
            .pl(10.0)
            .pr(4.0)
            .py(4.0)
            .child(text("$").font(theme::mono(11.5, 400.0)).color(p.tertiary))
            .child(
                text(command.to_string())
                    .font(theme::mono(11.5, 400.0))
                    .color(p.text)
                    .wrap_anywhere()
                    .selectable(true)
                    .selection_color(p.selection)
                    .grow(1.0)
                    .w(0.0),
            )
            .child(
                icon_button(
                    format!("companion-copy-command-{i}"),
                    &icons::COPY,
                    "Copy",
                    24.0,
                    13.0,
                    p,
                    true,
                )
                .on_press_tx(move |_s: &mut App, tx: &mut Tx| {
                    tx.copy(copy.clone());
                    tx.announce("Copied", LiveRegion::Polite);
                }),
            ),
    )
}

// MARK: Messages

/// The transcript's rows after its messages: the failed turn's error, then any warnings.
fn trailing_rows(conversation: &super::conversation::Conversation) -> usize {
    let failed =
        conversation.messages.last().is_some_and(|m| m.status == Some(MessageStatus::Error));
    usize::from(failed) + conversation.warnings.len()
}

/// The transcript, one virtual row per message: only those on screen are built, so a long chat
/// costs a frame no more than a short one.
fn messages(s: &App, p: &Palette) -> El {
    let conversation = &s.companion.conversation;
    let count = conversation.messages.len() + trailing_rows(conversation);
    let version = (
        conversation.messages.first().map(|m| m.id.clone()),
        conversation.messages.last().map(|m| m.id.clone()),
        trailing_rows(conversation),
        p.id,
    );
    let list = col()
        .key("companion-list")
        .w_full()
        .pl(LEADING)
        .pr(TRAILING)
        .pt(10.0)
        .growth(GrowthSpec::default())
        .virtual_rows(
            count,
            120.0,
            |s: &App, i| {
                let c = &s.companion.conversation;
                match c.messages.get(i) {
                    Some(m) => format!("companion-row-{}", m.id).into(),
                    None => format!("companion-row-after-{}", i - c.messages.len()).into(),
                }
            },
            |s: &App, i| {
                let p = s.palette();
                let c = &s.companion.conversation;
                let row = match c.messages.get(i) {
                    Some(m) if m.role == Role::User => user_message(m, &p),
                    Some(m) => {
                        let latest = i + 1 == c.messages.len();
                        assistant_message(s, m, latest, &p, &p.kit())
                    }
                    None => trailing_row(c, i - c.messages.len(), &p),
                };
                let key = match c.messages.get(i) {
                    Some(m) => format!("companion-row-{}", m.id),
                    None => format!("companion-row-after-{}", i - c.messages.len()),
                };
                // The gap between messages, as each row's own bottom space.
                col().key(key).w_full().pb(16.0).child(row)
            },
        )
        .virtual_rows_version(version);
    // Short conversations start at the top; long ones open at, and follow, the newest reply.
    col()
        .key("companion-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec { stick_bottom: true })
        .child(list)
        .scroll_bar(&p.kit())
}

/// The `n`th row after the messages: the failed turn's error first, then the warnings.
fn trailing_row(conversation: &super::conversation::Conversation, n: usize, p: &Palette) -> El {
    let failed =
        conversation.messages.last().is_some_and(|m| m.status == Some(MessageStatus::Error));
    if failed && n == 0 {
        let retry = conversation
            .messages
            .iter()
            .rev()
            .find(|m| m.role == Role::User)
            .map(|m| m.content.clone())
            .unwrap_or_default();
        return turn_error(conversation.error.as_deref(), retry, p);
    }
    let i = n - usize::from(failed);
    let warning = conversation.warnings.get(i).map(String::as_str).unwrap_or("");
    note(format!("companion-warning-{i}"), &ci::WARNING, warning, p)
}

/// A quiet line in the transcript: "Stopped", a warning.
fn note(key: String, glyph: &'static Icon, label: &str, p: &Palette) -> El {
    row()
        .key(key)
        .w_full()
        .gap(6.0)
        .items_start()
        .child(icon(glyph, 12.0).color(p.tertiary).mt(2.0))
        .child(
            text(label.to_string())
                .font(theme::ui(12.0, 400.0).lh(17.0))
                .color(p.tertiary)
                .wrap()
                .grow(1.0)
                .w(0.0),
        )
}

fn duration(seconds: f64) -> String {
    let whole = seconds.round() as i64;
    if whole < 60 { format!("{whole}s") } else { format!("{}m {}s", whole / 60, whole % 60) }
}

/// "12s · Esc to stop", counting up from `since` (ms since 1970). The hint shows only while
/// Escape does that.
fn elapsed(s: &App, since: u64, p: &Palette) -> El {
    let seconds = (now_ms().saturating_sub(since) / 1000) as f64;
    let label = if seconds < 1.0 {
        String::new()
    } else if s.companion.escape_stops() {
        format!("{} · Esc to stop", duration(seconds))
    } else {
        duration(seconds)
    };
    text(label)
        .font(rune::TextStyle { features: "'tnum' 1", ..theme::ui(11.5, 400.0) })
        .color(p.tertiary)
        .truncate()
}

/// "Thinking… 12s · Esc to stop", until the first word or step.
fn working_line(s: &App, label: &str, p: &Palette) -> El {
    let mut r = row()
        .key("companion-working")
        .role("status")
        .label(format!("{label}…"))
        .gap(8.0)
        .center_y()
        .child(activity_dots(p))
        .child(text(format!("{label}…")).font(theme::ui(12.5, 500.0)).color(p.secondary));
    if let Some(since) = s.companion.conversation.turn_started {
        r = r.child(elapsed(s, since, p));
    }
    r
}

struct Suggestion {
    label: &'static str,
    prompt: String,
}

fn suggestions(document: Option<&str>) -> Vec<Suggestion> {
    let suggest = |label, prompt| Suggestion { label, prompt };
    match document {
        Some(name) => vec![
            suggest("Summarize", format!("Summarize {name} in a few bullet points.")),
            suggest(
                "Explain key ideas",
                format!("Explain the key ideas in {name} as if I’m new to the topic."),
            ),
            suggest(
                "Fix spelling and grammar",
                format!(
                    "Fix spelling and grammar mistakes in {name}. Don’t change the meaning or style."
                ),
            ),
            suggest(
                "Tighten the writing",
                format!(
                    "Tighten the writing in {name}: cut repetition and filler, keep every point."
                ),
            ),
        ],
        None => vec![
            suggest(
                "Tour this folder",
                "Give me a quick tour of the documents in this folder.".into(),
            ),
            suggest(
                "Find open questions",
                "Find open questions and TODOs across these documents.".into(),
            ),
        ],
    }
}

fn file_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Before the first question: a greeting and the composer in the middle, suggestions under it.
fn empty_state(s: &App, p: &Palette, k: &rune_kit::Kit) -> El {
    let (doc, folder) = super::context(s);
    let doc_name = doc.as_deref().map(file_name);
    let scope = doc_name.clone().or_else(|| folder.as_deref().map(file_name));
    let agent = s.companion.agent;
    let can_send = !s.companion.conversation.streaming;
    let mut chips = row()
        .key("companion-chips")
        .w_full()
        .px(12.0)
        .pt(12.0)
        .gap(6.0)
        .flex_wrap()
        .justify_center();
    for (i, sug) in suggestions(doc_name.as_deref()).into_iter().enumerate() {
        let prompt = sug.prompt.clone();
        chips = chips.child(
            row()
                .key(format!("companion-suggestion-{i}"))
                .h(30.0)
                .px(12.0)
                .center_y()
                .radius(p.r(15.0))
                .fill(p.paper)
                .border(1.0, p.strong_line)
                .hover(p.hover)
                .press(p.selected)
                .press_scale(0.97)
                .role("button")
                .label(sug.label)
                .help(sug.prompt.clone())
                .focusable(true)
                .on_press(move |s: &mut App| {
                    if can_send {
                        let (doc, folder) = super::context(s);
                        s.companion.send(&prompt, doc.as_deref(), folder.as_deref());
                    }
                })
                .child(text(sug.label).font(theme::ui(12.0, 400.0)).color(p.secondary)),
        );
    }
    let greeting = col()
        .key("companion-greeting")
        .w_full()
        .px(20.0)
        .pb(16.0)
        .gap(8.0)
        .items_center()
        .child(
            text(
                scope
                    .map(|s| format!("Ask about {s}"))
                    .unwrap_or_else(|| "Ask about your documents".into()),
            )
            .font(serif(22.0, 400.0))
            .color(p.text)
            .truncate_middle()
            .max_w(shown_width(s) - 40.0),
        )
        .child(
            text(format!("{} {}", agent.name(), agent.reach()))
                .font(theme::ui(12.5, 400.0).lh(18.0))
                .color(p.secondary)
                .wrap()
                .align(rune::Align::Center),
        );
    if let Some(notice) = notice(&s.companion, p) {
        chips = col().w_full().child(notice.pt(8.0)).child(chips);
    }
    col()
        .key("companion-empty")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(el().grow(1.0).min_h(12.0))
        .child(greeting)
        .child(composer(s, p, k, true))
        .child(chips)
        .child(el().grow(1.0).min_h(12.0))
}

/// The question as a card across the transcript, with what it carried on a strip above it.
fn user_message(m: &Message, p: &Palette) -> El {
    let mut c =
        card(10.0, p.well.alpha(0.55), p.line, p).key(format!("companion-m-{}", m.id)).w_full();
    if let Some(context) = &m.context {
        c = c
            .child(
                row()
                    .w_full()
                    .h(26.0)
                    .px(12.0)
                    .gap(6.0)
                    .center_y()
                    .help(format!("Sent with this message: {context}"))
                    .child(icon(&icons::DOC, 11.0).color(p.accent))
                    .child(
                        text(context.clone())
                            .font(theme::mono(11.0, 500.0))
                            .color(p.secondary)
                            .truncate()
                            .shrink()
                            .min_w(0.0),
                    ),
            )
            .child(hairline(p));
    }
    c.child(
        text(m.content.clone())
            .font(theme::ui(13.5, 400.0).lh(19.0))
            .color(p.text)
            .wrap()
            .selectable(true)
            .selection_color(p.selection)
            .px(12.0)
            .py(10.0)
            .w_full(),
    )
}

/// A tool's ACP kind, or one read from its title for agents that don't say (OpenCode).
fn tool_kind(tool: &ToolPart) -> &str {
    if let Some(kind) = tool.kind.as_deref() {
        return kind;
    }
    let first = tool.name.split(' ').next().unwrap_or("");
    match first {
        "Read" => "read",
        "Searched" | "Search" | "Looked" | "Grep" | "Glob" | "List" => "search",
        "Fetched" => "fetch",
        "Bash" | "Shell" => "execute",
        _ => "other",
    }
}

/// "Read README.md" → ("Read", "README.md"): the verb, then the rest.
fn split_title(title: &str) -> (String, String) {
    let mut words = title.splitn(2, ' ');
    let first = words.next().unwrap_or("");
    if first.is_empty() || !first.chars().all(char::is_alphabetic) {
        return (String::new(), title.to_string());
    }
    (first.to_string(), words.next().unwrap_or("").to_string())
}

/// How long a reasoning part ran, in seconds.
fn thought_secs(m: &Message, index: usize) -> f64 {
    m.thinking.get(&index).map_or(0.0, |(a, b)| b.saturating_sub(*a) as f64 / 1000.0)
}

/// "Reading install.md" while the last step runs.
fn live_label(steps: &[(usize, &Part)]) -> String {
    match steps.last().map(|s| s.1) {
        Some(Part::Tool(t)) if matches!(t.state, ToolState::Pending | ToolState::Running) => {
            let (_, rest) = split_title(&t.name);
            match tool_kind(t) {
                "read" if rest.is_empty() => "Reading".into(),
                "read" => format!("Reading {rest}"),
                "search" => "Searching".into(),
                "fetch" => "Fetching a page".into(),
                _ => t.name.clone(),
            }
        }
        _ => "Thinking".into(),
    }
}

/// "Thought for 12s, read 2 documents and searched the folder".
fn summary(m: &Message, steps: &[(usize, &Part)]) -> String {
    let (mut reads, mut searches, mut fetches, mut others, mut declined) = (Vec::new(), 0, 0, 0, 0);
    let (mut thinking, mut thought) = (0.0, false);
    for (i, step) in steps {
        match step {
            Part::Thinking { .. } => {
                thought = true;
                thinking += thought_secs(m, *i);
            }
            Part::Tool(t) => match tool_kind(t) {
                "read" => reads.push(split_title(&t.name).1),
                "search" => searches += 1,
                "fetch" => fetches += 1,
                "declined" => declined += 1,
                _ => others += 1,
            },
            _ => {}
        }
    }
    let plural = |n: usize, one: &str, many: &str| {
        if n == 1 { one.to_string() } else { many.replace('#', &n.to_string()) }
    };
    let mut parts: Vec<String> = Vec::new();
    if thought {
        parts.push(if thinking >= 1.0 {
            format!("thought for {}", duration(thinking))
        } else {
            "thought".into()
        });
    }
    match reads.as_slice() {
        [one] if !one.is_empty() => parts.push(format!("read {one}")),
        [] => {}
        many => parts.push(format!("read {} documents", many.len())),
    }
    if searches > 0 {
        parts.push(plural(searches, "searched the folder", "searched # times"));
    }
    if fetches > 0 {
        parts.push(plural(fetches, "fetched 1 page", "fetched # pages"));
    }
    if others > 0 {
        parts.push(plural(others, "used 1 tool", "used # tools"));
    }
    if declined > 0 {
        parts.push(plural(declined, "declined 1 request", "declined # requests"));
    }
    let joined = match parts.len() {
        0 => String::new(),
        1 => parts[0].clone(),
        2 => format!("{} and {}", parts[0], parts[1]),
        n => format!("{}, and {}", parts[..n - 1].join(", "), parts[n - 1]),
    };
    let mut c = joined.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// The agent's reading and thinking between stretches of answer, folded into one line that
/// opens to its steps.
fn activity(
    s: &App,
    m: &Message,
    steps: &[(usize, &Part)],
    live: bool,
    p: &Palette,
    k: &rune_kit::Kit,
) -> El {
    let c = &s.companion;
    let id = format!("{}/act{}", m.id, steps[0].0);
    let open = c.expanded.contains(&id);
    let label = if live { live_label(steps) } else { summary(m, steps) };
    let toggle = id.clone();
    let mut head = row()
        .key(format!("companion-{id}"))
        .self_start()
        .max_w(shown_width(s) - LEADING - TRAILING)
        .min_w(0.0)
        .h(24.0)
        .gap(6.0)
        .center_y()
        .role("button")
        .label(label.clone())
        .help(if open { "Hide the steps" } else { "Show the steps" })
        .focusable(true)
        .expanded(open)
        .hover_group()
        .on_press(move |s: &mut App| s.companion.toggle_expanded(&toggle));
    if live {
        head = head.child(activity_dots(p));
    }
    head = head.child(
        text(label)
            .font(theme::ui(12.5, 400.0))
            .color(p.secondary)
            .group_color(p.text)
            .truncate()
            .shrink()
            .min_w(0.0),
    );
    if live && let Some(since) = c.conversation.turn_started {
        head = head.child(elapsed(s, since, p));
    }
    head = head.child(
        icon(if open { &icons::CHEVRON_DOWN } else { &icons::CHEVRON_RIGHT }, 9.0)
            .color(p.tertiary),
    );
    let mut out = col().w_full().child(head);
    if open {
        let mut list = col().w_full().pt(8.0);
        for (n, (i, step)) in steps.iter().enumerate() {
            let last = n + 1 == steps.len();
            list = list.child(step_row(s, m, *i, step, live && last, last, p, k));
        }
        out = out.child(list.transition(rune::Transition::opacity()));
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn step_row(
    s: &App,
    m: &Message,
    index: usize,
    step: &Part,
    live: bool,
    last: bool,
    p: &Palette,
    k: &rune_kit::Kit,
) -> El {
    let c = &s.companion;
    let failed = matches!(step, Part::Tool(tool) if tool.state == ToolState::Error || tool_kind(tool) == "declined");
    let glyph: &'static Icon = match step {
        Part::Thinking { .. } => &ci::THOUGHT,
        Part::Tool(tool) => match tool_kind(tool) {
            "read" => &icons::DOC,
            "search" => &icons::SEARCH,
            "fetch" => &ci::GLOBE,
            "execute" => &ci::TERMINAL,
            "declined" => &ci::BANG,
            "edit" | "delete" | "move" => &ci::PENCIL,
            _ => &icons::COMMAND,
        },
        _ => &ci::MINUS,
    };
    let mut gutter = col().w(16.0).self_stretch().items_center().child(
        el().h(18.0).center().child(icon(glyph, 11.0).color(if failed {
            p.removed
        } else {
            p.tertiary
        })),
    );
    if !last {
        // A rule runs down to the next step.
        gutter = gutter.child(el().w(1.0).grow(1.0).mt(2.0).fill(p.line));
    }
    let content = match step {
        Part::Thinking { text: body, .. } => {
            let seconds = thought_secs(m, index);
            let title = if live {
                "Thinking…".to_string()
            } else if seconds >= 1.0 {
                format!("Thought for {}", duration(seconds))
            } else {
                "Thought".into()
            };
            let key = format!("{}/thought{index}", m.id);
            let whole = c.expanded.contains(&key);
            let body = body.trim().to_string();
            let long = body.chars().count() > 280;
            let t = text(body)
                .font(theme::ui(12.0, 400.0).lh(17.0))
                .color(p.tertiary)
                .wrap()
                // It grows as it's read.
                .wrap_greedy()
                .selectable(true)
                .selection_color(p.selection);
            let mut col_ = col()
                .w_full()
                .gap(4.0)
                .child(
                    el().h(18.0)
                        .center_y()
                        .child(text(title).font(theme::ui(12.0, 500.0)).color(p.secondary)),
                )
                .child(if whole { t } else { t.max_lines(4) });
            if long && !whole {
                col_ = col_.child(
                    row()
                        .key(format!("companion-show-{key}"))
                        .self_start()
                        .h(24.0)
                        .px(4.0)
                        .ml(-4.0)
                        .center_y()
                        .radius(p.r(4.0))
                        .hover(p.hover)
                        .press(p.selected)
                        .role("button")
                        .label("Show All")
                        .focusable(true)
                        .child(text("Show All").font(theme::ui(11.5, 500.0)).color(p.accent_text))
                        .on_press(move |s: &mut App| {
                            s.companion.expanded.insert(key.clone());
                        }),
                );
            }
            col_
        }
        Part::Tool(tool) => {
            let (verb, rest) = split_title(&tool.name);
            let line = if rest.is_empty() { verb.clone() } else { format!("{verb}  {rest}") };
            let spans = vec![
                Span::new(0, verb.len()).weight(500.0).color(p.secondary),
                Span::new(verb.len(), line.len()).mono().size(11.0).color(p.tertiary),
            ];
            let key = format!("{}/tool{index}", m.id);
            let open = c.expanded.contains(&key);
            let has_detail = tool.input.as_deref().is_some_and(|i| !i.is_empty())
                || tool.output.as_deref().is_some_and(|o| !o.is_empty())
                || tool.error.is_some();
            let toggle = key.clone();
            let mut r = row()
                .key(format!("companion-step-{key}"))
                .w_full()
                .min_h(18.0)
                .gap(5.0)
                .center_y()
                .help(tool.name.clone())
                .child(
                    rich(line.clone(), spans)
                        .font(theme::ui(12.0, 400.0))
                        .max_lines(2)
                        .truncate()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0),
                );
            if matches!(tool.state, ToolState::Pending | ToolState::Running) {
                r = r.child(rune_kit::Spinner::new().size(10.0).color(p.secondary).build(k));
            }
            if has_detail {
                r = r
                    .role("button")
                    .label(line)
                    .focusable(true)
                    .expanded(open)
                    .hover_group()
                    .on_press(move |s: &mut App| s.companion.toggle_expanded(&toggle))
                    .child(
                        icon(&icons::CHEVRON_RIGHT, 8.0)
                            .color(p.tertiary)
                            .group_opacity(if open { 1.0 } else { 0.0 }, 1.0)
                            .rotate(if open { std::f32::consts::FRAC_PI_2 } else { 0.0 }),
                    );
            }
            let mut col_ = col().w_full().gap(6.0).child(r);
            if open {
                if let Some(input) = tool.input.as_deref().filter(|i| !i.is_empty()) {
                    col_ = col_.child(detail_box("Input", input, false, p));
                }
                if let Some(error) = &tool.error {
                    col_ = col_.child(detail_box("Error", error, true, p));
                } else if let Some(output) = tool.output.as_deref().filter(|o| !o.is_empty()) {
                    col_ = col_.child(detail_box("Output", output, false, p));
                }
            }
            col_
        }
        _ => col(),
    };
    row().w_full().gap(9.0).child(gutter).child(content.grow(1.0).shrink().min_w(0.0).pb(if last {
        0.0
    } else {
        10.0
    }))
}

fn assistant_message(s: &App, m: &Message, latest: bool, p: &Palette, k: &rune_kit::Kit) -> El {
    let c = &s.companion;
    let streaming = m.status == Some(MessageStatus::Streaming);
    let mut out = col()
        .key(format!("companion-m-{}", m.id))
        .w_full()
        .gap(12.0)
        .hover_group()
        .selection_group(true);
    let mut i = 0;
    while i < m.parts.len() {
        if matches!(m.parts[i], Part::Thinking { .. } | Part::Tool(_)) {
            let mut steps: Vec<(usize, &Part)> = Vec::new();
            while i < m.parts.len() && matches!(m.parts[i], Part::Thinking { .. } | Part::Tool(_)) {
                steps.push((i, &m.parts[i]));
                i += 1;
            }
            let live = streaming && i == m.parts.len();
            out = out.child(activity(s, m, &steps, live, p, k));
            continue;
        }
        out = out.child(match &m.parts[i] {
            Part::Text(t) if t.trim().is_empty() => el(),
            Part::Text(t) => reply_text(
                format!("companion-reply-{}-{i}", m.id),
                t,
                streaming && i + 1 == m.parts.len(),
                p,
                k,
            ),
            Part::Change(change) => change_card(s, change, p),
            Part::Status(t) => note(format!("companion-status-{}-{i}", m.id), &ci::BANG, t, p),
            _ => el(),
        });
        i += 1;
    }
    if streaming {
        match m.parts.last() {
            None => {
                out = out.child(working_line(s, "Thinking", p));
            }
            Some(Part::Text(_)) => out = out.child(activity_dots(p).h(14.0).mt(-4.0)),
            Some(Part::Change(change)) if !change.awaiting_review() => {
                out = out.child(working_line(s, "Continuing", p))
            }
            _ => {}
        }
    }
    if m.status == Some(MessageStatus::Cancelled) {
        out = out.child(note(format!("companion-stopped-{}", m.id), &icons::STOP, "Stopped", p));
    }
    if !m.citations.is_empty() {
        let id = format!("{}/sources", m.id);
        out = out.child(sources(id.clone(), &m.citations, c.expanded.contains(&id), p));
    }
    if m.status == Some(MessageStatus::Complete) && !m.content.trim().is_empty() {
        // Copy keeps the markdown, ready to paste.
        let copied = c.copied.as_ref().is_some_and(|(id, _)| *id == m.id);
        let content = m.content.clone();
        let id = m.id.clone();
        let button = row()
            .key(format!("companion-copy-{}", m.id))
            .self_start()
            .h(24.0)
            .ml(-6.0)
            .mt(-6.0)
            .px(6.0)
            .gap(4.0)
            .center_y()
            .radius(p.r(6.0))
            .hover(p.hover)
            .press(p.selected)
            .role("button")
            .label(if copied { "Copied" } else { "Copy Response" })
            .focusable(true)
            .on_press_tx(move |s: &mut App, tx: &mut Tx| {
                tx.copy(content.clone());
                tx.announce("Copied", LiveRegion::Polite);
                s.companion.copied = Some((id.clone(), Instant::now()));
                tx.wake_after(Duration::from_millis(1500));
            })
            .child(icon(if copied { &icons::CHECK } else { &icons::COPY }, 12.0).color(p.tertiary))
            .child(
                text(if copied { "Copied" } else { "Copy" })
                    .font(theme::ui(11.5, 400.0))
                    .color(p.tertiary),
            );
        out = out.child(if latest || copied { button } else { button.group_opacity(0.0, 1.0) });
    }
    out
}

fn turn_error(message: Option<&str>, retry: String, p: &Palette) -> El {
    card(10.0, p.removed.alpha(0.07), p.removed.alpha(0.22), p)
        .key("companion-error")
        .w_full()
        .padding(12.0)
        .gap(10.0)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .items_start()
                .child(icon(&ci::WARNING, 12.0).color(p.removed).mt(3.0))
                .child(
                    text(
                        message
                            .unwrap_or("The agent stopped without saying why. Try again.")
                            .to_string(),
                    )
                    .font(theme::ui(12.5, 400.0).lh(18.0))
                    .color(p.text)
                    .wrap()
                    .selectable(true)
                    .grow(1.0)
                    .w(0.0),
                ),
        )
        .child(
            pill("companion-retry", None, "Try Again", Pill::Secondary, p)
                .self_start()
                .ml(20.0)
                .on_press(move |s: &mut App| {
                    let (doc, folder) = super::context(s);
                    s.companion.send(&retry, doc.as_deref(), folder.as_deref());
                }),
        )
}

fn sources(id: String, citations: &[Citation], expanded: bool, p: &Palette) -> El {
    let label = text(if citations.len() == 1 {
        "1 document read".to_string()
    } else {
        format!("{} documents read", citations.len())
    })
    .font(theme::ui(11.5, 400.0))
    .color(p.tertiary);
    disclosure(
        id,
        expanded,
        label,
        || {
            let mut c = col().gap(2.0);
            for (i, citation) in citations.iter().enumerate() {
                let path = PathBuf::from(&citation.path);
                c = c.child(
                    row()
                        .key(format!("companion-source-{i}-{}", citation.source_id))
                        .h(24.0)
                        .gap(6.0)
                        .center_y()
                        .hover_group()
                        .role("link")
                        .label(citation.label.clone())
                        .help(citation.path.clone())
                        .focusable(true)
                        .on_press_tx(move |s: &mut App, tx: &mut Tx| {
                            s.open_paths(std::slice::from_ref(&path), tx)
                        })
                        .child(icon(&icons::DOC, 12.0).color(p.tertiary))
                        .child(
                            text(citation.label.clone())
                                .font(theme::mono(11.0, 400.0))
                                .color(p.secondary)
                                .group_color(p.accent_text)
                                .truncate_middle(),
                        ),
                );
            }
            c
        },
        p,
    )
}

// MARK: Reply text

/// Assistant markdown through Rune Kit's renderer, in the panel's type: Charter prose and
/// headings, Geist Mono code on a card, and links in the accent. `streaming` is the reply still
/// arriving: words fade in and a half-typed table or emphasis waits to become one.
fn reply_text(key: String, markdown: &str, streaming: bool, p: &Palette, k: &rune_kit::Kit) -> El {
    let heading = serif(16.0, 600.0).lh(22.0);
    let small_heading = serif(14.5, 600.0).lh(21.5);
    let style = rune_kit::MarkdownStyle::from_kit(k)
        .text(p.text)
        .muted(p.secondary)
        .link(p.accent_text)
        .body_font(serif(14.5, 400.0).lh(21.5))
        .heading_font(1, heading)
        .heading_font(2, heading)
        .heading_font(3, small_heading)
        .heading_margin(1, 13.0, 9.0)
        .heading_margin(2, 13.0, 9.0)
        .heading_margin(3, 13.0, 9.0)
        .paragraph_margin(0.0, 9.0)
        .code_margin(9.0, 9.0)
        .list(20.0, 5.0)
        // As in the document.
        .inline_code_text(p.text)
        .code_block(p.paper, p.line)
        .code_block_font(theme::mono(11.5, 400.0).lh(16.0))
        .code_block_padding(11.0, 9.0)
        .code_block_radius(p.r(8.0))
        .table_header_fill(p.well)
        .diff(p.added.alpha(0.12), p.removed.alpha(0.12))
        .selection(p.selection);
    let mut markdown = rune_kit::Markdown::new(markdown)
        .style(style)
        .streaming(streaming)
        .selectable(true)
        .scroll_wide(true)
        .wrap_anywhere(true)
        .on_link_tx(open_reply_link);
    if streaming {
        markdown = markdown.reveal(0.18);
    }
    col().key(key).w_full().child(markdown.build(k))
}

/// Where a link in a reply goes: web pages to the browser, documents (relative to the chat's
/// folder) to Mdow. Anything else stays put, since the reply is the agent's to write.
fn reply_link(href: &str, directory: &str) -> Option<LinkTarget> {
    match crate::files::resolve_link(href, &Path::new(directory).join("reply")) {
        LinkTarget::External(url) if url.starts_with("https://") || url.starts_with("http://") => {
            Some(LinkTarget::External(url))
        }
        document @ LinkTarget::Document(..) => Some(document),
        _ => None,
    }
}

fn open_reply_link(s: &mut App, href: &str, tx: &mut Tx) {
    let directory = s.companion.directory.clone().unwrap_or_else(logic::home);
    match reply_link(href, &directory) {
        Some(LinkTarget::External(url)) => {
            let _ = tx.open_url(&url);
        }
        Some(LinkTarget::Document(path, anchor)) if path.exists() => {
            s.open_paths(std::slice::from_ref(&path), tx);
            // Wherever it shows, opened just now or already, it scrolls to the heading.
            let path = crate::files::normalize(&path);
            let shown = s.tab().panes.iter().find(|p| p.path() == Some(path.as_path()));
            if let (Some(pane), Some(anchor)) = (shown.map(|p| p.id), anchor) {
                s.navigate(pane, &path, Some(anchor), false);
            }
        }
        Some(LinkTarget::Document(path, _)) => s.show_missing(&path),
        _ => {}
    }
}

// MARK: Reasoning and tools

fn detail_box(title: &str, body: &str, error: bool, p: &Palette) -> El {
    card(8.0, p.well, p.line, p)
        .w_full()
        .child(
            text(title.to_lowercase())
                .font(theme::mono(10.0, 500.0))
                .color(p.tertiary)
                .px(10.0)
                .pt(6.0),
        )
        .child(
            col().w_full().max_h(160.0).scroll_xy().child(
                text(body.to_string())
                    .font(theme::mono(11.0, 400.0).lh(15.0))
                    .color(if error { p.removed } else { p.text })
                    .selectable(true)
                    .selection_color(p.selection)
                    .px(10.0)
                    .pt(3.0)
                    .pb(7.0),
            ),
        )
}

// MARK: Change cards

fn change_card(s: &App, change: &ChangePart, p: &Palette) -> El {
    let settled = matches!(change.status, ChangeStatus::Rejected | ChangeStatus::Failed);
    let additions: i64 = change.files.iter().map(|f| f.additions).sum();
    let deletions: i64 = change.files.iter().map(|f| f.deletions).sum();
    let title = match change.files.len() {
        0 => "Suggested edit".to_string(),
        1 => change.files[0].display_path.clone(),
        n => format!("{n} documents"),
    };
    let added =
        !change.files.is_empty() && change.files.iter().all(|f| f.status == FileStatus::Added);

    let mut head = row()
        .w_full()
        .h(34.0)
        .px(10.0)
        .gap(8.0)
        .center_y()
        .child(icon(if added { &ci::DOC_PLUS } else { &ci::PENCIL }, 13.0).color(p.tertiary))
        .child(
            text(title.clone())
                .font(theme::mono(11.5, 500.0))
                .color(if settled { p.secondary } else { p.text })
                .truncate_middle()
                .help(title.clone())
                .grow(1.0)
                .w(0.0),
        );
    if additions > 0 || deletions > 0 {
        head = head.child(
            row()
                .gap(6.0)
                .child(text(format!("+{additions}")).font(theme::mono(11.0, 400.0)).color(p.added))
                .child(
                    text(format!("−{deletions}")).font(theme::mono(11.0, 400.0)).color(p.removed),
                ),
        );
    }
    if let Some(status) = status_label(change, p) {
        head = head.child(status);
    }

    let mut c = col().w_full().clip_rounded(p.r(10.0)).child(head);
    for file in &change.files {
        c = c.child(hairline(p));
        if change.files.len() > 1 {
            c = c.child(
                text(file.display_path.clone())
                    .font(theme::mono(10.5, 400.0))
                    .color(p.tertiary)
                    .truncate_middle()
                    .px(10.0)
                    .py(4.0),
            );
        }
        let key = format!("{}:{}", change.tool_call_id, file.path);
        c = c.child(diff(s, &key, file, settled, p));
    }
    if let Some(error) = change.error.as_ref().filter(|_| change.status == ChangeStatus::Failed) {
        c = c.child(hairline(p)).child(
            text(error.clone())
                .font(theme::ui(11.5, 400.0).lh(16.0))
                .color(p.removed)
                .wrap()
                .padding(10.0),
        );
    }
    if (change.awaiting_review() || change.status == ChangeStatus::Applied)
        && let [file] = change.files.as_slice()
        && file.status != FileStatus::Deleted
    {
        let path = PathBuf::from(&file.path);
        let open = pill(
            format!("companion-open-{}", change.tool_call_id),
            None,
            "Open Document",
            Pill::Quiet,
            p,
        )
        .ml(-4.0)
        .on_press_tx(move |s: &mut App, tx: &mut Tx| s.open_paths(std::slice::from_ref(&path), tx));
        c = c.child(hairline(p)).child(row().w_full().px(8.0).py(7.0).child(open));
    }
    let waiting = if change.awaiting_review() { ", waiting for review" } else { "" };
    col()
        .key(format!("companion-change-{}", change.tool_call_id))
        .w_full()
        .radius(p.r(10.0))
        .fill(p.paper)
        .role("group")
        .label(format!("Edit to {title}{waiting}"))
        .child(c)
        .child(theme::ring(
            p.r(10.0),
            if change.awaiting_review() { p.accent.alpha(0.55) } else { p.line },
        ))
}

/// How the edit went. One still waiting says nothing here: its outline and the review bar do.
fn status_label(change: &ChangePart, p: &Palette) -> Option<El> {
    if change.applying() {
        return Some(
            row()
                .gap(6.0)
                .center_y()
                .child(activity_dots(p))
                .child(text("Applying").font(theme::ui(11.0, 500.0)).color(p.secondary)),
        );
    }
    let (label, glyph, color): (&str, &'static Icon, Color) = match change.status {
        ChangeStatus::Pending => return None,
        ChangeStatus::Applied => ("Applied", &icons::CHECK, p.added),
        ChangeStatus::Rejected => ("Declined", &ci::UNDO, p.secondary),
        ChangeStatus::Failed => ("Failed", &ci::XMARK, p.removed),
    };
    Some(
        row()
            .gap(4.0)
            .center_y()
            .child(icon(glyph, 10.0).color(color))
            .child(text(label).font(theme::ui(11.0, 500.0)).color(color)),
    )
}

/// Lines a long diff shows before "Show All".
const PREVIEW_LINES: usize = 14;

/// A unified diff, long ones cut to a preview so the conversation stays readable.
fn diff(s: &App, key: &str, file: &FileChange, collapsed_by_default: bool, p: &Palette) -> El {
    let hunks = logic::parse_diff(&file.patch);
    if hunks.is_empty() {
        let note = if file.status == FileStatus::Deleted {
            "Deletes this document."
        } else {
            "No preview for this edit."
        };
        return col()
            .w_full()
            .fill(p.well)
            .child(text(note).font(theme::ui(11.5, 400.0)).color(p.secondary).padding(10.0));
    }
    let total: usize = hunks.iter().map(|h| h.lines.len()).sum();
    let show_all = s.companion.diff_open.get(key).copied().unwrap_or(!collapsed_by_default)
        || total <= PREVIEW_LINES;
    let font = theme::mono(11.0, 400.0).lh(16.0);
    let mut c = col().w_full().fill(p.well).py(4.0).selection_group(true);
    let mut remaining = if show_all { usize::MAX } else { PREVIEW_LINES };
    for (hi, hunk) in hunks.iter().enumerate() {
        if remaining == 0 {
            break;
        }
        if hi > 0 {
            c = c.child(text("⋯").font(font).color(p.tertiary).pl(34.0).py(1.0));
        }
        for line in hunk.lines.iter().take(remaining) {
            let (marker, mark_color, fill, spoken) = match line.kind {
                DiffKind::Add => ("+", p.added, Some(p.added.alpha(0.11)), "Added: "),
                DiffKind::Remove => ("−", p.removed, Some(p.removed.alpha(0.10)), "Removed: "),
                // An empty text has no line height.
                DiffKind::Context => (" ", p.tertiary, None, ""),
            };
            let number = if line.kind == DiffKind::Remove { line.old_line } else { line.new_line };
            let mut r = row()
                .w_full()
                .items_start()
                .py(1.5)
                .role("group")
                .label(format!("{spoken}{}", line.text))
                .child(
                    text(number.map(|n| n.to_string()).unwrap_or_default())
                        .font(font)
                        .color(p.tertiary)
                        .w(28.0)
                        .align(rune::Align::End)
                        .mr(6.0)
                        .a11y_hidden(),
                )
                .child(text(marker).font(font).color(mark_color).w(12.0).a11y_hidden())
                .child(
                    text(if line.text.is_empty() { " ".to_string() } else { line.text.clone() })
                        .font(font)
                        .color(if line.kind == DiffKind::Context { p.secondary } else { p.text })
                        .wrap_anywhere()
                        .selectable(true)
                        .selection_color(p.selection)
                        .grow(1.0)
                        .w(0.0)
                        .pr(8.0),
                );
            if let Some(fill) = fill {
                r = r.fill(fill).border_sides([0.0, 0.0, 0.0, 2.0], mark_color);
            }
            c = c.child(r);
        }
        remaining = remaining.saturating_sub(hunk.lines.len());
    }
    if total > PREVIEW_LINES {
        let key = key.to_string();
        c = c.child(
            row()
                .key(format!("companion-diff-more-{key}"))
                .w_full()
                .h(24.0)
                .center()
                .gap(4.0)
                .hover_group()
                .role("button")
                .focusable(true)
                .expanded(show_all)
                .on_press(move |s: &mut App| {
                    s.companion.diff_open.insert(key.clone(), !show_all);
                })
                .child(
                    icon(if show_all { &icons::CHEVRON_UP } else { &icons::CHEVRON_DOWN }, 10.0)
                        .color(p.secondary)
                        .group_color(p.text),
                )
                .child(
                    text(if show_all {
                        "Show Less".to_string()
                    } else {
                        format!("Show All {total} Lines")
                    })
                    .font(theme::ui(11.0, 500.0))
                    .color(p.secondary)
                    .group_color(p.text),
                ),
        );
    }
    c
}

// MARK: Pending review

/// Stays above the composer while OpenCode waits for a decision on an edit, wherever the change
/// card has scrolled to. ⌘↩ accepts and ⌘⌫ declines.
fn review_bar(s: &App, change: &ChangePart, p: &Palette) -> El {
    let first = change.files.first();
    let label = match change.files.len() {
        0 => "Suggested edit".to_string(),
        1 => first.unwrap().display_path.clone(),
        n => format!("{} and {} more", first.unwrap().display_path, n - 1),
    };
    let (doc, _) = super::context(s);
    let elsewhere = first
        .filter(|f| doc.as_deref() != Some(Path::new(&f.path)) && f.status != FileStatus::Deleted);
    let title = col()
        .gap(1.0)
        .grow(1.0)
        .w(0.0)
        .min_w(0.0)
        .help(label.clone())
        .child(text("Suggested edit").font(theme::ui(12.5, 500.0)).color(p.text).truncate())
        .child(text(label).font(theme::mono(11.0, 400.0)).color(p.tertiary).truncate_middle());
    let mut buttons = row().gap(6.0).center_y();
    if let Some(f) = elsewhere {
        let path = PathBuf::from(&f.path);
        buttons = buttons.child(
            pill("companion-review-open", None, "Open", Pill::Quiet, p)
                .help(format!("Open {}", f.display_path))
                .on_press_tx(move |s: &mut App, tx: &mut Tx| {
                    s.open_paths(std::slice::from_ref(&path), tx)
                }),
        );
    }
    if let Some(permission) = change.permission_id.clone() {
        // The buttons go once pressed: the keyboard goes on in the message field.
        let decide = |permission: String, decision: Decision| {
            move |s: &mut App| {
                s.companion.review(&permission, decision);
                s.companion.composer.focused = true;
            }
        };
        buttons = buttons
            .child(
                pill("companion-review-decline", None, "Decline", Pill::Secondary, p)
                    .help(crate::platform::label("Decline (⌘⌫)"))
                    .on_press(decide(permission.clone(), Decision::Reject)),
            )
            .child(
                pill("companion-review-accept", None, "Accept", Pill::Primary, p)
                    .help(crate::platform::label("Accept (⌘↩)"))
                    .on_press(decide(permission, Decision::Approve)),
            );
    }
    // In a narrow panel the buttons take a line of their own.
    let body = if shown_width(s) < 340.0 {
        col()
            .w_full()
            .gap(8.0)
            .child(row().w_full().child(title))
            .child(row().w_full().justify_end().child(buttons))
    } else {
        row().w_full().gap(8.0).center_y().child(title).child(buttons)
    };
    let bar = card(12.0, p.paper, p.strong_line, p)
        .key("companion-review")
        .w_full()
        .child(body.pl(12.0).pr(8.0).py(8.0))
        .transition(rune::Transition::opacity());
    row().w_full().pl(LEADING).pr(TRAILING).pt(6.0).child(bar)
}

// MARK: Composer

/// Documents the user can attach with @: the sidebar's folder.
fn folder_documents(s: &App) -> Vec<PathBuf> {
    let Some(scan) = &s.tab().scan else { return Vec::new() };
    let mut out = Vec::new();
    crate::files::flatten_files(&scan.tree, &mut out);
    out.retain(|p| crate::files::is_document(p));
    out
}

fn relative(path: &Path, root: Option<&Path>) -> String {
    match root.and_then(|r| path.strip_prefix(r).ok()) {
        Some(rel) => rel.to_string_lossy().into_owned(),
        None => file_name(path),
    }
}

fn mention_results(s: &App) -> Vec<PathBuf> {
    let Some(query) = &s.companion.mention else { return Vec::new() };
    let (doc, folder) = super::context(s);
    let candidates: Vec<PathBuf> =
        folder_documents(s).into_iter().filter(|p| Some(p) != doc.as_ref()).collect();
    if query.is_empty() {
        return candidates.into_iter().take(8).collect();
    }
    let mut scored: Vec<(f64, PathBuf)> = candidates
        .into_iter()
        .filter_map(|p| {
            let score = crate::files::fuzzy_score(query, &file_name(&p))
                .max(crate::files::fuzzy_score(query, &relative(&p, folder.as_deref())));
            (score > 0.0).then_some((score, p))
        })
        .collect();
    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    scored.into_iter().take(8).map(|(_, p)| p).collect()
}

/// The `@query` at the end of the message, if one is being typed.
fn mention_query(text: &str) -> Option<String> {
    let at = text.rfind('@')?;
    let query = &text[at + 1..];
    let starts = at == 0 || text[..at].chars().next_back().is_some_and(char::is_whitespace);
    (starts && !query.contains(char::is_whitespace)).then(|| query.to_string())
}

impl super::Companion {
    fn update_mention(&mut self) {
        let at = self.composer.text.rfind('@');
        if self.mention_closed != at {
            self.mention_closed = None;
        }
        let query = mention_query(&self.composer.text).filter(|_| self.mention_closed.is_none());
        if query != self.mention {
            self.mention_index = 0;
        }
        self.mention = query;
    }

    fn start_mention(&mut self) {
        let mut text = self.composer.text.clone();
        if !text.is_empty() && !text.ends_with(' ') {
            text.push(' ');
        }
        text.push('@');
        self.composer.replace_text(text);
        self.mention = Some(String::new());
        self.mention_index = 0;
        self.mention_closed = None;
        self.composer.focused = true;
    }

    fn pick_mention(&mut self, path: &Path) {
        self.conversation.add_tag(ContextTag::new(path.to_string_lossy()));
        let text = &self.composer.text;
        if let Some(at) = text.rfind('@') {
            let kept = text[..at].to_string();
            self.composer.replace_text(kept);
        }
        self.mention = None;
        self.composer.focused = true;
    }
}

fn submit(s: &mut App) {
    let text = s.companion.composer.text.clone();
    if text.trim().is_empty() {
        return;
    }
    let conversation = &s.companion.conversation;
    if conversation.streaming {
        let why = if conversation.pending_change().is_some() {
            "Accept or decline the edit first."
        } else {
            super::WAIT_FOR_REPLY
        };
        s.show_toast(why.into());
        return;
    }
    let (doc, folder) = super::context(s);
    s.companion.send(&text, doc.as_deref(), folder.as_deref());
    s.companion.composer.clear();
    s.companion.mention = None;
    s.companion.mention_closed = None;
}

fn composer_key(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let results = if s.companion.mention.is_some() { mention_results(s) } else { Vec::new() };
    if !results.is_empty() {
        let c = &mut s.companion;
        match ev.key {
            Key::Down => {
                c.mention_index = (c.mention_index + 1) % results.len();
                return true;
            }
            Key::Up => {
                c.mention_index =
                    if c.mention_index == 0 { results.len() - 1 } else { c.mention_index - 1 };
                return true;
            }
            Key::Enter | Key::Tab if !ev.mods.shift && !ev.mods.alt => {
                let pick = results[c.mention_index.min(results.len() - 1)].clone();
                c.pick_mention(&pick);
                return true;
            }
            _ => {}
        }
    }
    let c = &mut s.companion;
    let listed = !results.is_empty() || c.mention.as_ref().is_some_and(|q| !q.is_empty());
    if ev.key == Key::Escape && listed {
        c.mention = None;
        c.mention_closed = c.composer.text.rfind('@');
        return true;
    }
    if ev.mods.cmd && matches!(ev.key, Key::Enter | Key::Command('.')) {
        return panel_key(s, ev, tx);
    }
    ev.key == Key::Escape && s.companion.escape()
}

/// The message box: the field, then a row with @, the document, the model and Send. In the
/// greeting (`centered`) it sits in the middle of the panel.
fn composer(s: &App, p: &Palette, k: &rune_kit::Kit, centered: bool) -> El {
    let c = &s.companion;
    let (doc, folder) = super::context(s);
    let streaming = c.conversation.streaming;
    let mut outer = col().key("companion-composer").w_full().pl(LEADING).pr(TRAILING);
    outer = if centered { outer } else { outer.pb(GUTTER).pt(8.0) };

    let results = mention_results(s);
    let unmatched = results.is_empty() && c.mention.as_ref().is_some_and(|q| !q.is_empty());
    if unmatched || (c.mention.is_some() && !results.is_empty()) {
        let mut list = col()
            .key("companion-mentions")
            .w_full()
            .gap(1.0)
            .padding(4.0)
            .radius(p.r(10.0))
            .fill(p.elevated)
            .border(1.0, p.float_line())
            .shadow(3.0, 20.0, p.shadow)
            .role("listbox")
            .label("Documents")
            .mb(6.0);
        if unmatched {
            list = list.child(row().h(26.0).px(8.0).center_y().child(
                text("No matching documents").font(theme::ui(12.5, 400.0)).color(p.secondary),
            ));
        }
        for (i, path) in results.iter().enumerate() {
            let parent = path.parent().map(Path::to_path_buf);
            let folder_label = match (parent.as_deref(), folder.as_deref()) {
                (Some(parent), Some(root)) if parent == root => String::new(),
                (Some(parent), root) => relative(parent, root),
                _ => String::new(),
            };
            let pick = path.clone();
            let mut r = row()
                .key(format!("companion-mention-{i}"))
                .w_full()
                .h(26.0)
                .px(8.0)
                .gap(8.0)
                .center_y()
                .radius(p.r(6.0))
                .hover(p.hover)
                .press(p.selected)
                .motion(Spring::NONE)
                .role("option")
                .label(file_name(path))
                .checked(i == c.mention_index)
                .on_press(move |s: &mut App| s.companion.pick_mention(&pick))
                .child(icon(&icons::DOC, 12.0).color(p.tertiary))
                .child(
                    text(file_name(path))
                        .font(theme::ui(12.5, 400.0))
                        .color(p.text)
                        .truncate()
                        .help_when_truncated(file_name(path)),
                )
                .child(el().grow(1.0))
                .child(
                    text(folder_label.clone())
                        .font(theme::mono(10.5, 400.0))
                        .color(p.tertiary)
                        .truncate_head()
                        .help_when_truncated(folder_label),
                );
            if i == c.mention_index {
                r = r.fill(p.selected);
            }
            list = list.child(r);
        }
        outer = outer.child(list);
    }

    let mut card_col = col()
        .w_full()
        .radius(p.r(16.0))
        .fill(p.paper)
        .border(1.0, if c.composer.focused { p.accent.alpha(0.45) } else { p.strong_line })
        .shadow(2.0, 8.0, p.shadow.alpha(p.shadow.a * 0.5))
        .role("group")
        // A press anywhere on the card puts the caret in the message field.
        .on_press(|s: &mut App| s.companion.composer.focused = true);

    if !c.conversation.tags.is_empty() {
        let mut chips = row().gap(4.0).center_y();
        for tag in &c.conversation.tags {
            let id = tag.source_id.clone();
            chips = chips.child(
                chip(
                    format!("companion-chip-{}", tag.source_id),
                    &ci::AT,
                    &logic_basename(&tag.path),
                    false,
                    Some(id),
                    p,
                )
                .help(tag.path.clone()),
            );
        }
        card_col = card_col.child(col().w_full().px(12.0).pt(10.0).scroll_x().child(chips));
    }

    let has_question = c.conversation.messages.iter().any(|m| m.role == Role::User);
    let placeholder = if c.conversation.pending_change().is_some() {
        "Accept or decline the edit to continue…"
    } else if streaming {
        "Write your next message…"
    } else if has_question {
        "Reply…"
    } else if c.agent.edits() {
        "Ask a question or request an edit…"
    } else {
        "Ask a question…"
    };
    let field = rune::text_input(&c.composer, theme::ui(13.5, 400.0).lh(19.0))
        .key("companion-input")
        .w_full()
        .color(p.text)
        .placeholder(placeholder, p.tertiary)
        .caret(p.text, p.selection)
        .label("Message the companion")
        .on_edit(|s: &mut App| &mut s.companion.composer)
        .on_submit(|s: &mut App, _tx: &mut Tx| submit(s))
        .on_input_change(|s: &mut App, _tx: &mut Tx| s.companion.update_mention())
        .on_input_key(composer_key)
        .active_descendant(if results.is_empty() {
            String::new()
        } else {
            format!("companion-mention-{}", c.mention_index.min(results.len() - 1))
        });
    card_col = card_col.child(
        el().key("companion-field")
            .w_full()
            .px(14.0)
            .pt(12.0)
            .pb(6.0)
            .cursor(Cursor::Text)
            .child(rune::auto_grow(field, 1, 10)),
    );

    let has_documents = s.tab().scan.as_ref().is_some_and(|sc| !sc.tree.is_empty());
    let mut bar = row().w_full().px(8.0).pb(8.0).gap(2.0).center_y().child(
        icon_button("companion-mention", &ci::AT, "Add a Document", 28.0, 14.0, p, has_documents)
            .help(if has_documents {
                "Add a Document"
            } else {
                "Open a folder to add its documents"
            })
            .on_press(|s: &mut App| s.companion.start_mention()),
    );
    if let Some(d) = &doc {
        let reach = if c.agent.edits() { "and suggest edits" } else { "but can’t edit it" };
        bar = bar.child(
            composer_chip(
                "companion-chip-doc",
                Some(&icons::DOC),
                file_name(d),
                None,
                p.secondary,
                false,
                p,
            )
            .help(format!("{} can read {} {reach}.", c.agent.name(), d.display())),
        );
    }
    bar = bar.child(el().grow(1.0).min_w(6.0)).child(model_picker(c, p));
    let stop_help = if c.conversation.pending_change().is_some() {
        "Stop and decline the edit"
    } else {
        "Stop (Esc)"
    };
    let send_help = if crate::platform::MAC { "Send (↩)" } else { "Send (Enter)" };
    let active = streaming || !c.composer.text.trim().is_empty();
    let send = row()
        // One key for both, so pressing Send doesn't remove the button that has the keyboard.
        .key("companion-send")
        .size(28.0, 28.0)
        .ml(4.0)
        .center()
        .radius(p.r(8.0))
        .fill(p.accent.alpha(if active { 1.0 } else { 0.35 }))
        .role("button")
        .label(if streaming { "Stop" } else { "Send" })
        .help(if streaming { stop_help } else { send_help })
        .child(
            icon(
                if streaming { &icons::STOP } else { &ci::ARROW_UP },
                if streaming { 11.0 } else { 14.0 },
            )
            .color(p.on_accent),
        );
    let send = if !active {
        send.disabled(true)
    } else if streaming {
        send.focusable(true).press_scale(0.97).on_press(|s: &mut App| s.companion.stop())
    } else {
        send.focusable(true).press_scale(0.97).on_press(|s: &mut App| submit(s))
    };
    let _ = k;
    outer.child(card_col.child(bar.child(send)))
}

/// A quiet button in the composer's bottom row: an icon and a few words, filled on hover.
fn composer_chip(
    key: &str,
    glyph: Option<&'static Icon>,
    title: String,
    trailing: Option<String>,
    tint: Color,
    menu: bool,
    p: &Palette,
) -> El {
    let mut r = row()
        .key(key.to_string())
        .h(28.0)
        .px(8.0)
        .gap(5.0)
        .center_y()
        .shrink()
        .min_w(0.0)
        .radius(p.r(8.0))
        .label(title.clone());
    if let Some(g) = glyph {
        r = r.child(icon(g, 12.0).color(tint));
    }
    r = r
        .child(text(title).font(theme::ui(12.0, 500.0)).color(tint).truncate().shrink().min_w(0.0));
    if let Some(t) = trailing {
        r = r.child(text(t).font(theme::ui(12.0, 400.0)).color(p.tertiary));
    }
    if menu {
        r = r
            .child(icon(&icons::CHEVRON_DOWN, 8.0).color(p.tertiary))
            .hover(p.hover)
            .press(p.selected)
            .press_scale(0.97);
    }
    r
}

fn logic_basename(path: &str) -> String {
    super::events::basename(path)
}

/// A document the message refers to, as a small mono pill.
fn chip(
    key: String,
    glyph: &'static Icon,
    title: &str,
    secondary: bool,
    remove: Option<String>,
    p: &Palette,
) -> El {
    let mut c = row()
        .key(key.clone())
        .h(24.0)
        .max_w(180.0)
        .pl(8.0)
        .pr(if remove.is_some() { 0.0 } else { 8.0 })
        .gap(4.0)
        .center_y()
        .radius(p.r(12.0))
        .fill(p.hover)
        .border(1.0, p.line)
        .child(icon(glyph, 11.0).color(p.tertiary))
        .child(
            text(title.to_string())
                .font(theme::mono(11.0, 400.0))
                .color(if secondary { p.secondary } else { p.text })
                .truncate_middle(),
        );
    if let Some(id) = remove {
        c = c.child(
            row()
                .key(format!("{key}-remove"))
                .size(24.0, 24.0)
                .center()
                .radius(p.r(12.0))
                .hover(p.hover)
                .press(p.selected)
                .role("button")
                .label(format!("Remove {title}"))
                .focusable(true)
                .on_press(move |s: &mut App| s.companion.conversation.remove_tag(&id))
                .child(icon(&ci::XMARK, 8.0).color(p.tertiary)),
        );
    }
    c
}

/// "Sonnet 5.5": a model's name without its maker, for the narrow composer button.
fn short_name(name: &str) -> String {
    let name = name.rsplit_once('/').map_or(name, |(_, n)| n);
    name.strip_prefix("Claude ").unwrap_or(name).to_string()
}

/// The model button: the searchable picker for OpenCode's many models, a menu with the effort
/// levels for the ACP agents.
fn model_picker(c: &super::Companion, p: &Palette) -> El {
    let state = &c.models;
    let unavailable = state.stale || state.options.is_empty();
    let label = match state.current_option() {
        Some(o) => short_name(&o.name),
        None if state.stale => "Loading models…".into(),
        None if c.agent.is_acp() => "Default model".into(),
        None => "Choose a model".into(),
    };
    let effort = state
        .effort
        .as_ref()
        .and_then(|e| state.efforts.iter().find(|o| &o.value == e))
        .map(|o| o.name.clone());
    let help = if unavailable {
        state.unavailable_reason.clone().unwrap_or_default()
    } else {
        match state.current_option() {
            Some(o) if c.agent.is_acp() => format!("{}. Change model or effort.", o.name),
            Some(o) => format!("{} · {}", o.name, o.provider_name),
            None => "Choose a model".into(),
        }
    };
    let b =
        composer_chip("companion-model", None, label.clone(), effort, p.secondary, !unavailable, p)
            .role("combobox")
            .label(format!("Model: {label}"))
            .help(help)
            .opacity(if unavailable { 0.6 } else { 1.0 });
    if unavailable {
        return b.disabled(true);
    }
    if c.agent.is_acp() {
        return b
            .focusable(true)
            .has_popup(HasPopup::Menu)
            .on_press_tx(|s: &mut App, tx: &mut Tx| open_acp_model_menu(s, tx));
    }
    b.focusable(true)
        .has_popup(HasPopup::Dialog)
        .expanded(c.picker == Some(PickerFor::Composer))
        .on_press_tx(|s: &mut App, tx: &mut Tx| picker::open(s, PickerFor::Composer, tx))
}

/// An ACP agent's models, grouped by maker when there are many, then the effort levels.
fn open_acp_model_menu(s: &mut App, tx: &mut Tx) {
    let state = &s.companion.models;
    let current = state.current.clone();
    let item = |o: &ModelOption| {
        PopupItem::new(format!("m:{}", o.value), o.name.clone())
            .checked(current.as_deref() == Some(o.value.as_str()))
    };
    let mut menu = PopupMenu::new();
    let providers = state.providers();
    if state.options.len() <= 12 || providers.len() <= 1 {
        menu = menu.items(state.options.iter().map(item));
    } else {
        for provider in providers {
            let sub = PopupMenu::new()
                .items(state.options.iter().filter(|o| o.provider_name == provider).map(item));
            menu = menu.submenu(provider, sub);
        }
    }
    menu = menu.separator();
    if state.efforts.is_empty() {
        let name =
            state.current_option().map(|o| o.name.clone()).unwrap_or_else(|| "This model".into());
        menu = menu
            .item(PopupItem::new("effort", format!("{name} sets its own effort.")).enabled(false));
    } else {
        menu = menu.item(PopupItem::new("effort", "Effort").enabled(false));
        for o in &state.efforts {
            menu = menu.item(
                PopupItem::new(format!("e:{}", o.value), o.name.clone())
                    .checked(state.effort.as_deref() == Some(o.value.as_str())),
            );
        }
    }
    tx.popup_menu(menu, "companion-model", |s: &mut App, picked: Option<&str>, _tx: &mut Tx| {
        let Some(picked) = picked else { return };
        if let Some(model) = picked.strip_prefix("m:") {
            s.companion.select_model(model);
        } else if let Some(effort) = picked.strip_prefix("e:") {
            s.companion.select_effort(effort);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_mention_being_typed() {
        assert_eq!(mention_query("@"), Some(String::new()));
        assert_eq!(mention_query("look at @no"), Some("no".into()));
        assert_eq!(mention_query("mail me@x"), None);
        assert_eq!(mention_query("@notes done"), None);
        assert_eq!(mention_query("plain"), None);
    }

    #[test]
    fn escape_stops_a_reply_but_never_declines_an_edit() {
        let env = rune::Env { system_dark: false, scale: 2.0 };
        let app = App::new("test".into(), Vec::new());
        let mut rt = rune::Runtime::new(app, crate::ui::view, (1100.0, 800.0), env);
        rt.on_key = Some(crate::ui::on_key);
        rt.update(|s, _| s.companion.demo());
        rt.frame(0.0);
        let escape = KeyEvent { key: Key::Escape, mods: rune::Mods::default() };
        for field in [true, false] {
            rt.update(|s, _| s.companion.composer.focused = field);
            rt.frame(1.0);
            rt.key(escape.clone());
            let c = &rt.state.companion.conversation;
            assert!(c.streaming && c.pending_change().is_some(), "from the composer: {field}");
        }

        // With nothing to review it stops the turn, wherever the keys are going.
        for field in [true, false] {
            rt.update(|s, _| {
                s.companion.conversation.reset();
                s.companion.conversation.append_user_message("Hello");
                s.companion.conversation.begin_request();
                s.companion.composer.focused = field;
            });
            rt.frame(2.0);
            rt.key(escape.clone());
            assert!(!rt.state.companion.conversation.streaming, "from the composer: {field}");
        }
        assert!(!rt.state.companion.escape(), "nothing left to stop");
    }

    #[test]
    fn reply_links_to_documents_scroll_to_their_heading() {
        let dir = crate::tests::TempDir::new("reply-link");
        let filler: String = (0..100).map(|i| format!("Paragraph {i}.\n\n")).collect();
        std::fs::write(dir.join("long.md"), format!("# Long\n\n{filler}## Setup\n\n{filler}"))
            .unwrap();
        let env = rune::Env { system_dark: false, scale: 2.0 };
        let app = App::new("test".into(), Vec::new());
        let mut rt = rune::Runtime::new(app, crate::ui::view, (1100.0, 800.0), env);
        rt.poll = Some(|s, now, tx| s.poll(now, tx));
        rt.update(|s, tx| {
            s.companion.directory = Some(dir.to_string_lossy().into_owned());
            open_reply_link(s, "long.md#setup", tx);
        });
        for i in 1..10 {
            rt.frame(i as f64 / 60.0);
        }
        let pane = rt.state.tab().pane();
        assert_eq!(pane.path(), Some(crate::files::normalize(&dir.join("long.md")).as_path()));
        assert_eq!(pane.visible.start, 101, "the Setup heading is at the top");
    }

    #[test]
    fn reply_links_open_web_pages_and_documents_only() {
        let web = reply_link("https://opencode.ai/docs", "/docs");
        assert!(matches!(web, Some(LinkTarget::External(u)) if u == "https://opencode.ai/docs"));
        let doc = reply_link("guide/intro.md#setup", "/docs");
        assert!(
            matches!(doc, Some(LinkTarget::Document(p, _)) if p == Path::new("/docs/guide/intro.md"))
        );
        assert!(reply_link("run.sh", "/docs").is_none());
        assert!(reply_link("file:///etc/passwd", "/docs").is_none());
        assert!(reply_link("x-apple.systempreferences:com.apple", "/docs").is_none());
        assert!(reply_link("#top", "/docs").is_none());
    }

    fn window() -> rune::Runtime<App> {
        let env = rune::Env { system_dark: false, scale: 2.0 };
        let app = App::new("test".into(), Vec::new());
        let mut rt = rune::Runtime::new(app, crate::ui::view, (1100.0, 800.0), env);
        rt.on_key = Some(crate::ui::on_key);
        rt.update(|s, _| s.companion.demo());
        rt.frame(0.0);
        rt
    }

    fn press(rt: &mut rune::Runtime<App>, key: Key) {
        rt.key(KeyEvent { key, mods: rune::Mods::default() });
        rt.frame(1.0);
    }

    #[test]
    fn deciding_an_edit_leaves_the_keyboard_in_the_message_field() {
        for button in ["companion-review-accept", "companion-review-decline"] {
            let mut rt = window();
            rt.update(|s, _| s.companion.composer.focused = false);
            rt.click(button);
            rt.frame(1.0);
            assert!(rt.find(button).is_none(), "{button} goes once pressed");
            assert!(rt.state.companion.composer.focused, "after {button}");
        }
    }

    #[test]
    fn a_failed_accept_says_why_and_offers_it_again() {
        let mut rt = window();
        assert!(rt.find("companion-notice").is_none());
        rt.update(|s, _| s.companion.conversation.error = Some("Couldn’t save.".into()));
        rt.frame(1.0);
        assert!(rt.find("companion-notice").is_some());
        assert!(rt.find("companion-review-accept").is_some());
        rt.click("companion-review-accept");
        rt.frame(1.0);
        assert!(rt.find("companion-notice").is_none(), "trying again clears it");
    }

    #[test]
    fn accepting_an_edit_that_no_longer_waits_fails_it() {
        let mut rt = window();
        rt.update(|s, _| s.companion.setup(std::sync::Arc::new(|| ())));
        rt.click("companion-review-accept");
        // The agent's side answers from its own thread.
        let began = std::time::Instant::now();
        while rt.state.companion.conversation.error.is_none() && began.elapsed().as_secs() < 5 {
            std::thread::sleep(std::time::Duration::from_millis(5));
            rt.update(|s, tx| _ = s.companion.poll(tx));
        }
        rt.frame(1.0);
        assert!(rt.find("companion-notice").is_some());
        assert!(rt.find("companion-review").is_none(), "it isn’t offered again");
        let c = &rt.state.companion.conversation;
        let failed = c
            .messages
            .iter()
            .flat_map(|m| &m.parts)
            .any(|p| matches!(p, Part::Change(c) if c.status == ChangeStatus::Failed));
        assert!(failed);
    }

    #[test]
    fn enter_while_an_edit_waits_keeps_the_message() {
        let mut rt = window();
        rt.update(|s, _| {
            s.companion.composer = rune::TextEdit::new("And the title?");
            submit(s);
        });
        let c = &rt.state.companion;
        assert_eq!(c.composer.text, "And the title?");
        assert!(c.conversation.pending_change().is_some());
        assert!(rt.state.toast.is_some());
    }

    #[test]
    fn escape_keeps_a_mention_closed_until_the_next_one() {
        let mut rt = window();
        let type_in = |rt: &mut rune::Runtime<App>, text: &str| {
            rt.update(|s, _| {
                s.companion.composer.text = text.into();
                s.companion.composer.focused = true;
                s.companion.update_mention();
            });
            rt.frame(1.0);
        };
        type_in(&mut rt, "see @zz");
        assert_eq!(rt.state.companion.mention.as_deref(), Some("zz"));
        press(&mut rt, Key::Escape);
        assert_eq!(rt.state.companion.mention, None);
        type_in(&mut rt, "see @zzq");
        assert_eq!(rt.state.companion.mention, None, "typing on doesn’t reopen it");
        type_in(&mut rt, "see @zzq and @n");
        assert_eq!(rt.state.companion.mention.as_deref(), Some("n"));
    }

    #[test]
    fn arrow_keys_resize_the_panel_within_its_limits() {
        let mut rt = window();
        rt.update(|s, tx| {
            s.companion.width = 380.0;
            tx.focus("companion-resize", true);
        });
        rt.frame(1.0);
        press(&mut rt, Key::Left);
        assert_eq!(rt.state.companion.width, 388.0);
        press(&mut rt, Key::Right);
        press(&mut rt, Key::Right);
        assert_eq!(rt.state.companion.width, 372.0);
        rt.update(|s, _| s.companion.width = crate::companion::MIN_WIDTH);
        rt.frame(1.0);
        press(&mut rt, Key::Right);
        assert_eq!(rt.state.companion.width, crate::companion::MIN_WIDTH);
    }

    #[test]
    fn a_narrow_window_keeps_the_wider_setting() {
        let env = rune::Env { system_dark: false, scale: 2.0 };
        let app = App::new("test".into(), Vec::new());
        let mut rt = rune::Runtime::new(app, crate::ui::view, (820.0, 600.0), env);
        rt.on_key = Some(crate::ui::on_key);
        rt.update(|s, tx| {
            s.prefs = crate::prefs::update(|p| p.sidebar_open = false);
            s.companion.demo();
            s.companion.width = 520.0;
            crate::companion::save_width(520.0);
            tx.focus("companion-resize", true);
        });
        rt.frame(0.0);
        rt.frame(1.0);
        assert_eq!(shown_width(&rt.state), 460.0);
        press(&mut rt, Key::Left);
        assert_eq!(rt.state.companion.width, 520.0, "there is no room to widen into");
        assert_eq!(crate::prefs::get().companion_width, 520.0);
        press(&mut rt, Key::Right);
        assert_eq!(rt.state.companion.width, 452.0);
        assert_eq!(crate::prefs::get().companion_width, 452.0);
    }

    #[test]
    fn a_held_key_decides_no_edit() {
        let cmd = rune::Mods { cmd: true, ..rune::Mods::default() };
        for key in [Key::Enter, Key::Backspace] {
            let mut rt = window();
            rt.update(|s, _| s.companion.composer.focused = false);
            rt.frame(1.0);
            let waiting = |rt: &rune::Runtime<App>| {
                rt.state.companion.conversation.pending_change().is_some()
            };
            let ev = KeyEvent { key: key.clone(), mods: cmd };
            rt.repeat_key(ev.clone());
            rt.frame(1.0);
            assert!(waiting(&rt), "{key:?} held from before the edit came");
            rt.key(ev);
            rt.frame(1.0);
            assert!(!waiting(&rt), "{key:?} pressed");
        }
    }
}
