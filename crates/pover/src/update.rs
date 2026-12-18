//! Updates from GitHub. Pover asks GitHub's public API for the latest release at start and every 6 hours (one
//! request, no login, the same generic User-Agent as the rest). Nothing is downloaded until the player clicks
//! Update: then the new exe is downloaded next to the running one, checked against GitHub's size and SHA-256, and
//! swapped in (Windows lets a running exe be renamed, not overwritten). The new Pover starts and this one quits; the
//! old exe is deleted at the next start.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use futures::channel::oneshot;
use gpui::Context;
use pover_core::tr;
use pover_core::update::{self as core, Download, LATEST_API, MAX_SIZE, RELEASES_PAGE, Release, Version};
use sha2::{Digest, Sha256};

use crate::state::Pover;
use crate::win32::window::open_external;

const USER_AGENT: &str = concat!("poe2-overlay/", env!("CARGO_PKG_VERSION"));
/// The first check waits this long after the start, so it never slows it down.
const FIRST_CHECK: Duration = Duration::from_secs(15);
const CHECK_EVERY: Duration = Duration::from_secs(6 * 3600);
/// The new exe gets this argument: it waits for the old one to quit, then shows its window.
pub const UPDATED_ARG: &str = "--updated";

#[derive(Debug, Clone, Default, PartialEq)]
pub enum UpdateStatus {
    #[default]
    Unknown,
    Checking,
    Latest,
    /// A newer release is out.
    Available,
    Installing,
    /// The check failed.
    Failed(String),
    /// Installing the newer release failed (it can be tried again).
    InstallFailed(String),
}

impl UpdateStatus {
    /// What Settings says about updates, and whether it is an error.
    pub fn describe(&self, release: Option<&Release>) -> (String, bool) {
        let newer = release.map(|r| r.version.to_string()).unwrap_or_default();
        match self {
            Self::Unknown => (tr!("You have version {}: not checked for a newer one yet.", current()), false),
            Self::Checking => (tr!("Checking for updates…").into(), false),
            Self::Latest => (tr!("Version {} is the latest.", current()), false),
            Self::Available => (tr!("Version {} is out (you have {}).", newer, current()), false),
            Self::Installing => (tr!("Downloading version {}…", newer), false),
            Self::Failed(err) | Self::InstallFailed(err) => (err.clone(), true),
        }
    }
}

#[derive(Debug, Default)]
pub struct Updater {
    pub status: UpdateStatus,
    /// The newer release found, kept after a failed install so the player can try again.
    pub release: Option<Release>,
    checked: Option<Instant>,
}

/// The running version (debug builds: `POVER_FAKE_VERSION` pretends to be older, to test).
pub fn current() -> Version {
    #[cfg(debug_assertions)]
    if let Some(v) = std::env::var("POVER_FAKE_VERSION").ok().and_then(|v| Version::parse(&v)) {
        return v;
    }
    Version::parse(env!("CARGO_PKG_VERSION")).unwrap_or(Version(0, 0, 0))
}

fn agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Some(timeout)).user_agent(USER_AGENT).build().into()
}

/// The latest release (blocking: worker threads only).
pub fn latest() -> Result<Release, String> {
    let mut response = agent(Duration::from_secs(20))
        .get(LATEST_API)
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| format!("GitHub: {e}"))?;
    let text = response.body_mut().with_config().limit(1024 * 1024).read_to_string().map_err(|e| e.to_string())?;
    core::parse_latest(&text)
}

/// The exe an update replaces. Debug builds only touch `POVER_UPDATE_EXE`, never themselves.
fn target_exe() -> Result<PathBuf, String> {
    if cfg!(debug_assertions) {
        return std::env::var_os("POVER_UPDATE_EXE")
            .map(PathBuf::from)
            .ok_or_else(|| "debug build: set POVER_UPDATE_EXE to the exe to replace".into());
    }
    std::env::current_exe().map_err(|e| tr!("can't find Pover's exe: {}", e))
}

