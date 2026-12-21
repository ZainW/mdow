//! Tables in the reader, with columns sized the way a browser's automatic table layout sizes
//! them.

use super::blocks::Ctx;
use super::inline::flatten;
use crate::doc::{Align as CellAlign, Inline, Table};
use rune::{Align, Color, El, Family, Span, TextStyle, col, row};

impl Ctx<'_> {
    pub(super) fn table(&self, table: &Table, width: f32, color: Color) -> El {
        let p = self.p;
        let st = self.st;
        let columns = columns(table);
        let line = st.table_line();
        let font = |weight: f32| TextStyle {
            family: Family::Named(st.body_family),
            line_height: line,
            features: "'tnum' 1",
            ..TextStyle::new(st.size, weight)
        };
        let pad =
            |i: usize| if i == 0 { 0.0 } else { 10.0 } + if i + 1 == columns { 0.0 } else { 10.0 };
        // Each column's min- and max-content width, as a browser's automatic table layout reads
        // them. A long unbreakable run (a URL) counts for at most `MIN_CAP` and breaks anywhere.
        let min_cap = (st.size * 12.0).round();
        let mut min = vec![0.0f32; columns];
        let mut max = vec![0.0f32; columns];
        let head = std::iter::once(&table.head).filter(|h| !h.is_empty()).map(|r| (r, 600.0));
        rune::text::with_content_widths(|batch| {
            for (r, weight) in head.chain(table.rows.iter().map(|r| (r, 400.0))) {
                for (i, cell) in r.iter().enumerate().take(columns) {
                    let mut flat = flatten(cell, &self.inline_style(st.size, weight));
                    // Formulas and pictures take their own width, not their text's.
                    let images = self.inline_images(&flat, font(weight));
                    for (range, ..) in &images {
                        flat.spans.push(Span::new(range.start, range.end).size(0.001));
                    }
                    let (lo, hi) = batch.content_widths(
                        &flat.text,
                        &flat.spans,
                        &[],
                        font(weight),
                        Default::default(),
                    );
                    let widest = images.iter().map(|(_, w, _)| *w).fold(lo, f32::max);
                    let total: f32 = images.iter().map(|(_, w, _)| w).sum();
                    min[i] = min[i].max(widest.min(min_cap).ceil());
                    max[i] = max[i].max((hi + total).ceil());
                }
            }
        });
        for i in 0..columns {
            max[i] = max[i].max(min[i]) + pad(i);
            min[i] += pad(i);
        }
        let widths = column_widths(&min, &max, width);
        let cell = |ctx: &Ctx, inlines: &[Inline], i: usize, header: bool| -> El {
            let weight = if header { 600.0 } else { 400.0 };
            let flat = flatten(inlines, &ctx.inline_style(st.size, weight));
            let t = ctx.text(flat, font(weight), color);
            let align = match table.aligns.get(i).copied().unwrap_or(CellAlign::None) {
                CellAlign::Center => Align::Center,
                CellAlign::Right => Align::End,
                _ => Align::Start,
            };
            col()
                .role(if header { "columnheader" } else { "cell" })
                .w(widths[i])
                .py(7.0)
                .pl(if i == 0 { 0.0 } else { 10.0 })
                .pr(if i + 1 == columns { 0.0 } else { 10.0 })
                .child(t.w_full().align(align).wrap_anywhere())
        };
        let total: f32 = widths.iter().sum();
        let mut c = col().role("table").w(total);
        if !table.head.is_empty() {
            let mut r =
                row().role("row").w_full().border_sides([0.0, 0.0, 1.0, 0.0], p.strong_line);
            for i in 0..columns {
                let empty = Vec::new();
                r = r.child(cell(self, table.head.get(i).unwrap_or(&empty), i, true));
            }
            c = c.child(r);
        }
        let n = table.rows.len();
        for (ri, cells) in table.rows.iter().enumerate() {
            let mut r = row().role("row").w_full();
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

/// How many columns `table` has: its widest row, or one.
pub(super) fn columns(table: &Table) -> usize {
    table
        .aligns
        .len()
        .max(table.head.len())
        .max(table.rows.iter().map(|r| r.len()).max().unwrap_or(0))
        .max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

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
