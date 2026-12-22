//! The Notion part of Settings, under Experimental: turning it on, connecting a workspace, and
//! letting go of it.

use super::{Account, Status};
use crate::app::App;
use crate::sheets::{group, setting, switch};
use crate::theme::{self, Palette};
use rune::{El, Tx, col, el, row, text};
use std::sync::atomic::{AtomicBool, Ordering};

pub const KEY: &str = "notion-settings";
const FIELD: &str = "notion-token";

/// Settings is to come up at this section, as asked from another window.
static WANTED: AtomicBool = AtomicBool::new(false);

pub fn want() {
    WANTED.store(true, Ordering::Relaxed);
}

/// Goes to the section in this Settings window, if that was asked for.
pub fn come_up(s: &mut App, tx: &mut Tx) -> bool {
    if !WANTED.swap(false, Ordering::Relaxed) {
        return false;
    }
    // With ntn here, there's a button to press instead.
    s.notion_token.set_focused(super::is_on() && !super::account().has_ntn);
    tx.scroll_into_view(KEY);
    true
}

fn connect(s: &mut App) {
    if !s.notion_token.expose_secret(|t| t.trim().is_empty())
        && super::status() != Status::Connecting
    {
        super::connect(s.notion_token.take_secret());
    }
}

fn count(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, d) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(d);
    }
    out + if n == 1 { " page" } else { " pages" }
}

pub fn section(s: &App, p: &Palette, k: &rune_kit::Kit) -> El {
    let account = super::account();
    let on = s.prefs.experimental_notion;
    // What's saved is only deleted when asked, so it's said that it's there.
    let detail = match (on, account.workspace.as_str()) {
        (false, "") => {
            "Search and read your Notion pages here, and ask the companion about them.".into()
        }
        (false, name) => {
            format!("Pages from {name} are still saved here. Turn this on to delete them.")
        }
        (true, "") => "New, and may change. Turn it off to hide it everywhere.".into(),
        (true, _) => "New, and may change. Turning it off keeps the pages saved here.".to_string(),
    };
    let flip = switch(
        "experimental-notion",
        "Notion",
        &detail,
        on,
        |pr| pr.experimental_notion = !pr.experimental_notion,
        p,
        k,
    );
    if !on {
        return group("Experimental", p, vec![flip]).key(KEY);
    }
    let (mut rows, note) = match account.status {
        Status::On => connected(&account, p, k),
        _ => {
            let mut rows = Vec::new();
            if account.has_ntn {
                rows.push(ntn_row(&account, p, k));
            }
            // While the browser waits for its answer there's nothing else to do here.
            if account.code.is_none() {
                rows.push(token_row(s, &account, p, k));
            }
            if account.status == Status::Expired {
                rows.push(saved_row(&account, p, k));
            }
            (rows, if account.has_ntn { HOW_NTN } else { HOW }.to_string())
        }
    };
    rows.insert(0, flip);
    group("Experimental", p, rows).key(KEY).child(
        text(note).font(theme::ui(12.0, 400.0).lh(17.0)).color(p.tertiary).wrap().px(14.0).pt(2.0),
    )
}

const HOW: &str = "Give the token the Notion API capability. Mdow uses it only to read, and keeps it in this computer’s keychain. If Notion won’t let you make one, ask your workspace’s admin.";

const HOW_NTN: &str = "Mdow asks Notion through ntn, only to read, and never sees its login. A token of your own needs the Notion API capability, and is kept in this computer’s keychain. If Notion won’t let you in, ask your workspace’s admin.";

