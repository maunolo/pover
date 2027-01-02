//! Web requests on worker threads, so the UI never waits: one thread for the trade site's searches (one request at a
//! time, within its rate limits), one for its reference data (a price check never queues behind a download of the
//! lists), one for poe.ninja and one for pictures. Callers get a future with the answer's
//! text (pictures are saved to a file instead).
//!
//! Only public data is asked for: trade searches, listings and reference data from pathofexile.com, prices
//! from poe.ninja, the pictures of currency and item bases (pathofexile.com and poe2db.tw image servers), and the
//! build guides the player imports by link (on their click only). No account, cookie or personal detail is sent.

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use futures::channel::oneshot;
use pover_core::item_lang::PtDicts;
use pover_core::ninja::{self, NinjaLeague};
use pover_core::rate_limit::RateLimiter;
use pover_core::tr;
use pover_core::trade::{data_api, data_api_br, site_error};
use pover_core::trade_data::TradeData;

/// A generic client name: the sites see an overlay, not who runs it.
const USER_AGENT: &str = concat!("poe2-overlay/", env!("CARGO_PKG_VERSION"));
/// Longer than this behind the rate limits: give up and tell the player when to retry.
const MAX_WAIT: Duration = Duration::from_secs(12);
/// Reference data is downloaded again after this.
const DATA_MAX_AGE: Duration = Duration::from_secs(24 * 3600);
/// Gap between two poe.ninja requests.
const NINJA_GAP: Duration = Duration::from_millis(250);
/// Gap between two picture downloads.
const IMAGE_GAP: Duration = Duration::from_millis(60);
/// Largest picture kept.
const IMAGE_MAX_BYTES: u64 = 4 * 1024 * 1024;

/// An unused connection is kept this long: opening one again costs a price check about a quarter of a second.
const CONNECTION_KEPT: Duration = Duration::from_secs(5 * 60);

/// Until when the trade search at the front waits for the site's rate limit.
static TRADE_WAIT: Mutex<Option<Instant>> = Mutex::new(None);

/// Seconds the running price check still waits for the trade site's rate limit, when it does.
pub fn trade_wait() -> Option<u64> {
    let until = (*TRADE_WAIT.lock().unwrap())?;
    let left = until.saturating_duration_since(Instant::now());
    (!left.is_zero()).then(|| left.as_secs() + 1)
}

/// A request's owner: dropped (the price check closed or searches again), the request is left out if it hasn't gone
/// out yet, and doesn't use up the site's rate limit. One already sent still answers.
#[derive(Default)]
pub struct Ticket(Arc<AtomicBool>);

impl Drop for Ticket {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// Requests queued or running, on every worker.
static PENDING: AtomicUsize = AtomicUsize::new(0);

/// No request is queued or running (debug builds: the benchmark waits for this before its screenshots).
#[cfg_attr(not(debug_assertions), allow(dead_code))]
pub fn idle() -> bool {
    PENDING.load(Ordering::SeqCst) == 0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Api {
    Search,
    Fetch,
    Exchange,
    Data,
    Ninja,
    Image,
    /// A build guide the player imports: Path of Building codes from build sites, Maxroll planners.
    Build,
}

#[derive(Debug, Clone, PartialEq)]
pub enum NetError {
    /// The site's rate limit: retry after this many seconds.
    Busy(u64),
    Status(u16, String),
    Failed(String),
}

impl fmt::Display for NetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Busy(s) => f.write_str(&tr!("Too many requests: try again in {}s", s)),
            Self::Status(code, msg) if msg.is_empty() => f.write_str(&tr!("The site answered {}", code)),
            Self::Status(code, msg) => write!(f, "{msg} ({code})"),
            Self::Failed(msg) => f.write_str(&tr!("No answer: {}", msg)),
        }
    }
}

pub type Answer = Result<String, NetError>;

struct Job {
    api: Api,
    url: String,
    body: Option<String>,
    /// Save the answer's bytes to this file (pictures), answering with an empty text.
    save: Option<PathBuf>,
    /// Set once nobody wants it any more (see [`Ticket`]).
    dropped: Option<Arc<AtomicBool>>,
    reply: oneshot::Sender<Answer>,
}

impl Job {
    fn unwanted(&self) -> bool {
        self.dropped.as_ref().is_some_and(|d| d.load(Ordering::Relaxed))
    }
}

#[derive(Clone)]
pub struct Net {
    trade: mpsc::Sender<Job>,
    data: mpsc::Sender<Job>,
    ninja: mpsc::Sender<Job>,
    images: mpsc::Sender<Job>,
}

