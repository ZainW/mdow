//! The document view: one virtual row per top-level block, centred in a column whose width
//! follows the reading width and zoom, inside a scroll view. Only rows near the viewport are
//! built, so very long documents open and scroll as fast as short ones.

pub mod blocks;
pub mod diagram;
mod estimate;
pub mod inline;
mod table;

use crate::app::{App, LoadedDoc};
use crate::doc::{Block, Doc};
use crate::theme::{self, Palette};
use blocks::{Ctx, Hit, ReadStyle};
use rune::{El, GrowthSpec, ScrollSpec, col, row, text};
use rune_kit::ScrollBar;
use rune_kit::headless::{FileDiff, Side};
use std::cell::Cell;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::sync::Arc;

/// Room between the card's edge and the text column.
pub const SIDE: f32 = 48.0;
pub const TOP: f32 = 44.0;
pub const BOTTOM: f32 = 120.0;

pub fn scroll_key(pane: u64) -> String {
    format!("scroll-{pane}")
}

pub fn rows_key(pane: u64) -> String {
    format!("rows-{pane}")
}

pub fn row_key(pane: u64, row: u32) -> String {
    format!("p{pane}r{row}")
}

pub fn row_name(key: &str) -> Option<u32> {
    key.rsplit('r').next()?.parse().ok()
}

/// A find match: the row, which text in it, and the byte range.
#[derive(Clone, Debug, PartialEq)]
pub struct Match {
    pub row: usize,
    pub text: usize,
    pub range: Range<usize>,
}

/// Each row's texts, which don't change with the style or palette, so a document flattens them
/// once rather than on every find keystroke. Their ASCII letters are lowercase: folding ignores
/// case.
fn find_texts(doc: &Doc) -> Vec<Vec<String>> {
    doc.blocks.iter().map(row_texts).collect()
}

fn row_texts(block: &Block) -> Vec<String> {
    let mut texts = Vec::new();
    blocks::texts(block, &mut texts);
    texts.iter_mut().for_each(|t| t.make_ascii_lowercase());
    texts
}

fn same_text(a: &Block, b: &Block) -> bool {
    match (a, b) {
        (Block::Paragraph(x), Block::Paragraph(y))
        | (Block::Heading { inlines: x, .. }, Block::Heading { inlines: y, .. })
            if x == y =>
        {
            true
        }
        (Block::Code(x), Block::Code(y)) => x.text().eq_ignore_ascii_case(y.text()),
        _ => row_texts(a) == row_texts(b),
    }
}

/// The names of `new`'s rows, read again in place of `old`: a row Rune's diff matches or pairs
/// with one there has its name.
pub fn kept_rows(old: &LoadedDoc, new: &LoadedDoc) -> Arc<[u32]> {
    // Trim in the same order as Rune's Myers diff, before building strings for untouched rows.
    let (a, b) = (&old.doc.blocks, &new.doc.blocks);
    let prefix = a.iter().zip(b).take_while(|(x, y)| same_text(x, y)).count();
    if prefix == a.len() && prefix == b.len() {
        return old.rows.clone();
    }
    let suffix = a[prefix..]
        .iter()
        .rev()
        .zip(b[prefix..].iter().rev())
        .take_while(|(x, y)| same_text(x, y))
        .count();
    // A line for each row: how it starts, which pairs an edited row with what it was, and a hash
    // of it all, as the diff takes far longer over long lines.
    let lines = |blocks: &[Block]| {
        let mut out = String::new();
        for texts in blocks[prefix..blocks.len() - suffix].iter().map(row_texts) {
            let start = texts.iter().flat_map(|t| t.chars()).filter(|c| !c.is_control());
            out.extend(start.take(40));
            let mut hash = DefaultHasher::new();
            texts.hash(&mut hash);
            out.push_str(&format!(" {:x}\n", hash.finish()));
        }
        out
    };
    let diff = FileDiff::from_texts_with_context("", &lines(a), &lines(b), 0);
    let name = |line: u32| old.rows[prefix + line as usize - 1];
    let mut fresh = old.rows.iter().max().map_or(0, |last| last + 1)..;
    let mut rows = Vec::with_capacity(new.rows.len());
    let mut from = 0;
    for hunk in &diff.hunks {
        let to = prefix + hunk.first(Side::Old) as usize - 1;
        rows.extend_from_slice(&old.rows[from..to]);
        for line in hunk.lines.iter().filter(|line| line.new.is_some()) {
            let was = line.old.or_else(|| hunk.lines[line.pair?].old);
            rows.extend(was.map(name).or_else(|| fresh.next()));
        }
        from = prefix + hunk.end_u64(Side::Old) as usize - 1;
    }
    rows.extend_from_slice(&old.rows[from..]);
    rows.into()
}

