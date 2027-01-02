//! Debug builds only: the UX benchmark (`bench/run.ps1`). Two parts:
//!
//! - **Recorded answers** (`POVER_NET_FIXTURES=<dir>`): every web request is answered from a file in `<dir>`, keyed by
//!   its URL and body, so a run never touches the sites. With `POVER_NET_MODE=record` a request with no file yet is
//!   sent once and its answer saved; any later run replays it. A request with no file in replay mode fails, and is
//!   listed in `<dir>/misses.log`. Update checks and PoB's sign-in are off while answers are recorded.
//! - **Screenshots** (`POVER_BENCH_OUT=<dir>`, `POVER_BENCH_NAME=<name>`): once the demo (`POVER_DEMO`) is set up and
//!   the app is quiet (no request out, no build being calculated), every visible window of this process is saved
//!   as `<dir>/<name>.png` (the main window) and `<dir>/<name>~<n>.png` (overlays), then Pover quits.

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gpui::{App, Entity};
use sha2::{Digest, Sha256};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject,
    GetDC, HGDIOBJ, ReleaseDC, SelectObject,
};
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, IsWindowVisible};

use crate::state::Pover;

// ---------------------------------------------------------------- recorded answers

pub struct Fixtures {
    dir: PathBuf,
    record: bool,
}

/// The recorded answers, when a benchmark run asks for them.
pub fn fixtures() -> Option<Fixtures> {
    let dir = std::env::var_os("POVER_NET_FIXTURES")?;
    let record = std::env::var("POVER_NET_MODE").is_ok_and(|m| m == "record");
    Some(Fixtures { dir: dir.into(), record })
}

