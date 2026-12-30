//! Images and display math, made off the main thread and shown as Rune images.
//!
//! Raster files decode on Rune's image worker. SVG (local, remote, and every formula) is
//! rasterised here by resvg at twice its size, with the system fonts loaded, so badges keep their
//! text. Remote files are fetched with ureq. The work runs on a few threads, with remote files on
//! their own, so a slow server holds up neither what's on disk nor what other servers send.

use crate::doc::ImageSrc;
use crate::theme::Palette;
use resvg::{tiny_skia, usvg};
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::io::Read;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use ureq::http::Uri;

/// Pixels per point for everything this module rasterises.
pub const SCALE: f32 = 2.0;
const MAX_PIXELS: f32 = 8192.0;
const CACHE_LIMIT: usize = 600;
/// The most bytes read for one picture, from disk or the web.
const MAX_IMAGE_BYTES: u64 = 32 * 1024 * 1024;
/// How long a server may send nothing before its picture has failed.
const SILENCE: Duration = Duration::from_secs(30);
/// How long a remote picture may take while it keeps coming: the largest at 60 KB a second.
const FETCH_TIMEOUT: Duration = Duration::from_secs(600);
/// Remote pictures fetched at once.
const REMOTE_AT_ONCE: usize = 24;
/// Pictures fetched at once from one server, as many as a browser does.
const PER_HOST: usize = 6;
/// How long a server may send nothing before its picture no longer counts towards those two.
const PATIENCE: Duration = Duration::from_secs(5);
/// The most pictures asked for at once with those of silent servers, from one server and in all,
/// so that a struggling one isn't asked for ever more and leaves room for the others.
const HOST_THREADS: usize = 24;
const REMOTE_THREADS: usize = 64;

#[derive(Clone)]
pub enum Asset {
    Pending,
    /// The image and its size in points.
    Ready(rune::Image, [f32; 2]),
    Failed(#[allow(dead_code)] String),
}

enum Done {
    /// Straight-alpha RGBA, its pixel size and its size in points.
    Raster(String, u32, u32, Vec<u8>, [f32; 2]),
    /// Encoded bytes for Rune's decoder.
    Bytes(String, Vec<u8>),
    Decoding(String, rune::Image),
    Image(String, rune::Image, [f32; 2]),
    Failed(String, String),
}

impl Done {
    fn submit(self, cache: Option<&rune::ImageCache>) -> Self {
        match (self, cache) {
            (Self::Bytes(key, bytes), Some(cache)) => Self::Decoding(key, cache.load(bytes)),
            (Self::Raster(key, w, h, rgba, size), Some(cache)) => {
                Self::Image(key, cache.rgba(w, h, rgba), size)
            }
            (other, _) => other,
        }
    }
}

type Job = Box<dyn FnOnce() + Send>;

/// A few threads taking jobs in the order they come, started with the first.
struct Pool {
    threads: usize,
    jobs: Option<Sender<Job>>,
}

impl Pool {
    fn new(threads: usize) -> Pool {
        Pool { threads, jobs: None }
    }

    fn run(&mut self, job: Job) {
        let threads = self.threads;
        let jobs = self.jobs.get_or_insert_with(|| {
            let (tx, rx) = channel::<Job>();
            let rx = Arc::new(Mutex::new(rx));
            for _ in 0..threads {
                let rx = rx.clone();
                // They end once the pool is dropped and its queue is empty.
                let _ = std::thread::Builder::new().name("mdow-media".into()).spawn(move || {
                    while let Some(job) = rx.lock().ok().and_then(|r| r.recv().ok()) {
                        job();
                    }
                });
            }
            tx
        });
        let _ = jobs.send(job);
    }
}

/// When a remote picture's server last sent something, or was asked.
type Heard = Arc<Mutex<Instant>>;

/// A remote picture waiting to be fetched.
struct Waiting {
    key: String,
    /// See `server`.
    server: u64,
    heard: Heard,
    job: Job,
}

/// The remote pictures waiting to be fetched, and the servers of those that are.
#[derive(Default)]
struct Queue {
    waiting: Vec<Waiting>,
    fetching: Vec<(u64, Heard)>,
    /// How many of those waiting were looked at to find the next, in all.
    #[cfg(test)]
    looked: usize,
}

impl Queue {
    /// The first picture whose server isn't busy, which is now being fetched.
    fn next(&mut self, patience: Duration) -> Option<Waiting> {
        if self.waiting.is_empty() || self.fetching.len() >= REMOTE_THREADS {
            return None;
        }
        let all: Vec<u64> = self.fetching.iter().map(|(server, _)| *server).collect();
        let sending = self.fetching.iter().filter(|(_, h)| h.lock().unwrap().elapsed() < patience);
        let sending: Vec<u64> = sending.map(|(server, _)| *server).collect();
        if sending.len() >= REMOTE_AT_ONCE {
            return None;
        }
        let of = |servers: &[u64], server: u64| servers.iter().filter(|s| **s == server).count();
        let mut busy = all.clone();
        busy.retain(|s| of(&sending, *s) >= PER_HOST || of(&all, *s) >= HOST_THREADS);
        busy.sort_unstable();
        busy.dedup();
        let at = self.waiting.iter().position(|picture| !busy.contains(&picture.server));
        #[cfg(test)]
        {
            self.looked += at.map_or(self.waiting.len(), |at| at + 1);
        }
        let at = at?;
        let next = self.waiting.remove(at);
        *next.heard.lock().unwrap() = Instant::now();
        self.fetching.push((next.server, next.heard.clone()));
        Some(next)
    }

