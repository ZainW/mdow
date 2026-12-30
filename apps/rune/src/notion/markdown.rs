//! Notion-flavored Markdown (the API's `markdown_version=v2`) as the Markdown Mdow reads. Notion
//! writes callouts, toggles, columns, mentions and the like as XML tags; each becomes its nearest
//! plain form, so the saved page is an ordinary document for the reader and the companion alike.

use super::library::plain_id;
use crate::doc::decode_entities;

pub struct Context<'a> {
    /// The page's address, for what only Notion can show.
    pub page_url: &'a str,
    /// The title of a page by id, for mentions that carry none.
    pub title_of: &'a dyn Fn(&str) -> Option<String>,
    /// The parts Notion left out of the text that it may still give, by id.
    pub awaited: &'a [String],
}

/// What the text says of a part that's awaited. It has to stay true if the part never comes, or
/// Mdow is quit before it does.
pub const AWAITED: &str = "*This part hasn’t arrived yet.*";

/// How many parts a saved page's `text` says are awaited. A page may have the sentence of its own,
/// but hardly with the link Mdow writes after it.
pub fn awaited_in(text: &str) -> usize {
    text.matches(&format!("{AWAITED} [See ")).count()
}

#[derive(Debug, Default, PartialEq)]
pub struct Converted {
    pub text: String,
    /// Pictures whose links expire: each one's address, and the file name the text knows it by.
    pub images: Vec<(String, String)>,
    /// How many times the text says that a part is awaited, not counting what the page itself says.
    pub awaited: usize,
}

pub fn convert(source: &str, cx: &Context) -> Converted {
    let mut c = Converter { cx, images: Vec::new(), spans: Vec::new(), awaited: 0 };
    let text = c.blocks(&source.replace("\r\n", "\n"));
    // A folded title is HTML, where the saved page's aren't found either.
    let awaited = c.awaited.min(awaited_in(&text));
    Converted { text: text.trim_matches('\n').to_string() + "\n", images: c.images, awaited }
}

/// `text` with the characters Markdown reads as formatting escaped.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '$' | '~' | '|') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// A link's Markdown, `label` being Markdown already.
fn link(label: &str, url: &str) -> String {
    format!("[{label}]({})", destination(url))
}

fn destination(url: &str) -> String {
    if url.contains([' ', '(', ')', '<', '>']) {
        format!("<{}>", url.replace('<', "%3C").replace('>', "%3E"))
    } else {
        url.to_string()
    }
}

#[derive(Debug)]
struct Tag {
    name: String,
    attrs: Vec<(String, String)>,
    closing: bool,
    empty: bool,
    /// Its length in the source.
    len: usize,
}

impl Tag {
    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }
}

/// The tag `s` starts with.
fn tag_at(s: &str) -> Option<Tag> {
    let b = s.as_bytes();
    if b.first() != Some(&b'<') {
        return None;
    }
    let closing = b.get(1) == Some(&b'/');
    let mut i = 1 + closing as usize;
    let start = i;
    while b.get(i).is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_')) {
        i += 1;
    }
    if i == start || !b[start].is_ascii_alphabetic() {
        return None;
    }
    let name = s[start..i].to_ascii_lowercase();
    let mut attrs = Vec::new();
    let mut empty = false;
    loop {
        while b.get(i).is_some_and(u8::is_ascii_whitespace) {
            i += 1;
        }
        match b.get(i)? {
            b'>' => return Some(Tag { name, attrs, closing, empty, len: i + 1 }),
            b'/' => {
                empty = true;
                i += 1;
            }
            c if c.is_ascii_alphabetic() => {
                let start = i;
                while b.get(i).is_some_and(|c| !c.is_ascii_whitespace() && !b"=/>".contains(c)) {
                    i += 1;
                }
                let key = s[start..i].to_ascii_lowercase();
                let mut value = String::new();
                if b.get(i) == Some(&b'=') {
                    i += 1;
                    let quote = *b.get(i)?;
                    if quote != b'"' && quote != b'\'' {
                        return None;
                    }
                    let end = i + 1 + s[i + 1..].find(quote as char)?;
                    value = decode_entities(&s[i + 1..end]);
                    i = end + 1;
                }
                attrs.push((key, value));
            }
            _ => return None,
        }
    }
}

/// How many of `c` `s` starts with.
fn run(s: &str, c: char) -> usize {
    s.len() - s.trim_start_matches(c).len()
}