impl Net {
    pub fn start() -> Self {
        let (trade, trade_rx) = mpsc::channel();
        let (data, data_rx) = mpsc::channel();
        let (ninja, ninja_rx) = mpsc::channel();
        let (images, images_rx) = mpsc::channel();
        thread::Builder::new().name("net-trade".into()).spawn(move || worker(trade_rx)).expect("net thread");
        thread::Builder::new().name("net-data".into()).spawn(move || worker(data_rx)).expect("net thread");
        thread::Builder::new().name("net-ninja".into()).spawn(move || worker(ninja_rx)).expect("net thread");
        thread::Builder::new().name("net-images".into()).spawn(move || worker(images_rx)).expect("net thread");
        Self { trade, data, ninja, images }
    }

    /// Queues a GET (no body) or a JSON POST.
    pub fn request(&self, api: Api, url: String, body: Option<String>) -> oneshot::Receiver<Answer> {
        self.queue(api, url, body, None, None)
    }

    /// Like [`Self::request`], left out if `ticket` is dropped before it goes out.
    pub fn request_for(
        &self,
        ticket: &Ticket,
        api: Api,
        url: String,
        body: Option<String>,
    ) -> oneshot::Receiver<Answer> {
        self.queue(api, url, body, None, Some(ticket.0.clone()))
    }

    /// Queues the download of a picture into `file`.
    pub fn download(&self, url: String, file: PathBuf) -> oneshot::Receiver<Answer> {
        self.queue(Api::Image, url, None, Some(file), None)
    }

    fn queue(
        &self,
        api: Api,
        url: String,
        body: Option<String>,
        save: Option<PathBuf>,
        dropped: Option<Arc<AtomicBool>>,
    ) -> oneshot::Receiver<Answer> {
        let (reply, rx) = oneshot::channel();
        let queue = match api {
            Api::Ninja | Api::Build => &self.ninja,
            Api::Image => &self.images,
            Api::Data => &self.data,
            Api::Search | Api::Fetch | Api::Exchange => &self.trade,
        };
        PENDING.fetch_add(1, Ordering::SeqCst);
        if queue.send(Job { api, url, body, save, dropped, reply }).is_err() {
            PENDING.fetch_sub(1, Ordering::SeqCst);
            log::error!("net: worker thread is gone");
        }
        rx
    }

    /// Same, waiting for the answer (worker threads only, never the UI thread).
    pub fn blocking(&self, api: Api, url: String) -> Answer {
        futures::executor::block_on(self.request(api, url, None))
            .unwrap_or_else(|_| Err(NetError::Failed(tr!("request dropped").into())))
    }
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        .http_status_as_error(false)
        .user_agent(USER_AGENT)
        .max_idle_age(CONNECTION_KEPT)
        .build()
        .into()
}

fn worker(rx: mpsc::Receiver<Job>) {
    let agent = agent();
    // The site's rules until it sends its own.
    let mut limits: HashMap<Api, RateLimiter> = [
        (Api::Search, "5:10:60,15:60:300,30:300:1800"),
        (Api::Fetch, "12:4:10,16:12:300,50:300:300"),
        (Api::Exchange, "5:15:60,10:90:300,30:300:1800"),
        (Api::Data, "5:10:60"),
    ]
    .into_iter()
    .map(|(api, rules)| (api, RateLimiter::new(rules)))
    .collect();
    let mut last: Option<Instant> = None;
    #[cfg(debug_assertions)]
    let fixtures = crate::bench::fixtures();
    for job in rx {
        // The benchmark: a recorded answer, never the site (but to record one it has never seen).
        #[cfg(debug_assertions)]
        if let Some(fx) = &fixtures {
            let replayed = replay(fx, &job);
            if replayed.is_some() || !fx.recording() {
                let answer = replayed.unwrap_or_else(|| {
                    fx.missed(&job.url, job.body.as_deref());
                    Err(NetError::Failed("benchmark: no recorded answer".into()))
                });
                let _ = job.reply.send(answer);
                PENDING.fetch_sub(1, Ordering::SeqCst);
                continue;
            }
        }
        let gap = match job.api {
            Api::Ninja | Api::Build => NINJA_GAP,
            Api::Image => IMAGE_GAP,
            _ => Duration::ZERO,
        };
        if !gap.is_zero() {
            if let Some(t) = last {
                thread::sleep(gap.saturating_sub(t.elapsed()));
            }
            last = Some(Instant::now());
        }
        let answer = run(&agent, limits.get_mut(&job.api), &job);
        if let Err(err) = answer.as_ref()
            && !job.unwanted()
        {
            log::warn!("net: {:?} failed: {err:?}", job.api);
        }
        #[cfg(debug_assertions)]
        if let Some(fx) = &fixtures {
            record(fx, &job, &answer);
        }
        let _ = job.reply.send(answer);
        PENDING.fetch_sub(1, Ordering::SeqCst);
    }
}

