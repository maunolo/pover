//! Path of Building: the player's own PoB (PoE2) calculates their build, run by a hidden worker process.
//!
//! [`Pob`] owns the worker on a thread of its own: it starts it on the first request, starts a new one if it
//! crashes or hangs (loading the build again), and stops it after a while unused so it doesn't hold memory while
//! the player only maps.

pub mod account;
pub mod art;
pub mod changes;
pub mod host;
pub mod items;
pub mod session;
pub mod skills;
pub mod tree;
pub mod upgrades;

use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

use futures::channel::oneshot;
use pover_core::pob::{GemEdit, ItemEdit, PassiveEdit, Reply, Request, Selection, request_line};
use pover_core::tr;
use serde::de::DeserializeOwned;

/// Command-line switch that starts the worker instead of the overlay.
pub const WORKER_ARG: &str = "--pob-worker";

/// PoB starting (its passive tree, its item bases...).
const BOOT_TIMEOUT: Duration = Duration::from_secs(60);
/// One calculation; a worker taking longer is stuck and replaced.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(90);
/// The worker stops after this long unused.
const IDLE: Duration = Duration::from_secs(15 * 60);

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;

/// Runs the PoB worker when Pover was started as one (`--pob-worker <PoB folder> [<Documents>]`); its exit code.
pub fn worker_from_args() -> Option<i32> {
    let mut args = std::env::args_os().skip(1);
    if args.next()? != WORKER_ARG {
        return None;
    }
    let Some(dir) = args.next().map(PathBuf::from) else {
        return Some(2);
    };
    let user = args.next().map(PathBuf::from);
    Some(host::run(&dir, user.as_deref()))
}

pub type Answer = Result<serde_json::Value, String>;

struct Job {
    request: Request,
    reply: oneshot::Sender<Answer>,
}

/// Asks the PoB worker; answers come back as futures.
#[derive(Clone)]
pub struct Pob {
    jobs: mpsc::Sender<Job>,
    /// The worker runs with the build loaded: it answers in moments, not after PoB's start.
    up: Arc<AtomicBool>,
}

impl Pob {
    /// A client for the PoB in `dir`; PoB reads its settings from `documents`.
    pub fn new(dir: PathBuf, documents: Option<PathBuf>) -> Pob {
        let (jobs, rx) = mpsc::channel();
        let up = Arc::new(AtomicBool::new(false));
        let serving = up.clone();
        thread::Builder::new()
            .name("pob".into())
            .spawn(move || serve(&dir, documents.as_deref(), rx, &serving))
            .expect("pob thread");
        Pob { jobs, up }
    }

    /// Whether an answer comes soon: PoB isn't stopped (unused for a while) or still starting.
    pub fn is_up(&self) -> bool {
        self.up.load(Ordering::Relaxed)
    }

    pub fn ask(&self, request: Request) -> oneshot::Receiver<Answer> {
        let (reply, rx) = oneshot::channel();
        if let Err(mpsc::SendError(job)) = self.jobs.send(Job { request, reply }) {
            let _ = job.reply.send(Err(tr!("Path of Building stopped").to_string()));
        }
        rx
    }

    /// The answer to `request`, read as `T`.
    pub async fn get<T: DeserializeOwned>(&self, request: Request) -> Result<T, String> {
        let value = self.ask(request).await.map_err(|_| tr!("Path of Building stopped").to_string())??;
        serde_json::from_value(value).map_err(|e| e.to_string())
    }
}

/// A running worker.
struct Worker {
    child: Child,
    stdin: ChildStdin,
    replies: mpsc::Receiver<Reply>,
    next_id: u64,
}

