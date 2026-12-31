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
/// Once pictures take more bytes than this, those of closed documents go.
const PICTURES_LIMIT: usize = if cfg!(test) { 40 } else { 300 } * 1024 * 1024;
/// The same for remote pictures' files, kept as they came.
const FILES_LIMIT: usize = if cfg!(test) { 300 } else { 100 * 1024 } * 1024;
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
    /// Encoded bytes for Rune's decoder, and the most pixels the picture is drawn across.
    Bytes(String, Arc<[u8]>, f32),
    Decoding(String, rune::Image),
    Image(String, rune::Image, [f32; 2]),
    Failed(String, String),
}

impl Done {
    fn submit(self, cache: Option<&rune::ImageCache>) -> Self {
        match (self, cache) {
            (Self::Bytes(key, bytes, fit), Some(cache)) => {
                // Only JPEGs, which never move.
                let photo = bytes.starts_with(&[0xff, 0xd8]);
                let file = photo.then(|| rune::probe_raster(&bytes, rune::ImageLimits::new()));
                let file = file.and_then(|file| file.ok()?.upright_size);
                let image = match file.map(|file| halved(file, fit)) {
                    Some(size) if Some(size) != file => {
                        let size = size.map(|n| n as f32);
                        cache.load_resized(bytes, size, 1.0, rune::SurfaceFit::Stretch)
                    }
                    _ => cache.load(bytes),
                };
                Self::Decoding(key, image)
            }
            (Self::Raster(key, w, h, rgba, size), Some(cache)) => {
                Self::Image(key, cache.rgba(w, h, rgba), size)
            }
            (other, _) => other,
        }
    }
}

/// The size to decode a picture of `full` pixels at when it's drawn up to `fit` pixels wide: it's
/// halved while that leaves a pixel for each one drawn. The graphics card draws from the same
/// halves of a whole picture, so it looks the same.
fn halved(full: [u32; 2], fit: f32) -> [u32; 2] {
    let drawn = [fit.max(1.0), (fit * full[1] as f32 / full[0] as f32).max(1.0)];
    let mut size = full;
    loop {
        let half = size.map(|n| n / 2);
        if (half[0] as f32) < drawn[0] || (half[1] as f32) < drawn[1] {
            return size;
        }
        size = half;
    }
}