/// `pover.exe` → `pover.old.exe` (what an update moves aside), `pover.new.exe` (the download).
fn sibling(exe: &Path, tag: &str) -> PathBuf {
    let stem = exe.file_stem().and_then(|s| s.to_str()).unwrap_or("pover");
    exe.with_file_name(format!("{stem}.{tag}.exe"))
}

/// Lower-case hex SHA-256.
fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// Downloads the new exe, checks it and puts it in place of the running one (blocking). Returns the exe to start.
pub fn install(download: &Download) -> Result<PathBuf, String> {
    let exe = target_exe()?;
    let mut response =
        agent(Duration::from_secs(600)).get(&download.url).call().map_err(|e| tr!("download failed: {}", e))?;
    let bytes =
        response.body_mut().with_config().limit(MAX_SIZE).read_to_vec().map_err(|e| tr!("download failed: {}", e))?;
    if bytes.len() as u64 != download.size {
        return Err(tr!("download cut short: {} bytes of {}", bytes.len(), download.size));
    }
    if let Some(want) = &download.sha256
        && sha256(&bytes) != *want
    {
        return Err(tr!("the download is not the file GitHub lists (SHA-256 differs)").into());
    }
    if !bytes.starts_with(b"MZ") {
        return Err(tr!("the download is not a Windows program").into());
    }
    swap(&exe, &bytes)?;
    Ok(exe)
}

/// Writes `bytes` in place of `exe`, which is moved aside to `*.old.exe`. On a failure the old exe stays.
fn swap(exe: &Path, bytes: &[u8]) -> Result<(), String> {
    let (new, old) = (sibling(exe, "new"), sibling(exe, "old"));
    let dir = exe.parent().map(|d| d.display().to_string()).unwrap_or_default();
    fs::write(&new, bytes).map_err(|e| tr!("can't write to {}: {}", dir, e))?;
    let _ = fs::remove_file(&old);
    if let Err(e) = fs::rename(exe, &old) {
        let _ = fs::remove_file(&new);
        return Err(tr!("can't move the running exe aside: {}", e));
    }
    if let Err(e) = fs::rename(&new, exe) {
        let _ = fs::rename(&old, exe);
        let _ = fs::remove_file(&new);
        return Err(tr!("can't put the new exe in place: {}", e));
    }
    Ok(())
}

/// Deletes what an update left next to the exe: the previous exe once it has quit, an unfinished download.
pub fn cleanup() {
    let Ok(exe) = std::env::current_exe() else { return };
    let leftovers = [sibling(&exe, "old"), sibling(&exe, "new")];
    if !leftovers.iter().any(|p| p.exists()) {
        return;
    }
    thread::spawn(move || {
        for _ in 0..20 {
            leftovers.iter().filter(|p| p.exists()).for_each(|p| {
                let _ = fs::remove_file(p);
            });
            if !leftovers.iter().any(|p| p.exists()) {
                return;
            }
            thread::sleep(Duration::from_secs(3));
        }
    });
}

impl Pover {
    /// Checks for a newer release at start and every 6 hours, when the player allows it.
    pub(crate) fn tick_update(&mut self, now: Instant, cx: &mut Context<Self>) {
        // Debug builds check only when told to pretend to be older.
        let allowed = self.config.window.check_updates
            && (!cfg!(debug_assertions) || std::env::var_os("POVER_FAKE_VERSION").is_some());
        let due = match self.update.checked {
            None => now.duration_since(self.started) >= FIRST_CHECK,
            Some(t) => now.duration_since(t) >= CHECK_EVERY,
        };
        if allowed && due {
            self.check_update(cx);
        }
    }

