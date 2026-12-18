//! Startup: state, background threads, overlays, main window, tray, and the event and tick loops.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::StreamExt;
use gpui::{
    App, AppContext, Bounds, Entity, TitlebarOptions, WindowBounds, WindowHandle, WindowKind, WindowOptions, px, size,
};
use pover_core::data::GameData;
use pover_core::i18n::Lang;

use crate::hotkeys::Hotkeys;
use crate::overlay;
use crate::state::{self, AppEvent, LogControl, Pover};
use crate::ui::guide_game::{GuideCard, GuideNotice};
use crate::ui::hud::Hud;
use crate::ui::item::ItemPopup;
use crate::ui::main_window::MainWindow;
use crate::ui::menu::QuickMenu;
use crate::ui::price::PricePopup;
use crate::ui::stash::{StashLayer, StashStrip};
use crate::ui::text_input;
use crate::win32::window as native;
use crate::{instance, tray, watchers};

const TICK: Duration = Duration::from_millis(200);

/// `%APPDATA%\pover`: settings, progress and the log file. `POVER_HOME` points somewhere else (tests).
pub fn config_dir() -> PathBuf {
    if let Some(home) = std::env::var_os("POVER_HOME") {
        return PathBuf::from(home);
    }
    std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("pover")
}

/// Debug builds: the heap at this point of start-up, in the log (the benchmark's memory report).
pub fn checkpoint(_what: &str) {
    #[cfg(debug_assertions)]
    crate::memory::checkpoint(_what);
}

pub fn run(cx: &mut App) {
    checkpoint("before start-up");
    text_input::bind_keys(cx);

    let (tx, mut rx) = futures::channel::mpsc::unbounded::<AppEvent>();
    // English until the settings load (Pover::new switches to the saved language).
    let data: &'static GameData = GameData::get(Lang::En);
    checkpoint("game data");
    let log_ctl = Arc::new(Mutex::new(LogControl::default()));
    let hotkey_tx = tx.clone();
    let hotkeys = Hotkeys::spawn(move |action| {
        let _ = hotkey_tx.unbounded_send(AppEvent::Hotkey(action));
    });
    let state = state::install(cx, Pover::new(data, config_dir(), hotkeys, log_ctl.clone()));
    checkpoint("state");

    watchers::spawn_log_reader(log_ctl, tx.clone());
    if !instance::separate() {
        instance::listen(tx.clone());
    }
    tray::install(tx.clone());

    let hud = {
        let st = state.clone();
        overlay::open(true, false, move |slot, _, cx| Hud::new(slot, st.clone(), cx))
    };
    let item = {
        let st = state.clone();
        overlay::open(false, false, move |slot, _, cx| ItemPopup::new(slot, st.clone(), cx))
    };
    let menu = {
        let st = state.clone();
        overlay::open(false, false, move |slot, _, cx| QuickMenu::new(slot, st.clone(), cx))
    };
    let price = {
        let st = state.clone();
        overlay::open(true, false, move |slot, _, cx| PricePopup::new(slot, st.clone(), cx))
    };
    let stash = {
        let st = state.clone();
        overlay::open(false, true, move |slot, _, cx| StashLayer::new(slot, st.clone(), cx))
    };
    let stash_strip = {
        let st = state.clone();
        overlay::open(false, false, move |slot, _, cx| StashStrip::new(slot, st.clone(), cx))
    };
    let card = {
        let st = state.clone();
        overlay::open(false, false, move |slot, _, cx| GuideCard::new(slot, st.clone(), cx))
    };
    let notice = {
        let st = state.clone();
        overlay::open(false, false, move |slot, _, cx| GuideNotice::new(slot, st.clone(), cx))
    };
    checkpoint("overlays");
    // After an update the new Pover comes back where the player clicked Update.
    let updated = std::env::args().any(|a| a == crate::update::UPDATED_ARG);
    let show = !state.read(cx).config.window.start_minimized || updated;
    let main = open_main(cx, &state, show);
    checkpoint("main window");
    state.update(cx, |s, _| {
        s.windows.hud = hud;
        s.windows.item = item;
        s.windows.menu = menu;
        s.windows.price = price;
        s.windows.stash = stash;
        s.windows.stash_strip = stash_strip;
        s.windows.card = card;
        s.windows.notice = notice;
        if let Some((handle, hwnd)) = main {
            s.windows.main = Some(handle);
            s.windows.main_hwnd = hwnd;
        }
    });

    // Price check data: from the disk cache, downloaded at most once a day. Ready before the first check.
    state.update(cx, |s, cx| {
        if s.config.trade.enabled {
            s.ensure_trade_data(false, cx);
        }
        // A Portuguese client: its items are read as soon as they are copied.
        if s.config.language.game == pover_core::i18n::Lang::Pt {
            s.ensure_pt_dicts(cx);
        }
    });

    let pump = state.clone();
    cx.spawn(async move |cx| {
        while let Some(event) = rx.next().await {
            if pump.update(cx, |s, cx| s.handle(event, cx)).is_err() {
                break;
            }
        }
    })
    .detach();

    #[cfg(debug_assertions)]
    if let Ok(what) = std::env::var("POVER_DEMO") {
        crate::demo::run(&state, &what, cx);
    }
    #[cfg(debug_assertions)]
    crate::bench::start(&state, cx);

    let ticker = state.clone();
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(TICK).await;
            let alive = ticker.update(cx, |s, cx| {
                s.tick(cx);
                s.windows.overlays().cloned().collect::<Vec<_>>()
            });
            let Ok(overlays) = alive else { break };
            // Hidden overlays give back their window's memory after a while.
            let _ = cx.update(|cx| overlays.iter().for_each(|slot| slot.close_if_idle(cx)));
        }
    })
    .detach();
}

fn open_main(cx: &mut App, state: &Entity<Pover>, show: bool) -> Option<(WindowHandle<MainWindow>, isize)> {
    // A bench capture ("offscreen" demo) starts off every monitor, so the real mouse can't leave a hover on it.
    let parked = cfg!(debug_assertions)
        && std::env::var("POVER_DEMO").is_ok_and(|w| w.split(',').any(|p| p.trim() == "offscreen"));
    let bounds = if parked {
        Bounds::new(gpui::point(px(-32000.), px(-32000.)), size(px(960.), px(620.)))
    } else {
        Bounds::centered(None, size(px(960.), px(620.)), cx)
    };
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some("Pover".into()),
            appears_transparent: true,
            traffic_light_position: None,
        }),
        focus: show,
        show,
        kind: WindowKind::Normal,
        is_movable: true,
        is_resizable: true,
        is_minimizable: true,
        window_min_size: Some(size(px(720.), px(460.))),
        app_id: Some("pover".into()),
        ..Default::default()
    };
    let st = state.clone();
    let handle = cx
        .open_window(options, move |window, cx| {
            let view = cx.new(|cx| MainWindow::new(st.clone(), window, cx));
            // Closing only hides: the overlays keep working and the tray brings the window back.
            window.on_window_should_close(cx, move |_, cx| {
                st.update(cx, |s, cx| s.hide_main(false, cx));
                false
            });
            view
        })
        .inspect_err(|err| log::error!("could not open the main window: {err:#}"))
        .ok()?;
    let hwnd = handle.update(cx, |_, window, _| native::hwnd_of(window)).ok().flatten()?;
    Some((handle, hwnd))
}
