//! The titles of a workspace's pages, kept on this computer so searching them is instant.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    #[default]
    Page,
    /// A database's row, which is a page too.
    Row,
    /// A database. It says where its rows live, and isn't one of the results.
    Database,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Entry {
    pub id: String,
    pub title: String,
    /// The page or database it's in.
    pub parent: Option<String>,
    pub kind: Kind,
    /// A database of tasks, projects or the like: rows to track more than documents to read.
    pub tracker: bool,
    /// When it was last edited, in seconds since 1970.
    pub edited: i64,
    /// When it was last opened in Mdow, or 0.
    pub opened: i64,
}

impl Entry {
    /// A search result. `None` for one in the trash, or that isn't a page or a database.
    pub fn from_json(v: &Value) -> Option<Entry> {
        if v.get("in_trash").and_then(Value::as_bool) == Some(true) {
            return None;
        }
        let database = match v.get("object")?.as_str()? {
            "page" => false,
            "data_source" => true,
            _ => return None,
        };
        let title = if database {
            v.get("title")
        } else {
            let mut props = v.get("properties")?.as_object()?.values();
            props.find(|p| p.get("type").and_then(Value::as_str) == Some("title"))?.get("title")
        };
        let own = v.get("parent");
        let row = own.is_some_and(|p| p.get("data_source_id").is_some());
        // A data source's own parent is a database, which search doesn't list: its page is next.
        let parent = if database { v.get("database_parent").or(own) } else { own };
        let parent = parent.and_then(|p| {
            ["page_id", "data_source_id", "database_id"].iter().find_map(|k| p.get(*k)?.as_str())
        });
        let kind = v.get("database_type").and_then(Value::as_str);
        Some(Entry {
            id: plain_id(v.get("id")?.as_str()?),
            title: plain_text(title),
            parent: parent.map(plain_id),
            kind: match (database, row) {
                (true, _) => Kind::Database,
                (_, true) => Kind::Row,
                _ => Kind::Page,
            },
            tracker: matches!(kind, Some("tasks" | "projects" | "sprints" | "github_prs")),
            edited: v
                .get("last_edited_time")
                .and_then(Value::as_str)
                .and_then(seconds)
                .unwrap_or(0),
            opened: 0,
        })
    }
}

/// An id without its dashes, as page addresses have it.
pub fn plain_id(id: &str) -> String {
    id.replace('-', "").to_ascii_lowercase()
}

