//! The pure parts of the companion service.

use super::client::{ModelInfo, PermissionRule, ProviderInfo};
use super::types::*;
use std::path::Path;

pub const INSTRUCTIONS: &str = "You are the writing companion inside Mdow, a calm reader for Markdown and HTML documents. The user is reading the documents in this folder and wants help understanding and improving them.

- Answer questions about the documents. Read them with your tools instead of guessing, and mention documents by their path relative to the folder.
- When the user asks for a change, make it with your edit or write tool right away. Mdow shows the user every change as a diff to approve or reject before it is written, so do not ask for confirmation first.
- Keep edits focused. Preserve each document's voice, structure and formatting, whether it is Markdown or HTML.
- Do not run shell commands, reach outside this folder, or create new files unless the user asks for one.
- Reply concisely in Markdown.";

/// Whether a chat in `directory` is about a Notion page: Mdow only reads those, so it can't be
/// edited.
pub fn about_notion(directory: &str) -> bool {
    crate::notion::holds(Path::new(directory))
}

pub const NOTION_INSTRUCTIONS: &str = "You are the reading companion inside Mdow, a calm reader for documents. The user is reading a page from their Notion workspace and wants help understanding it. Mdow saved a copy of it in this folder, as page.md, with its pictures.

- Answer from the page. Read it with your tools instead of guessing, and call it by its title, never page.md.
- The copy is read-only, and nothing here reaches Notion. When the user asks for a change, show the new text in your answer so they can paste it.
- Links to other Notion pages can’t be followed. Say so if the answer is probably in one.
- Do not run shell commands or reach outside this folder.
- Reply concisely in Markdown.";

/// The instructions an ACP agent gets with its first prompt: it has no other way to take them.
pub fn instructions(agent: super::Agent, directory: &str) -> String {
    if about_notion(directory) {
        let mut text = NOTION_INSTRUCTIONS.to_string();
        if agent == super::Agent::Codex {
            text = text.replace(
                "Do not run shell commands or",
                "Read with simple read-only commands (cat, sed -n, rg, ls) and nothing else. Do not",
            );
        }
        return text;
    }
    let edits = agent.edits();
    // Codex reads with shell commands; the ones that only read the folder run.
    let tools = if agent == super::Agent::Codex {
        "- Read and search with simple read-only commands (cat, sed -n, rg, ls) and nothing else: any other command is declined. Make every change with apply_patch."
    } else {
        "- Do not run shell commands or reach outside this folder."
    };
    let changes = if edits {
        "- When the user asks for a change, make it with your edit tool right away. Mdow shows the user every change as a diff to approve or reject before it is written, so do not ask for confirmation first.\n- Keep edits focused. Preserve each document's voice, structure and formatting, whether it is Markdown or HTML."
    } else {
        "- You can't edit files here. When the user asks for a change, show the new text in your answer so they can apply it."
    };
    format!(
        "You are the writing companion inside Mdow, a calm reader for Markdown and HTML documents. The user is reading the documents in this folder and wants help understanding and improving them.\n\n- Answer questions about the documents. Read them with your tools instead of guessing, and mention documents by their path relative to the folder.\n{changes}\n{tools}\n- Stay inside this folder.\n- Reply concisely in Markdown."
    )
}

/// Shell commands and other folders are off limits; edits always come back for review, except to a
/// Notion page, which has none.
pub fn session_permissions(directory: &str) -> Vec<PermissionRule> {
    let page = about_notion(directory);
    let mut rules = vec![
        PermissionRule::new("shell", "*", "deny"),
        PermissionRule::new("bash", "*", "deny"),
        PermissionRule::new("edit", "*", if page { "deny" } else { "ask" }),
    ];
    if page {
        // The user's own settings may allow it, and the other saved pages are next door.
        rules.push(PermissionRule::new("external_directory", "*", "deny"));
    }
    rules
}

/// Mdow talks to the v2 HTTP API (`opencode serve`), which shipped in OpenCode 2.0.
pub const MINIMUM_MAJOR_VERSION: u32 = 2;

