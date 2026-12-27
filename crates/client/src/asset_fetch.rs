//! The one reader every asset file passes through, from the network in a
//! browser and off the disk on the desktop: which file goes when, and how
//! far each is.
//!
//! **Files come in stages.** The game asks for its art as it starts, about
//! a hundred megabytes of it, and a stranger's first screen needs a tenth.
//! So a file that is asked for waits here for its turn (`stages.rs` says
//! which are whose):
//!
//! - what the screen we are on draws goes at once, side by side ([`first`]);
//! - the rest comes in behind the title in an order of its own, a few at a
//!   time ([`plan`]), and never into a match: what it becomes is decoded on
//!   the thread that draws;
//! - a few files wait till something names them.
//!
//! A file in none of those (a shader, a font) never waits.
//!
//! **Retries, and no `unwrap` on the network**, after Gates'
//! `render/asset_fetch.rs` (MIT, NOTICE). Bevy's `HttpWasmAssetReader`
//! (bevy_asset 0.18 `io/wasm.rs`) unwraps the body read, so a download that
//! breaks after its headers panics the whole module. Gates' public page died
//! that way (HTTP/3 dropped one file mid-body). This one asks for a file again
//! while the failure looks transient (a dropped connection, a transfer that
//! stalls, 408, 429, a 5xx), waiting longer each time, and otherwise hands
//! Bevy an error, which fails that one asset and keeps the match. 403 and 404
//! are "not found", as in Bevy's.
//!
//! **And it hands the loaders their files a few a frame** ([`Budget`]). A
//! browser's module decodes on the one thread that draws, so every file
//! that arrived between two frames was decoded before the next one drew:
//! a slow frame (the level being dressed) and the whole set of models was
//! in memory at once as pixels, a gigabyte and more, waiting for the frame
//! that would send it to the GPU and let it go. A module's memory never
//! shrinks and stops at 4 GB, and measured it peaked between 2.4 and 3 GB
//! going into a Big Team match; handed over this way, at 1.3 GB. The files
//! still download side by side. With nothing over the screen it is one file
//! a frame, and one of the background's only after a rest, so the title
//! still answers a hand.
//!
//! [`retry_after_ms`], [`Budget`] and [`Line`] are the whole policy, on
//! every target, so they are tested natively.

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};

use bevy::asset::io::{
    AssetReader, AssetReaderError, AssetSourceBuilder, PathStream, Reader, ReaderNotSeekableError, SeekableReader,
    StackFuture, VecReader, STACK_FUTURE_SIZE,
};
use bevy::prelude::*;
use bevy::tasks::futures_lite;

/// How one try at a file failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failed {
    /// No complete response: the request or its body never arrived.
    Network,
    /// The server answered with this status.
    Status(u16),
}

/// The wait before each retry, the last again and again: a file is asked for
/// once a visit, so one given up on over a line that dropped for a minute
/// would be missing till the page is loaded again. Whatever waits for it has
/// a guard of its own (`loading.rs`).
const BACKOFF_MS: [u32; 5] = [400, 1_200, 3_000, 5_000, 10_000];

/// How long to wait after try `attempt` (0-based) failed this way, or
/// `None` to give up: the answer won't change.
pub fn retry_after_ms(attempt: u32, failed: Failed) -> Option<u32> {
    let transient = match failed {
        Failed::Network => true,
        Failed::Status(s) => s == 408 || s == 429 || (500..=599).contains(&s),
    };
    if !transient {
        return None;
    }
    let last = BACKOFF_MS.len() - 1;
    Some(BACKOFF_MS[(attempt as usize).min(last)])
}

/// The bytes of files the loaders are handed in one frame under a loading
/// screen: a few guns' models, each some thirty times its file once its
/// maps are pixels with their chains (`look/textures.rs`, `mip_models`), so
/// a couple of hundred megabytes in hand at most. Less only spreads the
/// same decoding over more frames: every model there is is some twenty
/// frames of this.
pub const FRAME_BYTES: usize = 4 << 20;

/// A file this small never waits for a frame: a shader, a font, a sound.
/// What it becomes in memory is nothing to space out, and a screen wants its
/// letters and its shaders before its models.
pub const SMALL_BYTES: usize = 128 << 10;

/// How much of the background's is fetched ahead of the frames that take it.
const AHEAD_BYTES: usize = 4 << 20;

