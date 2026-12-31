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
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};
use ureq::http::Uri;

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
/// How long a server may send nothing before its picture has failed.
const SILENCE: Duration = Duration::from_secs(30);
/// How long a remote picture may take while it keeps coming: the largest at 60 KB a second.
const FETCH_TIMEOUT: Duration = Duration::from_secs(600);
/// Remote pictures fetched at once.
const REMOTE_AT_ONCE: usize = 24;
/// Pictures fetched at once from one server. With more, a slow line shows its first ones later.
const PER_HOST: usize = 4;
/// How long a server may send nothing before its picture no longer counts towards those two.
const PATIENCE: Duration = Duration::from_secs(3);
/// The most pictures asked for at once with those of silent servers, from one server and in all,
/// so that a struggling one isn't asked for ever more and leaves room for the others.
const HOST_THREADS: usize = 12;
const REMOTE_THREADS: usize = 32;
/// Remote pictures drawn at once, each on the thread that fetched it: an SVG takes its pixels'
/// memory twice over until it's done.
const DRAWN_AT_ONCE: usize = 4;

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
    /// Its server didn't answer, or stopped halfway.
    Unanswered(String, u64, String),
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
    /// Where the first picture is whose server isn't busy.
    fn first(&mut self, patience: Duration) -> Option<usize> {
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
        let at = self.waiting.iter().position(|picture| !busy.contains(&picture.server));
        #[cfg(test)]
        {
            self.looked += at.map_or(self.waiting.len(), |at| at + 1);
        }
        at
    }

    /// Takes the first picture whose server isn't busy, which is now being fetched.
    fn next(&mut self, patience: Duration) -> Option<Waiting> {
        let at = self.first(patience)?;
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
    start: fn(Job) -> std::io::Result<()>,
}

/// How many remote pictures are being drawn.
#[derive(Default)]
struct Drawing {
    now: Mutex<usize>,
    done: Condvar,
}

/// One of the `DRAWN_AT_ONCE`, until it's dropped, by a panic too.
struct Place<'a>(&'a Drawing);

impl Drawing {
    fn place(&self) -> Place<'_> {
        let now = self.now.lock().unwrap();
        *self.done.wait_while(now, |now| *now >= DRAWN_AT_ONCE).unwrap() += 1;
        Place(self)
    }
}

impl Drop for Place<'_> {
    fn drop(&mut self) {
        *self.0.now.lock().unwrap() -= 1;
        self.0.done.notify_one();
    }
}

fn start_thread(work: Job) -> std::io::Result<()> {
    std::thread::Builder::new().name("mdow-remote".into()).spawn(work).map(drop)
}

