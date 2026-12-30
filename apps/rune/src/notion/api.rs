//! The parts of Notion's REST API that Mdow reads with. It never writes.

use super::library::{Entry, plain_id};
use super::ntn::Ntn;
use rune::SecretString;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

pub const VERSION: &str = "2026-12-01";
/// The most read of one answer, and of one picture.
pub const MAX_BYTES: u64 = 32 * 1024 * 1024;
/// Tries at one request, when Notion says to slow down or has trouble.
const TRIES: usize = 4;
/// The most parts of a long page asked for one by one.
const MAX_LEFT_OUT: usize = 20;
/// How many parts, or pictures, of a page are asked for at a time.
pub const AT_ONCE: usize = 6;
/// How soon a request has to fail to be worth making again: one that hung took a minute.
const SOON: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The token is wrong, expired or revoked.
    Token,
    /// There's no such page, or the token's owner can't see it.
    Missing,
    Offline,
    /// `ntn` is logged in as someone else than when it was connected.
    Changed,
    /// Notion has too much to do, or trouble of its own: it may answer later.
    Busy(String),
    /// Notion turned the request itself down, or answers with more than Mdow reads. Asking again
    /// won't change that.
    Refused(String),
    /// Something went wrong on the way or on this computer, and may not the next time.
    Other(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Error::Token => "Notion didn’t accept this token. Check that you copied all of it.",
            Error::Missing => "Notion couldn’t find that page.",
            Error::Changed => {
                "ntn is logged in as someone else now. Connect again to read their pages."
            }
            Error::Offline => "Couldn’t reach Notion. Check your connection.",
            Error::Busy(why) | Error::Refused(why) | Error::Other(why) => why,
        })
    }
}

pub fn too_long() -> Error {
    Error::Refused("Notion’s answer is too long for Mdow to read.".into())
}

/// What Notion not saying whose login it is means.
const NOBODY: &str = "Notion wouldn’t say whose account this is. Your workspace may not let Mdow read it: ask its admin.";

/// How Notion is asked.
pub enum Way {
    /// With a token pasted in Settings.
    Token(SecretString),
    /// Through Notion's own CLI, with its login, which Mdow never sees.
    Ntn(Ntn),
}

/// Notion's answer to one request.
pub struct Reply {
    pub status: u16,
    /// How many seconds Notion says to wait before trying again.
    pub wait: Option<u64>,
    pub json: Value,
}

pub struct Api {
    pub base: String,
    agent: ureq::Agent,
}

/// Whose pages are read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    pub workspace: String,
    pub name: String,
    /// The member whose token or login it is, and who sees what they can; or if Notion doesn't
    /// name them, the login itself. Empty when Notion says neither.
    pub owner: String,
}

/// A page of search results, and where the next one starts.
pub struct Found {
    pub entries: Vec<Entry>,
    pub next: Option<String>,
}

impl Api {
    pub fn new(base: &str) -> Api {
        let config = ureq::Agent::config_builder()
            .http_status_as_error(false)
            // The token goes to Notion and nowhere it might point.
            .max_redirects(0)
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_global(Some(Duration::from_secs(60)))
            .build();
        Api { base: base.into(), agent: ureq::Agent::new_with_config(config) }
    }

    /// What Notion answers to one request made with the pasted `token`.
    fn send(&self, token: &str, path: &str, body: Option<&Value>) -> Result<Reply, Error> {
        let url = format!("{}{path}", self.base);
        let auth = format!("Bearer {token}");
        let sent = match body {
            Some(body) => self
                .agent
                .post(&url)
                .header("Authorization", &auth)
                .header("Notion-Version", VERSION)
                .header("Content-Type", "application/json")
                .send(body.to_string()),
            None => self
                .agent
                .get(&url)
                .header("Authorization", &auth)
                .header("Notion-Version", VERSION)
                .call(),
        };
        let response = sent.map_err(|_| Error::Offline)?;
        let status = response.status().as_u16();
        let wait = response.headers().get("Retry-After");
        let wait = wait.and_then(|v| v.to_str().ok()?.parse::<u64>().ok());
        let body = response.into_body().with_config().limit(MAX_BYTES).read_to_vec();
        let body = body.map_err(|e| match e {
            ureq::Error::BodyExceedsLimit(_) => too_long(),
            _ => Error::Offline,
        })?;
        let json = match serde_json::from_slice(&body) {
            Ok(json) => json,
            Err(_) if status == 200 => {
                return Err(Error::Other("Mdow couldn’t read what Notion answered.".into()));
            }
            Err(_) => Value::Null,
        };
        Ok(Reply { status, wait, json })
    }

