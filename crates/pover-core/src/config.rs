//! Settings and saved progress, stored as JSON next to each other in the app data folder.
//! Every struct uses `#[serde(default)]`, so files from older versions (missing fields) still load.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::mod_regex::ModSelection;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Config {
    pub log: LogConfig,
    pub guide: GuideConfig,
    pub timer: TimerConfig,
    pub hud: HudConfig,
    pub hotkeys: Hotkeys,
    pub macros: Vec<ChatMacro>,
    pub item_info: ItemInfoConfig,
    pub map_info: MapInfoConfig,
    pub regex: RegexConfig,
    pub window: WindowConfig,
    pub trade: TradeConfig,
    pub economy: EconomyConfig,
    pub language: LanguageConfig,
    pub pob: PobConfig,
    pub stash: StashConfig,
    pub loot: LootConfig,
    pub build_guide: BuildGuideConfig,
    pub appearance: AppearanceConfig,
}

/// The interface's colours: a preset palette, and an accent colour of the player's own.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AppearanceConfig {
    /// The preset's id ("slate", "ember", "twilight", "frost", "contrast"); an unknown one means the default.
    pub theme: String,
    /// "#rrggbb" in place of the preset's accent; `None` = the preset's own.
    pub accent: Option<String>,
}

impl Default for AppearanceConfig {
    fn default() -> Self {
        Self { theme: "slate".into(), accent: None }
    }
}

/// Pover's language, and the game client's.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LanguageConfig {
    /// Pover's own text and the campaign guide.
    pub app: crate::i18n::Lang,
    /// The game client: how copied items read, and the language of the regex searches. Pover sets it from the
    /// items copied until the player picks one.
    pub game: crate::i18n::Lang,
    pub game_picked: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            log: LogConfig::default(),
            guide: GuideConfig::default(),
            timer: TimerConfig::default(),
            hud: HudConfig::default(),
            hotkeys: Hotkeys::default(),
            macros: default_macros(),
            item_info: ItemInfoConfig::default(),
            map_info: MapInfoConfig::default(),
            regex: RegexConfig::default(),
            window: WindowConfig::default(),
            trade: TradeConfig::default(),
            economy: EconomyConfig::default(),
            language: LanguageConfig::default(),
            pob: PobConfig::default(),
            stash: StashConfig::default(),
            loot: LootConfig::default(),
            build_guide: BuildGuideConfig::default(),
            appearance: AppearanceConfig::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LogConfig {
    /// Chosen by hand; `None` = find it automatically.
    pub file: Option<PathBuf>,
    /// Tracked character; empty = the last one that levelled up.
    pub character: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GuideConfig {
    pub league_start: bool,
    pub show_optionals: bool,
    pub auto_advance: bool,
}

impl Default for GuideConfig {
    fn default() -> Self {
        Self { league_start: true, show_optionals: true, auto_advance: true }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TimerConfig {
    pub enabled: bool,
    /// Starts when the character enters The Riverbank.
    pub auto_start: bool,
    pub pause_on_focus_loss: bool,
    pub pause_afk: bool,
    pub afk_seconds: u32,
    pub pause_in_hideout: bool,
}

impl Default for TimerConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            auto_start: true,
            pause_on_focus_loss: true,
            pause_afk: true,
            afk_seconds: 10,
            pause_in_hideout: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct HudConfig {
    pub enabled: bool,
    /// Only shown while the game is focused.
    pub only_with_game: bool,
    pub opacity: f32,
    pub show_timers: bool,
    /// Hidden in the atlas, hideout and endgame.
    pub hide_outside_campaign: bool,
    /// Size multiplier on top of the automatic resolution scale.
    pub scale: f32,
    /// Top-left corner in screen pixels; `None` = default spot.
    pub position: Option<(i32, i32)>,
}

impl Default for HudConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            only_with_game: true,
            opacity: 0.94,
            show_timers: true,
            hide_outside_campaign: true,
            scale: 1.0,
            position: None,
        }
    }
}

