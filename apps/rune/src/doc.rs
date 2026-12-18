//! Markdown (and HTML) parsed into the reader's block model.
//!
//! The top level of a document becomes a flat list of rows for a virtualized list view. Very
//! long code blocks and lists are split into several rows so no single row gets huge, the same
//! trick that keeps giant documents fast.

#![allow(dead_code)]

use comrak::nodes::{AlertType, ListType, Node, NodeValue, TableAlignment};
use comrak::{Arena, Options};
use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

pub const CODE_CHUNK_LINES: usize = 60;
pub const LIST_CHUNK_ITEMS: usize = 24;
/// How deep quotes, lists and other containers nest before what's inside reads as plain text.
/// Each level is a few elements deep in the window, and a few hundred overflow the stack.
const MAX_NESTING: usize = 32;
/// The same for emphasis, links and the other inline formatting.
const MAX_INLINE_NESTING: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlertKind {
    Note,
    Tip,
    Important,
    Warning,
    Caution,
}

impl AlertKind {
    pub fn css(self) -> &'static str {
        match self {
            AlertKind::Note => "md-alert-note",
            AlertKind::Tip => "md-alert-tip",
            AlertKind::Important => "md-alert-important",
            AlertKind::Warning => "md-alert-warning",
            AlertKind::Caution => "md-alert-caution",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Inline {
    Text(String),
    Code(String),
    Strong(Vec<Inline>),
    Emph(Vec<Inline>),
    Strike(Vec<Inline>),
    Underline(Vec<Inline>),
    Mark(Vec<Inline>),
    Sup(Vec<Inline>),
    Sub(Vec<Inline>),
    Link { url: String, children: Vec<Inline> },
    Image { src: String, alt: String },
    Break,
    Math(String),
    FootnoteRef(String),
}

impl Inline {
    /// The inlines this one formats: what's emphasised, linked and the like.
    pub fn children(&self) -> &[Inline] {
        match self {
            Inline::Strong(c)
            | Inline::Emph(c)
            | Inline::Strike(c)
            | Inline::Underline(c)
            | Inline::Mark(c)
            | Inline::Sup(c)
            | Inline::Sub(c)
            | Inline::Link { children: c, .. } => c,
            Inline::Text(_)
            | Inline::Code(_)
            | Inline::Image { .. }
            | Inline::Break
            | Inline::Math(_)
            | Inline::FootnoteRef(_) => &[],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Whole,
    First,
    Middle,
    Last,
}

#[derive(Debug)]
pub struct CodeSource {
    /// Unique per parsed block, so highlight results can be cached across rebinds.
    pub id: usize,
    pub lang: String,
    pub text: String,
}

#[derive(Clone, Debug)]
pub struct CodeChunk {
    pub source: Arc<CodeSource>,
    pub range: Range<usize>,
    pub part: Part,
    /// The rows every chunk of this code block occupies, filled in once rows are numbered.
    pub rows: Range<usize>,
}

impl CodeChunk {
    pub fn text(&self) -> &str {
        &self.source.text[self.range.clone()]
    }
}

#[derive(Clone, Debug)]
pub struct List {
    pub ordered: bool,
    pub start: usize,
    pub tight: bool,
    pub depth: usize,
    pub items: Vec<Item>,
    /// Set on the rows of a list split across rows: the list continues before / after.
    pub cont_before: bool,
    pub cont_after: bool,
}

#[derive(Clone, Debug)]
pub struct Item {
    pub task: Option<bool>,
    pub blocks: Vec<Block>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    None,
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug)]
pub struct Table {
    pub aligns: Vec<Align>,
    pub head: Vec<Vec<Inline>>,
    pub rows: Vec<Vec<Vec<Inline>>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ImageSrc {
    File(PathBuf),
    Remote(String),
    Missing,
}

#[derive(Clone, Debug)]
pub struct Image {
    pub src: ImageSrc,
    pub alt: String,
    pub link: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Footnote {
    pub label: String,
    pub blocks: Vec<Block>,
}

/// A term of a description list and its definitions.
#[derive(Clone, Debug)]
pub struct Definition {
    pub term: Vec<Inline>,
    pub details: Vec<Vec<Block>>,
}

#[derive(Clone, Debug)]
pub enum Block {
    Heading {
        level: u8,
        inlines: Vec<Inline>,
        slug: String,
    },
    Paragraph(Vec<Inline>),
    Code(CodeChunk),
    Mermaid(Arc<str>),
    Quote(Vec<Block>),
    Alert(AlertKind, Vec<Block>),
    List(List),
    Table(Table),
    Images(Vec<Image>),
    Rule,
    Math(String),
    Footnotes(Vec<Footnote>),
    Definitions(Vec<Definition>),
    /// An HTML `<details>` disclosure: `id` numbers it in the document, `open` is how it starts.
    Details {
        id: usize,
        open: bool,
        summary: Vec<Inline>,
        blocks: Vec<Block>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Heading {
    pub level: u8,
    pub text: String,
    pub slug: String,
    pub row: usize,
}

#[derive(Debug, Default)]
pub struct Doc {
    pub blocks: Vec<Block>,
    pub headings: Vec<Heading>,
    /// Frontmatter `title:` (markdown) or `<title>` (HTML).
    pub title: Option<String>,
    /// Heading slug → row, for `#anchor` links.
    pub anchors: HashMap<String, usize>,
    /// How many `<details>` it has, numbered 1 up.
    pub details: usize,
}

const HEADING_SCALE: [f64; 6] = [1.875, 1.5, 1.15, 1.0, 0.95, 0.875];
const HEADING_TOP: [f64; 6] = [2.0, 1.8, 1.5, 1.3, 1.2, 1.0];
const HEADING_BOTTOM: [f64; 6] = [0.6, 0.5, 0.4, 0.3, 0.25, 0.2];

impl Block {
    /// CSS margins, top and bottom, in units of the body font size.
    pub fn margins(&self) -> (f64, f64) {
        match self {
            Block::Heading { level, .. } => {
                let i = (*level as usize).clamp(1, 6) - 1;
                (HEADING_TOP[i] * HEADING_SCALE[i], HEADING_BOTTOM[i] * HEADING_SCALE[i])
            }
            Block::Paragraph(_)
            | Block::Images(_)
            | Block::Quote(_)
            | Block::Definitions(_)
            | Block::Details { .. } => (0.0, 1.0),
            Block::Code(chunk) => match chunk.part {
                Part::Whole => (1.25, 1.25),
                Part::First => (1.25, 0.0),
                Part::Middle => (0.0, 0.0),
                Part::Last => (0.0, 1.25),
            },
            Block::Mermaid(_) => (1.5, 1.5),
            Block::Alert(..) | Block::Table(_) => (1.25, 1.25),
            Block::List(list) => {
                (if list.cont_before { 0.35 } else { 0.0 }, if list.cont_after { 0.0 } else { 1.0 })
            }
            Block::Rule => (2.0, 2.0),
            Block::Math(_) => (1.0, 1.0),
            Block::Footnotes(_) => (2.0, 0.0),
        }
    }

    /// The runs of blocks directly inside this one, in reading order.
    pub fn children(&self) -> Box<dyn Iterator<Item = &[Block]> + '_> {
        match self {
            Block::Quote(blocks) | Block::Alert(_, blocks) | Block::Details { blocks, .. } => {
                Box::new(std::iter::once(&blocks[..]))
            }
            Block::List(list) => Box::new(list.items.iter().map(|i| &i.blocks[..])),
            Block::Footnotes(notes) => Box::new(notes.iter().map(|n| &n.blocks[..])),
            Block::Definitions(defs) => {
                Box::new(defs.iter().flat_map(|d| d.details.iter().map(Vec::as_slice)))
            }
            Block::Heading { .. }
            | Block::Paragraph(_)
            | Block::Code(_)
            | Block::Mermaid(_)
            | Block::Table(_)
            | Block::Images(_)
            | Block::Rule
            | Block::Math(_) => Box::new(std::iter::empty()),
        }
    }

    /// The runs of text this block holds itself, outside its children: a paragraph, a heading,
    /// a summary, a term or a table cell.
    pub fn inlines(&self) -> Box<dyn Iterator<Item = &[Inline]> + '_> {
        match self {
            Block::Heading { inlines, .. } | Block::Paragraph(inlines) => {
                Box::new(std::iter::once(&inlines[..]))
            }
            Block::Details { summary, .. } => Box::new(std::iter::once(&summary[..])),
            Block::Definitions(defs) => Box::new(defs.iter().map(|d| &d.term[..])),
            Block::Table(t) => {
                Box::new(std::iter::once(&t.head).chain(&t.rows).flatten().map(Vec::as_slice))
            }
            Block::Quote(_)
            | Block::Alert(..)
            | Block::List(_)
            | Block::Footnotes(_)
            | Block::Code(_)
            | Block::Mermaid(_)
            | Block::Images(_)
            | Block::Rule
            | Block::Math(_) => Box::new(std::iter::empty()),
        }
    }
}

/// The gap above each block of a sequence, collapsing margins the way CSS does. The first
/// block sits flush with its container.
pub fn gaps(blocks: &[Block]) -> Vec<f64> {
    let mut out = Vec::with_capacity(blocks.len());
    let mut prev_bottom: Option<f64> = None;
    for block in blocks {
        let (top, bottom) = block.margins();
        out.push(match prev_bottom {
            None => 0.0,
            Some(prev) => prev.max(top),
        });
        prev_bottom = Some(bottom);
    }
    out
}

/// The desktop's heading slug: lowercase, ASCII letters, digits, spaces and dashes only.
pub fn slugify(text: &str) -> String {
    let kept: String = text
        .to_lowercase()
        .chars()
        .filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c.is_whitespace() || *c == '-')
        .collect();
    kept.split_whitespace().collect::<Vec<_>>().join("-")
}

pub fn inline_text(inlines: &[Inline]) -> String {
    let mut out = String::new();
    fn walk(inlines: &[Inline], out: &mut String) {
        for inline in inlines {
            match inline {
                Inline::Text(t) | Inline::Code(t) | Inline::Math(t) => out.push_str(t),
                Inline::Strong(c)
                | Inline::Emph(c)
                | Inline::Strike(c)
                | Inline::Underline(c)
                | Inline::Mark(c)
                | Inline::Sup(c)
                | Inline::Sub(c)
                | Inline::Link { children: c, .. } => walk(c, out),
                Inline::Image { alt, .. } => out.push_str(alt),
                Inline::Break => out.push(' '),
                Inline::FootnoteRef(r) => out.push_str(r),
            }
        }
    }
    walk(inlines, &mut out);
    out
}

fn options() -> Options<'static> {
    let mut options = Options::default();
    options.extension.strikethrough = true;
    options.extension.table = true;
    options.extension.autolink = true;
    options.extension.tasklist = true;
    options.extension.footnotes = true;
    options.extension.alerts = true;
    options.extension.math_dollars = true;
    options.extension.superscript = false;
    options.extension.description_lists = true;
    options.extension.front_matter_delimiter = Some("---".to_string());
    options
}

static NEXT_CODE_ID: AtomicUsize = AtomicUsize::new(1);

struct Ctx<'p> {
    base_dir: &'p Path,
    title: Option<String>,
    footnotes: Vec<Footnote>,
    html_depth: usize,
    /// `<details>` blocks so far, to number the next.
    details: usize,
    /// Containers open around the block being converted.
    nesting: usize,
}

/// A `<details>` whose closing tag hasn't come yet: the blocks after it go inside.
struct OpenDetails {
    id: usize,
    open: bool,
    summary: Vec<Inline>,
    blocks: Vec<Block>,
}

pub fn parse_markdown(text: &str, path: &Path) -> Doc {
    let base_dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
    let mut ctx = Ctx {
        base_dir: &base_dir,
        title: None,
        footnotes: Vec::new(),
        html_depth: 0,
        details: 0,
        nesting: 0,
    };
    let mut blocks = parse_blocks(text, &mut ctx);
    if !ctx.footnotes.is_empty() {
        blocks.push(Block::Footnotes(std::mem::take(&mut ctx.footnotes)));
    }
    let title = ctx.title.take();
    Doc { details: ctx.details, ..finish(blocks, title) }
}

/// HTML documents read through the same pipeline: converted to markdown, then parsed. Scripts and
/// styles never run or show; the result is a readable, native rendering of the page's content.
pub fn parse_html(html: &str, path: &Path) -> Doc {
    let title = html_title(html);
    let markdown = html_to_markdown(html);
    let mut doc = parse_markdown(&markdown, path);
    if doc.title.is_none() {
        doc.title = title;
    }
    doc
}

const SKIPPED_TAGS: [&str; 7] =
    ["script", "style", "noscript", "template", "head", "iframe", "svg"];
/// How deep HTML elements nest before the ones inside are dropped and their text kept: htmd
/// converts by recursing, and many thousand levels overflow the stack.
const MAX_HTML_NESTING: usize = 128;

pub fn html_to_markdown(html: &str) -> String {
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

fn html_title(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let start = lower.find("<title")?;
    let open_end = start + lower[start..].find('>')? + 1;
    let close = open_end + lower[open_end..].find("</title>")?;
    let title = decode_entities(html[open_end..close].trim());
    (!title.is_empty()).then_some(title)
}

fn decode_entities(text: &str) -> String {
    text.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&nbsp;", " ")
}

fn parse_blocks(text: &str, ctx: &mut Ctx) -> Vec<Block> {
    let arena = Arena::new();
    let root = comrak::parse_document(&arena, text, &options());
    children_blocks(root, ctx, 0)
}

/// A node's child blocks. A `<details>` tag opens a disclosure that holds the blocks after it
/// up to its closing tag, which may come blocks later: markdown between HTML lines is markdown.
fn children_blocks<'a>(node: Node<'a>, ctx: &mut Ctx, depth: usize) -> Vec<Block> {
    if ctx.nesting >= MAX_NESTING {
        let text = flat_text(node);
        return if text.trim().is_empty() {
            Vec::new()
        } else {
            vec![Block::Paragraph(vec![Inline::Text(text)])]
        };
    }
    ctx.nesting += 1;
    let mut open: Vec<OpenDetails> = Vec::new();
    // `<details>` tags past `MAX_NESTING`, read as content: their closing tags close nothing.
    let mut ignored = 0;
    let mut out = Vec::new();
    for child in node.children() {
        if let NodeValue::HtmlBlock(html) = &child.data().value
            && has_details_tag(&html.literal)
        {
            details_html(&html.literal, ctx, &mut open, &mut ignored, &mut out);
            continue;
        }
        let target = match open.last_mut() {
            Some(d) => &mut d.blocks,
            None => &mut out,
        };
        convert_block(child, ctx, depth, target);
    }
    while let Some(d) = open.pop() {
        close_details(d, ctx, &mut open, &mut out);
    }
    ctx.nesting -= 1;
    out
}

/// The text under `node`, without its structure, for what nests too deep to draw. It walks the
/// tree without recursing, however deep it goes.
fn flat_text<'a>(node: Node<'a>) -> String {
    let mut out = String::new();
    for n in node.descendants().skip(1) {
        match &n.data().value {
            NodeValue::Text(t) => out.push_str(t),
            NodeValue::Code(c) => out.push_str(&c.literal),
            NodeValue::CodeBlock(c) => out.push_str(&c.literal),
            NodeValue::Math(m) => out.push_str(&m.literal),
            NodeValue::SoftBreak | NodeValue::LineBreak => out.push(' '),
            NodeValue::Paragraph | NodeValue::Heading(_) | NodeValue::Item(_)
                if !out.is_empty() && !out.ends_with(' ') =>
            {
                out.push(' ')
            }
            _ => {}
        }
    }
    out
}

fn has_details_tag(html: &str) -> bool {
    let lower = html.to_ascii_lowercase();
    lower.contains("<details") || lower.contains("</details")
}

fn close_details(d: OpenDetails, ctx: &mut Ctx, open: &mut [OpenDetails], out: &mut Vec<Block>) {
    ctx.nesting -= 1;
    let target = match open.last_mut() {
        Some(parent) => &mut parent.blocks,
        None => out,
    };
    let summary =
        if d.summary.is_empty() { vec![Inline::Text("Details".into())] } else { d.summary };
    target.push(Block::Details { id: d.id, open: d.open, summary, blocks: d.blocks });
}

/// An HTML block with `<details>`, `<summary>` or `</details>` tags in it: the tags open and
/// close disclosures, and the HTML between them is content. Each open disclosure counts as a
/// container in `ctx.nesting`; past `MAX_NESTING` the tags are dropped and counted in `ignored`.
fn details_html(
    html: &str,
    ctx: &mut Ctx,
    open: &mut Vec<OpenDetails>,
    ignored: &mut usize,
    out: &mut Vec<Block>,
) {
    let lower = html.to_ascii_lowercase();
    let mut at = 0;
    loop {
        // Each `<` is looked at once, so thousands of tags read in one pass.
        let next = lower[at..].match_indices('<').find_map(|(i, _)| {
            let tags = ["<details", "</details", "<summary"];
            tags.into_iter().find(|tag| lower[at + i..].starts_with(tag)).map(|tag| (at + i, tag))
        });
        let end = next.map_or(html.len(), |(i, _)| i);
        let content = html_blocks(&html[at..end], ctx);
        match open.last_mut() {
            Some(d) => d.blocks.extend(content),
            None => out.extend(content),
        }
        let Some((start, tag)) = next else { break };
        let Some(tag_end) = lower[start..].find('>').map(|i| start + i + 1) else { break };
        at = tag_end;
        match tag {
            "<details" if ctx.nesting >= MAX_NESTING => *ignored += 1,
            "<details" => {
                ctx.nesting += 1;
                ctx.details += 1;
                let open_attr = lower[start..tag_end]
                    .split(|c: char| c.is_whitespace() || c == '>' || c == '/')
                    .any(|word| word == "open" || word.starts_with("open="));
                open.push(OpenDetails {
                    id: ctx.details,
                    open: open_attr,
                    summary: Vec::new(),
                    blocks: Vec::new(),
                });
            }
            "</details" if *ignored > 0 => *ignored -= 1,
            "</details" => {
                if let Some(d) = open.pop() {
                    close_details(d, ctx, open, out);
                }
            }
            _ => {
                let close = lower[tag_end..].find("</summary").map_or(html.len(), |i| tag_end + i);
                let summary = html_inlines(&html[tag_end..close], ctx);
                match open.last_mut() {
                    Some(d) if d.summary.is_empty() => d.summary = summary,
                    Some(d) => d.blocks.push(Block::Paragraph(summary)),
                    None => out.push(Block::Paragraph(summary)),
                }
                at = lower[close..].find('>').map_or(html.len(), |i| close + i + 1);
            }
        }
    }
}

/// An HTML fragment's blocks, read as markdown.
fn html_blocks(html: &str, ctx: &mut Ctx) -> Vec<Block> {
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

fn alert_kind(kind: AlertType) -> AlertKind {
    match kind {
        AlertType::Note => AlertKind::Note,
        AlertType::Tip => AlertKind::Tip,
        AlertType::Important => AlertKind::Important,
        AlertType::Warning => AlertKind::Warning,
        AlertType::Caution => AlertKind::Caution,
        _ => AlertKind::Note,
    }
}

fn convert_block<'a>(node: Node<'a>, ctx: &mut Ctx, depth: usize, out: &mut Vec<Block>) {
    let data = node.data();
    match &data.value {
        NodeValue::FrontMatter(raw) => {
            ctx.title = frontmatter_title(raw);
        }
        NodeValue::Paragraph => {
            let inlines = convert_inlines(node);
            paragraph_blocks(inlines, ctx, out);
        }
        NodeValue::Heading(heading) => {
            let inlines = convert_inlines(node);
            out.push(Block::Heading { level: heading.level, inlines, slug: String::new() });
        }
        NodeValue::CodeBlock(code) => {
            let lang = crate::highlight::fence_language(&code.info);
            let mut text = code.literal.clone();
            if text.ends_with('\n') {
                text.pop();
            }
            match lang.as_str() {
                "mermaid" => out.push(Block::Mermaid(Arc::from(text.as_str()))),
                "math" => out.push(Block::Math(text)),
                _ => out.push(Block::Code(CodeChunk {
                    range: 0..text.len(),
                    source: Arc::new(CodeSource {
                        id: NEXT_CODE_ID.fetch_add(1, Ordering::Relaxed),
                        lang,
                        text,
                    }),
                    part: Part::Whole,
                    rows: 0..0,
                })),
            }
        }
        NodeValue::BlockQuote | NodeValue::MultilineBlockQuote(_) => {
            out.push(Block::Quote(children_blocks(node, ctx, depth)));
        }
        NodeValue::Alert(alert) => {
            out.push(Block::Alert(alert_kind(alert.alert_type), children_blocks(node, ctx, depth)));
        }
        NodeValue::List(list) => {
            let mut items = Vec::new();
            for item in node.children() {
                let task = match &item.data().value {
                    NodeValue::TaskItem(task) => Some(task.symbol.is_some_and(|c| c != ' ')),
                    _ => None,
                };
                items.push(Item { task, blocks: children_blocks(item, ctx, depth + 1) });
            }
            out.push(Block::List(List {
                ordered: list.list_type == ListType::Ordered,
                start: list.start.max(if list.list_type == ListType::Ordered { 0 } else { 1 }),
                tight: list.tight,
                depth,
                items,
                cont_before: false,
                cont_after: false,
            }));
        }
        NodeValue::Table(table) => {
            let aligns = table
                .alignments
                .iter()
                .map(|a| match a {
                    TableAlignment::Left => Align::Left,
                    TableAlignment::Center => Align::Center,
                    TableAlignment::Right => Align::Right,
                    TableAlignment::None => Align::None,
                })
                .collect();
            let mut head = Vec::new();
            let mut rows = Vec::new();
            for row in node.children() {
                let is_header = matches!(&row.data().value, NodeValue::TableRow(r) if r.header);
                let cells: Vec<Vec<Inline>> =
                    row.children().map(|cell| convert_inlines(cell)).collect();
                if is_header { head = cells } else { rows.push(cells) }
            }
            out.push(Block::Table(Table { aligns, head, rows }));
        }
        NodeValue::ThematicBreak(_) => out.push(Block::Rule),
        NodeValue::HtmlBlock(html) => out.extend(html_blocks(&html.literal, ctx)),
        NodeValue::FootnoteDefinition(def) => {
            let blocks = children_blocks(node, ctx, depth);
            let label = (ctx.footnotes.len() + 1).to_string();
            let _ = &def.name;
            ctx.footnotes.push(Footnote { label, blocks });
        }
        NodeValue::DescriptionList => {
            let mut defs: Vec<Definition> = Vec::new();
            for item in node.children() {
                for part in item.children() {
                    match &part.data().value {
                        NodeValue::DescriptionTerm => {
                            let term = part.children().flat_map(convert_inlines).collect();
                            defs.push(Definition { term, details: Vec::new() });
                        }
                        _ => {
                            let blocks = children_blocks(part, ctx, depth);
                            match defs.last_mut() {
                                Some(def) => def.details.push(blocks),
                                None => defs
                                    .push(Definition { term: Vec::new(), details: vec![blocks] }),
                            }
                        }
                    }
                }
            }
            out.push(Block::Definitions(defs));
        }
        NodeValue::Document => out.extend(children_blocks(node, ctx, depth)),
        _ => {
            // Anything else that holds inline content reads as a paragraph.
            let inlines = convert_inlines(node);
            if !inlines.is_empty() {
                out.push(Block::Paragraph(inlines));
            }
        }
    }
}

/// A paragraph of nothing but images (badges, screenshots) becomes an image row; a lone display
/// formula becomes a math block.
fn paragraph_blocks(inlines: Vec<Inline>, ctx: &Ctx, out: &mut Vec<Block>) {
    let blank = |i: &Inline| {
        matches!(i, Inline::Break) || matches!(i, Inline::Text(t) if t.trim().is_empty())
    };
    let meaningful: Vec<&Inline> = inlines.iter().filter(|i| !blank(i)).collect();
    if meaningful.is_empty() {
        return;
    }
    let image_of = |inline: &Inline| -> Option<Image> {
        match inline {
            Inline::Image { src, alt } => {
                Some(Image { src: resolve_image(src, ctx.base_dir), alt: alt.clone(), link: None })
            }
            Inline::Link { url, children } => {
                let inner: Vec<&Inline> = children.iter().filter(|i| !blank(i)).collect();
                match inner.as_slice() {
                    [Inline::Image { src, alt }] => Some(Image {
                        src: resolve_image(src, ctx.base_dir),
                        alt: alt.clone(),
                        link: Some(url.clone()),
                    }),
                    _ => None,
                }
            }
            _ => None,
        }
    };
    let images: Vec<Image> = meaningful.iter().filter_map(|i| image_of(i)).collect();
    if images.len() == meaningful.len() {
        out.push(Block::Images(images));
        return;
    }
    if let [Inline::Math(tex)] = meaningful.as_slice()
        && inlines.len() == 1
        && tex.contains('\n')
    {
        out.push(Block::Math(tex.clone()));
        return;
    }
    out.push(Block::Paragraph(inlines));
}

fn frontmatter_title(raw: &str) -> Option<String> {
    for line in raw.lines() {
        if let Some(rest) = line.strip_prefix("title:") {
            let value = rest.trim().trim_matches(|c| c == '"' || c == '\'').trim();
            if !value.is_empty() {
                return Some(value.to_string());
            }
        }
    }
    None
}

pub fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = |b: u8| (b as char).to_digit(16);
            if let (Some(hi), Some(lo)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push((hi * 16 + lo) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The last part of a path or URL, without its query or fragment: an image's name when it has
/// no alt text.
pub fn file_name(src: &str) -> String {
    let clean = src.split(['?', '#']).next().unwrap_or(src).trim_end_matches('/');
    percent_decode(clean.rsplit(['/', '\\']).next().unwrap_or(clean))
}

pub fn resolve_image(src: &str, base_dir: &Path) -> ImageSrc {
    let src = src.trim();
    if src.is_empty() {
        return ImageSrc::Missing;
    }
    if src.starts_with("http://") || src.starts_with("https://") {
        return ImageSrc::Remote(src.to_string());
    }
    if let Some(rest) = src.strip_prefix("file://") {
        return ImageSrc::File(PathBuf::from(percent_decode(rest)));
    }
    if src.contains("://") || src.starts_with("data:") {
        return ImageSrc::Missing;
    }
    let clean = src.split(['?', '#']).next().unwrap_or(src);
    let decoded = percent_decode(clean);
    let path = Path::new(&decoded);
    ImageSrc::File(if path.is_absolute() { path.to_path_buf() } else { base_dir.join(path) })
}

/// Inline HTML tags rendered as formatting; the rest are dropped and their text kept.
fn html_wrap(tag: &str, href: Option<String>, children: Vec<Inline>) -> Vec<Inline> {
    match tag {
        "b" | "strong" => vec![Inline::Strong(children)],
        "i" | "em" | "cite" | "var" | "dfn" => vec![Inline::Emph(children)],
        "s" | "del" | "strike" => vec![Inline::Strike(children)],
        "u" | "ins" => vec![Inline::Underline(children)],
        "mark" => vec![Inline::Mark(children)],
        "sub" => vec![Inline::Sub(children)],
        "sup" => vec![Inline::Sup(children)],
        "code" | "kbd" | "samp" | "tt" => vec![Inline::Code(inline_text(&children))],
        "a" => match href {
            Some(url) => vec![Inline::Link { url, children }],
            None => children,
        },
        _ => children,
    }
}

fn attr(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(pos) = lower[from..].find(name) {
        let at = from + pos;
        from = at + name.len();
        let before_ok = at == 0 || lower.as_bytes()[at - 1].is_ascii_whitespace();
        let rest = tag[at + name.len()..].trim_start();
        if !before_ok || !rest.starts_with('=') {
            continue;
        }
        let value = rest[1..].trim_start();
        let (quote, body) = match value.chars().next() {
            Some(q @ ('"' | '\'')) => (Some(q), &value[1..]),
            _ => (None, value),
        };
        let end = match quote {
            Some(q) => body.find(q).unwrap_or(body.len()),
            None => body.find(|c: char| c.is_whitespace() || c == '>').unwrap_or(body.len()),
        };
        return Some(decode_entities(&body[..end]));
    }
    None
}

fn convert_inlines<'a>(node: Node<'a>) -> Vec<Inline> {
    inlines_at(node, 0)
}

fn inlines_at<'a>(node: Node<'a>, depth: usize) -> Vec<Inline> {
    if depth >= MAX_INLINE_NESTING {
        return vec![Inline::Text(flat_text(node))];
    }
    // A stack of open inline HTML tags: (tag, href, collected children).
    let mut stack: Vec<(String, Option<String>, Vec<Inline>)> =
        vec![(String::new(), None, Vec::new())];
    for child in node.children() {
        let data = child.data();
        let push = |stack: &mut Vec<(String, Option<String>, Vec<Inline>)>, inline: Inline| {
            stack.last_mut().expect("root frame").2.push(inline);
        };
        match &data.value {
            NodeValue::Text(text) => push(&mut stack, Inline::Text(text.to_string())),
            // A line ending inside a paragraph is a space, as on GitHub:
            // prose wrapped at 80 columns in its file flows to the reading width.
            NodeValue::SoftBreak => push(&mut stack, Inline::Text(" ".to_string())),
            NodeValue::LineBreak => push(&mut stack, Inline::Break),
            NodeValue::Code(code) => push(&mut stack, Inline::Code(code.literal.clone())),
            NodeValue::Emph(_) => push(&mut stack, Inline::Emph(inlines_at(child, depth + 1))),
            NodeValue::Strong(_) => push(&mut stack, Inline::Strong(inlines_at(child, depth + 1))),
            NodeValue::Strikethrough(_) => {
                push(&mut stack, Inline::Strike(inlines_at(child, depth + 1)))
            }
            NodeValue::Underline => {
                push(&mut stack, Inline::Underline(inlines_at(child, depth + 1)))
            }
            NodeValue::Highlight | NodeValue::Insert => {
                push(&mut stack, Inline::Mark(inlines_at(child, depth + 1)))
            }
            NodeValue::Superscript => push(&mut stack, Inline::Sup(inlines_at(child, depth + 1))),
            NodeValue::Subscript => push(&mut stack, Inline::Sub(inlines_at(child, depth + 1))),
            NodeValue::Link(link) => push(
                &mut stack,
                Inline::Link { url: link.url.clone(), children: inlines_at(child, depth + 1) },
            ),
            NodeValue::WikiLink(link) => push(
                &mut stack,
                Inline::Link { url: link.url.clone(), children: inlines_at(child, depth + 1) },
            ),
            NodeValue::Image(link) => {
                let alt = inline_text(&inlines_at(child, depth + 1));
                push(&mut stack, Inline::Image { src: link.url.clone(), alt })
            }
            NodeValue::FootnoteReference(r) => {
                push(&mut stack, Inline::FootnoteRef(r.ix.to_string()))
            }
            NodeValue::Math(math) => push(&mut stack, Inline::Math(math.literal.clone())),
            NodeValue::Raw(text) => push(&mut stack, Inline::Text(text.clone())),
            NodeValue::EscapedTag(tag) => push(&mut stack, Inline::Text(tag.to_string())),
            NodeValue::HtmlInline(html) => {
                let tag = html.trim();
                if tag.starts_with("<!--") {
                    continue;
                }
                let name_of = |s: &str| {
                    s.trim_start_matches(['<', '/'])
                        .split(|c: char| c.is_whitespace() || c == '>' || c == '/')
                        .next()
                        .unwrap_or("")
                        .to_ascii_lowercase()
                };
                let name = name_of(tag);
                if tag.starts_with("</") {
                    if let Some(pos) = stack.iter().rposition(|(n, _, _)| *n == name)
                        && pos > 0
                    {
                        while stack.len() > pos {
                            let (n, href, children) = stack.pop().expect("frame");
                            let wrapped = html_wrap(&n, href, children);
                            stack.last_mut().expect("parent").2.extend(wrapped);
                        }
                    }
                } else if name == "br" {
                    push(&mut stack, Inline::Break);
                } else if name == "img" {
                    let src = attr(tag, "src").unwrap_or_default();
                    let alt = attr(tag, "alt").unwrap_or_default();
                    push(&mut stack, Inline::Image { src, alt });
                } else if !tag.ends_with("/>")
                    && !name.is_empty()
                    && name != "wbr"
                    && name != "hr"
                    && depth + stack.len() < MAX_INLINE_NESTING
                {
                    let href = if name == "a" { attr(tag, "href") } else { None };
                    stack.push((name, href, Vec::new()));
                }
            }
            _ => {
                let nested = inlines_at(child, depth + 1);
                stack.last_mut().expect("frame").2.extend(nested);
            }
        }
    }
    while stack.len() > 1 {
        let (_, _, children) = stack.pop().expect("frame");
        stack.last_mut().expect("parent").2.extend(children);
    }
    stack.pop().map(|f| f.2).unwrap_or_default()
}

/// Split long code blocks and lists into rows, number the rows, and index the headings.
fn finish(blocks: Vec<Block>, title: Option<String>) -> Doc {
    let mut rows: Vec<Block> = Vec::with_capacity(blocks.len());
    for block in blocks {
        match block {
            Block::Code(chunk) => split_code(chunk, &mut rows),
            Block::List(list) if list.items.len() > LIST_CHUNK_ITEMS => split_list(list, &mut rows),
            other => rows.push(other),
        }
    }

    let mut headings = Vec::new();
    let mut anchors = HashMap::new();
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut code_rows: HashMap<usize, Range<usize>> = HashMap::new();
    for (row, block) in rows.iter_mut().enumerate() {
        match block {
            Block::Heading { level, inlines, slug } => {
                let text = inline_text(inlines).trim().to_string();
                let base = slugify(&text);
                let count = seen.entry(base.clone()).or_insert(0);
                let unique = if *count == 0 { base.clone() } else { format!("{base}-{count}") };
                *count += 1;
                *slug = unique.clone();
                anchors.insert(unique.clone(), row);
                headings.push(Heading { level: *level, text, slug: unique, row });
            }
            Block::Code(chunk) => {
                code_rows
                    .entry(chunk.source.id)
                    .and_modify(|r| r.end = row + 1)
                    .or_insert(row..row + 1);
            }
            _ => {}
        }
    }
    for block in rows.iter_mut() {
        if let Block::Code(chunk) = block
            && let Some(range) = code_rows.get(&chunk.source.id)
        {
            chunk.rows = range.clone();
        }
    }
    Doc { blocks: rows, headings, title, anchors, details: 0 }
}

fn split_code(chunk: CodeChunk, rows: &mut Vec<Block>) {
    let text = &chunk.source.text;
    let mut starts = vec![0usize];
    let mut lines = 0;
    for (i, b) in text.bytes().enumerate() {
        if b == b'\n' {
            lines += 1;
            if lines % CODE_CHUNK_LINES == 0 && i + 1 < text.len() {
                starts.push(i + 1);
            }
        }
    }
    if starts.len() == 1 {
        rows.push(Block::Code(chunk));
        return;
    }
    let n = starts.len();
    for (i, &start) in starts.iter().enumerate() {
        // Each chunk but the last drops its trailing newline; the row boundary is the break.
        let end = if i + 1 < n { starts[i + 1] - 1 } else { text.len() };
        let part = match i {
            0 => Part::First,
            _ if i + 1 == n => Part::Last,
            _ => Part::Middle,
        };
        rows.push(Block::Code(CodeChunk {
            source: chunk.source.clone(),
            range: start..end,
            part,
            rows: 0..0,
        }));
    }
}

fn split_list(list: List, rows: &mut Vec<Block>) {
    let total = list.items.len();
    let mut items = list.items.into_iter();
    let mut index = 0;
    while index < total {
        let take: Vec<Item> = items.by_ref().take(LIST_CHUNK_ITEMS).collect();
        let count = take.len();
        rows.push(Block::List(List {
            ordered: list.ordered,
            start: list.start + index,
            tight: list.tight,
            depth: list.depth,
            items: take,
            cont_before: index > 0,
            cont_after: index + count < total,
        }));
        index += count;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Doc {
        parse_markdown(text, Path::new("/docs/readme.md"))
    }

    #[test]
    fn slugs_match_the_desktop() {
        assert_eq!(slugify("Hello, World!"), "hello-world");
        assert_eq!(slugify("  Getting   Started  "), "getting-started");
        assert_eq!(slugify("API v2.0 — Notes"), "api-v20-notes");
    }

    #[test]
    fn headings_get_unique_slugs_and_rows() {
        let doc = parse("# Intro\n\ntext\n\n## Intro\n\n## Usage\n");
        let slugs: Vec<_> = doc.headings.iter().map(|h| h.slug.as_str()).collect();
        assert_eq!(slugs, ["intro", "intro-1", "usage"]);
        assert_eq!(doc.anchors["usage"], 3);
    }

    #[test]
    fn parses_gfm_blocks() {
        let doc = parse(
            "> [!WARNING]\n> careful\n\n- [x] done\n- [ ] todo\n\n| a | b |\n|:-|-:|\n| 1 | 2 |\n\n---\n\n```mermaid\ngraph TD; A-->B\n```\n",
        );
        assert!(matches!(doc.blocks[0], Block::Alert(AlertKind::Warning, _)));
        let Block::List(list) = &doc.blocks[1] else { panic!("list") };
        assert_eq!(
            list.items.iter().map(|i| i.task).collect::<Vec<_>>(),
            [Some(true), Some(false)]
        );
        let Block::Table(table) = &doc.blocks[2] else { panic!("table") };
        assert_eq!(table.aligns, [Align::Left, Align::Right]);
        assert_eq!(table.rows.len(), 1);
        assert!(matches!(doc.blocks[3], Block::Rule));
        assert!(matches!(doc.blocks[4], Block::Mermaid(_)));
    }

    #[test]
    fn soft_breaks_are_spaces_and_hard_breaks_stay() {
        let doc = parse("one\ntwo  \nthree\n");
        let Block::Paragraph(inlines) = &doc.blocks[0] else { panic!() };
        assert_eq!(inline_text(inlines), "one two three");
        assert_eq!(inlines.iter().filter(|i| **i == Inline::Break).count(), 1);
    }

    #[test]
    fn long_code_blocks_split_into_rows() {
        let code: String = (0..150).map(|i| format!("line {i}\n")).collect();
        let doc = parse(&format!("```\n{code}```\n"));
        assert_eq!(doc.blocks.len(), 3);
        let parts: Vec<Part> = doc
            .blocks
            .iter()
            .map(|b| match b {
                Block::Code(c) => c.part,
                _ => panic!(),
            })
            .collect();
        assert_eq!(parts, [Part::First, Part::Middle, Part::Last]);
        let joined: Vec<&str> = doc
            .blocks
            .iter()
            .map(|b| match b {
                Block::Code(c) => c.text(),
                _ => "",
            })
            .collect();
        assert_eq!(joined.join("\n"), code.trim_end_matches('\n'));
        let Block::Code(first) = &doc.blocks[0] else { panic!() };
        assert_eq!(first.rows, 0..3);
    }

    #[test]
    fn long_lists_continue_numbering_across_rows() {
        let list: String = (1..=60).map(|i| format!("{i}. item\n")).collect();
        let doc = parse(&list);
        let starts: Vec<usize> = doc
            .blocks
            .iter()
            .map(|b| match b {
                Block::List(l) => l.start,
                _ => 0,
            })
            .collect();
        assert_eq!(starts, [1, 25, 49]);
    }

    #[test]
    fn badge_rows_become_images() {
        let doc = parse("[![ci](https://x/ci.svg)](https://x) ![logo](img/logo.png)\n");
        let Block::Images(images) = &doc.blocks[0] else { panic!("{:?}", doc.blocks[0]) };
        assert_eq!(images.len(), 2);
        assert_eq!(images[0].link.as_deref(), Some("https://x"));
        assert_eq!(images[1].src, ImageSrc::File(PathBuf::from("/docs/img/logo.png")));
    }

    #[test]
    fn html_blocks_render_as_markdown() {
        let doc = parse("<p align=\"center\"><img src=\"a%20b.png\" alt=\"A\"></p>\n\nafter\n");
        let Block::Images(images) = &doc.blocks[0] else { panic!("{:?}", doc.blocks) };
        assert_eq!(images[0].src, ImageSrc::File(PathBuf::from("/docs/a b.png")));
    }

    #[test]
    fn inline_html_formats() {
        let doc = parse("press <kbd>Ctrl</kbd> and <b>go</b><br>now\n");
        let Block::Paragraph(inlines) = &doc.blocks[0] else { panic!() };
        assert!(inlines.contains(&Inline::Code("Ctrl".into())));
        assert!(inlines.contains(&Inline::Strong(vec![Inline::Text("go".into())])));
        assert!(inlines.contains(&Inline::Break));
    }

    #[test]
    fn description_lists_keep_terms_and_definitions() {
        let doc =
            parse("Term\n: Definition\n\nOther *term*\n: First\n: Second **bold**\n\nafter\n");
        let Block::Definitions(defs) = &doc.blocks[0] else { panic!("{:?}", doc.blocks) };
        let terms: Vec<String> = defs.iter().map(|d| inline_text(&d.term)).collect();
        assert_eq!(terms, ["Term", "Other term"]);
        assert_eq!(defs[0].details.len(), 1);
        assert_eq!(defs[1].details.len(), 2);
        assert!(
            matches!(&defs[1].details[1][0], Block::Paragraph(i) if inline_text(i) == "Second bold")
        );
        assert!(matches!(&doc.blocks[1], Block::Paragraph(_)));
    }

    #[test]
    fn image_names_drop_folders_and_queries() {
        assert_eq!(file_name("img/my%20shot.png?raw=1"), "my shot.png");
        assert_eq!(file_name("https://x.dev/a/logo.svg#dark"), "logo.svg");
        assert_eq!(file_name("plain.gif"), "plain.gif");
    }

    #[test]
    fn details_hold_the_blocks_up_to_their_closing_tag() {
        let doc = parse(concat!(
            "<details><summary>Click me</summary>Hidden content</details>\n\n",
            "<details>\n<summary>Multi-line <b>summary</b></summary>\n\n",
            "Some **markdown**.\n\n- one\n- two\n\n</details>\n\n",
            "<details open>\n\nNo summary.\n\n</details>\n\nafter\n",
        ));
        let Block::Details { id, open, summary, blocks } = &doc.blocks[0] else {
            panic!("{:?}", doc.blocks)
        };
        assert_eq!((*id, *open, inline_text(summary).as_str()), (1, false, "Click me"));
        assert!(matches!(&blocks[..], [Block::Paragraph(i)] if inline_text(i) == "Hidden content"));
        let Block::Details { id, summary, blocks, .. } = &doc.blocks[1] else { panic!() };
        assert_eq!(*id, 2);
        assert!(summary.contains(&Inline::Strong(vec![Inline::Text("summary".into())])));
        assert!(matches!(&blocks[..], [Block::Paragraph(_), Block::List(_)]));
        let Block::Details { open, summary, .. } = &doc.blocks[2] else { panic!() };
        assert!(*open);
        assert_eq!(inline_text(summary), "Details");
        assert!(matches!(&doc.blocks[3], Block::Paragraph(i) if inline_text(i) == "after"));
        assert_eq!(doc.blocks.len(), 4);
    }

    #[test]
    fn details_nest_and_close_at_the_end() {
        let doc = parse(
            "<details>\n<summary>Outer</summary>\n\n<details><summary>Inner</summary>x</details>\n\ntail\n",
        );
        let Block::Details { blocks, .. } = &doc.blocks[0] else { panic!("{:?}", doc.blocks) };
        assert!(matches!(&blocks[0], Block::Details { id: 2, .. }));
        assert!(matches!(&blocks[1], Block::Paragraph(_)));
        assert_eq!(doc.blocks.len(), 1);
    }

    #[test]
    fn frontmatter_title_is_read() {
        let doc = parse("---\ntitle: \"My Doc\"\n---\n\n# Body\n");
        assert_eq!(doc.title.as_deref(), Some("My Doc"));
        assert!(matches!(doc.blocks[0], Block::Heading { .. }));
    }

    #[test]
    fn footnotes_collect_at_the_end() {
        let doc = parse("A note[^n].\n\n[^n]: The note.\n");
        assert!(matches!(doc.blocks.last(), Some(Block::Footnotes(f)) if f.len() == 1));
    }

    #[test]
    fn margins_collapse() {
        let doc = parse("para\n\n# Heading\n\npara\n");
        let g = gaps(&doc.blocks);
        assert_eq!(g[0], 0.0);
        assert!((g[1] - 2.0 * 1.875).abs() < 1e-9);
        assert!((g[2] - 0.6 * 1.875).abs() < 1e-9);
    }

    fn block_depth(blocks: &[Block]) -> usize {
        let inner = |b: &Block| b.children().map(block_depth).max().unwrap_or(0);
        blocks.iter().map(|b| 1 + inner(b)).max().unwrap_or(0)
    }

    fn inline_depth(inlines: &[Inline]) -> usize {
        let inner = |i: &Inline| match i {
            Inline::Strong(c) | Inline::Emph(c) | Inline::Link { children: c, .. } => {
                inline_depth(c)
            }
            _ => 0,
        };
        inlines.iter().map(|i| 1 + inner(i)).max().unwrap_or(0)
    }

    #[test]
    fn deep_nesting_flattens_instead_of_overflowing() {
        let doc = parse(&format!("{} deep\n", ">".repeat(100_000)));
        assert!(block_depth(&doc.blocks) <= MAX_NESTING + 2);
        assert!(format!("{:?}", doc.blocks).contains("deep"));

        let doc = parse(&format!("[^1]\n\n[^1]: {}note\n", "> ".repeat(3000)));
        assert!(block_depth(&doc.blocks) <= MAX_NESTING + 2);

        let list: String = (0..3000).map(|i| format!("{}- item {i}\n", "  ".repeat(i))).collect();
        let doc = parse(&list);
        assert!(block_depth(&doc.blocks) <= MAX_NESTING + 2);
        assert!(format!("{:?}", doc.blocks).contains("item 2999"));

        for text in [
            format!("{}a{}", "*".repeat(20_000), "*".repeat(20_000)),
            format!("{}x{}", "<b>".repeat(50_000), "</b>".repeat(50_000)),
        ] {
            let doc = parse(&text);
            let Block::Paragraph(inlines) = &doc.blocks[0] else { panic!() };
            assert!(inline_depth(inlines) <= MAX_INLINE_NESTING + 1);
            assert!(!inline_text(inlines).trim_matches('*').is_empty());
        }

        for text in [
            format!("{}deep\n", "<details open>\n".repeat(300)),
            format!("{}deep\n", "<details>\n".repeat(20_000)),
            format!("> {}deep\n", "<details>\n> ".repeat(300)),
        ] {
            let doc = parse(&text);
            assert!(block_depth(&doc.blocks) <= MAX_NESTING + 2);
            assert!(format!("{:?}", doc.blocks).contains("deep"));
        }
    }

    #[test]
    fn deep_html_keeps_its_text() {
        let html = format!(
            "<h1>Top</h1>{}<p>inside</p><script>alert(1)</script>{}",
            "<div><blockquote>".repeat(2_000),
            "</blockquote></div>".repeat(2_000)
        );
        let doc = parse_html(&html, Path::new("/a/b.html"));
        let all = format!("{:?}", doc.blocks);
        assert_eq!(doc.headings[0].text, "Top");
        assert!(all.contains("inside") && !all.contains("alert(1)"));
        assert!(block_depth(&doc.blocks) <= MAX_NESTING + 2);
    }

    #[test]
    fn html_documents_keep_their_title() {
        let doc = parse_html(
            "<html><head><title>Hi &amp; bye</title><style>p{}</style></head><body><h1>Top</h1><p>x</p><script>alert(1)</script></body></html>",
            Path::new("/a/b.html"),
        );
        assert_eq!(doc.title.as_deref(), Some("Hi & bye"));
        assert_eq!(doc.headings[0].text, "Top");
        let all = format!("{:?}", doc.blocks);
        assert!(!all.contains("alert(1)"));
    }
}

#[cfg(test)]
mod bench {
    #[test]
    #[ignore]
    fn parse_big_file() {
        let path =
            std::env::var("MDOW_BENCH").unwrap_or_else(|_| "/tmp/mdow-fixture/big.md".into());
        let text = std::fs::read_to_string(&path).unwrap();
        let start = std::time::Instant::now();
        let doc = super::parse_markdown(&text, std::path::Path::new(&path));
        eprintln!(
            "parsed {} bytes into {} rows in {:?}",
            text.len(),
            doc.blocks.len(),
            start.elapsed()
        );
    }
}
