//! Blocks to Rune elements. Every text goes through [`Ctx::text`], which numbers it, so find can
//! address a match as (row, text, range): [`texts`] walks the blocks in the same order.

use super::inline::{Flat, InlineStyle, flatten};
use crate::app::App;
use crate::doc::{Align as CellAlign, Block, Image, ImageSrc, Inline, List, Part, Table};
use crate::highlight::{self, Tok};
use crate::media::{self, Asset, Media};
use crate::theme::{self, Palette};
use rune::{
    Align, Color, El, Family, Link, LinkPaint, Span, TextHighlight, TextStyle, col, el, icon, rich,
    row, text,
};
use rune_mermaid::{DiagramStyle, Hover};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

/// How a document is set: sizes in points, at the current zoom.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReadStyle {
    pub size: f32,
    pub body_family: &'static str,
    pub code_family: Family,
    pub line: f32,
    /// The text column's width.
    pub column: f32,
}

impl ReadStyle {
    pub fn code_size(&self) -> f32 {
        (self.size * 0.86).round()
    }
    pub fn block_spacing(&self) -> f32 {
        (self.size * 0.85).round()
    }
    pub fn body(&self, weight: f32) -> TextStyle {
        TextStyle {
            family: Family::Named(self.body_family),
            line_height: (self.size * self.line).round(),
            ..TextStyle::new(self.size, weight)
        }
    }
    pub fn code(&self, size: f32) -> TextStyle {
        TextStyle {
            family: self.code_family,
            line_height: (size * 1.18 * 1.2).round(),
            features: "'liga' 0, 'calt' 0",
            ..TextStyle::new(size, 400.0)
        }
    }
    pub fn heading_size(&self, level: u8) -> f32 {
        let scale = match level {
            1 => 2.0,
            2 => 1.45,
            3 => 1.2,
            4 => 1.06,
            _ => 1.0,
        };
        (self.size * scale).round()
    }
}

/// A find match inside one row: which of its texts, the byte range, and whether it's current.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub text: usize,
    pub range: Range<usize>,
    pub current: bool,
}

pub struct Ctx<'a> {
    pub p: &'a Palette,
    pub st: &'a ReadStyle,
    pub pane: u64,
    pub doc_path: &'a Path,
    pub media: &'a Media,
    pub hits: &'a [Hit],
    pub texts: Cell<usize>,
    /// The code block the pointer is over, for its copy button.
    pub copied: Option<usize>,
    /// The `<details>` the reader opened or closed.
    pub toggled: &'a HashSet<usize>,
    /// The row being built, and its pictures so far, numbered as [`crate::zoom::pictures`]
    /// numbers them.
    pub row: usize,
    pub pictures: &'a Cell<usize>,
    /// The picture in this row that's open large.
    pub zoomed: Option<usize>,
}

