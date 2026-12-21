//! The OpenCode companion: a trailing panel to chat with OpenCode about the document and its
//! folder.
//!
//! - `types`, `conversation`, `events` and `logic` are the pure parts (and their tests).
//! - `client` speaks OpenCode 2's HTTP API, `process` finds and runs `opencode serve`.
//! - `service` owns the shared server and each window's session actor, off the UI thread.
//! - `view` draws the panel and `settings` the section in Settings.
//!
//! The window keeps a [`Companion`]: the conversation as it streams in, the composer and the
//! panel's own state. Its actor reports through a channel and the window's waker; `poll` folds
//! the reports in on the UI thread.

mod acp;
mod agents;
mod claude;
mod client;
mod codex;
mod conversation;
mod events;
mod icons;
mod logic;
mod picker;
mod process;
mod service;
mod settings;
mod types;
mod view;

pub use settings::settings_group_layered;
pub use view::MIN_CARD;
pub use view::panel;
pub use view::panel_key as window_key;

pub use agents::Agent;
use conversation::Conversation;
use rune::{LiveRegion, TextEdit, Tx};
use service::{Cmd, Handle, Msg};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use types::*;

/// Stops the OpenCode server and the other agents as the app ends (`rune::fast_exit`). Rune ends
/// a quitting app without dropping its windows or running `atexit`, so neither the last window's
/// `Handle` nor `process::install_cleanup`'s hook gets to stop them, and Cursor's agent outlives
/// its stdin closing. A server still starting isn't in the service yet, so it goes by its process
/// id too.
pub fn stop_server() {
    service::stop_now();
    process::stop_server_process();
    acp::stop_all();
}

/// Why a message can't go while a reply is still arriving.
const WAIT_FOR_REPLY: &str = "Wait for this reply to finish, or stop it.";

/// What a screen reader was last told about the chat.
#[derive(Default)]
struct Told {
    streaming: bool,
    /// The edit waiting for review, by its permission.
    review: Option<String>,
    error: Option<String>,
}

pub struct Companion {
    pub open: bool,
    /// The agent this window's chats run on.
    agent: Agent,
    conversation: Conversation,
    composer: TextEdit,
    status: Option<RuntimeStatus>,
    models: ModelState,
    revision: u64,
    handle: Option<Handle>,
    /// Whether this pane counts as visible to the shared runtime.
    visible: bool,
    /// The folder OpenCode last worked in, for reconnecting.
    directory: Option<String>,
    /// Disclosures (reasoning, tool calls, sources) the user opened.
    expanded: HashSet<String>,
    /// Diffs shown in full (true) or cut to their preview (false), by card and file.
    diff_open: HashMap<String, bool>,
    /// The `@` query being typed, and the highlighted result.
    mention: Option<String>,
    mention_index: usize,
    /// The `@` whose list Escape closed, by its place in the message.
    mention_closed: Option<usize>,
    /// The message whose Copy button just copied, and when.
    copied: Option<(String, Instant)>,
    /// Headless screenshots with `MDOW_COMPANION_DEMO` show a sample transcript.
    demo: bool,
    demo_filled: bool,
    /// The open model picker, its search and its highlighted row.
    picker: Option<picker::PickerFor>,
    picker_query: TextEdit,
    picker_index: usize,
    /// The panel's width as the user dragged it (clamped when drawn).
    width: f32,
    /// `width` as the drag under way found it, to go back to if it's cancelled.
    width_before: Option<f32>,
    told: Told,
    /// The model and effort this window's chat runs on, over the agent's shared list.
    session_model: Option<service::SessionModel>,
}

impl Default for Companion {
    fn default() -> Self {
        Companion {
            open: false,
            agent: saved_agent(),
            conversation: Conversation::default(),
            composer: TextEdit::new(""),
            status: None,
            models: ModelState::loading(),
            revision: 0,
            handle: None,
            visible: false,
            directory: None,
            expanded: HashSet::new(),
            diff_open: HashMap::new(),
            mention: None,
            mention_index: 0,
            mention_closed: None,
            copied: None,
            demo: rune::is_headless() && std::env::var_os("MDOW_COMPANION_DEMO").is_some(),
            demo_filled: false,
            picker: None,
            picker_query: TextEdit::new(""),
            picker_index: 0,
            width: saved_width(),
            width_before: None,
            told: Told::default(),
            session_model: None,
        }
    }
}