    fn call(&self, way: &Way, path: &str, body: Option<Value>) -> Result<Value, Error> {
        self.call_while(&|| true, way, path, body)
    }

    /// [`Api::call`], trying again only while it's `wanted`: the connection may end meanwhile.
    fn call_while(
        &self,
        wanted: &dyn Fn() -> bool,
        way: &Way,
        path: &str,
        body: Option<Value>,
    ) -> Result<Value, Error> {
        let mut tried = 0;
        loop {
            tried += 1;
            let Reply { status, wait, json } = match way {
                Way::Token(token) => {
                    token.expose_secret(|token| self.send(token, path, body.as_ref()))?
                }
                Way::Ntn(ntn) => ntn.send(path, body.as_ref())?,
            };
            if matches!(status, 429 | 500 | 502 | 503 | 504 | 529) && tried < TRIES {
                std::thread::sleep(Duration::from_secs(wait.unwrap_or(1 << tried).min(60)));
                if !wanted() {
                    return Err(Error::Offline);
                }
                continue;
            }
            // What Notion says no with is an object. Anything else is from something in between.
            let from_notion = json.is_object();
            return match status {
                200 => Ok(json),
                401 => Err(Error::Token),
                // A database's id where a page's belongs is a 400.
                400 | 403 | 404 if body.is_none() && from_notion => Err(Error::Missing),
                429 | 529 => Err(Error::Busy("Notion is busy. Try again in a minute.".into())),
                _ => {
                    let why = json.get("message").and_then(Value::as_str);
                    let why = why.map_or(format!("error {status}"), str::to_string);
                    let why = format!("Notion couldn’t do that: {why}");
                    Err(match status {
                        // A timeout, and a page that was being changed.
                        408 | 409 | 500.. => Error::Busy(why),
                        400.. if from_notion => Error::Refused(why),
                        _ => Error::Other(why),
                    })
                }
            };
        }
    }

    pub fn identity(&self, way: &Way) -> Result<Identity, Error> {
        let me = self.call(way, "/v1/users/me", None).map_err(|e| match e {
            // No page was asked for, so none is missing.
            Error::Missing => Error::Other(NOBODY.into()),
            e => e,
        })?;
        let text = |k: &str| {
            me.pointer(&format!("/bot/{k}")).and_then(Value::as_str).unwrap_or("").to_string()
        };
        let (id, name) = (text("workspace_id"), text("workspace_name"));
        let workspace = if id.is_empty() { name.clone() } else { id };
        let mut owner = text("owner/user/id");
        if owner.is_empty()
            && let Some(id) = me.get("id").and_then(Value::as_str)
        {
            owner = format!("bot:{id}");
        }
        Ok(Identity { workspace, name, owner })
    }

    /// Pages and databases by title, or with no `query`, all of them, the latest edited first.
    pub fn search(&self, way: &Way, query: &str, from: Option<&str>) -> Result<Found, Error> {
        let mut body = json!({"page_size": if query.is_empty() { 100 } else { 25 }});
        if query.is_empty() {
            body["sort"] = json!({"timestamp": "last_edited_time", "direction": "descending"});
        } else {
            body["query"] = json!(query);
        }
        if let Some(from) = from {
            body["start_cursor"] = json!(from);
        }
        let found = self.call(way, "/v1/search", Some(body))?;
        let results = found.get("results").and_then(Value::as_array);
        let more = found.get("has_more").and_then(Value::as_bool) == Some(true);
        let next = found.get("next_cursor").and_then(Value::as_str).filter(|_| more);
        Ok(Found {
            entries: results.into_iter().flatten().filter_map(Entry::from_json).collect(),
            next: next.map(str::to_string),
        })
    }