impl Ctx<'_> {
    fn skip_text(&self) {
        self.texts.set(self.texts.get() + 1);
    }

    fn inline_style(&self, size: f32, weight: f32) -> InlineStyle<'_> {
        InlineStyle { p: self.p, size, code_family_mono: true, base_weight: weight }
    }

    /// This text's find matches: (range, current).
    fn hits_for(&self, index: usize) -> Vec<(Range<usize>, bool)> {
        self.hits.iter().filter(|h| h.text == index).map(|h| (h.range.clone(), h.current)).collect()
    }

    /// A selectable text with its links, strikes and find highlights.
    pub fn text(&self, flat: Flat, style: TextStyle, color: Color) -> El {
        let index = self.texts.get();
        self.texts.set(index + 1);
        let hits = self.hits_for(index);
        self.text_el(flat, style, color, &hits)
    }

    fn text_el(
        &self,
        flat: Flat,
        style: TextStyle,
        color: Color,
        hits: &[(Range<usize>, bool)],
    ) -> El {
        let has_links = !flat.links.is_empty();
        let mut e = rich(flat.text, flat.spans).font(style).color(color).wrap();
        for (range, url) in flat.links {
            e = e.link(
                Link::new(range, url.clone())
                    .hover(LinkPaint::new().underline(self.p.accent))
                    .help(url),
            );
        }
        if has_links {
            let pane = self.pane;
            e = e
                .on_link(move |s: &mut App, id: &str, tx: &mut rune::Tx| s.open_link(pane, id, tx));
        }
        for r in flat.strikes {
            e = e.strike(r.start, r.end, None);
        }
        e = e.selectable(true).selection_color(self.p.selection);
        for r in flat.uncopied {
            e = e.uncopied(r);
        }
        let highlights: Vec<TextHighlight> = hits
            .iter()
            .map(|(range, current)| {
                let bg = if *current { self.p.find_current } else { self.p.find_match };
                let hl = TextHighlight::new(range.clone(), bg).pad(1.0);
                if *current { hl.key("find-current") } else { hl }
            })
            .collect();
        if highlights.is_empty() { e } else { e.text_highlights(highlights) }
    }

    fn inlines(&self, inlines: &[Inline], size: f32, weight: f32, color: Color, line: f32) -> El {
        let flat = flatten(inlines, &self.inline_style(size, weight));
        let style = TextStyle {
            family: Family::Named(self.st.body_family),
            line_height: line.round(),
            ..TextStyle::new(size, weight)
        };
        let typeset = flat.maths.iter().any(|(_, tex)| {
            let key = media::inline_math_key(tex, self.p.id, size);
            matches!(self.media.get(&key), Some(Asset::Ready(..)))
        });
        if typeset { self.flow(flat, style, color) } else { self.text(flat, style, color) }
    }

    /// Text with typeset inline formulas: its words and formulas flow and wrap together, each
    /// formula sitting on the text's baseline. It counts as one text for find, and copies as one.
    fn flow(&self, flat: Flat, style: TextStyle, color: Color) -> El {
        let index = self.texts.get();
        self.texts.set(index + 1);
        let hits = self.hits_for(index);
        let size = style.size;
        let line = if style.line_height > 0.0 { style.line_height } else { size * 1.25 };
        // From the bottom of a line's box up to its baseline.
        let baseline = (line - size) / 2.0 + size * 0.17;
        // Pieces: a word (with the space after it) or a formula.
        let mut pieces: Vec<(Range<usize>, Option<&str>)> = Vec::new();
        let mut at = 0;
        let text = &flat.text;
        let words = |from: usize, to: usize, pieces: &mut Vec<(Range<usize>, Option<&str>)>| {
            let mut start = from;
            for (i, c) in text[from..to].char_indices() {
                let i = from + i;
                if c.is_whitespace() {
                    let end = i + c.len_utf8();
                    pieces.push((start..end, None));
                    start = end;
                }
            }
            if start < to {
                pieces.push((start..to, None));
            }
        };
        for (range, tex) in &flat.maths {
            words(at, range.start, &mut pieces);
            pieces.push((range.clone(), Some(tex.as_str())));
            at = range.end;
        }
        words(at, text.len(), &mut pieces);

        let clip = |r: &Range<usize>, piece: &Range<usize>| -> Option<Range<usize>> {
            let start = r.start.max(piece.start);
            let end = r.end.min(piece.end);
            (start < end).then(|| start - piece.start..end - piece.start)
        };
        let mut row = row().w_full().flex_wrap().items_end();
        for (piece, tex) in pieces {
            if let Some(tex) = tex {
                let key = media::inline_math_key(tex, self.p.id, size);
                if let Some(Asset::Ready(image, [w, h])) = self.media.get(&key) {
                    let depth = self.media.depth(&key);
                    row = row.child(
                        el().size(*w, *h)
                            .pixels(image.pixels())
                            .offset(0.0, depth - baseline)
                            .label(tex.to_string()),
                    );
                    continue;
                }
            }
            let mut sub = Flat { text: text[piece.clone()].to_string(), ..Default::default() };
            for s in &flat.spans {
                if let Some(r) = clip(&(s.start as usize..s.end as usize), &piece) {
                    let mut s = s.clone();
                    (s.start, s.end) = (r.start as u32, r.end as u32);
                    sub.spans.push(s);
                }
            }
            for (r, url) in &flat.links {
                if let Some(r) = clip(r, &piece) {
                    sub.links.push((r, url.clone()));
                }
            }
            sub.strikes = flat.strikes.iter().filter_map(|r| clip(r, &piece)).collect();
            sub.uncopied = flat.uncopied.iter().filter_map(|r| clip(r, &piece)).collect();
            let piece_hits: Vec<(Range<usize>, bool)> =
                hits.iter().filter_map(|(r, cur)| clip(r, &piece).map(|r| (r, *cur))).collect();
            let word = sub.text.ends_with('\n');
            if word {
                sub.text.pop();
                let len = sub.text.len();
                for s in &mut sub.spans {
                    s.end = s.end.min(len as u32);
                }
                for (r, _) in &mut sub.links {
                    r.end = r.end.min(len);
                }
            }
            row = row.child(self.text_el(sub, style, color, &piece_hits));
            if word {
                // A line break: the rest starts on a new line.
                row = row.child(el().w_full().h(0.0));
            }
        }
        // Copy the words as the text they are, not as cells side by side.
        row.selection_copy(|sel| {
            Some(
                sel.texts()
                    .iter()
                    .filter(|t| t.is_selected())
                    .map(|t| t.text())
                    .collect::<String>(),
            )
        })
    }

    fn paragraph(&self, inlines: &[Inline], color: Color) -> El {
        self.inlines(inlines, self.st.size, 400.0, color, self.st.size * self.st.line)
    }

    pub fn block(&self, b: &Block, width: f32, color: Color, list_depth: usize) -> El {
        let p = self.p;
        let st = self.st;
        match b {
            Block::Heading { level, inlines, .. } => {
                let size = st.heading_size(*level);
                let weight = if *level <= 2 { 700.0 } else { 600.0 };
                let color = if *level == 6 { p.secondary } else { color };
                self.inlines(inlines, size, weight, color, size * 1.12 * 1.2)
            }
            Block::Paragraph(inlines) => self.paragraph(inlines, color),
            Block::Code(chunk) => self.code(
                chunk.text(),
                &chunk.source.lang,
                chunk.part,
                chunk.source.id,
                &chunk.source.text,
            ),
            Block::Mermaid(code) => match self.diagram(code, width) {
                Some(diagram) => {
                    self.skip_text();
                    diagram
                }
                None => self.code(code, "mermaid", Part::Whole, usize::MAX, code),
            },
            Block::Math(tex) => match self.media.get(&media::math_key(tex, p.id, st.size * 1.1)) {
                Some(Asset::Ready(image, size)) => {
                    self.skip_text();
                    let scaled = fit(*size, width);
                    row().w_full().justify_center().child(picture(image, scaled, width))
                }
                Some(Asset::Failed(_)) => self.code(tex, "latex", Part::Whole, usize::MAX, tex),
                _ => {
                    let flat = Flat { text: tex.trim().to_string(), ..Default::default() };
                    row().w_full().justify_center().child(self.text(
                        flat,
                        st.code(st.code_size()),
                        p.secondary,
                    ))
                }
            },
            Block::Quote(blocks) => {
                let inner = self.blocks(blocks, width - 21.0, p.secondary, list_depth);
                row()
                    .w_full()
                    .child(el().w(3.0).radius(1.5).fill(p.quote_bar))
                    .child(inner.pl(18.0).grow(1.0).min_w(0.0).py(2.0))
            }
            Block::Alert(kind, blocks) => {
                let (tint, label) = p.alert(*kind);
                let title = row()
                    .gap(6.0)
                    .center_y()
                    .child(icon(alert_icon(*kind), (st.size * 0.95).round()).color(tint))
                    .child(
                        text(label.to_uppercase())
                            .font(TextStyle {
                                tracking: 0.6,
                                ..theme::mono((st.size * 0.72).round(), 600.0)
                            })
                            .color(tint),
                    );
                let inner = self.blocks(blocks, width - 37.0, color, list_depth);
                row()
                    .w_full()
                    .radius(6.0)
                    .fill(tint.alpha(if p.dark { 0.09 } else { 0.06 }))
                    .child(el().w(3.0).corners([6.0, 0.0, 0.0, 6.0]).fill(tint))
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .pl(15.0)
                            .pr(16.0)
                            .py(12.0)
                            .gap(6.0)
                            .child(title)
                            .child(inner),
                    )
            }
            Block::List(list) => self.list(list, width, color, list_depth),
            Block::Definitions(defs) => {
                let indent = (st.size * 1.5).round();
                let mut c = col().w_full().gap(st.block_spacing());
                for def in defs {
                    let line = st.size * st.line;
                    let mut item = col().w_full().gap((st.size * 0.25).round());
                    item = item.child(self.inlines(&def.term, st.size, 600.0, color, line));
                    for details in &def.details {
                        let body = self.blocks(details, width - indent, color, list_depth);
                        item = item.child(col().w_full().pl(indent).child(body));
                    }
                    c = c.child(item);
                }
                c
            }
            Block::Details { id, open, summary, blocks } => {
                let shown = *open != self.toggled.contains(id);
                let line = (st.size * st.line).round();
                let indent = (st.size * 1.5).round();
                let chevron =
                    if shown { &crate::icons::CHEVRON_DOWN } else { &crate::icons::CHEVRON_RIGHT };
                let (pane, id) = (self.pane, *id);
                let head = row()
                    .w_full()
                    .items_start()
                    .cursor(rune::Cursor::Pointer)
                    .label(if shown { "Collapse" } else { "Expand" })
                    .on_press(move |s: &mut App| s.toggle_details(pane, id))
                    .child(
                        row()
                            .w(indent)
                            .h(line)
                            .center_y()
                            .child(icon(chevron, (st.size * 0.9).round()).color(p.secondary)),
                    )
                    .child(self.inlines(summary, st.size, 400.0, color, line).grow(1.0).min_w(0.0));
                let mut c = col().w_full().child(head);
                if shown {
                    let body = self.blocks(blocks, width - indent, color, list_depth);
                    c = c.child(col().w_full().pl(indent).pt(st.block_spacing()).child(body));
                } else {
                    // Hidden texts and pictures still count, so find's numbering matches `texts`
                    // and the pictures after these match `zoom::pictures`.
                    let mut hidden = Vec::new();
                    for b in blocks {
                        texts(b, &mut hidden, st, p);
                    }
                    self.texts.set(self.texts.get() + hidden.len());
                    let pictures = crate::zoom::pictures(b, self.toggled).len();
                    self.pictures.set(self.pictures.get() + pictures);
                }
                c
            }
            Block::Table(table) => self.table(table, width, color),
            Block::Images(images) => self.images(images, width),
            Block::Rule => el().w_full().h(1.0).fill(p.strong_line),
            Block::Footnotes(notes) => {
                let mut c =
                    col().w_full().gap(6.0).child(el().w_full().h(1.0).fill(p.line).mb(10.0));
                let small = (st.size * 0.86).round();
                for note in notes {
                    let st_small = ReadStyle { size: small, ..*st };
                    let ctx = Ctx { st: &st_small, ..self.reborrow() };
                    let body = ctx.blocks(&note.blocks, width - 28.0, p.secondary, list_depth);
                    self.texts.set(ctx.texts.get());
                    c = c.child(
                        row()
                            .key(format!("fn-{}-{}", self.pane, note.label))
                            .w_full()
                            .items_start()
                            .child(
                                text(format!("{}.", note.label))
                                    .font(theme::ui(small, 500.0))
                                    .color(p.tertiary)
                                    .w(28.0)
                                    .pt(2.0),
                            )
                            .child(body.grow(1.0).min_w(0.0))
                            .child(back_link(self.pane, &note.label, small, p)),
                    );
                }
                c
            }
        }
    }

    /// A Mermaid diagram drawn by Rune as shapes and labels that aren't selectable, so find and
    /// copying the whole document read its source; `None` for one Rune doesn't draw. Rows
    /// rebuild on every find keystroke, so the drawing is kept until its source or look changes.
    fn diagram(&self, code: &Arc<str>, width: f32) -> Option<El> {
        thread_local! {
            /// Versions that didn't draw, so a kept drawing is known to be one without rendering.
            static UNDRAWN: RefCell<HashSet<u64>> = RefCell::new(HashSet::new());
        }
        let style = diagram_style(self.p, self.st.size, width);
        let mut h = std::hash::DefaultHasher::new();
        (code, style, self.p.accent).hash(&mut h);
        let version = h.finish();
        if UNDRAWN.with_borrow(|u| u.contains(&version)) {
            return None;
        }
        // Split view draws the same block twice.
        let id = format!("diagram-{}-{:p}", self.pane, Arc::as_ptr(code));
        let mut drawn = true;
        let diagram = rune::memo(id, version, || {
            rune_mermaid::render_with_hover(code, &style, Hover::Edges, self.p.accent)
                .unwrap_or_else(|| {
                    drawn = false;
                    el()
                })
        });
        if !drawn {
            UNDRAWN.with_borrow_mut(|u| u.insert(version));
        }
        drawn.then_some(diagram)
    }

    fn reborrow(&self) -> Ctx<'_> {
        Ctx {
            p: self.p,
            st: self.st,
            pane: self.pane,
            doc_path: self.doc_path,
            media: self.media,
            hits: self.hits,
            texts: Cell::new(self.texts.get()),
            copied: self.copied,
            toggled: self.toggled,
            row: self.row,
            pictures: self.pictures,
            zoomed: self.zoomed,
        }
    }

    /// Blocks inside a quote, list item or footnote, spaced as at the top level.
    pub fn blocks(&self, blocks: &[Block], width: f32, color: Color, list_depth: usize) -> El {
        self.blocks_scaled(blocks, width, color, list_depth, 0.85)
    }

    /// `blocks`, with the gaps between them `scale` times the body size per unit.
    fn blocks_scaled(
        &self,
        blocks: &[Block],
        width: f32,
        color: Color,
        list_depth: usize,
        scale: f32,
    ) -> El {
        let gaps = crate::doc::gaps(blocks);
        let mut c = col().w_full().min_w(0.0);
        for (b, gap) in blocks.iter().zip(gaps) {
            let gap = (gap as f32 * self.st.size * scale).round();
            c = c.child(self.block(b, width, color, list_depth).mt(gap));
        }
        c
    }

    fn code(&self, code: &str, lang: &str, part: Part, id: usize, whole: &str) -> El {
        let p = self.p;
        let st = self.st;
        let size = st.code_size();
        let mut spans = Vec::new();
        if code.len() < 400_000 {
            for s in highlight::highlight(lang, code).iter() {
                if let Some(color) = p.syntax(s.tok) {
                    let mut span = Span::new(s.start as usize, s.end as usize).color(color);
                    if s.tok == Tok::Keyword {
                        span = span.weight(500.0);
                    }
                    spans.push(span);
                }
            }
        }
        let shown = if code.is_empty() { " ".to_string() } else { code.to_string() };
        let body =
            self.text(Flat { text: shown, spans, ..Default::default() }, st.code(size), p.text);
        let (top, bottom) = match part {
            Part::Whole => (true, true),
            Part::First => (true, false),
            Part::Middle => (false, false),
            Part::Last => (false, true),
        };
        let r = 8.0;
        let mut block = col()
            .w_full()
            .fill(p.well)
            .corners([
                if top { r } else { 0.0 },
                if top { r } else { 0.0 },
                if bottom { r } else { 0.0 },
                if bottom { r } else { 0.0 },
            ])
            .border_sides(
                [if top { 1.0 } else { 0.0 }, 1.0, if bottom { 1.0 } else { 0.0 }, 1.0],
                p.line,
            )
            .px(14.0)
            .pt(if top { 12.0 } else { 0.0 })
            .pb(if bottom { 12.0 } else { 0.0 })
            .scroll_x()
            .child(body);
        if top && id != usize::MAX {
            let label = crate::highlight::display_name(lang);
            let copied = self.copied == Some(id);
            let source = whole.to_string();
            let copy = row()
                .key(format!("copy-{}-{id}", self.pane))
                .gap(4.0)
                .center_y()
                .px(7.0)
                .h(22.0)
                .radius(5.0)
                .fill(p.elevated)
                .border(1.0, p.line)
                .hover(p.hover)
                .cursor(rune::Cursor::Pointer)
                .label("Copy code")
                .child(
                    icon(if copied { &crate::icons::CHECK } else { &crate::icons::COPY }, 13.0)
                        .color(p.secondary),
                )
                .child(
                    text(if copied { "Copied" } else { "Copy" })
                        .font(theme::ui(11.0, 500.0))
                        .color(p.secondary),
                )
                .on_press_tx(move |s: &mut App, tx: &mut rune::Tx| {
                    tx.copy(source.clone());
                    s.copied_code = Some((id, s.clock));
                    tx.wake_after(std::time::Duration::from_millis(1600));
                });
            let mut bar =
                row().absolute(0.0, 6.0).w_full().pr(8.0).justify_end_items().gap(8.0).center_y();
            if let Some(label) = label {
                bar = bar.child(
                    text(label)
                        .font(theme::mono(11.0, 500.0))
                        .color(p.tertiary)
                        .group_opacity(1.0, 0.0),
                );
            }
            bar = bar.child(copy.group_opacity(if copied { 1.0 } else { 0.0 }, 1.0));
            let whole_code = whole.to_string();
            block = block.hover_group().child(bar).on_secondary_press(
                move |s: &mut App, press, tx: &mut rune::Tx| {
                    s.reader_menu(Some(whole_code.clone()), press, tx)
                },
            );
        }
        block
    }

    fn list(&self, list: &List, width: f32, color: Color, depth: usize) -> El {
        let p = self.p;
        let st = self.st;
        // Bullets and numbers share one gutter, so every list's text starts at the same place;
        // a number too wide for it hangs out to the left, as a browser's list marker does.
        let marker_w = (st.size * 1.4).round();
        let gap = if list.tight { (st.size * 0.25).round() } else { st.block_spacing() };
        let mut c = col().w_full().gap(gap);
        let bullets = ["•", "◦", "▪"];
        for (i, item) in list.items.iter().enumerate() {
            let marker: El = match item.task {
                Some(done) => {
                    let size = (st.size * 0.95).round();
                    let mut b = el().size(size, size).radius(4.0).center();
                    b = if done {
                        b.fill(p.accent)
                            .child(icon(&crate::icons::CHECK, size - 3.0).color(Color::WHITE))
                    } else {
                        b.border(1.5, p.tertiary)
                    };
                    row().w(marker_w).h((st.size * st.line).round()).center_y().child(b)
                }
                None if list.ordered => row().w(marker_w).justify_end().pr(6.0).child(
                    text(format!("{}.", list.start + i))
                        .font(TextStyle { features: "'tnum' 1", ..st.body(400.0) })
                        .color(p.secondary),
                ),
                None => text(bullets[depth.min(2)])
                    .font(st.body(400.0))
                    .color(p.secondary)
                    .w(marker_w)
                    .align(Align::Center),
            };
            let scale = if list.tight { 0.25 } else { 0.85 };
            let body = self.blocks_scaled(&item.blocks, width - marker_w, color, depth + 1, scale);
            c = c
                .child(row().w_full().items_start().child(marker).child(body.grow(1.0).min_w(0.0)));
        }
        c
    }

    fn table(&self, table: &Table, width: f32, color: Color) -> El {
        let p = self.p;
        let st = self.st;
        let columns = table_columns(table);
        let line = (st.size * (st.line - 0.12).max(1.1 * 1.2)).round();
        let font = |weight: f32| TextStyle {
            family: Family::Named(st.body_family),
            line_height: line,
            ..TextStyle::new(st.size, weight)
        };
        let pad =
            |i: usize| if i == 0 { 2.0 } else { 10.0 } + if i + 1 == columns { 2.0 } else { 10.0 };
        // Each column's min- and max-content width, as a browser's automatic table layout reads
        // them. A long unbreakable run (a URL) counts for at most `MIN_CAP` and breaks anywhere.
        let min_cap = (st.size * 12.0).round();
        let mut min = vec![0.0f32; columns];
        let mut max = vec![0.0f32; columns];
        let head = std::iter::once(&table.head).filter(|h| !h.is_empty()).map(|r| (r, 600.0));
        for (r, weight) in head.chain(table.rows.iter().map(|r| (r, 400.0))) {
            for (i, cell) in r.iter().enumerate().take(columns) {
                let flat = flatten(cell, &self.inline_style(st.size, weight));
                let (lo, hi) = rune::text::content_widths(&flat.text, &flat.spans, font(weight));
                min[i] = min[i].max(lo.min(min_cap).ceil());
                max[i] = max[i].max(hi.ceil());
            }
        }
        for i in 0..columns {
            max[i] = max[i].max(min[i]) + pad(i);
            min[i] += pad(i);
        }
        let widths = column_widths(&min, &max, width);
        let cell = |ctx: &Ctx, inlines: &[Inline], i: usize, header: bool| -> El {
            let weight = if header { 600.0 } else { 400.0 };
            let t = ctx.inlines(inlines, st.size, weight, color, line);
            let align = match table.aligns.get(i).copied().unwrap_or(CellAlign::None) {
                CellAlign::Center => Align::Center,
                CellAlign::Right => Align::End,
                _ => Align::Start,
            };
            col()
                .w(widths[i])
                .py(7.0)
                .pl(if i == 0 { 2.0 } else { 10.0 })
                .pr(if i + 1 == columns { 2.0 } else { 10.0 })
                .child(t.w_full().align(align).wrap_anywhere())
        };
        let total: f32 = widths.iter().sum();
        let mut c = col().w(total);
        if !table.head.is_empty() {
            let mut r = row().w_full().border_sides([0.0, 0.0, 1.0, 0.0], p.strong_line);
            for i in 0..columns {
                let empty = Vec::new();
                r = r.child(cell(self, table.head.get(i).unwrap_or(&empty), i, true));
            }
            c = c.child(r);
        }
        let n = table.rows.len();
        for (ri, cells) in table.rows.iter().enumerate() {
            let mut r = row().w_full();
            if ri + 1 < n {
                r = r.border_sides([0.0, 0.0, 0.5, 0.0], p.line);
            }
            for i in 0..columns {
                let empty = Vec::new();
                r = r.child(cell(self, cells.get(i).unwrap_or(&empty), i, false));
            }
            c = c.child(r);
        }
        // A table whose columns can't narrow enough scrolls sideways inside the text column.
        if total > width + 0.5 { row().w_full().scroll_x().child(c) } else { c }
    }

    fn images(&self, images: &[Image], width: f32) -> El {
        let p = self.p;
        let single = images.len() == 1;
        let mut r = row().w_full().flex_wrap().gap(6.0).items_end();
        if single {
            r = r.justify_center();
        }
        for image in images {
            let index = self.pictures.get();
            self.pictures.set(index + 1);
            let key = media::image_key(&image.src);
            let mut e = match (self.media.get(&key), &image.src) {
                (Some(Asset::Ready(img, size)), _) if size[0] > 0.0 && image.link.is_none() => {
                    self.zoomable(img, fit(*size, width), &image.alt, index)
                }
                (Some(Asset::Ready(img, size)), _) if size[0] > 0.0 => {
                    picture(img, fit(*size, width), width)
                }
                (Some(Asset::Failed(_)), _) | (_, ImageSrc::Missing) => {
                    let name = match &image.src {
                        ImageSrc::File(path) => crate::doc::file_name(&path.to_string_lossy()),
                        ImageSrc::Remote(url) => crate::doc::file_name(url),
                        ImageSrc::Missing => String::new(),
                    };
                    let label = [image.alt.trim(), name.as_str(), "Image"]
                        .into_iter()
                        .find(|l| !l.is_empty())
                        .unwrap_or_default()
                        .to_string();
                    row()
                        .gap(6.0)
                        .center_y()
                        .max_w(width)
                        .px(10.0)
                        .h(30.0)
                        .radius(6.0)
                        .fill(p.well)
                        .border(1.0, p.line)
                        .label(format!("Missing image: {label}"))
                        .child(icon(&crate::icons::IMAGE_MISSING, 15.0).color(p.tertiary))
                        .child(
                            text(label)
                                .font(theme::ui(12.0, 500.0))
                                .color(p.secondary)
                                .truncate()
                                .min_w(0.0),
                        )
                }
                _ => el().size(if single { 160.0 } else { 80.0 }, 20.0).radius(4.0).fill(p.well),
            };
            if let Some(link) = image.link.clone() {
                let pane = self.pane;
                e = e.cursor(rune::Cursor::Pointer).help(link.clone()).on_press_tx(
                    move |s: &mut App, tx: &mut rune::Tx| s.open_link(pane, &link, tx),
                );
            }
            r = r.child(e);
        }
        r
    }

    /// A picture that opens large when clicked. While it's open its place stays empty: it has
    /// flown into the preview, and it flies back as the preview closes.
    fn zoomable(&self, image: &rune::Image, size: [f32; 2], alt: &str, index: usize) -> El {
        let z = crate::zoom::Zoomed { pane: self.pane, row: self.row, index };
        let id = z.id();
        if self.zoomed == Some(index) {
            return el().key(format!("{id}-open")).size(size[0].max(1.0), size[1].max(1.0));
        }
        let label = if alt.trim().is_empty() { "Image" } else { alt };
        picture(image, size, size[0])
            .key(id.clone())
            .matched(id)
            .role("button")
            .label(label.to_string())
            .cursor(rune::Cursor::Pointer)
            .on_press_tx(move |s: &mut App, tx: &mut rune::Tx| s.open_picture(z, tx))
    }
}

