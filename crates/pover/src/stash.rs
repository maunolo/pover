//! Prices over the game while the stash prices key is held.
//!
//! - The special stash tabs: each slot of the tab picked gets its poe.ninja price. Nothing is read from the screen:
//!   these tabs' slots never move, so their places come from a table scaled to the game window. The player picks
//!   the tab in a strip over the game.
//! - The Remnant reward window, when the player turns its reading on: on the key press, Pover copies the part of
//!   the screen where that window sits, reads it with Windows' text recognition on a thread of its own, and
//!   draws each reward's price beside its line. The picture is dropped as soon as it is read; only the rewards
//!   found and their places are kept, while the key is held. Without that window on screen, the stash prices show.

use std::thread;
use std::time::{Duration, Instant};

use futures::channel::oneshot;
use gpui::Context;
use pover_core::hotkey::Accelerator;
use pover_core::i18n::Lang;
use pover_core::item_lang::PtDicts;
use pover_core::remnant::{self, RewardLine};
use pover_core::stash_tabs::StashTabs;

use crate::overlay::{PARK, Placement};
use crate::state::Pover;
use crate::win32::{capture, input, ocr, window as native};

/// How often the key is looked at while the prices show.
const HELD_POLL: Duration = Duration::from_millis(30);

/// The rewards in a copy of the Remnant window's area (taken at `at` in the game window, `client_h` tall), placed
/// in the game window's pixels. The picture is dropped by the reading, the lines read here: only the rewards stay.
fn read_rewards(
    picture: Option<capture::Picture>,
    client_h: i32,
    at: (i32, i32),
    lang: &str,
    names: &[(String, String)],
) -> Vec<RewardLine> {
    let started = Instant::now();
    let found = picture
        .ok_or_else(|| "Windows refused the screen copy".to_string())
        .and_then(|picture| ocr::read(picture, remnant::scale(client_h), lang))
        .map(|lines| remnant::find(&lines, names));
    match &found {
        Ok(f) => log::info!("Remnant window read in {} ms: {} rewards", started.elapsed().as_millis(), f.len()),
        Err(e) => log::warn!("Remnant window not read: {e}"),
    }
    let place = |r: RewardLine| RewardLine { right: r.right + at.0 as f32, mid_y: r.mid_y + at.1 as f32, ..r };
    found.unwrap_or_default().into_iter().map(place).collect()
}

/// The prices shown over the game.
#[derive(Debug, Clone, PartialEq)]
pub struct StashShown {
    /// The game window's inside, in physical screen pixels.
    pub client: native::Rect,
    /// The Remnant window's rewards, in the game window's pixels; None: the stash prices.
    pub remnant: Option<Vec<RewardLine>>,
}

impl Pover {
    /// The stash prices key went down: the prices show until it is released.
    pub fn stash_show(&mut self, cx: &mut Context<Self>) {
        if self.stash.is_some() || self.stash_reading || self.game.hwnd == 0 {
            return;
        }
        let Some(vk) = Accelerator::parse(&self.config.hotkeys.stash_prices).map(|a| a.vk) else { return };
        let client = native::client_rect(self.game.hwnd);
        if client.w <= 0 || client.h <= 0 {
            return;
        }
        if !self.config.stash.read_remnant {
            self.stash_open(client, None, cx);
            self.stash_hold(vk, cx);
            return;
        }
        self.stash_reading = true;
        let (lang, names) = self.remnant_names();
        let (tx, rx) = oneshot::channel();
        let spawned = thread::Builder::new().name("remnant-read".into()).spawn(move || {
            let (x, y, w, h) = remnant::area(client.w, client.h);
            let picture = capture::screen(client.x + x, client.y + y, w, h);
            let _ = tx.send(read_rewards(picture, client.h, (x, y), lang, &names));
        });
        if spawned.is_err() {
            self.stash_reading = false;
            return;
        }
        cx.spawn(async move |this, cx| {
            let found = rx.await.unwrap_or_default();
            let _ = this.update(cx, |s, cx| {
                s.stash_reading = false;
                // Released while it was read: nothing to show.
                if !input::is_key_down(vk) {
                    return;
                }
                s.stash_open(client, (!found.is_empty()).then_some(found), cx);
                s.stash_hold(vk, cx);
            });
        })
        .detach();
    }

    /// Debug builds: the Remnant window's prices from a screenshot of the game (PNG) instead of the screen, parked
    /// off the screen.
    #[cfg(debug_assertions)]
    pub fn stash_demo_remnant(&mut self, file: String, cx: &mut Context<Self>) {
        let (lang, names) = self.remnant_names();
        let (tx, rx) = oneshot::channel();
        thread::spawn(move || {
            let shot = std::fs::read(&file).map_err(|e| e.to_string()).and_then(|b| ocr::decode_png(&b));
            let read = shot.map(|shot| {
                let client = native::Rect { x: PARK.0, y: PARK.1, w: shot.w, h: shot.h };
                let (x, y, w, h) = remnant::area(shot.w, shot.h);
                let part = shot.crop(x, y, w, h);
                drop(shot);
                (client, read_rewards(Some(part), client.h, (x, y), lang, &names))
            });
            let _ = tx.send(read);
        });
        cx.spawn(async move |this, cx| match rx.await {
            Ok(Ok((client, found))) => {
                let _ = this.update(cx, |s, cx| s.stash_open(client, Some(found), cx));
            }
            Ok(Err(e)) => log::warn!("demo screenshot not read: {e}"),
            Err(_) => {}
        })
        .detach();
    }

    /// The game client's language for the text recognition, and the reward names as it writes them.
    fn remnant_names(&self) -> (&'static str, Vec<(String, String)>) {
        if self.config.language.game != Lang::Pt {
            return ("en-US", remnant::names_for(None));
        }
        let dicts = self.market.pt.clone();
        let pt = move |en: &str| dicts.as_deref().unwrap_or_else(|| PtDicts::offline()).pt_name(en).map(str::to_string);
        ("pt-BR", remnant::names_for(Some(&pt)))
    }

    /// Hides the prices when the key goes up.
    fn stash_hold(&mut self, vk: u32, cx: &mut Context<Self>) {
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

    /// Shows the prices over a game window's inside: the Remnant window's rewards when given, else the stash tab.
    /// Parked off the screen in demos (captures).
    pub fn stash_open(&mut self, client: native::Rect, remnant: Option<Vec<RewardLine>>, cx: &mut Context<Self>) {
        let reading = remnant.is_some();
        self.stash = Some(StashShown { client, remnant });
        if reading {
            for kind in remnant::categories() {
                self.ensure_ninja(kind, cx);
            }
        } else {
            self.stash_load_prices(cx);
        }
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

    /// The strip's quick switch: tags under one exalted orb hidden, or every tag shown.
    pub fn stash_toggle_min(&mut self, cx: &mut Context<Self>) {
        let min = &mut self.config.stash.min;
        *min = if *min > 0.0 { 0.0 } else { 1.0 };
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