fn connected(account: &Account, p: &Palette, k: &rune_kit::Kit) -> (Vec<El>, String) {
    let pages = count(account.pages);
    let detail = if account.listing && !account.listed {
        format!("Listing titles… {pages} so far")
    } else {
        format!("{pages} to search in Quick Open")
    };
    let end = rune_kit::Button::new("Disconnect")
        .variant(rune_kit::ButtonVariant::Outline)
        .on_press(|_: &mut App| super::disconnect())
        .build(k)
        .key("notion-disconnect");
    let name = if account.workspace.is_empty() { "Notion" } else { &account.workspace };
    let mut note = "Quick Open searches the titles on this computer. Open from Notion sends what you type to Notion. Titles, and the pages you open, are saved on this computer. Disconnecting deletes them. Asking the companion about a page sends it to the AI you’ve chosen there.".to_string();
    if account.by_ntn {
        note = format!("Read through ntn, which stays logged in when you disconnect. {note}");
    } else if !account.kept {
        note = format!(
            "This computer has no keychain Mdow can use, so you’ll need the token again next time. {note}"
        );
    }
    (vec![setting(&format!("Connected to {name}"), Some(&detail), end, p)], note)
}

/// Connecting through Notion's CLI, and the login to approve in the browser.
fn ntn_row(account: &Account, p: &Palette, k: &rune_kit::Kit) -> El {
    if let Some(code) = &account.code {
        let again = rune_kit::Button::new("Open Again")
            .variant(rune_kit::ButtonVariant::Outline)
            .on_press(|_: &mut App, tx: &mut Tx| {
                if let Some(url) = super::login_to_open(true) {
                    let _ = tx.open_url(&url);
                }
            })
            .build(k)
            .key("notion-open-again");
        let cancel = rune_kit::Button::new("Cancel")
            .variant(rune_kit::ButtonVariant::Outline)
            .on_press(|_: &mut App| super::cancel())
            .build(k)
            .key("notion-cancel");
        let detail = format!("Check that it shows {code}.");
        let end = row().gap(8.0).child(again).child(cancel);
        return setting("Approve the login in your browser", Some(&detail), end, p);
    }
    let connecting = account.status == Status::Connecting;
    let busy = connecting && account.trying_ntn;
    let go = rune_kit::Button::new(if busy { "Connecting…" } else { "Connect" })
        .disabled(connecting)
        .on_press(|_: &mut App| super::connect_ntn())
        .build(k)
        .key("notion-ntn");
    let expired = account.status == Status::Expired;
    let label = if expired { "Connect again with ntn" } else { "Connect with ntn" };
    let detail =
        "Notion’s CLI is on this computer. Mdow uses its login, or opens your browser to log in.";
    let row = setting(label, Some(detail), go, p);
    match account.problem.as_ref().filter(|_| account.trying_ntn) {
        Some(why) => col().w_full().gap(10.0).child(row).child(problem(why, p)),
        None => row,
    }
}

fn problem(why: &str, p: &Palette) -> El {
    text(why.to_string())
        .key("notion-problem")
        .font(theme::ui(12.0, 400.0).lh(17.0))
        .color(p.removed)
        .wrap()
}

/// What's left of a workspace whose token is gone, to delete without a new one.
fn saved_row(account: &Account, p: &Palette, k: &rune_kit::Kit) -> El {
    let delete = rune_kit::Button::new("Delete")
        .variant(rune_kit::ButtonVariant::Outline)
        .on_press(|_: &mut App| super::disconnect())
        .build(k)
        .key("notion-delete");
    let label = if account.workspace.is_empty() {
        "Saved pages".to_string()
    } else {
        format!("Pages from {}", account.workspace)
    };
    let detail = "Titles, and the pages you opened, are still on this computer.";
    setting(&label, Some(detail), delete, p)
}