trait ElExt {
    fn justify_end_items(self) -> Self;
}

impl ElExt for El {
    fn justify_end_items(self) -> Self {
        self.justify_end()
    }
}

/// A table's column widths in `width` points, from each column's min- and max-content widths.
/// When every column fits on one line it gets that; when even the min-content widths don't fit,
/// it gets those and the table scrolls. Otherwise columns that fit in an even share keep their
/// line, and the rest share what's left as CSS's automatic table layout does: each gets room in
/// proportion to how much more than its min-content width it wants.
fn column_widths(min: &[f32], max: &[f32], width: f32) -> Vec<f32> {
    let (lo, hi): (f32, f32) = (min.iter().sum(), max.iter().sum());
    if hi <= width {
        return max.to_vec();
    }
    if lo >= width {
        return min.to_vec();
    }
    let even = width / min.len() as f32;
    let mut keep: Vec<bool> = max.iter().map(|m| *m <= even).collect();
    let kept = |keep: &[bool]| -> (f32, f32, f32) {
        let mut sums = (0.0, 0.0, 0.0);
        for (i, k) in keep.iter().enumerate() {
            if *k {
                sums.0 += max[i];
            } else {
                sums.1 += min[i];
                sums.2 += max[i];
            }
        }
        sums
    };
    let (mut fixed, mut lo, mut hi) = kept(&keep);
    if fixed + lo >= width || hi <= lo {
        keep.fill(false);
        (fixed, lo, hi) = kept(&keep);
    }
    let share = (width - fixed - lo) / (hi - lo);
    (0..min.len())
        .map(|i| if keep[i] { max[i] } else { (min[i] + (max[i] - min[i]) * share).floor() })
        .collect()
}