    /// Asks GitHub for the latest release.
    pub fn check_update(&mut self, cx: &mut Context<Self>) {
        if matches!(self.update.status, UpdateStatus::Checking | UpdateStatus::Installing) {
            return;
        }
        // The benchmark never reaches the network.
        #[cfg(debug_assertions)]
        if crate::bench::offline() {
            return;
        }
        self.update.status = UpdateStatus::Checking;
        self.update.checked = Some(Instant::now());
        let (tx, rx) = oneshot::channel();
        thread::spawn(move || {
            let _ = tx.send(latest());
        });
        cx.spawn(async move |this, cx| {
            let result = rx.await.unwrap_or_else(|_| Err(tr!("check stopped").into()));
            let _ = this.update(cx, |s, cx| {
                s.update.status = match result {
                    Ok(release) if release.version > current() => {
                        log::info!("update: Pover {} is out (this is {})", release.version, current());
                        s.update.release = Some(release);
                        UpdateStatus::Available
                    }
                    Ok(_) => {
                        s.update.release = None;
                        UpdateStatus::Latest
                    }
                    // A release found earlier stays on offer.
                    Err(err) if s.update.release.is_some() => {
                        log::warn!("update check: {err}");
                        UpdateStatus::Available
                    }
                    Err(err) => {
                        log::warn!("update check: {err}");
                        UpdateStatus::Failed(tr!("Could not check for updates: {}", err))
                    }
                };
                // Debug: install what was found at once (`POVER_UPDATE_AUTO`, with `POVER_UPDATE_EXE`), to test.
                if cfg!(debug_assertions)
                    && s.update.status == UpdateStatus::Available
                    && std::env::var_os("POVER_UPDATE_AUTO").is_some()
                {
                    s.install_update(cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Downloads and installs the release found, then restarts. Without an exe in the release, opens its page.
    pub fn install_update(&mut self, cx: &mut Context<Self>) {
        let Some(release) = self.update.release.clone() else { return };
        if self.update.status == UpdateStatus::Installing {
            return;
        }
        let Some(download) = release.download.clone() else {
            open_external(&release.page);
            return;
        };
        log::info!("update: downloading Pover {}", release.version);
        self.update.status = UpdateStatus::Installing;
        let (tx, rx) = oneshot::channel();
        thread::spawn(move || {
            let _ = tx.send(install(&download));
        });
        cx.spawn(async move |this, cx| {
            let result = rx.await.unwrap_or_else(|_| Err(tr!("update stopped").into()));
            let _ = this.update(cx, |s, cx| s.on_installed(result, cx));
        })
        .detach();
        cx.notify();
    }

    fn on_installed(&mut self, result: Result<PathBuf, String>, cx: &mut Context<Self>) {
        let exe = match result {
            Ok(exe) => exe,
            Err(err) => {
                log::warn!("update: {err}");
                self.update.status = UpdateStatus::InstallFailed(tr!("Update failed: {}", err));
                cx.notify();
                return;
            }
        };
        if cfg!(debug_assertions) {
            // Starting it would take the place of the Pover in use.
            log::info!("update: installed {} (debug build: not started)", exe.display());
            self.update.status =
                UpdateStatus::Failed(format!("Installed {} (debug build: not started).", exe.display()));
            cx.notify();
            return;
        }
        match Command::new(&exe).arg(UPDATED_ARG).spawn() {
            Ok(_) => {
                log::info!("update: starting the new Pover");
                self.quit(cx);
            }
            Err(err) => {
                log::warn!("update: could not start {}: {err}", exe.display());
                self.update.status =
                    UpdateStatus::InstallFailed(tr!("Updated, but could not start it ({}): start Pover again.", err));
                cx.notify();
            }
        }
    }

    /// The releases page, for a manual download.
    pub fn open_releases(&self) {
        open_external(self.update.release.as_ref().map(|r| r.page.as_str()).unwrap_or(RELEASES_PAGE));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swaps_the_exe_and_keeps_the_old_one() {
        let dir = std::env::temp_dir().join(format!("pover-update-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("pover.exe");
        fs::write(&exe, b"MZ old").unwrap();
        swap(&exe, b"MZ new").unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"MZ new");
        assert_eq!(fs::read(dir.join("pover.old.exe")).unwrap(), b"MZ old");
        assert!(!dir.join("pover.new.exe").exists());
        // A second update replaces the old one.
        swap(&exe, b"MZ newer").unwrap();
        assert_eq!(fs::read(dir.join("pover.old.exe")).unwrap(), b"MZ new");
        // No exe to move aside: nothing changes, nothing is left.
        let missing = dir.join("gone.exe");
        assert!(swap(&missing, b"MZ x").is_err());
        assert!(!dir.join("gone.new.exe").exists() && !missing.exists());
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(sha256(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}
