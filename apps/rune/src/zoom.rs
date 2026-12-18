//! A document's pictures opened large: a click flies one out of the page into Rune Kit's
//! preview, where a pinch, Ctrl + wheel or double-click zooms it and a drag or wheel pans it.
//! ← and → step through the document's other pictures; Escape, a click outside or the close
//! button fly it back.

use crate::app::App;
use crate::doc::{Block, Image};
use crate::media::{self, Asset};
use crate::reader;
use crate::theme::Palette;
use rune::{Cx, El, Key, KeyEvent, Transition, Tx, el};
use rune_kit::{Kit, Preview, image_zoom};
use std::collections::HashSet;

/// A picture by where the reader draws it: the pane, its row, and its place among the row's
/// pictures.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Zoomed {
    pub pane: u64,
    pub row: usize,
    pub index: usize,
}

impl Zoomed {
    /// The key and shared-element id the picture has in the page and in the preview.
    pub fn id(self) -> String {
        format!("picture-{}-{}-{}", self.pane, self.row, self.index)
    }
}

/// Every picture in `block`, in the order the reader numbers them, each with whether it shows:
/// one inside a closed `<details>` keeps its number but isn't drawn.
pub fn pictures<'a>(block: &'a Block, toggled: &HashSet<usize>) -> Vec<(&'a Image, bool)> {
    fn walk<'a>(
        b: &'a Block,
        shown: bool,
        toggled: &HashSet<usize>,
        out: &mut Vec<(&'a Image, bool)>,
    ) {
        match b {
            Block::Images(images) => out.extend(images.iter().map(|i| (i, shown))),
            Block::Details { id, open, blocks, .. } => {
                let shown = shown && *open != toggled.contains(id);
                blocks.iter().for_each(|b| walk(b, shown, toggled, out));
            }
            Block::Quote(blocks) | Block::Alert(_, blocks) => {
                blocks.iter().for_each(|b| walk(b, shown, toggled, out));
            }
            Block::Definitions(defs) => defs
                .iter()
                .flat_map(|d| d.details.iter().flatten())
                .for_each(|b| walk(b, shown, toggled, out)),
            Block::List(list) => {
                list.items.iter().flat_map(|i| &i.blocks).for_each(|b| walk(b, shown, toggled, out))
            }
            Block::Footnotes(notes) => {
                notes.iter().flat_map(|n| &n.blocks).for_each(|b| walk(b, shown, toggled, out))
            }
            Block::Heading { .. }
            | Block::Paragraph(_)
            | Block::Code(_)
            | Block::Mermaid(_)
            | Block::Table(_)
            | Block::Rule
            | Block::Math(_) => {}
        }
    }
    let mut out = Vec::new();
    walk(block, true, toggled, &mut out);
    out
}

/// The picture `z` names, while its document still has it.
pub fn image(s: &App, z: Zoomed) -> Option<&Image> {
    let doc = s.pane(z.pane)?.doc.as_ref()?;
    pictures(doc.doc.blocks.get(z.row)?, &doc.toggled).get(z.index).map(|(image, _)| *image)
}

/// Every picture that shows in pane `pane`'s document, in reading order.
fn every_picture(s: &App, pane: u64) -> impl Iterator<Item = (Zoomed, &Image)> {
    let doc = s.pane(pane).and_then(|p| p.doc.as_ref());
    doc.into_iter().flat_map(move |d| {
        d.doc.blocks.iter().enumerate().flat_map(move |(row, b)| {
            pictures(b, &d.toggled)
                .into_iter()
                .enumerate()
                .filter(|(_, (_, shown))| *shown)
                .map(move |(index, (image, _))| (Zoomed { pane, row, index }, image))
        })
    })
}

/// The first picture in pane `pane` that opens large, for the `image-zoom` scene.
pub fn first(s: &App, pane: u64) -> Option<Zoomed> {
    every_picture(s, pane).find(|(_, image)| image.link.is_none()).map(|(z, _)| z)
}

/// The image a picture shows and its size in points, once it's loaded, if it opens large (a
/// picture that's a link follows the link instead).
fn ready(s: &App, image: &Image) -> Option<(rune::Image, [f32; 2])> {
    if image.link.is_some() {
        return None;
    }
    match s.media.get(&media::image_key(&image.src))? {
        Asset::Ready(img, size) if size[0] > 0.0 => Some((img.clone(), *size)),
        _ => None,
    }
}

impl App {
    pub fn open_picture(&mut self, z: Zoomed, tx: &mut Tx) {
        self.picture_zoom.reset();
        self.zoomed = Some(z);
        tx.focus(image_zoom::KEY, false);
    }

    /// ← and → in the preview: the previous or next picture that opens large, at once, with
    /// the page scrolled to it so it flies back to where it shows.
    fn step_picture(&mut self, forward: bool, tx: &mut Tx) -> bool {
        let Some(z) = self.zoomed else { return false };
        let all: Vec<Zoomed> = every_picture(self, z.pane)
            .filter(|(_, image)| ready(self, image).is_some())
            .map(|(z, _)| z)
            .collect();
        let at = all.iter().position(|x| *x == z).unwrap_or(0);
        let next =
            if forward { all.get(at + 1) } else { at.checked_sub(1).and_then(|i| all.get(i)) };
        if let Some(&next) = next {
            self.picture_zoom.reset();
            self.zoomed = Some(next);
            tx.instant();
            tx.scroll_into_view(reader::row_key(next.pane, next.row));
        }
        true
    }
}

/// The open picture over the page, for the window's top layer.
pub fn view(s: &App, cx: &mut Cx<App>, p: &Palette, k: &Kit, layer: &mut Vec<El>) {
    let Some(z) = s.zoomed else { return };
    let Some((image, size)) = image(s, z).and_then(|i| ready(s, i)) else { return };
    let window = cx.layout_size("window").unwrap_or([1100.0, 800.0]);
    let id = z.id();
    let shown =
        el().key(id.clone()).matched(id).pixels(image.pixels()).transition(Transition::opacity());
    let preview = Preview::new(|s: &mut App| &mut s.picture_zoom, size, shown)
        .on_close(|s: &mut App, _| s.zoomed = None)
        .on_key(|s: &mut App, ev: &KeyEvent, tx: &mut Tx| match ev.key {
            Key::Left => s.step_picture(false, tx),
            Key::Right => s.step_picture(true, tx),
            _ => false,
        })
        .controls_transition(Transition::opacity())
        .build(&s.picture_zoom, k, window, cx.is_reduced_motion());
    layer.push(
        el().key("picture-scrim")
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .fill(p.paper.alpha(0.96))
            .transition(Transition::opacity()),
    );
    layer.push(preview);
}
