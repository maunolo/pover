//! Prices over the special stash tabs while the stash prices key is held: each slot of the tab picked gets its
//! poe.ninja price. Nothing is read from the screen: these tabs' slots never move, so their places come from a
//! table scaled to the game window. The player picks the tab in a strip over the game.

use std::time::Duration;

use gpui::Context;
use pover_core::hotkey::Accelerator;
use pover_core::stash_tabs::StashTabs;

use crate::overlay::{PARK, Placement};
use crate::state::Pover;
use crate::win32::{input, window as native};

/// How often the key is looked at while the prices show.
const HELD_POLL: Duration = Duration::from_millis(30);

/// The prices shown over the game.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StashShown {
    /// The game window's inside, in physical screen pixels.
    pub client: native::Rect,
}

impl Pover {
    /// The stash prices key went down: the prices show until it is released.
    pub fn stash_show(&mut self, cx: &mut Context<Self>) {
        if self.stash.is_some() || self.game.hwnd == 0 {
            return;
        }
        let Some(vk) = Accelerator::parse(&self.config.hotkeys.stash_prices).map(|a| a.vk) else { return };
        let client = native::client_rect(self.game.hwnd);
        if client.w <= 0 || client.h <= 0 {
            return;
        }
        self.stash_open(client, cx);
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(HELD_POLL).await;
                if !input::is_key_down(vk) {
                    break;
                }
                if this.read_with(cx, |s, _| s.stash.is_none()).unwrap_or(true) {
                    return;
                }
            }
            let _ = this.update(cx, |s, cx| s.stash_hide(cx));
        })
        .detach();
    }

    /// Shows the prices over a game window's inside. Parked off the screen in demos (captures).
    pub fn stash_open(&mut self, client: native::Rect, cx: &mut Context<Self>) {
        self.stash = Some(StashShown { client });
        self.stash_load_prices(cx);
        let parked = (client.x, client.y) == PARK;
        if let Some(slot) = &self.windows.stash {
            slot.show(Placement::At { x: client.x, y: client.y }, cx);
        }
        if let Some(slot) = &self.windows.stash_strip {
            let at = if parked {
                Placement::At { x: PARK.0, y: PARK.1 }
            } else {
                Placement::TopCenter { x: client.x + client.w / 2, y: client.y + client.h / 120 }
            };
            slot.show(at, cx);
        }
        cx.notify();
    }

    pub fn stash_hide(&mut self, cx: &mut Context<Self>) {
        if self.stash.take().is_none() {
            return;
        }
        for slot in [&self.windows.stash, &self.windows.stash_strip].into_iter().flatten() {
            slot.hide();
        }
        cx.notify();
    }

    /// The tab picked in the strip.
    pub fn stash_pick_tab(&mut self, id: &str, cx: &mut Context<Self>) {
        self.config.stash.tab = id.to_string();
        self.config_changed(cx);
        self.stash_load_prices(cx);
    }

    /// The tab shown is in a stash folder (the game draws it lower), or not.
    pub fn stash_toggle_folder(&mut self, cx: &mut Context<Self>) {
        let id = StashTabs::get().valid_tab(&self.config.stash.tab).to_string();
        let folders = &mut self.config.stash.folders;
        match folders.iter().position(|f| *f == id) {
            Some(i) => {
                folders.remove(i);
            }
            None => folders.push(id),
        }
        self.config_changed(cx);
    }

    /// The poe.ninja tables the tab shown is priced from.
    fn stash_load_prices(&mut self, cx: &mut Context<Self>) {
        let tabs = StashTabs::get();
        let Some(tab) = tabs.tab(tabs.valid_tab(&self.config.stash.tab)) else { return };
        for kind in tab.types.clone() {
            self.ensure_ninja(&kind, cx);
        }
    }
}