impl Remote {
    /// Starts on the pictures that may be fetched now. A server that falls silent makes room for
    /// others without any thread ending, so this is called again while some wait.
    fn fill(&self) {
        let patience = self.patience;
        while self.queue.lock().unwrap().first(patience).is_some() {
            let (give, take) = channel::<Waiting>();
            let queue = self.queue.clone();
            let started = (self.start)(Box::new(move || {
                let mut next = take.recv().ok();
                while let Some(picture) = next {
                    (picture.job)();
                    let mut queue = queue.lock().unwrap();
                    queue.done(&picture.heard);
                    next = queue.next(patience);
                }
            }));
            // Without another thread, they wait for one that's running, or for the next `poll`.
            if started.is_err() {
                return;
            }
            if let Some(first) = self.queue.lock().unwrap().next(patience) {
                let _ = give.send(first);
            }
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
    remote: Remote,
    drawing: Arc<Drawing>,
    /// Fetches every remote picture, so that those from one server share its connections.
    agent: ureq::Agent,
    /// The servers that answered the last time one of their pictures was settled.
    answering: Arc<Mutex<HashSet<u64>>>,
    /// The servers of the pictures that got no answer, until those are asked for again: once each.
    unanswered: HashMap<String, Option<u64>>,
    /// Some of those may be asked for again: request them.
    pub again: bool,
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
            remote: Remote { queue: Arc::default(), patience: PATIENCE, start: start_thread },
            drawing: Default::default(),
            agent: agent(SILENCE),
            answering: Default::default(),
            unanswered: HashMap::new(),
            again: false,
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

    /// Forgets the remote pictures among `wanted` that couldn't be fetched, so they're tried again.
    pub fn retry_remote(&mut self, wanted: impl FnOnce() -> HashSet<String>) {
        let failed =
            |key: &str, asset: &Asset| key.starts_with("url:") && matches!(asset, Asset::Failed(_));
        if self.assets.iter().any(|(key, asset)| failed(key, asset)) {
            let wanted = wanted();
            self.assets.retain(|key, asset| !(failed(key, asset) && wanted.contains(key)));
        }
    }

    /// Has the pictures that got no answer from a server that `may` be asked now asked for again,
    /// unless they have been.
    fn ask_again(&mut self, may: impl Fn(&str, u64) -> bool) {
        for (key, server) in &mut self.unanswered {
            if server.is_some_and(|server| may(key, server))
                && matches!(self.assets.get(key), Some(Asset::Failed(_)))
            {
                *server = None;
                self.assets.remove(key);
                self.again = true;
            }
        }
    }

    /// The reader came back to a document with the pictures `wanted`.
    pub fn shown_again(&mut self, wanted: impl FnOnce() -> HashSet<String>) {
        if self.unanswered.values().any(Option::is_some) {
            let wanted = wanted();
            self.ask_again(|key, _| wanted.contains(key));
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
        self.unanswered.retain(|k, _| assets.contains_key(k) || wanted.contains(k));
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

    /// Runs `work` on the local pool, and lands what it makes.
    fn spawn(&mut self, work: impl FnOnce() -> Done + Send + 'static) {
        let job = self.job(work);
        self.local.run(job);
    }

    fn job(&mut self, work: impl FnOnce() -> Done + Send + 'static) -> Job {
        let tx = self.tx.clone();
        let cache = self.cache.clone();
        let waker = self.waker.clone();
        self.working += 1;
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
                self.spawn(move || match crate::files::read_bounded(&path, MAX_IMAGE_BYTES) {
                    Ok(bytes) => decode(key, bytes.into(), dir, fit),
                    Err(e) => Done::Failed(key, e.title().to_string()),
                });
            }
            ImageSrc::Remote(url) => {
                let (fetched, file) = (self.fetched.clone(), image_key(src));
                let here = fetched.lock().unwrap().get(&file).cloned();
                if let Some(bytes) = here {
                    return self.spawn(move || decode(key, bytes, None, fit));
                }
                let (agent, server, of) = (self.agent.clone(), server(&url), key.clone());
                let (answering, drawing) = (self.answering.clone(), self.drawing.clone());
                let heard = Arc::new(Mutex::new(Instant::now()));
                let last = heard.clone();
                let job = self.job(move || {
                    use ureq::Error::{ConnectionFailed, HostNotFound, Io, Timeout};
                    let met = answering.lock().unwrap().contains(&server);
                    let got = fetch(&agent, &url, &last, met);
                    let none =
                        matches!(got, Err(Io(_) | Timeout(_) | HostNotFound | ConnectionFailed));
                    let mut answering = answering.lock().unwrap();
                    _ = if none { answering.remove(&server) } else { answering.insert(server) };
                    drop(answering);
                    match got {
                        Ok(bytes) => {
                            let bytes: Arc<[u8]> = bytes.into();
                            fetched.lock().unwrap().insert(file, bytes.clone());
                            let _place = looks_svg(&bytes).then(|| {
                                // Its server isn't silent: no other is fetched in its stead.
                                *last.lock().unwrap() = Instant::now() + FETCH_TIMEOUT;
                                drawing.place()
                            });
                            decode(key, bytes, None, fit)
                        }
                        Err(e) if none => Done::Unanswered(key, server, e.to_string()),
                        Err(e) => Done::Failed(key, e.to_string()),
                    }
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
        self.working > 0 || !self.decoding.is_empty()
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
            self.working -= 1;
            // A request made before setup couldn't submit to Rune on its worker.
            match done.submit(self.cache.as_deref()) {
                Done::Image(key, image, size) => {
                    if self.unwanted(&key) {
                        continue;
                    }
                    self.coming.remove(&key);
                    self.unanswered.remove(&key);
                    self.assets.insert(key, Asset::Ready(image, size));
                }
                Done::Decoding(key, image) => self.decoding.push((key, image)),
                Done::Raster(key, ..) | Done::Bytes(key, ..) => {
                    self.fail(key, "No image cache".into());
                }
                Done::Unanswered(key, server, err) => {
                    self.unanswered.entry(key.clone()).or_insert(Some(server));
                    self.fail(key, err);
                }
                Done::Failed(key, err) => self.fail(key, err),
            }
        }
        if !self.unanswered.is_empty() {
            let answering = self.answering.lock().unwrap().clone();
            self.ask_again(|_, server| answering.contains(&server));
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
            self.unanswered.remove(&key);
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

/// `met`: the server has answered before, so a connection to it may have been kept.
fn fetch(agent: &ureq::Agent, url: &str, heard: &Heard, met: bool) -> Result<Vec<u8>, ureq::Error> {
    let ask = || agent.get(url).call();
    // A server can close a kept connection just as it's used again.
    let answer =
        ask().or_else(|e| if met && matches!(e, ureq::Error::Io(_)) { ask() } else { Err(e) })?;
    let mut body = answer.into_body().into_with_config().limit(MAX_IMAGE_BYTES).reader();
    let (mut bytes, mut part) = (Vec::new(), vec![0; 64 * 1024]);
    loop {
        *heard.lock().unwrap() = Instant::now();
        match body.read(&mut part)? {
            0 => return Ok(bytes),
            n => bytes.extend_from_slice(&part[..n]),
        }
    }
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
        // Each wakes the window from the thread it ran on.
        let ran = Arc::new(Mutex::new(HashSet::new()));
        let threads = ran.clone();
        let mut media = Media::default();
        media.setup(Arc::new(move || {
            _ = threads.lock().unwrap().insert(std::thread::current().id())
        }));
        let p = Palette::get(false);
        let files: Vec<ImageSrc> = (0..1500)
            .map(|i| ImageSrc::File(std::path::PathBuf::from(format!("/nonexistent/{i}.png"))))
            .collect();
        files.iter().for_each(|src| media.request_image(src));
        (0..500).for_each(|i| media.request_inline_math(&format!("x^{{{i}}}"), &p, 16.0));
        let began = std::time::Instant::now();
        while media.loading() {
            assert!(began.elapsed().as_secs() < 60, "everything lands");
            std::thread::sleep(std::time::Duration::from_millis(5));
            media.poll();
        }
        let ran = ran.lock().unwrap().len();
        assert!((1..=4).contains(&ran), "{ran} threads");
        assert_eq!(media.assets.len(), 2000);
        assert!(files.iter().all(|f| matches!(media.get(&image_key(f)), Some(Asset::Failed(_)))));
        let formulas = media.assets.values().filter(|a| matches!(a, Asset::Ready(..))).count();
        assert_eq!(formulas, 500);
    }

    use crate::app::App;
    use crate::tests::{Server, TempDir, answer, jpeg};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};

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
        let remote = Remote { queue: Arc::default(), patience, start: start_thread };
        let mut media = Media { agent: agent(silence), remote, ..Media::default() };
        media.setup(Arc::new(|| {}));
        media
    }

    fn here(media: &Media, src: &ImageSrc) -> bool {
        matches!(media.get(&image_key(src)), Some(Asset::Ready(..)))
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
        for (servers, each) in [(1, 8), (REMOTE_AT_ONCE / PER_HOST, 5)] {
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
    fn five_silent_servers_hold_up_no_other() {
        let (silent, good): (Vec<_>, _) = ((0..5).map(|_| stalling()).collect(), stalling());
        let mut media = started(SILENCE, SILENCE);
        for i in 0..13 {
            silent.iter().for_each(|s| media.request_image(&s.picture(format!("stall{i}"))));
        }
        let fine: Vec<_> = (0..20).map(|i| good.picture(i)).collect();
        fine.iter().for_each(|src| media.request_image(src));
        until(&mut media, "the good ones come", |m| fine.iter().all(|src| here(m, src)));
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
    fn a_few_are_drawn_at_once_and_photos_do_not_wait_for_them() {
        let photo = rune::encode_png_rgba8(2, 2, &[200; 16]).unwrap();
        let photos = Server::new(move |_, _, stream| {
            use std::io::Write;
            let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", photo.len());
            stream.write_all(&[head.as_bytes(), &photo].concat()).is_ok()
        });
        let drawings = stalling();
        // Long enough for a busy machine to answer in, and waited out twice below.
        let patience = Duration::from_millis(500);
        let mut media = started(SILENCE, patience);
        let drawing = media.drawing.clone();
        let mut places: Vec<_> = (0..DRAWN_AT_ONCE).map(|_| drawing.place()).collect();
        let (drawn, seen): (Vec<_>, Vec<_>) =
            (0..20).map(|i| (drawings.picture(i), photos.picture(i))).unzip();
        drawn.iter().chain(&seen).for_each(|src| media.request_image(src));
        until(&mut media, "the photos come", |m| seen.iter().all(|src| here(m, src)));
        let began = Instant::now();
        while began.elapsed() < 2 * patience {
            std::thread::sleep(Duration::from_millis(5));
            media.poll();
        }
        assert!(!drawn.iter().any(|src| here(&media, src)));
        assert_eq!(drawings.asked(), PER_HOST, "no more are fetched to wait beside them");
        places.truncate(1);
        until(&mut media, "the drawings come", |m| drawn.iter().all(|src| here(m, src)));
    }

    #[test]
    fn a_drawing_that_panics_leaves_its_place_to_the_next() {
        let server = stalling();
        let mut media = started(SILENCE, SILENCE);
        let drawing = media.drawing.clone();
        for _ in 0..DRAWN_AT_ONCE {
            let drawn = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let _place = drawing.place();
                panic!("while it's drawn");
            }));
            assert!(drawn.is_err());
        }
        let picture = server.picture(0);
        media.request_image(&picture);
        until(&mut media, "it comes", |m| here(m, &picture));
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

    /// A window with `media`, and a document in `dir` for each of `docs`: pictures' addresses.
    fn window(
        key: &str,
        media: Media,
        dir: &std::path::Path,
        docs: &[Vec<String>],
    ) -> (rune::Runtime<App>, Vec<std::path::PathBuf>) {
        let write = |(i, doc): (usize, &Vec<String>)| {
            let path = dir.join(format!("{i}.md"));
            let text: String = doc.iter().map(|url| format!("![]({url}) ")).collect();
            std::fs::write(&path, format!("Text.\n\n{text}\n")).unwrap();
            path
        };
        let docs = docs.iter().enumerate().map(write).collect();
        let mut rt = crate::tests::runtime_keyed(key, Vec::new());
        rt.state.media = media;
        (rt, docs)
    }

    /// Draws frames until every picture is settled.
    fn settle(rt: &mut rune::Runtime<App>) {
        let began = Instant::now();
        rt.frame(1.0 / 60.0);
        while rt.state.media.loading() {
            assert!(began.elapsed().as_secs() < 30, "every picture is settled");
            std::thread::sleep(Duration::from_millis(2));
            rt.frame(1.0 / 60.0);
        }
    }

    fn urls(server: &Server, count: usize) -> Vec<String> {
        (0..count).map(|i| format!("{}/{i}.svg", server.url)).collect()
    }

    fn shown(rt: &rune::Runtime<App>, url: &str) -> bool {
        here(&rt.state.media, &ImageSrc::Remote(url.into()))
    }

    /// Waits as a server that never answers does, until it's given up.
    fn never(stream: &mut std::net::TcpStream) -> bool {
        let _ = stream.read(&mut [0]);
        false
    }

    #[test]
    fn pictures_a_dead_line_left_out_come_once_its_back() {
        let up = Arc::new(AtomicBool::new(false));
        let line = up.clone();
        let server = Server::new(move |_, before, stream| {
            while before >= 15 && !line.load(SeqCst) {
                std::thread::sleep(Duration::from_millis(2));
            }
            answer(stream, "200 OK", "", 40)
        });
        let dir = TempDir::new("outage");
        let all = urls(&server, 39);
        let media = started(Duration::from_millis(500), Duration::from_millis(50));
        let (mut rt, docs) = window("outage", media, &dir, std::slice::from_ref(&all));
        rt.update(|s, tx| s.open_paths(&docs, tx));
        let began = Instant::now();
        let failed = |rt: &rune::Runtime<App>| !rt.state.media.unanswered.is_empty();
        while !failed(&rt) || server.asked() <= 15 + HOST_THREADS {
            assert!(began.elapsed().as_secs() < 10, "some fail, and others are asked for");
            std::thread::sleep(Duration::from_millis(2));
            rt.frame(1.0 / 60.0);
        }
        up.store(true, SeqCst);
        settle(&mut rt);
        assert_eq!(all.iter().filter(|url| shown(&rt, url)).count(), 39);
        assert!(server.asked() < 2 * 39, "{}", server.asked());
    }

    #[test]
    fn a_dead_server_is_asked_for_each_picture_once_until_the_reader_comes_back() {
        for silent in [true, false] {
            let dead = Server::new(move |_, _, stream| silent && never(stream));
            let good = Server::new(|_, _, stream| {
                std::thread::sleep(Duration::from_millis(20));
                answer(stream, "200 OK", "", 40)
            });
            let dir = TempDir::new("dead");
            let (lost, fine) = (urls(&dead, 10), urls(&good, 60));
            let media = started(Duration::from_secs(1), Duration::from_millis(50));
            let both = [[lost, fine.clone()].concat(), Vec::new()];
            let (mut rt, docs) = window("dead", media, &dir, &both);
            rt.update(|s, tx| s.open_in_front(&docs[0], true, tx));
            settle(&mut rt);
            assert!(fine.iter().all(|url| shown(&rt, url)));
            assert_eq!(dead.asked(), 10, "silent: {silent}");
            rt.update(|s, tx| s.open_in_front(&docs[1], true, tx));
            for _ in 0..3 {
                rt.update(|s, tx| s.select_tab(1, tx));
                settle(&mut rt);
                rt.update(|s, tx| s.select_tab(0, tx));
                settle(&mut rt);
            }
            assert_eq!(dead.asked(), 20, "however often its tab comes forward");
        }
    }

    #[test]
    fn a_tab_that_comes_forward_asks_for_its_own_pictures_only() {
        let up = Arc::new(AtomicBool::new(false));
        let line = up.clone();
        let server =
            Server::new(move |_, _, stream| line.load(SeqCst) && answer(stream, "200 OK", "", 40));
        let dir = TempDir::new("own");
        let picture = urls(&server, 1);
        let media = started(SILENCE, SILENCE);
        let documents = [picture.clone(), Vec::new(), Vec::new()];
        let (mut rt, docs) = window("own", media, &dir, &documents);
        docs.iter().for_each(|doc| rt.update(|s, tx| s.open_in_front(doc, true, tx)));
        settle(&mut rt);
        assert_eq!(server.asked(), 1);
        for tab in [1, 2] {
            rt.update(|s, tx| s.select_tab(tab, tx));
            settle(&mut rt);
        }
        assert_eq!(server.asked(), 1, "the reader hasn't come back to it");
        up.store(true, SeqCst);
        rt.update(|s, tx| s.select_tab(0, tx));
        settle(&mut rt);
        assert!(shown(&rt, &picture[0]));
        assert_eq!(server.asked(), 2);
        assert!(rt.state.media.unanswered.is_empty(), "failing again, it's asked for again");
    }

    #[test]
    fn a_picture_that_came_when_reloaded_stays_as_its_tab_comes_forward() {
        let up = Arc::new(AtomicBool::new(false));
        let line = up.clone();
        let server =
            Server::new(move |_, _, stream| line.load(SeqCst) && answer(stream, "200 OK", "", 40));
        let dir = TempDir::new("reloaded");
        let picture = urls(&server, 1);
        let media = started(SILENCE, SILENCE);
        let (mut rt, docs) = window("reloaded", media, &dir, std::slice::from_ref(&picture));
        rt.update(|s, tx| s.open_paths(&docs, tx));
        settle(&mut rt);
        assert!(!shown(&rt, &picture[0]));
        up.store(true, SeqCst);
        rt.update(|s, tx| s.run(crate::app::Cmd::Reload, tx));
        settle(&mut rt);
        assert!(shown(&rt, &picture[0]));
        rt.update(|s, tx| s.select_tab(0, tx));
        settle(&mut rt);
        assert!(shown(&rt, &picture[0]));
        assert_eq!(server.asked(), 2);
    }

    #[test]
    fn pictures_come_on_fewer_threads_when_no_more_can_be_started() {
        static LEFT: AtomicUsize = AtomicUsize::new(0);
        fn start(work: Job) -> std::io::Result<()> {
            if LEFT.load(SeqCst) == 0 {
                return Err(std::io::Error::other("no more threads"));
            }
            LEFT.fetch_sub(1, SeqCst);
            start_thread(work)
        }
        let server = Server::new(|_, _, stream| answer(stream, "200 OK", "", 40));
        let mut media = started(SILENCE, SILENCE);
        media.remote.start = start;
        let all: Vec<_> = (0..20).map(|i| server.picture(i)).collect();
        all.iter().for_each(|src| media.request_image(src));
        media.poll();
        assert_eq!(server.asked(), 0);
        assert!(media.loading() && media.poll_in().is_some(), "it's tried again");
        LEFT.store(1, SeqCst);
        until(&mut media, "one thread fetches them all", |m| !m.loading());
        assert!(all.iter().all(|src| here(&media, src)));
        assert_eq!((server.asked(), server.connections.load(SeqCst)), (20, 1));
    }

    /// Documents opened, reloaded and closed at random, with pictures from servers of every kind.
    /// `MDOW_CASES` runs more of them, and `MDOW_SEED` starts from another.
    #[test]
    fn whatever_servers_do_each_picture_is_settled_and_asked_for_once_at_a_time() {
        let set = |name, or| std::env::var(name).map_or(or, |n| n.parse::<u64>().unwrap());
        let (first, cases) = (set("MDOW_SEED", 1), set("MDOW_CASES", 8));
        let next = std::sync::atomic::AtomicU64::new(first);
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    loop {
                        let seed = next.fetch_add(1, SeqCst);
                        if seed >= first + cases {
                            return;
                        }
                        random_case(seed);
                    }
                });
            }
        });
    }

    fn random_case(seed: u64) {
        static STARTS: AtomicUsize = AtomicUsize::new(0);
        fn start(work: Job) -> std::io::Result<()> {
            if STARTS.fetch_add(1, SeqCst) % 3 == 2 {
                return Err(std::io::Error::other("not this one"));
            }
            start_thread(work)
        }
        let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
        let mut random = move |below: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 33) as usize % below
        };
        // Good, slow, silent, closing at once, dropping halfway, and refusing.
        let twice = Arc::new(Mutex::new(Vec::new()));
        let servers: Vec<Server> = (0..6)
            .map(|kind| {
                let (now, twice) = (Mutex::new(HashSet::new()), twice.clone());
                Server::new(move |head, before, stream| {
                    use std::io::Write;
                    // One that was given up takes a moment to notice.
                    let began = Instant::now();
                    while !now.lock().unwrap().insert(head.to_string()) {
                        if began.elapsed().as_secs() > 5 {
                            twice.lock().unwrap().push(head.to_string());
                            return false;
                        }
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    let open = match kind {
                        0 => answer(stream, "200 OK", "", 40),
                        1 => {
                            std::thread::sleep(Duration::from_millis(before as u64 * 7 % 40));
                            answer(stream, "200 OK", "", 40)
                        }
                        2 => never(stream),
                        3 => false,
                        4 => {
                            let _ = stream
                                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 90\r\n\r\n<svg");
                            false
                        }
                        _ => answer(stream, "503 Busy", "", 40),
                    };
                    now.lock().unwrap().remove(head);
                    open
                })
            })
            .collect();
        let mut picture = |_| format!("{}/{}.svg", servers[random(6)].url, random(12));
        let docs: Vec<Vec<String>> =
            [20, 20, 6, 1].map(|n| (0..n).map(&mut picture).collect()).into();
        let dir = TempDir::new("random");
        let mut media = started(Duration::from_secs(1), Duration::from_millis(50));
        media.remote.start = start;
        let (mut rt, paths) = window(&format!("random-{seed}"), media, &dir, &docs);
        for _ in 0..12 {
            let (doc, tab) = (&paths[random(paths.len())], random(rt.state.tabs.len()));
            let what = random(6);
            rt.update(|s, tx| match what {
                0 => s.open_in_front(doc, true, tx),
                1 => s.open_in_front(doc, false, tx),
                2 => s.open_paths(std::slice::from_ref(doc), tx),
                3 => s.select_tab(tab, tx),
                4 => s.close_tab(tab, tx),
                _ => s.run(crate::app::Cmd::Reload, tx),
            });
            for _ in 0..random(20) {
                std::thread::sleep(Duration::from_millis(2));
                rt.frame(1.0 / 60.0);
            }
        }
        settle(&mut rt);
        assert_eq!(*twice.lock().unwrap(), [""; 0], "seed {seed}: asked for twice at once");
        for tab in &rt.state.tabs {
            let Some(at) = paths.iter().position(|path| tab.pane().path() == Some(path)) else {
                continue;
            };
            for url in &docs[at] {
                let good = servers[..2].iter().any(|server| url.starts_with(&server.url));
                let asset = rt.state.media.get(&format!("url:{url}"));
                match asset {
                    Some(Asset::Ready(..)) => assert!(good, "seed {seed}: {url} shows"),
                    Some(Asset::Failed(why)) => assert!(!good, "seed {seed}: {url}: {why}"),
                    _ => panic!("seed {seed}: {url} is neither shown nor failed"),
                }
            }
        }
        // Each thread has a hold of the queue.
        let began = Instant::now();
        while Arc::strong_count(&rt.state.media.remote.queue) > 1 {
            assert!(began.elapsed().as_secs() < 5, "seed {seed}: a thread is left");
            std::thread::sleep(Duration::from_millis(2));
        }
        let queue = rt.state.media.remote.queue.lock().unwrap();
        assert!(queue.waiting.is_empty() && queue.fetching.is_empty(), "seed {seed}");
    }
}