/// The benchmark's recorded answer to this request, if there is one.
#[cfg(debug_assertions)]
fn replay(fx: &crate::bench::Fixtures, job: &Job) -> Option<Answer> {
    use crate::bench::Replay;
    match fx.replay(&job.url, job.body.as_deref(), job.save.is_some())? {
        Replay::Bytes(bytes) => {
            let file = job.save.as_ref()?;
            Some(save(file, &bytes).map(|_| String::new()).map_err(|e| NetError::Failed(e.to_string())))
        }
        Replay::Text(status, text) if (200..300).contains(&status) => {
            // A picture whose bytes are missing: not recorded.
            if job.save.is_some() {
                return None;
            }
            Some(Ok(text))
        }
        Replay::Text(status, msg) => Some(Err(NetError::Status(status, msg))),
    }
}

/// Keeps the site's answer for the benchmark's next runs (not a busy site or a failed connection).
#[cfg(debug_assertions)]
fn record(fx: &crate::bench::Fixtures, job: &Job, answer: &Answer) {
    let body = job.body.as_deref();
    match answer {
        Ok(text) => match &job.save {
            Some(file) => {
                if let Ok(bytes) = std::fs::read(file) {
                    fx.save(&job.url, body, 200, "", Some(&bytes));
                }
            }
            None => fx.save(&job.url, body, 200, text, None),
        },
        Err(NetError::Status(status, msg)) => fx.save(&job.url, body, *status, msg, None),
        Err(_) => {}
    }
}

fn run(agent: &ureq::Agent, limit: Option<&mut RateLimiter>, job: &Job) -> Answer {
    let unwanted = || Err(NetError::Failed("no longer wanted".into()));
    if job.unwanted() {
        return unwanted();
    }
    let mut limit = limit;
    if let Some(l) = limit.as_deref_mut() {
        let wait = l.wait(Instant::now());
        if wait > MAX_WAIT {
            return Err(NetError::Busy(wait.as_secs() + 1));
        }
        if !wait.is_zero() {
            log::info!("net: waiting {:.1}s for the trade site's rate limit", wait.as_secs_f32());
            let until = Instant::now() + wait;
            let shown = job.api != Api::Data;
            if shown {
                *TRADE_WAIT.lock().unwrap() = Some(until);
            }
            while Instant::now() < until && !job.unwanted() {
                thread::sleep(until.saturating_duration_since(Instant::now()).min(Duration::from_millis(50)));
            }
            if shown {
                *TRADE_WAIT.lock().unwrap() = None;
            }
            if job.unwanted() {
                return unwanted();
            }
        }
        l.record(Instant::now());
    }
    let response = match &job.body {
        Some(body) => agent.post(&job.url).header("Content-Type", "application/json").send(body.as_str()),
        None => agent.get(&job.url).call(),
    };
    let mut response = response.map_err(|e| NetError::Failed(e.to_string()))?;
    let status = response.status().as_u16();
    let header = |name: &str| response.headers().get(name).and_then(|v| v.to_str().ok()).map(String::from);
    if let Some(l) = limit {
        let now = Instant::now();
        let rules = header("x-rate-limit-rules").unwrap_or_else(|| "Ip".into());
        for rule in rules.split(',').map(|r| r.trim().to_lowercase()).filter(|r| !r.is_empty()) {
            let (r, s) = (header(&format!("x-rate-limit-{rule}")), header(&format!("x-rate-limit-{rule}-state")));
            l.update(r.as_deref(), s.as_deref(), now);
        }
        if status == 429 {
            let secs = header("retry-after").and_then(|v| v.parse().ok()).unwrap_or(60);
            l.restrict(Duration::from_secs(secs), now);
            return Err(NetError::Busy(secs));
        }
    }
    if let Some(file) = &job.save {
        if !(200..300).contains(&status) {
            return Err(NetError::Status(status, String::new()));
        }
        let bytes = response
            .body_mut()
            .with_config()
            .limit(IMAGE_MAX_BYTES)
            .read_to_vec()
            .map_err(|e| NetError::Failed(e.to_string()))?;
        save(file, &bytes).map_err(|e| NetError::Failed(format!("{}: {e}", file.display())))?;
        return Ok(String::new());
    }
    let text = response
        .body_mut()
        .with_config()
        .limit(32 * 1024 * 1024)
        .read_to_string()
        .map_err(|e| NetError::Failed(e.to_string()))?;
    if !(200..300).contains(&status) {
        let msg = site_error(&text).unwrap_or_default();
        return Err(NetError::Status(status, msg));
    }
    Ok(text)
}