    fn done(&mut self, heard: &Heard) {
        self.fetching.retain(|(_, h)| !Arc::ptr_eq(h, heard));
    }
}

/// Fetches remote pictures, each thread one after another while there are any it may.
struct Remote {
    queue: Arc<Mutex<Queue>>,
    patience: Duration,
}

impl Remote {
    /// Starts on the pictures that may be fetched now. A server that falls silent makes room for
    /// others without any thread ending, so this is called again while some wait.
    fn fill(&self) {
        let patience = self.patience;
        loop {
            let Some(first) = self.queue.lock().unwrap().next(patience) else { return };
            let (give, take) = channel::<Waiting>();
            let queue = self.queue.clone();
            let thread = std::thread::Builder::new().name("mdow-remote".into()).spawn(move || {
                let mut next = take.recv().ok();
                while let Some(picture) = next {
                    (picture.job)();
                    let mut queue = queue.lock().unwrap();
                    queue.done(&picture.heard);
                    next = queue.next(patience);
                }
            });
            if thread.is_err() {
                // It waits for a thread that's running, or for the next `poll`.
                let mut queue = self.queue.lock().unwrap();
                queue.done(&first.heard);
                queue.waiting.insert(0, first);
                return;
            }
            let _ = give.send(first);
        }
    }
}

/// The server `url` is on, however it's written: by its scheme, host and port, read as ureq does.
fn server(url: &str) -> u64 {
    let uri = url.parse::<Uri>().unwrap_or_default();
    let standard = if uri.scheme_str() == Some("https") { 443 } else { 80 };
    let host = uri.host().unwrap_or_default().to_ascii_lowercase();
    hash((uri.scheme_str(), host, uri.port_u16().unwrap_or(standard)))
}

pub struct Media {
    cache: Option<Arc<rune::ImageCache>>,
    waker: Option<rune::Waker>,
    assets: HashMap<String, Asset>,
    /// Raster files handed to Rune's decoder, waiting for their size.
    decoding: Vec<String>,
    /// How far each inline formula reaches below the baseline, in points.
    depths: HashMap<String, f32>,
    depth_tx: Sender<(String, f32)>,
    depth_rx: Receiver<(String, f32)>,
    tx: Sender<Done>,
    rx: Receiver<Done>,
    local: Pool,
    remote: Remote,
    /// Fetches every remote picture, so that those from one server share its connections.
    agent: ureq::Agent,
    /// The last palette all of whose formulas were drawn: they stand in for the next one's until
    /// those are, so a change of theme never shows a formula's source or moves the page.
    pub before: Option<u32>,
    /// Keys looked up that were never requested, which would never draw.
    #[cfg(test)]
    pub missed: std::cell::RefCell<Vec<String>>,
}

impl Default for Media {
    fn default() -> Self {
        let (tx, rx) = channel();
        let (depth_tx, depth_rx) = channel();
        Media {
            cache: None,
            waker: None,
            assets: HashMap::new(),
            decoding: Vec::new(),
            depths: HashMap::new(),
            depth_tx,
            depth_rx,
            tx,
            rx,
            local: Pool::new(std::thread::available_parallelism().map_or(2, |n| n.get().min(4))),
            remote: Remote { queue: Arc::default(), patience: PATIENCE },
            agent: agent(SILENCE),
            before: None,
            #[cfg(test)]
            missed: Default::default(),
        }
    }
}

pub fn image_key(src: &ImageSrc) -> String {
    match src {
        ImageSrc::File(p) => format!("file:{}", p.display()),
        ImageSrc::Remote(u) => format!("url:{u}"),
        ImageSrc::Missing => "missing".into(),
    }
}

fn hash(parts: impl Hash) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    parts.hash(&mut h);
    h.finish()
}

pub fn math_key(tex: &str, palette: u32, size: f32) -> String {
    format!("math:{palette}:{}:{:x}", size.round() as i32, hash(tex))
}

/// An inline formula: text style, so its depth below the baseline is known (`Media::depth`).
pub fn inline_math_key(tex: &str, palette: u32, size: f32) -> String {
    format!("imath:{palette}:{}:{:x}", size.round() as i32, hash(tex))
}

