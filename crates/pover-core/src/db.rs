//! Pover's saved data, in one SQLite file (`pover.db` in the app data folder).
//!
//! Records get their own tables: saved regex searches, waystone profiles, what is ticked on the guide, campaign
//! runs with their act splits, map runs and price checks. Plain settings sit in `settings`, one JSON value per
//! section of [`Config`] ("hotkeys", "hud"...), so a new setting needs no new column.
//!
//! Versions up to 0.1.2 kept JSON files (`config.json`, `state.json`, `maps.json`). The first start with the
//! database imports them and renames them to `*.json.bak`.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, Statement, Transaction, params};
use serde_json::{Map, Value, json};

use crate::atlas::{MapHistory, MapRun};
use crate::config::{Config, FarmProfile, JsonStore, MapInfoConfig, RiskProfile, SavedSearch, SavedState};
use crate::price_log::{self, PriceRecord};
use crate::progress::Checks;
use crate::timer::{TimerRun, TimerState};

/// The database's file name in the app data folder.
pub const FILE: &str = "pover.db";
/// Schema version, kept in SQLite's `user_version`: how many of [`STEPS`] the file has.
const VERSION: i32 = STEPS.len() as i32;

/// The schema, one step per version. A file of an older version gets the steps it lacks.
const STEPS: [&str; 3] = [SCHEMA_1, SCHEMA_2, SCHEMA_3];