/// The rest after one of the background's files is loaded, before the next:
/// a gun is a quarter of a second of a browser's one thread, and the title
/// is up.
const REST_S: f32 = 0.25;

/// What is left of a frame's bytes. The first file of a frame always goes,
/// however large: the budget spaces the files out, it never holds one back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Budget {
    left: usize,
    fresh: bool,
}

impl Budget {
    /// A frame's under a loading screen ([`FRAME_BYTES`]), or with the
    /// player looking on: one file.
    pub const fn new(covered: bool) -> Budget {
        Budget {
            left: if covered { FRAME_BYTES } else { 0 },
            fresh: true,
        }
    }

    /// Whether a file of `bytes` goes this frame; taken off the budget if so.
    pub fn take(&mut self, bytes: usize) -> bool {
        if bytes <= SMALL_BYTES {
            return true;
        }
        if !self.fresh && bytes > self.left {
            return false;
        }
        self.left = self.left.saturating_sub(bytes);
        self.fresh = false;
        true
    }
}

/// Where a file is, in the order it goes through them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum At {
    /// Asked for, and waiting for its stage.
    Held,
    /// Being fetched.
    Coming,
    /// Fetched, and waiting for a frame to be decoded in.
    Here,
    /// The loader has it.
    Out,
    /// Loaded, or lost for good.
    Done,
}

/// A file someone asked for.
struct File {
    at: At,
    /// Its bytes so far, and all of them once its answer has said.
    got: usize,
    size: Option<usize>,
    /// Who waits for it to be let go ([`Past`]).
    wakers: Vec<Waker>,
}

/// What a file weighs till its answer says: about its kind's mean.
fn guess(path: &Path) -> usize {
    match path.extension().and_then(|e| e.to_str()) {
        Some("glb") => 1 << 20,
        Some("jpg" | "png") => 300 << 10,
        _ => 10 << 10,
    }
}

impl File {
    fn weight(&self, path: &Path) -> usize {
        self.size.unwrap_or_else(|| guess(path).max(self.got))
    }
}

/// How far some files are ([`tally`]): how many are loaded, and how many of
/// their bytes are here, each of how many.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    pub files: (usize, usize),
    pub bytes: (usize, usize),
}

/// Every file asked for, and who goes next.
struct Line {
    files: BTreeMap<PathBuf, File>,
    /// What the screens have named.
    named: BTreeSet<PathBuf>,
    /// What comes in behind the title and has yet to be let go, in order,
    /// and all of it.
    order: Vec<PathBuf>,
    later: BTreeSet<PathBuf>,
    /// What waits to be named.
    held: BTreeSet<PathBuf>,
    /// Fetched and waiting for a frame, in the order they came.
    here: Vec<PathBuf>,
    budget: Budget,
    /// A loading screen is up; the background may come in.
    covered: bool,
    behind: bool,
    /// The background's file being loaded, whether it is, and till when it
    /// rests after (seconds of the app's real clock).
    fed: Option<PathBuf>,
    rests_until: Option<f32>,
    /// Decoding is on the thread that draws: a browser's one.
    one_thread: bool,
}

static LINE: Mutex<Line> = Mutex::new(Line::new(cfg!(target_arch = "wasm32")));