fn plain_text(rich: Option<&Value>) -> String {
    let parts = rich.and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let text: String =
        parts.iter().filter_map(|t| t.get("plain_text").and_then(Value::as_str)).collect();
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() { "Untitled".into() } else { text }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Library {
    /// The workspace's id: another one's pages don't mix with these.
    pub workspace: String,
    pub name: String,
    /// The member whose token listed them: another one may not see the same pages.
    pub owner: String,
    /// They're read through `ntn`, and not with a token of Mdow's.
    pub ntn: bool,
    /// `ntn` is asked for this workspace, whichever one it's set to since.
    pub pinned: bool,
    /// The newest edit first.
    entries: Vec<Entry>,
    /// When every page was last listed, in seconds since 1970.
    pub listed: i64,
    #[serde(skip)]
    at: HashMap<String, usize>,
}

impl Library {
    /// Whether these are the pages `who` reads. Someone Notion doesn't name could be anyone.
    pub fn belongs_to(&self, who: &super::api::Identity) -> bool {
        self.workspace == who.workspace && self.owner == who.owner && !who.owner.is_empty()
    }

    /// Whether a token read back from the keychain may read these pages. A library saved
    /// before owners were recorded has only its workspace to match until the owner is recorded.
    pub fn matches_resume(&self, who: &super::api::Identity) -> bool {
        !self.workspace.is_empty()
            && self.workspace == who.workspace
            && (self.owner.is_empty() || self.owner == who.owner)
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn get(&self, id: &str) -> Option<&Entry> {
        self.at.get(id).map(|i| &self.entries[*i])
    }

    pub fn pages(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter().filter(|e| e.kind != Kind::Database && !e.title.is_empty())
    }

    /// When the newest change in it was made.
    pub fn newest(&self) -> i64 {
        self.entries.first().map_or(0, |e| e.edited)
    }

    /// Puts the entries in order; after loading them or changing them.
    pub fn settle(&mut self) {
        self.entries.sort_by_key(|e| std::cmp::Reverse(e.edited));
        self.at = self.entries.iter().enumerate().map(|(i, e)| (e.id.clone(), i)).collect();
    }

    /// Adds `found`, or brings what's known of them up to date.
    pub fn add(&mut self, found: Vec<Entry>) {
        for mut e in found {
            match self.at.get(&e.id) {
                Some(i) => {
                    e.opened = self.entries[*i].opened;
                    self.entries[*i] = e;
                }
                None => {
                    self.at.insert(e.id.clone(), self.entries.len());
                    self.entries.push(e);
                }
            }
        }
        self.settle();
    }

    /// Keeps the entries `keep` holds for.
    pub fn retain(&mut self, keep: impl Fn(&Entry) -> bool) {
        self.entries.retain(keep);
        self.settle();
    }

    pub fn opened(&mut self, id: &str, now: i64) {
        match self.at.get(id) {
            Some(i) => self.entries[*i].opened = now,
            // Its title comes with the page.
            None => {
                let title = String::new();
                self.add(vec![Entry { id: id.into(), title, opened: now, ..Entry::default() }]);
            }
        }
    }

    /// The pages opened in Mdow, the latest first, then the latest edited, trackers' rows aside.
    pub fn recent(&self, n: usize) -> Vec<&Entry> {
        let mut out: Vec<&Entry> = self.pages().filter(|e| e.opened > 0).collect();
        out.sort_by_key(|e| std::cmp::Reverse(e.opened));
        out.truncate(n);
        let edited = self.pages().filter(|e| e.opened == 0 && !self.is_tracked(e));
        let room = n - out.len();
        out.extend(edited.take(room));
        out
    }

    /// Whether it's a row of tasks, projects or the like.
    pub fn is_tracked(&self, e: &Entry) -> bool {
        e.kind == Kind::Row
            && e.parent.as_deref().and_then(|p| self.get(p)).is_some_and(|p| p.tracker)
    }

    /// Where it lives: the two pages or databases above it, as far as they're known.
    pub fn place(&self, e: &Entry) -> String {
        let mut above = Vec::new();
        let mut parent = e.parent.as_deref();
        while above.len() < 2
            && let Some(p) = parent.and_then(|p| self.get(p))
        {
            above.push(p.title.as_str());
            parent = p.parent.as_deref();
        }
        above.reverse();
        above.join(" / ")
    }
}

/// An ISO 8601 time in UTC, as the API writes them, in seconds since 1970.
pub fn seconds(iso: &str) -> Option<i64> {
    let n = |range: std::ops::Range<usize>| iso.get(range)?.parse::<i64>().ok();
    let (y, m, d) = (n(0..4)?, n(5..7)?, n(8..10)?);
    let (h, min, s) = (n(11..13)?, n(14..16)?, n(17..19).unwrap_or(0));
    // Days since 1970 of a date in the Gregorian calendar, counting years from March.
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let year = y.rem_euclid(400);
    let day = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let days = era * 146_097 + year * 365 + year / 4 - year / 100 + day - 719_468;
    Some(days * 86_400 + h * 3600 + min * 60 + s)
}

pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// How long before `now` something was: "2h ago".
pub fn ago(then: i64, now: i64) -> String {
    let s = (now - then).max(0);
    match s {
        _ if then == 0 => String::new(),
        0..60 => "just now".into(),
        60..3600 => format!("{}m ago", s / 60),
        3600..86_400 => format!("{}h ago", s / 3600),
        86_400..2_592_000 => format!("{}d ago", s / 86_400),
        2_592_000..31_536_000 => format!("{}mo ago", s / 2_592_000),
        _ => format!("{}y ago", s / 31_536_000),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn page(id: &str, title: &str, parent: Value, edited: &str) -> Entry {
        Entry::from_json(&json!({
            "object": "page", "id": id, "parent": parent, "last_edited_time": edited,
            "properties": {"Name": {"type": "title", "title": [{"plain_text": title}]}},
        }))
        .unwrap()
    }

    #[test]
    fn times_are_read_and_told() {
        assert_eq!(seconds("1970-01-01T00:00:00.000Z"), Some(0));
        assert_eq!(seconds("2024-02-29T12:30:05.000Z"), Some(1_709_209_805));
        assert_eq!(seconds("2026-12-22T00:00:00.000Z"), Some(1_797_897_600));
        assert_eq!(seconds("soon"), None);
        let told = |s: i64| ago(1_000_000_000, 1_000_000_000 + s);
        assert_eq!(
            [told(5), told(300), told(7200), told(200_000)],
            ["just now", "5m ago", "2h ago", "2d ago"]
        );
        assert_eq!(ago(0, 10), "", "never");
    }

    #[test]
    fn results_know_where_they_live() {
        let mut lib = Library::default();
        let database = Entry::from_json(&json!({
            "object": "data_source", "id": "D-B", "title": [{"plain_text": "Proposals"}],
            "parent": {"type": "database_id", "database_id": "x"},
            "database_parent": {"type": "page_id", "page_id": "en-g"},
            "database_type": "tasks", "last_edited_time": "2026-01-01T00:00:00.000Z",
        }))
        .unwrap();
        lib.add(vec![
            page(
                "eng",
                "Engineering",
                json!({"type": "workspace", "workspace": true}),
                "2026-01-02T00:00:00.000Z",
            ),
            database,
            page(
                "r-1",
                " Move  ingest ",
                json!({"data_source_id": "db", "database_id": "x"}),
                "2026-01-03T00:00:00.000Z",
            ),
        ]);
        let row = lib.get("r1").unwrap();
        assert_eq!((row.title.as_str(), row.kind), ("Move ingest", Kind::Row));
        assert_eq!(lib.place(row), "Engineering / Proposals");
        assert!(lib.is_tracked(row));
        assert_eq!(lib.pages().count(), 2, "a database isn't a page");
        let recent: Vec<_> = lib.recent(5).iter().map(|e| e.id.clone()).collect();
        assert_eq!(recent, ["eng"], "tasks aren't offered unasked");
        lib.opened("r1", 50);
        let recent: Vec<_> = lib.recent(5).iter().map(|e| e.id.clone()).collect();
        assert_eq!(recent, ["r1", "eng"], "unless they were opened");
    }

    #[test]
    fn what_is_known_survives_a_newer_listing() {
        let mut lib = Library::default();
        lib.add(vec![page("a", "Old", json!({}), "2026-01-01T00:00:00.000Z")]);
        lib.opened("a", 9);
        lib.add(vec![page("a", "New", json!({}), "2026-01-05T00:00:00.000Z")]);
        let a = lib.get("a").unwrap();
        assert_eq!((a.title.as_str(), a.opened, lib.entries().len()), ("New", 9, 1));
        let trashed = json!({"object": "page", "id": "b", "in_trash": true, "properties": {}});
        assert_eq!(Entry::from_json(&trashed), None);
    }
}
