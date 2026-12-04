#![windows_subsystem = "windows"]

//! Pover: a lightweight Path of Exile 2 overlay.

mod app;
#[cfg(debug_assertions)]
mod demo;
mod hotkeys;
mod instance;
mod logger;
mod market;
mod net;
mod overlay;
mod state;
mod theme;
mod tray;
mod ui;
mod watchers;
mod win32;

fn main() {
    logger::init(&app::config_dir());
    let _instance = if instance::separate() {
        None
    } else {
        let Some(guard) = instance::acquire() else {
            instance::signal_existing();
            return;
        };
        Some(guard)
    };
    log::info!("starting Pover {}", env!("CARGO_PKG_VERSION"));
    gpui::Application::new().run(app::run);
}
