//! Blocks to Rune elements. Every text goes through [`Ctx::text`], which numbers it, so find can
//! address a match as (row, text, range): [`texts`] walks the blocks in the same order.

use super::inline::{Flat, InlineStyle, flatten, plain};
use crate::app::App;
use crate::doc::{Block, Image, ImageSrc, Inline, List, Part};
use crate::highlight::{self, Tok};
use crate::media::{self, Asset, Media};
use crate::theme::{self, Palette};
use rune::{
    Align, Color, El, Family, InlineImage, Link, LinkPaint, Span, TextHighlight, TextStyle, col,
    el, icon, rich, row, text,
};
use std::cell::Cell;
use std::collections::HashSet;
use std::ops::Range;
use std::path::Path;

pub const CODE_STRIP: f32 = 32.0;
const COPY_HEIGHT: f32 = 24.0;

pub const BLOCK_GAP: f32 = 0.8;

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
        (self.size * BLOCK_GAP).round()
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
    pub fn heading_line(&self, level: u8) -> f32 {
        let leading = match level {
            1 => 1.18,
            2 => 1.28,
            _ => 1.344,
        };
        (self.fitted_heading_size(level) * leading).round()
    }
    pub fn table_line(&self) -> f32 {
        (self.size * (self.line - 0.12).max(1.1 * 1.2)).round()
    }
    pub fn fitted_heading_size(&self, level: u8) -> f32 {
        self.heading_size(level).min((self.column / 7.0).round()).max(self.size)
    }
    /// The size display math is typeset at.
    pub fn math_size(&self) -> f32 {
        self.size * 1.1
    }
    /// How footnotes are set: smaller than the body.
    pub fn footnotes(&self) -> ReadStyle {
        ReadStyle { size: (self.size * 0.86).round(), ..*self }
    }
}

/// Something the reader draws from [`Media`]: a picture, or a formula at the size it's set at.
#[derive(Clone, Debug, PartialEq)]
pub enum Wanted {
    Image(ImageSrc),
    Math(String, f32),
    InlineMath(String, f32),
}

impl Wanted {
    /// Its key in [`Media`], in palette `palette`.
    pub fn key(&self, palette: u32) -> String {
        match self {
            Wanted::Image(src) => media::image_key(src),
            Wanted::Math(tex, size) => media::math_key(tex, palette, *size),
            Wanted::InlineMath(tex, size) => media::inline_math_key(tex, palette, *size),
        }
    }
}

