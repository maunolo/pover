//! App state: what the windows show, and the reactions to the game log, hotkeys, clipboard and focus.
//!
//! One [`Pover`] entity lives for the whole run. Background threads (log reader, hotkeys, tray) talk to it
//! through [`AppEvent`]s; a 200 ms tick on the UI thread follows the game focus, the clipboard and the
//! overlays' auto-hide rules.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use gpui::{App, AppContext, Context, Entity, WindowHandle};
use pover_core::atlas::{MapHistory, MapTracker, map_id_of};
use pover_core::config::{Config, LeftCharacter, SavedState};
use pover_core::data::{CAMPAIGN_ACTS, ENDGAME_ACT, GameData, StepKind};
use pover_core::db::{self, Db};
use pover_core::guide::Guide;
use pover_core::hotkey::Accelerator;
use pover_core::i18n::{self, Lang};
use pover_core::item::{ParsedItem, looks_like_item, parse_item};
use pover_core::item_lang;
use pover_core::log::{LogEvent, is_campaign_area};
use pover_core::map::{MapInfo, MapMatcher, Verdict, verdict};
use pover_core::paths::LogCandidate;
use pover_core::price_log::{self, PriceRecord};
use pover_core::progress::{self, Checks};
use pover_core::rewards::bonus_step;
use pover_core::timer::{CampaignTimer, PauseReason, TimerEnv};
use pover_core::tr;

use crate::hotkeys::{HotkeyAction, Hotkeys};
use crate::market::{Market, Phase, PriceCheck};
use crate::overlay::{self, Placement, Slot};
use crate::ui::main_window::MainWindow;
use crate::update::Updater;
use crate::win32::{clipboard, focus, input, shell, window as native};

/// Messages from background threads to the UI thread.
pub enum AppEvent {
    Log(Vec<LogEvent>),
    LogFile { path: Option<PathBuf>, error: Option<String> },
    Hotkey(HotkeyAction),
    ShowMain,
    ToggleHud,
    Quit,
}

/// What the log reader thread should follow. `generation` changes whenever the rest does.
#[derive(Default)]
pub struct LogControl {
    pub manual: Option<PathBuf>,
    pub character: String,
    pub generation: u64,
}

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Focus changes shorter than this are ignored (loading screens, alt-tab flicker).
const FOCUS_GRACE: Duration = Duration::from_millis(700);
/// No game window for this long: tell the player we cannot see the game.
const GAME_MISSING_AFTER: Duration = Duration::from_secs(8);
/// The item popup closes when the cursor moves this far (physical pixels) from where it opened.
const ITEM_MOVE_CLOSE: i32 = 220;
const ITEM_TIMEOUT: Duration = Duration::from_secs(30);
/// An item copied on a Portuguese client is still read when the Portuguese lists come within this.
const PT_COPY_WAIT: Duration = Duration::from_secs(20);
const MACRO_MENU_TIMEOUT: Duration = Duration::from_secs(15);
const REGEX_MENU_TIMEOUT: Duration = Duration::from_secs(30);
/// Hold ESC this long to open the main window over the game.
const ESC_HOLD: Duration = Duration::from_millis(250);
/// The chat macro restores the player's clipboard after this delay.
const CLIPBOARD_RESTORE: Duration = Duration::from_millis(1500);

#[derive(Default)]
pub struct GameState {
    pub area_id: Option<String>,
    pub area_level: Option<u32>,
    pub character: Option<String>,
    pub class_name: Option<String>,
    pub char_level: Option<u32>,
    pub on_login: bool,
    /// Game focused, with the grace period applied (overlays use this).
    pub focused: bool,
    /// Game focused right now (keys are only sent and hotkeys only bound with this).
    pub raw_focused: bool,
    pub focus_lost_at: Option<Instant>,
    /// Last game window seen (to give focus back after the main window).
    pub hwnd: isize,
    /// The game runs as administrator and we do not: our keys will not reach it.
    pub elevated: bool,
    pub last_seen: Option<Instant>,
    pub idle_secs: u32,
    /// Our price window while a number is typed in it: the overlays act as if the game were still in front
    /// (hotkeys stay off, so the keys reach the box).
    pub typing_in: isize,
}

impl GameState {
    pub fn missing(&self, started: Instant) -> bool {
        let since = self.last_seen.unwrap_or(started);
        since.elapsed() > GAME_MISSING_AFTER
    }
}