/// The code span `s` starts with, backticks included.
fn code_span(s: &str) -> Option<&str> {
    let n = run(s, '`');
    let mut at = n;
    while let Some(found) = s[at..].find('`') {
        at += found;
        let m = run(&s[at..], '`');
        at += m;
        if m == n {
            return Some(&s[..at]);
        }
    }
    None
}

/// The formula `$…$` that `s` starts with: a price isn't one.
fn math_span(s: &str) -> Option<&str> {
    let rest = s.strip_prefix('$')?;
    if rest.starts_with(|c: char| c.is_whitespace() || c == '$') {
        return None;
    }
    let end = rest.find('$')?;
    let closes = !rest[..end].ends_with(char::is_whitespace)
        && !rest[end + 1..].starts_with(|c: char| c.is_ascii_digit());
    closes.then(|| &s[..end + 2])
}

/// The fence `line` opens: its character and length.
fn fence(line: &str) -> Option<(char, usize)> {
    let t = line.trim_start();
    ['`', '~'].into_iter().map(|c| (c, run(t, c))).find(|(_, n)| *n >= 3)
}

fn closes_fence(line: &str, (c, n): (char, usize)) -> bool {
    let t = line.trim();
    run(t, c) >= n && t.trim_start_matches(c).is_empty()
}

/// Where the element `name` whose opening tag comes just before `s` ends: the length of what's
/// inside it, and of that with its closing tag. Tags in code don't count.
fn close_of(s: &str, name: &str) -> Option<(usize, usize)> {
    let mut depth = 1;
    let mut fenced: Option<(char, usize)> = None;
    let mut at = 0;
    for line in s.split_inclusive('\n') {
        let end = at + line.len();
        if let Some(open) = fenced {
            if closes_fence(line, open) {
                fenced = None;
            }
            at = end;
            continue;
        }
        // The text after an opening tag isn't the start of a line.
        if at > 0
            && let Some(open) = fence(line)
        {
            fenced = Some(open);
            at = end;
            continue;
        }
        let mut i = at;
        while i < end {
            let rest = &s[i..end];
            let c = rest.chars().next()?;
            i += match c {
                '\\' => 1 + rest[1..].chars().next().map_or(0, char::len_utf8),
                '`' => code_span(rest).map_or(run(rest, '`'), str::len),
                '<' => match tag_at(&s[i..]) {
                    Some(tag) => {
                        if tag.name == name && !tag.empty {
                            depth = if tag.closing { depth - 1 } else { depth + 1 };
                            if depth == 0 {
                                return Some((i, i + tag.len));
                            }
                        }
                        tag.len
                    }
                    None => 1,
                },
                c => c.len_utf8(),
            };
        }
        at = end;
    }
    None
}

/// The element `s` starts with: its tag, what's inside, and its whole length.
fn element(s: &str) -> Option<(Tag, &str, usize)> {
    let tag = tag_at(s).filter(|t| !t.closing)?;
    if tag.empty {
        let len = tag.len;
        return Some((tag, "", len));
    }
    let (inner, whole) = close_of(&s[tag.len..], &tag.name)?;
    let (from, len) = (tag.len, tag.len + whole);
    Some((tag, &s[from..from + inner], len))
}

/// `text` with up to `indent` spaces or tabs off the front of each line.
fn dedent(text: &str, indent: usize) -> String {
    let cut = |line: &str| {
        let blank = line.len() - line.trim_start_matches([' ', '\t']).len();
        line[blank.min(indent)..].to_string()
    };
    text.split('\n').map(cut).collect::<Vec<_>>().join("\n")
}

/// `text` with `first` before its first line and `rest` before the others that aren't blank.
fn prefixed(text: &str, first: &str, rest: &str) -> String {
    let mut out = String::new();
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        let prefix = if i == 0 { first } else { rest };
        out.push_str(if line.is_empty() { prefix.trim_end() } else { prefix });
        out.push_str(line);
    }
    out
}

fn quoted(text: &str) -> String {
    prefixed(text, "> ", "> ")
}

/// A container's title, which comes right after its opening tag, and the children after the blank
/// line under it.
fn titled(inner: &str) -> (&str, &str) {
    let inner = inner.strip_prefix('\n').unwrap_or(inner);
    let (title, body) = inner.split_once("\n\n").unwrap_or((inner, ""));
    // `<p />` stands for a title that's empty.
    let title = title.trim();
    (if title == "<p />" { "" } else { title }, body.trim_matches('\n'))
}

