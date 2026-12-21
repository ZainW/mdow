//! Syntax highlighting with Rune's lexers (`rune_kit::syntax`).
//!
//! Tokens are classified into six roles rather than coloured directly, so one highlight pass
//! serves both the light and the dark palette.

use rune_kit::syntax::{Highlighter, Paint, Syntax, SyntaxSession};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Tok {
    Plain = 0,
    Comment = 1,
    Keyword = 2,
    String = 3,
    Entity = 4,
    Constant = 5,
}

/// A highlighted byte range of a code block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub start: u32,
    pub end: u32,
    pub tok: Tok,
}

/// A fence's language under its usual name, for the code block's label, as in the desktop's
/// `normalizeLanguage`.
fn alias(lang: &str) -> &str {
    match lang {
        "shell" | "console" | "shellscript" | "sh-session" | "zsh" | "fish" => "bash",
        "js" | "mjs" | "cjs" | "node" => "javascript",
        "ts" | "mts" | "cts" => "typescript",
        "jsx" => "javascript",
        "tsx" => "tsx",
        "py" | "python3" => "python",
        "rb" => "ruby",
        "rs" => "rust",
        "golang" => "go",
        "yml" => "yaml",
        "jsonc" | "json5" => "json",
        "c++" | "cxx" | "hpp" => "cpp",
        "cs" | "csharp" => "c#",
        "kt" => "kotlin",
        "objc" | "objective-c" => "objective-c",
        "ps" | "ps1" | "pwsh" => "powershell",
        "dockerfile" | "docker" => "dockerfile",
        "md" | "mdx" => "markdown",
        "htm" | "xhtml" | "vue" | "svelte" => "html",
        "tf" | "hcl" => "terraform",
        "conf" | "ini" | "cfg" => "ini",
        other => other,
    }
}

/// Fence names Rune's lexers don't know, read by the lexer that reads them best.
fn stand_in(lang: &str) -> &str {
    match lang {
        "sh-session" => "bash",
        "node" => "javascript",
        "python3" => "python",
        "xhtml" => "html",
        other => other,
    }
}

/// Whether Rune has a lexer for `lang`. It reads any other name with a general one, which finds
/// keywords in the prose of a `prompt` or a `tree`.
fn known(lang: &str) -> bool {
    !matches!(SyntaxSession::new(Some(lang), "").lang_name(), "auto" | "plain")
}

/// The language label for a fence's info string: its first word.
pub fn fence_language(info: &str) -> String {
    info.split(|c: char| c.is_whitespace() || c == '{' || c == ',')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase()
}

/// A code block's highlighted ranges. Rune caches its lexers' output per language and code, so
/// rows rebuilt on every commit don't lex again; it colours the first 128 KiB of the code.
pub fn highlight(lang: &str, code: &str) -> Vec<Span> {
    let lang = lang.trim().to_ascii_lowercase();
    let lang = stand_in(&lang);
    let mut spans: Vec<Span> = Vec::new();
    if !known(lang) {
        return spans;
    }
    for (range, paint) in Highlighter::builtin().highlight(Some(lang), code).iter() {
        let Paint::Kind(kind) = paint else { continue };
        let tok = role(*kind);
        if tok == Tok::Plain {
            continue;
        }
        let (start, end) = (range.start as u32, range.end as u32);
        match spans.last_mut() {
            Some(last) if last.tok == tok && last.end == start => last.end = end,
            _ => spans.push(Span { start, end, tok }),
        }
    }
    spans
}

/// The role a kind of token is drawn in.
fn role(kind: Syntax) -> Tok {
    match kind {
        Syntax::Comment => Tok::Comment,
        Syntax::Keyword | Syntax::Operator | Syntax::Deleted => Tok::Keyword,
        Syntax::String | Syntax::Regex | Syntax::Inserted => Tok::String,
        Syntax::Type | Syntax::Function | Syntax::Heading => Tok::Entity,
        Syntax::Number | Syntax::Property | Syntax::Attribute | Syntax::Link => Tok::Constant,
        _ => Tok::Plain,
    }
}

/// The language's name for a code block's label.
pub fn display_name(lang: &str) -> Option<String> {
    let lang = lang.trim();
    if lang.is_empty() {
        return None;
    }
    let pretty = match alias(&lang.to_ascii_lowercase()) {
        "bash" => "Shell",
        "javascript" => "JavaScript",
        "typescript" => "TypeScript",
        "tsx" => "TSX",
        "python" => "Python",
        "ruby" => "Ruby",
        "rust" => "Rust",
        "go" => "Go",
        "yaml" => "YAML",
        "json" => "JSON",
        "cpp" => "C++",
        "c#" => "C#",
        "c" => "C",
        "kotlin" => "Kotlin",
        "swift" => "Swift",
        "java" => "Java",
        "html" => "HTML",
        "css" => "CSS",
        "scss" => "SCSS",
        "sql" => "SQL",
        "markdown" => "Markdown",
        "toml" => "TOML",
        "dockerfile" => "Dockerfile",
        "powershell" => "PowerShell",
        "objective-c" => "Objective-C",
        "php" => "PHP",
        "lua" => "Lua",
        "diff" => "Diff",
        "xml" => "XML",
        "graphql" => "GraphQL",
        "latex" => "LaTeX",
        "terraform" => "Terraform",
        "ini" => "INI",
        "makefile" | "make" => "Makefile",
        "zig" => "Zig",
        "elixir" => "Elixir",
        "haskell" => "Haskell",
        "scala" => "Scala",
        "dart" => "Dart",
        "r" => "R",
        "nix" => "Nix",
        other => return Some(other.to_string()),
    };
    Some(pretty.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tok_at(lang: &str, code: &str, needle: &str) -> Option<Tok> {
        let at = code.find(needle).unwrap() as u32;
        highlight(lang, code).iter().find(|s| s.start <= at && at < s.end).map(|s| s.tok)
    }

    #[test]
    fn classifies_rust_tokens() {
        let code = "// hi\nfn main() { let x = \"s\"; 42 }\n";
        assert_eq!(tok_at("rust", code, "// hi"), Some(Tok::Comment));
        assert_eq!(tok_at("rust", code, "fn"), Some(Tok::Keyword));
        assert_eq!(tok_at("rust", code, "\"s\""), Some(Tok::String));
        assert_eq!(tok_at("rust", code, "main"), Some(Tok::Entity));
        assert_eq!(tok_at("rust", code, "42"), Some(Tok::Constant));
    }

    #[test]
    fn knows_common_aliases() {
        for lang in [
            "ts",
            "tsx",
            "js",
            "sh",
            "shell",
            "py",
            "yml",
            "go",
            "c++",
            "cs",
            "dockerfile",
            "console",
            "sh-session",
            "fish",
            "node",
            "python3",
            "xhtml",
        ] {
            assert!(known(stand_in(lang)), "{lang}");
        }
        assert_eq!(tok_at("RS", "let x = \"s\";", "\"s\""), Some(Tok::String));
        assert!(highlight("text", "let x = \"s\";").is_empty());
        assert!(highlight("prompt", "Wait for it, if you like").is_empty());
    }

    #[test]
    fn colours_diffs() {
        let code = "-old\n+new\n";
        assert_eq!(tok_at("diff", code, "old"), Some(Tok::Keyword));
        assert_eq!(tok_at("diff", code, "new"), Some(Tok::String));
    }

    #[test]
    fn fence_language_takes_the_first_word() {
        assert_eq!(fence_language("TypeScript title=\"a.ts\""), "typescript");
        assert_eq!(fence_language("js{1,3}"), "js");
        assert_eq!(fence_language(""), "");
    }
}
