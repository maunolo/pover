//! Overlay windows: popups that float over the game without ever taking focus.
//!
//! Windows sends no WM_PAINT to hidden windows, so GPUI would never lay out a hidden overlay and we could
//! not learn its size. A "hidden" overlay is therefore parked off-screen instead. Each overlay root wraps
//! its content in [`fit`], which measures the content every frame; the window is then resized to match and
//! moved to its [`Placement`] (beside the cursor, at a saved spot, ...).
//!
//! Each window costs about 25 MB of memory (its Direct3D swap chain, composition and texture atlas), so an overlay's
//! window opens the first time it is shown and closes once it has been hidden for [`IDLE_CLOSE`].

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, AnyWindowHandle, App, AppContext, Bounds, Context, ForegroundExecutor, IntoElement, ParentElement,
    Pixels, Render, Styled, Window, WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions, canvas, div,
    point, px, size,
};

use crate::win32::window as native;

/// Off-screen spot for a hidden overlay.
pub const PARK: (i32, i32) = (-32000, -32000);

/// Between a window and the one beside it.
pub const SIDE_GAP: i32 = 8;

/// A hidden overlay's window closes after this long; the next show opens it again.
pub const IDLE_CLOSE: Duration = Duration::from_secs(90);

/// Opens the window of a slot: its handle and native handle.
type Opener = Rc<dyn Fn(Slot, &mut App) -> Option<(AnyWindowHandle, isize)>>;

/// Where a shown overlay goes, in physical screen pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Placement {
    Hidden,
    /// Top-left corner at this point (clamped to the monitor).
    At {
        x: i32,
        y: i32,
    },
    /// Beside a point (the cursor): to the right with a gap, or to the left when it does not fit.
    Beside {
        x: i32,
        y: i32,
        gap: i32,
    },
    /// Below-right of a point (menus open under the cursor).
    Below {
        x: i32,
        y: i32,
        gap: i32,
    },
    /// Centered on `x`, top at `y` (a strip over the game).
    TopCenter {
        x: i32,
        y: i32,
    },
    /// Beside another window, level with its top: on its right, or its left where the right has no room.
    SideOf(native::Rect),
    /// Right edge at `right`, top at `y` (a card on the game's right side).
    Right {
        right: i32,
        y: i32,
    },
}

struct SlotState {
    hwnd: isize,
    /// Native window calls run as tasks: calling them inside a GPUI update would re-enter GPUI from the window
    /// procedure while it is borrowed.
    executor: Option<ForegroundExecutor>,
    window: Option<AnyWindowHandle>,
    placement: Placement,
    /// Physical size of the content at the last measure.
    size: (i32, i32),
    /// Rect last applied to the window.
    applied: Option<native::Rect>,
    /// A resize/move task is queued.
    queued: bool,
    opener: Option<Opener>,
    /// The window is being opened (the next frame).
    opening: bool,
    /// The open window is set up as an overlay: it can be placed. GPUI draws a window before `open_window` returns, so
    /// its content is measured before the set-up runs; placed then, the set-up parked it again and it never showed.
    ready: bool,
    /// When it was last hidden (or opened hidden).
    hidden_at: Instant,
}

/// Handle to one overlay window, shared by the app state (shows/hides it) and the root view (measures it).
#[derive(Clone)]
pub struct Slot(Rc<RefCell<SlotState>>);

impl Slot {
    fn new() -> Self {
        Self(Rc::new(RefCell::new(SlotState {
            hwnd: 0,
            executor: None,
            window: None,
            placement: Placement::Hidden,
            size: (0, 0),
            applied: None,
            queued: false,
            opener: None,
            opening: false,
            ready: false,
            hidden_at: Instant::now(),
        })))
    }

    /// Opens the window after the current update (its view may read the state being updated).
    fn ensure_window(&self, cx: &mut App) {
        {
            let mut s = self.0.borrow_mut();
            if s.window.is_some() || s.opening || s.opener.is_none() {
                return;
            }
            s.opening = true;
        }
        let slot = self.clone();
        cx.defer(move |cx| {
            let opener = slot.0.borrow().opener.clone();
            let opened = opener.and_then(|open| open(slot.clone(), cx));
            let mut s = slot.0.borrow_mut();
            s.opening = false;
            if let Some((window, hwnd)) = opened {
                s.window = Some(window);
                s.hwnd = hwnd;
                s.executor = Some(cx.foreground_executor().clone());
            }
        });
    }