/// True while answers come from files: nothing may reach the network outside of them.
pub fn offline() -> bool {
    std::env::var_os("POVER_NET_FIXTURES").is_some()
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Recorded {
    url: String,
    body: Option<String>,
    status: u16,
    /// The answer's text (empty for a picture: its bytes are in `<key>.bin`).
    text: String,
}

/// The answer a recorded request got: its status and text, or a picture's bytes.
pub enum Replay {
    Text(u16, String),
    Bytes(Vec<u8>),
}

impl Fixtures {
    fn key(url: &str, body: Option<&str>) -> String {
        let mut h = Sha256::new();
        h.update(url.as_bytes());
        h.update(b"\n");
        h.update(body.unwrap_or("").as_bytes());
        h.finalize().iter().take(12).map(|b| format!("{b:02x}")).collect()
    }

    pub fn recording(&self) -> bool {
        self.record
    }

    /// The recorded answer, if there is one: for this exact request, or else one to the same URL whose JSON body is
    /// the same but for the order of its lists (a search's filters can come in another order each run).
    pub fn replay(&self, url: &str, body: Option<&str>, picture: bool) -> Option<Replay> {
        let key = Self::key(url, body);
        let exact = std::fs::read_to_string(self.dir.join(format!("{key}.json")))
            .ok()
            .and_then(|t| serde_json::from_str::<Recorded>(&t).ok())
            .map(|m| (key.clone(), m));
        let (key, meta) = match exact {
            Some(found) => found,
            None => self.same_json(url, body?)?,
        };
        if picture && (200..300).contains(&meta.status) {
            return std::fs::read(self.dir.join(format!("{key}.bin"))).ok().map(Replay::Bytes);
        }
        Some(Replay::Text(meta.status, meta.text))
    }

    fn same_json(&self, url: &str, body: &str) -> Option<(String, Recorded)> {
        let want = canonical(serde_json::from_str(body).ok()?);
        std::fs::read_dir(&self.dir).ok()?.flatten().find_map(|e| {
            let path = e.path();
            if path.extension().is_none_or(|x| x != "json") {
                return None;
            }
            let meta: Recorded = serde_json::from_str(&std::fs::read_to_string(&path).ok()?).ok()?;
            let theirs = canonical(serde_json::from_str(meta.body.as_deref()?).ok()?);
            let stem = path.file_stem()?.to_string_lossy().into_owned();
            (meta.url == url && theirs == want).then_some((stem, meta))
        })
    }

    /// Keeps an answer for the next runs.
    pub fn save(&self, url: &str, body: Option<&str>, status: u16, text: &str, bytes: Option<&[u8]>) {
        let key = Self::key(url, body);
        let _ = std::fs::create_dir_all(&self.dir);
        if let Some(bytes) = bytes {
            let _ = std::fs::write(self.dir.join(format!("{key}.bin")), bytes);
        }
        let meta = Recorded { url: url.into(), body: body.map(String::from), status, text: text.into() };
        if let Ok(json) = serde_json::to_string(&meta) {
            let _ = std::fs::write(self.dir.join(format!("{key}.json")), json);
        }
    }

    /// Notes a request that has no recorded answer (replay mode).
    pub fn missed(&self, url: &str, body: Option<&str>) {
        use std::io::Write;
        log::warn!("bench: no recorded answer for {url}");
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(self.dir.join("misses.log")) {
            let _ = writeln!(f, "{url}\t{}", body.unwrap_or(""));
        }
    }
}

/// A JSON value with every list sorted (objects already keep their keys sorted).
fn canonical(v: serde_json::Value) -> serde_json::Value {
    match v {
        serde_json::Value::Array(items) => {
            let mut items: Vec<serde_json::Value> = items.into_iter().map(canonical).collect();
            items.sort_by_key(|i| i.to_string());
            serde_json::Value::Array(items)
        }
        serde_json::Value::Object(map) => {
            serde_json::Value::Object(map.into_iter().map(|(k, v)| (k, canonical(v))).collect())
        }
        other => other,
    }
}

// ---------------------------------------------------------------- screenshots

/// A benchmark run that saves screenshots: no hotkey, no tray icon.
pub fn capturing() -> bool {
    std::env::var_os("POVER_BENCH_OUT").is_some()
}

/// Waits for the demo to settle, saves every window and quits (when `POVER_BENCH_OUT` is set).
pub fn start(state: &Entity<Pover>, cx: &mut App) {
    let Some(out) = std::env::var_os("POVER_BENCH_OUT").map(PathBuf::from) else { return };
    let name = std::env::var("POVER_BENCH_NAME").unwrap_or_else(|_| "shot".into());
    let min_wait = std::env::var("POVER_BENCH_WAIT").ok().and_then(|v| v.parse().ok()).unwrap_or(3000u64);
    let state = state.clone();
    cx.spawn(async move |cx| {
        let started = Instant::now();
        cx.background_executor().timer(Duration::from_millis(min_wait)).await;
        // Quiet for 1.5 s in a row (no request out, no build being calculated), 45 s at most.
        let mut quiet_since: Option<Instant> = None;
        let mut mem = crate::memory::Tracker::default();
        while started.elapsed() < Duration::from_secs(45) {
            mem.sample();
            let busy = state.read_with(cx, |s, _| pob_busy(s)).unwrap_or(false) || !crate::net::idle();
            match (busy, quiet_since) {
                (true, _) => quiet_since = None,
                (false, None) => quiet_since = Some(Instant::now()),
                (false, Some(t)) if t.elapsed() >= Duration::from_millis(1500) => break,
                _ => {}
            }
            cx.background_executor().timer(Duration::from_millis(200)).await;
        }
        // Pictures that just arrived get drawn.
        let _ = cx.update(|cx| cx.refresh_windows());
        cx.background_executor().timer(Duration::from_millis(700)).await;
        // The main window and the overlays placed somewhere (a hidden overlay is only parked off screen).
        let shown: Vec<(String, isize)> = state
            .read_with(cx, |s, _| {
                let w = &s.windows;
                let mut list = vec![("main".to_string(), w.main_hwnd)];
                for (kind, slot) in [
                    ("price", &w.price),
                    ("price-side", &w.price_side),
                    ("item", &w.item),
                    ("menu", &w.menu),
                    ("hud", &w.hud),
                    ("card", &w.card),
                    ("notice", &w.notice),
                    ("stash", &w.stash),
                    ("strip", &w.stash_strip),
                ] {
                    if let Some(slot) = slot
                        && slot.rect().is_some()
                    {
                        list.push((kind.to_string(), slot.hwnd()));
                    }
                }
                list
            })
            .unwrap_or_default();
        let saved = cx
            .background_executor()
            .spawn(async move {
                let saved = capture_all(&out, &name, &shown);
                mem.save(&out, &name);
                saved
            })
            .await;
        log::info!("bench: saved {saved} window(s) after {:.1}s", started.elapsed().as_secs_f32());
        let _ = cx.update(|cx| cx.quit());
    })
    .detach();
}

/// Path of Building still has work out: a calculation, the Skills tab's gems, supports or tried change, or a demo
/// step waiting for one of them.
fn pob_busy(s: &Pover) -> bool {
    let (p, k) = (&s.pob, &s.pob.skills);
    p.busy
        || k.loading
        || k.ranking
        || (k.trying.is_some() && k.tried.is_none())
        || k.demo.is_some()
        || p.tree.demo.is_some()
        || p.tree.loading
        || p.tree.waiting
        // A passive pointed at: its numbers from PoB.
        || (p.tree.hover.is_some() && p.tree.tried.is_none())
}

/// Saves the given windows: the main one as `<name>.png`, each overlay as `<name>~<kind>.png`.
fn capture_all(out: &Path, name: &str, shown: &[(String, isize)]) -> usize {
    let _ = std::fs::create_dir_all(out);
    let mut saved = 0;
    for (kind, hwnd) in shown {
        let h = HWND(*hwnd as *mut c_void);
        if *hwnd == 0 || !unsafe { IsWindowVisible(h) }.as_bool() {
            continue;
        }
        let Some((w, hgt, bgra)) = print(h) else { continue };
        let main = kind == "main";
        // Overlays are drawn on a larger transparent surface: only the part with something on it.
        let (x0, y0, cw, ch) = if main {
            (0, 0, w, hgt)
        } else {
            match content_box(w, hgt, &bgra) {
                Some(b) => b,
                None => continue,
            }
        };
        let file = if main { out.join(format!("{name}.png")) } else { out.join(format!("{name}~{kind}.png")) };
        let mut rgba = Vec::with_capacity((cw * ch * 4) as usize);
        for y in y0..y0 + ch {
            let row = &bgra[((y * w + x0) * 4) as usize..((y * w + x0 + cw) * 4) as usize];
            rgba.extend(row.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], 255]));
        }
        match image::save_buffer(&file, &rgba, cw as u32, ch as u32, image::ExtendedColorType::Rgba8) {
            Ok(()) => {
                log::info!("bench: {} ({cw}x{ch})", file.display());
                saved += 1;
            }
            Err(err) => log::warn!("bench: could not save {}: {err}", file.display()),
        }
    }
    saved
}