/// `size` scaled down to fit `width`, keeping its shape.
fn fit(size: [f32; 2], width: f32) -> [f32; 2] {
    if size[0] <= width || size[0] <= 0.0 { size } else { [width, size[1] * width / size[0]] }
}

fn picture(image: &rune::Image, size: [f32; 2], width: f32) -> El {
    let [w, h] = fit(size, width);
    el().size(w.max(1.0), h.max(1.0)).radius(2.0).pixels(image.pixels())
}

/// Mermaid colours from the Mdow palette: nodes on the well of code blocks, lines in secondary
/// ink, labels in the text colour, groups and notes a step lighter. Labels set a little smaller
/// than the body text, and the diagram shrinks as far as it must to fit `width`.
pub fn diagram_style(p: &Palette, size: f32, width: f32) -> DiagramStyle {
    let label = (size * 0.82).round();
    let border = p.strong_line.alpha(1.0).mix(p.paper, 0.75);
    let mut s = DiagramStyle::neutral(p.dark).min_scale(0.0);
    s.text = p.text;
    s.muted = p.secondary;
    s.surface = p.paper;
    s.surface_border = p.line;
    s.node_fill = p.well;
    s.node_border = border;
    s.line = p.secondary;
    s.cluster_fill = p.well.mix(p.paper, 0.5);
    s.note_fill = p.well.mix(p.paper, 0.5);
    s.note_border = border;
    s.font = theme::ui(label, 400.0).lh((label * 1.38).round());
    s.max_width = width;
    s
}