fn line() -> MutexGuard<'static, Line> {
    LINE.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Line {
    const fn new(one_thread: bool) -> Line {
        Line {
            files: BTreeMap::new(),
            named: BTreeSet::new(),
            order: Vec::new(),
            later: BTreeSet::new(),
            held: BTreeSet::new(),
            here: Vec::new(),
            budget: Budget::new(true),
            covered: true,
            behind: false,
            fed: None,
            rests_until: None,
            one_thread,
        }
    }

    /// Whether `path` is wanted now, and not the background's.
    fn urgent(&self, path: &Path) -> bool {
        self.named.contains(path) || !(self.later.contains(path) || self.held.contains(path))
    }

    /// Someone asks for `path`.
    fn ask(&mut self, path: &Path) {
        let at = if self.urgent(path) { At::Coming } else { At::Held };
        let file = self.files.entry(path.to_path_buf()).or_insert(File {
            at,
            got: 0,
            size: None,
            wakers: Vec::new(),
        });
        // Asked for again (a map's own set, freed with its level).
        if file.at == At::Done {
            file.at = At::Coming;
        }
    }

    /// `files` go now, before anything else.
    fn first(&mut self, files: impl IntoIterator<Item = PathBuf>) -> Vec<Waker> {
        let mut wake = Vec::new();
        for path in files {
            if let Some(f) = self.files.get_mut(&path).filter(|f| f.at == At::Held) {
                f.at = At::Coming;
                wake.append(&mut f.wakers);
            }
            self.named.insert(path);
        }
        wake
    }

    /// `path` is all here, `bytes` of it: straight to its loader if a frame
    /// has room for it, else in the line for one.
    fn here(&mut self, path: &Path, bytes: usize) {
        let ahead = self.here.iter().any(|p| self.urgent(p));
        let small = bytes <= SMALL_BYTES;
        let goes = if self.urgent(path) {
            !self.one_thread || small || (!ahead && self.budget.take(bytes))
        } else {
            small && self.behind
        };
        if let Some(f) = self.files.get_mut(path) {
            (f.got, f.size) = (bytes, Some(bytes));
            f.at = if goes { At::Out } else { At::Here };
        }
        if !goes {
            self.here.push(path.to_path_buf());
        }
    }

    /// `path` is loaded, or lost. Whoever else was reading it goes on: it
    /// is past every place in the line.
    fn done(&mut self, path: &Path) -> Vec<Waker> {
        self.here.retain(|p| p != path);
        let Some(f) = self.files.get_mut(path) else {
            return Vec::new();
        };
        f.at = At::Done;
        std::mem::take(&mut f.wakers)
    }

    /// A new frame at `now`: the files at the head of the line that fit it
    /// go to their loaders, and the background's next are fetched. Returns
    /// who to wake.
    fn frame(&mut self, now: f32) -> Vec<Waker> {
        self.budget = Budget::new(self.covered);
        if self
            .fed
            .as_ref()
            .is_some_and(|p| self.files.get(p).is_none_or(|f| f.at == At::Done))
        {
            self.fed = None;
            self.rests_until = Some(now + REST_S);
        }
        // Nothing else to load: the background's turn, one and a rest.
        let quiet = !self
            .files
            .iter()
            .any(|(p, f)| (At::Coming..At::Done).contains(&f.at) && self.urgent(p));
        let mut feed = self.behind && quiet && self.fed.is_none() && self.rests_until.is_none_or(|t| now >= t);
        let mut goes = Vec::new();
        let mut full = false;
        for (i, path) in self.here.iter().enumerate() {
            let bytes = self.files.get(path).map_or(0, |f| f.got);
            if self.urgent(path) {
                full |= !self.budget.take(bytes);
                if !full {
                    goes.push(i);
                }
            } else if self.behind && bytes <= SMALL_BYTES {
                goes.push(i);
            } else if feed {
                feed = false;
                self.fed = Some(path.clone());
                goes.push(i);
            }
        }
        let mut wake = Vec::new();
        for i in goes.into_iter().rev() {
            let path = self.here.remove(i);
            if let Some(f) = self.files.get_mut(&path) {
                f.at = At::Out;
                wake.append(&mut f.wakers);
            }
        }
        if self.behind && quiet {
            let mut ahead: usize = self
                .files
                .iter()
                .filter(|(_, f)| matches!(f.at, At::Coming | At::Here))
                .map(|(p, f)| f.weight(p))
                .sum();
            let files = &mut self.files;
            self.order.retain(|path| match files.get_mut(path) {
                Some(f) if f.at == At::Held => {
                    if ahead < AHEAD_BYTES {
                        ahead += f.weight(path);
                        f.at = At::Coming;
                        wake.append(&mut f.wakers);
                        return false;
                    }
                    true
                }
                // Gone ahead of its turn, or not asked for yet.
                f => f.is_none(),
            });
        }
        wake
    }

    fn tally<'a>(&self, files: impl IntoIterator<Item = &'a PathBuf>) -> Tally {
        let mut t = Tally::default();
        for path in files {
            let f = self.files.get(path);
            let all = f.map_or_else(|| guess(path), |f| f.weight(path));
            let done = f.is_some_and(|f| f.at == At::Done);
            t.files.0 += usize::from(done);
            t.files.1 += 1;
            t.bytes.0 += if done { all } else { f.map_or(0, |f| f.got.min(all)) };
            t.bytes.1 += all;
        }
        t
    }
}

/// The background's files, in the order they come in, and those that wait
/// till [`first`] names them: said once, before anything is asked for.
pub fn plan(later: Vec<PathBuf>, held: impl IntoIterator<Item = PathBuf>) {
    let mut l = line();
    l.later = later.iter().cloned().collect();
    l.order = later;
    l.held = held.into_iter().collect();
}