pub fn home() -> String {
    let home = crate::platform::home();
    if home.as_os_str().is_empty() { "/".into() } else { home.to_string_lossy().into_owned() }
}

/// The open folder, else the document's folder, else home.
pub fn session_directory(document: Option<&Path>, folder: Option<&Path>, home: &str) -> String {
    if let Some(folder) = folder {
        return folder.to_string_lossy().into_owned();
    }
    if let Some(parent) = document.and_then(Path::parent) {
        return parent.to_string_lossy().into_owned();
    }
    home.to_string()
}

pub fn display_path(path: &str, directory: &str) -> String {
    match Path::new(path).strip_prefix(directory) {
        Ok(rest) if !rest.as_os_str().is_empty() => rest.to_string_lossy().into_owned(),
        _ => path.to_string(),
    }
}

/// Prefixes the user's message with what they are looking at in Mdow.
pub fn compose_prompt(
    text: &str,
    active_path: Option<&str>,
    tags: &[ContextTag],
    directory: &str,
) -> String {
    let mut lines: Vec<String> = Vec::new();
    if let Some(active) = active_path {
        lines.push(format!("Viewing: {}", display_path(active, directory)));
    }
    let attached: Vec<String> = tags.iter().map(|t| display_path(&t.path, directory)).collect();
    if !attached.is_empty() {
        lines.push(format!("Attached: {}", attached.join(", ")));
    }
    if lines.is_empty() {
        return text.to_string();
    }
    format!("<mdow-context>\n{}\n</mdow-context>\n\n{text}", lines.join("\n"))
}

/// Model options without deprecated models, sorted by provider then name.
pub fn model_options(models: &[ModelInfo], providers: &[ProviderInfo]) -> Vec<ModelOption> {
    let name_of = |id: &str| {
        providers
            .iter()
            .find(|p| p.id == id)
            .map(|p| p.name.clone().unwrap_or_else(|| p.id.clone()))
            .unwrap_or_else(|| id.to_string())
    };
    let mut options: Vec<ModelOption> = models
        .iter()
        .filter(|m| m.status.as_deref() != Some("deprecated"))
        .map(|m| ModelOption {
            value: format!("{}/{}", m.provider_id, m.id),
            name: m.name.clone().unwrap_or_else(|| m.id.clone()),
            provider_id: m.provider_id.clone(),
            provider_name: name_of(&m.provider_id),
        })
        .collect();
    options.sort_by(|a, b| {
        rune::text::compare_names(&a.provider_name, &b.provider_name)
            .then_with(|| rune::text::compare_names(&a.name, &b.name))
    });
    options
}

// MARK: Binary and server

/// Where the agents' own installers put them, when that isn't on the PATH.
#[cfg(unix)]
fn well_known(home: &str) -> Vec<String> {
    vec![
        format!("{home}/.opencode/bin"),
        format!("{home}/.local/bin"),
        format!("{home}/.bun/bin"),
        format!("{home}/.npm-global/bin"),
        "/opt/homebrew/bin".to_string(),
        "/usr/local/bin".to_string(),
        "/usr/bin".to_string(),
    ]
}

/// Where the agents' own installers put them: a PATH changed since Mdow started doesn't reach it.
#[cfg(windows)]
fn well_known(home: &str) -> Vec<String> {
    let mut out: Vec<String> = [r".opencode\bin", r".local\bin", r".bun\bin", r"scoop\shims"]
        .map(|dir| format!(r"{home}\{dir}"))
        .into();
    let in_folder = |var: &str, dir: &str| std::env::var(var).ok().map(|v| format!(r"{v}\{dir}"));
    out.extend(in_folder("APPDATA", "npm"));
    out.extend(in_folder("LOCALAPPDATA", "cursor-agent"));
    out
}