/// The last item copied in game.
pub struct ItemCard {
    pub item: ParsedItem,
    pub raw: String,
    pub map: Option<(MapInfo, Verdict)>,
    shown_at: Instant,
    cursor: (i32, i32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuKind {
    Macros,
    Regex,
}

pub struct Menu {
    pub kind: MenuKind,
    pub selected: usize,
    opened_at: Instant,
}

/// One entry of an open quick menu.
pub struct MenuEntry {
    pub id: String,
    pub label: String,
    pub detail: String,
}

#[derive(Default)]
pub struct Windows {
    pub main: Option<WindowHandle<MainWindow>>,
    pub main_hwnd: isize,
    /// The main window was opened over the game (hold ESC): it is topmost until another window takes the focus,
    /// then stays open behind it.
    pub main_over_game: bool,
    /// ESC went down in the main window: it closes when that ESC is released.
    pub esc_armed: bool,
    pub hud: Option<Slot>,
    pub item: Option<Slot>,
    pub menu: Option<Slot>,
    pub price: Option<Slot>,
    /// The listing under the mouse, beside the price check.
    pub price_side: Option<Slot>,
    /// Stash prices: the tags (click-through) and the strip where the tab is picked.
    pub stash: Option<Slot>,
    pub stash_strip: Option<Slot>,
    /// The build guide's step card and its notice of a new step.
    pub card: Option<Slot>,
    pub notice: Option<Slot>,
}

impl Windows {
    /// Every overlay.
    pub fn overlays(&self) -> impl Iterator<Item = &Slot> {
        let two = [&self.price, &self.price_side];
        [&self.hud, &self.item, &self.menu, &self.stash, &self.stash_strip, &self.card, &self.notice]
            .into_iter()
            .chain(two)
            .flatten()
    }
}

struct ClipWatch {
    last_seq: u32,
    /// Clipboard changes until then are ours (macros, quick regex).
    quiet_until: Option<Instant>,
    /// Since when the clipboard is held by another program (the game writing it).
    busy_since: Option<Instant>,
    /// The last item read (`copy_key`) and when.
    last_item: Option<(String, Instant)>,
}

/// How long to wait for a clipboard another program holds before giving the change up.
const CLIP_BUSY: Duration = Duration::from_millis(600);
/// How long after the copy keys the clipboard is watched closely.
const COPY_WATCH: Duration = Duration::from_millis(600);
/// The same item copied again this soon, without a price check waiting for it, is the same copy.
const REPEAT_COPY: Duration = Duration::from_secs(2);

/// What tells one copied item from another: a simple copy (Ctrl+C) and an advanced one (Ctrl+Alt+C) of the same item
/// give the same key.
fn copy_key(item: &ParsedItem) -> String {
    let props = item.properties.iter().map(|(k, v)| format!("{k}: {v}"));
    let mods = item.mods.iter().flat_map(|m| m.lines.iter().cloned());
    [item.item_class.clone(), item.rarity.clone(), item.name.clone(), item.base.clone()]
        .into_iter()
        .chain(props)
        .chain(mods)
        .collect::<Vec<_>>()
        .join("\n")
}

pub struct Pover {
    pub data: &'static GameData,
    pub config: Config,
    /// Settings, progress and runs (`pover.db`).
    db: Db,
    pub(crate) data_dir: PathBuf,
    pub guide: Guide,
    /// Bonuses received and optionals done, per character.
    pub checks: Checks,
    pub timer: CampaignTimer,
    /// Waiting for a new character ("Start over" on the Guide page): the character left behind, whose levels are
    /// ignored until another one levels up.
    pub new_character: Option<LeftCharacter>,
    /// Endgame map runs.
    pub maps: MapTracker,
    pub game: GameState,
    pub started: Instant,
    pub log_file: Option<PathBuf>,
    pub log_error: Option<String>,
    pub log_candidates: Vec<LogCandidate>,
    pub item: Option<ItemCard>,
    /// The last item copied in game (popup or price check), kept after its window closes: the Crafting page can
    /// load it.
    pub last_copied: Option<ParsedItem>,
    pub menu: Option<Menu>,
    /// Trade site and poe.ninja data.
    pub market: Market,
    /// The open price check.
    pub price: Option<PriceCheck>,
    /// Price checks done, newest first (the History page).
    pub price_log: Vec<PriceRecord>,
    /// Newer versions on GitHub.
    pub update: Updater,
    /// The Build page: Path of Building and the build it calculates.
    pub pob: crate::pob::session::PobState,
    /// Stash prices shown over the game (while their key is held).
    pub stash: Option<crate::stash::StashShown>,
    /// The Loot filter page's work, once it opened.
    pub loot: Option<crate::loot::LootWork>,
    /// The Guide page: build guides imported and the import running.
    pub guides: crate::build_guide::Guides,
    /// The Remnant window is being read, before any price shows.
    pub(crate) stash_reading: bool,
    /// A price check hotkey was pressed: (pinned, when). The next copy opens the check.
    pub(crate) pending_price: Option<(bool, Instant)>,
    /// An item copied on a Portuguese client before Pover could read it: (text, price check pinned?, when).
    pub(crate) pending_pt_copy: Option<(String, Option<bool>, Instant)>,
    /// HUD hidden with the toggle hotkey, its × or the tray.
    pub hud_hidden: bool,
    /// HUD asked for with the toggle hotkey or the tray where the settings hide it (hideout, maps): shown there too,
    /// until it is hidden or the player is back in the campaign.
    pub hud_called: bool,
    pub hotkey_conflicts: Vec<String>,
    pub windows: Windows,
    hotkeys: Hotkeys,
    log_ctl: Arc<Mutex<LogControl>>,
    clip: ClipWatch,
    state_dirty_at: Option<Instant>,
    config_dirty_at: Option<Instant>,
    maps_dirty_at: Option<Instant>,
    last_raise: Instant,
    last_probe: Option<Instant>,
    /// What the HUD timer showed last tick (whole seconds, pause reason): repaint only on change.
    last_timer_view: (u64, Option<PauseReason>),
    esc_pending: bool,
    /// Debug demo: overlays ignore focus and never auto-hide.
    pub demo: bool,
}

impl Pover {
    pub fn new(data: &'static GameData, dir: PathBuf, hotkeys: Hotkeys, log_ctl: Arc<Mutex<LogControl>>) -> Self {
        let db = Db::open(&dir);
        let market = Market::new(dir.clone());
        let mut config: Config = db.load_config();
        // Up to 0.8.6 a HUD parked off the screen could be saved as moved there, and never showed again.
        if config.hud.position.is_some_and(|(x, y)| overlay::off_screen(x, y)) {
            log::info!("the Campaign HUD's saved spot was off the screen: back to its usual one");
            config.hud.position = None;
        }
        #[cfg(debug_assertions)]
        let config = crate::bench::with_overrides(config);
        crate::theme::apply(crate::theme::from_config(&config.appearance));
        i18n::set_lang(config.language.app);
        i18n::set_game_lang(config.language.game);
        // In Pover's language, with the game client's names of areas and bosses.
        let english = config.language.app == Lang::En && config.language.game == Lang::En;
        let data = if english { data } else { GameData::get(config.language.app) };
        let saved: SavedState = db.load_state();
        let maps: MapHistory = db.load_maps();
        let price_log = db.load_price_checks();
        let guides = crate::build_guide::Guides::load(&dir.join("guides"), data);
        {
            let mut ctl = log_ctl.lock().unwrap();
            ctl.manual = config.log.file.clone();
            ctl.character = config.log.character.clone();
            ctl.generation += 1;
        }
        Self {
            data,
            guide: Guide::new(saved.guide_step, saved.guide_finished),
            checks: saved.checks,
            timer: CampaignTimer::new(saved.timer),
            new_character: saved.new_character,
            maps: MapTracker::new(maps),
            config,
            db,
            data_dir: dir,
            game: GameState::default(),
            started: Instant::now(),
            log_file: None,
            log_error: None,
            log_candidates: Vec::new(),
            item: None,
            menu: None,
            market,
            price: None,
            price_log,
            update: Updater::default(),
            pob: Default::default(),
            stash: None,
            loot: None,
            guides,
            stash_reading: false,
            pending_price: None,
            pending_pt_copy: None,
            last_copied: None,
            hud_hidden: false,
            hud_called: false,
            hotkey_conflicts: Vec::new(),
            windows: Windows::default(),
            hotkeys,
            log_ctl,
            clip: ClipWatch { last_seq: clipboard::sequence(), quiet_until: None, busy_since: None, last_item: None },
            state_dirty_at: None,
            config_dirty_at: None,
            maps_dirty_at: None,
            last_raise: Instant::now(),
            last_probe: None,
            last_timer_view: (u64::MAX, None),
            esc_pending: false,
            demo: false,
        }
    }

    /// The character's level against the area's; none in towns and hideouts (the log gives them a level, but
    /// nothing there fights back).
    pub fn level_info(&self) -> pover_core::level::LevelInfo {
        let town = self.game.area_id.as_deref().is_some_and(pover_core::data::GameData::is_town);
        pover_core::level::LevelInfo::new(self.game.char_level, self.game.area_level.filter(|_| !town))
    }

    pub fn character(&self) -> &str {
        self.game.character.as_deref().unwrap_or("")
    }

    // ---------------------------------------------------------------- events

    pub fn handle(&mut self, event: AppEvent, cx: &mut Context<Self>) {
        match event {
            AppEvent::Log(events) => {
                for e in events {
                    self.on_log(e);
                }
                cx.notify();
            }
            AppEvent::LogFile { path, error } => {
                self.log_file = path;
                self.log_error = error;
                cx.notify();
            }
            AppEvent::Hotkey(action) => self.on_hotkey(action, cx),
            AppEvent::ShowMain => self.show_main(false, cx),
            AppEvent::ToggleHud => {
                self.toggle_hud(cx);
                cx.notify();
            }
            AppEvent::Quit => self.quit(cx),
        }
    }

    fn on_log(&mut self, event: LogEvent) {
        let now = now_ms();
        match event {
            LogEvent::Area { area_id, area_level, seed, initial } => {
                self.game.on_login = false;
                self.guide.on_area(self.data, &self.config.guide, &area_id, initial, now);
                if !initial {
                    let character = self.character().to_string();
                    self.timer.on_area(self.data, &self.config.timer, &area_id, &character, now);
                    if self.maps.on_area(self.data, &area_id, seed.as_deref(), area_level, now) {
                        self.maps_dirty_at.get_or_insert(Instant::now());
                    }
                } else {
                    // Recovered from history: only where the player is, no run starts.
                    self.maps.current = map_id_of(&area_id).filter(|id| self.data.atlas_map(id).is_some());
                }
                if is_campaign_area(&area_id) {
                    self.hud_called = false;
                }
                self.game.area_id = Some(area_id);
                self.game.area_level = Some(area_level);
                self.mark_state_dirty();
                if !initial {
                    self.guide_on_area(area_level);
                }
            }
            LogEvent::Level { character, class_name, level, initial } => {
                if !initial {
                    self.timer.on_level(self.data, self.game.area_id.as_deref(), &character, level, now);
                    self.mark_state_dirty();
                }
                // Waiting for a new character: the one left behind is ignored, and another one ends the wait.
                if let Some(left) = &self.new_character {
                    if left.is_left(&character, level) {
                        return;
                    }
                    self.new_character = None;
                    self.mark_state_dirty();
                }
                if !initial {
                    // The same character levelling (not another one, or one of the party).
                    let before = self.game.char_level.filter(|_| self.game.character.as_deref() == Some(&character));
                    self.guide_on_level(before, level);
                }
                self.game.character = Some(character);
                self.game.class_name = Some(class_name);
                self.game.char_level = Some(level);
            }
            LogEvent::Death { initial, .. } => {
                if !initial {
                    self.guide.on_death(now);
                    if self.maps.on_death() {
                        self.maps_dirty_at.get_or_insert(Instant::now());
                    }
                }
            }
            LogEvent::Login { initial } => {
                self.game.on_login = true;
                self.guide.on_login();
                if initial {
                    self.maps.current = None;
                } else if self.maps.on_login(now) {
                    self.maps_dirty_at.get_or_insert(Instant::now());
                }
            }
            LogEvent::Bonus { character, area, text, initial } => self.on_bonus(character, area, &text, initial, now),
            LogEvent::BossDefeated { step_id, initial } => {
                if !initial && self.guide.complete(self.data, &self.config.guide, &step_id, now) {
                    log::info!("guide: boss of {step_id} defeated");
                    self.mark_state_dirty();
                }
            }
        }
    }

    /// A permanent bonus from the log: tick it, and finish its step when it drops from the step's boss.
    fn on_bonus(&mut self, character: Option<String>, area: Option<String>, text: &str, initial: bool, now: u64) {
        let left = self.new_character.as_ref().zip(character.as_deref()).is_some_and(|(l, c)| l.is_named(c));
        if self.game.character.is_none() && !left {
            self.game.character.clone_from(&character);
        }
        let who = character.or_else(|| self.game.character.clone()).unwrap_or_default();
        // The act the bonus belongs to: where it was received, else (hideout) the act being played. The endgame
        // town counts as the last act: Doryani hands out The Beast's book there.
        let act = area
            .as_deref()
            .and_then(|a| self.data.act_of(a))
            .map(|a| if a == ENDGAME_ACT { CAMPAIGN_ACTS } else { a })
            .filter(|a| *a <= CAMPAIGN_ACTS)
            .or_else(|| self.guide.view(self.data, &self.config.guide).current.map(|s| s.act));
        let Some(act) = act else { return };
        let view = self.guide.view(self.data, &self.config.guide);
        let ctx = progress::Context { act, area: area.as_deref(), step: view.current.map(|s| s.id.as_str()) };
        let checks = &self.checks;
        let Some(hit) = progress::match_bonus(self.data, ctx, text, |k| checks.is_checked(&who, k)) else {
            return;
        };
        let bonus = &self.data.bonuses[hit.index];
        if self.checks.set(&who, &progress::bonus_key(bonus), true) {
            log::info!("campaign bonus received: {}", bonus.title);
            self.mark_state_dirty();
        }
        for key in progress::optionals_done_by(self.data, bonus) {
            if self.checks.set(&who, &key, true) {
                log::info!("guide: optional {key} done ({})", bonus.title);
                self.mark_state_dirty();
            }
        }
        if hit.completes
            && !initial
            && let Some(step) = bonus_step(self.data, bonus)
            && self.guide.complete(self.data, &self.config.guide, &step.id, now)
        {
            log::info!("guide: {} done ({})", step.id, bonus.title);
            self.mark_state_dirty();
        }
    }

    /// Ticks or unticks a bonus or optional for the current character (clicked on the HUD or the guide).
    pub fn toggle_check(&mut self, key: &str, cx: &mut Context<Self>) {
        let who = self.character().to_string();
        self.checks.toggle(&who, key);
        self.mark_state_dirty();
        cx.notify();
    }

    pub fn is_checked(&self, key: &str) -> bool {
        self.checks.is_checked(self.character(), key)
    }

    fn on_hotkey(&mut self, action: HotkeyAction, cx: &mut Context<Self>) {
        match action {
            HotkeyAction::GuidePrev => self.guide_prev(cx),
            HotkeyAction::GuideNext => self.guide_next(cx),
            HotkeyAction::TimerPause => self.timer_toggle(cx),
            HotkeyAction::ToggleHud => self.toggle_hud(cx),
            HotkeyAction::Omnikey => self.omnikey(cx),
            HotkeyAction::Hideout => {
                let held = Accelerator::parse(&self.config.hotkeys.hideout);
                self.run_chat("/hideout", held);
            }
            HotkeyAction::MacroMenu => self.toggle_menu(MenuKind::Macros, cx),
            HotkeyAction::RegexMenu => self.toggle_menu(MenuKind::Regex, cx),
            HotkeyAction::PriceCheck => self.price_hotkey(false, cx),
            HotkeyAction::PriceCheckLocked => self.price_hotkey(true, cx),
            HotkeyAction::StashPrices => self.stash_show(cx),
            HotkeyAction::Escape => self.on_escape(cx),
            HotkeyAction::MenuDigit(n) => self.menu_pick(n.saturating_sub(1) as usize, cx),
            HotkeyAction::MenuUp => self.menu_move(-1, cx),
            HotkeyAction::MenuDown => self.menu_move(1, cx),
            HotkeyAction::MenuEnter => {
                if let Some(m) = &self.menu {
                    let i = m.selected;
                    self.menu_pick(i, cx);
                }
            }
            HotkeyAction::BuildStep => self.guide_card_toggle(cx),
            HotkeyAction::BuildStepPrev => self.guide_card_move(-1, cx),
            HotkeyAction::BuildStepNext => self.guide_card_move(1, cx),
        }
        // A menu's digits and a popup's ESC work at once, not from the next tick.
        self.update_hotkeys();
        cx.notify();
    }

    // ---------------------------------------------------------------- tick

    pub fn tick(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        let mut changed = false;

        let fg = focus::foreground(&self.config.window.game_title);
        changed |= self.update_focus(&fg, now);
        if fg.game_focused {
            self.game.last_seen = Some(now);
        } else if self.last_probe.is_none_or(|t| now - t > Duration::from_secs(2)) {
            self.last_probe = Some(now);
            if focus::game_window_exists() {
                self.game.last_seen = Some(now);
            }
        }
        self.game.idle_secs = native::idle_seconds();

        // The main window opened over the game stays open when the player goes back to the game or to another
        // program: it only stops being on top, behind that window. Only the overlays hide with the game.
        if self.windows.main_over_game && fg.hwnd != 0 && fg.hwnd != self.windows.main_hwnd {
            self.windows.main_over_game = false;
            let (hwnd, foreground) = (self.windows.main_hwnd, fg.hwnd);
            cx.foreground_executor().spawn(async move { native::drop_behind(hwnd, foreground) }).detach();
        }

        let env = timer_env_of(&self.game);
        if self.timer.tick(&self.config.timer, &env, now_ms()) {
            self.state_dirty_at.get_or_insert(now);
        }
        let view = (self.timer.total_seconds() as u64, self.timer.pause_reason(&self.config.timer, &env));
        if view != self.last_timer_view {
            self.last_timer_view = view;
            changed = true;
        }

        // The countdown of the trade site's search limit.
        changed |=
            self.price.as_ref().is_some_and(|p| p.phase == Phase::Searching) && crate::net::trade_wait().is_some();

        self.watch_clipboard(now, cx);
        self.tick_update(now, cx);
        self.pob_watch(now, cx);
        changed |= self.auto_hide(now);
        self.update_overlays(cx);
        self.guide_overlays(cx);
        self.update_price_window(cx);
        if self.game.focused && now - self.last_raise > Duration::from_secs(1) {
            self.last_raise = now;
            self.windows.overlays().for_each(Slot::raise);
        }
        changed |= self.update_hotkeys();
        self.flush_saves(now, false);
        if changed {
            cx.notify();
        }
    }

    pub fn timer_env(&self) -> TimerEnv<'_> {
        timer_env_of(&self.game)
    }

    /// Returns true when the (graced) focus flag changed.
    fn update_focus(&mut self, fg: &focus::Foreground, now: Instant) -> bool {
        if fg.game_focused && self.game.last_seen.is_none() {
            log::info!("game window found ({}, class {})", fg.via, fg.class_name);
        }
        self.game.raw_focused = fg.game_focused;
        if !fg.game_focused && fg.hwnd != 0 && fg.hwnd == self.game.typing_in {
            self.game.focus_lost_at = None;
            return false;
        }
        if fg.game_focused {
            self.game.hwnd = fg.hwnd;
            self.game.elevated = fg.game_elevated;
            self.game.focus_lost_at = None;
            if !self.game.focused {
                self.game.focused = true;
                return true;
            }
            return false;
        }
        let lost = *self.game.focus_lost_at.get_or_insert(now);
        if self.game.focused && now - lost >= FOCUS_GRACE {
            self.game.focused = false;
            return true;
        }
        false
    }

    // ---------------------------------------------------------------- clipboard / item popup

    fn watch_clipboard(&mut self, now: Instant, cx: &mut Context<Self>) {
        // A demo run (debug builds, screenshots) shows only what it was told to: it never reads the player's copies,
        // or a forgotten one would open popups over the game next to the real Pover's, and never close them.
        if self.demo {
            return;
        }
        self.expire_pending_price();
        let seq = clipboard::sequence();
        if seq == self.clip.last_seq {
            return;
        }
        if self.clip.quiet_until.is_some_and(|t| now < t) {
            self.clip.last_seq = seq;
            return;
        }
        // Only a copy made while the game is in front is read.
        if (!self.config.item_info.enabled && !self.price_copy_expected()) || !self.game.raw_focused {
            self.clip.last_seq = seq;
            self.pending_price = None;
            return;
        }
        // The game may still be writing it: read it on the next ticks, a few times.
        let text = match clipboard::read() {
            Err(()) if self.clip.busy_since.get_or_insert(now).elapsed() < CLIP_BUSY => return,
            read => read.ok().flatten(),
        };
        self.clip.busy_since = None;
        self.clip.last_seq = seq;
        let Some(mut text) = text else {
            return;
        };
        // A price check waits for an item: anything else copied meanwhile leaves it waiting.
        let pt = item_lang::is_pt_item(&text);
        if !pt && !looks_like_item(&text) {
            if self.price_copy_expected() {
                // Its shape only: the clipboard can hold anything.
                let has = |p: &str| text.lines().any(|l| l.starts_with(p));
                log::info!(
                    "price check: the copy isn't an item's text ({} lines, Item Class line: {}, Rarity line: {})",
                    text.lines().count(),
                    has("Item Class: "),
                    has("Rarity: ")
                );
            }
            return;
        }
        let price = self.take_pending_price();
        if pt {
            self.detect_game_lang(Lang::Pt, cx);
            match self.translate_pt(&text, cx) {
                Some(en) => text = en,
                None => {
                    // Read once the Portuguese lists are in.
                    self.pending_pt_copy = Some((text, price, now));
                    return;
                }
            }
        } else {
            self.detect_game_lang(Lang::En, cx);
        }
        self.read_item(text, price, cx);
    }

    /// An item copied in game, in English: its popup, or the price check when `price` is set.
    fn read_item(&mut self, text: String, price: Option<bool>, cx: &mut Context<Self>) {
        if !looks_like_item(&text) {
            return;
        }
        let Some(item) = parse_item(&text) else { return };
        // One copy can change the clipboard twice (the game writing it in two goes, a clipboard tool). Read again
        // without a price check waiting, it opened the item popup over the price check the first read opened.
        let key = copy_key(&item);
        let again = self.clip.last_item.as_ref().is_some_and(|(k, at)| *k == key && at.elapsed() < REPEAT_COPY);
        self.clip.last_item = Some((key, Instant::now()));
        if again && price.is_none() && (self.price.is_some() || self.item.is_some()) {
            log::info!("clipboard: the same item again, already on screen");
            return;
        }
        self.last_copied = Some(item.clone());
        match price {
            Some(locked) => self.open_price_check(item, locked, cx),
            None => self.show_item(item, text, cx),
        }
    }

    /// The Portuguese copy that waited for the lists, unless it is old news by now.
    pub(crate) fn read_pending_pt_copy(&mut self, cx: &mut Context<Self>) {
        let Some((text, price, at)) = self.pending_pt_copy.take() else {
            return;
        };
        if at.elapsed() > PT_COPY_WAIT {
            return;
        }
        if let Some(en) = self.translate_pt(&text, cx) {
            self.read_item(en, price, cx);
        }
    }

    /// The game client's language, from an item copied in it, until one is picked in Settings.
    fn detect_game_lang(&mut self, lang: Lang, cx: &mut Context<Self>) {
        let l = &mut self.config.language;
        if l.game_picked || l.game == lang {
            return;
        }
        log::info!("game client language: {} (from a copied item)", lang.name());
        l.game = lang;
        i18n::set_game_lang(lang);
        self.data = GameData::get(self.config.language.app);
        self.config_changed(cx);
        cx.refresh_windows();
    }

    pub fn show_item(&mut self, item: ParsedItem, raw: String, cx: &mut Context<Self>) {
        let map = (item.is_waystone() && self.config.map_info.enabled).then(|| {
            let info = MapMatcher::new(&self.data.map_mods).parse(&item, &self.config.map_info);
            let v = verdict(&info);
            (info, v)
        });
        let cursor = native::cursor();
        self.pob_popup_compare(&item.item_class, &raw, cx);
        self.item = Some(ItemCard { item, raw, map, shown_at: Instant::now(), cursor });
        self.close_menu();
        // The newest popup wins, as a price check closes the item popup: two side by side at the cursor overlap,
        // and the item popup would stay open while the pointer is on the price check. A pinned check stays.
        if self.price.as_ref().is_some_and(|p| !p.locked) {
            self.close_price();
        }
        if let Some(slot) = &self.windows.item {
            slot.show(Placement::Beside { x: cursor.0, y: cursor.1, gap: 28 }, cx);
        }
        cx.notify();
    }

    /// Switches to the next risk (`risk`) or farm profile from the waystone popup and judges the waystone again.
    pub fn next_map_profile(&mut self, risk: bool, cx: &mut Context<Self>) {
        use pover_core::map_profiles::{self as profiles, Farm, Risk};
        let m = &mut self.config.map_info;
        let (names, active) = if risk {
            (profiles::names::<Risk>(m), m.profile.clone())
        } else {
            (profiles::names::<Farm>(m), m.farm_profile.clone())
        };
        if names.len() < 2 {
            return;
        }
        let next = names.iter().position(|n| *n == active).map_or(0, |i| (i + 1) % names.len());
        if risk {
            profiles::switch::<Risk>(m, &names[next]);
        } else {
            profiles::switch::<Farm>(m, &names[next]);
        }
        if let Some(card) = &mut self.item
            && card.map.is_some()
        {
            let info = MapMatcher::new(&self.data.map_mods).parse(&card.item, &self.config.map_info);
            let v = verdict(&info);
            card.map = Some((info, v));
        }
        self.config_changed(cx);
    }

    pub fn hide_item(&mut self) {
        self.item = None;
        if let Some(slot) = &self.windows.item {
            slot.hide();
        }
    }

    /// Returns true when something closed.
    fn auto_hide(&mut self, now: Instant) -> bool {
        if self.demo {
            return false;
        }
        let cursor = native::cursor();
        let hovered =
            |slot: &Option<Slot>| slot.as_ref().and_then(Slot::rect).is_some_and(|r| r.contains(cursor.0, cursor.1));
        let mut closed = self.price_auto_hide(cursor);
        if let Some(card) = &self.item {
            let (dx, dy) = (cursor.0 - card.cursor.0, cursor.1 - card.cursor.1);
            let moved = dx * dx + dy * dy > ITEM_MOVE_CLOSE * ITEM_MOVE_CLOSE;
            let old = now - card.shown_at > ITEM_TIMEOUT;
            if !hovered(&self.windows.item) && (moved || old || !self.game.focused) {
                self.hide_item();
                closed = true;
            }
        }
        if let Some(menu) = &self.menu {
            let limit = match menu.kind {
                MenuKind::Macros => MACRO_MENU_TIMEOUT,
                MenuKind::Regex => REGEX_MENU_TIMEOUT,
            };
            if !self.game.focused || (!hovered(&self.windows.menu) && now - menu.opened_at > limit) {
                self.close_menu();
                closed = true;
            }
        }
        closed
    }

    // ---------------------------------------------------------------- HUD

    /// The HUD shows whenever the game is in front.
    fn hud_wanted(&self) -> bool {
        let h = &self.config.hud;
        let Some(area) = self.game.area_id.as_deref() else {
            return false;
        };
        h.enabled
            && !self.hud_hidden
            && !self.game.on_login
            && (!h.hide_outside_campaign || self.hud_called || is_campaign_area(area))
    }

    pub fn hud_should_show(&self) -> bool {
        self.hud_wanted() && (!self.config.hud.only_with_game || self.game.focused || self.demo)
    }

    /// Hides the HUD when it shows, else shows it. In a hideout or a map, where the settings hide it, the key once
    /// only turned a flag nobody saw: the HUD was then missing in the campaign until pressed again.
    fn toggle_hud(&mut self, cx: &mut Context<Self>) {
        let show = !self.hud_wanted();
        self.hud_hidden = !show;
        self.hud_called = show;
        log::info!("campaign HUD {} by the player", if show { "shown" } else { "hidden" });
        self.update_overlays(cx);
    }

    fn hud_default_position(&self) -> (i32, i32) {
        let r = if self.game.hwnd != 0 { native::window_rect(self.game.hwnd) } else { native::monitor_at(0, 0) };
        let m = native::monitor_at(r.x + r.w / 2, r.y + r.h / 2);
        (m.x + 24, m.y + m.h / 6)
    }

    fn update_overlays(&mut self, cx: &mut Context<Self>) {
        let Some(hud) = self.windows.hud.clone() else {
            return;
        };
        if !self.hud_should_show() {
            hud.hide();
            return;
        }
        // A drag by the player wins over the saved spot.
        if let Some((x, y)) = hud.user_moved() {
            self.config.hud.position = Some((x, y));
            self.config_dirty_at.get_or_insert(Instant::now());
        }
        let (x, y) = self.config.hud.position.unwrap_or_else(|| self.hud_default_position());
        hud.show(Placement::At { x, y }, cx);
    }

    // ---------------------------------------------------------------- hotkeys

    /// Binds what makes sense right now. Returns true when the conflict list changed.
    fn update_hotkeys(&mut self) -> bool {
        let mut bindings = Vec::new();
        // Demo runs only show things: they never take keys from the game (or from the Pover in use).
        if self.game.raw_focused && !self.demo {
            let hk = &self.config.hotkeys;
            let mut add = |text: &str, action| {
                if let Some(acc) = Accelerator::parse(text) {
                    bindings.push((acc, action));
                }
            };
            add(&hk.prev, HotkeyAction::GuidePrev);
            add(&hk.next, HotkeyAction::GuideNext);
            add(&hk.pause, HotkeyAction::TimerPause);
            add(&hk.toggle_hud, HotkeyAction::ToggleHud);
            if self.config.item_info.omnikey {
                add(&hk.omnikey, HotkeyAction::Omnikey);
            }
            add(&hk.hideout, HotkeyAction::Hideout);
            add(&hk.macro_menu, HotkeyAction::MacroMenu);
            add(&hk.regex_menu, HotkeyAction::RegexMenu);
            if self.config.trade.enabled {
                add(&hk.price_check, HotkeyAction::PriceCheck);
                add(&hk.price_check_locked, HotkeyAction::PriceCheckLocked);
                add(&hk.stash_prices, HotkeyAction::StashPrices);
            }
            add(&hk.build_step, HotkeyAction::BuildStep);
            // Q and E are the game's: they are the card's only while the pointer is on it.
            if self.guide_card_hovered() {
                bindings.push((Accelerator::key(b'Q' as u32), HotkeyAction::BuildStepPrev));
                bindings.push((Accelerator::key(b'E' as u32), HotkeyAction::BuildStepNext));
            }
            if self.menu.is_some() {
                for n in 1..=9u8 {
                    bindings.push((Accelerator::key(0x30 + n as u32), HotkeyAction::MenuDigit(n)));
                }
                bindings.push((Accelerator::key(0x26), HotkeyAction::MenuUp));
                bindings.push((Accelerator::key(0x28), HotkeyAction::MenuDown));
                bindings.push((Accelerator::key(input::VK_RETURN), HotkeyAction::MenuEnter));
            }
            let guide_shown = self.guides.card.is_some() || self.guides.notice.is_some();
            if self.config.window.esc_menu
                || self.menu.is_some()
                || self.item.is_some()
                || self.price.is_some()
                || guide_shown
            {
                bindings.push((Accelerator::key(input::VK_ESCAPE), HotkeyAction::Escape));
            }
        }
        self.hotkeys.set(bindings);
        let conflicts = self.hotkeys.conflicts();
        if conflicts != self.hotkey_conflicts {
            self.hotkey_conflicts = conflicts;
            return true;
        }
        false
    }

    fn on_escape(&mut self, cx: &mut Context<Self>) {
        if self.esc_pending {
            return;
        }
        self.esc_pending = true;
        let started = Instant::now();
        cx.spawn(async move |this, cx| {
            let held = loop {
                cx.background_executor().timer(Duration::from_millis(20)).await;
                if !input::is_key_down(input::VK_ESCAPE) {
                    break false;
                }
                if started.elapsed() >= ESC_HOLD {
                    break true;
                }
            };
            let _ = this.update(cx, |s, cx| {
                s.esc_pending = false;
                if held && s.config.window.esc_menu {
                    s.show_main(true, cx);
                } else {
                    s.escape_tap(cx);
                }
            });
        })
        .detach();
    }

    /// A short ESC: closes our popup, or goes to the game as a normal ESC.
    fn escape_tap(&mut self, cx: &mut Context<Self>) {
        if self.menu.is_some() {
            self.close_menu();
        } else if self.price.is_some() {
            self.close_price();
        } else if self.item.is_some() {
            self.hide_item();
        } else if self.guides.notice.is_some() {
            self.guide_notice_close();
        } else if self.guides.card.is_some() {
            self.guide_card_close();
        } else {
            self.hotkeys.pass_escape();
        }
        cx.notify();
    }

    // ---------------------------------------------------------------- keys sent to the game

    /// Omnikey: ONE Ctrl+Alt+C so the game copies the item under the cursor; the clipboard watch shows it.
    fn omnikey(&mut self, cx: &mut Context<Self>) {
        if !self.game.raw_focused || !self.config.item_info.enabled {
            return;
        }
        self.send_copy_keys();
        if let Some(slot) = &self.windows.item {
            slot.prepare(cx);
        }
        self.watch_copy(cx);
    }

    /// The copy the keys just asked for, read as soon as the game makes it: the tick looks at the clipboard only
    /// five times a second.
    pub(crate) fn watch_copy(&mut self, cx: &mut Context<Self>) {
        let (started, before) = (Instant::now(), clipboard::sequence());
        cx.spawn(async move |this, cx| {
            while started.elapsed() < COPY_WATCH {
                cx.background_executor().timer(Duration::from_millis(10)).await;
                if clipboard::sequence() == before {
                    continue;
                }
                let waiting = this.update(cx, |s, cx| {
                    let price = s.pending_price.is_some();
                    s.watch_clipboard(Instant::now(), cx);
                    // Not an item yet (or still being written): the next change may be.
                    s.clip.busy_since.is_some() || (price && s.pending_price.is_some())
                });
                if !waiting.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
    }

    /// Ctrl+Alt+C for the game, off the UI thread. The window in front is checked again right before: the focus
    /// read on the last tick can be 200 ms old, and the keys must never go to another program (a chat app in front
    /// would take them as its own shortcut).
    pub(crate) fn send_copy_keys(&self) {
        let title = self.config.window.game_title.clone();
        thread::spawn(move || {
            if !focus::foreground(&title).game_focused {
                log::info!("copy keys not sent: the game is no longer the window in front");
                return;
            }
            input::send_advanced_copy();
        });
    }

    /// Sends one chat command: Enter, paste, Enter. The player's clipboard comes back afterwards.
    pub fn run_chat(&mut self, command: &str, held: Option<Accelerator>) {
        if !self.game.raw_focused {
            return;
        }
        let line: String = command.lines().next().unwrap_or("").trim().chars().take(256).collect();
        if line.is_empty() {
            return;
        }
        self.clip.quiet_until = Some(Instant::now() + CLIPBOARD_RESTORE + Duration::from_millis(500));
        thread::spawn(move || {
            let saved = clipboard::read_text();
            if !clipboard::write_text(&line) {
                log::warn!("chat macro: could not write the clipboard");
                return;
            }
            log::info!("chat macro: {line}");
            input::send_chat_paste(held.as_ref());
            thread::sleep(CLIPBOARD_RESTORE);
            if let Some(saved) = saved {
                clipboard::write_text(&saved);
            }
        });
    }

    /// Quick regex: puts the search in the clipboard and pastes it into the open stash/vendor search.
    fn paste_search(&mut self, text: String) {
        if !self.game.raw_focused || text.is_empty() {
            return;
        }
        self.clip.quiet_until = Some(Instant::now() + Duration::from_millis(600));
        thread::spawn(move || {
            if !clipboard::write_text(&text) {
                log::warn!("quick regex: could not write the clipboard");
                return;
            }
            thread::sleep(Duration::from_millis(15));
            input::send_ctrl_tap(b'F' as u32);
            thread::sleep(Duration::from_millis(45));
            input::send_ctrl_tap(b'V' as u32);
        });
    }

    // ---------------------------------------------------------------- quick menus

    pub fn menu_entries(&self, kind: MenuKind) -> Vec<MenuEntry> {
        match kind {
            MenuKind::Macros => self
                .config
                .macros
                .iter()
                .filter(|m| !m.command.trim().is_empty())
                .take(9)
                .map(|m| MenuEntry { id: m.id.clone(), label: m.label.clone(), detail: m.command.clone() })
                .collect(),
            MenuKind::Regex => {
                let q = &self.config.regex.quick;
                let mut list: Vec<_> = self
                    .config
                    .regex
                    .saved
                    .iter()
                    .filter(|s| !s.variants.is_empty() && (!q.only_favorites || s.fav))
                    .collect();
                list.sort_by_key(|s| !s.fav);
                list.into_iter()
                    .take(9)
                    .map(|s| MenuEntry {
                        id: s.id.clone(),
                        label: s.name.clone(),
                        detail: s.variants.first().cloned().unwrap_or_default(),
                    })
                    .collect()
            }
        }
    }

    fn toggle_menu(&mut self, kind: MenuKind, cx: &mut Context<Self>) {
        if self.menu.as_ref().is_some_and(|m| m.kind == kind) {
            self.close_menu();
            return;
        }
        let entries = self.menu_entries(kind);
        if entries.is_empty() {
            return;
        }
        let selected = match kind {
            MenuKind::Regex if self.config.regex.quick.remember => {
                let last = self.config.regex.quick.last_id.as_deref();
                entries.iter().position(|e| Some(e.id.as_str()) == last).unwrap_or(0)
            }
            _ => 0,
        };
        self.hide_item();
        self.menu = Some(Menu { kind, selected, opened_at: Instant::now() });
        let (x, y) = native::cursor();
        if let Some(slot) = &self.windows.menu {
            slot.show(Placement::Below { x, y, gap: 24 }, cx);
        }
    }

    /// Opens a quick menu at the cursor (debug demo).
    #[cfg(debug_assertions)]
    pub fn open_menu(&mut self, kind: MenuKind, cx: &mut Context<Self>) {
        if self.menu.as_ref().is_none_or(|m| m.kind != kind) {
            self.toggle_menu(kind, cx);
        }
    }

    pub fn close_menu(&mut self) {
        self.menu = None;
        if let Some(slot) = &self.windows.menu {
            slot.hide();
        }
    }

    fn menu_move(&mut self, delta: i32, cx: &mut Context<Self>) {
        let Some(kind) = self.menu.as_ref().map(|m| m.kind) else {
            return;
        };
        let count = self.menu_entries(kind).len() as i32;
        if let Some(m) = self.menu.as_mut()
            && count > 0
        {
            m.selected = (m.selected as i32 + delta).rem_euclid(count) as usize;
            m.opened_at = Instant::now();
        }
        cx.notify();
    }

    /// Runs entry `index` of the open menu (digit key, Enter or click).
    pub fn menu_pick(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(kind) = self.menu.as_ref().map(|m| m.kind) else {
            return;
        };
        let entries = self.menu_entries(kind);
        let Some(entry) = entries.get(index) else {
            return;
        };
        match kind {
            MenuKind::Macros => {
                let command = entry.detail.clone();
                self.close_menu();
                self.run_chat(&command, None);
            }
            MenuKind::Regex => {
                let text = entry.detail.clone();
                let id = entry.id.clone();
                let quick = &mut self.config.regex.quick;
                if quick.remember && quick.last_id.as_deref() != Some(id.as_str()) {
                    quick.last_id = Some(id);
                    self.config_dirty_at.get_or_insert(Instant::now());
                }
                if self.config.regex.quick.close_after {
                    self.close_menu();
                } else if let Some(m) = self.menu.as_mut() {
                    m.selected = index;
                    m.opened_at = Instant::now();
                }
                self.paste_search(text);
            }
        }
        cx.notify();
    }

    // ---------------------------------------------------------------- guide & timer

    pub fn guide_next(&mut self, cx: &mut Context<Self>) {
        self.guide.next(self.data, &self.config.guide, now_ms());
        self.mark_state_dirty();
        cx.notify();
    }

    pub fn guide_prev(&mut self, cx: &mut Context<Self>) {
        self.guide.prev(self.data, &self.config.guide, now_ms());
        self.mark_state_dirty();
        cx.notify();
    }

    pub fn guide_go_to(&mut self, id: &str, cx: &mut Context<Self>) {
        self.guide.go_to(self.data, &self.config.guide, id, now_ms());
        self.mark_state_dirty();
        cx.notify();
    }

    pub fn guide_reset(&mut self, cx: &mut Context<Self>) {
        self.guide.reset(self.data, &self.config.guide, now_ms());
        let who = self.character().to_string();
        self.checks.clear(&who);
        self.mark_state_dirty();
        cx.notify();
    }

    pub fn timer_toggle(&mut self, cx: &mut Context<Self>) {
        let character = self.character().to_string();
        self.timer.toggle_pause(self.data, self.game.area_id.as_deref(), &character, now_ms());
        self.mark_state_dirty();
        cx.notify();
    }

    pub fn timer_reset(&mut self, cx: &mut Context<Self>) {
        self.timer.reset();
        self.mark_state_dirty();
        cx.notify();
    }

    // ---------------------------------------------------------------- main window pages

    /// Puts text in the clipboard (copy buttons). Runs on a thread: the clipboard can wait on other programs.
    pub fn copy_text(&mut self, text: String) {
        self.clip.quiet_until = Some(Instant::now() + Duration::from_millis(600));
        thread::spawn(move || {
            if !clipboard::write_text(&text) {
                log::warn!("could not write the clipboard");
            }
        });
    }

    /// Starred saved searches that the quick menu can paste.
    pub fn favorite_searches(&self) -> usize {
        self.config.regex.saved.iter().filter(|s| s.fav && s.variants.iter().any(|v| !v.trim().is_empty())).count()
    }

    /// In town on a town step: the number of starred searches to remind of (vendor tip), if any.
    pub fn vendor_tip(&self) -> Option<usize> {
        let view = self.guide.view(self.data, &self.config.guide);
        let step = view.current.filter(|_| !view.finished)?;
        let town_step = step.kind == StepKind::Town || step.area.to_lowercase().contains("town");
        // Inside one of the step's optional areas the HUD is about that area instead.
        let here = self.game.area_id.as_deref();
        let in_optional = here.is_some_and(|a| step.optionals.iter().any(|o| o.area.as_deref() == Some(a)));
        let favs = self.favorite_searches();
        (town_step && !in_optional && favs > 0).then_some(favs)
    }

    /// Writes every campaign run to `Documents\Pover\pover-runs.csv`.
    pub fn export_runs_csv(&self) -> Result<PathBuf, String> {
        let dir = shell::documents().ok_or(tr!("Documents folder not found"))?.join("Pover");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = dir.join("pover-runs.csv");
        let text = self.timer.csv(shell::date_time);
        std::fs::write(&path, text).map_err(|e| match e.kind() {
            std::io::ErrorKind::PermissionDenied => {
                tr!("The CSV could not be saved. If it is open (in Excel, for example), close it and export again.")
                    .to_string()
            }
            _ => e.to_string(),
        })?;
        log::info!("runs exported to {}", path.display());
        Ok(path)
    }

    pub fn delete_run(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.timer.delete_run(id) {
            self.mark_state_dirty();
        }
        cx.notify();
    }

    pub fn clear_map_runs(&mut self, cx: &mut Context<Self>) {
        self.maps.clear();
        self.maps_dirty_at.get_or_insert(Instant::now());
        cx.notify();
    }

    // ---------------------------------------------------------------- main window

    pub fn show_main(&mut self, over_game: bool, cx: &mut Context<Self>) {
        let Some(handle) = self.windows.main else {
            return;
        };
        let hwnd = self.windows.main_hwnd;
        self.windows.main_over_game = over_game;
        self.windows.esc_armed = false;
        // Native calls run as tasks (never inside a GPUI update). GPUI restores the first placement and takes
        // the foreground in a task of its own: show first, then activate, then place.
        cx.foreground_executor().spawn(async move { native::show_normal(hwnd) }).detach();
        let _ = handle.update(cx, |_, window, _| window.activate_window());
        let game = self.game.hwnd;
        cx.foreground_executor()
            .spawn(async move {
                native::set_topmost(hwnd, over_game);
                if over_game && game != 0 {
                    // Centered on the game's monitor.
                    let g = native::window_rect(game);
                    let m = native::monitor_at(g.x + g.w / 2, g.y + g.h / 2);
                    let r = native::window_rect(hwnd);
                    native::move_to(hwnd, m.x + (m.w - r.w) / 2, m.y + (m.h - r.h) / 2);
                }
            })
            .detach();
        cx.notify();
    }

    /// Hides the main window. `give_back` returns focus to the game when it was opened over it.
    pub fn hide_main(&mut self, give_back: bool, cx: &mut Context<Self>) {
        let hwnd = self.windows.main_hwnd;
        if hwnd == 0 {
            return;
        }
        let was_over = std::mem::take(&mut self.windows.main_over_game);
        let game = self.game.hwnd;
        cx.foreground_executor()
            .spawn(async move {
                if was_over {
                    native::set_topmost(hwnd, false);
                }
                native::hide(hwnd);
                if was_over && give_back {
                    focus::set_foreground(game);
                }
            })
            .detach();
        cx.notify();
    }

    // ---------------------------------------------------------------- config & persistence

    /// Call after changing `config` from the UI: saves soon and applies what depends on it.
    /// Saves the settings soon (without redrawing).
    pub(crate) fn mark_config_dirty(&mut self) {
        self.config_dirty_at.get_or_insert(Instant::now());
    }

    /// Picks a preset palette and an accent colour of the player's own (`None`: the preset's), for every window.
    pub fn set_theme(&mut self, preset: &str, accent: Option<u32>, cx: &mut Context<Self>) {
        self.config.appearance.theme = preset.to_string();
        self.config.appearance.accent = accent.map(crate::theme::to_hex);
        crate::theme::apply(crate::theme::from_config(&self.config.appearance));
        self.config_changed(cx);
        cx.refresh_windows();
    }

    pub fn config_changed(&mut self, cx: &mut Context<Self>) {
        self.config_dirty_at.get_or_insert(Instant::now());
        {
            let mut ctl = self.log_ctl.lock().unwrap();
            if ctl.manual != self.config.log.file || ctl.character != self.config.log.character {
                ctl.manual = self.config.log.file.clone();
                ctl.character = self.config.log.character.clone();
                ctl.generation += 1;
            }
        }
        self.update_overlays(cx);
        cx.notify();
    }

    pub fn refresh_log_candidates(&mut self, cx: &mut Context<Self>) {
        self.log_candidates = pover_core::paths::find_client_logs();
        cx.notify();
    }

    pub(crate) fn mark_state_dirty(&mut self) {
        self.state_dirty_at.get_or_insert(Instant::now());
    }

    fn flush_saves(&mut self, now: Instant, force: bool) {
        if self.demo {
            return;
        }
        if self.state_dirty_at.is_some_and(|t| force || now - t > Duration::from_secs(3)) {
            self.state_dirty_at = None;
            let saved = SavedState {
                guide_step: self.guide.saved_step().map(str::to_string),
                guide_finished: self.guide.ended_flag(),
                checks: self.checks.clone(),
                timer: self.timer.state.clone(),
                new_character: self.new_character.clone(),
            };
            if let Err(err) = self.db.save_state(&saved) {
                log::error!("could not save progress: {err}");
            }
        }
        if self.maps_dirty_at.is_some_and(|t| force || now - t > Duration::from_secs(3)) {
            self.maps_dirty_at = None;
            if let Err(err) = self.db.save_maps(&self.maps.history) {
                log::error!("could not save the map runs: {err}");
            }
        }
        if self.config_dirty_at.is_some_and(|t| force || now - t > Duration::from_millis(500)) {
            self.config_dirty_at = None;
            if let Err(err) = self.db.save_config(&self.config) {
                log::error!("could not save settings: {err}");
            }
        }
    }

    /// Pover's language: its text and the campaign guide, in every window.
    pub fn set_app_lang(&mut self, lang: Lang, cx: &mut Context<Self>) {
        self.config.language.app = lang;
        i18n::set_lang(lang);
        crate::tray::relabel();
        self.data = GameData::get(lang);
        self.config_changed(cx);
        cx.refresh_windows();
    }

    /// The game client's language, picked in Settings (it then stays, whatever items are copied).
    pub fn set_game_lang(&mut self, lang: Lang, cx: &mut Context<Self>) {
        self.config.language.game = lang;
        self.config.language.game_picked = true;
        i18n::set_game_lang(lang);
        self.data = GameData::get(self.config.language.app);
        if lang == Lang::Pt {
            self.ensure_pt_dicts(cx);
        }
        self.config_changed(cx);
        cx.refresh_windows();
    }

    /// Saves a price check (a new one when `r.id` is 0) and puts it first on the History page. Returns its id.
    pub(crate) fn save_price_record(&mut self, mut r: PriceRecord) -> i64 {
        if self.demo {
            // Demo runs keep nothing: ids only tell rows apart.
            if r.id == 0 {
                r.id = self.price_log.iter().map(|x| x.id).max().unwrap_or(0) + 1;
            }
        } else {
            match self.db.save_price_check(&r) {
                Ok(id) => r.id = id,
                Err(err) => {
                    log::error!("could not save the price check: {err}");
                    return r.id;
                }
            }
        }
        self.price_log.retain(|x| x.id != r.id);
        self.price_log.insert(0, r);
        self.price_log.truncate(price_log::KEEP);
        self.price_log[0].id
    }

    pub fn delete_price_record(&mut self, id: i64, cx: &mut Context<Self>) {
        if !self.demo
            && let Err(err) = self.db.delete_price_check(id)
        {
            log::error!("could not delete the price check: {err}");
            return;
        }
        self.price_log.retain(|x| x.id != id);
        cx.notify();
    }

    pub fn clear_price_records(&mut self, cx: &mut Context<Self>) {
        if !self.demo
            && let Err(err) = self.db.clear_price_checks()
        {
            log::error!("could not clear the price checks: {err}");
            return;
        }
        self.price_log.clear();
        cx.notify();
    }

    /// The database file, in the app data folder.
    pub fn config_path(&self) -> PathBuf {
        self.db.path().map_or_else(|| self.data_dir.join(db::FILE), Path::to_path_buf)
    }

    pub fn quit(&mut self, cx: &mut Context<Self>) {
        self.flush_saves(Instant::now(), true);
        self.hotkeys.set(Vec::new());
        crate::tray::remove();
        cx.quit();
    }
}

fn timer_env_of(game: &GameState) -> TimerEnv<'_> {
    TimerEnv {
        on_login_screen: game.on_login,
        area_id: game.area_id.as_deref(),
        focus_detection: true,
        game_focused: game.focused,
        idle_secs: game.idle_secs,
    }
}

/// Creates the state entity (views get it passed in).
pub fn install(cx: &mut App, state: Pover) -> Entity<Pover> {
    cx.new(|_| state)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ADVANCED: &str = "Item Class: Bows\nRarity: Rare\nGrim Bane\nExpert Shortbow\n--------\nPhysical Damage: 40-80\n--------\nItem Level: 70\n--------\n{ Prefix Modifier \"Tempered\" (Tier: 2) — Damage, Physical, Attack }\n45(40-49)% increased Physical Damage\n--------\nCorrupted";
    const SIMPLE: &str = "Item Class: Bows\nRarity: Rare\nGrim Bane\nExpert Shortbow\n--------\nPhysical Damage: 40-80\n--------\nItem Level: 70\n--------\n45% increased Physical Damage\n--------\nCorrupted";

    #[test]
    fn one_item_copied_twice_has_one_key() {
        let advanced = parse_item(ADVANCED).unwrap();
        let simple = parse_item(SIMPLE).unwrap();
        assert!(advanced.advanced && !simple.advanced);
        assert_eq!(copy_key(&advanced), copy_key(&simple));
        let other = parse_item(&SIMPLE.replace("45% increased", "46% increased")).unwrap();
        assert_ne!(copy_key(&other), copy_key(&simple));
    }
}
