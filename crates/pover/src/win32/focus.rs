//! Is Path of Exile 2 the window in front?
//!
//! Reads the class and title of the foreground window. As a last resort it reads the executable name of the
//! window's process with PROCESS_QUERY_LIMITED_INFORMATION (the right Task Manager uses): no memory reads or
//! writes, and the handle is closed right away.

use std::cell::RefCell;
use std::collections::HashMap;

use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND};
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetClassNameW, GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId, SetForegroundWindow,
};
use windows::core::{PCWSTR, PWSTR, w};

const POE_CLASS: &str = "POEWindowClass";

#[derive(Debug, Clone, Default)]
pub struct Foreground {
    pub hwnd: isize,
    pub game_focused: bool,
    /// How the game was recognized (empty when it is not the game).
    pub via: &'static str,
    pub class_name: String,
    /// The game runs elevated and we do not: Windows will not deliver our hotkeys.
    pub game_elevated: bool,
}

fn read_wide(f: impl Fn(&mut [u16]) -> i32) -> String {
    let mut buf = [0u16; 256];
    let len = f(&mut buf);
    if len > 0 { String::from_utf16_lossy(&buf[..len as usize]) } else { String::new() }
}

fn is_browser_title(t: &str) -> bool {
    const BRANDS: [&str; 14] = [
        "google chrome",
        "microsoft edge",
        "microsoft\u{200b} edge",
        "mozilla firefox",
        "brave",
        "opera",
        "vivaldi",
        "chromium",
        "youtube",
        "twitch",
        "discord",
        "reddit",
        " - page",
        " - pages",
    ];
    let low = t.to_lowercase();
    BRANDS.iter().any(|b| low.contains(b))
}

/// Ways to recognize the game, strictest first. Returns the strategy name or "".
fn match_game(class: &str, title: &str, extra_title: &str) -> &'static str {
    let t = title.trim();
    let low = t.to_lowercase();
    let poe_class = class == POE_CLASS;
    if poe_class && low.contains("path of exile 2") {
        return "class+title";
    }
    // Title chosen by the player (streaming clients such as GeForce NOW).
    if !extra_title.is_empty() && low.contains(&extra_title.to_lowercase()) && !is_browser_title(t) {
        return "player title";
    }
    // The game's title on another window class. A browser tab about the game is not the game.
    if low.starts_with("path of exile 2") && t.len() <= 60 && !is_browser_title(t) {
        return "title";
    }
    // PoE class with an unexpected title (translated or empty). PoE 1 is just "Path of Exile".
    if poe_class && low != "path of exile" {
        return "class";
    }
    ""
}

thread_local! {
    static EXE_CACHE: RefCell<HashMap<u32, String>> = RefCell::new(HashMap::new());
    static ELEVATION_CACHE: RefCell<HashMap<u32, bool>> = RefCell::new(HashMap::new());
    static SELF_ELEVATED: RefCell<Option<bool>> = const { RefCell::new(None) };
}

fn pid_of(hwnd: HWND) -> u32 {
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid
}

fn exe_path(pid: u32) -> String {
    if pid == 0 {
        return String::new();
    }
    if let Some(hit) = EXE_CACHE.with(|c| c.borrow().get(&pid).cloned()) {
        return hit;
    }
    let mut out = String::new();
    unsafe {
        if let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            let mut buf = [0u16; 520];
            let mut size = buf.len() as u32;
            if QueryFullProcessImageNameW(h, PROCESS_NAME_FORMAT(0), PWSTR(buf.as_mut_ptr()), &mut size).is_ok() {
                out = String::from_utf16_lossy(&buf[..size as usize]);
            }
            let _ = CloseHandle(h);
        }
    }
    EXE_CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() > 200 {
            c.clear();
        }
        c.insert(pid, out.clone());
    });
    out
}

