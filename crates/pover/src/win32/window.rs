//! Native window tweaks GPUI does not expose: overlays that never take focus, stay on top of the game,
//! and can be shown, hidden and moved without activating.

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetClientRect, GetCursorPos, GetWindowLongPtrW, GetWindowRect, HWND_TOPMOST, LWA_ALPHA, SW_HIDE,
    SW_SHOWNOACTIVATE, SW_SHOWNORMAL, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
    SWP_SHOWWINDOW, SetLayeredWindowAttributes, SetWindowLongPtrW, SetWindowPos, ShowWindow, WM_NCCALCSIZE,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
};
use windows::core::{HSTRING, PCWSTR, w};

/// Native handle of a GPUI window.
pub fn hwnd_of(window: &gpui::Window) -> Option<isize> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
        _ => None,
    }
}

fn h(hwnd: isize) -> HWND {
    HWND(hwnd as *mut _)
}

/// Makes a window an overlay: no taskbar button, never activated by clicks, always on top.
pub fn make_overlay(hwnd: isize) {
    unsafe {
        let ex = GetWindowLongPtrW(h(hwnd), GWL_EXSTYLE);
        let ex = ex | (WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0 | WS_EX_TOPMOST.0) as isize;
        SetWindowLongPtrW(h(hwnd), GWL_EXSTYLE, ex);
        let _ = SetWindowPos(h(hwnd), Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
}

/// Makes an overlay click-through: the mouse goes to the window under it (the game).
pub fn click_through(hwnd: isize) {
    unsafe {
        let ex = GetWindowLongPtrW(h(hwnd), GWL_EXSTYLE);
        SetWindowLongPtrW(h(hwnd), GWL_EXSTYLE, ex | (WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0) as isize);
        let _ = SetLayeredWindowAttributes(h(hwnd), windows::Win32::Foundation::COLORREF(0), 255, LWA_ALPHA);
    }
}

/// Lets an overlay take the keyboard (to type in it), or makes clicks leave it inactive again.
pub fn set_activatable(hwnd: isize, on: bool) {
    unsafe {
        let ex = GetWindowLongPtrW(h(hwnd), GWL_EXSTYLE);
        let ex = if on { ex & !(WS_EX_NOACTIVATE.0 as isize) } else { ex | WS_EX_NOACTIVATE.0 as isize };
        SetWindowLongPtrW(h(hwnd), GWL_EXSTYLE, ex);
    }
}

/// GPUI keeps an invisible resize frame around windows it draws the title bar for. Overlays want none: this
/// subclass makes the client area the whole window, so the content sits exactly where we put the window and no
/// invisible strip catches the player's clicks.
pub fn remove_frame(hwnd: isize) {
    unsafe extern "system" fn proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _id: usize,
        _data: usize,
    ) -> LRESULT {
        if msg == WM_NCCALCSIZE && wparam.0 != 0 {
            return LRESULT(0);
        }
        unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
    }
    unsafe {
        if SetWindowSubclass(h(hwnd), Some(proc), 1, 0).as_bool() {
            let _ = SetWindowPos(
                h(hwnd),
                None,
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        } else {
            log::warn!("could not remove the overlay frame");
        }
    }
}

pub fn show_no_activate(hwnd: isize) {
    unsafe {
        let _ = ShowWindow(h(hwnd), SW_SHOWNOACTIVATE);
        let _ = SetWindowPos(
            h(hwnd),
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
    }
}

pub fn show_normal(hwnd: isize) {
    unsafe {
        let _ = ShowWindow(h(hwnd), SW_SHOWNORMAL);
    }
}

pub fn hide(hwnd: isize) {
    unsafe {
        let _ = ShowWindow(h(hwnd), SW_HIDE);
    }
}

/// The game may put itself on top when focused: raise the overlay again without taking focus.
pub fn raise_topmost(hwnd: isize) {
    unsafe {
        let _ = SetWindowPos(h(hwnd), Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
}

/// Keeps the main window above the game while it is shown over it (hold ESC), or releases that.
pub fn set_topmost(hwnd: isize, on: bool) {
    use windows::Win32::UI::WindowsAndMessaging::HWND_NOTOPMOST;
    unsafe {
        let after = if on { HWND_TOPMOST } else { HWND_NOTOPMOST };
        let _ = SetWindowPos(h(hwnd), Some(after), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
    }
}

/// Takes a window off the top without activating it: just behind the window in the foreground (the game the player
/// went back to, or another program), so it stays open but covers nothing.
pub fn drop_behind(hwnd: isize, foreground: isize) {
    use windows::Win32::UI::WindowsAndMessaging::HWND_NOTOPMOST;
    unsafe {
        // Behind a window that is on top itself, or with none: under the windows on top.
        let on_top = foreground != 0 && GetWindowLongPtrW(h(foreground), GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize != 0;
        let after = if foreground == 0 || on_top { HWND_NOTOPMOST } else { h(foreground) };
        let _ = SetWindowPos(h(hwnd), Some(after), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
}

/// Moves and resizes an overlay (physical pixels, outer size = client size: overlays have no frame),
/// keeping it on top and without activating it.
pub fn place(hwnd: isize, x: i32, y: i32, w: i32, hgt: i32) {
    unsafe {
        let _ = SetWindowPos(h(hwnd), Some(HWND_TOPMOST), x, y, w, hgt, SWP_NOACTIVATE);
    }
}

/// Moves a window (physical pixels) without resizing or activating it.
pub fn move_to(hwnd: isize, x: i32, y: i32) {
    unsafe {
        let _ = SetWindowPos(h(hwnd), None, x, y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

impl From<RECT> for Rect {
    fn from(r: RECT) -> Self {
        Self { x: r.left, y: r.top, w: r.right - r.left, h: r.bottom - r.top }
    }
}

pub fn window_rect(hwnd: isize) -> Rect {
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(h(hwnd), &mut r);
    }
    r.into()
}

/// A window's inside (no frame or title bar), in physical screen pixels.
pub fn client_rect(hwnd: isize) -> Rect {
    let mut r = RECT::default();
    let mut p = POINT::default();
    unsafe {
        let _ = GetClientRect(h(hwnd), &mut r);
        let _ = ClientToScreen(h(hwnd), &mut p);
    }
    Rect { x: p.x, y: p.y, w: r.right - r.left, h: r.bottom - r.top }
}

/// Cursor position in physical screen pixels.
pub fn cursor() -> (i32, i32) {
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    (p.x, p.y)
}

/// Work area (screen minus taskbar) of the monitor under a point.
pub fn work_area_at(x: i32, y: i32) -> Rect {
    unsafe {
        let mon = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(mon, &mut info);
        info.rcWork.into()
    }
}

/// Whole-monitor bounds under a point (the game is usually borderless fullscreen).
pub fn monitor_at(x: i32, y: i32) -> Rect {
    unsafe {
        let mon = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(mon, &mut info);
        info.rcMonitor.into()
    }
}

/// Seconds since the last keyboard or mouse input (AFK detection).
pub fn idle_seconds() -> u32 {
    let mut info = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    unsafe {
        if !GetLastInputInfo(&mut info).as_bool() {
            return 0;
        }
        GetTickCount().wrapping_sub(info.dwTime) / 1000
    }
}

/// Opens a link or file with the default program. Only http(s) links and existing paths are accepted.
///
/// Runs on its own thread: `ShellExecuteW` pumps window messages while it starts the browser. On the UI thread,
/// inside a click handler, that ran GPUI tasks while GPUI was borrowed and crashed the app.
pub fn open_external(target: &str) {
    use windows::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
    };

    if !(target.starts_with("https://") || target.starts_with("http://") || std::path::Path::new(target).exists()) {
        log::warn!("refused to open {target:?}");
        return;
    }
    let target = HSTRING::from(target);
    std::thread::spawn(move || unsafe {
        // The shell wants COM on the calling thread (Microsoft's guidance for ShellExecute).
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).is_ok();
        let result = ShellExecuteW(None, w!("open"), &target, PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
        // Values up to 32 are errors.
        if result.0 as usize <= 32 {
            log::warn!("could not open a link or folder (error {})", result.0 as usize);
        }
        if com {
            CoUninitialize();
        }
    });
}

/// What Path of Building's window title ends with (after the build's name and class, when PoB shows them).
const POB_TITLE: &str = "Path of Building (PoE2)";

/// Whether a Path of Building window may have the build `name` open: its title names it, or names no build.
pub fn pob_may_have_open(name: &str) -> bool {
    let open = |title: &str| {
        title == POB_TITLE
            || title
                .strip_suffix(POB_TITLE)
                .and_then(|t| t.strip_suffix(" - "))
                .is_some_and(|t| t == name || t.starts_with(&format!("{name} (")))
    };
    pob_titles().iter().any(|t| open(t))
}

/// The titles of the Path of Building windows shown.
fn pob_titles() -> Vec<String> {
    use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowTextW, IsWindowVisible};
    unsafe extern "system" fn each(hwnd: HWND, lparam: LPARAM) -> windows::core::BOOL {
        let titles = unsafe { &mut *(lparam.0 as *mut Vec<String>) };
        let mut buf = [0u16; 512];
        let len = unsafe { GetWindowTextW(hwnd, &mut buf) };
        if len > 0 && unsafe { IsWindowVisible(hwnd) }.as_bool() {
            let title = String::from_utf16_lossy(&buf[..len as usize]);
            if title.ends_with(POB_TITLE) {
                titles.push(title);
            }
        }
        true.into()
    }
    let mut titles: Vec<String> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut titles as *mut Vec<String> as isize));
    }
    titles
}