impl Media {
    pub fn setup(&mut self, waker: rune::Waker) {
        self.cache = Some(Arc::new(rune::ImageCache::new(waker.clone())));
        self.waker = Some(waker);
    }

    pub fn get(&self, key: &str) -> Option<&Asset> {
        let asset = self.assets.get(key);
        #[cfg(test)]
        if asset.is_none() {
            self.missed.borrow_mut().push(key.to_string());
        }
        asset
    }

    /// A formula in `palette`'s colours, or while that's being drawn, in the last one's.
    pub fn formula(&self, key: impl Fn(u32) -> String, palette: u32) -> (String, Option<&Asset>) {
        let now = key(palette);
        let asset = self.get(&now);
        if matches!(asset, Some(Asset::Pending) | None)
            && let Some(before) = self.before.map(key)
            && let Some(ready @ Asset::Ready(..)) = self.assets.get(&before)
        {
            return (before, Some(ready));
        }
        (now, asset)
    }

    /// The window's palette is no longer `old`.
    pub fn recolored(&mut self, old: u32) {
        let of_old = |key: &str| {
            let palette = key.strip_prefix("math:").or_else(|| key.strip_prefix("imath:"));
            palette.is_some_and(|rest| rest.starts_with(&format!("{old}:")))
        };
        if !self.assets.iter().any(|(k, a)| matches!(a, Asset::Pending) && of_old(k)) {
            self.before = Some(old);
        }
    }

    fn start(&mut self, key: &str) -> bool {
        if self.assets.contains_key(key) {
            return false;
        }
        self.assets.insert(key.to_string(), Asset::Pending);
        true
    }

    /// Forgets the files that failed to load and `arrived` since, so they're loaded again.
    pub fn retry(&mut self, arrived: impl Fn(&std::path::Path) -> bool) {
        self.assets.retain(|key, asset| {
            let file = key.strip_prefix("file:").filter(|_| matches!(asset, Asset::Failed(_)));
            !file.is_some_and(|file| arrived(std::path::Path::new(file)))
        });
    }

    /// Forgets the remote pictures among `wanted` that couldn't be fetched, so they're tried again.
    pub fn retry_remote(&mut self, wanted: impl FnOnce() -> HashSet<String>) {
        let failed =
            |key: &str, asset: &Asset| key.starts_with("url:") && matches!(asset, Asset::Failed(_));
        if self.assets.iter().any(|(key, asset)| failed(key, asset)) {
            let wanted = wanted();
            self.assets.retain(|key, asset| !(failed(key, asset) && wanted.contains(key)));
        }
    }

    /// Fetches the remote pictures still waiting, in the order of `keys`.
    pub fn fetch_in_order(&mut self, keys: &[String]) {
        let mut queue = self.remote.queue.lock().unwrap();
        if !queue.waiting.is_empty() {
            let place: HashMap<_, _> = keys.iter().enumerate().rev().map(|(i, k)| (k, i)).collect();
            let place = |p: &Waiting| place.get(&p.key).copied().unwrap_or(usize::MAX);
            queue.waiting.sort_by_cached_key(place);
        }
        drop(queue);
        self.remote.fill();
    }

    #[cfg(test)]
    pub fn looked(&self) -> usize {
        self.remote.queue.lock().unwrap().looked
    }

    /// While remote pictures wait for others, when to `poll` again though nothing lands: a server
    /// that falls silent makes room, but tells nobody.
    pub fn poll_in(&self) -> Option<Duration> {
        let queue = self.remote.queue.lock().unwrap();
        let patience = self.remote.patience;
        let left = |heard: &Heard| patience.checked_sub(heard.lock().unwrap().elapsed());
        let soonest = queue.fetching.iter().filter_map(|(_, heard)| left(heard)).min();
        (!queue.waiting.is_empty()).then(|| soonest.unwrap_or(patience))
    }

    /// Once the cache holds more than `CACHE_LIMIT`, forgets what isn't in `wanted` and has
    /// finished loading.
    pub fn retain(&mut self, wanted: &HashSet<String>) {
        if self.assets.len() <= CACHE_LIMIT {
            return;
        }
        self.assets.retain(|k, a| wanted.contains(k) || matches!(a, Asset::Pending));
        let assets = &self.assets;
        self.depths.retain(|k, _| assets.contains_key(k));
    }

    /// Runs `work` on the local pool, and lands what it makes.
    fn spawn(&mut self, work: impl FnOnce() -> Done + Send + 'static) {
        let job = self.job(work);
        self.local.run(job);
    }