/// `files` go now, ahead of everything the background has.
pub fn first(files: impl IntoIterator<Item = PathBuf>) {
    let wake = line().first(files);
    wake.into_iter().for_each(Waker::wake);
}

/// What the screen lets in: whether a loading screen is over it, and whether
/// the background may come in behind it.
pub fn screen(covered: bool, behind: bool) {
    let mut l = line();
    (l.covered, l.behind) = (covered, behind);
}

/// How far `files` are.
pub fn tally<'a>(files: impl IntoIterator<Item = &'a PathBuf>) -> Tally {
    line().tally(files)
}

/// A new frame (`app_on` runs it first in each): a new budget, and whoever's
/// turn it is goes. A hidden tab draws no frames and so takes none: what it
/// would decode would only wait, as pixels, for the frame that uploads it.
pub fn frame(time: Res<Time<Real>>) {
    let wake = line().frame(time.elapsed_secs());
    wake.into_iter().for_each(Waker::wake);
}

/// Waits till a file is let past a place in the line.
struct Past<'a>(&'a Path, At);

impl Future for Past<'_> {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        match line().files.get_mut(self.0) {
            Some(f) if f.at <= self.1 => {
                if !f.wakers.iter().any(|w| w.will_wake(cx.waker())) {
                    f.wakers.push(cx.waker().clone());
                }
                Poll::Pending
            }
            _ => Poll::Ready(()),
        }
    }
}

/// A file's place in the line, kept till its loader lets go of it: loaded,
/// or failed.
struct Place(PathBuf);

impl Place {
    fn take(path: &Path) -> Place {
        line().ask(path);
        Place(path.to_path_buf())
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let wake = line().done(&self.0);
        wake.into_iter().for_each(Waker::wake);
    }
}

/// A file handed to its loader, which drops it when it is done.
struct Handed {
    bytes: VecReader,
    _place: Place,
}

impl futures_lite::AsyncRead for Handed {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut [u8],
    ) -> Poll<futures_lite::io::Result<usize>> {
        Pin::new(&mut self.bytes).poll_read(cx, buf)
    }
}

impl Reader for Handed {
    fn read_to_end<'a>(
        &'a mut self,
        buf: &'a mut Vec<u8>,
    ) -> StackFuture<'a, std::io::Result<usize>, STACK_FUTURE_SIZE> {
        self.bytes.read_to_end(buf)
    }

    fn seekable(&mut self) -> Result<&mut dyn SeekableReader, ReaderNotSeekableError> {
        self.bytes.seekable()
    }
}

/// The default asset source: files under `root`, beside the page as Bevy's
/// own reader resolves them, or where Bevy looks for them on the desktop.
pub fn source(root: &'static str) -> AssetSourceBuilder {
    AssetSourceBuilder::new(move || {
        #[cfg(target_arch = "wasm32")]
        let root = PathBuf::from(root);
        #[cfg(not(target_arch = "wasm32"))]
        let root = bevy::asset::io::file::FileAssetReader::get_base_path().join(root);
        Box::new(Staged { root })
    })
}

/// [`Line`]'s reader.
struct Staged {
    root: PathBuf,
}

impl AssetReader for Staged {
    async fn read<'a>(&'a self, path: &'a Path) -> Result<impl Reader + 'a, AssetReaderError> {
        let place = Place::take(path);
        Past(path, At::Held).await;
        let bytes = fetch(&self.root, path).await?;
        line().here(path, bytes.len());
        Past(path, At::Here).await;
        Ok(Handed {
            bytes: VecReader::new(bytes),
            _place: place,
        })
    }

    /// No `.meta` files ship and `app_on` sets `AssetMetaCheck::Never`,
    /// so this is never asked; answered without a look if it is.
    async fn read_meta<'a>(&'a self, path: &'a Path) -> Result<impl Reader + 'a, AssetReaderError> {
        Err::<VecReader, _>(AssetReaderError::NotFound(self.root.join(path)))
    }

    async fn read_directory<'a>(&'a self, _path: &'a Path) -> Result<Box<PathStream>, AssetReaderError> {
        // Bevy's answer in a browser too: HTTP has no listing, and nothing
        // here asks for one.
        Ok(Box::new(futures_lite::stream::empty()))
    }

    async fn is_directory<'a>(&'a self, _path: &'a Path) -> Result<bool, AssetReaderError> {
        Ok(false)
    }
}