impl Worker {
    fn start(dir: &Path, documents: Option<&Path>) -> Result<Worker, String> {
        // Tests run the app's exe as the worker (a test binary isn't one).
        #[cfg(test)]
        let exe = std::env::var_os("POVER_WORKER_EXE").map(PathBuf::from).ok_or("POVER_WORKER_EXE isn't set")?;
        #[cfg(not(test))]
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let mut command = Command::new(exe);
        command.arg(WORKER_ARG).arg(dir);
        if let Some(d) = documents {
            command.arg(d);
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS)
            .spawn()
            .map_err(|e| e.to_string())?;
        let stdin = child.stdin.take().ok_or("no stdin")?;
        let stdout = child.stdout.take().ok_or("no stdout")?;
        let stderr = child.stderr.take().ok_or("no stderr")?;
        let (tx, replies) = mpsc::channel();
        thread::Builder::new()
            .name("pob-out".into())
            .spawn(move || {
                for line in BufReader::new(stdout).lines() {
                    let Ok(line) = line else { break };
                    let Some(json) = line.strip_prefix(host::REPLY) else { continue };
                    match serde_json::from_str::<Reply>(json) {
                        Ok(reply) => {
                            if tx.send(reply).is_err() {
                                break;
                            }
                        }
                        Err(e) => log::warn!("PoB answered something unreadable: {e}"),
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        thread::Builder::new()
            .name("pob-err".into())
            .spawn(move || {
                // PoB's console: kept in the log only when something went wrong.
                for line in BufReader::new(stderr).lines() {
                    let Ok(line) = line else { break };
                    let lower = line.to_lowercase();
                    if lower.contains("error") || lower.contains("traceback") || line.trim_start().starts_with('[') {
                        log::info!("PoB: {}", line.chars().take(300).collect::<String>());
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        let mut worker = Worker { child, stdin, replies, next_id: 1 };
        // The worker's first line says PoB is up.
        match worker.replies.recv_timeout(BOOT_TIMEOUT) {
            Ok(reply) if reply.ok => {
                let version = reply.result.get("version").and_then(|v| v.as_str()).unwrap_or("?");
                log::info!("Path of Building {version} started");
                Ok(worker)
            }
            Ok(reply) => {
                worker.stop();
                Err(reply.error.unwrap_or_default())
            }
            Err(_) => {
                worker.stop();
                Err(tr!("Path of Building did not start").to_string())
            }
        }
    }

    /// PoB's answer, or why the worker failed (it is then of no more use).
    fn ask(&mut self, request: &Request) -> Result<Answer, Failure> {
        let id = self.next_id;
        self.next_id += 1;
        let sent = writeln!(self.stdin, "{}", request_line(id, request)).and_then(|_| self.stdin.flush());
        if sent.is_err() {
            return Err(Failure::Crashed);
        }
        loop {
            match self.replies.recv_timeout(REQUEST_TIMEOUT) {
                Ok(reply) if reply.id != Some(id) => continue,
                Ok(reply) if reply.ok => return Ok(Ok(reply.result)),
                Ok(reply) => return Ok(Err(reply.error.unwrap_or_else(|| tr!("Path of Building failed").to_string()))),
                Err(mpsc::RecvTimeoutError::Timeout) => return Err(Failure::Stuck),
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err(Failure::Crashed),
            }
        }
    }

    fn stop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Failure {
    /// The process ended (PoB crashed): a new one may do better.
    Crashed,
    /// No answer in time: the same request would hang again.
    Stuck,
}

impl Failure {
    fn message(self) -> String {
        match self {
            Failure::Crashed => tr!("Path of Building stopped").to_string(),
            Failure::Stuck => tr!("Path of Building took too long").to_string(),
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The build loaded, what was picked since and the gems and passives changed, to load again in a new worker.
#[derive(Default)]
struct Loaded {
    load: Option<Request>,
    selection: Selection,
    gems: Vec<GemEdit>,
    passives: Vec<PassiveEdit>,
    items: Vec<ItemEdit>,
}

impl Loaded {
    fn remember(&mut self, request: &Request) {
        match request {
            Request::Load { .. } => {
                self.load = Some(request.clone());
                self.selection = Selection::default();
                self.gems.clear();
                self.passives.clear();
                self.items.clear();
            }
            Request::Set(s) => {
                // Another skill set or tree: the worker drops the gems or passives changed.
                if s.loadout.is_some() || s.skill_set.is_some() {
                    self.gems.clear();
                }
                if s.loadout.is_some() || s.spec.is_some() {
                    self.passives.clear();
                }
                if s.loadout.is_some() || s.item_set.is_some() {
                    self.items.clear();
                }
                self.selection.merge(s);
            }
            Request::Gems { edits } => self.gems = edits.clone(),
            Request::Passives { edits } | Request::PlanPassives { edits } => self.passives = edits.clone(),
            Request::Items { edits } => self.items = edits.clone(),
            _ => {}
        }
    }

    /// Requests that bring a new worker to where the last one was.
    fn replay(&self) -> Vec<Request> {
        let mut out: Vec<Request> = self.load.iter().cloned().collect();
        if !out.is_empty() && self.selection != Selection::default() {
            out.push(Request::Set(self.selection.clone()));
        }
        if !out.is_empty() && !self.gems.is_empty() {
            out.push(Request::Gems { edits: self.gems.clone() });
        }
        if !out.is_empty() && !self.passives.is_empty() {
            out.push(Request::Passives { edits: self.passives.clone() });
        }
        if !out.is_empty() && !self.items.is_empty() {
            out.push(Request::Items { edits: self.items.clone() });
        }
        out
    }
}

/// Whether `request` calculates with the build loaded (the others load their own, or need none).
fn needs_build(request: &Request) -> bool {
    !matches!(request, Request::Ping | Request::Load { .. } | Request::Import { .. } | Request::Classes { .. })
}

fn serve(dir: &Path, documents: Option<&Path>, jobs: mpsc::Receiver<Job>, up: &AtomicBool) {
    let mut worker: Option<Worker> = None;
    let mut loaded = Loaded::default();
    // An import replaced the worker's build: the build loaded is loaded again before the next calculation.
    let mut stale = false;
    loop {
        let job = match jobs.recv_timeout(IDLE) {
            Ok(job) => job,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if worker.take().is_some() {
                    up.store(false, Ordering::Relaxed);
                    log::info!("Path of Building stopped (unused)");
                }
                continue;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        };
        if stale && needs_build(&job.request) {
            stale = false;
            // (A new worker loads it anyway.)
            if let Some(w) = worker.as_mut() {
                for r in loaded.replay() {
                    match w.ask(&r) {
                        Ok(Ok(_)) => {}
                        Ok(Err(e)) => log::warn!("Path of Building could not load the build again: {e}"),
                        Err(_) => {
                            worker = None;
                            break;
                        }
                    }
                }
            }
        }
        let answer = run_job(dir, documents, &mut worker, &loaded, &job.request);
        up.store(worker.is_some(), Ordering::Relaxed);
        match &job.request {
            Request::Import { .. } => stale = true,
            Request::Load { .. } if answer.is_ok() => stale = false,
            _ => {}
        }
        if answer.is_ok() {
            loaded.remember(&job.request);
        }
        let _ = job.reply.send(answer);
    }
}

fn run_job(
    dir: &Path,
    documents: Option<&Path>,
    worker: &mut Option<Worker>,
    loaded: &Loaded,
    request: &Request,
) -> Answer {
    // A crashed worker is replaced once; a stuck one is replaced for the next request.
    let mut retried = false;
    loop {
        if worker.is_none() {
            let mut fresh = Worker::start(dir, documents)?;
            if needs_build(request) {
                for r in loaded.replay() {
                    fresh.ask(&r).map_err(Failure::message)??;
                }
            }
            *worker = Some(fresh);
        }
        match worker.as_mut().expect("worker").ask(request) {
            Ok(answer) => return answer,
            Err(failure) => {
                log::warn!("Path of Building worker failed: {failure:?}");
                *worker = None;
                if retried || failure == Failure::Stuck {
                    return Err(failure.message());
                }
                retried = true;
            }
        }
    }
}