/// Flattens `doc`'s texts for find on another thread, as the find bar opens, so the first
/// keystroke in a long document doesn't wait for them.
pub fn prepare_find(doc: &LoadedDoc) {
    if doc.find_texts.get().is_some() {
        return;
    }
    let (cell, doc) = (doc.find_texts.clone(), doc.doc.clone());
    std::thread::spawn(move || {
        cell.get_or_init(|| find_texts(&doc));
    });
}

/// Whether `range` runs from the document's first character to its last. An end in a block of
/// several texts (a list, a table) doesn't say which one it is in, so those never count.
fn whole_document(doc: &Doc, range: &rune::VirtualDocumentCopyRange) -> bool {
    let has_text = |b: &Block| !row_texts(b).is_empty();
    let (Some(first), Some(last)) =
        (doc.blocks.iter().position(has_text), doc.blocks.iter().rposition(has_text))
    else {
        return false;
    };
    let (start, end) = (range.start(), range.end());
    let (top, bottom) = (row_texts(&doc.blocks[first]), row_texts(&doc.blocks[last]));
    (start.row_index(), start.byte_offset(), top.len()) == (first, 0, 1)
        && (end.row_index(), bottom.len()) == (last, 1)
        && end.byte_offset() == bottom[0].len()
}

const TOUCHING: f32 = 2.0;
/// Per-row estimates make Rune visit every key on the first frame.
const ESTIMATED_ROWS: usize = 4_000;

fn average_height(doc: &LoadedDoc, st: &ReadStyle) -> f32 {
    let blocks = &doc.doc.blocks;
    let fallback = st.size * 3.0;
    if blocks.len() <= ESTIMATED_ROWS {
        return fallback;
    }
    let mut height = 0.0;
    for group in 0..8 {
        let start = (2 * group + 1) * blocks.len() / 16;
        for (i, block) in blocks.iter().enumerate().skip(start).take(8) {
            height += match block {
                Block::Paragraph(_) | Block::Heading { .. } | Block::Code(_) => {
                    let (top, _) = around(doc, i, st);
                    (top + estimate::height(block, st.column, st).unwrap_or(fallback))
                        .min(st.size * 20.0)
                }
                _ => fallback,
            };
        }
    }
    height / 64.0
}

/// The most matches find collects.
const FIND_LIMIT: usize = 10_000;