fn token_row(s: &App, account: &Account, p: &Palette, k: &rune_kit::Kit) -> El {
    let connecting = account.status == Status::Connecting;
    let (label, detail) = if account.has_ntn {
        ("Or use a token", "Make one in Notion, and paste it here.")
    } else if account.status == Status::Expired {
        ("Connect again", "The token expired or was removed.")
    } else {
        (
            "Connect your workspace",
            "Search and read your Notion pages here, with a token from Notion.",
        )
    };
    let make = rune_kit::Button::new("Get a Token…")
        .variant(rune_kit::ButtonVariant::Outline)
        .on_press(|_: &mut App, tx: &mut Tx| {
            let _ = tx.open_url(super::TOKENS_URL);
        })
        .build(k)
        .key("notion-get-token");
    let field = rune_kit::TextInput::new(s.notion_token.as_secure_edit())
        .secure()
        .placeholder("Paste the token")
        .label("Notion token")
        .width(None)
        .on_edit(|s: &mut App| s.notion_token.as_secure_edit_mut())
        .on_submit(|s: &mut App, _: &mut Tx| connect(s))
        .build(k)
        .key(FIELD);
    let busy = connecting && !(account.trying_ntn && account.has_ntn);
    let go = rune_kit::Button::new(if busy { "Connecting…" } else { "Connect" })
        .disabled(connecting || s.notion_token.is_empty())
        .on_press(connect)
        .build(k)
        .key("notion-connect");
    let mut c = col().w_full().gap(10.0).child(setting(label, Some(detail), make, p)).child(
        row().w_full().gap(8.0).center_y().child(el().grow(1.0).min_w(0.0).child(field)).child(go),
    );
    if let Some(why) = account.problem.as_ref().filter(|_| !(account.trying_ntn && account.has_ntn))
    {
        c = c.child(problem(why, p));
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notion::tests::{TOKEN, serve, wait};
    use rune::{Env, Key, KeyEvent, Runtime};

    #[test]
    fn pages_are_counted_in_words() {
        assert_eq!(["1 page", "999 pages", "1,204 pages"], [count(1), count(999), count(1204)]);
    }

    #[test]
    fn a_pasted_token_connects_and_disconnecting_asks_for_one_again() {
        let dir = crate::tests::TempDir::new("notion-settings");
        let _server = serve(&dir);
        let env = Env { system_dark: false, scale: 2.0 };
        let app = App::new("test".into(), Vec::new());
        let mut rt = Runtime::new(app, crate::ui::view, (1100.0, 1600.0), env);
        rt.update(|s, _| s.sheet = Some(crate::app::Sheet::Settings));
        rt.frame(0.0);
        rt.frame(1.0);
        rt.update(|_, tx| tx.scroll_into_view(KEY));
        rt.frame(1.0);
        rt.click(FIELD);
        // Windows are woken by a change; here each look at one is a poll and a frame.
        let look = |rt: &mut Runtime<App>| {
            rt.update(|s, tx| {
                s.poll(1.0, tx);
            });
            rt.frame(1.0);
        };
        rt.update(|s, _| s.notion_token.insert("nonsense"));
        look(&mut rt);
        rt.key(KeyEvent { key: Key::Enter, mods: Default::default() });
        look(&mut rt);
        wait("refused", || crate::notion::account().problem.is_some());
        look(&mut rt);
        assert!(rt.find("notion-problem").is_some());
        assert!(rt.state.notion_token.is_empty());

        rt.update(|s, _| s.notion_token.insert(TOKEN));
        look(&mut rt);
        rt.click("notion-connect");
        look(&mut rt);
        wait("listed", || crate::notion::account().listed);
        look(&mut rt);
        assert!(rt.accessibility_json().to_string().contains("Connected to Acme"));
        assert!(rt.find(FIELD).is_none());
        rt.update(|_, tx| tx.scroll_into_view(KEY));
        look(&mut rt);
        assert!(rt.find("notion-delete").is_none());
        crate::notion::tests::expire();
        look(&mut rt);
        rt.update(|_, tx| tx.scroll_into_view(KEY));
        look(&mut rt);
        assert!(rt.find(FIELD).is_some());
        rt.click("notion-delete");
        look(&mut rt);
        assert_eq!(crate::notion::account(), Account::default(), "nothing is left");
        assert!(crate::notion::is_on(), "disconnecting leaves Notion on");
        assert!(rt.find("notion-delete").is_none());
        assert!(rt.find(FIELD).is_some());
    }
}