impl Companion {
    /// Called once per window: starts this window's session actor.
    pub fn setup(&mut self, waker: rune::Waker) {
        if self.handle.is_none() {
            self.handle = Some(service::spawn(waker));
        }
    }

    /// Folds in what the actor and the shared runtime reported. True when anything shown
    /// changed.
    pub fn poll(&mut self, tx: &mut Tx) -> bool {
        let mut changed = false;
        if self.demo && !self.demo_filled {
            self.demo_filled = true;
            self.fill_demo();
            changed = true;
        }
        if let Some(h) = &self.handle {
            let msgs: Vec<Msg> = h.rx.try_iter().collect();
            for msg in msgs {
                changed = true;
                match msg {
                    Msg::Update(u) => self.conversation.apply(u),
                    Msg::Error(e) => self.conversation.error = Some(e),
                    Msg::ReviewFailed { tool_call_id, permission_id } => {
                        let status = if permission_id.is_some() {
                            ChangeStatus::Pending
                        } else {
                            ChangeStatus::Failed
                        };
                        self.conversation.mark_reviewed(&tool_call_id, status, permission_id);
                    }
                    Msg::Session(shown) => {
                        shown.apply(self.agent, &mut self.models);
                        self.session_model = Some(shown);
                    }
                }
            }
        }
        let revision = service::revision();
        if revision != self.revision && self.handle.is_some() && !self.demo {
            self.revision = revision;
            let (status, mut models) = service::snapshot(self.agent);
            if let Some(shown) = &self.session_model {
                shown.apply(self.agent, &mut models);
            }
            if status != self.status || models != self.models {
                self.status = status;
                self.models = models;
                changed = true;
            }
        }
        if self.open != self.visible && self.handle.is_some() {
            self.visible = self.open;
            service::pane_visibility_changed(self.visible);
            if self.visible && !self.is_available() {
                self.connect();
            }
        }
        // The working line's timer counts whole seconds while a reply streams in: wake as the
        // next one ticks over.
        if self.open && self.conversation.streaming {
            let now = types::now_ms();
            let since = self.conversation.turn_started.unwrap_or(now);
            let into = now.saturating_sub(since) % 1000;
            tx.wake_after(Duration::from_millis(1000 - into + 10));
        }
        if let Some((_, at)) = &self.copied {
            let left = Duration::from_millis(1500).saturating_sub(at.elapsed());
            if left.is_zero() {
                self.copied = None;
                changed = true;
            } else {
                tx.wake_after(left);
            }
        }
        self.tell(tx);
        changed
    }

    /// Announces what a screen reader would otherwise miss: an error, an edit that needs a
    /// decision, a reply that finished. Each once, as it happens.
    fn tell(&mut self, tx: &mut Tx) {
        let c = &self.conversation;
        let change = c.pending_change();
        let review = change.and_then(|c| c.permission_id.as_ref());
        if let Some(error) = c.error.as_ref().filter(|e| self.told.error.as_ref() != Some(e)) {
            tx.announce(error.clone(), LiveRegion::Assertive);
        } else if review.is_some() && review != self.told.review.as_ref() {
            let name = match change.map(|c| c.files.as_slice()) {
                Some([file]) => file.display_path.clone(),
                Some(files) if !files.is_empty() => format!("{} documents", files.len()),
                _ => "a document".into(),
            };
            let text = format!("Suggested edit to {name}, waiting for review");
            tx.announce(text, LiveRegion::Assertive);
        } else if self.told.streaming
            && !c.streaming
            && c.messages.last().is_some_and(|m| m.status == Some(MessageStatus::Complete))
        {
            tx.announce("Reply finished", LiveRegion::Polite);
        }
        self.told.streaming = c.streaming;
        if self.told.review.as_ref() != review {
            self.told.review = review.cloned();
        }
        if self.told.error != c.error {
            self.told.error = c.error.clone();
        }
    }

