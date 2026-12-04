//! Tray icon: open the window, show/hide the HUD, quit.

use std::cell::RefCell;

use futures::channel::mpsc::UnboundedSender;
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::state::AppEvent;
use crate::theme;

thread_local! {
    static TRAY: RefCell<Option<TrayIcon>> = const { RefCell::new(None) };
}

/// 32×32 app icon drawn in code: a teal rounded square with a dark "P".
pub fn icon_rgba() -> (Vec<u8>, u32) {
    const N: i32 = 32;
    let teal = theme::ACCENT.to_be_bytes();
    let ink = theme::ACCENT_INK.to_be_bytes();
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
    let menu = Menu::new();
    let open = MenuItem::new("Open Pover", true, None);
    let hud = MenuItem::new("Show / hide HUD", true, None);
    let quit = MenuItem::new("Quit", true, None);
    if let Err(err) = menu.append_items(&[&open, &hud, &PredefinedMenuItem::separator(), &quit]) {
        log::error!("tray menu: {err}");
    }
    let (rgba, size) = icon_rgba();
    let icon = match Icon::from_rgba(rgba, size, size) {
        Ok(icon) => icon,
        Err(err) => {
            log::error!("tray icon: {err}");
            return;
        }
    };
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
    TRAY.with(|t| *t.borrow_mut() = Some(tray));
}

/// Removes the icon right away (otherwise it lingers until the mouse passes over it).
pub fn remove() {
    TRAY.with(|t| drop(t.borrow_mut().take()));
}