/// The first matches of `query` in `doc`, in reading order: case-insensitive, and
/// accent-insensitive while the query has no accents (`cafe` finds `café`), as Safari's find is.
pub fn find(doc: &LoadedDoc, query: &str) -> Vec<Match> {
    if query.is_empty() {
        return Vec::new();
    }
    let rows = doc.find_texts.get_or_init(|| find_texts(&doc.doc));
    // An ASCII query finds itself in ASCII text, lowercased, which a plain search does far faster
    // than folding. Nothing it matches crosses a line or the thin spaces padding inline code, so
    // only the pieces between them that hold other characters are folded.
    let needle = query.to_ascii_lowercase();
    let finder = (query.is_ascii() && !query.contains('\n'))
        .then(|| memchr::memmem::Finder::new(needle.as_bytes()));
    let fold = rune_kit::search::Fold::default();
    let mut out = Vec::new();
    for (row, texts) in rows.iter().enumerate() {
        for (ti, t) in texts.iter().enumerate() {
            // Whether there is room for more.
            let mut hit = |range: Range<usize>| {
                out.push(Match { row, text: ti, range });
                out.len() < FIND_LIMIT
            };
            match &finder {
                Some(finder) if t.is_ascii() => {
                    finder.find_iter(t.as_bytes()).all(|at| hit(at..at + needle.len()));
                }
                Some(finder) => {
                    let mut start = 0;
                    for piece in t.split_inclusive(['\n', '\u{2009}']) {
                        let part = piece.trim_end_matches(['\n', '\u{2009}']);
                        let more = if part.is_ascii() {
                            finder
                                .find_iter(part.as_bytes())
                                .all(|at| hit(start + at..start + at + needle.len()))
                        } else {
                            fold.find(part, query)
                                .into_iter()
                                .all(|r| hit(start + r.start..start + r.end))
                        };
                        if !more {
                            break;
                        }
                        start += piece.len();
                    }
                }
                None => {
                    fold.find(t, query).into_iter().all(hit);
                }
            }
            if out.len() >= FIND_LIMIT {
                return out;
            }
        }
    }
    out
}

fn around(doc: &LoadedDoc, i: usize, st: &ReadStyle) -> (f32, f32) {
    let gap = doc.gaps.get(i).copied().unwrap_or(0.0) as f32;
    let top = if i == 0 { TOP } else { (gap * st.size * blocks::BLOCK_GAP).round() };
    (top, if i + 1 == doc.doc.blocks.len() { BOTTOM } else { 0.0 })
}

/// Builds one row of the pane `pane`'s document.
fn build_row(
    s: &App,
    pane_id: u64,
    i: usize,
    side: f32,
    st: &ReadStyle,
    p: &Palette,
    hits: &HashMap<usize, Vec<Hit>>,
) -> El {
    let Some(pane) = s.pane(pane_id) else { return col() };
    let Some(doc) = pane.doc.as_ref() else { return col() };
    let Some(block) = doc.doc.blocks.get(i) else { return col() };
    let (top, bottom) = around(doc, i, st);
    let empty = Vec::new();
    let pictures = Cell::new(0);
    let ctx = Ctx {
        p,
        st,
        pane: pane_id,
        doc_path: &doc.path,
        media: &s.media,
        hits: hits.get(&i).unwrap_or(&empty),
        texts: Cell::new(0),
        copied: s.copy.is_copied().then_some(s.copied_code),
        toggled: &doc.toggled,
        row: i,
        pictures: &pictures,
        zoomed: s.zoomed.filter(|z| z.pane == pane_id && z.row == i).map(|z| z.index),
    };
    let content = ctx.block(block, st.column, p.text, 0);
    row()
        .w_full()
        .justify_center()
        .px(side)
        .pt(top)
        .pb(bottom)
        .child(col().w(st.column).min_w(0.0).child(content))
}

fn measure(prefs: &crate::prefs::Prefs, width: f32) -> (f32, f32) {
    let side = if width < 200.0 { 16.0 } else { ((width - 400.0) / 2.0).clamp(20.0, SIDE) };
    (side, prefs.column_width((width - 2.0 * side).max(120.0)).floor())
}

fn title(doc: &LoadedDoc) -> String {
    let own = doc.doc.title.clone().or_else(|| doc.doc.headings.first().map(|h| h.text.clone()));
    own.unwrap_or_else(|| crate::files::display_name(&doc.path))
}

