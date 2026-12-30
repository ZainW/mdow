//! Notion's own CLI, `ntn`: where it's installed, Mdow asks Notion through it, with its login.
//! The login stays with `ntn`, and Mdow never sees it.

use super::api::{Error, MAX_BYTES, Reply, VERSION, too_long};
use crate::companion::process;
use serde_json::Value;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// How long one request may take.
const PATIENCE: Duration = Duration::from_secs(60);
/// How long someone has to approve a login. Notion gives up on one sooner.
const APPROVAL: Duration = Duration::from_secs(15 * 60);
/// What `ntn` exits with when it isn't logged in, or Notion turned its login down.
const NO_LOGIN: i32 = 4;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ntn {
    /// The program, and what comes before its arguments.
    pub program: Vec<String>,
    /// The workspace asked about; without one, the one `ntn` is set to.
    pub workspace: Option<String>,
    /// For tests, what else its environment has.
    pub env: Vec<(String, String)>,
}

/// A login waiting for its approval in the browser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Login {
    pub url: String,
    /// What the browser shows too, so that no other login is approved by mistake.
    pub code: String,
}

/// Where `ntn` is, if it's installed. Blocks; call it off the UI thread.
pub fn find() -> Option<Vec<String>> {
    crate::companion::find_program("ntn").map(|path| vec![path])
}

impl Ntn {
    pub fn new(program: Vec<String>, workspace: Option<String>) -> Ntn {
        Ntn { program, workspace, env: Vec::new() }
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = process::command(&self.program[0]);
        command
            .args(&self.program[1..])
            .args(args)
            // A `workers.json` where Mdow was started would choose the workspace.
            .current_dir(crate::platform::home())
            .env("PATH", process::environment_path())
            .env("NO_COLOR", "1")
            // The login is what was connected, not a token one terminal happens to have.
            .env_remove("NOTION_API_TOKEN")
            .env_remove("NOTION_WORKSPACE_ID")
            .stderr(Stdio::piped());
        if let Some(workspace) = &self.workspace {
            command.env("NOTION_WORKSPACE_ID", workspace);
        }
        command.envs(self.env.iter().map(|(k, v)| (k, v)));
        command
    }

    fn run(
        &self,
        args: &[&str],
        input: Option<Vec<u8>>,
        wanted: impl Fn() -> bool,
    ) -> Result<process::Output, Error> {
        process::output(&mut self.command(args), input, MAX_BYTES, wanted)
            .map_err(|e| Error::Other(format!("Couldn’t run ntn: {e}")))?
            .ok_or(Error::Offline)
    }

    /// What Notion answers to one request.
    pub fn send(&self, path: &str, body: Option<&Value>) -> Result<Reply, Error> {
        let until = Instant::now() + PATIENCE;
        let args = ["api", path, "--notion-version", VERSION];
        // By stdin: a command line is there for every other program to read.
        let input = body.map(|b| b.to_string().into_bytes());
        let done = self.run(&args, input, || Instant::now() < until)?;
        // No more than this is read, and `ntn` fails when nobody reads the rest.
        if done.stdout.len() as u64 >= MAX_BYTES {
            return Err(too_long());
        }
        if done.success {
            let json = serde_json::from_slice(&done.stdout)
                .map_err(|_| Error::Other("Mdow couldn’t read what ntn answered.".into()))?;
            return Ok(Reply { status: 200, wait: None, json });
        }
        refusal(done.code, &String::from_utf8_lossy(&done.stderr))
    }

    /// Begins a login.
    pub fn login(&self, wanted: impl Fn() -> bool) -> Result<Login, Error> {
        let until = Instant::now() + PATIENCE;
        let args = ["login", "--no-browser"];
        let done = self.run(&args, None, || Instant::now() < until && wanted())?;
        let said = String::from_utf8_lossy(&done.stdout);
        if !done.success {
            return Err(Error::Other(complaint(&String::from_utf8_lossy(&done.stderr))));
        }
        parse_login(&said).ok_or_else(|| {
            Error::Other(
                "Couldn’t start the login. Run ntn login in a terminal, then connect.".into(),
            )
        })
    }