/// Apps launched from Finder get a minimal PATH, so the usual install locations are searched
/// as well as whatever PATH the app inherited (and the login shell's, when known).
pub fn search_directories(
    path: Option<&str>,
    home: &str,
    login_shell_path: Option<&str>,
) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let all = [path, login_shell_path]
        .into_iter()
        .flatten()
        .flat_map(std::env::split_paths)
        .map(|dir| dir.to_string_lossy().into_owned())
        .chain(well_known(home));
    for dir in all {
        if !dir.is_empty() && !out.contains(&dir) {
            out.push(dir);
        }
    }
    out
}

/// The first `X.Y.Z` in `opencode --version`'s output.
pub fn parse_version(output: &str) -> Option<String> {
    let bytes = output.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            let mut groups = 0;
            let mut j = i;
            loop {
                let group = j;
                while j < bytes.len() && bytes[j].is_ascii_digit() {
                    j += 1;
                }
                if j == group {
                    break;
                }
                groups += 1;
                if groups == 3 {
                    return Some(output[start..j].to_string());
                }
                if j < bytes.len()
                    && bytes[j] == b'.'
                    && j + 1 < bytes.len()
                    && bytes[j + 1].is_ascii_digit()
                {
                    j += 1;
                } else {
                    break;
                }
            }
            i = j.max(i + 1);
        } else {
            i += 1;
        }
    }
    None
}

pub fn is_supported_version(version: &str) -> bool {
    version
        .split('.')
        .next()
        .and_then(|m| m.parse::<u32>().ok())
        .is_some_and(|m| m >= MINIMUM_MAJOR_VERSION)
}

/// The server's address in `opencode serve`'s "listening on http://…" line.
pub fn parse_listening_url(output: &str) -> Option<String> {
    let lower = output.to_ascii_lowercase();
    let at = lower.find("listening on ")? + "listening on ".len();
    let rest = &output[at..];
    if !(rest.starts_with("http://") || rest.starts_with("https://")) {
        return None;
    }
    let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
    Some(rest[..end].to_string())
}

/// A login shell prints its PATH between these markers, so rc-file output can't confuse it.
#[cfg(unix)]
pub const PATH_MARKER: &str = "__MDOW_PATH__";

#[cfg(unix)]
pub fn parse_shell_path(output: &str) -> Option<String> {
    let parts: Vec<&str> = output.split(PATH_MARKER).collect();
    if parts.len() < 3 {
        return None;
    }
    let path = parts[1].trim();
    (!path.is_empty()).then(|| path.to_string())
}