/// The document in pane `pane_id`, `width` points wide.
pub fn document(s: &App, pane_id: u64, doc: &LoadedDoc, width: f32, p: &Palette) -> El {
    let (side, column) = measure(&s.prefs, width);
    let st = ReadStyle { column, ..s.read_style() };
    // Find highlights for this pane, by row.
    let mut hits: HashMap<usize, Vec<Hit>> = HashMap::new();
    if let Some(f) = s.find.as_ref().filter(|f| f.pane == pane_id) {
        for (mi, m) in f.matches.iter().enumerate() {
            hits.entry(m.row).or_default().push(Hit {
                text: m.text,
                range: m.range.clone(),
                current: Some(mi) == f.current,
            });
        }
    }
    let palette = *p;
    let count = doc.doc.blocks.len();
    let copied = doc.doc.clone();
    let names = doc.rows.clone();
    let mut rows = col()
        .key(rows_key(pane_id))
        .w_full()
        .growth(GrowthSpec::default())
        .selection_group(true)
        .on_secondary_press(|s: &mut App, press, tx: &mut rune::Tx| s.reader_menu(None, press, tx))
        .virtual_rows(
            count,
            average_height(doc, &st),
            move |_s: &App, i| row_key(pane_id, names[i]).into(),
            move |s: &App, i| build_row(s, pane_id, i, side, &st, &palette, &hits),
        )
        .virtual_rows_version((pane_id, doc.version))
        // All of a long document is more rows than Rune builds for a copy.
        .virtual_document_copy(doc.version, move |range| {
            whole_document(&copied, range).then(|| plain_text(&copied))
        })
        // A row that only touches the top edge isn't the one being read: after a jump to a
        // heading, the row above it ends exactly there.
        .visible_rows_inset(TOUCHING, 0.0)
        .on_visible_rows_detail(move |s: &mut App, rows| s.rows_visible(pane_id, rows.overlapping));
    if count <= ESTIMATED_ROWS {
        rows = rows
            .virtual_row_estimates(move |s: &App, i| {
                let doc = s.pane(pane_id)?.doc.as_ref()?;
                let (top, bottom) = around(doc, i, &st);
                Some(top + estimate::height(doc.doc.blocks.get(i)?, st.column, &st)? + bottom)
            })
            .virtual_row_estimates_version((
                doc.version,
                [st.size, st.line, st.column].map(f32::to_bits),
            ));
    }
    col()
        .key(scroll_key(pane_id))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .scroll_anchor()
        .role("document")
        .label(title(doc))
        .focusable(true)
        .no_focus_ring()
        .tab_index(-1)
        .child(rows)
        .scroll_bar(&p.kit())
}

pub fn error(kind: crate::files::ErrorKind, path: &std::path::Path, pane: u64, p: &Palette) -> El {
    if let Some(id) = crate::notion::page_id(path) {
        return unread(&id, &crate::files::display_name(path), pane, p);
    }
    let sep = std::path::MAIN_SEPARATOR_STR;
    let full = crate::files::display_dir(path) + sep + &crate::files::display_name(path);
    col()
        .key(scroll_key(pane))
        .role("document")
        .label(kind.title())
        .focusable(true)
        .no_focus_ring()
        .tab_index(-1)
        .w_full()
        .grow(1.0)
        .center()
        .gap(8.0)
        .px(40.0)
        .child(
            text(kind.title())
                .font(rune::TextStyle {
                    family: rune::Family::Named("Charter"),
                    ..rune::TextStyle::new(19.0, 600.0)
                })
                .color(p.text),
        )
        .child(
            text(kind.body())
                .font(theme::ui(13.0, 400.0).lh(19.0))
                .color(p.secondary)
                .wrap()
                .max_w(420.0)
                .align(rune::Align::Center),
        )
        .child(
            row().w_full().max_w(520.0).justify_center().pt(6.0).child(
                text(full.clone())
                    .font(theme::mono(11.0, 400.0))
                    .color(p.tertiary)
                    .truncate_middle()
                    .help_when_truncated(full)
                    .min_w(0.0),
            ),
        )
        .child(
            rune_kit::Button::new("Try Again")
                .on_press(move |s: &mut App| {
                    crate::windows::send(&s.key, crate::app::Cmd::ReloadPane(pane))
                })
                .build(&p.kit())
                .key("error-retry")
                .mt(8.0),
        )
}