    /// Shows or hides the panel. `doc` and `folder` are what the window shows; OpenCode works
    /// in the folder, else the document's.
    pub fn toggle(&mut self, doc: Option<&Path>, folder: Option<&Path>) {
        if self.open {
            self.hide();
        } else {
            self.open = true;
        }
        self.directory = Some(logic::session_directory(doc, folder, &logic::home()));
        if self.open {
            self.composer.focused = true;
        }
    }

    /// Hides the panel; a reply still arriving goes on.
    pub fn hide(&mut self) {
        self.open = false;
        if self.picker == Some(picker::PickerFor::Composer) {
            self.picker = None;
        }
    }

    /// Escape in the composer, or anywhere nothing else takes it: stops the reply arriving.
    /// Not while an edit waits for review, which stopping would decline. Whether it acted.
    pub fn escape(&mut self) -> bool {
        let stops = self.escape_stops();
        if stops {
            self.stop();
        }
        stops
    }

    fn escape_stops(&self) -> bool {
        self.open && self.conversation.streaming && self.conversation.pending_change().is_none()
    }

    /// Stops whatever runs for this window (it is closing or starting over).
    #[allow(dead_code)]
    pub fn shutdown(&mut self) {
        if self.conversation.streaming {
            self.stop();
        }
        // Closed first, so a new chat has no agent to connect to.
        self.open = false;
        self.new_chat();
        self.picker = None;
    }

    /// Documents with an edit waiting for review, for marking their tabs.
    #[allow(dead_code)]
    pub fn pending_review_paths(&self) -> Vec<String> {
        self.conversation.pending_review_paths()
    }

    fn is_available(&self) -> bool {
        self.status.as_ref().is_some_and(|s| s.availability == Availability::Available)
    }

    fn send_cmd(&self, cmd: Cmd) {
        if let Some(h) = &self.handle {
            h.send(cmd);
        }
    }

    /// Checks for OpenCode again and loads the models. Headless runs (snapshots, tests) never
    /// start a server.
    fn connect(&mut self) {
        if rune::is_headless() {
            return;
        }
        let directory = self.directory.clone().unwrap_or_else(logic::home);
        self.send_cmd(Cmd::Connect { agent: self.agent, directory });
    }

    /// Sends `text` with what the window shows as context.
    fn send(&mut self, text: &str, doc: Option<&Path>, folder: Option<&Path>) {
        let trimmed = text.trim();
        if trimmed.is_empty() || self.conversation.streaming {
            return;
        }
        let directory = logic::session_directory(doc, folder, &logic::home());
        self.directory = Some(directory.clone());
        self.conversation.append_user_message(trimmed);
        let mut carried: Vec<String> =
            doc.map(|d| events::basename(&d.to_string_lossy())).into_iter().collect();
        carried.extend(
            self.conversation.tags.iter().map(|t| format!("@{}", events::basename(&t.path))),
        );
        if let Some(m) = self.conversation.messages.last_mut() {
            m.context = (!carried.is_empty()).then(|| carried.join("  "));
        }
        self.conversation.begin_request();
        let Some(h) = &self.handle else { return };
        let epoch = h.epoch.load(Ordering::SeqCst);
        h.send(Cmd::Send {
            agent: self.agent,
            text: trimmed.to_string(),
            active_path: doc.map(|d| d.to_string_lossy().into_owned()),
            tags: self.conversation.tags.clone(),
            directory,
            epoch,
        });
    }

    fn bump_epoch(&self) {
        if let Some(h) = &self.handle {
            h.epoch.fetch_add(1, Ordering::SeqCst);
        }
    }

    fn stop(&mut self) {
        self.bump_epoch();
        self.conversation.cancel_request();
        self.send_cmd(Cmd::Stop);
    }