/// Everything `b` draws from [`Media`], at the sizes [`Ctx::block`] draws it. What's inside a
/// closed `<details>` counts too, so it's ready when it opens.
pub fn wanted(b: &Block, st: &ReadStyle, out: &mut Vec<Wanted>) {
    fn inline(list: &[Inline], size: f32, out: &mut Vec<Wanted>) {
        for i in list {
            match i {
                Inline::Math(tex) => out.push(Wanted::InlineMath(tex.clone(), size)),
                Inline::Image { src, .. } => out.push(Wanted::Image(src.clone())),
                _ => inline(i.children(), size, out),
            }
        }
    }
    match b {
        Block::Heading { level, inlines, .. } => inline(inlines, st.heading_size(*level), out),
        Block::Math(tex) => out.push(Wanted::Math(tex.clone(), st.math_size())),
        Block::Images(images) => out.extend(images.iter().map(|i| Wanted::Image(i.src.clone()))),
        Block::Footnotes(_) => {
            let small = st.footnotes();
            b.children().flatten().for_each(|b| wanted(b, &small, out));
        }
        _ => {
            b.inlines().for_each(|i| inline(i, st.size, out));
            b.children().flatten().for_each(|b| wanted(b, st, out));
        }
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

    pub(super) fn inline_style(&self, size: f32, weight: f32) -> InlineStyle<'_> {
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
        let images = self.inline_images(&flat, style);
        let mut e = rich(flat.text, flat.spans).font(style).color(color).wrap();
        for (range, _, image) in images {
            e = e.inline_image(range, image);
        }
        for (range, url) in flat.links {
            e = e.link(
                Link::new(range, url.clone())
                    .hover(LinkPaint::new().underline(self.p.accent_text))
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
        e = e.span_radius(self.p.r(4.0)).span_styles(
            flat.raised
                .into_iter()
                .map(|(r, by)| rune::text::SpanStyle::new(r.start, r.end).baseline_offset(by)),
        );
        e = e.selectable(true).selection_color(self.p.selection);
        for r in flat.uncopied {
            e = e.uncopied(r);
        }
        let highlights: Vec<TextHighlight> = hits
            .iter()
            .map(|(range, current)| {
                let (bg, ink) = if *current {
                    (self.p.find_current, self.p.on_find_current)
                } else {
                    (self.p.find_match, self.p.text)
                };
                let hl =
                    TextHighlight::new(range.clone(), bg).color(ink).pad(1.0).radius(self.p.r(4.0));
                if *current { hl.key("find-current") } else { hl }
            })
            .collect();
        if highlights.is_empty() { e } else { e.text_highlights(highlights) }
    }

    /// The typeset formulas and loaded pictures in `flat`, each with its width: they stand on
    /// the baseline in place of their text, which selection, copy and find still see.
    pub(super) fn inline_images(
        &self,
        flat: &Flat,
        style: TextStyle,
    ) -> Vec<(Range<usize>, f32, InlineImage)> {
        let mut out = Vec::new();
        for (range, tex) in &flat.maths {
            let set = flat.math_size.unwrap_or(style.size);
            let (key, asset) =
                self.media.formula(|p| media::inline_math_key(tex, p, set), self.p.id);
            if let Some(Asset::Ready(image, [w, h])) = asset {
                let scale = style.size / set;
                let (w, h, depth) = (w * scale, h * scale, self.media.depth(&key) * scale);
                let image = InlineImage::new(image.pixels().clone(), w, h - depth, depth);
                out.push((range.clone(), w, image.label(tex.as_str())));
            }
        }
        for (range, src) in &flat.images {
            if let Some(Asset::Ready(image, size)) = self.media.get(&media::image_key(src))
                && size[0] > 0.0
            {
                let [w, h] = inline_size(*size, style.line_height, self.st.column);
                let alt = flat.text[range.clone()].to_string();
                let image = InlineImage::new(image.pixels().clone(), w, h, 0.0).label(alt);
                out.push((range.clone(), w, image));
            }
        }
        out
    }

    pub(super) fn inlines(
        &self,
        inlines: &[Inline],
        size: f32,
        weight: f32,
        color: Color,
        line: f32,
    ) -> El {
        let flat = flatten(inlines, &self.inline_style(size, weight));
        let style = TextStyle {
            family: Family::Named(self.st.body_family),
            line_height: line.round(),
            ..TextStyle::new(size, weight)
        };
        self.text(flat, style, color)
    }

    fn paragraph(&self, inlines: &[Inline], color: Color) -> El {
        self.inlines(inlines, self.st.size, 400.0, color, self.st.size * self.st.line)
    }

    pub fn block(&self, b: &Block, width: f32, color: Color, list_depth: usize) -> El {
        let p = self.p;
        let st = self.st;
        match b {
            Block::Heading { level, inlines, .. } => {
                let size = st.fitted_heading_size(*level);
                let weight = if *level <= 2 { 700.0 } else { 600.0 };
                let color = if *level == 6 { p.secondary } else { color };
                let mut flat = flatten(inlines, &self.inline_style(size, weight));
                flat.math_size = Some(st.heading_size(*level));
                let style = TextStyle {
                    family: Family::Named(st.body_family),
                    line_height: st.heading_line(*level),
                    ..TextStyle::new(size, weight)
                };
                self.text(flat, style, color).role("heading").level(*level as u32)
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
            Block::Math(tex) => {
                match self.media.formula(|p| media::math_key(tex, p, st.math_size()), p.id).1 {
                    Some(Asset::Ready(image, size)) => {
                        self.skip_text();
                        let scaled = fit(*size, width);
                        row().w_full().justify_center().child(
                            picture(image, scaled, width, p)
                                .role("img")
                                .label(tex.trim().to_string()),
                        )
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
                }
            }
            Block::Quote(blocks) => {
                let inner = self.blocks(blocks, width - 18.0, p.secondary, list_depth);
                row()
                    .role("blockquote")
                    .w_full()
                    .child(el().w(3.0).radius(p.r(1.5)).fill(p.quote_bar))
                    .child(inner.pl(15.0).grow(1.0).min_w(0.0).py(2.0))
            }
            Block::Alert(kind, title, blocks) => {
                let (tint, label) = p.alert(*kind);
                let icon_only = title.as_deref().filter(|t| crate::doc::is_icon(t));
                let named = title.as_deref().filter(|t| !t.is_empty() && icon_only.is_none());
                let shown = named.map_or_else(|| label.to_uppercase(), str::to_string);
                let title = row()
                    .gap(6.0)
                    .center_y()
                    .child(icon(alert_icon(*kind), (st.size * 0.95).round()).color(tint))
                    .child(
                        text(shown)
                            .font(TextStyle {
                                tracking: 0.6,
                                ..theme::ui((st.size * 0.72).round().max(11.0), 600.0)
                            })
                            .color(tint),
                    );
                let line = (st.size * st.line).round();
                let emoji = icon_only.filter(|t| *t != "•");
                let gutter = if emoji.is_some() { (st.size * 1.75).round() } else { 0.0 };
                let inner = self.blocks(blocks, width - 37.0 - gutter, color, list_depth);
                let inner =
                    match emoji {
                        Some(emoji) => row()
                            .w_full()
                            .items_start()
                            .child(row().w(gutter).h(line).center_y().child(
                                text(emoji.to_string()).font(theme::ui(st.size * 1.1, 400.0)),
                            ))
                            .child(inner.grow(1.0).min_w(0.0)),
                        None => inner,
                    };
                row()
                    .role("note")
                    .label(label)
                    .w_full()
                    .radius(p.r(6.0))
                    .clip_rounded(p.r(6.0))
                    .fill(tint.alpha(if p.dark { 0.09 } else { 0.06 }))
                    .child(el().w(3.0).fill(tint))
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .pl(15.0)
                            .pr(16.0)
                            .py(12.0)
                            .gap(6.0)
                            .children(icon_only.is_none().then_some(title))
                            .child(inner),
                    )
            }
            Block::List(list) => self.list(list, width, color, list_depth),
            Block::Definitions(defs) => {
                let indent = (st.size * 1.4).round();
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
                    .radius(p.r(4.0))
                    .hover(p.hover)
                    .press(p.selected)
                    .cursor(rune::Cursor::Pointer)
                    .child(
                        row()
                            .w(indent)
                            .h(line)
                            .center_y()
                            .child(icon(chevron, (st.size * 0.9).round()).color(p.secondary)),
                    )
                    .child(self.inlines(summary, st.size, 400.0, color, line).grow(1.0).min_w(0.0));
                let key = format!("details-{pane}-{id}");
                let details = rune_kit::headless::Disclosure::new(key.clone(), shown)
                    .trigger_key(key.clone())
                    .label(plain(summary))
                    .trigger(head)
                    .content_with(|| {
                        let body = self.blocks(blocks, width - indent, color, list_depth);
                        col().w_full().pl(indent).pt(st.block_spacing()).child(body)
                    })
                    .on_toggle(move |s: &mut App| s.toggle_details(pane, id))
                    .build()
                    .key(format!("{key}-group"))
                    .w_full();
                if !shown {
                    // Hidden texts and pictures still count, so find's numbering matches `texts`
                    // and the pictures after these match `zoom::pictures`.
                    let mut hidden = Vec::new();
                    for b in blocks {
                        texts(b, &mut hidden);
                    }
                    self.texts.set(self.texts.get() + hidden.len());
                    let pictures = crate::zoom::pictures(b, self.toggled).len();
                    self.pictures.set(self.pictures.get() + pictures);
                }
                details
            }
            Block::Table(table) => self.table(table, width, color),
            Block::Images(images) => self.images(images, width),
            Block::Rule => el().w_full().h(1.0).fill(p.strong_line),
            Block::Footnotes(notes) => {
                let mut c =
                    col().w_full().gap(6.0).child(el().w_full().h(1.0).fill(p.line).mb(10.0));
                let st_small = st.footnotes();
                let line = (st_small.size * st_small.line).round();
                for note in notes {
                    let ctx = Ctx { st: &st_small, ..self.reborrow() };
                    let body = ctx.blocks(&note.blocks, width - 56.0, p.secondary, list_depth);
                    self.texts.set(ctx.texts.get());
                    c = c.child(
                        row()
                            .key(format!("fn-{}-{}", self.pane, note.label))
                            .w_full()
                            .items_start()
                            .child(
                                text(format!("{}.", note.label))
                                    .font(TextStyle {
                                        features: "'tnum' 1",
                                        ..st_small.body(400.0)
                                    })
                                    .color(p.tertiary)
                                    .w(28.0),
                            )
                            .child(body.grow(1.0).min_w(0.0))
                            .child(back_link(self.pane, &note.label, st_small.size, line, p)),
                    );
                }
                c
            }
        }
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
        self.blocks_scaled(blocks, width, color, list_depth, BLOCK_GAP)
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
            for s in highlight::highlight(lang, code) {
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
        let r = p.r(8.0);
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
            );
        let mut lines = row()
            .w_full()
            .px(14.0)
            .pt(if top { 12.0 } else { 0.0 })
            .pb(if bottom { 12.0 } else { 0.0 })
            .scroll_x()
            .child(body);
        if top && id != usize::MAX {
            let label = crate::highlight::display_name(lang);
            let inset = if label.is_some() { (CODE_STRIP - COPY_HEIGHT) / 2.0 } else { 6.0 };
            if let Some(label) = label {
                lines = lines.pt(0.0);
                block = block.child(
                    row()
                        .w_full()
                        .h(CODE_STRIP)
                        .px(14.0)
                        .center_y()
                        .child(text(label).font(theme::mono(11.0, 500.0)).color(p.tertiary)),
                );
            }
            let whole_code = whole.to_string();
            block = block
                .hover_group()
                .child(lines)
                .child(
                    row()
                        .absolute(0.0, inset)
                        .w_full()
                        .pr(8.0)
                        .justify_end()
                        .child(self.copy_button(id, whole)),
                )
                .on_secondary_press(move |s: &mut App, press, tx: &mut rune::Tx| {
                    s.reader_menu(Some(whole_code.clone()), press, tx)
                });
        } else {
            block = block.child(lines);
        }
        block
    }

    fn copy_button(&self, id: usize, source: &str) -> El {
        let p = self.p;
        let copied = self.copied == Some(id);
        rune_kit::CopyButton::new(source)
            .show_label(true)
            .variant(rune_kit::ButtonVariant::GhostMuted)
            .control_size(rune_kit::ControlSize::Small)
            .copied(copied)
            .copied_color(p.secondary)
            .on_copy(move |s: &mut App, tx: &mut rune::Tx| {
                s.copied_code = id;
                s.copy.trigger_tx(rune_kit::CopyButton::DEFAULT_DURATION, tx);
            })
            .build(&p.kit())
            .key(format!("copy-{}-{id}", self.pane))
            .label("Copy Code")
            .px(0.0)
            .center()
            .size(70.0, COPY_HEIGHT)
            .radius(p.r(3.0))
            .fill(p.elevated)
            .border(1.0, p.line)
            .group_opacity(if copied { 1.0 } else { 0.0 }, 1.0)
    }

    fn list(&self, list: &List, width: f32, color: Color, depth: usize) -> El {
        let p = self.p;
        let st = self.st;
        // Bullets and numbers share one gutter, so every list's text starts at the same place;
        // a number too wide for it hangs out to the left, as a browser's list marker does.
        let marker_w = (st.size * 1.4).round();
        let gap = if list.tight { (st.size * 0.25).round() } else { st.block_spacing() };
        let mut c = col().role("list").w_full().gap(gap);
        if list.ordered {
            c = c.list_start(list.start as u64);
        }
        let bullets = ["•", "◦", "▪"];
        for (i, item) in list.items.iter().enumerate() {
            let marker: El = match item.task {
                Some(done) => {
                    let size = (st.size * 0.95).round();
                    let mut b = el().size(size, size).radius(p.r(4.0)).center();
                    b = b.role("img").label(if done { "Done" } else { "Not done" });
                    b = if done {
                        b.fill(p.accent)
                            .child(icon(&crate::icons::CHECK, size - 3.0).color(p.on_accent))
                    } else {
                        b.border(1.5, p.tertiary)
                    };
                    row().w(marker_w).h((st.size * st.line).round()).center_y().child(b)
                }
                None if list.ordered => row().w(marker_w).justify_end().pr(6.0).child(
                    text(format!("{}.", list.start + i))
                        .font(TextStyle { features: "'tnum' 1", ..st.body(400.0) })
                        .color(p.secondary)
                        .role("list-marker"),
                ),
                None => text(bullets[depth.min(2)])
                    .font(st.body(400.0))
                    .color(p.secondary)
                    .w(marker_w)
                    .align(Align::Center)
                    .a11y_hidden(),
            };
            let scale = if list.tight { 0.25 } else { BLOCK_GAP };
            let body = self.blocks_scaled(&item.blocks, width - marker_w, color, depth + 1, scale);
            c = c.child(
                row()
                    .role("listitem")
                    .position_in_set(i + 1, list.items.len())
                    .w_full()
                    .items_start()
                    .child(marker)
                    .child(body.grow(1.0).min_w(0.0)),
            );
        }
        c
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
            let mut missing = false;
            let mut e = match (self.media.get(&key), &image.src) {
                (Some(Asset::Ready(img, size)), _) if size[0] > 0.0 && image.link.is_none() => {
                    self.zoomable(img, fit(*size, width), &image.alt, index)
                }
                (Some(Asset::Ready(img, size)), _) if size[0] > 0.0 => {
                    picture(img, fit(*size, width), width, p)
                }
                (Some(Asset::Failed(_)), _) | (_, ImageSrc::Missing) => {
                    missing = true;
                    let name = image.src.name();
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
                        .radius(p.r(6.0))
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
                _ => {
                    el().size(if single { 160.0 } else { 80.0 }, 20.0).radius(p.r(4.0)).fill(p.well)
                }
            };
            if let Some(link) = image.link.clone() {
                let pane = self.pane;
                if !missing {
                    let alt = image.alt.trim();
                    e = e.label(if alt.is_empty() { link.clone() } else { alt.to_string() });
                }
                e = e
                    .role("link")
                    .focusable(true)
                    .cursor(rune::Cursor::Pointer)
                    .help(link.clone())
                    .on_press(move |s: &mut App, tx: &mut rune::Tx| s.open_link(pane, &link, tx));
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
        picture(image, size, size[0], self.p)
            .child(crate::zoom::edge(self.p.r(2.0), self.p))
            .matched_motion(rune::Spring::new(0.24, 0.0))
            .key(id.clone())
            .matched(id)
            .role("button")
            .focusable(true)
            .label(crate::zoom::label(alt).to_string())
            .cursor(rune::Cursor::Pointer)
            .on_press(move |s: &mut App, tx: &mut rune::Tx| s.open_picture(z, tx))
    }
}

/// `size` scaled down to fit `width`, keeping its shape.
fn fit(size: [f32; 2], width: f32) -> [f32; 2] {
    if size[0] <= width || size[0] <= 0.0 { size } else { [width, size[1] * width / size[0]] }
}

/// A picture's size in a line of text: an icon or badge up to twice the line's height is made
/// no taller than the line, and anything narrower than `width` keeps its own size.
fn inline_size(size: [f32; 2], line: f32, width: f32) -> [f32; 2] {
    let [w, h] = size;
    let size = if h > line && h <= line * 2.0 { [w * line / h, line] } else { size };
    fit(size, width)
}

fn picture(image: &rune::Image, size: [f32; 2], width: f32, p: &Palette) -> El {
    let [w, h] = fit(size, width);
    el().size(w.max(1.0), h.max(1.0)).radius(p.r(2.0)).pixels(image.pixels())
}

/// The texts of a block in the order [`Ctx::block`] draws them, for find. Closed details count
/// theirs too, so find reaches them.
pub fn texts(b: &Block, out: &mut Vec<String>) {
    walk_texts(b, out, &mut Vec::new());
}

/// The `<details>` in `b` around its text number `text`, each with whether the document has it
/// open: the ones to open to show a find match there.
pub fn details_around(b: &Block, text: usize) -> Vec<(usize, bool)> {
    let mut details = Vec::new();
    walk_texts(b, &mut Vec::new(), &mut details);
    details
        .into_iter()
        .filter(|(_, _, r)| r.contains(&text))
        .map(|(id, open, _)| (id, open))
        .collect()
}

/// [`texts`], noting each `<details>`'s id, starting state and the texts inside it.
fn walk_texts(b: &Block, out: &mut Vec<String>, details: &mut Vec<(usize, bool, Range<usize>)>) {
    match b {
        Block::Heading { inlines, .. } | Block::Paragraph(inlines) => out.push(plain(inlines)),
        Block::Code(chunk) => out.push(chunk.text().to_string()),
        Block::Mermaid(code) => out.push(code.to_string()),
        Block::Math(tex) => out.push(tex.trim().to_string()),
        Block::Quote(_) | Block::Alert(..) | Block::List(_) | Block::Footnotes(_) => {
            for b in b.children().flatten() {
                walk_texts(b, out, details);
            }
        }
        Block::Table(table) => {
            let columns = super::table::columns(table);
            for r in std::iter::once(&table.head).filter(|h| !h.is_empty()).chain(table.rows.iter())
            {
                for i in 0..columns {
                    out.push(r.get(i).map(|c| plain(c)).unwrap_or_default());
                }
            }
        }
        Block::Definitions(defs) => {
            for def in defs {
                out.push(plain(&def.term));
                for b in def.details.iter().flatten() {
                    walk_texts(b, out, details);
                }
            }
        }
        Block::Details { id, open, summary, blocks } => {
            out.push(plain(summary));
            let start = out.len();
            for b in blocks {
                walk_texts(b, out, details);
            }
            details.push((*id, *open, start..out.len()));
        }
        Block::Images(_) | Block::Rule => {}
    }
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
fn back_link(pane: u64, label: &str, size: f32, line: f32, p: &Palette) -> El {
    let id = format!("#fnref-{label}");
    rich("↩", vec![Span::new(0, "↩".len()).color(p.accent_text)])
        .font(theme::ui(size, 500.0).lh(line))
        .link(Link::new(0.."↩".len(), id).hover(LinkPaint::new().underline(p.accent_text)))
        .on_link(move |s: &mut App, id: &str, tx: &mut rune::Tx| s.open_link(pane, id, tx))
        .label("Back to reference")
        .w(28.0)
        .align(Align::End)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_in_a_line_keep_to_it() {
        assert_eq!(inline_size([90.0, 20.0], 24.0, 600.0), [90.0, 20.0], "a badge as it is");
        assert_eq!(inline_size([40.0, 40.0], 24.0, 600.0), [24.0, 24.0], "an icon to the line");
        assert_eq!(inline_size([200.0, 100.0], 24.0, 600.0), [200.0, 100.0], "a picture as it is");
        assert_eq!(inline_size([1200.0, 300.0], 24.0, 600.0), [600.0, 150.0], "to the column");
    }

    #[test]
    fn headings_shrink_to_a_narrow_column_but_not_under_the_text() {
        let st = |column| ReadStyle {
            size: 16.0,
            body_family: "Charter",
            code_family: Family::Mono,
            line: 1.6,
            column,
        };
        assert_eq!(st(640.0).fitted_heading_size(1), 32.0);
        assert_eq!(st(159.0).fitted_heading_size(1), 23.0);
        assert_eq!(st(60.0).fitted_heading_size(1), 16.0);
    }

    #[test]
    fn find_reaches_into_closed_details() {
        let doc = crate::doc::parse_markdown(
            "<details>\n<summary>Outer</summary>\n\nfirst\n\n<details open><summary>Inner</summary>needle</details>\n\n</details>\n",
            Path::new("/a.md"),
        );
        let mut found = Vec::new();
        texts(&doc.blocks[0], &mut found);
        assert_eq!(found, ["Outer", "first", "Inner", "needle"]);
        assert_eq!(details_around(&doc.blocks[0], 3), [(2, true), (1, false)]);
        assert_eq!(details_around(&doc.blocks[0], 0), []);

        // Thousands of unclosed details nest only so deep, so walking them can't overflow.
        let deep = format!("{}needle\n", "<details>\n".repeat(20_000));
        let doc = crate::doc::parse_markdown(&deep, Path::new("/a.md"));
        let mut found = Vec::new();
        for b in &doc.blocks {
            texts(b, &mut found);
        }
        assert!(found.iter().any(|t| t.contains("needle")));
    }
}
