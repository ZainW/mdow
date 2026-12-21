//! How tall a row will be, guessed without laying it out, so the scroll bar of a long document
//! holds still as its rows are measured. A little short is better than tall: Rune then builds a
//! few rows too many instead of leaving a gap.

use super::blocks::{BLOCK_GAP, CODE_STRIP, ReadStyle};
use crate::doc::{Block, Inline, Part, gaps};

/// The average width of a character of running text, of its size.
const CHAR: f32 = 0.45;

/// How tall [`super::blocks::Ctx::block`] draws `b`, or `None` for what has a size of its own.
pub fn height(b: &Block, width: f32, st: &ReadStyle) -> Option<f32> {
    let line = (st.size * st.line).round();
    let text = |inlines: &[Inline]| lines(inlines, st.size, width) * line;
    Some(match b {
        Block::Heading { level, inlines, .. } => {
            let size = st.fitted_heading_size(*level);
            lines(inlines, size, width) * st.heading_line(*level)
        }
        Block::Paragraph(inlines) => text(inlines),
        Block::Code(chunk) => {
            let (first, last) = match chunk.part {
                Part::Whole => (true, true),
                Part::First => (true, false),
                Part::Middle => (false, false),
                Part::Last => (false, true),
            };
            let named = crate::highlight::display_name(&chunk.source.lang).is_some();
            let top = if !first {
                0.0
            } else if named {
                CODE_STRIP
            } else {
                12.0
            };
            let count = chunk.text().split('\n').count() as f32;
            top + count * st.code(st.code_size()).line_height + if last { 12.0 } else { 0.0 }
        }
        Block::Quote(blocks) => stack(blocks, width - 18.0, st, BLOCK_GAP) + 4.0,
        Block::Alert(_, blocks) => stack(blocks, width - 37.0, st, BLOCK_GAP) + 30.0 + st.size,
        Block::List(list) => {
            let (gap, scale) = if list.tight {
                ((st.size * 0.25).round(), 0.25)
            } else {
                (st.block_spacing(), BLOCK_GAP)
            };
            let width = width - (st.size * 1.4).round();
            let items = list.items.iter().map(|i| stack(&i.blocks, width, st, scale).max(line));
            items.map(|h| h + gap).sum::<f32>() - gap
        }
        Block::Table(table) => {
            let line = st.table_line();
            let columns = super::table::columns(table);
            let column = width / columns as f32;
            let rows = std::iter::once(&table.head).filter(|h| !h.is_empty()).chain(&table.rows);
            rows.map(|cells| {
                // Columns share the width by what's in them, so a cell alone says little.
                let all: f32 = cells.iter().map(|c| lines(c, st.size, column)).sum();
                (all / columns as f32).floor().max(1.0) * line + 14.0
            })
            .sum()
        }
        Block::Details { summary, .. } => text(summary),
        Block::Rule => 1.0,
        Block::Footnotes(notes) => {
            let small = st.footnotes();
            let notes = notes.iter().map(|n| stack(&n.blocks, width - 56.0, &small, BLOCK_GAP));
            11.0 + notes.map(|h| h + 6.0).sum::<f32>()
        }
        Block::Definitions(_) | Block::Images(_) | Block::Mermaid(_) | Block::Math(_) => {
            return None;
        }
    })
}

/// How tall `blocks` are one under another, as [`super::blocks::Ctx::blocks`] spaces them.
fn stack(blocks: &[Block], width: f32, st: &ReadStyle, scale: f32) -> f32 {
    let each = blocks.iter().map(|b| height(b, width, st).unwrap_or(st.size * st.line));
    each.zip(gaps(blocks)).map(|(h, gap)| h + (gap as f32 * st.size * scale).round()).sum()
}

fn lines(inlines: &[Inline], size: f32, width: f32) -> f32 {
    (chars(inlines) as f32 * size * CHAR / width.max(size)).ceil().max(1.0)
}

fn chars(inlines: &[Inline]) -> usize {
    let each = inlines.iter().map(|i| match i {
        Inline::Text(t) | Inline::Code(t) => t.chars().count(),
        _ => chars(i.children()),
    });
    each.sum()
}
