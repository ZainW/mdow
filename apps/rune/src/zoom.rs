//! A document's pictures opened large: a click flies one out of the page into Rune Kit's
//! preview, where a pinch, Ctrl + wheel or double-click zooms it and a drag or wheel pans it.
//! ← and → step through the document's other pictures; Escape, a click outside or the close
//! button fly it back.

use crate::app::App;
use crate::doc::{Block, Image};
use crate::media::{self, Asset};
use crate::theme::Palette;
use rune::{Color, Cx, El, Key, KeyEvent, Spring, Transition, Tx, el};
use rune_kit::{Kit, Preview, image_zoom};
use std::collections::HashSet;

/// A picture by where the reader draws it: the pane, its row, and its place among the row's
/// pictures.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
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
        let shown = match b {
            Block::Images(images) => {
                out.extend(images.iter().map(|i| (i, shown)));
                return;
            }
            Block::Details { id, open, .. } => shown && *open != toggled.contains(id),
            _ => shown,
        };
        b.children().flatten().for_each(|b| walk(b, shown, toggled, out));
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
        Asset::Ready(img, size) if !s.media.is_blank(img) => Some((img.clone(), *size)),
        _ => None,
    }
}

pub fn shows(s: &App, z: Zoomed) -> bool {
    image(s, z).is_some_and(|image| ready(s, image).is_some())
}

/// Whether ← and → stop at `image`: it opens large, and hasn't failed to load.
fn stop(s: &App, image: &Image) -> bool {
    image.link.is_none()
        && !matches!(s.media.get(&media::image_key(&image.src)), Some(Asset::Failed(_)))
}

impl App {
    pub fn open_picture(&mut self, z: Zoomed, tx: &mut Tx) {
        self.picture_zoom.reset();
        self.zoomed = Some(z);
        self.zoom_next = None;
        tx.focus(image_zoom::KEY, tx.focus_visible());
    }

    /// ← and → in the preview: the previous or next picture in the document that opens large,
    /// with the page scrolled to it so it flies back to where it shows. One not loaded yet is
    /// asked for, and shows once it has loaded.
    fn step_picture(&mut self, forward: bool, tx: &mut Tx) -> bool {
        let Some(z) = self.zoomed else { return false };
        let from = self.zoom_next.unwrap_or(z);
        let next = {
            let mut stops = every_picture(self, z.pane).filter(|(_, image)| stop(self, image));
            let next = if forward {
                stops.find(|(x, _)| *x > from)
            } else {
                stops.take_while(|(x, _)| *x < from).last()
            };
            next.map(|(next, image)| (next, image.src.clone(), ready(self, image).is_some()))
        };
        let Some((next, src, ready)) = next else { return true };
        if let Some(key) = self.row_key(next.pane, next.row) {
            tx.scroll_into_view(key);
        }
        if ready {
            self.show_next(next, tx);
        } else {
            self.media.request_image(&src);
            self.zoom_next = Some(next);
        }
        true
    }

    fn show_next(&mut self, next: Zoomed, tx: &mut Tx) {
        self.picture_zoom.reset();
        self.zoomed = Some(next);
        self.zoom_next = None;
        tx.instant();
    }

    /// Closes the picture whose document went away or changed under it, and shows the one ←
    /// or → went to once it has loaded. Whether anything changed.
    pub fn sync_zoom(&mut self, tx: &mut Tx) -> bool {
        let before = (self.zoomed, self.zoom_next);
        if self.zoomed.is_none_or(|z| image(self, z).is_none()) {
            self.zoomed = None;
            self.zoom_next = None;
        }
        if let Some(next) = self.zoom_next {
            match image(self, next) {
                Some(i) if ready(self, i).is_some() => self.show_next(next, tx),
                Some(i) if stop(self, i) => {}
                _ => self.zoom_next = None,
            }
        }
        let open = self.zoomed.and_then(|z| image(self, z)).map(|i| i.src.clone());
        self.media.open(open.as_ref());
        (self.zoomed, self.zoom_next) != before
    }
}

pub fn label(alt: &str) -> &str {
    let alt = alt.trim();
    if alt.is_empty() { "Image" } else { alt }
}

/// A faint line around a picture, as its child: Rune paints a picture over its own border.
pub fn edge(radius: f32, p: &Palette) -> El {
    let line = if p.dark { Color::WHITE } else { Color::BLACK };
    el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .radius(radius)
        .border(1.0, line.alpha(0.1))
        .inert()
}

/// The open picture over the page, for the window's top layer.
pub fn view(s: &App, cx: &mut Cx<App>, p: &Palette, k: &Kit, layer: &mut Vec<El>) {
    let Some(z) = s.zoomed else { return };
    let Some(shown) = image(s, z) else { return };
    let Some((image, size)) = ready(s, shown) else { return };
    // The page's may be smaller than the file: it shows until the whole one has loaded.
    let image = s.media.whole(&media::image_key(&shown.src), size).cloned().unwrap_or(image);
    let label = label(&shown.alt).to_string();
    let window = cx.window_size().into();
    let id = z.id();
    let shown = el()
        .key(id.clone())
        .matched(id)
        .matched_motion(Spring::new(0.3, 0.0))
        .pixels(image.pixels())
        .child(edge(k.radius.md * s.picture_zoom.view().scale, p))
        .transition(Transition::opacity());
    let preview = Preview::new(|s: &mut App| &mut s.picture_zoom, size, shown)
        .on_close(|s: &mut App, tx: &mut Tx| {
            if let Some(z) = s.zoomed.take() {
                tx.focus_when_shown(z.id(), tx.focus_visible());
            }
        })
        .on_key(|s: &mut App, ev: &KeyEvent, tx: &mut Tx| match ev.key {
            Key::Left => s.step_picture(false, tx),
            Key::Right => s.step_picture(true, tx),
            _ => false,
        })
        .bar_fill(p.well)
        .controls_transition(Transition::opacity())
        .build(&s.picture_zoom, k, window, cx.is_reduced_motion())
        .label(label);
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