    fn job(&self, work: impl FnOnce() -> Done + Send + 'static) -> Job {
        let tx = self.tx.clone();
        let cache = self.cache.clone();
        let waker = self.waker.clone();
        Box::new(move || {
            let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let done = work();
                // On Linux, starting Rune's decoder can block behind Vulkan's loader lock.
                if !cfg!(target_os = "linux") && matches!(done, Done::Bytes(..)) {
                    return done;
                }
                done.submit(cache.as_deref())
            }))
            .unwrap_or_else(|_| Done::Failed(String::new(), "The worker stopped.".into()));
            let _ = tx.send(done);
            if let Some(w) = waker {
                w();
            }
        })
    }

    pub fn request_image(&mut self, src: &ImageSrc) {
        self.queue_image(src);
        self.remote.fill();
    }

    /// Requests one of many pictures: a remote one waits for `fetch_in_order`.
    pub fn queue_image(&mut self, src: &ImageSrc) {
        let key = image_key(src);
        if !self.start(&key) {
            return;
        }
        match src.clone() {
            ImageSrc::Missing => {
                self.assets.insert(key, Asset::Failed("No image".into()));
            }
            ImageSrc::File(path) => {
                let dir = path.parent().map(|p| p.to_path_buf());
                self.spawn(move || match crate::files::read_bounded(&path, MAX_IMAGE_BYTES) {
                    Ok(bytes) => decode(key, bytes, dir),
                    Err(e) => Done::Failed(key, e.title().to_string()),
                });
            }
            ImageSrc::Remote(url) => {
                let (agent, server, of) = (self.agent.clone(), server(&url), key.clone());
                let heard = Arc::new(Mutex::new(Instant::now()));
                let last = heard.clone();
                let job = self.job(move || match fetch(&agent, &url, &last) {
                    Ok(bytes) => decode(key, bytes, None),
                    Err(e) => Done::Failed(key, e.to_string()),
                });
                let picture = Waiting { key: of, server, heard, job };
                self.remote.queue.lock().unwrap().waiting.push(picture);
            }
        }
    }

    pub fn request_math(&mut self, tex: &str, palette: &Palette, size: f32) {
        let key = math_key(tex, palette.id, size);
        if !self.start(&key) {
            return;
        }
        let tex = tex.to_string();
        let color = palette.text.hex();
        self.spawn(move || match math_svg(&tex, &color, size, true) {
            Ok((svg, _)) => raster(key, svg.as_bytes(), None),
            Err(e) => Done::Failed(key, e),
        });
    }

    /// An inline formula, typeset in text style at `size`.
    pub fn request_inline_math(&mut self, tex: &str, palette: &Palette, size: f32) {
        let key = inline_math_key(tex, palette.id, size);
        if !self.start(&key) {
            return;
        }
        let tex = tex.to_string();
        let color = palette.text.hex();
        let depths = self.depth_tx.clone();
        // STIX Two's x-height is larger than the body faces', so formulas set a little smaller.
        let set = (size * 0.92).round();
        self.spawn(move || match math_svg(&tex, &color, set, false) {
            Ok((svg, depth)) => {
                let _ = depths.send((key.clone(), depth));
                raster(key, svg.as_bytes(), None)
            }
            Err(e) => Done::Failed(key, e),
        });
    }

    /// Something requested is still on its way.
    pub fn loading(&self) -> bool {
        !self.decoding.is_empty() || self.assets.values().any(|a| matches!(a, Asset::Pending))
    }

    pub fn depth(&self, key: &str) -> f32 {
        self.depths.get(key).copied().unwrap_or(0.0)
    }

    /// Lands finished work; true when anything changed.
    pub fn poll(&mut self) -> bool {
        self.remote.fill();
        let mut changed = false;
        while let Ok((key, depth)) = self.depth_rx.try_recv() {
            self.depths.insert(key, depth);
        }
        while let Ok(done) = self.rx.try_recv() {
            changed = true;
            // A request made before setup couldn't submit to Rune on its worker.
            match done.submit(self.cache.as_deref()) {
                Done::Image(key, image, size) => {
                    self.assets.insert(key, Asset::Ready(image, size));
                }
                Done::Decoding(key, image) => {
                    self.assets.insert(key.clone(), Asset::Ready(image, [0.0, 0.0]));
                    self.decoding.push(key);
                }
                Done::Raster(key, ..) | Done::Bytes(key, _) => {
                    self.assets.insert(key, Asset::Failed("No image cache".into()));
                }
                Done::Failed(key, err) => {
                    if !key.is_empty() {
                        self.assets.insert(key, Asset::Failed(err));
                    }
                }
            }
        }
        // Raster files report their size once Rune's decoder is done.
        let mut still = Vec::new();
        for key in std::mem::take(&mut self.decoding) {
            let Some(Asset::Ready(image, _)) = self.assets.get(&key).cloned() else { continue };
            if let Some(err) = image.error() {
                self.assets.insert(key, Asset::Failed(err.to_string()));
                changed = true;
            } else if let Some([w, h]) = image.size() {
                // Pictures are drawn at their pixel size, as a browser draws them at 1×.
                self.assets.insert(key, Asset::Ready(image, [w as f32, h as f32]));
                changed = true;
            } else {
                still.push(key);
            }
        }
        self.decoding = still;
        changed
    }
}