    /// Waits for the login to be approved.
    pub fn approved(&self, wanted: impl Fn() -> bool) -> Result<(), Error> {
        let until = Instant::now() + APPROVAL;
        let done = self.run(&["login", "poll"], None, || Instant::now() < until && wanted())?;
        if done.success {
            return Ok(());
        }
        Err(Error::Other(complaint(&String::from_utf8_lossy(&done.stderr))))
    }
}

/// What `ntn` said went wrong, without its `error:` and its hints.
fn complaint(said: &str) -> String {
    let line = said.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("It gave no reason.");
    format!("ntn: {}", line.strip_prefix("error:").unwrap_or(line).trim())
}

/// What a request that failed got from Notion, from what `ntn` says of it:
/// `error: Public API request failed (404 Not Found object_not_found): Could not find page`.
fn refusal(code: Option<i32>, said: &str) -> Result<Reply, Error> {
    if code == Some(NO_LOGIN) {
        return Err(Error::Token);
    }
    if let Some((_, rest)) = said.split_once("request failed (")
        && let Some(status) = rest.get(..3).and_then(|s| s.parse().ok())
    {
        let why = rest.split_once("): ").map_or("", |(_, why)| why.lines().next().unwrap_or(""));
        return Ok(Reply { status, wait: None, json: serde_json::json!({"message": why}) });
    }
    if said.contains("Failed to execute") {
        return Err(Error::Offline);
    }
    Err(Error::Other(complaint(said)))
}

/// The address and the code `ntn login --no-browser` prints.
fn parse_login(said: &str) -> Option<Login> {
    let url = said.split_whitespace().find(|w| w.starts_with("https://"))?;
    // It's opened as it is, so it can only be Notion's.
    let host = url.strip_prefix("https://")?.split(['/', '?', '#']).next()?;
    let notion = ["notion.com", "notion.so"];
    if !notion.iter().any(|n| host == *n || host.ends_with(&format!(".{n}"))) {
        return None;
    }
    let code = url.split(['?', '&']).find_map(|kv| kv.strip_prefix("verificationCode="))?;
    Some(Login { url: url.into(), code: code.into() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failures_are_read_from_what_it_says() {
        let status = |said: &str| refusal(Some(5), said).map(|r| r.status);
        assert_eq!(
            status("error: Public API request failed (404 Not Found object_not_found): Gone\n"),
            Ok(404)
        );
        let busy = "error: Public API request failed (529 <unknown status code> x): msg";
        assert_eq!(status(busy), Ok(529));
        let bad = "error: Public API request failed (400 Bad Request validation_error): No (x): y";
        assert_eq!(refusal(Some(5), bad).unwrap().json["message"], "No (x): y");
        assert_eq!(status("error: Failed to execute public API request\n"), Err(Error::Offline));
        assert_eq!(
            refusal(Some(4), "error: No workspace selected.\n").map(|r| r.status),
            Err(Error::Token)
        );
        assert_eq!(
            status("error: unexpected argument '--x'\n\n  tip: y\n"),
            Err(Error::Other("ntn: unexpected argument '--x'".into()))
        );
    }

    #[test]
    fn a_login_opens_only_notion() {
        let said = |url: &str| {
            format!(
                "Open this URL in your browser to log in:\n\n  {url}\n\nConfirm that\n\n  PE7-XCD\n"
            )
        };
        let url = "https://app.notion.com/workers/cli-login?verificationCode=PE7-XCD";
        let login = Login { url: url.into(), code: "PE7-XCD".into() };
        assert_eq!(parse_login(&said(url)), Some(login));
        for url in [
            "https://notion.com.evil.dev/x?verificationCode=A",
            "https://evil.dev/notion.com?verificationCode=A",
            "https://app.notion.com/login",
            "file:///x?verificationCode=A",
        ] {
            assert_eq!(parse_login(&said(url)), None, "{url}");
        }
    }
}