/// A file off the disk.
#[cfg(not(target_arch = "wasm32"))]
async fn fetch(root: &Path, path: &Path) -> Result<Vec<u8>, AssetReaderError> {
    let full = root.join(path);
    std::fs::read(&full).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => AssetReaderError::NotFound(full),
        _ => e.into(),
    })
}

#[cfg(target_arch = "wasm32")]
use wasm::fetch;

#[cfg(target_arch = "wasm32")]
mod wasm {
    use std::cell::Cell;
    use std::path::Path;
    use std::sync::Arc;

    use bevy::asset::io::AssetReaderError;
    use bevy::log::warn;
    use wasm_bindgen::prelude::*;
    use wasm_bindgen_futures::JsFuture;

    use super::{line, retry_after_ms, Failed};

    fn js_err(what: &str, e: &JsValue) -> String {
        format!("{what}: {}", e.as_string().unwrap_or_else(|| format!("{e:?}")))
    }

    fn lost(what: &str, e: &JsValue) -> (Failed, String) {
        (Failed::Network, js_err(what, e))
    }

    #[wasm_bindgen]
    extern "C" {
        /// What of an answer is read here that `web_sys` would need three
        /// more of its features for, and every crate over it built again.
        type Answer;
        #[wasm_bindgen(method, getter)]
        fn headers(this: &Answer) -> Headers;
        #[wasm_bindgen(method, getter)]
        fn body(this: &Answer) -> Option<Body>;
        type Headers;
        #[wasm_bindgen(method)]
        fn get(this: &Headers, name: &str) -> Option<String>;
        type Body;
        #[wasm_bindgen(method, js_name = getReader)]
        fn reader(this: &Body) -> BodyReader;
        type BodyReader;
        #[wasm_bindgen(method)]
        fn read(this: &BodyReader) -> js_sys::Promise;
        #[wasm_bindgen(method, catch)]
        fn cancel(this: &BodyReader) -> Result<js_sys::Promise, JsValue>;
        type Part;
        #[wasm_bindgen(method, getter)]
        fn value(this: &Part) -> Option<js_sys::Uint8Array>;
    }

    /// Nothing of any file for this long is a line that died without a word.
    const STALL_MS: f64 = 20_000.0;

    thread_local! {
        /// When something of a file last came, by the page's clock.
        static CAME: Cell<f64> = const { Cell::new(0.0) };
    }

    /// `p`, or a failure once nothing has come of any file for
    /// [`STALL_MS`]: a slow line hands them their bytes in turn, and one
    /// that waits for its own isn't lost.
    async fn within(p: js_sys::Promise) -> Result<JsValue, JsValue> {
        let asked = js_sys::Date::now();
        loop {
            let bell = js_sys::Promise::new(&mut |ring, _| {
                if let Some(w) = web_sys::window() {
                    let _ = w.set_timeout_with_callback_and_timeout_and_arguments_0(&ring, STALL_MS as i32);
                }
            });
            let got = JsFuture::from(js_sys::Promise::race(&js_sys::Array::of2(&p, &bell))).await?;
            if !got.is_undefined() {
                CAME.set(js_sys::Date::now());
                return Ok(got);
            }
            if js_sys::Date::now() - CAME.get().max(asked) >= STALL_MS {
                return Err(JsValue::from_str("nothing came"));
            }
        }
    }

    /// One try: the whole body, counted as it comes (a loading bar moves by
    /// it), or how it failed and why.
    async fn once(url: &str, path: &Path) -> Result<Vec<u8>, (Failed, String)> {
        let window = web_sys::window().ok_or((Failed::Network, "no window".to_string()))?;
        let resp = within(window.fetch_with_str(url))
            .await
            .map_err(|e| lost("fetch", &e))?;
        let resp: web_sys::Response = resp.dyn_into().map_err(|e| lost("response", &e))?;
        let status = resp.status();
        if status != 200 {
            return Err((Failed::Status(status), format!("HTTP {status}")));
        }
        let resp: Answer = resp.unchecked_into();
        // A packed answer's length is not the file's.
        let headers = resp.headers();
        let size: Option<usize> = match headers.get("content-encoding") {
            None => headers.get("content-length").and_then(|n| n.parse().ok()),
            Some(_) => None,
        };
        let mut bytes = Vec::with_capacity(size.unwrap_or(0));
        if let Some(body) = resp.body() {
            let body = body.reader();
            loop {
                let part = match within(body.read()).await {
                    Ok(part) => part,
                    Err(e) => {
                        // Not left running beside the next try.
                        if let Ok(p) = body.cancel() {
                            wasm_bindgen_futures::spawn_local(async move {
                                let _ = JsFuture::from(p).await;
                            });
                        }
                        return Err(lost("body", &e));
                    }
                };
                // The last has none.
                let Some(part) = part.unchecked_into::<Part>().value() else {
                    break;
                };
                let at = bytes.len();
                bytes.resize(at + part.length() as usize, 0);
                part.copy_to(&mut bytes[at..]);
                if let Some(f) = line().files.get_mut(path) {
                    (f.got, f.size) = (bytes.len(), size);
                }
            }
        }
        match size {
            Some(n) if n != bytes.len() => Err((Failed::Network, format!("body: {} of {n} bytes", bytes.len()))),
            _ => Ok(bytes),
        }
    }

