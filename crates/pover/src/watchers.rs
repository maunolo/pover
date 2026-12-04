//! Log reader thread: finds the game's Client.txt, recovers the current state from its end and then follows it.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use futures::channel::mpsc::UnboundedSender;
use pover_core::log::LogTail;
use pover_core::paths::resolve_log_file;

use crate::state::{AppEvent, LogControl};

const POLL: Duration = Duration::from_millis(500);
/// How often to look for a newer Client.txt (another game install, or the file appearing at all).
const RESOLVE_EVERY: Duration = Duration::from_secs(15);
const RESOLVE_MISSING_EVERY: Duration = Duration::from_secs(5);

pub fn spawn_log_reader(ctl: Arc<Mutex<LogControl>>, tx: UnboundedSender<AppEvent>) {
    thread::Builder::new().name("log-reader".into()).spawn(move || run(ctl, tx)).expect("log reader thread");
}

fn run(ctl: Arc<Mutex<LogControl>>, tx: UnboundedSender<AppEvent>) {
    let mut tail: Option<LogTail> = None;
    let mut generation = u64::MAX;
    let mut last_resolve: Option<Instant> = None;
    let mut reported: Option<(Option<PathBuf>, Option<String>)> = None;
    let report =
        |reported: &mut Option<(Option<PathBuf>, Option<String>)>, path: Option<PathBuf>, error: Option<String>| {
            let now = (path.clone(), error.clone());
            if reported.as_ref() != Some(&now) {
                *reported = Some(now);
                let _ = tx.unbounded_send(AppEvent::LogFile { path, error });
            }
        };

    loop {
        if tx.is_closed() {
            return;
        }
        let (manual, character, gen_now) = {
            let c = ctl.lock().unwrap();
            (c.manual.clone(), c.character.clone(), c.generation)
        };
        let every = if tail.is_some() { RESOLVE_EVERY } else { RESOLVE_MISSING_EVERY };
        let due = last_resolve.is_none_or(|t| t.elapsed() >= every);
        if gen_now != generation || due {
            last_resolve = Some(Instant::now());
            let path = resolve_log_file(manual.as_deref());
            let same_file = path.as_deref() == tail.as_ref().map(|t| t.path());
            if gen_now != generation || !same_file {
                generation = gen_now;
                match path {
                    Some(p) => {
                        log::info!("following {}", p.display());
                        let mut t = LogTail::new(p.clone(), &character);
                        match t.recover() {
                            Ok(events) => {
                                report(&mut reported, Some(p), None);
                                if !events.is_empty() {
                                    let _ = tx.unbounded_send(AppEvent::Log(events));
                                }
                            }
                            Err(err) => report(&mut reported, Some(p), Some(format!("Cannot read Client.txt: {err}"))),
                        }
                        tail = Some(t);
                    }
                    None => {
                        tail = None;
                        let msg = match manual {
                            Some(m) => format!("Client.txt not found at {}", m.display()),
                            None => {
                                "Client.txt not found: is the game installed? Pick the file in Settings".to_string()
                            }
                        };
                        report(&mut reported, None, Some(msg));
                    }
                }
            }
        }
        if let Some(t) = tail.as_mut() {
            match t.poll() {
                Ok(events) => {
                    report(&mut reported, Some(t.path().to_path_buf()), None);
                    if !events.is_empty() {
                        let _ = tx.unbounded_send(AppEvent::Log(events));
                    }
                }
                Err(err) => {
                    report(&mut reported, Some(t.path().to_path_buf()), Some(format!("Cannot read Client.txt: {err}")))
                }
            }
        }
        thread::sleep(POLL);
    }
}
