//! HTML in a document: whole pages and fragments converted to markdown, and the `<details>`
//! disclosures whose tags open and close across markdown blocks.

use super::{Block, Ctx, Inline, MAX_NESTING, parse_blocks};

const SKIPPED_TAGS: [&str; 7] =
    ["script", "style", "noscript", "template", "head", "iframe", "svg"];
/// How deep HTML elements nest before the ones inside are dropped and their text kept: htmd
/// converts by recursing, and many thousand levels overflow the stack.
const MAX_HTML_NESTING: usize = 128;

pub(super) fn html_to_markdown(html: &str) -> String {
    let converter = htmd::HtmlToMarkdown::builder().skip_tags(SKIPPED_TAGS.to_vec()).build();
    let Ok(tree) = converter.html_to_tree(html) else { return String::new() };
    let mut deepest = 0;
    walk_html(tree.root(), |_, depth, _| deepest = deepest.max(depth));
    let markdown = if deepest <= MAX_HTML_NESTING {
        converter.convert(&tree)
    } else {
        converter.convert(flatten_html(tree.root()))
    };
    markdown.unwrap_or_default()
}

/// Visits every node under `root` in document order, without recursing: `f(node, depth, true)`
/// on the way in and `f(node, depth, false)` on the way out.
fn walk_html(root: htmd::node::Node<'_>, mut f: impl FnMut(&htmd::node::Node<'_>, usize, bool)) {
    let mut node = root;
    let mut depth = 0;
    loop {
        f(&node, depth, true);
        if let Some(child) = node.first_child() {
            node = child;
            depth += 1;
            continue;
        }
        loop {
            f(&node, depth, false);
            if depth == 0 {
                return;
            }
            if let Some(next) = node.next_sibling() {
                node = next;
                break;
            }
            match node.parent() {
                Some(parent) => node = parent,
                None => return,
            }
            depth -= 1;
        }
    }
}