    fn new_chat(&mut self) {
        self.bump_epoch();
        self.conversation.reset();
        self.expanded.clear();
        self.diff_open.clear();
        self.send_cmd(Cmd::NewChat);
        self.follow_default(true);
    }

    /// Takes the agent saved in Settings, where that drops no chat: an empty one, a new one, or
    /// (`settings`) the Settings window, which only shows the choice.
    pub fn follow_default(&mut self, settings: bool) {
        let agent = saved_agent();
        if !self.demo && agent != self.agent && (settings || self.conversation.messages.is_empty())
        {
            self.adopt(agent);
        }
    }

    /// Accepts (`once`) or declines a suggested edit.
    fn review(&mut self, permission_id: &str, decision: Decision) {
        let Some(change) = self.conversation.change(permission_id) else { return };
        let tool_call_id = change.tool_call_id.clone();
        self.conversation.error = None;
        // Hide the buttons right away; OpenCode confirms with applied or rejected events.
        let status = if decision == Decision::Reject {
            ChangeStatus::Rejected
        } else {
            ChangeStatus::Pending
        };
        self.conversation.mark_reviewed(&tool_call_id, status, None);
        self.send_cmd(Cmd::Review {
            permission_id: permission_id.to_string(),
            tool_call_id,
            decision,
        });
    }

    fn select_model(&mut self, value: &str) {
        match service::select_model(self.agent, value) {
            Ok(()) => {
                self.conversation.error = None;
                self.models.current = Some(value.to_string());
                self.send_cmd(Cmd::SwitchModel(value.to_string()));
            }
            Err(e) => self.conversation.error = Some(e),
        }
    }

    fn select_effort(&mut self, value: &str) {
        service::select_effort(self.agent, value);
        self.models.effort = Some(value.to_string());
        self.send_cmd(Cmd::SwitchEffort(value.to_string()));
    }

    /// Runs this window's chats on `agent`, from a new chat, and makes it the default.
    fn choose_agent(&mut self, agent: Agent) {
        if agent == self.agent {
            return;
        }
        if self.conversation.streaming {
            self.stop();
        }
        crate::prefs::update(|p| p.companion_agent = agent.raw().to_string());
        self.new_chat();
        if self.agent != agent {
            self.adopt(agent);
        }
    }

    fn adopt(&mut self, agent: Agent) {
        self.agent = agent;
        self.session_model = None;
        if self.demo {
            return;
        }
        let (status, models) = service::snapshot(agent);
        self.status = status;
        self.models = models;
        self.revision = 0;
        if self.open {
            self.connect();
        }
    }

    fn toggle_expanded(&mut self, id: &str) {
        if !self.expanded.remove(id) {
            self.expanded.insert(id.to_string());
        }
    }

    /// Opens the panel on the sample transcript (the `companion-demo` scene).
    pub fn demo(&mut self) {
        self.open = true;
        self.demo = true;
        self.demo_filled = true;
        self.fill_demo();
    }