    pub fn page(&self, way: &Way, id: &str) -> Result<Entry, Error> {
        let page = self.call(way, &format!("/v1/pages/{id}"), None)?;
        Entry::from_json(&page).ok_or(Error::Missing)
    }

    /// A page's text, and the ids of the parts Notion left out of it, for [`Api::part`].
    pub fn markdown(
        &self,
        wanted: &dyn Fn() -> bool,
        way: &Way,
        id: &str,
    ) -> Result<(String, Vec<String>), Error> {
        let path = format!("/v1/pages/{id}/markdown?markdown_version=v2");
        let page = self.call_while(wanted, way, &path, None)?;
        let text = page.get("markdown").and_then(Value::as_str).ok_or(Error::Missing)?;
        let listed = page.get("unknown_block_ids").and_then(Value::as_array);
        let mut left_out: Vec<String> = Vec::new();
        for id in listed.into_iter().flatten().filter_map(Value::as_str).take(MAX_LEFT_OUT) {
            if left_out_at(text, id).is_some() && !left_out.iter().any(|other| other == id) {
                left_out.push(id.into());
            }
        }
        Ok((text.into(), left_out))
    }

    /// The text of part `id` of a page. It's missing if the token's owner can't see it: Notion
    /// lists those with the ones a long page has no room for. The page is there to read by now, so
    /// a connection that drops, or an `ntn` that doesn't start, is worth two more tries.
    pub fn part(&self, wanted: &dyn Fn() -> bool, way: &Way, id: &str) -> Result<String, Error> {
        let started = Instant::now();
        let mut pauses = [0, 2].into_iter();
        loop {
            let got = self.markdown(wanted, way, id);
            if matches!(got, Err(Error::Offline | Error::Other(_)))
                && started.elapsed() < SOON
                && let Some(pause) = pauses.next()
            {
                std::thread::sleep(Duration::from_secs(pause));
                if wanted() {
                    continue;
                }
            }
            return got.map(|(text, _)| text);
        }
    }
}

/// What the pictures of one page are asked with. It keeps its connections from one to the next.
pub fn pictures() -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .max_idle_connections_per_host(AT_ONCE)
        .timeout_global(Some(Duration::from_secs(60)))
        .build();
    ureq::Agent::new_with_config(config)
}

/// A picture's bytes, from a link that needs no token. A connection that drops is made again, once.
pub fn picture(agent: &ureq::Agent, url: &str) -> Option<Vec<u8>> {
    let get = || {
        let response = agent.get(url).call()?;
        response.into_body().with_config().limit(MAX_BYTES).read_to_vec()
    };
    let started = Instant::now();
    match get() {
        Err(ureq::Error::StatusCode(_)) => None,
        Err(_) if started.elapsed() < SOON => get().ok(),
        got => got.ok(),
    }
}

/// Puts `part` where `text` has a tag for `block`.
pub fn put_in(text: &mut String, block: &str, part: &str) {
    let mut from = 0;
    while let Some(at) = left_out_at(&text[from..], block) {
        let at = from + at.start..from + at.end;
        // The part may have a tag for itself.
        from = at.start + part.len();
        text.replace_range(at, part);
    }
}

/// Where `text` has the tag that stands for `block`.
fn left_out_at(text: &str, block: &str) -> Option<std::ops::Range<usize>> {
    let id = plain_id(block);
    text.match_indices("<unknown ").find_map(|(from, _)| {
        let to = from + text[from..].find("/>")? + 2;
        plain_id(&text[from..to]).contains(&id).then_some(from..to)
    })
}
