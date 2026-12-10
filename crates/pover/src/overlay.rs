//! Overlay windows: popups that float over the game without ever taking focus.
//!
//! Windows sends no WM_PAINT to hidden windows, so GPUI would never lay out a hidden overlay and we could
//! not learn its size. A "hidden" overlay is therefore parked off-screen instead. Each overlay root wraps
//! its content in [`fit`], which measures the content every frame; the window is then resized to match and
//! moved to its [`Placement`] (beside the cursor, at a saved spot, ...).

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    AnyElement, AnyWindowHandle, App, AppContext, Bounds, Context, ForegroundExecutor, IntoElement, ParentElement,
    Pixels, Render, Styled, Window, WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions, canvas, div,
    point, px, size,
};

use crate::win32::window as native;

/// Off-screen spot for a hidden overlay.
pub const PARK: (i32, i32) = (-32000, -32000);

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
        })))
    }

    /// Where the window is right now (physical pixels), when shown.
    /// The window's handle (0 before it opens).
    pub fn hwnd(&self) -> isize {
        self.0.borrow().hwnd
    }

    pub fn rect(&self) -> Option<native::Rect> {
        let s = self.0.borrow();
        (s.placement != Placement::Hidden && s.hwnd != 0).then(|| native::window_rect(s.hwnd))
    }

    /// Shows the overlay at a placement. The window moves on the next frame, once its content is measured.
    pub fn show(&self, placement: Placement, cx: &mut App) {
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
            if s.applied == Some(target) || s.queued {
                return;
            }
            s.queued = true;
        }
        // Resizing re-enters the window procedure, so it must not happen while GPUI is drawing.
        let slot = self.clone();
        cx.foreground_executor()
            .spawn(async move {
                let (hwnd, target) = {
                    let mut s = slot.0.borrow_mut();
                    s.queued = false;
                    // The placement may have changed while the task waited.
                    let Some(target) = target_rect(s.placement, s.size) else {
                        return;
                    };
                    s.applied = Some(target);
                    (s.hwnd, target)
                };
                native::place(hwnd, target.x, target.y, target.w, target.h);
            })
            .detach();
    }
}

/// Final window rect for a placement and content size, kept inside the monitor's work area.
fn target_rect(placement: Placement, (w, h): (i32, i32)) -> Option<native::Rect> {
    let (x, y) = match placement {
        Placement::Hidden => return None,
        // The parking spot itself: debug captures of an overlay that must stay off the screen.
        Placement::At { x, y } if (x, y) == PARK => (x, y),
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

/// Opens an overlay window, parked and never focused. The root view must wrap its content in [`fit`].
pub fn open<V: Render + 'static>(
    cx: &mut App,
    movable: bool,
    build: impl FnOnce(Slot, &mut Window, &mut Context<V>) -> V,
) -> Option<Slot> {
    let slot = Slot::new();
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
    let view_slot = slot.clone();
    let handle = match cx.open_window(options, move |window, cx| cx.new(|cx| build(view_slot, window, cx))) {
        Ok(handle) => handle,
        Err(err) => {
            log::error!("could not open overlay window: {err:#}");
            return None;
        }
    };
    let hwnd = handle.update(cx, |_, window, _| native::hwnd_of(window)).ok().flatten()?;
    let executor = cx.foreground_executor().clone();
    executor
        .spawn(async move {
            native::make_overlay(hwnd);
            native::remove_frame(hwnd);
            // Shown (so it paints) but parked off-screen until something places it.
            native::move_to(hwnd, PARK.0, PARK.1);
            native::show_no_activate(hwnd);
        })
        .detach();
    {
        let mut s = slot.0.borrow_mut();
        s.hwnd = hwnd;
        s.window = Some(handle.into());
        s.executor = Some(executor);
    }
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