    /// A transcript with every kind of part, for screenshots (`MDOW_COMPANION_DEMO=1` with the
    /// `companion` scene). `MDOW_COMPANION_AGENT` picks the agent, `MDOW_COMPANION_STATE` shows
    /// the greeting (`empty`), a turn still working (`working`) or a setup screen (`missing`,
    /// `outdated`, `failed`).
    fn fill_demo(&mut self) {
        if let Some(agent) =
            std::env::var("MDOW_COMPANION_AGENT").ok().and_then(|a| Agent::from_raw(&a))
        {
            self.agent = agent;
        }
        if let Some(which) = std::env::var_os("MDOW_COMPANION_PICKER") {
            self.picker = Some(if which == "settings" {
                picker::PickerFor::Settings
            } else {
                picker::PickerFor::Composer
            });
            self.picker_query = TextEdit::new("");
            self.picker_query.focused = true;
        }
        let missing = match std::env::var("MDOW_COMPANION_STATE").as_deref() {
            Ok("missing") => Some(Availability::Missing),
            Ok("outdated") => Some(Availability::Outdated),
            Ok("failed") => Some(Availability::Failed),
            _ => None,
        };
        if let Some(availability) = missing {
            let version = (availability == Availability::Outdated).then(|| "1.18.34".to_string());
            self.status = Some(RuntimeStatus::new(availability, version, None));
            return;
        }
        let version = (!self.agent.is_acp()).then(|| "2.2.6".to_string());
        self.status = Some(RuntimeStatus::new(Availability::Available, version, None));
        let option = |provider: &str, provider_name: &str, id: &str, name: &str| ModelOption {
            value: if self.agent.is_acp() { id.to_string() } else { format!("{provider}/{id}") },
            name: name.into(),
            provider_id: provider.into(),
            provider_name: provider_name.into(),
        };
        let (options, current) = match self.agent {
            Agent::Codex => (
                vec![
                    option("OpenAI", "OpenAI", "gpt-6-codex", "GPT-6 Codex"),
                    option("OpenAI", "OpenAI", "gpt-6", "GPT-6"),
                    option("OpenAI", "OpenAI", "gpt-6-mini", "GPT-6 Mini"),
                ],
                "gpt-6-codex",
            ),
            Agent::OpenCode => (
                vec![
                    option("opencode", "OpenCode Zen", "claude-sonnet-5-5", "Claude Sonnet 5.5"),
                    option("opencode", "OpenCode Zen", "gpt-6", "GPT-6"),
                    option("openrouter", "OpenRouter", "deepseek-v4", "DeepSeek V4"),
                ],
                "opencode/claude-sonnet-5-5",
            ),
            _ => (
                vec![
                    option("Anthropic", "Anthropic", "claude-opus-5-5", "Claude Opus 5.5"),
                    option("Anthropic", "Anthropic", "claude-sonnet-5-5", "Claude Sonnet 5.5"),
                    option("Anthropic", "Anthropic", "claude-haiku-5-5", "Claude Haiku 5.5"),
                ],
                "claude-sonnet-5-5",
            ),
        };
        let effort = |v: &str, n: &str| EffortOption { value: v.into(), name: n.into() };
        self.models = ModelState {
            options,
            current: Some(current.into()),
            stale: false,
            unavailable_reason: None,
            efforts: if self.agent.is_acp() {
                vec![effort("low", "Low"), effort("medium", "Medium"), effort("high", "High")]
            } else {
                Vec::new()
            },
            effort: self.agent.is_acp().then(|| "medium".to_string()),
        };
        let state = std::env::var("MDOW_COMPANION_STATE").unwrap_or_default();
        if state == "empty" {
            return;
        }
        let c = &mut self.conversation;
        c.append_user_message("Summarize this document, then fix the typo in the intro.");
        if let Some(m) = c.messages.last_mut() {
            m.context = Some("README.md".into());
        }
        c.begin_request();
        c.apply(Update::Thinking(
            "The user wants a summary and a fix. I’ll read the README first, then look for the typo."
                .into(),
        ));
        if let Some(m) = c.messages.last_mut() {
            m.thinking.insert(0, (now_ms() - 6_000, now_ms()));
        }
        c.apply(Update::ThinkingDone);
        c.apply(Update::Tool(
            ToolPart::new("t1", "Read README.md", ToolState::Completed)
                .kind(Some("read".into()))
                .input(Some("{\n  \"path\": \"README.md\"\n}".into()))
                .output(Some("1: # Mdow".into())),
        ));
        c.apply(Update::Tool(
            ToolPart::new("t2", "Searched for “Markdwon”", ToolState::Completed)
                .kind(Some("search".into())),
        ));
        c.apply(Update::Citation(Citation {
            source_id: "read:/README.md".into(),
            path: "/README.md".into(),
            label: "README.md".into(),
        }));
        c.apply(Update::Delta(
            "**Mdow** is a calm reader for Markdown and HTML.\n\n- Native apps for *Mac* and *Linux*\n- Renders `mermaid` diagrams and math\n\n| System | Package |\n| --- | --- |\n| Linux | AppImage |\n| macOS | `Mdow.app` |\n\nThe [install guide](docs/install.md) has the details, and [OpenCode's docs](https://opencode.ai/docs) cover the companion.\n\n```sh\npnpm run dev\n```\n\nI fixed the typo below.".into(),
        ));
        let patch = "--- README.md\n+++ README.md\n@@ -1,4 +1,4 @@\n # Mdow\n \n-A quiet reader for Markdwon.\n+A quiet reader for Markdown.\n Open a folder to browse it.\n";
        c.apply(Update::Change {
            tool_call_id: "e1".into(),
            permission_id: Some("per_demo".into()),
            status: ChangeStatus::Pending,
            files: Some(vec![FileChange {
                path: "/README.md".into(),
                display_path: "README.md".into(),
                patch: patch.into(),
                additions: 1,
                deletions: 1,
                status: FileStatus::Modified,
            }]),
            error: None,
        });
        if state == "working" {
            c.apply(Update::Change {
                tool_call_id: "e1".into(),
                permission_id: None,
                status: ChangeStatus::Applied,
                files: None,
                error: None,
            });
            c.apply(Update::Done("x".into()));
            c.append_user_message("Is the install section still right for Linux?");
            if let Some(m) = c.messages.last_mut() {
                m.context = Some("README.md".into());
            }
            c.begin_request();
            c.turn_started = Some(now_ms() - 7_000);
            c.apply(Update::Tool(
                ToolPart::new("t3", "Read docs/install.md", ToolState::Running)
                    .kind(Some("read".into())),
            ));
        }
    }
}

