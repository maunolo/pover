#![windows_subsystem = "windows"]

//! Pover: a lightweight Path of Exile 2 overlay.

mod app;
#[cfg(debug_assertions)]
mod bench;
mod build_guide;
#[cfg(debug_assertions)]
mod demo;
mod guide_game;
mod hotkeys;
mod images;
mod instance;
mod logger;
mod loot;
mod market;
#[cfg(debug_assertions)]
mod memory;
mod net;
mod overlay;
mod pob;
mod stash;
mod state;
mod theme;
mod tray;
mod ui;
mod update;
mod watchers;
mod win32;

/// Debug builds count the heap for the benchmark's memory report.
#[cfg(debug_assertions)]
#[global_allocator]
static HEAP: memory::Counting = memory::Counting;

fn main() {
    // A PoB worker started by Pover: no window, no log file, no single-instance check.
    if let Some(code) = pob::worker_from_args() {
        std::process::exit(code);
    }
    logger::init(&app::config_dir());
    // Started by an update: the old Pover is still quitting, wait for it (10 s at most).
    let waits = if std::env::args().any(|a| a == update::UPDATED_ARG) { 50 } else { 0 };
    let _instance = if instance::separate() {
        None
    } else {
        let mut guard = instance::acquire();
        for _ in 0..waits {
            if guard.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
            guard = instance::acquire();
        }
        let Some(guard) = guard else {
            instance::signal_existing();
            return;
        };
        Some(guard)
    };
    update::cleanup();
    log::info!("starting Pover {}", env!("CARGO_PKG_VERSION"));
    gpui::Application::new().with_assets(ui::icons::Assets).run(app::run);
}