/// Recognizes the game by executable name (PathOfExile*.exe), excluding PoE 1 by title or folder.
fn match_by_exe(hwnd: HWND, title: &str) -> &'static str {
    let full = exe_path(pid_of(hwnd));
    if full.is_empty() {
        return "";
    }
    let name = full.rsplit(['\\', '/']).next().unwrap_or("").to_lowercase();
    let is_poe = name.starts_with("pathofexile") && name.ends_with(".exe");
    if !is_poe {
        return "";
    }
    if full.to_lowercase().contains("path of exile 2") || title.to_lowercase().contains("path of exile 2") {
        return "executable";
    }
    if title.trim().eq_ignore_ascii_case("path of exile") { "" } else { "executable" }
}

/// Token elevation of a process handle. `None` = could not read it.
fn token_elevated(process: HANDLE) -> Option<bool> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(process, TOKEN_QUERY, &mut token).ok()?;
        let mut info = TOKEN_ELEVATION::default();
        let mut ret = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut info as *mut _ as *mut _),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret,
        );
        let _ = CloseHandle(token);
        ok.ok().map(|_| info.TokenIsElevated != 0)
    }
}

/// The game runs as administrator while we do not (Windows then withholds global hotkeys from us).
fn game_elevated_over_us(hwnd: HWND) -> bool {
    let pid = pid_of(hwnd);
    if pid == 0 {
        return false;
    }
    if let Some(hit) = ELEVATION_CACHE.with(|c| c.borrow().get(&pid).copied()) {
        return hit;
    }
    let self_elevated = SELF_ELEVATED
        .with(|s| *s.borrow_mut().get_or_insert_with(|| token_elevated(unsafe { GetCurrentProcess() }) == Some(true)));
    if self_elevated {
        ELEVATION_CACHE.with(|c| c.borrow_mut().insert(pid, false));
        return false;
    }
    let decided = unsafe {
        OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok().map(|h| {
            // Denied reading the game's token = it is more privileged than us.
            let elevated = token_elevated(h).unwrap_or(true);
            let _ = CloseHandle(h);
            elevated
        })
    };
    match decided {
        Some(v) => {
            ELEVATION_CACHE.with(|c| {
                let mut c = c.borrow_mut();
                if c.len() > 50 {
                    c.clear();
                }
                c.insert(pid, v);
            });
            v
        }
        None => false,
    }
}

pub fn foreground(extra_title: &str) -> Foreground {
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.0.is_null() {
        return Foreground::default();
    }
    let class_name = read_wide(|b| unsafe { GetClassNameW(hwnd, b) });
    let title = read_wide(|b| unsafe { GetWindowTextW(hwnd, b) });
    let mut via = match_game(&class_name, &title, extra_title);
    if via.is_empty() {
        via = match_by_exe(hwnd, &title);
    }
    let game_focused = !via.is_empty();
    Foreground {
        hwnd: hwnd.0 as isize,
        game_focused,
        via,
        game_elevated: game_focused && game_elevated_over_us(hwnd),
        class_name,
    }
}

/// Is a game window open (even unfocused)? Looks the window up by class only.
pub fn game_window_exists() -> bool {
    unsafe { FindWindowW(w!("POEWindowClass"), PCWSTR::null()).is_ok_and(|h| !h.0.is_null()) }
}

/// The window in front now.
pub fn foreground_hwnd() -> isize {
    unsafe { GetForegroundWindow() }.0 as isize
}

/// Gives focus back to a remembered window (the game, after the main window hides).
pub fn set_foreground(hwnd: isize) -> bool {
    hwnd != 0 && unsafe { SetForegroundWindow(HWND(hwnd as *mut _)).as_bool() }
}

#[cfg(test)]
mod tests {
    use super::match_game;

    #[test]
    fn recognizes_game_windows() {
        assert_eq!(match_game("POEWindowClass", "Path of Exile 2", ""), "class+title");
        assert_eq!(match_game("POEWindowClass", "Path of Exile", ""), "");
        assert_eq!(match_game("Chrome_WidgetWin_1", "Path of Exile 2 build guide - YouTube - Google Chrome", ""), "");
        assert_eq!(match_game("CEFCLIENT", "Path of Exile 2", ""), "title");
        assert_eq!(match_game("GFN", "GeForce NOW - PoE2", "geforce now"), "player title");
    }
}