/// Whether the picture at `url` needs keeping: Notion signs links to its own files, and they stop
/// working after an hour.
fn expires(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let ours = ["notion.so", "notion.com", "notionusercontent.com", "notion-static.com"];
    let query = path.split_once('?').map_or("", |(_, q)| q).to_ascii_lowercase();
    ours.iter().any(|h| host == *h || host.ends_with(&format!(".{h}")))
        || ["x-amz-signature=", "x-amz-credential=", "signature="].iter().any(|k| query.contains(k))
}

/// The name a picture is kept under: the same each time its link is signed anew.
fn kept_name(url: &str) -> String {
    let plain = url.split(['?', '#']).next().unwrap_or(url);
    let hash = plain
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3));
    let ext = plain.rsplit(['/', '.']).next().unwrap_or("").to_ascii_lowercase();
    let known = ["png", "jpg", "jpeg", "gif", "webp", "svg", "bmp", "avif", "ico"];
    let ext = if known.contains(&ext.as_str()) { ext } else { "img".into() };
    format!("image-{hash:016x}.{ext}")
}

const MONTHS: [&str; 12] =
    ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// `2027-01-15` as "Jan 15, 2027".
fn day(date: &str) -> Option<String> {
    let mut parts = date.splitn(3, '-');
    let (year, month, day) = (parts.next()?, parts.next()?, parts.next()?);
    let month = MONTHS.get(month.parse::<usize>().ok()?.checked_sub(1)?)?;
    Some(format!("{month} {}, {year}", day.parse::<u8>().ok()?))
}

fn date(tag: &Tag) -> String {
    let at = |day_key: &str, time_key: &str| {
        let date = tag.attr(day_key)?;
        let shown = day(date).unwrap_or_else(|| date.to_string());
        Some(match tag.attr(time_key) {
            Some(time) => format!("{shown}, {time}"),
            None => shown,
        })
    };
    let start = at("start", "start-time").unwrap_or_default();
    match at("end", "end-time") {
        Some(end) => format!("{start} – {end}"),
        None => start,
    }
}

/// What a tag that Notion writes on lines of its own is.
fn is_block(name: &str) -> bool {
    matches!(
        name,
        "callout"
            | "quote"
            | "toggle"
            | "p"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "ul"
            | "ol"
            | "li"
            | "todo"
            | "equation"
            | "columns"
            | "column"
            | "synced-block"
            | "synced-block-reference"
            | "tabs"
            | "tab"
            | "mail"
            | "table"
            | "image"
            | "pdf"
            | "file"
            | "video"
            | "audio"
            | "bookmark"
            | "embed"
            | "page"
            | "folder"
            | "database"
            | "external_object_instance"
            | "meeting-notes"
            | "table-of-contents"
            | "custom-block"
            | "unknown"
    )
}

struct Converter<'a> {
    cx: &'a Context<'a>,
    images: Vec<(String, String)>,
    /// What closes each `<span>` that's open.
    spans: Vec<&'static str>,
    awaited: usize,
}