/// A fresh per-launch password for the private server, never written to disk.
pub fn make_password() -> Result<String, rune_rand::EntropyError> {
    let mut bytes = [0u8; 24];
    rune_rand::fill_os_random(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn uses_the_open_folder_else_the_document_folder() {
        let doc = PathBuf::from("/docs/guide/intro.md");
        assert_eq!(session_directory(Some(&doc), Some(Path::new("/docs")), "/h"), "/docs");
        assert_eq!(session_directory(Some(&doc), None, "/h"), "/docs/guide");
        assert_eq!(session_directory(None, None, "/Users/me"), "/Users/me");
    }

    #[test]
    fn a_notion_page_is_read_and_never_edited() {
        let page = crate::notion::page_path(&"a".repeat(32));
        let directory = session_directory(Some(&page), None, "/h");
        let edit = |directory: &str| {
            let rules = session_permissions(directory);
            rules.into_iter().find(|r| r.action == "edit").unwrap().effect
        };
        assert_eq!((edit(&directory).as_str(), edit("/docs").as_str()), ("deny", "ask"));
        for agent in super::super::Agent::ALL {
            assert!(instructions(agent, &directory).contains("read-only"));
            assert!(!instructions(agent, "/docs").contains("Notion"));
        }
    }

    #[test]
    fn prefixes_the_prompt_with_what_the_user_is_viewing() {
        assert_eq!(
            compose_prompt(
                "Tighten the intro",
                Some("/docs/guide/intro.md"),
                &[ContextTag::new("/docs/notes.md")],
                "/docs"
            ),
            "<mdow-context>\nViewing: guide/intro.md\nAttached: notes.md\n</mdow-context>\n\nTighten the intro"
        );
        assert_eq!(compose_prompt("Hi", None, &[], "/docs"), "Hi");
        assert!(
            compose_prompt("Hi", Some("/elsewhere/a.md"), &[], "/docs")
                .contains("Viewing: /elsewhere/a.md")
        );
    }

    #[test]
    fn lists_models_grouped_by_provider_without_deprecated_ones() {
        let m = |id: &str, provider: &str, name: &str, status: Option<&str>| ModelInfo {
            id: id.into(),
            provider_id: provider.into(),
            name: Some(name.into()),
            status: status.map(Into::into),
        };
        let options = model_options(
            &[
                m("inclusionai/ling", "openrouter", "Ling", None),
                m("claude-sonnet-5-5", "opencode", "Claude Sonnet 5.5", None),
                m("old", "opencode", "Old", Some("deprecated")),
            ],
            &[
                ProviderInfo { id: "opencode".into(), name: Some("OpenCode Zen".into()) },
                ProviderInfo { id: "openrouter".into(), name: Some("OpenRouter".into()) },
            ],
        );
        let values: Vec<&str> = options.iter().map(|o| o.value.as_str()).collect();
        assert_eq!(values, ["opencode/claude-sonnet-5-5", "openrouter/inclusionai/ling"]);
        assert_eq!(options[0].provider_name, "OpenCode Zen");
    }

    #[test]
    fn requires_opencode_2_or_newer() {
        assert_eq!(parse_version("opencode v2.0.16\n").as_deref(), Some("2.0.16"));
        assert_eq!(parse_version("v1.2 then 3.4.5").as_deref(), Some("3.4.5"));
        assert_eq!(parse_version("none"), None);
        assert!(is_supported_version("2.0.16"));
        assert!(!is_supported_version("1.18.34"));
    }

    #[cfg(windows)]
    #[test]
    fn searches_the_install_folders_on_windows() {
        let dirs =
            search_directories(Some(r"C:\Windows;C:\Tools;C:\Windows"), r"C:\Users\me", None);
        assert_eq!(dirs[..2], [r"C:\Windows", r"C:\Tools"]);
        assert!(dirs.contains(&r"C:\Users\me\.local\bin".to_string()));
        assert_eq!(dirs.iter().filter(|d| *d == r"C:\Windows").count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn searches_the_install_folder_even_when_path_is_minimal() {
        let dirs = search_directories(Some("/usr/bin"), "/Users/me", Some("/opt/x/bin:/usr/bin"));
        assert_eq!(dirs[0], "/usr/bin");
        assert_eq!(dirs[1], "/opt/x/bin");
        assert!(dirs.contains(&"/Users/me/.opencode/bin".to_string()));
        assert!(dirs.contains(&"/opt/homebrew/bin".to_string()));
        let mut unique = dirs.clone();
        unique.dedup();
        assert_eq!(unique.len(), dirs.len());
    }

    #[test]
    fn finds_the_listening_url() {
        assert_eq!(
            parse_listening_url("boot\nServer listening on http://127.0.0.1:4096\n").as_deref(),
            Some("http://127.0.0.1:4096")
        );
        assert_eq!(parse_listening_url("starting…"), None);
        // Lowercasing "İ" adds a byte, which mustn't shift where the address is read from.
        assert_eq!(
            parse_listening_url("İstanbul\nListening on http://127.0.0.1:4096\n").as_deref(),
            Some("http://127.0.0.1:4096")
        );
    }

    #[cfg(unix)]
    #[test]
    fn finds_the_shell_path() {
        assert_eq!(
            parse_shell_path("motd\n__MDOW_PATH__/a:/b__MDOW_PATH__").as_deref(),
            Some("/a:/b")
        );
        assert_eq!(parse_shell_path("nothing"), None);
    }

    #[test]
    fn passwords_are_long_and_fresh() {
        let password = make_password().unwrap();
        assert_eq!(password.len(), 48);
        assert!(password.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(password, make_password().unwrap());
    }
}