/// Hotkeys as accelerator text ("F6", "Ctrl+Alt+D", "Capslock"); empty = off. See [`crate::hotkey`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Hotkeys {
    pub prev: String,
    pub next: String,
    pub pause: String,
    pub toggle_hud: String,
    pub omnikey: String,
    pub hideout: String,
    pub macro_menu: String,
    pub regex_menu: String,
    /// Copies the item under the cursor and prices it; the window closes when the mouse moves away.
    pub price_check: String,
    /// Same, but the window stays until closed.
    pub price_check_locked: String,
    /// Held: poe.ninja prices over the special stash tab shown.
    pub stash_prices: String,
    /// Shows (or closes) the build guide's step over the game.
    pub build_step: String,
}

impl Default for Hotkeys {
    fn default() -> Self {
        Self {
            prev: String::new(),
            next: String::new(),
            pause: String::new(),
            toggle_hud: String::new(),
            omnikey: "CapsLock".into(),
            hideout: "F5".into(),
            macro_menu: "F3".into(),
            regex_menu: "F6".into(),
            price_check: "Ctrl+D".into(),
            price_check_locked: "Ctrl+Alt+D".into(),
            stash_prices: "F7".into(),
            build_step: "Alt+B".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ChatMacro {
    pub id: String,
    pub label: String,
    pub command: String,
}

impl Default for ChatMacro {
    fn default() -> Self {
        Self { id: new_id(), label: String::new(), command: String::new() }
    }
}

pub fn default_macros() -> Vec<ChatMacro> {
    [
        ("m-hideout", "Hideout", "/hideout"),
        ("m-exit", "Character select", "/exit"),
        ("m-dnd", "Do not disturb", "/dnd"),
        ("m-afk", "AFK", "/afk"),
        ("m-played", "Time played", "/played"),
        ("m-deaths", "Deaths", "/deaths"),
    ]
    .into_iter()
    .map(|(id, label, command)| ChatMacro { id: id.into(), label: label.into(), command: command.into() })
    .collect()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ItemInfoConfig {
    /// Show the item popup when an item is copied in game.
    pub enabled: bool,
    /// The omnikey sends one Ctrl+Alt+C per press.
    pub omnikey: bool,
}

impl Default for ItemInfoConfig {
    fn default() -> Self {
        Self { enabled: true, omnikey: true }
    }
}

/// Waystone check: danger ratings (0–4) and farm interest (0–3) per modifier id, minimum property values.
///
/// The active risk profile lives in `ranks` / `hidden` and the active farm profile in `interest` / `mins`; the
/// other profiles wait in `profiles` / `farm_profiles` (see [`crate::map_profiles`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MapInfoConfig {
    pub enabled: bool,
    pub ranks: BTreeMap<String, u8>,
    pub hidden: BTreeMap<String, bool>,
    pub interest: BTreeMap<String, u8>,
    /// Minimum value per property key ("rarity", "quantity"...).
    pub mins: BTreeMap<String, u32>,
    /// Name of the active risk profile.
    pub profile: String,
    pub profiles: BTreeMap<String, RiskProfile>,
    /// Name of the active farm profile.
    pub farm_profile: String,
    pub farm_profiles: BTreeMap<String, FarmProfile>,
    pub search: MapSearchConfig,
}

impl Default for MapInfoConfig {
    fn default() -> Self {
        let farm = crate::map_profiles::FarmTemplate::Currency.profile();
        Self {
            enabled: true,
            ranks: BTreeMap::new(),
            hidden: BTreeMap::new(),
            interest: farm.interest,
            mins: farm.mins,
            profile: crate::map_profiles::DEFAULT_RISK.into(),
            profiles: BTreeMap::new(),
            farm_profile: crate::map_profiles::DEFAULT_FARM.into(),
            farm_profiles: BTreeMap::new(),
            search: MapSearchConfig::default(),
        }
    }
}

/// Danger ratings of a stored risk profile: only the ratings changed from the defaults, and hidden modifiers.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RiskProfile {
    pub ranks: BTreeMap<String, u8>,
    pub hidden: BTreeMap<String, bool>,
}

/// Stars and property minimums of a stored farm profile.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct FarmProfile {
    pub interest: BTreeMap<String, u8>,
    pub mins: BTreeMap<String, u32>,
}

/// Options of the waystone search (Maps → Search).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MapSearchConfig {
    pub avoid: bool,
    /// Leave out waystones with a modifier of this many skulls or more (1–3).
    pub avoid_skulls: u8,
    pub find: bool,
    /// Look for modifiers with this many stars or more (1–3).
    pub min_stars: u8,
    /// Every wanted modifier (instead of at least one).
    pub all: bool,
}