impl Converter<'_> {
    fn blocks(&mut self, src: &str) -> String {
        let mut out = String::new();
        let mut at = 0;
        while at < src.len() {
            let rest = &src[at..];
            let line = rest.split('\n').next().unwrap_or("");
            let next = (at + line.len() + 1).min(src.len());
            let start = line.trim_start_matches([' ', '\t']);
            let indent = line.len() - start.len();
            let verbatim = match fence(line) {
                Some(open) => {
                    Some(Box::new(move |l: &str| closes_fence(l, open)) as Box<dyn Fn(&str) -> bool>)
                }
                None if line.trim() == "$$" => {
                    Some(Box::new(|l: &str| l.trim() == "$$") as Box<dyn Fn(&str) -> bool>)
                }
                None => None,
            };
            if let Some(ends) = verbatim {
                let mut end = next;
                for l in src[next..].split_inclusive('\n') {
                    end += l.len();
                    if ends(l.trim_end_matches('\n')) {
                        break;
                    }
                }
                out.push_str(&src[at..end]);
                at = end;
                continue;
            }
            if let Some(tag) = tag_at(start).filter(|t| is_block(&t.name)) {
                let from = at + indent;
                // A tag with no partner is passed over, and what follows it kept.
                let mut used = tag.len;
                if let Some((tag, inner, len)) = element(&src[from..]) {
                    let block = self.block(&tag, &dedent(inner, indent));
                    let block = block.trim_matches('\n');
                    if !block.is_empty() {
                        if !out.is_empty() && !out.ends_with("\n\n") {
                            out.push_str(if out.ends_with('\n') { "\n" } else { "\n\n" });
                        }
                        let pad = &line[..indent];
                        let lines = block.split('\n').map(|l| {
                            if l.is_empty() { String::new() } else { format!("{pad}{l}") }
                        });
                        out.push_str(&lines.collect::<Vec<_>>().join("\n"));
                        out.push_str("\n\n");
                    }
                    used = len;
                }
                at = from + used;
                if src[at..].starts_with('\n') {
                    at += 1;
                }
                continue;
            }
            if line.trim().is_empty() {
                // Blocks bring their own blank lines.
                if !out.is_empty() && !out.ends_with("\n\n") {
                    out.push('\n');
                }
                self.spans.clear();
            } else {
                let text = self.inline(line);
                out.push_str(&text);
                out.push('\n');
            }
            at = next;
        }
        out
    }

    fn block(&mut self, tag: &Tag, inner: &str) -> String {
        match tag.name.as_str() {
            "callout" => {
                let body = self.blocks(inner);
                let kind = match tag.attr("color").unwrap_or("").trim_end_matches("_bg") {
                    "green" => "TIP",
                    "purple" | "pink" => "IMPORTANT",
                    "yellow" | "orange" | "brown" => "WARNING",
                    "red" => "CAUTION",
                    _ => "NOTE",
                };
                // Anything but an emoji names a picture of Notion's.
                let icon = tag
                    .attr("icon")
                    .filter(|i| !i.is_empty() && !i.contains(|c: char| c.is_ascii()));
                format!("> [!{kind}] {}\n{}", icon.unwrap_or("•"), quoted(body.trim_matches('\n')))
            }
            "quote" => quoted(self.blocks(inner).trim_matches('\n')),
            "toggle" => {
                let (title, body) = titled(inner);
                let title = self.inline(title);
                let body = self.blocks(body);
                match tag.attr("heading") {
                    // A section, open: it belongs in the outline, which folded text can't.
                    Some(h) => format!("{} {title}\n\n{body}", hashes(h)),
                    None => format!(
                        "<details>\n<summary>{}</summary>\n\n{}\n\n</details>",
                        inline_html(&title),
                        body.trim_matches('\n')
                    ),
                }
            }
            "h1" | "h2" | "h3" | "h4" => {
                let (title, body) = titled(inner);
                format!("{} {}\n\n{}", hashes(&tag.name), self.inline(title), self.blocks(body))
            }
            "ul" | "ol" => self.list(tag, inner),
            "li" => self.item("- ", inner),
            "todo" => {
                let done = tag.attr("checked") == Some("true");
                self.item(if done { "- [x] " } else { "- [ ] " }, inner)
            }
            "equation" => format!("$$\n{}\n$$", inner.trim()),
            "tab" => {
                let (title, body) = titled(inner);
                let title = self.inline(title);
                let body = self.blocks(body);
                if title.is_empty() { body } else { format!("<b>{title}</b>\n\n{body}") }
            }
            "table" => self.table(tag, inner),
            "image" => {
                let caption = self.inline(inner.trim());
                self.image(&caption, tag.attr("source").unwrap_or(""))
            }
            "pdf" | "file" | "video" | "audio" | "bookmark" | "embed" => {
                self.attachment(tag, inner)
            }
            "page" | "folder" => {
                let url = tag.attr("url").unwrap_or(self.cx.page_url);
                let title = self.inline(inner.trim());
                link(if title.is_empty() { "Untitled" } else { &title }, url)
            }
            "database" => {
                let title = self.inline(inner.trim());
                let url = tag.attr("url").unwrap_or(self.cx.page_url);
                // The view in a database's address is what tells it from a page's.
                let view = url.contains("?v=") || url.contains("&v=");
                let sep = if url.contains('?') { '&' } else { '?' };
                let url = if view { url.to_string() } else { format!("{url}{sep}v=") };
                let title = if title.is_empty() { "Untitled database".into() } else { title };
                link(&format!("{title} (database in Notion)"), &url)
            }
            "external_object_instance" => self.inline(inner.trim()),
            "meeting-notes" => self.meeting(inner),
            "table-of-contents" => String::new(),
            "custom-block" => {
                link("Custom block in Notion", tag.attr("url").unwrap_or(self.cx.page_url))
            }
            "unknown" => {
                let what = tag.attr("alt").unwrap_or("").replace(['_', '-'], " ");
                if matches!(what.as_str(), "breadcrumb" | "template") {
                    return String::new();
                }
                let what = if what.is_empty() { "part of this page".into() } else { what };
                let url = tag.attr("url").unwrap_or(self.cx.page_url);
                let see = link(&format!("See {} in Notion", escape(&what)), url);
                let of = |id: &String| {
                    tag.attrs.iter().any(|(_, value)| plain_id(value).contains(&plain_id(id)))
                };
                if !self.cx.awaited.iter().any(of) {
                    return see;
                }
                self.awaited += 1;
                format!("{AWAITED} {see}")
            }
            _ => self.blocks(inner),
        }
    }

    /// A list item: its text after `marker`, and its children under it.
    fn item(&mut self, marker: &str, inner: &str) -> String {
        let body = self.blocks(inner);
        let indent = if marker.starts_with('-') { "  " } else { "   " };
        prefixed(body.trim_matches('\n'), marker, indent)
    }

    fn list(&mut self, tag: &Tag, inner: &str) -> String {
        let mut items = Vec::new();
        let mut at = 0;
        while let Some(found) = inner[at..].find('<') {
            at += found;
            let Some((item, body, len)) = element(&inner[at..]) else {
                at += 1;
                continue;
            };
            let body = dedent(body, 0);
            items.push(match (item.name.as_str(), tag.name.as_str()) {
                ("li", "ol") => self.item(&format!("{}. ", items.len() + 1), &body),
                _ => {
                    let item = Tag { closing: false, empty: false, len: 0, ..item };
                    self.block(&item, &body)
                }
            });
            at += len;
        }
        items.join("\n")
    }

    fn table(&mut self, tag: &Tag, inner: &str) -> String {
        let mut rows: Vec<Vec<String>> = Vec::new();
        let mut at = 0;
        while let Some(found) = inner[at..].find("<tr") {
            at += found;
            let Some((_, row, len)) = element(&inner[at..]) else { break };
            let mut cells = Vec::new();
            let mut c = 0;
            while let Some(found) = row[c..].find("<t") {
                c += found;
                let Some((_, cell, len)) = element(&row[c..]) else { break };
                let text = cell.trim().split('\n').map(str::trim).collect::<Vec<_>>().join(" ");
                cells.push(pipes(&self.inline(&text)));
                c += len;
            }
            rows.push(cells);
            at += len;
        }
        let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
        if columns == 0 {
            return String::new();
        }
        if tag.attr("header-row") != Some("true") {
            rows.insert(0, Vec::new());
        }
        let bold_first = tag.attr("header-column") == Some("true");
        let mut out = String::new();
        for (i, mut row) in rows.into_iter().enumerate() {
            row.resize(columns, String::new());
            if bold_first && i > 0 && !row[0].is_empty() {
                row[0] = format!("<b>{}</b>", row[0]);
            }
            out.push_str(&format!("| {} |\n", row.join(" | ")));
            if i == 0 {
                out.push_str(&format!("|{}\n", " --- |".repeat(columns)));
            }
        }
        out
    }

    /// A file, a video, a bookmark: a link, to the page in Notion when the file's own expires.
    fn attachment(&mut self, tag: &Tag, inner: &str) -> String {
        let source = tag.attr("source").unwrap_or("");
        let caption = self.inline(inner.trim());
        let name = crate::doc::file_name(source);
        let label = match (caption.is_empty(), tag.name.as_str()) {
            (false, _) => caption,
            (true, "bookmark" | "embed") => escape(short_url(source)),
            (true, _) if !name.is_empty() => escape(&name),
            (true, kind) => format!("Attached {kind}"),
        };
        if source.starts_with("http") && !expires(source) {
            link(&label, source)
        } else {
            let url = tag.attr("url").unwrap_or(self.cx.page_url);
            link(&format!("{label} ({} in Notion)", tag.name), url)
        }
    }

    /// A meeting's title, summary and notes. The transcript stays in Notion.
    fn meeting(&mut self, inner: &str) -> String {
        const SECTION: &str = "<meeting-notes-section-";
        let title = inner.split(SECTION).next().unwrap_or("").trim();
        let title = self.inline(title);
        let mut out = String::new();
        if !title.is_empty() {
            out.push_str(&format!("### {title}\n\n"));
        }
        for (name, heading) in [("summary", "Summary"), ("notes", "Notes")] {
            if let Some(at) = inner.find(&format!("{SECTION}{name}"))
                && let Some((_, body, _)) = element(&inner[at..])
            {
                let body = self.blocks(body.trim());
                if !body.trim().is_empty() {
                    out.push_str(&format!("#### {heading}\n\n{}\n\n", body.trim_matches('\n')));
                }
            }
        }
        out
    }

    fn image(&mut self, alt: &str, url: &str) -> String {
        if !expires(url) {
            return format!("![{alt}]({})", destination(url));
        }
        let name = kept_name(url);
        if !self.images.iter().any(|(_, n)| *n == name) {
            self.images.push((url.to_string(), name.clone()));
        }
        format!("![{alt}]({name})")
    }

    fn inline(&mut self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut at = 0;
        while let Some(c) = text[at..].chars().next() {
            let rest = &text[at..];
            let verbatim = match c {
                '\\' => Some(1 + rest[1..].chars().next().map_or(0, char::len_utf8)),
                '`' => Some(code_span(rest).map_or(run(rest, '`'), str::len)),
                '$' => math_span(rest).map(str::len),
                _ => None,
            };
            if let Some(len) = verbatim {
                out.push_str(&rest[..len]);
                at += len;
            } else if let Some((alt, url, len)) = picture(rest) {
                let alt = self.inline(alt);
                out.push_str(&self.image(&alt, &decode_entities(url)));
                at += len;
            } else if let Some((url, len)) = citation(rest) {
                out.push_str(&link(&escape(short_url(url)), url));
                at += len;
            } else if let Some(tag) = tag_at(rest) {
                at += self.inline_tag(tag, rest, &mut out);
            } else {
                out.push(c);
                at += c.len_utf8();
            }
        }
        out
    }

    /// Writes what the inline tag `rest` starts with becomes, and says how much of `rest` it was.
    fn inline_tag(&mut self, tag: Tag, rest: &str, out: &mut String) -> usize {
        match (tag.name.as_str(), tag.closing) {
            ("b" | "i" | "s" | "u", _) => out.push_str(&rest[..tag.len]),
            ("br", _) => out.push_str("<br>"),
            ("span", false) if !tag.empty => {
                let marked = tag.attr("color").is_some_and(|c| c.ends_with("_bg"));
                out.push_str(if marked { "<mark>" } else { "" });
                self.spans.push(if marked { "</mark>" } else { "" });
            }
            ("span", true) => out.push_str(self.spans.pop().unwrap_or("")),
            ("date", false) => out.push_str(&date(&tag)),
            ("link-preview", false) => {
                let url = tag.attr("url").unwrap_or("");
                out.push_str(&link(&escape(short_url(url)), url));
            }
            ("mention", false) => {
                let Some((tag, label, len)) = element(rest) else { return tag.len };
                self.mention(&tag, label, out);
                return len;
            }
            (name, false) if is_block(name) => {
                let Some((tag, inner, len)) = element(rest) else { return tag.len };
                let block = self.block(&tag, inner);
                out.push_str(block.trim_matches('\n'));
                return len;
            }
            _ => {}
        }
        tag.len
    }

    fn mention(&mut self, tag: &Tag, label: &str, out: &mut String) {
        let url = tag.attr("url").unwrap_or("");
        let label = decode_entities(label.trim());
        if !url.starts_with("http") {
            // A person, a group or an agent.
            let name = if label.is_empty() { "someone" } else { label.trim_start_matches('@') };
            out.push('@');
            out.push_str(&escape(name));
            return;
        }
        let known = || super::Link::parse(url).and_then(|l| (self.cx.title_of)(&l.id));
        let title =
            if label.is_empty() { known().unwrap_or_else(|| "Notion page".into()) } else { label };
        let database = tag.attr("type") == Some("database") && !url.contains("v=");
        let sep = if url.contains('?') { '&' } else { '?' };
        let url = if database { format!("{url}{sep}v=") } else { url.to_string() };
        out.push_str(&link(&escape(&title), &url));
    }
}