/// The rectangle around every pixel that isn't fully black (an overlay's transparent surface), with a small margin.
fn content_box(w: i32, h: i32, bgra: &[u8]) -> Option<(i32, i32, i32, i32)> {
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, -1, -1);
    for y in 0..h {
        for x in 0..w {
            let p = &bgra[((y * w + x) * 4) as usize..][..3];
            if p != [0, 0, 0] {
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x);
                y1 = y1.max(y);
            }
        }
    }
    if x1 < x0 || (x1 - x0) < 8 || (y1 - y0) < 8 {
        return None;
    }
    let m = 6;
    let (x0, y0) = ((x0 - m).max(0), (y0 - m).max(0));
    let (x1, y1) = ((x1 + m).min(w - 1), (y1 + m).min(h - 1));
    Some((x0, y0, x1 - x0 + 1, y1 - y0 + 1))
}

/// A window's whole content, even off screen (PrintWindow with PW_RENDERFULLCONTENT).
fn print(hwnd: HWND) -> Option<(i32, i32, Vec<u8>)> {
    unsafe {
        let mut r = RECT::default();
        GetWindowRect(hwnd, &mut r).ok()?;
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        if w <= 0 || h <= 0 {
            return None;
        }
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut c_void = std::ptr::null_mut();
        let mut out = None;
        if let Ok(bitmap) = CreateDIBSection(Some(mem), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
            let old = SelectObject(mem, HGDIOBJ(bitmap.0));
            if PrintWindow(hwnd, mem, PRINT_WINDOW_FLAGS(2)).as_bool() && !bits.is_null() {
                out = Some((w, h, std::slice::from_raw_parts(bits as *const u8, (w * h * 4) as usize).to_vec()));
            }
            SelectObject(mem, old);
            let _ = DeleteObject(HGDIOBJ(bitmap.0));
        }
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        out
    }
}

// ---------------------------------------------------------------- settings

/// The settings with `POVER_BENCH_CONFIG`'s (a JSON file shaped like the settings, any part of them) laid over, so
/// every benchmark run starts the same: its Client.txt, league, Path of Building folder...
pub fn with_overrides(cfg: pover_core::config::Config) -> pover_core::config::Config {
    let Some(file) = std::env::var_os("POVER_BENCH_CONFIG") else { return cfg };
    let read = std::fs::read_to_string(&file);
    let over = match read.map(|t| serde_json::from_str::<serde_json::Value>(t.trim_start_matches('\u{feff}'))) {
        Ok(Ok(v)) => v,
        _ => {
            log::warn!("bench: could not read {}", Path::new(&file).display());
            return cfg;
        }
    };
    let Ok(mut base) = serde_json::to_value(&cfg) else { return cfg };
    merge(&mut base, over);
    serde_json::from_value(base).unwrap_or_else(|err| {
        log::warn!("bench: settings overrides not valid: {err}");
        cfg
    })
}

fn merge(base: &mut serde_json::Value, over: serde_json::Value) {
    match (base, over) {
        (serde_json::Value::Object(b), serde_json::Value::Object(o)) => {
            for (k, v) in o {
                merge(b.entry(k).or_insert(serde_json::Value::Null), v);
            }
        }
        (b, o) => *b = o,
    }
}