/// Writes a file whole: to a temporary name first, so a half-written picture is never read.
fn save(file: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let part = file.with_extension("part");
    std::fs::write(&part, bytes)?;
    std::fs::rename(&part, file)
}

// ---------------------------------------------------------------- reference data, cached on disk

fn fresh(path: &Path) -> bool {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age < DATA_MAX_AGE)
}

/// Which copy of a cached download will do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Want {
    /// The one on disk, whatever its age: never waits for the site.
    OnDisk,
    /// The one on disk for a day, then a new one.
    Fresh,
    /// A new one.
    New,
}

/// A cached download: the file when it will do, else the site (saving it), else a stale file.
fn cached(net: &Net, api: Api, url: String, file: &Path, copy: Want) -> Result<String, String> {
    if copy == Want::OnDisk {
        return std::fs::read_to_string(file).map_err(|e| e.to_string());
    }
    if copy == Want::Fresh
        && fresh(file)
        && let Ok(text) = std::fs::read_to_string(file)
    {
        return Ok(text);
    }
    match net.blocking(api, url) {
        Ok(text) => {
            if let Some(dir) = file.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if let Err(err) = std::fs::write(file, &text) {
                log::warn!("net: could not cache {}: {err}", file.display());
            }
            Ok(text)
        }
        Err(err) => std::fs::read_to_string(file).map_err(|_| err.to_string()),
    }
}

const DATA_FILES: [&str; 5] = ["leagues", "stats", "items", "static", "filters"];
const PT_FILES: [&str; 3] = ["br-stats", "br-items", "br-static"];

/// Every list on disk is less than a day old.
pub fn reference_fresh(dir: &Path) -> bool {
    DATA_FILES.iter().all(|n| fresh(&dir.join(format!("trade-{n}.json"))))
}

pub fn pt_fresh(dir: &Path) -> bool {
    PT_FILES.iter().all(|n| fresh(&dir.join(format!("trade-{n}.json"))))
}

pub struct Reference {
    pub data: TradeData,
    pub ninja_leagues: Vec<NinjaLeague>,
    /// When the stats were downloaded (the age of the cached copy).
    pub fetched: SystemTime,
}

/// Loads the trade site's reference data and poe.ninja's league list (blocking: run on a thread).
pub fn load_reference(net: &Net, dir: &Path, copy: Want) -> Result<Reference, String> {
    let get = |name: &str| cached(net, Api::Data, data_api(name), &dir.join(format!("trade-{name}.json")), copy);
    let (leagues, stats, items, statics) = (get("leagues")?, get("stats")?, get("items")?, get("static")?);
    let mut data = TradeData::from_json(&leagues, &stats, &items, &statics)?;
    // Item categories by the site's own names (new item types); the built-in table covers a failure.
    if let Err(err) = get("filters").and_then(|f| data.set_filters(&f)) {
        log::warn!("trade data: {err}");
    }
    let fetched = std::fs::metadata(dir.join("trade-stats.json"))
        .and_then(|m| m.modified())
        .unwrap_or_else(|_| SystemTime::now());
    let ninja_leagues = cached(net, Api::Ninja, ninja::leagues_api(), &dir.join("ninja-leagues.json"), copy)
        .and_then(|t| ninja::parse_leagues(&t))
        .unwrap_or_else(|err| {
            log::warn!("poe.ninja leagues: {err}");
            Vec::new()
        });
    log::info!(
        "trade data ({}): {} leagues, {} uniques, {} exchange items, {} categories",
        if copy == Want::OnDisk { "from disk" } else { "checked" },
        data.leagues.len(),
        data.uniques.len(),
        data.exchange.len(),
        data.categories.len()
    );
    Ok(Reference { data, ninja_leagues, fetched })
}

/// What it takes to read items copied on a Portuguese client: the trade site's stat and item lists in Portuguese
/// with the English ones (blocking: run on a thread). Cached for a day like the rest.
pub fn load_pt(net: &Net, dir: &Path, copy: Want) -> Result<PtDicts, String> {
    let en = |name: &str| cached(net, Api::Data, data_api(name), &dir.join(format!("trade-{name}.json")), copy);
    let br = |name: &str| cached(net, Api::Data, data_api_br(name), &dir.join(format!("trade-br-{name}.json")), copy);
    let started = Instant::now();
    let (pt_stats, pt_items, pt_static) = (br("stats")?, br("items")?, br("static")?);
    let d = PtDicts::from_trade(&pt_stats, &en("stats")?, &pt_items, &en("items")?, &pt_static, &en("static")?)?;
    log::info!("portuguese item text: ready in {:.1}s", started.elapsed().as_secs_f32());
    Ok(d)
}

pub fn cache_dir(config_dir: &Path) -> PathBuf {
    config_dir.join("cache")
}