    async fn sleep_ms(ms: u32) {
        let wait = js_sys::Promise::new(&mut |resolve, _| {
            let armed = web_sys::window().and_then(|w| {
                w.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms as i32)
                    .ok()
            });
            if armed.is_none() {
                let _ = resolve.call0(&JsValue::NULL);
            }
        });
        let _ = JsFuture::from(wait).await;
    }

    /// A file off the network, tried again while that may help.
    pub async fn fetch(root: &Path, path: &Path) -> Result<Vec<u8>, AssetReaderError> {
        let full = root.join(path);
        let url = full.to_string_lossy().into_owned();
        let mut attempt = 0;
        loop {
            let (failed, why) = match once(&url, path).await {
                Ok(bytes) => return Ok(bytes),
                Err(e) => e,
            };
            let Some(ms) = retry_after_ms(attempt, failed) else {
                return Err(match failed {
                    Failed::Status(403 | 404) => AssetReaderError::NotFound(full),
                    Failed::Status(s) => AssetReaderError::HttpError(s),
                    Failed::Network => AssetReaderError::Io(Arc::new(std::io::Error::other(format!(
                        "{url}: {why} ({} tries)",
                        attempt + 1
                    )))),
                });
            };
            warn!("asset {url}: {why}; retrying in {ms} ms");
            sleep_ms(ms).await;
            attempt += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transient_failures_are_tried_again_and_the_rest_never() {
        for f in [
            Failed::Network,
            Failed::Status(503),
            Failed::Status(429),
            Failed::Status(408),
        ] {
            assert_eq!(retry_after_ms(0, f), Some(400));
            assert_eq!(retry_after_ms(2, f), Some(3_000));
            assert_eq!(retry_after_ms(99, f), Some(10_000));
        }
        for s in [403, 404, 400, 410] {
            assert_eq!(retry_after_ms(0, Failed::Status(s)), None);
        }
    }

    #[test]
    fn a_frame_hands_over_its_budget_and_never_holds_its_first_file() {
        // Models go together until the frame is spent.
        let mut b = Budget::new(true);
        assert!(b.take(FRAME_BYTES / 2));
        assert!(b.take(FRAME_BYTES / 2));
        assert!(!b.take(SMALL_BYTES + 1), "the next waits for a frame");
        // A shader or a font is never one of them.
        assert!(b.take(SMALL_BYTES));
        // One larger than a whole frame goes alone, at the head of its own.
        let mut b = Budget::new(true);
        assert!(b.take(3 * FRAME_BYTES));
        assert!(!b.take(SMALL_BYTES + 1));
        // And never behind another.
        let mut b = Budget::new(true);
        assert!(b.take(SMALL_BYTES + 1));
        assert!(!b.take(3 * FRAME_BYTES));
        // With the player looking on, one a frame.
        let mut b = Budget::new(false);
        assert!(b.take(FRAME_BYTES / 2));
        assert!(!b.take(SMALL_BYTES + 1));
    }

    const MB: usize = 1 << 20;

    /// A browser's line: the title draws `body`, two guns and a road come in
    /// behind it, and a hat waits to be named. All asked for, as at the
    /// start, with a shader nobody listed.
    fn line() -> Line {
        let mut l = Line::new(true);
        l.order = ["gun_a.glb", "gun_b.glb", "road.jpg"].map(PathBuf::from).to_vec();
        l.later = l.order.iter().cloned().collect();
        l.held = [PathBuf::from("hat.glb")].into();
        l.first([PathBuf::from("body.glb")]);
        for f in [
            "road.jpg",
            "hat.glb",
            "gun_b.glb",
            "gun_a.glb",
            "body.glb",
            "ground.wgsl",
        ] {
            l.ask(Path::new(f));
        }
        l
    }

    fn at(l: &Line, f: &str) -> At {
        l.files[Path::new(f)].at
    }

    /// The title's own files go at once; the rest wait till it is up and has
    /// all of them, then come in their order; a hat till it is named.
    #[test]
    fn the_title_goes_first_and_the_rest_come_in_behind_it() {
        let mut l = line();
        assert_eq!((at(&l, "body.glb"), at(&l, "ground.wgsl")), (At::Coming, At::Coming));
        l.done(Path::new("ground.wgsl"));
        l.frame(0.0);
        l.behind = true;
        l.frame(0.1);
        assert_eq!(at(&l, "gun_a.glb"), At::Held, "the title's body is still coming");
        l.here(Path::new("body.glb"), 3 * MB);
        assert_eq!(at(&l, "body.glb"), At::Out);
        l.done(Path::new("body.glb"));
        l.behind = false;
        l.frame(0.2);
        assert_eq!(at(&l, "gun_a.glb"), At::Held, "the title isn't up");
        (l.behind, l.covered) = (true, false);
        l.frame(0.3);
        for f in ["gun_a.glb", "gun_b.glb", "road.jpg"] {
            assert_eq!(at(&l, f), At::Coming, "{f}");
        }
        assert!(l.order.is_empty());
        assert_eq!(at(&l, "hat.glb"), At::Held);
        l.first([PathBuf::from("hat.glb")]);
        assert_eq!(at(&l, "hat.glb"), At::Coming);
    }

    /// The background's files are decoded one at a time with a rest between,
    /// and not at all in a match, whose own go ahead of them.
    #[test]
    fn a_match_is_never_decoded_into() {
        let mut l = line();
        for f in ["body.glb", "ground.wgsl"] {
            l.done(Path::new(f));
        }
        (l.behind, l.covered) = (true, false);
        l.frame(0.0);
        for f in ["gun_a.glb", "gun_b.glb"] {
            l.here(Path::new(f), MB);
            assert_eq!(at(&l, f), At::Here);
        }
        l.frame(1.0);
        assert_eq!((at(&l, "gun_a.glb"), at(&l, "gun_b.glb")), (At::Out, At::Here));
        l.frame(2.0);
        assert_eq!(at(&l, "gun_b.glb"), At::Here, "the first is still being loaded");
        l.done(Path::new("gun_a.glb"));
        l.frame(3.0);
        assert_eq!(at(&l, "gun_b.glb"), At::Here, "a rest");
        // Into a match that shows only the road.
        (l.behind, l.covered) = (false, true);
        l.first([PathBuf::from("road.jpg")]);
        l.frame(3.0 + 2.0 * REST_S);
        assert_eq!(at(&l, "gun_b.glb"), At::Here);
        l.here(Path::new("road.jpg"), MB);
        assert_eq!(at(&l, "road.jpg"), At::Out);
        l.done(Path::new("road.jpg"));
        l.frame(9.0);
        assert_eq!(at(&l, "gun_b.glb"), At::Here);
        (l.behind, l.covered) = (true, false);
        l.frame(10.0);
        assert_eq!(at(&l, "gun_b.glb"), At::Out);
    }

    /// The count moves with the bytes that come, by a guess of a file's size
    /// till its answer names it, and a lost file is not waited for.
    #[test]
    fn a_tally_counts_what_is_here() {
        let mut l = line();
        let want = ["body.glb", "gun_a.glb"].map(PathBuf::from);
        let none = l.tally(&want);
        assert_eq!((none.files, none.bytes), ((0, 2), (0, 2 * MB)));
        if let Some(f) = l.files.get_mut(Path::new("body.glb")) {
            (f.got, f.size) = (MB, Some(3 * MB));
        }
        assert_eq!(l.tally(&want).bytes, (MB, 4 * MB));
        l.here(Path::new("body.glb"), 3 * MB);
        l.done(Path::new("body.glb"));
        l.done(Path::new("gun_a.glb"));
        let all = l.tally(&want);
        assert_eq!((all.files, all.bytes), ((2, 2), (4 * MB, 4 * MB)));
    }
}