/// The page as HTML again, with the elements nested deeper than `MAX_HTML_NESTING` reduced to
/// their text.
fn flatten_html(root: htmd::node::Node<'_>) -> String {
    let mut out = String::new();
    // The depth of a skipped element (a script, say) being walked through.
    let mut skipping: Option<usize> = None;
    walk_html(root, |node, depth, entering| {
        if skipping.is_some_and(|d| d < depth) {
            return;
        }
        if let Some(text) = node.text() {
            if entering {
                out.push_str(&text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;"));
            }
            return;
        }
        let Some(tag) = node.tag_name() else { return };
        if SKIPPED_TAGS.contains(&tag) {
            skipping = if entering { Some(depth) } else { None };
            return;
        }
        if depth > MAX_HTML_NESTING {
            return;
        }
        let html = if entering { node.opening_tag() } else { node.closing_tag() };
        out.push_str(&html.unwrap_or_default());
    });
    out
}

pub(super) fn html_title(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let start = lower.find("<title")?;
    let open_end = start + lower[start..].find('>')? + 1;
    let close = open_end + lower[open_end..].find("</title>")?;
    let title = decode_entities(html[open_end..close].trim());
    (!title.is_empty()).then_some(title)
}

pub(super) fn decode_entities(text: &str) -> String {
    text.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&nbsp;", " ")
}

pub(super) fn has_details_tag(html: &str) -> bool {
    let lower = html.to_ascii_lowercase();
    lower.contains("<details") || lower.contains("</details")
}

/// A `<details>` whose closing tag hasn't come yet: the blocks after it go inside.
struct OpenDetails {
    id: usize,
    open: bool,
    summary: Vec<Inline>,
    blocks: Vec<Block>,
}

/// The `<details>` open in one run of sibling blocks. Each counts as a container in
/// `ctx.nesting` until it closes.
#[derive(Default)]
pub(super) struct Disclosures {
    open: Vec<OpenDetails>,
    /// Opening tags past `MAX_NESTING`, read as content: their closing tags close nothing.
    ignored: usize,
}

impl Disclosures {
    /// Where the next block goes: into the innermost open disclosure, or `out` when none is.
    pub(super) fn target<'v>(&'v mut self, out: &'v mut Vec<Block>) -> &'v mut Vec<Block> {
        match self.open.last_mut() {
            Some(d) => &mut d.blocks,
            None => out,
        }
    }

    /// Closes the innermost open disclosure, if there is one.
    fn close(&mut self, ctx: &mut Ctx, out: &mut Vec<Block>) {
        let Some(d) = self.open.pop() else { return };
        ctx.nesting -= 1;
        let summary =
            if d.summary.is_empty() { vec![Inline::Text("Details".into())] } else { d.summary };
        let details = Block::Details { id: d.id, open: d.open, summary, blocks: d.blocks };
        self.target(out).push(details);
    }

    /// Closes the ones still open at the end of their run.
    pub(super) fn close_all(mut self, ctx: &mut Ctx, out: &mut Vec<Block>) {
        while !self.open.is_empty() {
            self.close(ctx, out);
        }
    }

    /// An HTML block with `<details>`, `<summary>` or `</details>` tags in it: the tags open and
    /// close disclosures, and the HTML between them is content.
    pub(super) fn html(&mut self, html: &str, ctx: &mut Ctx, out: &mut Vec<Block>) {
        let lower = html.to_ascii_lowercase();
        let mut at = 0;
        loop {
            let next = next_disclosure_tag(&lower, at);
            let end = next.map_or(html.len(), |(i, _)| i);
            let content = html_blocks(&html[at..end], ctx);
            self.target(out).extend(content);
            let Some((start, tag)) = next else { break };
            let Some(tag_end) = tag_end(&lower, start) else { break };
            at = tag_end;
            match tag {
                "<details" if ctx.nesting >= MAX_NESTING => self.ignored += 1,
                "<details" => {
                    ctx.nesting += 1;
                    ctx.details += 1;
                    let open = lower[start..tag_end]
                        .split(|c: char| c.is_whitespace() || c == '>' || c == '/')
                        .any(|word| word == "open" || word.starts_with("open="));
                    let (summary, blocks) = (Vec::new(), Vec::new());
                    self.open.push(OpenDetails { id: ctx.details, open, summary, blocks });
                }
                "</details" if self.ignored > 0 => self.ignored -= 1,
                "</details" => self.close(ctx, out),
                _ => {
                    let close =
                        lower[tag_end..].find("</summary").map_or(html.len(), |i| tag_end + i);
                    let summary = html_inlines(&html[tag_end..close], ctx);
                    if let Some(d) = self.open.last_mut().filter(|d| d.summary.is_empty()) {
                        d.summary = summary;
                    } else {
                        self.target(out).push(Block::Paragraph(summary));
                    }
                    at = lower[close..].find('>').map_or(html.len(), |i| close + i + 1);
                }
            }
        }
    }
}

/// The first `<details>`, `</details>` or `<summary>` tag in `lower` from `from`, and which: one
/// in a comment or an attribute's value doesn't count. Each tag is passed over once, so
/// thousands read in one pass.
fn next_disclosure_tag(lower: &str, from: usize) -> Option<(usize, &'static str)> {
    let mut at = from;
    loop {
        let start = at + lower[at..].find('<')?;
        let rest = &lower[start..];
        if let Some(tag) =
            ["<details", "</details", "<summary"].into_iter().find(|t| rest.starts_with(t))
        {
            return Some((start, tag));
        }
        let is_tag =
            rest[1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/' || c == '!');
        at = if is_tag { tag_end(lower, start)? } else { start + 1 };
    }
}

/// Just past the end of the tag or comment at `start`: a `>` in a quoted attribute value
/// doesn't end a tag.
fn tag_end(lower: &str, start: usize) -> Option<usize> {
    if lower[start..].starts_with("<!--") {
        return lower[start + 4..].find("-->").map(|i| start + 4 + i + 3);
    }
    let (mut quote, mut after_equals) = (None, false);
    for (i, c) in lower[start..].bytes().enumerate() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, b'"' | b'\'') if after_equals => quote = Some(c),
            (None, b'>') => return Some(start + i + 1),
            _ => {}
        }
        if !c.is_ascii_whitespace() {
            after_equals = quote.is_none() && c == b'=';
        }
    }
    None
}

/// An HTML fragment's blocks, read as markdown.
pub(super) fn html_blocks(html: &str, ctx: &mut Ctx) -> Vec<Block> {
    if html.trim().is_empty() || ctx.html_depth >= 2 {
        return Vec::new();
    }
    let markdown = html_to_markdown(html);
    if markdown.trim().is_empty() {
        return Vec::new();
    }
    ctx.html_depth += 1;
    let blocks = parse_blocks(&markdown, ctx);
    ctx.html_depth -= 1;
    blocks
}

/// An HTML fragment's text and formatting, as one line.
fn html_inlines(html: &str, ctx: &mut Ctx) -> Vec<Inline> {
    let mut out = Vec::new();
    for block in html_blocks(html, ctx) {
        if let Block::Paragraph(inlines) | Block::Heading { inlines, .. } = block {
            if !out.is_empty() {
                out.push(Inline::Text(" ".into()));
            }
            out.extend(inlines);
        }
    }
    out
}