/// The texts of a block in the order [`Ctx::block`] draws them, for find. Closed details count
/// theirs too, so find reaches them.
pub fn texts(b: &Block, out: &mut Vec<String>, st: &ReadStyle, p: &Palette) {
    walk_texts(b, out, &mut Vec::new(), st, p);
}

/// The `<details>` in `b` around its text number `text`, each with whether the document has it
/// open: the ones to open to show a find match there.
pub fn details_around(b: &Block, text: usize, st: &ReadStyle, p: &Palette) -> Vec<(usize, bool)> {
    let mut details = Vec::new();
    walk_texts(b, &mut Vec::new(), &mut details, st, p);
    details
        .into_iter()
        .filter(|(_, _, r)| r.contains(&text))
        .map(|(id, open, _)| (id, open))
        .collect()
}

/// [`texts`], noting each `<details>`'s id, starting state and the texts inside it.
fn walk_texts(
    b: &Block,
    out: &mut Vec<String>,
    details: &mut Vec<(usize, bool, Range<usize>)>,
    st: &ReadStyle,
    p: &Palette,
) {
    let flat = |inlines: &[Inline]| {
        flatten(
            inlines,
            &InlineStyle { p, size: st.size, code_family_mono: true, base_weight: 400.0 },
        )
        .text
    };
    match b {
        Block::Heading { inlines, .. } | Block::Paragraph(inlines) => out.push(flat(inlines)),
        Block::Code(chunk) => out.push(chunk.text().to_string()),
        Block::Mermaid(code) => out.push(code.to_string()),
        Block::Math(tex) => out.push(tex.trim().to_string()),
        Block::Quote(blocks) | Block::Alert(_, blocks) => {
            for b in blocks {
                walk_texts(b, out, details, st, p);
            }
        }
        Block::List(list) => {
            for item in &list.items {
                for b in &item.blocks {
                    walk_texts(b, out, details, st, p);
                }
            }
        }
        Block::Table(table) => {
            let columns = table_columns(table);
            for r in std::iter::once(&table.head).filter(|h| !h.is_empty()).chain(table.rows.iter())
            {
                for i in 0..columns {
                    out.push(r.get(i).map(|c| flat(c)).unwrap_or_default());
                }
            }
        }
        Block::Definitions(defs) => {
            for def in defs {
                out.push(flat(&def.term));
                for b in def.details.iter().flatten() {
                    walk_texts(b, out, details, st, p);
                }
            }
        }
        Block::Details { id, open, summary, blocks } => {
            out.push(flat(summary));
            let start = out.len();
            for b in blocks {
                walk_texts(b, out, details, st, p);
            }
            details.push((*id, *open, start..out.len()));
        }
        Block::Images(_) | Block::Rule => {}
        Block::Footnotes(notes) => {
            for note in notes {
                for b in &note.blocks {
                    walk_texts(b, out, details, st, p);
                }
            }
        }
    }
}