    /// Closes the window when it has been hidden for [`IDLE_CLOSE`]: it opens again when next shown.
    pub fn close_if_idle(&self, cx: &mut App) {
        self.close_if_hidden_for(IDLE_CLOSE, cx);
    }

    pub(crate) fn close_if_hidden_for(&self, idle: Duration, cx: &mut App) {
        let window = {
            let mut s = self.0.borrow_mut();
            if s.placement != Placement::Hidden || s.opening || s.hidden_at.elapsed() < idle {
                return;
            }
            let Some(window) = s.window.take() else { return };
            s.hwnd = 0;
            s.ready = false;
            s.applied = None;
            s.queued = false;
            window
        };
        log::info!("closing an idle overlay window");
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, _| window.remove_window());
        });
    }

    /// Opens the window ahead of showing it, still parked: the next show doesn't wait for it.
    pub fn prepare(&self, cx: &mut App) {
        {
            let mut s = self.0.borrow_mut();
            if s.placement == Placement::Hidden {
                s.hidden_at = Instant::now();
            }
        }
        self.ensure_window(cx);
    }

    /// The window's handle (0 before it opens).
    pub fn hwnd(&self) -> isize {
        self.0.borrow().hwnd
    }

    /// Where the window is right now (physical pixels), when shown.
    pub fn rect(&self) -> Option<native::Rect> {
        let s = self.0.borrow();
        (s.placement != Placement::Hidden && s.hwnd != 0).then(|| native::window_rect(s.hwnd))
    }

    /// Shows the overlay at a placement. The window moves on the next frame, once its content is measured.
    pub fn show(&self, placement: Placement, cx: &mut App) {
        self.ensure_window(cx);
        let window = {
            let mut s = self.0.borrow_mut();
            if s.placement == placement {
                return;
            }
            s.placement = placement;
            s.window
        };
        if let Some(window) = window {
            let _ = window.update(cx, |_, window, _| window.refresh());
        }
    }

    /// Parks the overlay off-screen right away.
    pub fn hide(&self) {
        let mut s = self.0.borrow_mut();
        if s.placement == Placement::Hidden {
            return;
        }
        s.placement = Placement::Hidden;
        s.applied = None;
        s.hidden_at = Instant::now();
        if let (hwnd @ 1.., Some(executor)) = (s.hwnd, s.executor.as_ref()) {
            let slot = self.clone();
            executor
                .spawn(async move {
                    // Shown again before the task ran: the next layout places it.
                    if slot.0.borrow().placement == Placement::Hidden {
                        native::move_to(hwnd, PARK.0, PARK.1);
                    }
                })
                .detach();
        }
    }

    /// Where the player dragged the window, when it is no longer where we put it. Adopts that spot.
    pub fn user_moved(&self) -> Option<(i32, i32)> {
        let mut s = self.0.borrow_mut();
        if s.queued || s.placement == Placement::Hidden || s.hwnd == 0 {
            return None;
        }
        let applied = s.applied?;
        let r = native::window_rect(s.hwnd);
        if (r.x, r.y) == (applied.x, applied.y) {
            return None;
        }
        // Not a drag: something else took it off the screen (Windows puts minimized windows there). Back it goes.
        if off_screen(r.x, r.y) {
            s.applied = None;
            s.queued = true;
            if let Some(executor) = &s.executor {
                let slot = self.clone();
                let hwnd = s.hwnd;
                executor
                    .spawn(async move {
                        native::show_no_activate(hwnd);
                        slot.settle();
                    })
                    .detach();
            }
            return None;
        }
        s.placement = Placement::At { x: r.x, y: r.y };
        s.applied = Some(native::Rect { x: r.x, y: r.y, ..applied });
        Some((r.x, r.y))
    }

    /// Keeps the overlay above the game (the game raises itself when it gets focus).
    pub fn raise(&self) {
        let s = self.0.borrow();
        if s.placement != Placement::Hidden && s.hwnd != 0 {
            native::raise_topmost(s.hwnd);
        }
    }

    /// Called while painting with the content's laid-out bounds.
    fn measured(&self, bounds: Bounds<Pixels>, window: &Window, cx: &mut App) {
        let scale = window.scale_factor();
        let w = (f32::from(bounds.size.width) * scale).ceil() as i32;
        let h = (f32::from(bounds.size.height) * scale).ceil() as i32;
        {
            let mut s = self.0.borrow_mut();
            s.size = (w.max(1), h.max(1));
            let Some(target) = target_rect(s.placement, s.size) else {
                return;
            };
            if !s.ready || s.applied == Some(target) || s.queued {
                return;
            }
            s.queued = true;
        }
        // Resizing re-enters the window procedure, so it must not happen while GPUI is drawing.
        let slot = self.clone();
        cx.foreground_executor().spawn(async move { slot.settle() }).detach();
    }

    /// Moves the window where its placement says, at its content's size. Only from a task (see `executor`).
    fn settle(&self) {
        let (hwnd, target) = {
            let mut s = self.0.borrow_mut();
            s.queued = false;
            // Closed, or not measured yet: the next layout places it.
            if !s.ready || s.hwnd == 0 || s.size == (0, 0) {
                return;
            }
            // The placement may have changed while the task waited.
            let Some(target) = target_rect(s.placement, s.size) else {
                return;
            };
            s.applied = Some(target);
            (s.hwnd, target)
        };
        native::place(hwnd, target.x, target.y, target.w, target.h);
    }
}