/// A document whose disk is slow to answer.
pub fn opening(path: &std::path::Path, pane: u64, p: &Palette) -> El {
    let label = format!("Opening {}…", crate::files::display_name(path));
    col()
        .key(scroll_key(pane))
        .role("document")
        .label(label.clone())
        .w_full()
        .grow(1.0)
        .center()
        .child(text(label).font(theme::ui(13.0, 400.0)).color(p.secondary))
}

/// A Notion page that isn't saved here: on its way, or why it isn't.
fn unread(id: &str, title: &str, pane: u64, p: &Palette) -> El {
    use crate::app::Cmd;
    use crate::notion::{Reading, page_url, reading};
    let state = reading(id);
    let (body, action) = match &state {
        Reading::Loading | Reading::Done => ("Opening from Notion…".to_string(), None),
        Reading::Disconnected => (
            "Connect Notion to read this page here.".to_string(),
            Some(("Connect Notion…", Cmd::ConnectNotion)),
        ),
        Reading::Failed(why) => (why.to_string(), Some(("Try Again", Cmd::ReloadPane(pane)))),
    };
    let mut view = col()
        .key(scroll_key(pane))
        .role("document")
        .label(format!("{title}. {body}"))
        .focusable(true)
        .no_focus_ring()
        .tab_index(-1)
        .w_full()
        .grow(1.0)
        .center()
        .gap(8.0)
        .px(40.0)
        .child(
            text(title.to_string())
                .font(rune::TextStyle {
                    family: rune::Family::Named("Charter"),
                    ..rune::TextStyle::new(19.0, 600.0)
                })
                .color(p.text)
                .wrap()
                .max_w(520.0)
                .align(rune::Align::Center),
        )
        .child(
            text(body)
                .font(theme::ui(13.0, 400.0).lh(19.0))
                .color(p.secondary)
                .wrap()
                .max_w(420.0)
                .align(rune::Align::Center),
        );
    if let Some((label, cmd)) = action {
        let url = page_url(id);
        view = view.child(
            row()
                .gap(8.0)
                .pt(8.0)
                .child(
                    rune_kit::Button::new(label)
                        .on_press(move |s: &mut App| crate::windows::send(&s.key, cmd.clone()))
                        .build(&p.kit())
                        .key("error-retry"),
                )
                .child(
                    rune_kit::Button::new("Open in Notion")
                        .variant(rune_kit::ButtonVariant::Ghost)
                        .on_press(move |s: &mut App, tx: &mut rune::Tx| {
                            s.open_url(&url, tx);
                        })
                        .build(&p.kit())
                        .key("open-in-notion"),
                ),
        );
    }
    view
}

/// The document as plain text, as copying all of it gives: each text on its own line.
pub fn plain_text(doc: &Doc) -> String {
    let mut texts = Vec::new();
    for b in &doc.blocks {
        blocks::texts(b, &mut texts);
    }
    texts.join("\n")
}

#[cfg(test)]
mod tests {
    use crate::app::App;
    use rune::{Env, Key, KeyEvent, Mods, Runtime};

    #[test]
    fn reload_keeps_row_names_on_both_sides_of_an_edit() {
        let dir = crate::tests::TempDir::new("reload");
        let path = dir.join("notes.md");
        let load = |text: &str| {
            std::fs::write(&path, text).unwrap();
            super::LoadedDoc::load(&path, 1)
        };
        let old = load("One\n\nTwo\n\nTwo\n\nThree");
        let new = load("**ONE**\n\nTwo\n\nThree").keeping(Some(old));
        assert_eq!(&*new.rows, &[0, 1, 3]);
        let new = load("One\n\nTwo\n\nNew\n\nThree").keeping(Some(new));
        assert_eq!(&*new.rows, &[0, 1, 4, 3]);
        let new = load("Zero\n\nOne\n\nTwo\n\nNew\n\nThree\n\nFour").keeping(Some(new));
        assert_eq!(&*new.rows, &[5, 0, 1, 4, 3, 6]);
    }