/// `h2` as `##`.
fn hashes(heading: &str) -> String {
    let level = heading.trim_start_matches('h').parse::<usize>().unwrap_or(2);
    "#".repeat(level.clamp(1, 6))
}

/// The picture `![alt](url)` that `s` starts with.
fn picture(s: &str) -> Option<(&str, &str, usize)> {
    let rest = s.strip_prefix("![")?;
    let mut end = 0;
    let mut depth = 1;
    while depth > 0 {
        let c = rest[end..].chars().next()?;
        match c {
            '\\' => end += rest[end + 1..].chars().next().map_or(0, char::len_utf8),
            '[' => depth += 1,
            ']' => depth -= 1,
            _ => {}
        }
        end += c.len_utf8();
    }
    let alt = &rest[..end - 1];
    let url = rest[end..].strip_prefix('(')?;
    let close = url.find(')')?;
    Some((alt, url[..close].trim_matches(['<', '>']), 2 + end + 1 + close + 1))
}

/// The citation `[^https://…]` that `s` starts with.
fn citation(s: &str) -> Option<(&str, usize)> {
    let rest = s.strip_prefix("[^")?;
    let url = &rest[..rest.find(']')?];
    url.starts_with("http").then_some((url, url.len() + 3))
}

/// A web address without what every one has.
fn short_url(url: &str) -> &str {
    let bare = url.split_once("://").map_or(url, |(_, rest)| rest);
    bare.strip_prefix("www.")
        .unwrap_or(bare)
        .split(['?', '#'])
        .next()
        .unwrap_or(bare)
        .trim_end_matches('/')
}