/// Beyond any monitor: where overlays are parked ([`PARK`]), and where Windows puts minimized windows.
pub fn off_screen(x: i32, y: i32) -> bool {
    x <= -20000 && y <= -20000
}

/// Final window rect for a placement and content size, kept inside the monitor's work area.
fn target_rect(placement: Placement, (w, h): (i32, i32)) -> Option<native::Rect> {
    let (x, y) = match placement {
        Placement::Hidden => return None,
        // Off every monitor on purpose: debug captures and tests of an overlay that must stay off the screen.
        Placement::At { x, y } if cfg!(debug_assertions) && off_screen(x, y) => (x, y),
        Placement::At { x, y } => {
            let area = native::monitor_at(x + 8, y + 8);
            (x.clamp(area.x, (area.x + area.w - w).max(area.x)), y.clamp(area.y, (area.y + area.h - h).max(area.y)))
        }
        Placement::Beside { x, y, gap } => {
            let area = native::work_area_at(x, y);
            let right = x + gap;
            let nx = if right + w <= area.x + area.w { right } else { (x - gap - w).max(area.x) };
            let ny = (y - h / 3).clamp(area.y, (area.y + area.h - h).max(area.y));
            (nx, ny)
        }
        Placement::TopCenter { x, y } => {
            let area = native::monitor_at(x, y + 8);
            (
                (x - w / 2).clamp(area.x, (area.x + area.w - w).max(area.x)),
                y.clamp(area.y, (area.y + area.h - h).max(area.y)),
            )
        }
        Placement::SideOf(r) if cfg!(debug_assertions) && off_screen(r.x, r.y) => (r.x + r.w + SIDE_GAP, r.y),
        Placement::SideOf(r) => side_of(r, native::monitor_at(r.x + r.w / 2, r.y + 8), w, h),
        Placement::Right { right, y } => {
            let area = native::monitor_at(right - 8, y + 8);
            (
                (right - w).clamp(area.x, (area.x + area.w - w).max(area.x)),
                y.clamp(area.y, (area.y + area.h - h).max(area.y)),
            )
        }
        Placement::Below { x, y, gap } => {
            let area = native::work_area_at(x, y);
            let nx = (x + gap).min(area.x + area.w - w).max(area.x);
            let ny = if y + gap + h <= area.y + area.h { y + gap } else { (y - gap - h).max(area.y) };
            (nx, ny)
        }
    };
    Some(native::Rect { x, y, w, h })
}