impl Default for MapSearchConfig {
    fn default() -> Self {
        Self { avoid: true, avoid_skulls: 3, find: true, min_stars: 1, all: false }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SavedSearch {
    pub id: String,
    pub name: String,
    pub category: String,
    /// One or more search strings (the quick menu pastes the first; shift picks the others).
    pub variants: Vec<String>,
    /// Favorites appear first and are the ones in the quick menu.
    pub fav: bool,
    /// What the regex builder made it from, so it can be opened there again.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub builder: Option<BuilderPicks>,
}

impl Default for SavedSearch {
    fn default() -> Self {
        Self {
            id: new_id(),
            name: String::new(),
            category: "Vendor".into(),
            variants: Vec::new(),
            fav: false,
            builder: None,
        }
    }
}

/// The regex builder's choices behind a saved search.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BuilderPicks {
    /// Item type ids, in catalog order.
    pub types: Vec<String>,
    /// Picked modifiers of each type, in pick order, with their minimum.
    pub picks: BTreeMap<String, Vec<BuilderMod>>,
    /// Every modifier must be on the item.
    pub all: bool,
    /// One search for every type.
    pub joined: bool,
    pub item_level: Option<u32>,
    pub max_required_level: Option<u32>,
    /// Made in the item base, tablet or relic builder instead (the fields above are then empty).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mod_regex: Option<ModSelection>,
    /// Made in the waystone builder instead.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub waystone: Option<WaystonePicks>,
}

/// What a waystone search was made from: the profiles and the search options.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct WaystonePicks {
    pub risk_profile: String,
    pub farm_profile: String,
    pub search: MapSearchConfig,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BuilderMod {
    pub text: String,
    pub min: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RegexConfig {
    pub saved: Vec<SavedSearch>,
    pub quick: QuickRegexConfig,
}

impl Default for RegexConfig {
    fn default() -> Self {
        let seed = |id: &str, name: &str, variants: &[&str]| SavedSearch {
            id: id.into(),
            name: name.into(),
            category: "Vendor".into(),
            variants: variants.iter().map(|v| v.to_string()).collect(),
            fav: true,
            builder: None,
        };
        Self {
            saved: vec![
                // The same searches as the ready-made ones of the same names (crate::regex_library), so these show
                // starred there.
                seed("seed-ms", "Movement speed boots", &[r#""s: boo" "movement speed""#]),
                seed("seed-res", "Elemental resistances", &[r#""(fire|cold|lightning) res|all elemental res""#]),
                seed("seed-life", "Maximum life", &[r#""to maximum life""#]),
                seed("seed-lvl", "Skill levels", &[r#""vel of all""#]),
            ],
            quick: QuickRegexConfig::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct QuickRegexConfig {
    pub only_favorites: bool,
    pub close_after: bool,
    pub remember: bool,
    pub last_id: Option<String>,
}

impl Default for QuickRegexConfig {
    fn default() -> Self {
        Self { only_favorites: true, close_after: true, remember: true, last_id: None }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct WindowConfig {
    /// Holding ESC in game opens the main window over it.
    pub esc_menu: bool,
    pub start_minimized: bool,
    /// Extra text that counts as the game window title (GeForce NOW and other streaming clients).
    pub game_title: String,
    /// Look for a newer Pover on GitHub at start and every 6 hours.
    pub check_updates: bool,
    /// The main window's size (logical pixels, not maximized) the player left it at; `None`: never resized.
    pub size: Option<(u32, u32)>,
}

impl Default for WindowConfig {
    fn default() -> Self {
        Self { esc_menu: true, start_minimized: false, game_title: String::new(), check_updates: true, size: None }
    }
}

/// Progress that survives restarts: guide step, what is ticked on it and the campaign timer.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SavedState {
    pub guide_step: Option<String>,
    pub guide_finished: bool,
    pub checks: crate::progress::Checks,
    pub timer: crate::timer::TimerState,
    /// Waiting for a new character ("Start over" on the Guide page), and the character left behind.
    pub new_character: Option<LeftCharacter>,
}

/// The character played when the player chose to start over with a new one. Pover ignores its levels in the log
/// until another character levels up.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LeftCharacter {
    /// Empty when Pover knew no character then: the first one to level up is followed.
    pub name: String,
    pub level: u32,
}

impl LeftCharacter {
    /// Whether a level from the log is the character left behind: its name, at its level or above (a new character
    /// given the same name starts below it).
    pub fn is_left(&self, name: &str, level: u32) -> bool {
        self.is_named(name) && level >= self.level
    }

    pub fn is_named(&self, name: &str) -> bool {
        !self.name.is_empty() && name == self.name
    }
}

/// Unique-enough id for user-created entries.
pub fn new_id() -> String {
    use std::sync::atomic::{AtomicU32, Ordering};
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    format!("{now:x}{:x}", COUNTER.fetch_add(1, Ordering::Relaxed))
}

/// JSON file in the app data folder. Writes go to a temp file first, so a crash never leaves half a file.
pub struct JsonStore {
    path: PathBuf,
}

impl JsonStore {
    pub fn new(dir: &Path, name: &str) -> Self {
        Self { path: dir.join(format!("{name}.json")) }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Missing file = defaults. A broken file is kept aside (`.broken.json`) and defaults are used.
    pub fn load<T: DeserializeOwned + Default>(&self) -> T {
        let Ok(text) = std::fs::read_to_string(&self.path) else {
            return T::default();
        };
        match serde_json::from_str(&text) {
            Ok(v) => v,
            Err(err) => {
                log::warn!("{} is not valid ({err}); starting from defaults", self.path.display());
                let _ = std::fs::rename(&self.path, self.path.with_extension("broken.json"));
                T::default()
            }
        }
    }

    pub fn save<T: Serialize>(&self, value: &T) -> io::Result<()> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(value).map_err(io::Error::other)?)?;
        std::fs::rename(&tmp, &self.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_character_left_behind_is_ignored_until_another_levels_up() {
        let left = LeftCharacter { name: "Hero".into(), level: 31 };
        assert!(left.is_left("Hero", 31) && left.is_left("Hero", 32));
        // Another character, or a new one given the same name (it starts lower): followed.
        assert!(!left.is_left("Other", 40) && !left.is_left("Hero", 2) && !left.is_left("hero", 31));
        // No character known when the player started over: the first one to level up is followed.
        let none = LeftCharacter::default();
        assert!(!none.is_left("Hero", 31) && !none.is_named(""));
    }

    #[test]
    fn old_files_fill_missing_fields() {
        let cfg: Config = serde_json::from_str(r#"{"hud":{"opacity":0.5},"hotkeys":{"regexMenu":"F7"}}"#).unwrap();
        assert_eq!(cfg.hud.opacity, 0.5);
        assert!(cfg.hud.enabled);
        assert_eq!(cfg.hotkeys.regex_menu, "F7");
        assert_eq!(cfg.hotkeys.omnikey, "CapsLock");
        assert_eq!(cfg.macros.len(), 6);
    }

    #[test]
    fn filters_start_at_the_exact_values_unless_picked_otherwise() {
        let read = |json: &str| {
            let mut t: TradeConfig = serde_json::from_str(json).unwrap();
            t.upgrade();
            t.spread
        };
        assert_eq!(TradeConfig::default().spread, 0);
        assert_eq!(read(r#"{"spread":10}"#), 0, "0.6.7's default");
        assert_eq!(read(r#"{"spread":20}"#), 20, "the player's pick");
        assert_eq!(read(r#"{"startBelow":5}"#), 5);
        let saved = serde_json::to_value(TradeConfig { spread: 5, ..TradeConfig::default() }).unwrap();
        assert_eq!((saved.get("startBelow").and_then(|v| v.as_u64()), saved.get("spread")), (Some(5), None));
    }

    #[test]
    fn searches_show_instant_buyouts_unless_picked_otherwise() {
        use crate::trade::ListingStatus;
        let read = |json: &str| {
            let mut t: TradeConfig = serde_json::from_str(json).unwrap();
            t.upgrade();
            t.status
        };
        assert_eq!(TradeConfig::default().status, ListingStatus::Securable);
        assert_eq!(read(r#"{"status":"available"}"#), ListingStatus::Securable, "0.6.7's default");
        assert_eq!(read(r#"{"status":"any"}"#), ListingStatus::Any, "the player's pick");
        assert_eq!(read(r#"{"listings":"available"}"#), ListingStatus::Available);
        let saved = serde_json::to_value(TradeConfig::default()).unwrap();
        assert_eq!((saved.get("listings").and_then(|v| v.as_str()), saved.get("status")), (Some("securable"), None));
    }

    #[test]
    fn store_round_trip() {
        let dir = std::env::temp_dir().join(format!("pover-store-test-{}", std::process::id()));
        let store = JsonStore::new(&dir, "config");
        let mut cfg = Config::default();
        cfg.log.character = "Hero".into();
        store.save(&cfg).unwrap();
        let back: Config = store.load();
        assert_eq!(back, cfg);
        std::fs::write(store.path(), "{ not json").unwrap();
        let fallback: Config = store.load();
        assert_eq!(fallback, Config::default());
        std::fs::remove_dir_all(&dir).ok();
    }
}

/// Price check on the official trade site.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TradeConfig {
    pub enabled: bool,
    /// Trade league; empty = the current challenge league.
    pub league: String,
    /// Which listings a search shows: instant buyout only by default (since 0.6.8).
    #[serde(rename = "listings")]
    pub status: crate::trade::ListingStatus,
    /// The same setting as 0.6.7 and older saved it, when instant buyout and online sellers was the default: see
    /// [`Self::upgrade`].
    #[serde(rename = "status", skip_serializing)]
    old_status: Option<crate::trade::ListingStatus>,
    /// Only listings put up or changed within this time.
    pub listed: crate::trade::ListedWithin,
    /// Only listings asking for this currency.
    pub priced_in: crate::trade::PricedIn,
    /// Modifier filters start at this percent below the item's own roll: 0 (the default since 0.6.8) at the item's
    /// exact values.
    #[serde(rename = "startBelow")]
    pub spread: u32,
    /// The same setting as 0.6.7 and older saved it, when they started 10% below by default: see [`Self::upgrade`].
    #[serde(rename = "spread", skip_serializing)]
    old_spread: Option<u32>,
    /// What bulk items are priced in on the exchange ("exalted", "divine", "chaos").
    pub exchange_currency: String,
    /// A private league, by its name on the trade site ("My League (PL12345)"). The site searches it only for
    /// its logged-in members, so Pover builds the search and opens it in the browser. Empty: none.
    pub private_league: String,
    /// The player's trade account ("Name#1234"), to mark their own listings. Learned from a listing of the
    /// character the game log shows, or typed in Settings.
    pub account: String,
    /// Rare and magic equipment starts with the lines that matter to the build on the Build page (Path of
    /// Building weighs them), when it is calculated.
    pub build_lines: bool,
    /// The price check's line on connecting Path of Building, until the player closes it.
    pub pob_hint: bool,
}

impl Default for TradeConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            league: String::new(),
            status: crate::trade::ListingStatus::default(),
            old_status: None,
            listed: crate::trade::ListedWithin::default(),
            priced_in: crate::trade::PricedIn::default(),
            spread: 0,
            old_spread: None,
            exchange_currency: "exalted".into(),
            private_league: String::new(),
            account: String::new(),
            build_lines: true,
            pob_hint: true,
        }
    }
}

impl TradeConfig {
    /// Settings saved by 0.6.7 or older: filters now start at the item's exact values and searches show instant
    /// buyouts only, unless the player had picked something else than the old defaults (10% below, instant buyout
    /// and online sellers), which is kept.
    pub fn upgrade(&mut self) {
        if let Some(old) = self.old_spread.take()
            && old != 10
        {
            self.spread = old;
        }
        if let Some(old) = self.old_status.take()
            && old != crate::trade::ListingStatus::Available
        {
            self.status = old;
        }
    }
}

/// Path of Building: where it is, the build Pover calculates and what the player picked in it.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PobConfig {
    /// PoB's folder, picked by the player; `None` = look where its installer puts it.
    pub dir: Option<PathBuf>,
    /// The build file loaded last.
    pub build: Option<PathBuf>,
    /// Main skill, sets and boss kind picked for that build.
    pub selection: crate::pob::Selection,
    /// Don't compare the items copied in game with the build (in the item popup).
    pub no_popup: bool,
    /// The top price of the upgrades searched on trade (none: any price).
    pub upgrade_max: Option<f64>,
    /// That price is in divine orbs (else exalted orbs).
    pub upgrade_divine: bool,
    /// What an upgrade should improve for the build picked, by PoB slot ("Weapon 1": speed, "Weapon 1 Swap":
    /// damage). Cleared with the selection when another build is picked.
    pub upgrade_focus: std::collections::HashMap<String, crate::pob::UpgradeFocus>,
}

/// Prices over the special stash tabs (held hotkey).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct StashConfig {
    /// The tab shown (`stash_tabs::TABS` id; "" = the first).
    pub tab: String,
    /// Tabs kept inside a stash folder (the game draws them lower).
    pub folders: Vec<String>,
    /// Fine adjustment of the tags, in game pixels.
    pub offset_x: i32,
    pub offset_y: i32,
    /// Prices under this many exalted orbs get no tag (0: every price).
    pub min: f64,
    /// The same key reads the Remnant reward window from the screen (the player's choice; off by default).
    pub read_remnant: bool,
}

/// poe.ninja price tables.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct EconomyConfig {
    /// Starred item ids ("divine", "lesser-desert-rune").
    pub favorites: Vec<String>,
}

/// The loot filter Pover edits: a copy of one the player imported (kept in the app's folder), and their edits.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LootConfig {
    /// The filter imported, as the game lists it ("" = none yet).
    pub name: String,
    /// The file it was imported from (a filter the game downloaded, or one of the player's).
    pub from: Option<PathBuf>,
    /// That file's time when it was imported (epoch ms): a newer file is a newer copy of the filter.
    pub from_modified: u64,
    /// When it was imported (epoch ms).
    pub imported: u64,
    /// The player's edits, in order.
    pub changes: Vec<crate::filter::Change>,
}

/// The Guide page: build guides imported (kept in the app's folder, one file each) and the one followed; the notice
/// over the game when a step starts, and the step's card (its hotkey).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BuildGuideConfig {
    /// The guide followed (its id; "" = the first one).
    pub follow: String,
    /// A notice over the game when a new step starts.
    pub notices: bool,
    /// The notice comes when the character's level reaches the step…
    pub on_level: bool,
    /// …and when an area of the next step's level is entered before that.
    pub on_area: bool,
    /// How long a notice stays, in seconds; 0 until Esc.
    pub notice_secs: u32,
    pub notice_at: NoticeAt,
    /// The step's card leaves out the supports, the note and the next step.
    pub compact: bool,
    /// The Campaign HUD shows the build's step.
    pub hud_line: bool,
}

impl Default for BuildGuideConfig {
    fn default() -> Self {
        Self {
            follow: String::new(),
            notices: true,
            on_level: true,
            on_area: true,
            notice_secs: 8,
            notice_at: NoticeAt::TopCentre,
            compact: false,
            hud_line: true,
        }
    }
}

/// Where the notice of a new build step shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NoticeAt {
    #[default]
    TopCentre,
    /// Under the Campaign HUD (at the top centre while it is hidden).
    UnderHud,
}