/// Whether `image` has the pixels to be drawn `fit` of them wide, or all its file has.
fn enough(image: &rune::Image, fit: f32) -> bool {
    let (now, file) = (image.size(), image.intrinsic_size());
    now.zip(file).is_none_or(|(now, file)| now[0] >= halved(file.map(|n| n as u32), fit)[0])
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
    decoding: Vec<(String, rune::Image)>,
    /// How much the threads have been given and not done.
    working: usize,
    /// The most pixels a picture in a page is drawn across.
    pub fit: f32,
    /// The pictures being loaded, none of which is loaded twice at once.
    coming: HashSet<String>,
    /// A picture came with too few pixels, `fit` having grown: request them again.
    pub short: bool,
    /// `let_go` has gone through the documents for pictures and for files since they changed, so
    /// what's here is theirs.
    swept: [bool; 2],
    /// The pictures on their way when it last went through for files that no document showed.
    late: HashSet<String>,
    /// The picture opened large, while it's loaded whole beside the page's smaller one.
    opened: Option<String>,
    /// Remote files as they came, so that none is fetched twice.
    fetched: Arc<Mutex<HashMap<String, Arc<[u8]>>>>,
    /// Whether a picture is on the graphics card.
    resident: fn(&rune::Image) -> bool,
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
            working: 0,
            fit: f32::INFINITY,
            coming: HashSet::new(),
            short: false,
            swept: [false; 2],
            late: HashSet::new(),
            opened: None,
            fetched: Default::default(),
            resident: rune::Image::is_resident,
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

/// The key of the picture `key` names, opened large.
fn large_key(key: &str) -> String {
    format!("large:{key}")
}

/// The key of the page's picture, and of its file, for one opened large too.
fn page_key(key: &str) -> &str {
    key.strip_prefix("large:").unwrap_or(key)
}

fn is_picture(key: &str) -> bool {
    key.starts_with("file:") || key.starts_with("url:")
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

    /// Once the cache holds more than `CACHE_LIMIT` besides the pictures that are here, forgets
    /// what isn't in `wanted` and has finished loading. `let_go` and `open` see to those.
    pub fn retain(&mut self, wanted: &HashSet<String>) {
        let picture = |k: &str, a: &Asset| matches!(a, Asset::Ready(..)) && is_picture(page_key(k));
        if self.assets.iter().filter(|(k, a)| !picture(k, a)).count() <= CACHE_LIMIT {
            return;
        }
        self.assets
            .retain(|k, a| picture(k, a) || wanted.contains(k) || matches!(a, Asset::Pending));
        let assets = &self.assets;
        self.depths.retain(|k, _| assets.contains_key(k));
    }

    /// Once pictures take more than `PICTURES_LIMIT`, or their files more than `FILES_LIMIT`,
    /// forgets those that aren't `shown` in an open document. To be called when the documents
    /// `changed` and when something has landed. `shown` goes through all the documents, so it
    /// isn't asked again while only their own pictures come.
    pub fn let_go(&mut self, changed: bool, shown: impl FnOnce() -> HashSet<String>) {
        if changed {
            self.swept = [false; 2];
            self.late.clear();
        }
        let bytes = |asset: &Asset| match asset {
            Asset::Ready(image, _) => image.decoded_bytes(),
            _ => 0,
        };
        let mut fetched = self.fetched.lock().unwrap();
        let pictures = self.assets.values().map(bytes).sum::<usize>() > PICTURES_LIMIT;
        let files = fetched.values().map(|file| file.len()).sum::<usize>() > FILES_LIMIT;
        if !(pictures && !self.swept[0] || files && !self.swept[1]) {
            return;
        }
        let shown = shown();
        // Those still on their way are dropped as they land.
        let goes = |a: &Asset| pictures || matches!(a, Asset::Pending);
        self.assets.retain(|k, a| !is_picture(k) || shown.contains(k) || !goes(a));
        if files {
            fetched.retain(|k, _| shown.contains(k));
            let coming = self.coming.iter().map(|k| page_key(k));
            self.late = coming.filter(|k| !shown.contains(*k)).map(String::from).collect();
        }
        self.swept = [self.swept[0] || pictures, self.swept[1] || files];
    }

    /// Drops what has landed as `key`, and its file, if they were let go on their way.
    fn unwanted(&mut self, key: &str) -> bool {
        if self.late.contains(page_key(key)) {
            self.fetched.lock().unwrap().remove(page_key(key));
        }
        let unwanted = !self.assets.contains_key(key);
        if unwanted {
            self.coming.remove(key);
        }
        unwanted
    }

    /// Loads the picture opened large whole, if the page's is smaller, and lets go of the one
    /// before.
    pub fn open(&mut self, src: Option<&ImageSrc>) {
        let small = |key: &String| matches!(self.assets.get(key), Some(Asset::Ready(image, _)) if !enough(image, f32::INFINITY));
        let key = src.map(image_key).filter(small);
        if self.opened == key {
            return;
        }
        if let Some(before) = std::mem::replace(&mut self.opened, key.clone()) {
            self.assets.remove(&large_key(&before));
        }
        if let (Some(key), Some(src)) = (key, src) {
            let large = large_key(&key);
            self.assets.insert(large.clone(), Asset::Pending);
            self.load(src, large, f32::INFINITY);
        }
    }

    /// The picture `key` names with all its pixels, `size` points large, once it's opened and has
    /// loaded.
    pub fn whole(&self, key: &str, size: [f32; 2]) -> Option<&rune::Image> {
        match self.assets.get(&large_key(key)) {
            Some(Asset::Ready(image, whole)) if *whole == size => Some(image),
            _ => None,
        }
    }

    /// Runs `work` on the remote pool or the local one, and lands what it makes.
    fn spawn(&mut self, remote: bool, work: impl FnOnce() -> Done + Send + 'static) {
        let tx = self.tx.clone();
        let cache = self.cache.clone();
        let waker = self.waker.clone();
        let pool = if remote { &mut self.remote } else { &mut self.local };
        self.working += 1;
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
        match self.assets.get(&key) {
            None => _ = self.assets.insert(key.clone(), Asset::Pending),
            // Drawn wider than it was. What's here shows until the next has come.
            Some(Asset::Ready(image, _)) if !enough(image, self.fit) => {}
            Some(_) => return,
        }
        self.load(src, key, self.fit);
    }

    /// Loads `src` as `key`, to be drawn up to `fit` pixels wide, unless it's on its way.
    fn load(&mut self, src: &ImageSrc, key: String, fit: f32) {
        if !self.coming.insert(key.clone()) {
            return;
        }
        match src.clone() {
            ImageSrc::Missing => {
                self.fail(key, "No image".into());
            }
            ImageSrc::File(path) => {
                let dir = path.parent().map(|p| p.to_path_buf());
                self.spawn(false, move || {
                    match crate::files::read_bounded(&path, MAX_IMAGE_BYTES) {
                        Ok(bytes) => decode(key, bytes.into(), dir, fit),
                        Err(e) => Done::Failed(key, e.title().to_string()),
                    }
                });
            }
            ImageSrc::Remote(url) => {
                let (fetched, file) = (self.fetched.clone(), image_key(src));
                let here = fetched.lock().unwrap().get(&file).cloned();
                if let Some(bytes) = here {
                    return self.spawn(false, move || decode(key, bytes, None, fit));
                }
                self.spawn(true, move || match fetch(&url, FETCH_TIMEOUT) {
                    Ok(bytes) => {
                        let bytes: Arc<[u8]> = bytes.into();
                        fetched.lock().unwrap().insert(file, bytes.clone());
                        decode(key, bytes, None, fit)
                    }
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
        self.working > 0 || !self.decoding.is_empty()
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
            self.working -= 1;
            // A request made before setup couldn't submit to Rune on its worker.
            match done.submit(self.cache.as_deref()) {
                Done::Image(key, image, size) => {
                    if self.unwanted(&key) {
                        continue;
                    }
                    self.coming.remove(&key);
                    self.assets.insert(key, Asset::Ready(image, size));
                }
                Done::Decoding(key, image) => self.decoding.push((key, image)),
                Done::Raster(key, ..) | Done::Bytes(key, ..) => {
                    self.fail(key, "No image cache".into());
                }
                Done::Failed(key, err) => self.fail(key, err),
            }
        }
        // Raster files report their size once Rune's decoder is done.
        let mut still = Vec::new();
        for (key, image) in std::mem::take(&mut self.decoding) {
            if let Some(err) = image.error() {
                self.fail(key, err.to_string());
                changed = true;
                continue;
            }
            // Pictures are drawn at their file's pixel size, as a browser draws them at 1×.
            let Some(size) = image.intrinsic_size() else {
                still.push((key, image));
                continue;
            };
            if self.unwanted(&key) {
                continue;
            }
            let page = page_key(&key);
            if let Some(Asset::Ready(now, _)) = self.assets.get(page) {
                // Until it's on the graphics card nothing would show where the one here does.
                if (self.resident)(now) && !(self.resident)(&image) {
                    image.warm();
                    still.push((key, image));
                    continue;
                }
            }
            self.coming.remove(&key);
            // One with no more pixels than the last won't gain any by being asked for again.
            let before = match self.assets.get(page) {
                Some(Asset::Ready(before, _)) => before.size(),
                _ => None,
            };
            self.short |= page == key && image.size() > before && !enough(&image, self.fit);
            self.assets.insert(key, Asset::Ready(image, size));
            changed = true;
        }
        self.decoding = still;
        changed
    }

    /// Notes that `key` couldn't be loaded, unless there's a smaller one of it.
    fn fail(&mut self, key: String, err: String) {
        self.coming.remove(&key);
        self.fetched.lock().unwrap().remove(page_key(&key));
        if let Some(asset @ Asset::Pending) = self.assets.get_mut(&key) {
            *asset = Asset::Failed(err);
        }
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

fn decode(key: String, bytes: Arc<[u8]>, dir: Option<std::path::PathBuf>, fit: f32) -> Done {
    if looks_svg(&bytes) { raster(key, &bytes, dir) } else { Done::Bytes(key, bytes, fit) }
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

    use crate::tests::{TempDir, jpeg};

    fn land(media: &mut Media) {
        let began = std::time::Instant::now();
        while media.loading() {
            assert!(began.elapsed().as_secs() < 20, "everything lands");
            std::thread::sleep(std::time::Duration::from_millis(5));
            media.poll();
        }
    }

    /// The pixels held of `src` and its size in points, unless it's still loading.
    fn held(media: &Media, src: &ImageSrc) -> Option<([u32; 2], [f32; 2])> {
        match media.get(&image_key(src)) {
            Some(Asset::Ready(image, size)) => Some((image.size().unwrap(), *size)),
            _ => None,
        }
    }

    #[test]
    fn a_picture_is_halved_while_a_pixel_is_left_for_each_one_drawn() {
        assert_eq!(halved([4000, 3000], 1440.0), [2000, 1500]);
        assert_eq!(halved([4000, 3000], 1000.0), [1000, 750]);
        assert_eq!(halved([4000, 3000], 1000.5), [2000, 1500]);
        assert_eq!(halved([700, 500], 1440.0), [700, 500], "never more than it has");
        assert_eq!(halved([4000, 3000], f32::INFINITY), [4000, 3000]);
        // Both sides are rounded down, and either can be the one that's short.
        assert_eq!(halved([3998, 2667], 1999.0), [3998, 2667]);
        assert_eq!(halved([3999, 1], 10.0), [3999, 1]);
    }

    #[test]
    fn only_photos_are_made_smaller_and_every_picture_keeps_its_size_in_points() {
        let dir = TempDir::new("sizes");
        let png = rune::encode_png_rgba8(1600, 1200, &vec![200; 1600 * 1200 * 4]).unwrap();
        let mut media = Media { fit: 500.0, ..Media::default() };
        media.setup(Arc::new(|| {}));
        for (name, bytes, pixels, points) in [
            ("photo.jpg", jpeg(1600, 1200, 1, 0), [800, 600], [1600.0, 1200.0]),
            ("turned.jpg", jpeg(1600, 1200, 6, 0), [600, 800], [1200.0, 1600.0]),
            ("small.jpg", jpeg(400, 300, 1, 0), [400, 300], [400.0, 300.0]),
            ("shot.png", png, [1600, 1200], [1600.0, 1200.0]),
        ] {
            std::fs::write(dir.join(name), bytes).unwrap();
            let src = ImageSrc::File(dir.join(name));
            media.request_image(&src);
            land(&mut media);
            assert_eq!(held(&media, &src), Some((pixels, points)), "{name}");
        }
        // The file is gone by the time more of it is needed: what's here stays.
        let photo = ImageSrc::File(dir.join("photo.jpg"));
        std::fs::remove_file(dir.join("photo.jpg")).unwrap();
        media.fit = 1000.0;
        media.request_image(&photo);
        land(&mut media);
        assert_eq!(held(&media, &photo), Some(([800, 600], [1600.0, 1200.0])));
    }

    #[test]
    fn a_photo_is_loaded_once_at_a_time_while_the_window_is_dragged_wider() {
        let dir = TempDir::new("drag");
        let photo = ImageSrc::File(dir.join("photo.jpg"));
        std::fs::write(dir.join("photo.jpg"), jpeg(3200, 2400, 1, 0)).unwrap();
        let mut media = Media { fit: 800.0, ..Media::default() };
        media.setup(Arc::new(|| {}));
        media.request_image(&photo);
        land(&mut media);
        for fit in 801..=2000 {
            media.fit = fit as f32;
            media.request_image(&photo);
            assert_eq!(media.working, 1);
        }
        land(&mut media);
        // That was for where the drag began.
        assert!(std::mem::take(&mut media.short));
        media.request_image(&photo);
        assert_eq!(media.working, 1);
        land(&mut media);
        assert!(!media.short);
        assert_eq!(held(&media, &photo), Some(([3200, 2400], [3200.0, 2400.0])));
    }

    #[test]
    fn a_larger_photo_waits_for_the_graphics_card_while_the_one_before_shows() {
        let dir = TempDir::new("resident");
        let photo = ImageSrc::File(dir.join("photo.jpg"));
        std::fs::write(dir.join("photo.jpg"), jpeg(3200, 2400, 1, 0)).unwrap();
        // Only the first one is on it.
        let resident = |image: &rune::Image| image.size() == Some([1600, 1200]);
        let mut media = Media { fit: 1440.0, resident, ..Media::default() };
        media.setup(Arc::new(|| {}));
        media.request_image(&photo);
        land(&mut media);
        media.fit = 2000.0;
        media.request_image(&photo);
        media.open(Some(&photo));
        let decoded = |m: &Media| m.decoding.iter().filter(|(_, i)| i.size().is_some()).count();
        let began = std::time::Instant::now();
        while decoded(&media) < 2 {
            assert!(began.elapsed().as_secs() < 20, "both are decoded");
            media.poll();
        }
        media.poll();
        assert_eq!(held(&media, &photo), Some(([1600, 1200], [3200.0, 2400.0])));
        assert!(media.whole(&image_key(&photo), [3200.0, 2400.0]).is_none());
        media.resident = |_| true;
        media.poll();
        assert_eq!(held(&media, &photo), Some(([3200, 2400], [3200.0, 2400.0])));
        assert!(media.whole(&image_key(&photo), [3200.0, 2400.0]).is_some());
    }

    #[test]
    fn a_photo_past_runes_limits_is_loaded_once_and_shows_when_its_whole_file_does() {
        let dir = TempDir::new("limits");
        for (w, h) in [(9000, 100), (16000, 12000), (8192, 8192)] {
            let photo = ImageSrc::File(dir.join(format!("{w}.jpg")));
            std::fs::write(dir.join(format!("{w}.jpg")), jpeg(w, h, 1, 0)).unwrap();
            for fit in [1440.0, 5000.0, f32::INFINITY] {
                let mut media = Media { fit, ..Media::default() };
                media.setup(Arc::new(|| {}));
                let mut loads = 0;
                while loads == 0 || std::mem::take(&mut media.short) {
                    media.request_image(&photo);
                    loads += media.working;
                    land(&mut media);
                }
                assert_eq!(loads, 1);
                let whole = media.cache.as_ref().unwrap().load(jpeg(w, h, 1, 0));
                while whole.error().is_none() && whole.intrinsic_size().is_none() {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                let points = held(&media, &photo).map(|(_, points)| points);
                assert_eq!(points, whole.intrinsic_size(), "{w}x{h} at {fit}");
            }
        }
    }

    #[test]
    fn a_photo_that_comes_no_larger_than_it_was_is_not_asked_for_again() {
        let mut media = Media::default();
        media.setup(Arc::new(|| {}));
        media.assets.insert("file:photo.jpg".into(), Asset::Pending);
        for short in [true, false] {
            let cache = media.cache.as_ref().unwrap();
            let small = jpeg(800, 600, 1, 0);
            let small = cache.load_resized(small, [400.0, 300.0], 1.0, rune::SurfaceFit::Stretch);
            media.decoding.push(("file:photo.jpg".into(), small));
            land(&mut media);
            assert_eq!(std::mem::take(&mut media.short), short);
        }
    }

    #[test]
    fn pictures_no_document_shows_go_once_there_are_many() {
        let dir = TempDir::new("many");
        // About 10 MB each, decoded.
        let photos: Vec<ImageSrc> = (0..8)
            .map(|n| {
                let path = dir.join(format!("{n}.jpg"));
                std::fs::write(&path, jpeg(1600, 1200, 1, n)).unwrap();
                ImageSrc::File(path)
            })
            .collect();
        let mut media = Media::default();
        media.setup(Arc::new(|| {}));
        let mut left = |here: &[ImageSrc], shown: &[ImageSrc]| {
            here.iter().for_each(|src| media.request_image(src));
            land(&mut media);
            media.let_go(true, || shown.iter().map(image_key).collect());
            photos.iter().filter(|src| held(&media, src).is_some()).count()
        };
        assert_eq!(left(&photos[..3], &[]), 3, "there's room for a few");
        assert_eq!(left(&photos, &photos), 8, "a document keeps all of its own");
        assert_eq!(left(&[], &photos[..5]), 5);
    }

    #[test]
    fn documents_are_gone_through_once_however_many_pictures_land() {
        let dir = TempDir::new("walks");
        // About 10 MB each, decoded: the first 8 are more than the limit.
        let photos: Vec<ImageSrc> = (0..12)
            .map(|n| {
                let path = dir.join(format!("{n}.jpg"));
                std::fs::write(&path, jpeg(1600, 1200, 1, n)).unwrap();
                ImageSrc::File(path)
            })
            .collect();
        let mut media = Media::default();
        media.setup(Arc::new(|| {}));
        let mut walks = 0;
        // The document open has the first 8 photos.
        let mut go = |media: &mut Media, asked: &[ImageSrc]| {
            asked.iter().for_each(|src| media.request_image(src));
            let mut changed = true;
            while changed || media.loading() {
                media.let_go(changed, || {
                    walks += 1;
                    photos[..8].iter().map(image_key).collect()
                });
                changed = false;
                while !media.poll() && media.loading() {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
            }
            (walks, photos.iter().filter(|src| held(media, src).is_some()).count())
        };
        assert_eq!(go(&mut media, &photos[..8]), (1, 8));
        // The rest are of a document that's closed before they come.
        assert_eq!(go(&mut media, &photos[8..]), (2, 8));
        assert!(media.coming.is_empty());
    }

    /// A server answering each path with the file `answer` gives, if any: its address, and how
    /// often it was asked.
    fn serve(
        answer: impl Fn(&str) -> Option<Vec<u8>> + Send + 'static,
    ) -> (String, Arc<std::sync::atomic::AtomicUsize>) {
        use std::io::{Read, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", server.local_addr().unwrap());
        let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = asked.clone();
        std::thread::spawn(move || {
            for mut stream in server.incoming().flatten() {
                let mut head = [0; 4096];
                let n = stream.read(&mut head).unwrap_or(0);
                let head = String::from_utf8_lossy(&head[..n]);
                count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(body) = answer(head.split(' ').nth(1).unwrap_or("")) else { continue };
                let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n", body.len());
                let _ = stream.write_all(format!("{head}Connection: close\r\n\r\n").as_bytes());
                let _ = stream.write_all(&body);
            }
        });
        (address, asked)
    }

    /// Photo `n` of 3200 by 2400 pixels for the path `/n`, about 30 KB.
    fn numbered(path: &str) -> Option<Vec<u8>> {
        Some(jpeg(3200, 2400, 1, path[1..].parse().ok()?))
    }

    #[test]
    fn a_remote_picture_is_fetched_once() {
        let (address, asked) = serve(numbered);
        let photos: Vec<_> = (0..8).map(|n| ImageSrc::Remote(format!("{address}/{n}"))).collect();
        let mut media = Media { fit: 1440.0, ..Media::default() };
        media.setup(Arc::new(|| {}));
        let all = |media: &mut Media, pixels: [u32; 2]| {
            media.short = true;
            while std::mem::take(&mut media.short) {
                photos.iter().for_each(|src| media.request_image(src));
                land(media);
            }
            for src in &photos {
                assert_eq!(held(media, src), Some((pixels, [3200.0, 2400.0])));
            }
        };
        // The window grows while they're on their way.
        media.fit = 700.0;
        photos.iter().for_each(|src| media.request_image(src));
        media.fit = 1440.0;
        all(&mut media, [1600, 1200]);
        media.let_go(true, HashSet::new);
        assert!(photos.iter().all(|src| held(&media, src).is_none()), "they're let go");
        all(&mut media, [1600, 1200]);
        media.open(Some(&photos[0]));
        land(&mut media);
        let whole = media.whole(&image_key(&photos[0]), [3200.0, 2400.0]);
        assert_eq!(whole.and_then(|i| i.size()), Some([3200, 2400]));
        media.fit = 2000.0;
        all(&mut media, [3200, 2400]);
        assert_eq!(asked.load(std::sync::atomic::Ordering::Relaxed), 8);
    }

    #[test]
    fn remote_files_of_closed_documents_are_kept_up_to_a_limit() {
        let (address, asked) = serve(|path| match path {
            "/portal" => Some(b"<html>Sign in to the Wi-Fi</html>".to_vec()),
            _ => numbered(path),
        });
        let asked = || asked.load(std::sync::atomic::Ordering::Relaxed);
        let mut media = Media { fit: 1440.0, ..Media::default() };
        media.setup(Arc::new(|| {}));
        // Opens document `d`, which has 4 photos, in the place of the one before.
        let mut read = |d: usize| {
            let shown: Vec<_> =
                (d * 4..d * 4 + 4).map(|n| ImageSrc::Remote(format!("{address}/{n}"))).collect();
            shown.iter().for_each(|src| media.request_image(src));
            media.let_go(true, || shown.iter().map(image_key).collect());
            land(&mut media);
            media.let_go(false, || shown.iter().map(image_key).collect());
            let kept = media.fetched.lock().unwrap().values().map(|f| f.len()).sum::<usize>();
            assert!(kept <= FILES_LIMIT, "{kept}");
            assert!(shown.iter().all(|src| held(&media, src).is_some()));
        };
        (0..12).for_each(&mut read);
        assert_eq!(asked(), 48);
        read(10);
        assert_eq!(asked(), 48, "the last few are still here");
        read(0);
        assert_eq!(asked(), 52);

        // A document with more than the limit is open, and another closed before its photos come.
        let photos: Vec<_> =
            (100..124).map(|n| ImageSrc::Remote(format!("{address}/{n}"))).collect();
        let shown = || photos[..20].iter().map(image_key).collect();
        photos[..20].iter().for_each(|src| media.request_image(src));
        land(&mut media);
        photos[20..].iter().for_each(|src| media.request_image(src));
        media.let_go(true, shown);
        land(&mut media);
        media.let_go(false, shown);
        assert_eq!(media.fetched.lock().unwrap().keys().cloned().collect::<HashSet<_>>(), shown());

        let portal = ImageSrc::Remote(format!("{address}/portal"));
        media.request_image(&portal);
        land(&mut media);
        assert!(matches!(media.get(&image_key(&portal)), Some(Asset::Failed(_))));
        assert!(!media.fetched.lock().unwrap().contains_key(&image_key(&portal)));
    }

    #[test]
    fn a_file_that_comes_after_its_document_closed_is_not_kept() {
        // Photo 0 is answered once `gate` is open, and with a page to sign in while `portal`.
        let (gate, portal) = (Arc::new(Mutex::new(())), Arc::new(Mutex::new(false)));
        let (held_back, sign_in) = (gate.clone(), portal.clone());
        let (address, asked) = serve(move |path| {
            let _open = (path == "/0").then(|| held_back.lock());
            let portal = path == "/0" && *sign_in.lock().unwrap();
            if portal {
                Some(b"<html>Sign in to the Wi-Fi</html>".to_vec())
            } else {
                numbered(path)
            }
        });
        // One document has photo 0. The other's files are over the limit, its pictures aren't.
        let photos: Vec<_> = (0..13).map(|n| ImageSrc::Remote(format!("{address}/{n}"))).collect();
        let other = || photos[1..].iter().map(image_key).collect::<HashSet<_>>();
        let both = || photos.iter().map(image_key).collect::<HashSet<_>>();
        let mut media = Media { fit: 300.0, ..Media::default() };
        media.setup(Arc::new(|| {}));
        photos.iter().for_each(|src| media.request_image(src));
        land(&mut media);
        let files = |media: &Media| -> HashSet<String> {
            media.fetched.lock().unwrap().keys().cloned().collect()
        };
        // Photo 0 is shown again and `ask`ed for with more pixels, and closed before it comes.
        let late = |media: &mut Media, ask: &dyn Fn(&mut Media)| {
            media.let_go(true, other);
            assert_eq!(files(media), other(), "its file went, but not its picture");
            assert!(held(media, &photos[0]).is_some());
            let shut = gate.lock().unwrap();
            media.let_go(true, both);
            let before = media.working;
            ask(media);
            assert_eq!(media.working, before + 1);
            media.open(None);
            media.let_go(true, other);
            drop(shut);
            land(media);
            media.let_go(false, other);
            assert_eq!(files(media), other());
        };
        late(&mut media, &|media| {
            media.fit = 700.0;
            media.request_image(&photos[0]);
        });
        late(&mut media, &|media| media.open(Some(&photos[0])));
        assert_eq!(asked.load(std::sync::atomic::Ordering::Relaxed), 15);

        // A page to sign in that comes for the one opened large isn't taken for its file.
        *portal.lock().unwrap() = true;
        media.let_go(true, both);
        media.open(Some(&photos[0]));
        land(&mut media);
        assert_eq!(files(&media), other());
        assert!(held(&media, &photos[0]).is_some());
    }

    #[test]
    fn formulas_are_limited_by_number_and_pictures_only_by_size() {
        let (address, asked) = serve(numbered);
        let photo = ImageSrc::Remote(format!("{address}/0"));
        let mut media = Media { fit: 300.0, ..Media::default() };
        media.setup(Arc::new(|| {}));
        media.request_image(&photo);
        land(&mut media);
        media.open(Some(&photo));
        land(&mut media);
        let failed = || Asset::Failed(String::new());
        for n in 0..=CACHE_LIMIT {
            let here = media.get(&image_key(&photo)).cloned().unwrap();
            media.assets.insert(format!("file:{n}"), here);
        }
        media.assets.insert("math:0".into(), failed());
        media.retain(&HashSet::new());
        assert!(media.assets.contains_key("math:0"), "many pictures leave formulas be");
        for n in 0..=CACHE_LIMIT {
            media.assets.insert(format!("math:{n}"), failed());
        }
        media.retain(&["math:7".to_string()].into());
        let formulas: Vec<_> = media.assets.keys().filter(|k| k.starts_with("math:")).collect();
        assert_eq!(formulas, ["math:7"]);
        assert!(held(&media, &photo).is_some());
        assert!(media.whole(&image_key(&photo), [3200.0, 2400.0]).is_some());
        media.fit = 700.0;
        media.request_image(&photo);
        land(&mut media);
        assert_eq!(asked.load(std::sync::atomic::Ordering::Relaxed), 1, "its file is still here");
    }

    /// Goes on as the app does, at random: documents open and close, the window and its display
    /// change, pictures open large and their files come, go and change, while loads land late.
    #[test]
    fn whatever_happens_pictures_end_up_sharp_and_are_loaded_only_for_more_pixels() {
        use rune_rand::WyRand;
        use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
        static ON_CARD: AtomicU32 = AtomicU32::new(0);
        const FILES: usize = 8;
        // The last three files are remote, and any two of them are over the limit for files.
        const LOCAL: usize = 5;
        let folder = Arc::new(Mutex::new(std::path::PathBuf::new()));
        let served = folder.clone();
        let (address, _) = serve(move |path| {
            let mut file = std::fs::read(served.lock().unwrap().join(&path[1..])).ok()?;
            file.resize(FILES_LIMIT * 2 / 3, 0);
            Some(file)
        });
        let cases = std::env::var("CASES").map_or(40, |n| n.parse().unwrap());
        for seed in 0..cases {
            let mut rng = WyRand::new(seed);
            let mut any = |n: usize| (rng.next_u64() % n as u64) as usize;
            let dir = TempDir::new("random");
            *folder.lock().unwrap() = dir.to_path_buf();
            let src: Vec<_> = (0..FILES)
                .map(|i| match i {
                    0..LOCAL => ImageSrc::File(dir.join(format!("{i}.jpg"))),
                    _ => ImageSrc::Remote(format!("{address}/{i}.jpg")),
                })
                .collect();
            let mut changed = [false; FILES];
            let write = |i: usize, how: usize, version: u8| {
                let path = dir.join(format!("{i}.jpg"));
                let [w, h] = [[1600, 1200], [1599, 1067], [900, 1300], [300, 200]][how % 4];
                match how {
                    8 => _ = std::fs::remove_file(path),
                    9 => std::fs::write(path, b"\xff\xd8broken").unwrap(),
                    _ => std::fs::write(path, jpeg(w, h, 1, version)).unwrap(),
                }
                (how < 8).then_some([w as u32, h as u32])
            };
            // Each file's size, unless it's missing or broken.
            let mut files: [_; FILES] = std::array::from_fn(|i| write(i, any(10), 0));
            let mut media = Media { fit: 300.0, ..Media::default() };
            media.resident = |image| {
                let on = ON_CARD.load(Relaxed);
                on == u32::MAX || image.size().is_some_and(|[w, _]| (w + on).is_multiple_of(3))
            };
            media.setup(Arc::new(|| {}));
            // Document `d` shows files `d` to `d + 3`.
            let mut open = [true, false, false, false, false];
            let mut large = None;
            let (mut before, mut changes, mut walks) = (Vec::new(), 0, 0);
            // How wide each was last loaded: unless it's opened anew or its file changes, each load
            // is for more pixels than the one before.
            let mut asked = [0; FILES];
            for step in 0..60 {
                let last = step == 59;
                ON_CARD.store(if last { u32::MAX } else { any(3) as u32 }, Relaxed);
                match any(8) {
                    0..3 => media.fit = (300 + any(700)) as f32 * [1.0, 1.5, 2.0][any(3)],
                    3 | 4 => {
                        let d = any(open.len());
                        open[d] = !open[d];
                    }
                    5 => large = (any(3) > 0).then(|| any(FILES)),
                    6 => {
                        let i = any(FILES);
                        files[i] = write(i, any(10), step);
                        (changed[i], asked[i]) = (true, 0);
                    }
                    _ => std::thread::sleep(std::time::Duration::from_millis(any(4) as u64)),
                }
                let shows = |i: usize| (0..open.len()).any(|d| open[d] && (d..d + 4).contains(&i));
                let shown: Vec<usize> = (0..FILES).filter(|i| shows(*i)).collect();
                if last {
                    // A file that was broken as it was read, and isn't now, is tried again.
                    land(&mut media);
                    media.retry(|_| true);
                }
                let mut passes = 0;
                loop {
                    let had: Vec<_> =
                        shown.iter().filter(|i| held(&media, &src[**i]).is_some()).collect();
                    let landed = media.poll();
                    if last {
                        land(&mut media);
                    }
                    let again = std::mem::take(&mut media.short);
                    // The app asks once more only when one came too small.
                    let asks = if passes == 0 || again { &shown[..] } else { &[] };
                    for &i in asks {
                        if !media.assets.contains_key(&image_key(&src[i])) {
                            asked[i] = 0;
                        }
                        let before = media.working;
                        media.request_image(&src[i]);
                        // One whose file is gone is tried each time.
                        if let Some(file) = files[i]
                            && media.working > before
                        {
                            // A remote one is loaded from what was fetched.
                            let file = match held(&media, &src[i]) {
                                Some((_, points)) => points.map(|n| n as u32),
                                None => file,
                            };
                            let needs = halved(file, media.fit)[0];
                            let last = std::mem::replace(&mut asked[i], needs);
                            assert!(needs > last, "{seed}: {i} is loaded again for {needs}");
                        }
                    }
                    media.open(large.filter(|i| shown.contains(i)).map(|i| &src[i]));
                    let moved = before != shown;
                    if moved || landed || last {
                        before.clone_from(&shown);
                        changes += moved as usize;
                        media.let_go(moved, || {
                            walks += 1;
                            shown.iter().map(|i| image_key(&src[*i])).collect()
                        });
                    }
                    assert!(had.iter().all(|i| held(&media, &src[**i]).is_some()), "{seed}: gone");
                    let landing = media.working + media.decoding.len();
                    assert_eq!(media.coming.len(), landing, "{seed}: one is loaded twice at once");
                    if landing == 0 {
                        let shows = |k: &String| shown.iter().any(|i| *k == image_key(&src[*i]));
                        let ready = |(k, a): (&String, &Asset)| match a {
                            Asset::Ready(image, _) if is_picture(k) => {
                                Some((k.clone(), image.decoded_bytes()))
                            }
                            _ => None,
                        };
                        let pictures: Vec<_> = media.assets.iter().filter_map(ready).collect();
                        let files = media.fetched.lock().unwrap();
                        let files = files.iter().map(|(k, file)| (k.clone(), file.len())).collect();
                        for (kept, limit) in [(pictures, PICTURES_LIMIT), (files, FILES_LIMIT)] {
                            let bytes = kept.iter().map(|(_, bytes)| bytes).sum::<usize>();
                            let theirs = kept.iter().all(|(k, _)| shows(k));
                            assert!(
                                bytes <= limit || theirs,
                                "{seed}: {bytes} of {limit} are kept"
                            );
                        }
                    }
                    passes += 1;
                    if !last || !(again || media.loading()) {
                        break;
                    }
                    assert!(passes < 10, "{seed}: it never settles");
                }
                if !last {
                    continue;
                }
                assert!(!media.assets.values().any(|a| matches!(a, Asset::Pending)), "{seed}");
                assert!(walks <= 2 * changes, "{seed}: {walks} walks for {changes} changes");
                for &i in &shown {
                    let Some(file) = files[i] else { continue };
                    // A remote one that failed isn't fetched again.
                    if i >= LOCAL && changed[i] && held(&media, &src[i]).is_none() {
                        continue;
                    }
                    let (pixels, points) = held(&media, &src[i]).unwrap_or_else(|| {
                        let why = match media.get(&image_key(&src[i])) {
                            Some(Asset::Failed(why)) => why,
                            _ => "it's not there",
                        };
                        panic!("{seed}: {i} doesn't show: {why}")
                    });
                    assert!(pixels[0] as f32 >= media.fit.min(points[0]), "{seed}: {i} is soft");
                    if large == Some(i) && !changed[i] {
                        let whole = media.whole(&image_key(&src[i]), points);
                        assert_eq!(whole.map_or(Some(pixels), |w| w.size()), Some(file), "{seed}");
                    }
                }
            }
        }
    }

    #[test]
    fn thousands_of_requests_share_a_few_threads_and_all_land() {
        let threads = || std::fs::read_dir("/proc/self/task").map_or(0, |d| d.count());
        let before = threads();
        let mut media = Media::default();
        // Threads that have done something stay until they're counted.
        let (counted, gate) = channel::<()>();
        let gate = Mutex::new(gate);
        media.setup(Arc::new(move || {
            let _ = gate.lock().unwrap().recv_timeout(std::time::Duration::from_secs(10));
        }));
        let p = Palette::get(false);
        let files: Vec<ImageSrc> = (0..1500)
            .map(|i| ImageSrc::File(std::path::PathBuf::from(format!("/nonexistent/{i}.png"))))
            .collect();
        files.iter().for_each(|src| media.request_image(src));
        (0..500).for_each(|i| media.request_inline_math(&format!("x^{{{i}}}"), &p, 16.0));
        // Other tests run alongside and have threads of their own, but not hundreds.
        if cfg!(target_os = "linux") {
            assert!(threads() < before + 200, "{before} threads, then {}", threads());
        }
        drop(counted);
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