fn agent(silence: Duration) -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .timeout_resolve(Some(silence))
        .timeout_connect(Some(silence))
        .timeout_per_write(Some(silence))
        .timeout_per_read(Some(silence))
        .timeout_global(Some(FETCH_TIMEOUT))
        .max_idle_connections(REMOTE_AT_ONCE)
        .max_idle_connections_per_host(PER_HOST)
        .user_agent("Mdow");
    ureq::Agent::new_with_config(config.build())
}

fn fetch(agent: &ureq::Agent, url: &str, heard: &Heard) -> Result<Vec<u8>, ureq::Error> {
    let get = || {
        let body = agent.get(url).call()?.into_body();
        let mut body = body.into_with_config().limit(MAX_IMAGE_BYTES).reader();
        let (mut bytes, mut part) = (Vec::new(), vec![0; 64 * 1024]);
        loop {
            *heard.lock().unwrap() = Instant::now();
            match body.read(&mut part)? {
                0 => return Ok(bytes),
                n => bytes.extend_from_slice(&part[..n]),
            }
        }
    };
    // A server can close a kept connection just as it's used again.
    get().or_else(|e| if matches!(e, ureq::Error::Io(_)) { get() } else { Err(e) })
}

fn looks_svg(bytes: &[u8]) -> bool {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(1024)]);
    head.contains("<svg") || (head.trim_start().starts_with("<?xml") && head.contains("svg"))
}

fn decode(key: String, bytes: Vec<u8>, dir: Option<std::path::PathBuf>) -> Done {
    if looks_svg(&bytes) { raster(key, &bytes, dir) } else { Done::Bytes(key, bytes) }
}

fn fontdb() -> Arc<usvg::fontdb::Database> {
    static DB: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    DB.get_or_init(|| {
        let mut db = usvg::fontdb::Database::new();
        db.load_system_fonts();
        for font in crate::theme::FONTS {
            db.load_font_data(font.to_vec());
        }
        db.set_monospace_family(crate::theme::MONO_FAMILY);
        db.set_sans_serif_family(crate::theme::UI_FAMILY);
        Arc::new(db)
    })
    .clone()
}

fn raster(key: String, data: &[u8], dir: Option<std::path::PathBuf>) -> Done {
    let select = usvg::FontResolver::default_font_selector();
    let linked = usvg::ImageHrefResolver::default_string_resolver();
    let options = usvg::Options {
        font_resolver: usvg::FontResolver {
            select_font: Box::new(move |font, db| {
                if db.is_empty() {
                    *db = fontdb();
                }
                select(font, db)
            }),
            ..Default::default()
        },
        image_href_resolver: usvg::ImageHrefResolver {
            // As for a document's own pictures, a drawing mustn't make Windows contact a server.
            resolve_string: Box::new(move |href, options| {
                let path = options.get_abs_path(std::path::Path::new(href));
                let from = options.resources_dir.as_deref().unwrap_or(std::path::Path::new(""));
                if crate::files::reaches_out(&path, from) { None } else { linked(href, options) }
            }),
            ..Default::default()
        },
        resources_dir: dir,
        font_family: crate::theme::UI_FAMILY.to_string(),
        ..usvg::Options::default()
    };
    let tree = match usvg::Tree::from_data(data, &options) {
        Ok(t) => t,
        Err(e) => return Done::Failed(key, e.to_string()),
    };
    let size = tree.size();
    let (lw, lh) = (size.width(), size.height());
    let fit = (MAX_PIXELS / (lw * SCALE)).min(MAX_PIXELS / (lh * SCALE)).min(1.0);
    let scale = SCALE * fit;
    let width = (lw * scale).ceil().max(1.0) as u32;
    let height = (lh * scale).ceil().max(1.0) as u32;
    let Some(mut pixmap) = tiny_skia::Pixmap::new(width, height) else {
        return Done::Failed(key, "The image is empty.".into());
    };
    resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    // Rune takes straight alpha.
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for p in pixmap.pixels() {
        let c = p.demultiply();
        rgba.extend_from_slice(&[c.red(), c.green(), c.blue(), c.alpha()]);
    }
    Done::Raster(key, width, height, rgba, [lw, lh])
}