    fn reading(text: &str) -> (crate::tests::TempDir, Runtime<App>, u64) {
        let dir = crate::tests::TempDir::new("reader");
        let svg = "<svg xmlns='http://www.w3.org/2000/svg' width='40' height='20'/>";
        std::fs::write(dir.join("a.svg"), svg).unwrap();
        std::fs::write(dir.join("a.md"), text).unwrap();
        let app = App::new("reader".into(), vec![dir.join("a.md")]);
        let env = Env { system_dark: false, scale: 2.0 };
        let mut rt = Runtime::new(app, crate::ui::view, (1100.0, 800.0), env);
        rt.poll = Some(|s, now, tx| s.poll(now, tx));
        let src = crate::doc::ImageSrc::File(dir.join("a.svg"));
        rt.update(|s, _| {
            s.media.setup(std::sync::Arc::new(|| {}));
            s.media.request_image(&src);
        });
        let began = std::time::Instant::now();
        while rt
            .state
            .media
            .get(&crate::media::image_key(&src))
            .is_none_or(|a| !matches!(a, crate::media::Asset::Ready(..)))
        {
            assert!(began.elapsed().as_secs() < 10, "the picture loads");
            std::thread::sleep(std::time::Duration::from_millis(5));
            rt.update(|s, _| {
                s.media.poll();
            });
        }
        rt.frame(1.0 / 60.0);
        let pane = rt.state.tab().pane().id;
        (dir, rt, pane)
    }

    fn press(rt: &mut Runtime<App>, key: Key) {
        rt.key(KeyEvent { key, mods: Mods::default() });
        rt.frame(1.0 / 60.0);
    }

    fn copy_key(rt: &Runtime<App>, pane: u64, row: usize) -> String {
        match &rt.state.tab().pane().doc.as_ref().unwrap().doc.blocks[row] {
            crate::doc::Block::Code(chunk) => format!("copy-{pane}-{}", chunk.source.id),
            other => panic!("row {row} isn't code: {other:?}"),
        }
    }

    #[test]
    fn details_and_copy_take_the_keyboard() {
        let (_dir, mut rt, pane) = reading(
            "<details>\n<summary>More</summary>\n\nhidden\n\n</details>\n\n```rust\nfn a() {}\n```\n",
        );
        rt.update(|_, tx| tx.focus(format!("details-{pane}-1"), true));
        rt.frame(1.0 / 60.0);
        press(&mut rt, Key::Enter);
        assert!(rt.state.tab().pane().doc.as_ref().unwrap().toggled.contains(&1));
        press(&mut rt, Key::Enter);
        assert!(
            rt.state.tab().pane().doc.as_ref().unwrap().toggled.is_empty(),
            "the summary keeps the focus as it opens"
        );

        let copy = copy_key(&rt, pane, 1);
        rt.update(|_, tx| tx.focus(copy, true));
        rt.frame(1.0 / 60.0);
        press(&mut rt, Key::Enter);
        assert!(rt.state.copy.is_copied());
    }

    #[test]
    fn a_closed_picture_gets_the_focus_back() {
        let (_dir, mut rt, pane) = reading("# A\n\n![Chart](a.svg)\n");
        let z = crate::zoom::Zoomed { pane, row: 1, index: 0 };
        rt.update(|_, tx| tx.focus(z.id(), true));
        rt.frame(1.0 / 60.0);
        press(&mut rt, Key::Enter);
        assert_eq!(rt.state.zoomed, Some(z));
        press(&mut rt, Key::Escape);
        assert_eq!(rt.state.zoomed, None);
        press(&mut rt, Key::Enter);
        assert_eq!(rt.state.zoomed, Some(z), "Return opens it again");
    }