/// Where a window of this size goes beside `r` on its screen: on its right, else its left, else the side with more
/// room (over it a little); level with its top, or higher when it is too tall for that.
fn side_of(r: native::Rect, area: native::Rect, w: i32, h: i32) -> (i32, i32) {
    let (right, left) = (r.x + r.w + SIDE_GAP, r.x - SIDE_GAP - w);
    let roomier_left = r.x - area.x > area.x + area.w - (r.x + r.w);
    let x = if right + w <= area.x + area.w {
        right
    } else if left >= area.x || roomier_left {
        left.max(area.x)
    } else {
        (area.x + area.w - w).max(area.x)
    };
    (x, r.y.clamp(area.y, (area.y + area.h - h).max(area.y)))
}

/// An overlay, parked and never focused: its window opens the first time it is shown. The root view must wrap its
/// content in [`fit`]. `click_through`: the mouse goes through it to the game.
pub fn open<V: Render + 'static>(
    movable: bool,
    click_through: bool,
    build: impl Fn(Slot, &mut Window, &mut Context<V>) -> V + 'static,
) -> Option<Slot> {
    let slot = Slot::new();
    let build = Rc::new(build);
    let opener: Opener = Rc::new(move |slot: Slot, cx: &mut App| {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: point(px(PARK.0 as f32), px(PARK.1 as f32)),
                size: size(px(320.), px(200.)),
            })),
            titlebar: None,
            focus: false,
            show: false,
            kind: WindowKind::PopUp,
            is_movable: movable,
            is_resizable: false,
            is_minimizable: false,
            window_background: WindowBackgroundAppearance::Transparent,
            ..Default::default()
        };
        let build = build.clone();
        let opened = slot.clone();
        let handle = match cx.open_window(options, move |window, cx| cx.new(|cx| build(slot, window, cx))) {
            Ok(handle) => handle,
            Err(err) => {
                log::error!("could not open overlay window: {err:#}");
                return None;
            }
        };
        let hwnd = handle.update(cx, |_, window, _| native::hwnd_of(window)).ok().flatten()?;
        cx.foreground_executor()
            .spawn(async move {
                native::make_overlay(hwnd);
                native::remove_frame(hwnd);
                if click_through {
                    native::click_through(hwnd);
                }
                // Shown (so it paints) but parked off-screen, then placed: its first layout is already in.
                native::move_to(hwnd, PARK.0, PARK.1);
                native::show_no_activate(hwnd);
                // Windows may have given it a size of its own; opened ahead of its first show, it stays small.
                if opened.0.borrow().placement == Placement::Hidden {
                    native::place(hwnd, PARK.0, PARK.1, 320, 200);
                }
                {
                    let mut s = opened.0.borrow_mut();
                    // Closed meanwhile.
                    if s.hwnd != hwnd && !s.opening {
                        return;
                    }
                    s.ready = true;
                }
                opened.settle();
            })
            .detach();
        Some((handle.into(), hwnd))
    });
    slot.0.borrow_mut().opener = Some(opener);
    Some(slot)
}

/// Root wrapper for overlay content: lays the content out at its natural size and reports that size.
pub fn fit(slot: &Slot, content: impl IntoElement) -> AnyElement {
    let slot = slot.clone();
    div()
        .size_full()
        .flex()
        .flex_col()
        .items_start()
        .child(
            div().flex_none().relative().child(content).child(
                canvas(move |bounds, window, cx| slot.measured(bounds, window, cx), |_, _, _, _| {})
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
            ),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_side_window_goes_where_it_fits() {
        let screen = native::Rect { x: 0, y: 0, w: 1920, h: 1080 };
        let at = |x: i32, y: i32| side_of(native::Rect { x, y, w: 500, h: 900 }, screen, 440, 500);
        assert_eq!(at(600, 40), (1108, 40), "on the right");
        assert_eq!(at(1400, 40), (952, 40), "no room there: on the left");
        assert_eq!(at(600, 700), (1108, 580), "never past the bottom");
        // Room on neither side: within the screen, over the window a little.
        let wide = native::Rect { x: 400, y: 0, w: 1200, h: 900 };
        assert_eq!(side_of(wide, screen, 440, 500), (0, 0));
        // A second screen on the left.
        let second = native::Rect { x: -1920, y: 0, w: 1920, h: 1080 };
        let price = native::Rect { x: -510, y: 10, w: 500, h: 900 };
        assert_eq!(side_of(price, second, 440, 500), (-958, 10));
    }
}