#[cfg(test)]
impl Companion {
    /// A long chat for benchmarks: `turns` finished turns, then one streaming in.
    pub fn bench_transcript(&mut self, turns: usize) {
        self.open = true;
        self.demo = true;
        self.demo_filled = true;
        for _ in 0..turns {
            self.fill_demo();
            self.conversation.apply(Update::Done("x".into()));
        }
        self.conversation.append_user_message("And the rest?");
        self.conversation.begin_request();
    }

    /// One more word of the reply streaming in.
    pub fn bench_word(&mut self) {
        self.conversation.apply(Update::Delta("word ".into()));
    }
}

/// The window's document and folder, the companion's context.
fn context(s: &crate::app::App) -> (Option<PathBuf>, Option<PathBuf>) {
    let tab = s.tab();
    (tab.pane().path().map(Path::to_path_buf), tab.folder.clone())
}

/// The panel's width: 300 to 560 points, 380 by default.
pub const MIN_WIDTH: f32 = 300.0;
pub const MAX_WIDTH: f32 = 560.0;
pub const DEFAULT_WIDTH: f32 = 380.0;

fn saved_agent() -> Agent {
    Agent::from_raw(&crate::prefs::get().companion_agent).unwrap_or_default()
}

/// The width every window's panel starts at: the last one the user dragged to this session.
fn saved_width() -> f32 {
    crate::prefs::get().companion_width.clamp(MIN_WIDTH, MAX_WIDTH)
}

fn save_width(width: f32) {
    crate::prefs::update(|p| p.companion_width = width.clamp(MIN_WIDTH, MAX_WIDTH));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_saved_agent_reaches_empty_chats_but_never_drops_one() {
        let saved = saved_agent();
        let other = Agent::ALL.into_iter().find(|a| *a != saved).unwrap();
        let mut c = Companion { agent: other, ..Companion::default() };
        c.conversation.append_user_message("Hello");
        c.follow_default(false);
        assert_eq!(c.agent, other, "a chat keeps its agent");
        assert_eq!(c.conversation.messages.len(), 1);
        c.new_chat();
        assert_eq!(c.agent, saved, "a new chat takes the saved one");

        c.agent = other;
        c.follow_default(false);
        assert_eq!(c.agent, saved, "so does an empty one");
    }
}