/// `text` for a table's cell: its bars escaped, unless they are already.
fn pipes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut escaped = false;
    for c in text.chars() {
        if c == '|' && !escaped {
            out.push('\\');
        }
        escaped = c == '\\' && !escaped;
        out.push(c);
    }
    out
}

/// One line of Markdown as HTML, for a `<summary>`, where Markdown doesn't reach.
fn inline_html(markdown: &str) -> String {
    let mut options = comrak::Options::default();
    options.extension.strikethrough = true;
    options.render.r#unsafe = true;
    let html = comrak::markdown_to_html(markdown, &options);
    let html = html.trim();
    let html = html.strip_prefix("<p>").and_then(|h| h.strip_suffix("</p>")).unwrap_or(html);
    html.replace('\n', " ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(source: &str) -> String {
        let title_of = |id: &str| (id == ID).then(|| "Known page".to_string());
        let page_url = "https://www.notion.so/page";
        convert(source, &Context { page_url, title_of: &title_of, awaited: &[] }).text
    }

    const ID: &str = "0123456789abcdef0123456789abcdef";

    #[test]
    fn plain_markdown_stays_as_it_is() {
        let plain = "## Why\n\nSome **bold** text, `a <callout> b` and $x < y$.\n\n- [x] Done\n  - Nested\n- [ ] Not\n\n| A | B |\n| --- | --- |\n| 1 | 2 |\n\n```html\n<callout>\n\n\nkept\n</callout>\n```\n\n$$\nx < y\n$$\n\n> Quoted\n";
        assert_eq!(text(plain), plain);
    }

    #[test]
    fn callouts_keep_their_icon_colour_and_children() {
        assert_eq!(
            text(
                "Before\n<callout icon=\"💡\" color=\"yellow_bg\">\nBy **Friday**\n\n- one\n</callout>\nAfter"
            ),
            "Before\n\n> [!WARNING] 💡\n> By **Friday**\n>\n> - one\n\nAfter\n"
        );
        assert_eq!(
            text("<callout icon=\"icons/pizza_blue\">\nHi\n</callout>"),
            "> [!NOTE] •\n> Hi\n"
        );
    }

    #[test]
    fn toggles_fold_and_toggle_headings_join_the_outline() {
        assert_eq!(
            text(
                "<toggle>\nSee **more**\n\nHidden\n\n<toggle>\nInner\n\nDeep\n</toggle>\n</toggle>"
            ),
            "<details>\n<summary>See <strong>more</strong></summary>\n\nHidden\n\n<details>\n<summary>Inner</summary>\n\nDeep\n\n</details>\n\n</details>\n"
        );
        assert_eq!(
            text("<toggle heading=\"h2\">\nOptions\n\n- Kafka\n</toggle>"),
            "## Options\n\n- Kafka\n"
        );
    }

    #[test]
    fn mentions_dates_and_colours_read_as_text() {
        assert_eq!(
            text(
                "Ask <mention url=\"user://1\">Sam Lee</mention> by <date start=\"2027-01-05\" />."
            ),
            "Ask @Sam Lee by Jan 5, 2027.\n"
        );
        assert_eq!(
            text("<date start=\"2027-01-05\" end=\"2027-02-01\" start-time=\"09:00\" />"),
            "Jan 5, 2027, 09:00 – Feb 1, 2027\n"
        );
        let page = format!("<mention url=\"https://www.notion.so/{ID}\" />");
        assert_eq!(text(&page), format!("[Known page](https://www.notion.so/{ID})\n"));
        assert_eq!(
            text("<span color=\"red\">a <span color=\"blue_bg\">b</span> c</span>"),
            "a <mark>b</mark> c\n"
        );
    }

    #[test]
    fn styled_tables_become_plain_ones() {
        let table = "<table header-row=\"true\">\n<colgroup><col width=\"10\" /></colgroup>\n<tr color=\"red\">\n<th>A</th>\n<th>B</th>\n</tr>\n<tr>\n<td>x | y</td>\n<td>1<br />2</td>\n</tr>\n</table>";
        assert_eq!(text(table), "| A | B |\n| --- | --- |\n| x \\| y | 1<br>2 |\n");
        assert_eq!(
            text("<table>\n<tr>\n<td>1</td>\n<td>2</td>\n</tr>\n</table>"),
            "|  |  |\n| --- | --- |\n| 1 | 2 |\n"
        );
    }

    #[test]
    fn blocks_inside_list_items_stay_inside() {
        assert_eq!(
            text(
                "- Step\n  <callout icon=\"⚠️\" color=\"red_bg\">\n  Careful\n  </callout>\n- Next"
            ),
            "- Step\n\n  > [!CAUTION] ⚠️\n  > Careful\n\n- Next\n"
        );
        assert_eq!(
            text("<ol type=\"a\">\n<li color=\"red\">\nOne\n\nMore\n</li>\n<li>Two</li>\n</ol>"),
            "1. One\n\n   More\n2. Two\n"
        );
        assert_eq!(text("<todo checked=\"true\" color=\"red\">Done</todo>"), "- [x] Done\n");
    }

    #[test]
    fn columns_and_synced_blocks_read_top_to_bottom() {
        assert_eq!(
            text(
                "<columns>\n<column ratio=\"50\">\n### Pros\n\n- Fast\n</column>\n<column>\n### Cons\n</column>\n</columns>"
            ),
            "### Pros\n\n- Fast\n\n### Cons\n"
        );
    }

    #[test]
    fn pictures_that_expire_are_kept_under_one_name() {
        let signed = |sig: &str| {
            format!(
                "https://prod-files-secure.s3.us-west-2.amazonaws.com/a/b/plan.PNG?X-Amz-Signature={sig}"
            )
        };
        let source = format!("![The plan]({})\n\n![Web](https://x.dev/a.png)", signed("1"));
        let cx = Context { page_url: "", title_of: &|_| None, awaited: &[] };
        let got = convert(&source, &cx);
        assert_eq!(got.images.len(), 1);
        let (url, name) = &got.images[0];
        assert_eq!((url, name.ends_with(".png")), (&signed("1"), true));
        assert_eq!(got.text, format!("![The plan]({name})\n\n![Web](https://x.dev/a.png)\n"));
        let again = convert(&format!("![]({})", signed("2")), &cx);
        assert_eq!(again.images[0].1, *name, "signed anew, it's the same picture");
    }

    #[test]
    fn what_only_notion_shows_links_there() {
        assert_eq!(
            text("<database url=\"https://www.notion.so/db\">Tasks</database>"),
            "[Tasks (database in Notion)](https://www.notion.so/db?v=)\n"
        );
        assert_eq!(
            text("<unknown url=\"https://www.notion.so/x\" alt=\"link_preview\" />"),
            "[See link preview in Notion](https://www.notion.so/x)\n"
        );
        let file = "<pdf source=\"https://files.notion.so/f/a%20b.pdf?exp=1\"></pdf>";
        assert_eq!(text(file), "[a b.pdf (pdf in Notion)](https://www.notion.so/page)\n");
        assert_eq!(
            text("<bookmark source=\"https://www.example.com/post?x=1\" />"),
            "[example.com/post](https://www.example.com/post?x=1)\n"
        );
    }

    #[test]
    fn stray_and_broken_tags_lose_nothing_else() {
        assert_eq!(text("a < b and <https://x.dev>"), "a < b and <https://x.dev>\n");
        assert_eq!(text("\\<callout> is text"), "\\<callout> is text\n");
        assert_eq!(text("<callout icon=\"x\">\nNever closed"), "Never closed\n");
        assert_eq!(text("<future-tag a=\"b\">Kept</future-tag>"), "Kept\n");
        for broken in ["<", "</", "<a b=", "![", "![a](", "`", "\\", "<table><tr", "[^http", "é<é"]
        {
            let _ = text(broken);
        }
    }
}
