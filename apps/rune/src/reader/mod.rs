//! The document view: one virtual row per top-level block, centred in a column whose width
//! follows the reading width and zoom, inside a scroll view. Only rows near the viewport are
//! built, so very long documents open and scroll as fast as short ones.

pub mod blocks;
pub mod diagram;
pub mod inline;
mod table;

use crate::app::{App, LoadedDoc};
use crate::doc::Doc;
use crate::theme::{self, Palette};
use blocks::{Ctx, Hit, ReadStyle};
use rune::{El, GrowthSpec, ScrollSpec, col, row, text};
use rune_kit::ScrollBar;
use std::cell::Cell;
use std::collections::HashMap;
use std::ops::Range;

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

pub fn row_key(pane: u64, row: usize) -> String {
    format!("p{pane}r{row}")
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
    doc.blocks
        .iter()
        .map(|b| {
            let mut texts = Vec::new();
            blocks::texts(b, &mut texts);
            texts.iter_mut().for_each(|t| t.make_ascii_lowercase());
            texts
        })
        .collect()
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
    let n = doc.doc.blocks.len();
    let gap = doc.gaps.get(i).copied().unwrap_or(0.0) as f32;
    let top = if i == 0 { TOP } else { (gap * st.size * 0.8).round() };
    let bottom = if i + 1 == n { BOTTOM } else { 0.0 };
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
        copied: s.copied_code.map(|(id, _)| id),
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

/// The room each side of the text column and the column's width in a pane `width` points wide:
/// a narrow pane gives up its margins, down to 16 points, before its text.
fn measure(prefs: &crate::prefs::Prefs, width: f32) -> (f32, f32) {
    let side = ((width - 280.0) / 2.0).clamp(16.0, SIDE);
    (side, prefs.column_width((width - 2.0 * side).max(120.0)).floor())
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
    let version = (
        doc.version,
        st.size.to_bits(),
        (column.to_bits(), side.to_bits()),
        p.id,
        s.media_revision,
        s.find_revision,
        s.copied_code.map(|c| c.0),
        s.zoomed,
        (st.body_family, st.code_family, st.line.to_bits()),
    );
    let rows = col()
        .key(rows_key(pane_id))
        .w_full()
        .growth(GrowthSpec::default())
        .selection_group(true)
        .on_secondary_press(|s: &mut App, press, tx: &mut rune::Tx| s.reader_menu(None, press, tx))
        // ⌘A selects every text; scrolling then unmounts rows, so the flag outlives them and
        // ⌘C copies the whole document (`ui::on_key`). Selecting part of anything drops it.
        .on_selection_change(|s: &mut App, change: &rune::SelectionChange, tx: &mut rune::Tx| {
            let whole = change
                .selection()
                .is_some_and(|sel| sel.texts().iter().all(|t| !t.is_selected() || t.is_whole()));
            if !whole {
                s.select_all = None;
            }
            tx.live_only();
        })
        .virtual_rows(
            count,
            st.size * 3.0,
            move |_s: &App, i| row_key(pane_id, i).into(),
            move |s: &App, i| build_row(s, pane_id, i, side, &st, &palette, &hits),
        )
        .virtual_rows_version(version)
        .on_visible_rows(move |s: &mut App, range| s.rows_visible(pane_id, range));
    col()
        .key(scroll_key(pane_id))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .scroll_anchor()
        .child(rows)
        .scroll_bar(&p.kit())
}

/// A file that couldn't be read.
pub fn error(kind: crate::files::ErrorKind, path: &std::path::Path, p: &Palette) -> El {
    col()
        .w_full()
        .grow(1.0)
        .center()
        .gap(8.0)
        .px(40.0)
        .child(text(kind.title()).font(theme::ui(17.0, 600.0)).color(p.text))
        .child(
            text(kind.body())
                .font(theme::ui(13.0, 400.0))
                .color(p.secondary)
                .wrap()
                .max_w(420.0)
                .align(rune::Align::Center),
        )
        .child(
            text(crate::files::truncate_middle(
                &(crate::files::display_dir(path) + "/" + &crate::files::display_name(path)),
                64,
            ))
            .font(theme::mono(11.0, 400.0))
            .color(p.tertiary)
            .pt(6.0),
        )
}

/// The document as plain text, as copying all of it gives: each text on its own line.
pub fn plain_text(doc: &LoadedDoc) -> String {
    let mut texts = Vec::new();
    for b in &doc.doc.blocks {
        blocks::texts(b, &mut texts);
    }
    texts.join("\n")
}

#[cfg(test)]
mod tests {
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
    }
}