const SCHEMA_1: &str = r"
CREATE TABLE settings (
    section TEXT PRIMARY KEY,
    value   TEXT NOT NULL
);
CREATE TABLE regex_searches (
    position INTEGER PRIMARY KEY,
    id       TEXT NOT NULL,
    name     TEXT NOT NULL,
    category TEXT NOT NULL,
    fav      INTEGER NOT NULL,
    builder  TEXT
);
CREATE TABLE regex_variants (
    search   INTEGER NOT NULL REFERENCES regex_searches(position) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    text     TEXT NOT NULL,
    PRIMARY KEY (search, position)
);
CREATE TABLE waystone_profiles (
    kind   TEXT NOT NULL CHECK (kind IN ('risk', 'farm')),
    name   TEXT NOT NULL,
    active INTEGER NOT NULL,
    PRIMARY KEY (kind, name)
);
CREATE TABLE waystone_profile_values (
    kind    TEXT NOT NULL,
    profile TEXT NOT NULL,
    field   TEXT NOT NULL CHECK (field IN ('rank', 'hidden', 'interest', 'min')),
    key     TEXT NOT NULL,
    value   INTEGER NOT NULL,
    PRIMARY KEY (kind, profile, field, key),
    FOREIGN KEY (kind, profile) REFERENCES waystone_profiles(kind, name) ON DELETE CASCADE
);
CREATE TABLE guide_checks (
    character TEXT NOT NULL,
    key       TEXT NOT NULL,
    PRIMARY KEY (character, key)
);
CREATE TABLE progress (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
CREATE TABLE campaign_runs (
    row        INTEGER PRIMARY KEY,
    id         TEXT NOT NULL,
    started_at INTEGER NOT NULL,
    finished   INTEGER NOT NULL,
    character  TEXT,
    last_act   INTEGER,
    current    INTEGER NOT NULL,
    position   INTEGER NOT NULL
);
CREATE TABLE campaign_splits (
    run  INTEGER NOT NULL REFERENCES campaign_runs(row) ON DELETE CASCADE,
    act  INTEGER NOT NULL,
    secs REAL NOT NULL,
    PRIMARY KEY (run, act)
);
CREATE TABLE map_runs (
    id     INTEGER PRIMARY KEY,
    map_id TEXT NOT NULL,
    seed   TEXT,
    level  INTEGER NOT NULL,
    at     INTEGER NOT NULL,
    secs   INTEGER NOT NULL,
    deaths INTEGER NOT NULL
);
CREATE INDEX map_runs_by_map ON map_runs (map_id);
";

/// 0.2.1: price checks.
const SCHEMA_2: &str = r"
CREATE TABLE price_checks (
    id         INTEGER PRIMARY KEY,
    at         INTEGER NOT NULL,
    name       TEXT NOT NULL,
    base       TEXT NOT NULL,
    rarity     TEXT NOT NULL,
    item_class TEXT NOT NULL,
    item_level INTEGER,
    league     TEXT NOT NULL,
    value      REAL,
    low        REAL,
    high       REAL,
    div_rate   REAL,
    listed     INTEGER NOT NULL,
    confidence TEXT,
    bulk       INTEGER NOT NULL,
    private    INTEGER NOT NULL,
    url        TEXT NOT NULL,
    lines      TEXT NOT NULL
);
CREATE INDEX price_checks_by_time ON price_checks (at);
";

/// 0.7.1: a price check keeps the search's settings and the stack's size. Older Pover versions read the file
/// still (they name the columns they know).
const SCHEMA_3: &str = r"
ALTER TABLE price_checks ADD COLUMN searched TEXT NOT NULL DEFAULT '[]';
ALTER TABLE price_checks ADD COLUMN stack INTEGER;
";

#[derive(Debug)]
pub struct DbError(String);

impl fmt::Display for DbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for DbError {}

impl From<rusqlite::Error> for DbError {
    fn from(e: rusqlite::Error) -> Self {
        Self(e.to_string())
    }
}

impl From<serde_json::Error> for DbError {
    fn from(e: serde_json::Error) -> Self {
        Self(e.to_string())
    }
}

type Result<T> = std::result::Result<T, DbError>;

pub struct Db {
    conn: Connection,
    path: Option<PathBuf>,
}

impl Db {
    /// Opens (or creates) `pover.db` in `dir`, importing the JSON files of older versions the first time. A file
    /// SQLite cannot read is kept aside as `pover.broken.db` and a new one is started; if even that fails, the
    /// data lives in memory until Pover closes.
    pub fn open(dir: &Path) -> Self {
        let path = dir.join(FILE);
        let _ = std::fs::create_dir_all(dir);
        let opened = Self::open_file(&path).or_else(|err| {
            log::error!("{} could not be opened ({err}); starting a new one", path.display());
            let _ = std::fs::rename(&path, path.with_extension("broken.db"));
            Self::open_file(&path)
        });
        match opened {
            Ok((mut db, created)) => {
                if created {
                    db.import_json(dir);
                }
                db
            }
            Err(err) => {
                log::error!("{}: {err}; nothing will be saved", path.display());
                Self::memory()
            }
        }
    }

    /// A database that lives in memory only (tests, or when the file cannot be opened).
    pub fn memory() -> Self {
        let conn = Connection::open_in_memory().expect("in-memory SQLite");
        let mut db = Self { conn, path: None };
        db.migrate().expect("schema");
        db
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    fn open_file(path: &Path) -> Result<(Self, bool)> {
        let conn = Connection::open(path)?;
        let mut db = Self { conn, path: Some(path.to_path_buf()) };
        let created = db.migrate()?;
        Ok((db, created))
    }

    /// Creates the tables on a new file, or adds those of newer versions. Returns whether the file was new.
    fn migrate(&mut self) -> Result<bool> {
        self.conn.pragma_update(None, "foreign_keys", true)?;
        let version: i32 = self.conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if version > VERSION {
            log::warn!("pover.db comes from a newer Pover (schema {version}); reading what this version knows");
            return Ok(false);
        }
        if version == VERSION {
            return Ok(false);
        }
        let tx = self.conn.transaction()?;
        for step in &STEPS[version.max(0) as usize..] {
            tx.execute_batch(step)?;
        }
        tx.pragma_update(None, "user_version", VERSION)?;
        tx.commit()?;
        if version > 0 {
            log::info!("pover.db: schema {version} → {VERSION}");
        }
        Ok(version == 0)
    }

    /// Moves the JSON files of older versions in, then renames them to `*.json.bak`.
    fn import_json(&mut self, dir: &Path) {
        let mut imported = Vec::new();
        let exists = |name: &str| dir.join(format!("{name}.json")).exists();
        if exists("config") {
            let mut cfg: Config = JsonStore::new(dir, "config").load();
            cfg.trade.upgrade();
            match self.save_config(&cfg) {
                Ok(()) => imported.push("config"),
                Err(err) => log::error!("could not import config.json: {err}"),
            }
        }
        if exists("state") {
            let state: SavedState = JsonStore::new(dir, "state").load();
            match self.save_state(&state) {
                Ok(()) => imported.push("state"),
                Err(err) => log::error!("could not import state.json: {err}"),
            }
        }
        if exists("maps") {
            let maps: MapHistory = JsonStore::new(dir, "maps").load();
            match self.save_maps(&maps) {
                Ok(()) => imported.push("maps"),
                Err(err) => log::error!("could not import maps.json: {err}"),
            }
        }
        for name in &imported {
            let from = dir.join(format!("{name}.json"));
            if let Err(err) = std::fs::rename(&from, dir.join(format!("{name}.json.bak"))) {
                log::warn!("could not rename {}: {err}", from.display());
            }
        }
        if !imported.is_empty() {
            log::info!(
                "moved {} into {FILE}",
                imported.iter().map(|n| format!("{n}.json")).collect::<Vec<_>>().join(", ")
            );
        }
    }

    // ---------------------------------------------------------------- settings

    /// The saved settings, or the defaults when nothing was saved yet.
    pub fn load_config(&self) -> Config {
        self.read_config()
            .unwrap_or_else(|err| {
                log::error!("could not read the settings: {err}; using the defaults");
                None
            })
            .unwrap_or_default()
    }

    fn read_config(&self) -> Result<Option<Config>> {
        let mut stmt = self.conn.prepare("SELECT section, value FROM settings")?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        if rows.is_empty() {
            return Ok(None);
        }
        let mut sections = Map::new();
        for (section, text) in rows {
            // A section this version cannot read (changed by hand, or by another version) falls back to its
            // defaults alone.
            match serde_json::from_str::<Value>(&text) {
                Ok(value) if serde_json::from_value::<Config>(json!({ &section: &value })).is_ok() => {
                    sections.insert(section, value);
                }
                _ => log::warn!("setting section {section} is not valid; using its defaults"),
            }
        }
        let mut cfg: Config = serde_json::from_value(Value::Object(sections))?;
        cfg.trade.upgrade();
        // The key as Windows names it ("CapsLock"; older versions wrote "Capslock").
        if cfg.hotkeys.omnikey.eq_ignore_ascii_case("capslock") {
            cfg.hotkeys.omnikey = "CapsLock".into();
        }
        cfg.regex.saved = self.read_searches()?;
        self.read_profiles(&mut cfg.map_info)?;
        Ok(Some(cfg))
    }

    pub fn save_config(&mut self, cfg: &Config) -> Result<()> {
        let mut value = serde_json::to_value(cfg)?;
        let Some(sections) = value.as_object_mut() else {
            return Err(DbError("settings are not an object".into()));
        };
        // Records with their own tables.
        if let Some(Value::Object(regex)) = sections.get_mut("regex") {
            regex.remove("saved");
        }
        if let Some(Value::Object(map)) = sections.get_mut("mapInfo") {
            for key in ["ranks", "hidden", "interest", "mins", "profile", "profiles", "farmProfile", "farmProfiles"] {
                map.remove(key);
            }
        }
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM settings", [])?;
        {
            let mut insert = tx.prepare("INSERT INTO settings (section, value) VALUES (?1, ?2)")?;
            for (section, value) in sections.iter() {
                insert.execute(params![section, value.to_string()])?;
            }
        }
        save_searches(&tx, &cfg.regex.saved)?;
        save_profiles(&tx, &cfg.map_info)?;
        tx.commit()?;
        Ok(())
    }

    fn read_searches(&self) -> Result<Vec<SavedSearch>> {
        let mut variants: BTreeMap<i64, Vec<String>> = BTreeMap::new();
        let mut stmt = self.conn.prepare("SELECT search, text FROM regex_variants ORDER BY search, position")?;
        for row in stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))? {
            let (search, text) = row?;
            variants.entry(search).or_default().push(text);
        }
        let mut stmt = self
            .conn
            .prepare("SELECT position, id, name, category, fav, builder FROM regex_searches ORDER BY position")?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, bool>(4)?,
                r.get::<_, Option<String>>(5)?,
            ))
        })?;
        let mut searches = Vec::new();
        for row in rows {
            let (position, id, name, category, fav, builder) = row?;
            let builder = builder.and_then(|text| {
                serde_json::from_str(&text)
                    .inspect_err(|err| log::warn!("saved search {name}: builder picks not readable ({err})"))
                    .ok()
            });
            let variants = variants.remove(&position).unwrap_or_default();
            searches.push(SavedSearch { id, name, category, variants, fav, builder });
        }
        Ok(searches)
    }

    fn read_profiles(&self, m: &mut MapInfoConfig) -> Result<()> {
        type Values = BTreeMap<(String, String), Vec<(String, String, i64)>>;
        let mut values: Values = BTreeMap::new();
        let mut stmt = self.conn.prepare("SELECT kind, profile, field, key, value FROM waystone_profile_values")?;
        for row in stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))? {
            let (kind, profile, field, key, value): (String, String, String, String, i64) = row?;
            values.entry((kind, profile)).or_default().push((field, key, value));
        }
        let mut stmt = self.conn.prepare("SELECT kind, name, active FROM waystone_profiles ORDER BY kind, name")?;
        let profiles = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, bool>(2)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let small = |v: i64| u8::try_from(v).unwrap_or(0);
        let mut risk_seen = false;
        let mut farm_seen = false;
        m.profiles.clear();
        m.farm_profiles.clear();
        for (kind, name, active) in profiles {
            let fields = values.remove(&(kind.clone(), name.clone())).unwrap_or_default();
            if kind == "risk" {
                let mut p = RiskProfile::default();
                for (field, key, value) in fields {
                    match field.as_str() {
                        "rank" => {
                            p.ranks.insert(key, small(value));
                        }
                        "hidden" => {
                            p.hidden.insert(key, value != 0);
                        }
                        _ => {}
                    }
                }
                if active && !risk_seen {
                    risk_seen = true;
                    m.profile = name;
                    m.ranks = p.ranks;
                    m.hidden = p.hidden;
                } else {
                    m.profiles.insert(name, p);
                }
            } else {
                let mut p = FarmProfile::default();
                for (field, key, value) in fields {
                    match field.as_str() {
                        "interest" => {
                            p.interest.insert(key, small(value));
                        }
                        "min" => {
                            p.mins.insert(key, u32::try_from(value).unwrap_or(0));
                        }
                        _ => {}
                    }
                }
                if active && !farm_seen {
                    farm_seen = true;
                    m.farm_profile = name;
                    m.interest = p.interest;
                    m.mins = p.mins;
                } else {
                    m.farm_profiles.insert(name, p);
                }
            }
        }
        // A stored profile can't share the active one's name.
        m.profiles.remove(&m.profile);
        m.farm_profiles.remove(&m.farm_profile);
        Ok(())
    }

    // ---------------------------------------------------------------- guide progress and campaign runs

    pub fn load_state(&self) -> SavedState {
        self.read_state().unwrap_or_else(|err| {
            log::error!("could not read the guide progress: {err}");
            SavedState::default()
        })
    }

    fn read_state(&self) -> Result<SavedState> {
        let mut progress: BTreeMap<String, Value> = BTreeMap::new();
        let mut stmt = self.conn.prepare("SELECT key, value FROM progress")?;
        for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
            let (key, text) = row?;
            progress.insert(key, serde_json::from_str(&text).unwrap_or(Value::Null));
        }
        let mut stmt = self.conn.prepare("SELECT character, key FROM guide_checks")?;
        let checks = Checks::from_pairs(
            stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?,
        );
        let mut splits: BTreeMap<i64, Vec<(i64, f64)>> = BTreeMap::new();
        let mut stmt = self.conn.prepare("SELECT run, act, secs FROM campaign_splits ORDER BY run, act")?;
        for row in stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, f64>(2)?)))? {
            let (run, act, secs) = row?;
            splits.entry(run).or_default().push((act, secs));
        }
        let mut timer = TimerState {
            current_act: progress.get("timerAct").and_then(Value::as_u64).map_or(1, |a| a as u32),
            manual_pause: progress.get("timerPaused").and_then(Value::as_bool).unwrap_or(false),
            ..TimerState::default()
        };
        let mut stmt = self.conn.prepare(
            "SELECT row, id, started_at, finished, character, last_act, current FROM campaign_runs ORDER BY position",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, bool>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, Option<i64>>(5)?,
                r.get::<_, bool>(6)?,
            ))
        })?;
        for row in rows {
            let (row, id, started_at, finished, character, last_act, current) = row?;
            let mut run = TimerRun {
                id,
                started_at: started_at.max(0) as u64,
                finished,
                character,
                last_act: last_act.map(|a| a.max(0) as u32),
                acts: Vec::new(),
            };
            for (act, secs) in splits.remove(&row).unwrap_or_default() {
                let i = (act.max(1) - 1) as usize;
                if run.acts.len() <= i {
                    run.acts.resize(i + 1, 0.0);
                }
                run.acts[i] = secs;
            }
            if current && timer.run.is_none() {
                timer.run = Some(run);
            } else {
                timer.history.push(run);
            }
        }
        Ok(SavedState {
            guide_step: progress.get("guideStep").and_then(Value::as_str).map(str::to_string),
            guide_finished: progress.get("guideFinished").and_then(Value::as_bool).unwrap_or(false),
            checks,
            timer,
            new_character: progress.get("newCharacter").and_then(|v| serde_json::from_value(v.clone()).ok()),
        })
    }

    pub fn save_state(&mut self, s: &SavedState) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM progress", [])?;
        {
            let mut put = tx.prepare("INSERT INTO progress (key, value) VALUES (?1, ?2)")?;
            put.execute(params!["guideStep", json!(s.guide_step).to_string()])?;
            put.execute(params!["guideFinished", json!(s.guide_finished).to_string()])?;
            put.execute(params!["timerAct", json!(s.timer.current_act).to_string()])?;
            put.execute(params!["timerPaused", json!(s.timer.manual_pause).to_string()])?;
            if let Some(left) = &s.new_character {
                put.execute(params!["newCharacter", json!(left).to_string()])?;
            }
        }
        tx.execute("DELETE FROM guide_checks", [])?;
        {
            let mut put = tx.prepare("INSERT OR IGNORE INTO guide_checks (character, key) VALUES (?1, ?2)")?;
            for (who, key) in s.checks.pairs() {
                put.execute(params![who, key])?;
            }
        }
        tx.execute("DELETE FROM campaign_runs", [])?;
        {
            let mut run = tx.prepare(
                "INSERT INTO campaign_runs (id, started_at, finished, character, last_act, current, position)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?;
            let mut split = tx.prepare("INSERT INTO campaign_splits (run, act, secs) VALUES (?1, ?2, ?3)")?;
            let runs = s.timer.run.iter().map(|r| (r, true)).chain(s.timer.history.iter().map(|r| (r, false)));
            for (position, (r, current)) in runs.enumerate() {
                run.execute(params![
                    r.id,
                    r.started_at as i64,
                    r.finished,
                    r.character,
                    r.last_act,
                    current,
                    position as i64
                ])?;
                let row = tx.last_insert_rowid();
                for (i, secs) in r.acts.iter().enumerate() {
                    split.execute(params![row, i as i64 + 1, secs])?;
                }
            }
        }
        tx.commit()?;
        Ok(())
    }

    // ---------------------------------------------------------------- map runs

    pub fn load_maps(&self) -> MapHistory {
        self.read_maps().unwrap_or_else(|err| {
            log::error!("could not read the map runs: {err}");
            MapHistory::default()
        })
    }

    fn read_maps(&self) -> Result<MapHistory> {
        let mut stmt = self.conn.prepare("SELECT map_id, seed, level, at, secs, deaths FROM map_runs ORDER BY id")?;
        let runs = stmt
            .query_map([], |r| {
                Ok(MapRun {
                    map_id: r.get(0)?,
                    seed: r.get(1)?,
                    level: r.get::<_, i64>(2)?.max(0) as u32,
                    at: r.get::<_, i64>(3)?.max(0) as u64,
                    secs: r.get::<_, i64>(4)?.max(0) as u64,
                    deaths: r.get::<_, i64>(5)?.max(0) as u32,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(MapHistory { runs })
    }

    pub fn save_maps(&mut self, history: &MapHistory) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM map_runs", [])?;
        {
            let mut put = tx.prepare(
                "INSERT INTO map_runs (id, map_id, seed, level, at, secs, deaths) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?;
            for (i, r) in history.runs.iter().enumerate() {
                put.execute(params![i as i64 + 1, r.map_id, r.seed, r.level, r.at as i64, r.secs as i64, r.deaths])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    // ---------------------------------------------------------------- price checks

    /// The latest price checks, newest first.
    pub fn load_price_checks(&self) -> Vec<PriceRecord> {
        self.read_price_checks().unwrap_or_else(|err| {
            log::error!("could not read the price checks: {err}");
            Vec::new()
        })
    }

    fn read_price_checks(&self) -> Result<Vec<PriceRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, at, name, base, rarity, item_class, item_level, league, value, low, high, div_rate, listed,
                    confidence, bulk, private, url, lines, searched, stack
             FROM price_checks ORDER BY at DESC, id DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map([price_log::KEEP as i64], |r| {
            Ok(PriceRecord {
                id: r.get(0)?,
                at: r.get::<_, i64>(1)?.max(0) as u64,
                name: r.get(2)?,
                base: r.get(3)?,
                rarity: r.get(4)?,
                item_class: r.get(5)?,
                item_level: r.get::<_, Option<i64>>(6)?.map(|l| l.max(0) as u32),
                league: r.get(7)?,
                value: r.get(8)?,
                low: r.get(9)?,
                high: r.get(10)?,
                div_rate: r.get(11)?,
                listed: r.get::<_, i64>(12)?.max(0) as u32,
                confidence: r.get::<_, Option<String>>(13)?.as_deref().and_then(price_log::confidence_of),
                bulk: r.get(14)?,
                private: r.get(15)?,
                url: r.get(16)?,
                lines: serde_json::from_str(&r.get::<_, String>(17)?).unwrap_or_default(),
                searched: serde_json::from_str(&r.get::<_, String>(18)?).unwrap_or_default(),
                stack: r.get::<_, Option<i64>>(19)?.map(|n| n.max(0) as u32),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Saves a check: a new row when `r.id` is 0 (returns its id), else over the row. Only the latest
    /// [`price_log::KEEP`] stay.
    pub fn save_price_check(&mut self, r: &PriceRecord) -> Result<i64> {
        let lines = serde_json::to_string(&r.lines)?;
        let searched = serde_json::to_string(&r.searched)?;
        let confidence = r.confidence.map(price_log::confidence_key);
        let values = params![
            r.at as i64,
            r.name,
            r.base,
            r.rarity,
            r.item_class,
            r.item_level,
            r.league,
            r.value,
            r.low,
            r.high,
            r.div_rate,
            r.listed,
            confidence,
            r.bulk,
            r.private,
            r.url,
            lines,
            searched,
            r.stack,
        ];
        const COLUMNS: &str = "at, name, base, rarity, item_class, item_level, league, value, low, high, div_rate,
                               listed, confidence, bulk, private, url, lines, searched, stack";
        let tx = self.conn.transaction()?;
        let id = if r.id > 0 {
            let sql = format!(
                "UPDATE price_checks SET ({COLUMNS}) = (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14,
                 ?15, ?16, ?17, ?18, ?19) WHERE id = ?20"
            );
            let mut with_id: Vec<&dyn rusqlite::ToSql> = values.to_vec();
            with_id.push(&r.id);
            tx.execute(&sql, with_id.as_slice())?;
            r.id
        } else {
            let sql = format!(
                "INSERT INTO price_checks ({COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13,
                 ?14, ?15, ?16, ?17, ?18, ?19)"
            );
            tx.execute(&sql, values)?;
            let id = tx.last_insert_rowid();
            tx.execute(
                "DELETE FROM price_checks WHERE id NOT IN (SELECT id FROM price_checks ORDER BY at DESC, id DESC
                 LIMIT ?1)",
                [price_log::KEEP as i64],
            )?;
            id
        };
        tx.commit()?;
        Ok(id)
    }

    pub fn delete_price_check(&mut self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM price_checks WHERE id = ?1", [id])?;
        Ok(())
    }

    pub fn clear_price_checks(&mut self) -> Result<()> {
        self.conn.execute("DELETE FROM price_checks", [])?;
        Ok(())
    }
}

fn save_searches(tx: &Transaction<'_>, saved: &[SavedSearch]) -> Result<()> {
    tx.execute("DELETE FROM regex_searches", [])?;
    let mut search = tx.prepare(
        "INSERT INTO regex_searches (position, id, name, category, fav, builder) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?;
    let mut variant = tx.prepare("INSERT INTO regex_variants (search, position, text) VALUES (?1, ?2, ?3)")?;
    for (i, s) in saved.iter().enumerate() {
        let builder = s.builder.as_ref().map(serde_json::to_string).transpose()?;
        search.execute(params![i as i64, s.id, s.name, s.category, s.fav, builder])?;
        for (j, text) in s.variants.iter().enumerate() {
            variant.execute(params![i as i64, j as i64, text])?;
        }
    }
    Ok(())
}

fn save_profiles(tx: &Transaction<'_>, m: &MapInfoConfig) -> Result<()> {
    tx.execute("DELETE FROM waystone_profiles", [])?;
    let mut profile = tx.prepare("INSERT INTO waystone_profiles (kind, name, active) VALUES (?1, ?2, ?3)")?;
    let mut value = tx.prepare(
        "INSERT INTO waystone_profile_values (kind, profile, field, key, value) VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    let mut put = |kind: &str, name: &str, active: bool, fields: Vec<(&str, &String, i64)>| -> Result<()> {
        profile.execute(params![kind, name, active])?;
        put_values(&mut value, kind, name, fields)
    };
    put("risk", &m.profile, true, risk(&m.ranks, &m.hidden))?;
    for (name, p) in m.profiles.iter().filter(|(n, _)| **n != m.profile) {
        put("risk", name, false, risk(&p.ranks, &p.hidden))?;
    }
    put("farm", &m.farm_profile, true, farm(&m.interest, &m.mins))?;
    for (name, p) in m.farm_profiles.iter().filter(|(n, _)| **n != m.farm_profile) {
        put("farm", name, false, farm(&p.interest, &p.mins))?;
    }
    Ok(())
}

fn risk<'a>(
    ranks: &'a BTreeMap<String, u8>,
    hidden: &'a BTreeMap<String, bool>,
) -> Vec<(&'static str, &'a String, i64)> {
    let ranks = ranks.iter().map(|(k, v)| ("rank", k, i64::from(*v)));
    ranks.chain(hidden.iter().map(|(k, v)| ("hidden", k, i64::from(*v)))).collect()
}

fn farm<'a>(
    interest: &'a BTreeMap<String, u8>,
    mins: &'a BTreeMap<String, u32>,
) -> Vec<(&'static str, &'a String, i64)> {
    let interest = interest.iter().map(|(k, v)| ("interest", k, i64::from(*v)));
    interest.chain(mins.iter().map(|(k, v)| ("min", k, i64::from(*v)))).collect()
}

fn put_values(stmt: &mut Statement<'_>, kind: &str, name: &str, fields: Vec<(&str, &String, i64)>) -> Result<()> {
    for (field, key, v) in fields {
        stmt.execute(params![kind, name, field, key, v])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::LeftCharacter;
    use crate::map_profiles::{self, Risk};

    fn sample_config() -> Config {
        let mut cfg = Config::default();
        cfg.log.character = "Hero".into();
        cfg.hud.opacity = 0.5;
        cfg.regex.saved.push(SavedSearch {
            id: "x1".into(),
            name: "Rings".into(),
            category: "Builder".into(),
            variants: vec!["\"one\"".into(), "\"two\"".into()],
            fav: true,
            builder: None,
        });
        cfg.regex.saved.remove(0);
        cfg.map_info.ranks.insert("map_mod_a".into(), 3);
        cfg.map_info.hidden.insert("map_mod_b".into(), true);
        assert!(map_profiles::create::<Risk>(&mut cfg.map_info, "Boss", RiskProfile::default()));
        cfg.map_info.ranks.insert("map_mod_c".into(), 2);
        cfg.map_info.interest.insert("map_mod_d".into(), 1);
        cfg.map_info.mins.insert("rarity".into(), 40);
        cfg
    }

    #[test]
    fn settings_round_trip() {
        let mut db = Db::memory();
        assert_eq!(db.load_config(), Config::default(), "nothing saved yet");
        let cfg = sample_config();
        db.save_config(&cfg).unwrap();
        assert_eq!(db.load_config(), cfg);
        // Saving again replaces, never duplicates.
        db.save_config(&cfg).unwrap();
        assert_eq!(db.load_config(), cfg);
        let n: i64 = db.conn.query_row("SELECT COUNT(*) FROM waystone_profiles", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 3, "Boss (active), Default and the farm profile");
        // Every saved search removed stays removed (the seeds don't come back).
        let mut empty = cfg.clone();
        empty.regex.saved.clear();
        db.save_config(&empty).unwrap();
        assert!(db.load_config().regex.saved.is_empty());
    }

    #[test]
    fn builder_picks_round_trip() {
        use crate::config::{BuilderMod, BuilderPicks};
        use crate::mod_regex::{ModKind, ModMode, ModSelection};
        let mut db = Db::memory();
        let mut tablet = ModSelection::new(ModKind::Tablet, "rings");
        tablet.toggle_base("Abyss Tablet");
        tablet.toggle_rarity("rare");
        tablet.mods.insert("#% increased Pack Size in Map".into(), 5);
        tablet.mode = ModMode::Affix;
        tablet.min_uses = 3;
        let mut base = ModSelection::new(ModKind::Base, "helmets");
        base.set_attr("int");
        base.min_item_level = 80;
        let mods = BuilderPicks {
            types: vec!["boots".into()],
            picks: [("boots".to_string(), vec![BuilderMod { text: "+# to maximum Life".into(), min: Some(80) }])]
                .into(),
            all: true,
            ..Default::default()
        };
        let mut cfg = Config::default();
        cfg.regex.saved = [mods, BuilderPicks { mod_regex: Some(tablet), ..Default::default() }]
            .into_iter()
            .chain([BuilderPicks { mod_regex: Some(base), ..Default::default() }])
            .map(|b| SavedSearch {
                name: "x".into(),
                variants: vec!["\"a\"".into()],
                builder: Some(b),
                ..Default::default()
            })
            .collect();
        db.save_config(&cfg).unwrap();
        assert_eq!(db.load_config().regex.saved, cfg.regex.saved);
        // A row saved before the other builders existed still loads as item modifier picks.
        let old = r#"{"types":["rings"],"picks":{"rings":[{"text":"+# to maximum Life","min":40}]},"all":false,
            "joined":false,"itemLevel":75,"maxRequiredLevel":null}"#;
        db.conn.execute("UPDATE regex_searches SET builder = ?1 WHERE position = 0", [old]).unwrap();
        let back = db.load_config().regex.saved[0].builder.clone().unwrap();
        assert_eq!((back.types, back.item_level, back.mod_regex), (vec!["rings".to_string()], Some(75), None));
        assert_eq!(back.picks["rings"][0].min, Some(40));
    }

    #[test]
    fn a_bad_section_keeps_its_defaults_only() {
        let mut db = Db::memory();
        let cfg = sample_config();
        db.save_config(&cfg).unwrap();
        db.conn.execute("UPDATE settings SET value = '{\"opacity\": \"lots\"}' WHERE section = 'hud'", []).unwrap();
        let back = db.load_config();
        assert_eq!(back.hud, Config::default().hud);
        assert_eq!(back.log.character, "Hero");
    }

    #[test]
    fn progress_round_trip() {
        let mut db = Db::memory();
        assert_eq!(db.load_state(), SavedState::default());
        let mut checks = Checks::default();
        checks.set("Hero", "opt:a3-12:0", true);
        checks.set("Other", "bonus:g1_2:resist", true);
        let run = |id: &str, acts: Vec<f64>, finished: bool| TimerRun {
            id: id.into(),
            started_at: 1_700_000_000_000,
            acts,
            finished,
            character: Some("Hero".into()),
            last_act: finished.then_some(4),
        };
        let state = SavedState {
            guide_step: Some("a3-12".into()),
            guide_finished: false,
            checks,
            timer: TimerState {
                run: Some(run("now", vec![600.5, 30.0, 0.0, 0.0], false)),
                current_act: 2,
                manual_pause: true,
                history: vec![run("best", vec![1.0, 2.0, 3.0, 4.0], true), run("old", vec![5.0, 6.0, 7.0, 8.0], true)],
            },
            new_character: Some(LeftCharacter { name: "Hero".into(), level: 31 }),
        };
        db.save_state(&state).unwrap();
        assert_eq!(db.load_state(), state);
        db.save_state(&state).unwrap();
        assert_eq!(db.load_state(), state);
        // No longer waiting: nothing left of it.
        let state = SavedState { new_character: None, ..state };
        db.save_state(&state).unwrap();
        assert_eq!(db.load_state(), state);
    }

    #[test]
    fn map_runs_round_trip() {
        let mut db = Db::memory();
        let runs = (0..5)
            .map(|i| MapRun {
                map_id: format!("map{i}"),
                seed: (i % 2 == 0).then(|| format!("seed{i}")),
                level: 70 + i,
                at: 1_700_000_000_000 + u64::from(i),
                secs: 100,
                deaths: i,
            })
            .collect();
        let history = MapHistory { runs };
        db.save_maps(&history).unwrap();
        assert_eq!(db.load_maps(), history);
    }

    fn record(name: &str, at: u64) -> PriceRecord {
        PriceRecord {
            at,
            name: name.into(),
            base: "Gold Ring".into(),
            rarity: "Rare".into(),
            item_class: "Rings".into(),
            item_level: Some(81),
            league: "Standard".into(),
            value: Some(30.0),
            low: Some(20.0),
            high: Some(45.0),
            div_rate: Some(260.0),
            listed: 14,
            confidence: Some(crate::trade::Confidence::Medium),
            url: "https://www.pathofexile.com/trade2/search/poe2/Standard/abc".into(),
            lines: vec!["+45 to maximum Life".into(), "Item Level: 81".into()],
            searched: vec!["Any base of Rings".into(), "Instant buyout".into()],
            stack: Some(3),
            ..Default::default()
        }
    }

    #[test]
    fn price_checks_round_trip() {
        let mut db = Db::memory();
        assert!(db.load_price_checks().is_empty());
        let mut a = record("Doom Loop", 1_000);
        a.id = db.save_price_check(&a).unwrap();
        let mut b = record("Storm Coil", 2_000);
        b.bulk = true;
        b.confidence = None;
        b.item_level = None;
        b.id = db.save_price_check(&b).unwrap();
        assert_eq!(db.load_price_checks(), vec![b.clone(), a.clone()], "newest first");
        // Searching again updates the same row.
        a.value = Some(52.0);
        a.listed = 3;
        assert_eq!(db.save_price_check(&a).unwrap(), a.id);
        assert_eq!(db.load_price_checks(), vec![b.clone(), a.clone()]);
        db.delete_price_check(b.id).unwrap();
        assert_eq!(db.load_price_checks(), vec![a]);
        db.clear_price_checks().unwrap();
        assert!(db.load_price_checks().is_empty());
    }

    #[test]
    fn only_the_latest_price_checks_stay() {
        let mut db = Db::memory();
        for i in 0..price_log::KEEP as u64 + 5 {
            db.save_price_check(&record("Ring", i)).unwrap();
        }
        let kept = db.load_price_checks();
        assert_eq!(kept.len(), price_log::KEEP);
        assert_eq!(kept.last().unwrap().at, 5, "the oldest five went");
    }

    #[test]
    fn a_check_saved_by_version_2_reads_without_settings() {
        let dir = std::env::temp_dir().join(format!("pover-db-v2-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        {
            let conn = Connection::open(dir.join(FILE)).unwrap();
            conn.execute_batch(SCHEMA_1).unwrap();
            conn.execute_batch(SCHEMA_2).unwrap();
            conn.pragma_update(None, "user_version", 2).unwrap();
            conn.execute(
                "INSERT INTO price_checks (at, name, base, rarity, item_class, league, listed, bulk, private, url, lines)
                 VALUES (1, 'Doom Loop', 'Gold Ring', 'Rare', 'Rings', 'Standard', 3, 0, 0, '', '[]')",
                [],
            )
            .unwrap();
        }
        let db = Db::open(&dir);
        let checks = db.load_price_checks();
        assert_eq!(checks.len(), 1);
        assert!(checks[0].searched.is_empty(), "no settings kept then");
        assert_eq!(checks[0].stack, None);
        drop(db);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_version_1_file_gets_the_new_tables() {
        let dir = std::env::temp_dir().join(format!("pover-db-v1-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        {
            let conn = Connection::open(dir.join(FILE)).unwrap();
            conn.execute_batch(SCHEMA_1).unwrap();
            conn.pragma_update(None, "user_version", 1).unwrap();
            conn.execute("INSERT INTO settings (section, value) VALUES ('hud', '{\"opacity\": 0.5}')", []).unwrap();
        }
        let mut db = Db::open(&dir);
        assert_eq!(db.load_config().hud.opacity, 0.5, "kept what version 1 saved");
        let version: i32 = db.conn.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
        assert_eq!(version, VERSION);
        db.save_price_check(&record("Doom Loop", 1)).unwrap();
        assert_eq!(db.load_price_checks().len(), 1);
        drop(db);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn imports_the_json_files_once() {
        let dir = std::env::temp_dir().join(format!("pover-db-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = sample_config();
        JsonStore::new(&dir, "config").save(&cfg).unwrap();
        let maps = MapHistory {
            runs: vec![MapRun { map_id: "augury".into(), seed: None, level: 79, at: 5, secs: 60, deaths: 1 }],
        };
        JsonStore::new(&dir, "maps").save(&maps).unwrap();
        let db = Db::open(&dir);
        assert_eq!(db.load_config(), cfg);
        assert_eq!(db.load_maps(), maps);
        assert_eq!(db.load_state(), SavedState::default());
        assert!(!dir.join("config.json").exists());
        assert!(dir.join("config.json.bak").exists());
        assert!(dir.join("maps.json.bak").exists());
        drop(db);
        // A JSON file that shows up later is not imported over the database.
        JsonStore::new(&dir, "config").save(&Config::default()).unwrap();
        let db = Db::open(&dir);
        assert_eq!(db.load_config(), cfg);
        drop(db);
        // A file that is not a database is kept aside.
        std::fs::write(dir.join(FILE), "not a database at all, just text that is long enough").unwrap();
        let db = Db::open(&dir);
        assert!(dir.join("pover.broken.db").exists());
        assert_eq!(db.load_config(), Config::default());
        drop(db);
        std::fs::remove_dir_all(&dir).ok();
    }
}