fn table_columns(table: &Table) -> usize {
    table
        .aligns
        .len()
        .max(table.head.len())
        .max(table.rows.iter().map(|r| r.len()).max().unwrap_or(0))
        .max(1)
}

fn alert_icon(kind: crate::doc::AlertKind) -> &'static rune::Icon {
    use crate::doc::AlertKind::*;
    match kind {
        Note => &crate::icons::ALERT_NOTE,
        Tip => &crate::icons::ALERT_TIP,
        Important => &crate::icons::ALERT_IMPORTANT,
        Warning => &crate::icons::ALERT_WARNING,
        Caution => &crate::icons::ALERT_CAUTION,
    }
}

/// The ↩ after a footnote, back to where it's referenced.
fn back_link(pane: u64, label: &str, size: f32, p: &Palette) -> El {
    let id = format!("#fnref-{label}");
    rich("↩", vec![Span::new(0, "↩".len()).color(p.accent)])
        .font(theme::ui(size, 500.0))
        .link(Link::new(0.."↩".len(), id).hover(LinkPaint::new().underline(p.accent)))
        .on_link(move |s: &mut App, id: &str, tx: &mut rune::Tx| s.open_link(pane, id, tx))
        .label("Back to reference")
        .pl(6.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_reaches_into_closed_details() {
        let doc = crate::doc::parse_markdown(
            "<details>\n<summary>Outer</summary>\n\nfirst\n\n<details open><summary>Inner</summary>needle</details>\n\n</details>\n",
            Path::new("/a.md"),
        );
        let p = Palette::get(false);
        let st = ReadStyle {
            size: 16.0,
            body_family: "Body",
            code_family: Family::Mono,
            line: 1.5,
            column: 600.0,
        };
        let mut found = Vec::new();
        texts(&doc.blocks[0], &mut found, &st, &p);
        assert_eq!(found, ["Outer", "first", "Inner", "needle"]);
        assert_eq!(details_around(&doc.blocks[0], 3, &st, &p), [(2, true), (1, false)]);
        assert_eq!(details_around(&doc.blocks[0], 0, &st, &p), []);

        // Thousands of unclosed details nest only so deep, so walking them can't overflow.
        let deep = format!("{}needle\n", "<details>\n".repeat(20_000));
        let doc = crate::doc::parse_markdown(&deep, Path::new("/a.md"));
        let mut found = Vec::new();
        for b in &doc.blocks {
            texts(b, &mut found, &st, &p);
        }
        assert!(found.iter().any(|t| t.contains("needle")));
    }

    #[test]
    fn table_columns_take_their_content_width() {
        // Room for everything: each column as wide as its content on one line.
        assert_eq!(column_widths(&[40.0, 60.0], &[80.0, 100.0], 400.0), [80.0, 100.0]);
        // Too narrow even for the longest words: the table keeps them and scrolls.
        assert_eq!(column_widths(&[300.0, 300.0], &[900.0, 400.0], 500.0), [300.0, 300.0]);
        // In between: the short column keeps its line and the prose column wraps in the rest.
        assert_eq!(column_widths(&[50.0, 100.0], &[60.0, 1000.0], 500.0), [60.0, 440.0]);
        // Long columns share by how much more they want.
        let w = column_widths(&[100.0, 100.0], &[300.0, 700.0], 500.0);
        assert!(w.iter().sum::<f32>() <= 500.0 && w[1] > w[0] && w[0] > 100.0, "{w:?}");
    }
}