    #[test]
    fn a_language_gets_a_strip_of_its_own() {
        let (_dir, rt, pane) = reading("```rust\na\n```\n\n```\na\n```\n");
        let height =
            |row| rt.presented(&super::row_key(pane, row as u32)).expect("the block draws").0[3];
        let copy = |row| rt.presented(&copy_key(&rt, pane, row)).expect("its Copy draws").0;
        assert_eq!([copy(0)[2], copy(0)[3]], [70.0, 24.0]);
        let gap = (1.25 * 16.0 * super::blocks::BLOCK_GAP).round();
        assert_eq!(height(0) - super::TOP, height(1) - super::BOTTOM - gap + 32.0 - 12.0);
    }

    #[test]
    fn find_stops_at_its_limit() {
        let dir = crate::tests::TempDir::new("find-limit");
        let path = dir.join("a.md");
        for (text, query) in [("a", "a"), ("é", "é")] {
            std::fs::write(&path, format!("{}\n", text.repeat(500_000))).unwrap();
            let found = super::find(&crate::app::LoadedDoc::load(&path, 0), query);
            assert_eq!(found.len(), super::FIND_LIMIT);
            assert!(found.capacity() < 20_000, "{query}: room for {}", found.capacity());
        }
    }

    #[test]
    fn narrow_panes_keep_their_text_inside() {
        let prefs = crate::prefs::Prefs::default();
        for width in [160.0, 190.0, 240.0, 300.0, 384.0] {
            let (side, column) = super::measure(&prefs, width);
            assert!(2.0 * side + column <= width, "{width}: {side} + {column}");
        }
        assert_eq!(super::measure(&prefs, 1000.0).0, super::SIDE, "wide panes keep their margins");
        assert_eq!(super::measure(&prefs, 384.0), (20.0, 344.0), "a narrow one gives them up");
        assert_eq!(super::measure(&prefs, 1000.0).1, 720.0);
    }

    #[test]
    fn a_long_page_of_tall_rows_still_fills_its_short_first_screen() {
        let code = format!("```\n{}```\n\n", "example\n".repeat(16));
        let text = "Short.\n\n".repeat(100) + &code.repeat(4_000);
        let (_dir, rt, pane) = reading(&text);
        let view = rt.presented(&super::scroll_key(pane)).unwrap().0;
        let last = rt.state.tab().pane().visible.end - 1;
        let rect = rt.presented(&rt.state.row_key(pane, last).unwrap()).unwrap().0;
        assert!(rect[1] + rect[3] >= view[1] + view[3] - 1.0);
    }

    #[test]
    fn a_rows_height_is_guessed_close_to_how_it_draws() {
        let long = "The tide came in over the flats and the boats swung round. ".repeat(9);
        let text = format!(
            "# A title\n\n{long}\n\n## A heading\n\nShort.\n\n```rust\nfn a() {{\n}}\n```\n\n\
             ```\nplain\n```\n\n- One\n- Two\n- {long}\n\n> {long}\n\n> [!NOTE]\n> {long}\n\n\
             1. One\n\n   {long}\n\n2. Two\n\n| A | B |\n|---|---|\n| 1 | 2 |\n| 3 | 4 |\n\n---\n\nEnd.\n"
        );
        let (_dir, mut rt, pane) = reading(&text);
        let column = {
            let doc = rt.state.tab().pane().doc.as_ref().unwrap();
            assert_eq!(doc.doc.blocks.len(), 13);
            rt.elements().iter().find(|e| e.role == "heading").unwrap().rect[2]
        };
        let st = super::ReadStyle { column, ..rt.state.read_style() };
        for i in 0..13 {
            rt.update(|s, tx| s.scroll_to_row(pane, i, tx));
            rt.frame(1.0 / 60.0);
            let key = rt.state.row_key(pane, i).unwrap();
            let drawn = rt.presented(&key).expect("the row draws").0[3];
            let doc = rt.state.tab().pane().doc.as_ref().unwrap();
            let (top, bottom) = super::around(doc, i, &st);
            let guess = super::estimate::height(&doc.doc.blocks[i], column, &st).unwrap();
            let off = top + guess + bottom - drawn;
            assert!(off < 4.0 && off > -0.2 * drawn - 4.0, "row {i}: {off} of {drawn}");
        }
    }
}
