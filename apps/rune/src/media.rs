//! Images and display math, made off the main thread and shown as Rune images.
//!
//! Raster files decode on Rune's image worker. SVG (local, remote, and every formula) is
//! rasterised here by resvg at twice its size, with the system fonts loaded, so badges keep their
//! text. Remote files are fetched with ureq. The work runs on a few threads, with remote files on
//! their own, so a slow server doesn't hold up what's on disk.

use crate::doc::ImageSrc;
use crate::theme::Palette;
use resvg::{tiny_skia, usvg};
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};

/// Pixels per point for everything this module rasterises.
pub const SCALE: f32 = 2.0;
const MAX_PIXELS: f32 = 8192.0;
const CACHE_LIMIT: usize = 600;
/// The most bytes read for one picture, from disk or the web.
const MAX_IMAGE_BYTES: u64 = 32 * 1024 * 1024;
/// How long a remote picture may take, so a server that never answers doesn't leave it loading.
const FETCH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);
/// Threads fetching remote files at once.
const REMOTE_THREADS: usize = 4;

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
    remote: Pool,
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
            remote: Pool::new(REMOTE_THREADS),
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

    /// Runs `work` on the remote pool or the local one, and lands what it makes.
    fn spawn(&mut self, remote: bool, work: impl FnOnce() -> Done + Send + 'static) {
        let tx = self.tx.clone();
        let cache = self.cache.clone();
        let waker = self.waker.clone();
        let pool = if remote { &mut self.remote } else { &mut self.local };
        pool.run(Box::new(move || {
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
        }));
    }

    pub fn request_image(&mut self, src: &ImageSrc) {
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
                self.spawn(false, move || {
                    match crate::files::read_bounded(&path, MAX_IMAGE_BYTES) {
                        Ok(bytes) => decode(key, bytes, dir),
                        Err(e) => Done::Failed(key, e.title().to_string()),
                    }
                });
            }
            ImageSrc::Remote(url) => {
                self.spawn(true, move || match fetch(&url, FETCH_TIMEOUT) {
                    Ok(bytes) => decode(key, bytes, None),
                    Err(e) => Done::Failed(key, e),
                });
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
        self.spawn(false, move || match math_svg(&tex, &color, size, true) {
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
        self.spawn(false, move || match math_svg(&tex, &color, set, false) {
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

fn fetch(url: &str, timeout: std::time::Duration) -> Result<Vec<u8>, String> {
    let config = ureq::Agent::config_builder().timeout_global(Some(timeout)).build();
    let agent = ureq::Agent::new_with_config(config);
    let response = agent.get(url).header("User-Agent", "Mdow").call().map_err(|e| e.to_string())?;
    response
        .into_body()
        .with_config()
        .limit(MAX_IMAGE_BYTES)
        .read_to_vec()
        .map_err(|e| e.to_string())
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
        let threads = || std::fs::read_dir("/proc/self/task").map_or(0, |d| d.count());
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

    #[test]
    fn a_server_that_never_answers_times_out() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/x.png", server.local_addr().unwrap());
        let started = std::time::Instant::now();
        assert!(fetch(&url, std::time::Duration::from_millis(300)).is_err());
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
        drop(server);
    }
}