/// The formula as SVG, and how far it reaches below the baseline in points.
pub fn math_svg(tex: &str, color: &str, size: f32, display: bool) -> Result<(String, f32), String> {
    use latex_rust::{Dim, MathFont, MathStyle, SvgOptions, layout, parse, render_svg};
    static FONT: OnceLock<Option<MathFont>> = OnceLock::new();
    let font =
        FONT.get_or_init(|| MathFont::stix_two_math().ok()).as_ref().ok_or("No math font")?;
    let hex = color.trim_start_matches('#');
    let byte = |i: usize| u8::from_str_radix(hex.get(i..i + 2).unwrap_or("00"), 16).unwrap_or(0);
    let mut options = SvgOptions::new();
    options.font_size_pt = Dim::from_i64(size.round() as i64);
    options.color = latex_rust::Color::rgb(byte(0), byte(2), byte(4));
    options.display = display;
    let ast = parse(tex.trim()).map_err(|e| e.to_string())?;
    let style = if display { MathStyle::Display } else { MathStyle::Text };
    let tree = layout(&ast, font, style).map_err(|e| e.to_string())?;
    let depth = f32::from_bits(tree.depth.to_ieee32_bits()) * size.round();
    let svg = render_svg(&tree, font, &options).map_err(|e| e.to_string())?;
    Ok((svg, depth))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_cache_keeps_what_is_still_wanted() {
        let mut media = Media::default();
        let src = |i| ImageSrc::File(std::path::PathBuf::from(format!("/nonexistent/{i}.png")));
        // A pass as the app makes one: request everything open documents show, then retain it.
        let pass = |media: &mut Media, n| {
            (0..n).for_each(|i| media.request_image(&src(i)));
            media.retain(&(0..n).map(|i| image_key(&src(i))).collect());
        };
        let n = CACHE_LIMIT + 10;
        pass(&mut media, n);
        let began = std::time::Instant::now();
        while media.assets.values().any(|a| matches!(a, Asset::Pending)) {
            assert!(began.elapsed().as_secs() < 10);
            media.poll();
        }
        // The document gains a picture: the ones it had stay.
        pass(&mut media, n + 1);
        assert!((0..n + 1).all(|i| media.get(&image_key(&src(i))).is_some()));
        // It loses most of them: the cache lets go of those.
        pass(&mut media, 5);
        assert!(media.assets.len() < CACHE_LIMIT, "{}", media.assets.len());
    }

    #[test]
    fn thousands_of_requests_share_a_few_threads_and_all_land() {
        // But for those of the tests of remote pictures.
        let threads = || {
            let names = std::fs::read_dir("/proc/self/task").into_iter().flatten().flatten();
            let names = names.filter_map(|t| std::fs::read_to_string(t.path().join("comm")).ok());
            names.filter(|name| !["test-server", "mdow-remote"].contains(&name.trim())).count()
        };
        let before = threads();
        let mut media = Media::default();
        media.setup(Arc::new(|| {}));
        let p = Palette::get(false);
        let files: Vec<ImageSrc> = (0..1500)
            .map(|i| ImageSrc::File(std::path::PathBuf::from(format!("/nonexistent/{i}.png"))))
            .collect();
        files.iter().for_each(|src| media.request_image(src));
        (0..500).for_each(|i| media.request_inline_math(&format!("x^{{{i}}}"), &p, 16.0));
        // Other tests run alongside and have threads of their own, but not hundreds.
        if cfg!(target_os = "linux") {
            assert!(threads() < before + 50, "{before} threads, then {}", threads());
        }
        let began = std::time::Instant::now();
        while media.loading() {
            assert!(began.elapsed().as_secs() < 60, "everything lands");
            std::thread::sleep(std::time::Duration::from_millis(5));
            media.poll();
        }
        assert_eq!(media.assets.len(), 2000);
        assert!(files.iter().all(|f| matches!(media.get(&image_key(f)), Some(Asset::Failed(_)))));
        let formulas = media.assets.values().filter(|a| matches!(a, Asset::Ready(..))).count();
        assert_eq!(formulas, 500);
    }

    use crate::tests::{Server, answer};
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

    /// Polls until `done`, for ten seconds at most.
    fn until(media: &mut Media, what: &str, done: impl Fn(&Media) -> bool) {
        let began = std::time::Instant::now();
        while !done(media) {
            assert!(began.elapsed().as_secs() < 10, "{what}");
            std::thread::sleep(Duration::from_millis(2));
            media.poll();
        }
    }

    fn started(silence: Duration, patience: Duration) -> Media {
        let remote = Remote { queue: Arc::default(), patience };
        let mut media = Media { agent: agent(silence), remote, ..Media::default() };
        media.setup(Arc::new(|| {}));
        media
    }

    fn here(media: &Media, src: &ImageSrc) -> bool {
        matches!(media.get(&image_key(src)), Some(Asset::Ready(..)))
    }

    #[test]
    fn a_silent_server_holds_up_no_other_and_its_pictures_fail_in_the_end() {
        let silent = Server::new(|_, _, _| {
            std::thread::sleep(Duration::from_secs(60));
            false
        });
        let good = Server::new(|_, _, stream| answer(stream, "200 OK", "", 40));
        let mut media = started(Duration::from_secs(2), SILENCE);
        let stuck: Vec<_> = (0..PER_HOST + 1).map(|i| silent.picture(i)).collect();
        let fine: Vec<_> = (0..20).map(|i| good.picture(i)).collect();
        stuck.iter().chain(&fine).for_each(|src| media.request_image(src));
        until(&mut media, "the others come", |m| fine.iter().all(|src| here(m, src)));
        let waits = |src| matches!(media.get(&image_key(src)), Some(Asset::Pending));
        assert!(stuck.iter().all(waits), "before any of the silent server's is given up");
        until(&mut media, "those fail", |m| !m.loading());
        assert!(stuck.iter().all(|s| matches!(media.get(&image_key(s)), Some(Asset::Failed(_)))));
    }

    fn stalling() -> Server {
        Server::new(|head, _, stream| {
            if head.contains("stall") {
                std::thread::sleep(Duration::from_secs(60));
            }
            answer(stream, "200 OK", "", 40)
        })
    }

    /// Polls as an idle window does until `done`: when something lands or `poll_in` says to.
    fn idle_until(media: &mut Media, woken: &Receiver<()>, done: impl Fn(&Media) -> bool) {
        while !done(media) {
            let wait = media.poll_in();
            let landed = woken.recv_timeout(wait.unwrap_or(Duration::from_secs(10))).is_ok();
            assert!(landed || wait.is_some(), "nothing would wake the window");
            media.poll();
        }
    }

    #[test]
    fn pictures_that_stall_hold_up_the_rest_for_a_moment_only() {
        // On the same server, and over enough others to take up all that's fetched at once.
        for (servers, each) in [(1, 8), (5, 6)] {
            let servers: Vec<_> = (0..servers).map(|_| stalling()).collect();
            let other = stalling();
            let good = if servers.len() == 1 { &servers[0] } else { &other };
            let mut media = started(SILENCE, Duration::from_millis(200));
            let fine: Vec<_> = (0..20).map(|i| good.picture(i)).collect();
            let stuck =
                servers.iter().flat_map(|s| (0..each).map(move |i| s.picture(format!("stall{i}"))));
            // The jobs take the waker there is when they're asked for.
            let (wake, woken) = channel();
            let wake = Mutex::new(wake);
            media.setup(Arc::new(move || _ = wake.lock().unwrap().send(())));
            stuck.for_each(|src| media.request_image(&src));
            fine.iter().for_each(|src| media.request_image(src));
            idle_until(&mut media, &woken, |m| fine.iter().all(|src| here(m, src)));
            assert!(media.loading(), "the others are still waited for");
            assert_eq!(media.poll_in(), None, "with nothing left to start, it sleeps");
        }
    }

    #[test]
    fn a_silent_server_is_asked_for_only_so_many_and_leaves_room_for_others() {
        let servers: Vec<_> = (0..4).map(|_| stalling()).collect();
        let mut media = started(SILENCE, Duration::from_millis(5));
        let stall = |media: &mut Media, server: &Server| {
            (0..80).for_each(|i| media.request_image(&server.picture(format!("stall{i}"))));
        };
        let settle = |media: &mut Media| {
            for _ in 0..50 {
                std::thread::sleep(Duration::from_millis(5));
                media.poll();
            }
        };
        stall(&mut media, &servers[0]);
        until(&mut media, "it's asked", |_| servers[0].asked() >= HOST_THREADS);
        settle(&mut media);
        assert_eq!(servers[0].asked(), HOST_THREADS);
        let good = stalling();
        let fine: Vec<_> = (0..20).map(|i| good.picture(i)).collect();
        fine.iter().for_each(|src| media.request_image(src));
        until(&mut media, "the good ones come", |m| fine.iter().all(|src| here(m, src)));
        servers[1..].iter().for_each(|server| stall(&mut media, server));
        let asked = || servers.iter().map(|s| s.asked()).sum::<usize>();
        until(&mut media, "the others are asked", |_| asked() >= REMOTE_THREADS);
        settle(&mut media);
        assert_eq!(asked(), REMOTE_THREADS);
    }

    #[test]
    fn a_slow_but_honest_server_shows_every_picture_asked_for_once() {
        let server = Server::new(|_, _, stream| {
            std::thread::sleep(Duration::from_millis(600));
            answer(stream, "200 OK", "", 40)
        });
        let mut media = started(Duration::from_secs(5), Duration::from_millis(100));
        let all: Vec<_> = (0..20).map(|i| server.picture(i)).collect();
        all.iter().for_each(|src| media.request_image(src));
        until(&mut media, "they come", |m| !m.loading());
        assert!(all.iter().all(|src| here(&media, src)));
        assert_eq!(server.asked(), 20);
    }

    #[test]
    fn a_server_is_asked_for_a_few_at_once_over_connections_used_again() {
        let now = Arc::new((AtomicUsize::new(0), AtomicUsize::new(0)));
        let counts = now.clone();
        let server = Server::new(move |_, _, stream| {
            counts.1.fetch_max(counts.0.fetch_add(1, SeqCst) + 1, SeqCst);
            std::thread::sleep(Duration::from_millis(5));
            counts.0.fetch_sub(1, SeqCst);
            answer(stream, "200 OK", "", 40)
        });
        let mut media = started(SILENCE, SILENCE);
        let all: Vec<_> = (0..60).map(|i| server.picture(i)).collect();
        all.iter().for_each(|src| media.request_image(src));
        until(&mut media, "they come", |m| all.iter().all(|src| here(m, src)));
        assert_eq!(server.asked(), 60);
        assert!(now.1.load(SeqCst) <= PER_HOST, "{} at once", now.1.load(SeqCst));
        assert!(server.connections.load(SeqCst) <= PER_HOST);
        // Its threads end once there's nothing to fetch.
        until(&mut media, "they end", |m| m.remote.queue.lock().unwrap().fetching.is_empty());
    }

    #[test]
    fn a_server_is_the_same_however_its_addresses_are_written() {
        let same = |a: &str, b: &str| assert_eq!(server(a), server(b), "{a} and {b}");
        same("http://a.test/1.png", "http://a.test?pic=1");
        same("http://a.test/1.png", "http://A.Test:80/2.png");
        same("https://a.test/1.png", "https://me:secret@a.test:443/2.png?at=b.test");
        same("http://[::1]:8080/1.png", "http://[::1]:8080?pic=1");
        let other = |a: &str, b: &str| assert_ne!(server(a), server(b), "{a} and {b}");
        other("http://a.test/1.png", "https://a.test/1.png");
        other("http://a.test/1.png", "http://a.test:8080/1.png");
        other("http://a.test/1.png", "http://a.test@b.test/1.png");
        other("http://[::1]/1.png", "http://[::2]/1.png");

        let silent = stalling();
        let mut media = started(SILENCE, SILENCE);
        let at = silent.url.strip_prefix("http://").unwrap();
        for i in 0..PER_HOST {
            for url in [format!("http://{at}?stall={i}"), format!("http://u{i}@{at}/stall")] {
                media.request_image(&ImageSrc::Remote(url));
            }
        }
        until(&mut media, "it's asked", |_| silent.asked() >= PER_HOST);
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(silent.asked(), PER_HOST);
    }

    #[test]
    fn what_the_page_wants_first_is_fetched_first() {
        let (open, gate) = channel::<()>();
        let gate = Mutex::new(gate);
        let server = Server::new(move |_, _, stream| {
            let _ = gate.lock().unwrap().recv();
            answer(stream, "200 OK", "", 40)
        });
        let mut media = started(SILENCE, SILENCE);
        let all: Vec<_> = (0..PER_HOST + 10).map(|i| server.picture(i)).collect();
        all.iter().for_each(|src| media.request_image(src));
        until(&mut media, "as many as may are asked for", |_| server.asked() == PER_HOST);
        media.fetch_in_order(&[image_key(&all[PER_HOST + 9]), image_key(&all[PER_HOST + 4])]);
        for (n, wanted) in [(1, 9), (2, 4), (3, 0)] {
            open.send(()).unwrap();
            until(&mut media, "the next is", |_| server.asked() == PER_HOST + n);
            let path = format!("/{}.svg ", PER_HOST + wanted);
            let asked = server.asked.lock().unwrap().last().unwrap().clone();
            assert!(asked.contains(&path), "{asked} isn't for {path}");
        }
        drop(open);
        until(&mut media, "they all come", |m| all.iter().all(|src| here(m, src)));
    }

    #[test]
    fn a_picture_that_keeps_coming_may_take_long_and_one_that_stops_may_not() {
        let server = Server::new(|head, _, stream| {
            use std::io::Write;
            let body = "<svg xmlns='http://www.w3.org/2000/svg' width='40' height='20'/>";
            let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len());
            for (i, part) in body.as_bytes().chunks(4).enumerate() {
                if head.contains("stops") && i == 3 {
                    std::thread::sleep(Duration::from_secs(60));
                }
                let _ = stream.write_all(part);
                std::thread::sleep(Duration::from_millis(100));
            }
            true
        });
        let mut media = started(Duration::from_secs(1), SILENCE);
        let (slow, stops) = (server.picture("slow"), server.picture("stops"));
        media.request_image(&slow);
        media.request_image(&stops);
        until(&mut media, "both are settled", |m| !m.loading());
        assert!(here(&media, &slow));
        assert!(!here(&media, &stops));
    }

    #[test]
    fn a_kept_connection_closed_as_its_used_is_replaced_once() {
        // Each connection is good for one request, which its answer doesn't say.
        let server = Server::new(|head, before, stream| {
            before % 2 == 0 && !head.contains("never") && answer(stream, "200 OK", "", 40)
        });
        let mut media = started(SILENCE, SILENCE);
        for (name, asked) in [("a", 1), ("b", 3), ("never", 5)] {
            let src = server.picture(name);
            media.request_image(&src);
            until(&mut media, "it's settled", |m| !m.loading());
            assert_eq!((here(&media, &src), server.asked()), (name != "never", asked), "{name}");
        }
    }
}
