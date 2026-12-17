//! Tray icon: open the window, show/hide the HUD, quit.

use std::cell::RefCell;

use futures::channel::mpsc::UnboundedSender;
use pover_core::tr;
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::state::AppEvent;
use crate::theme;

/// The icon and its menu items (open, HUD, quit), kept to name them again after a change of language.
struct Tray {
    _icon: TrayIcon,
    items: [MenuItem; 3],
}

thread_local! {
    static TRAY: RefCell<Option<Tray>> = const { RefCell::new(None) };
}

/// The menu's text in Pover's language: open, HUD, quit.
fn item_texts() -> [&'static str; 3] {
    [tr!("Open Pover"), tr!("Show / hide HUD"), tr!("Quit")]
}

/// The app icon embedded in pover.exe, at the tray's size for the screen's scale; else the one drawn in code.
fn app_icon() -> Option<Icon> {
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSMICON};
    let side = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16) as u32;
    Icon::from_resource(1, Some((side, side)))
        .inspect_err(|err| log::warn!("tray icon from the exe: {err}"))
        .ok()
        .or_else(|| {
            let (rgba, size) = icon_rgba();
            Icon::from_rgba(rgba, size, size).inspect_err(|err| log::error!("tray icon: {err}")).ok()
        })
}

/// 32×32 app icon drawn in code: a teal rounded square with a dark "P".
pub fn icon_rgba() -> (Vec<u8>, u32) {
    const N: i32 = 32;
    let teal = theme::accent().to_be_bytes();
    let ink = theme::accent_ink().to_be_bytes();
    let mut px = vec![0u8; (N * N * 4) as usize];
    let inside = |x: i32, y: i32| {
        let r = 7;
        let cx = x.clamp(r, N - 1 - r);
        let cy = y.clamp(r, N - 1 - r);
        let (dx, dy) = (x - cx, y - cy);
        dx * dx + dy * dy <= r * r
    };
    let letter = |x: i32, y: i32| {
        let stem = (9..13).contains(&x) && (7..25).contains(&y);
        let top = (13..20).contains(&x) && (7..11).contains(&y);
        let mid = (13..20).contains(&x) && (15..19).contains(&y);
        let side = (20..24).contains(&x) && (9..17).contains(&y);
        stem || top || mid || side
    };
    for y in 0..N {
        for x in 0..N {
            let i = ((y * N + x) * 4) as usize;
            if !inside(x, y) {
                continue;
            }
            let c = if letter(x, y) { ink } else { teal };
            px[i..i + 4].copy_from_slice(&[c[1], c[2], c[3], 255]);
        }
    }
    (px, N as u32)
}

pub fn install(tx: UnboundedSender<AppEvent>) {
    // The benchmark's Pover shows no tray icon.
    #[cfg(debug_assertions)]
    if crate::bench::capturing() {
        return;
    }
    let menu = Menu::new();
    let [open, hud, quit] = item_texts().map(|text| MenuItem::new(text, true, None));
    if let Err(err) = menu.append_items(&[&open, &hud, &PredefinedMenuItem::separator(), &quit]) {
        log::error!("tray menu: {err}");
    }
    let Some(icon) = app_icon() else { return };
    let tray = TrayIconBuilder::new()
        .with_tooltip("Pover")
        .with_icon(icon)
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build();
    let tray = match tray {
        Ok(t) => t,
        Err(err) => {
            log::error!("tray icon: {err}");
            return;
        }
    };
    let (open_id, hud_id, quit_id) = (open.id().clone(), hud.id().clone(), quit.id().clone());
    let menu_tx = tx.clone();
    MenuEvent::set_event_handler(Some(move |e: MenuEvent| {
        let event = if e.id == open_id {
            AppEvent::ShowMain
        } else if e.id == hud_id {
            AppEvent::ToggleHud
        } else if e.id == quit_id {
            AppEvent::Quit
        } else {
            return;
        };
        let _ = menu_tx.unbounded_send(event);
    }));
    TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
        if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
            let _ = tx.unbounded_send(AppEvent::ShowMain);
        }
    }));
    TRAY.with(|t| *t.borrow_mut() = Some(Tray { _icon: tray, items: [open, hud, quit] }));
}

/// Names the menu items again in Pover's language.
pub fn relabel() {
    TRAY.with(|t| {
        if let Some(tray) = t.borrow().as_ref() {
            for (item, text) in tray.items.iter().zip(item_texts()) {
                item.set_text(text);
            }
        }
    });
}

/// Removes the icon right away (otherwise it lingers until the mouse passes over it).
pub fn remove() {
    TRAY.with(|t| drop(t.borrow_mut().take()));
}
