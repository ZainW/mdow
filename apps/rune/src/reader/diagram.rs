//! Mermaid diagrams in the reader, drawn by Rune as shapes and labels, and their colours.

use super::blocks::Ctx;
use crate::theme::{self, Palette};
use rune::{El, el};
use rune_mermaid::{DiagramStyle, Hover};
use std::cell::RefCell;
use std::collections::HashSet;
use std::hash::{Hash, Hasher};

impl Ctx<'_> {
    /// A Mermaid diagram drawn by Rune as shapes and labels that aren't selectable, so find and
    /// copying the whole document read its source; `None` for one Rune doesn't draw. Rows
    /// rebuild on every find keystroke, so the drawing is kept until its source or look changes.
    pub(super) fn diagram(&self, code: &str, width: f32) -> Option<El> {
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
        // By its place, the text it stands for in its row: the same after a reload, so an
        // unchanged diagram isn't drawn again. Split view draws the same block in two panes.
        let id = format!("diagram-{}-{}-{}", self.pane, self.row, self.texts.get());
        let mut drawn = true;
        let diagram = rune::memo(id, version, || {
            rune_mermaid::render_with_hover(code, &style, Hover::Edges, self.p.accent)
                .unwrap_or_else(|| {
                    drawn = false;
                    el()
                })
        });
        if !drawn {
            UNDRAWN.with_borrow_mut(|u| {
                // Each look a diagram is set in is a version: forget them now and then.
                if u.len() >= 256 {
                    u.clear();
                }
                u.insert(version)
            });
        }
        drawn.then_some(diagram)
    }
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
