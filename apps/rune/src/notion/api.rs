//! The parts of Notion's REST API that Mdow reads with. It never writes.

use super::library::{Entry, plain_id};
use serde_json::{Value, json};
use std::time::Duration;

const VERSION: &str = "2026-12-01";
/// The most read of one answer, and of one picture.
const MAX_BYTES: u64 = 32 * 1024 * 1024;
/// Tries at one request, when Notion says to slow down or has trouble.
const TRIES: usize = 4;
/// The most parts of a long page asked for one by one.
const MAX_LEFT_OUT: usize = 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The token is wrong, expired or revoked.
    Token,
    /// There's no such page, or the token's owner can't see it.
    Missing,
    Offline,
    Other(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Error::Token => "Notion didn’t accept this token. Check that you copied all of it.",
            Error::Missing => "Notion couldn’t find that page.",
            Error::Offline => "Couldn’t reach Notion. Check your connection.",
            Error::Other(why) => why,
        })
    }
}

pub struct Api {
    base: String,
    agent: ureq::Agent,
}

/// Whose pages a token reads.
#[derive(Debug)]
pub struct Identity {
    pub workspace: String,
    pub name: String,
    /// The member who made the token: it sees what they can. Empty when Notion doesn't say.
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

    fn call(&self, token: &str, path: &str, body: Option<Value>) -> Result<Value, Error> {
        let url = format!("{}{path}", self.base);
        let auth = format!("Bearer {token}");
        let mut tried = 0;
        loop {
            tried += 1;
            let sent = match &body {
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
            let wait = response
                .headers()
                .get("Retry-After")
                .and_then(|v| v.to_str().ok()?.parse::<u64>().ok())
                .unwrap_or(1 << tried);
            let bytes = response
                .into_body()
                .with_config()
                .limit(MAX_BYTES)
                .read_to_vec()
                .map_err(|_| Error::Offline)?;
            if matches!(status, 429 | 500 | 502 | 503 | 504 | 529) && tried < TRIES {
                std::thread::sleep(Duration::from_secs(wait.min(60)));
                continue;
            }
            let json: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
            return match status {
                200 => Ok(json),
                401 => Err(Error::Token),
                // A database's id where a page's belongs is a 400.
                400 | 403 | 404 if body.is_none() => Err(Error::Missing),
                429 | 529 => Err(Error::Other("Notion is busy. Try again in a minute.".into())),
                _ => {
                    let why = json.get("message").and_then(Value::as_str);
                    let why = why.map_or(format!("error {status}"), str::to_string);
                    Err(Error::Other(format!("Notion couldn’t do that: {why}")))
                }
            };
        }
    }

    pub fn identity(&self, token: &str) -> Result<Identity, Error> {
        let me = self.call(token, "/v1/users/me", None)?;
        let text = |k: &str| {
            me.pointer(&format!("/bot/{k}")).and_then(Value::as_str).unwrap_or("").to_string()
        };
        let (id, name) = (text("workspace_id"), text("workspace_name"));
        let workspace = if id.is_empty() { name.clone() } else { id };
        Ok(Identity { workspace, name, owner: text("owner/user/id") })
    }

    /// Pages and databases by title, or with no `query`, all of them, the latest edited first.
    pub fn search(&self, token: &str, query: &str, from: Option<&str>) -> Result<Found, Error> {
        let mut body = json!({"page_size": if query.is_empty() { 100 } else { 25 }});
        if query.is_empty() {
            body["sort"] = json!({"timestamp": "last_edited_time", "direction": "descending"});
        } else {
            body["query"] = json!(query);
        }
        if let Some(from) = from {
            body["start_cursor"] = json!(from);
        }
        let found = self.call(token, "/v1/search", Some(body))?;
        let results = found.get("results").and_then(Value::as_array);
        let more = found.get("has_more").and_then(Value::as_bool) == Some(true);
        let next = found.get("next_cursor").and_then(Value::as_str).filter(|_| more);
        Ok(Found {
            entries: results.into_iter().flatten().filter_map(Entry::from_json).collect(),
            next: next.map(str::to_string),
        })
    }

    pub fn page(&self, token: &str, id: &str) -> Result<Entry, Error> {
        let page = self.call(token, &format!("/v1/pages/{id}"), None)?;
        Entry::from_json(&page).ok_or(Error::Missing)
    }

    /// A page's text. Notion leaves parts out of a very long one, and those are asked for after.
    pub fn markdown(&self, token: &str, id: &str) -> Result<String, Error> {
        let get = |id: &str| {
            let page =
                self.call(token, &format!("/v1/pages/{id}/markdown?markdown_version=v2"), None)?;
            let text = page.get("markdown").and_then(Value::as_str).ok_or(Error::Missing)?;
            Ok((text.to_string(), page))
        };
        let (mut text, page) = get(id)?;
        let left_out = page.get("unknown_block_ids").and_then(Value::as_array);
        // The same list has what the token's owner can't see, so not every one has an answer.
        for block in left_out.into_iter().flatten().filter_map(Value::as_str).take(MAX_LEFT_OUT) {
            if let Some(at) = left_out_at(&text, block)
                && let Ok((part, _)) = get(block)
            {
                text.replace_range(at, &part);
            }
        }
        Ok(text)
    }

    /// A picture's bytes, from a link that needs no token.
    pub fn picture(&self, url: &str) -> Option<Vec<u8>> {
        let config = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(60)));
        let response = ureq::Agent::new_with_config(config.build()).get(url).call().ok()?;
        response.into_body().with_config().limit(MAX_BYTES).read_to_vec().ok()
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
