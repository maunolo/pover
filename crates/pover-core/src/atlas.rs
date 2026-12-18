//! Endgame maps: the catalog (maps and their bosses) and a run log built from `Client.txt`.
//!
//! A run starts when the character enters a catalog map. Every other area (hideout, town, another map) closes the
//! trip; going back through the portal into the same map instance (same seed) continues the run. Time is wall clock
//! between area changes, and deaths count while inside the map.

use serde::{Deserialize, Serialize};

use crate::data::GameData;

/// Runs kept in the log.
pub const MAX_RUNS: usize = 2000;
/// A trip longer than this (the game closed inside a map, the PC asleep) is dropped, not counted.
pub const MAX_TRIP_SECS: u64 = 3600;
/// Area level filter options of the stats (0 = all).
pub const LEVEL_FILTERS: [u32; 5] = [0, 65, 70, 75, 80];

#[derive(Debug, Clone, Deserialize)]
pub struct AtlasMap {
    pub id: String,
    pub name: String,
    /// Boss names as in the data, lowercase ("beira + ignagduk"); see [`boss_label`].
    pub boss: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MapRun {
    /// Catalog id ("augury").
    pub map_id: String,
    /// Map instance: portals back into the same seed continue the run.
    pub seed: Option<String>,
    /// Area level of the first entry.
    pub level: u32,
    /// Epoch milliseconds of the first entry.
    pub at: u64,
    /// Seconds spent inside, all trips added up.
    pub secs: u64,
    pub deaths: u32,
}

/// The saved run log (`maps.json`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MapHistory {
    /// Oldest first.
    pub runs: Vec<MapRun>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Trip {
    run: usize,
    since: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct MapStats {
    pub runs: usize,
    pub avg_secs: u64,
    pub best_secs: u64,
    /// Runs with at least one death.
    pub death_runs: usize,
    pub deaths: u32,
}

impl MapStats {
    /// Share of runs with a death, in percent.
    pub fn death_rate(&self) -> u32 {
        if self.runs == 0 { 0 } else { (self.death_runs as f64 / self.runs as f64 * 100.0).round() as u32 }
    }
}

pub struct MapTracker {
    pub history: MapHistory,
    open: Option<Trip>,
    /// Catalog id of the map the character is in.
    pub current: Option<String>,
}

/// Catalog id of an area: "MapAugury" → "augury", "MapAugury_NoBoss" → "augury". Hideout maps are not maps.
pub fn map_id_of(area_id: &str) -> Option<String> {
    let id = area_id.to_lowercase();
    if !id.starts_with("map") || id.starts_with("maphideout") {
        return None;
    }
    let id = &id[3..];
    Some(id.strip_suffix("_noboss").unwrap_or(id).to_string())
}

/// "lord of the pit + bone colossus" → "Lord of the Pit + Bone Colossus"; trailing digits ("blackjaw2") go.
pub fn boss_label(raw: &str) -> String {
    raw.trim_end_matches(|c: char| c.is_ascii_digit())
        .split(' ')
        .filter(|w| !w.is_empty())
        .map(|w| match w {
            "+" | "of" | "the" => w.to_string(),
            _ => {
                let mut c = w.chars();
                c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// `75` → "1:15"; minutes are not capped ("75:03").
pub fn format_mss(secs: u64) -> String {
    format!("{}:{:02}", secs / 60, secs % 60)
}

impl MapTracker {
    pub fn new(history: MapHistory) -> Self {
        let mut history = history;
        let extra = history.runs.len().saturating_sub(MAX_RUNS);
        history.runs.drain(..extra);
        Self { history, open: None, current: None }
    }

    /// Adds the time of the trip in progress to its run. Returns whether the log changed.
    fn close_open(&mut self, now: u64) -> bool {
        let Some(trip) = self.open.take() else { return false };
        let secs = (now.saturating_sub(trip.since) as f64 / 1000.0).round() as u64;
        if secs > MAX_TRIP_SECS || secs == 0 {
            return false;
        }
        match self.history.runs.get_mut(trip.run) {
            Some(run) => {
                run.secs += secs;
                true
            }
            None => false,
        }
    }

    /// An area entered live. Returns whether the log changed.
    pub fn on_area(&mut self, data: &GameData, area_id: &str, seed: Option<&str>, level: u32, now: u64) -> bool {
        let mut changed = self.close_open(now);
        let map = map_id_of(area_id).filter(|id| data.atlas_map(id).is_some());
        self.current.clone_from(&map);
        let Some(map_id) = map else { return changed };
        // Back into the same instance as the last run: the run goes on.
        let last = self.history.runs.len().checked_sub(1);
        if let Some(i) = last
            && let Some(run) = self.history.runs.get(i)
            && run.map_id == map_id
            && seed.is_some()
            && run.seed.as_deref() == seed
        {
            self.open = Some(Trip { run: i, since: now });
            return changed;
        }
        self.history.runs.push(MapRun { map_id, seed: seed.map(str::to_string), level, at: now, secs: 0, deaths: 0 });
        if self.history.runs.len() > MAX_RUNS {
            self.history.runs.remove(0);
        }
        self.open = Some(Trip { run: self.history.runs.len() - 1, since: now });
        changed = true;
        changed
    }

    /// Back at character selection: the trip ends.
    pub fn on_login(&mut self, now: u64) -> bool {
        self.current = None;
        self.close_open(now)
    }

    /// The character died. Only deaths inside a tracked map count.
    pub fn on_death(&mut self) -> bool {
        let Some(trip) = self.open else { return false };
        match self.history.runs.get_mut(trip.run) {
            Some(run) => {
                run.deaths += 1;
                true
            }
            None => false,
        }
    }

    /// Finished runs of a map (time above zero) at or above an area level.
    pub fn stats(&self, map_id: &str, min_level: u32) -> MapStats {
        self.stats_where(|r| r.map_id == map_id, min_level)
    }

    /// Every map's runs together.
    pub fn stats_all(&self, min_level: u32) -> MapStats {
        self.stats_where(|_| true, min_level)
    }

    /// Each map with runs, with its numbers.
    pub fn stats_by_map(&self, min_level: u32) -> Vec<(String, MapStats)> {
        let mut ids: Vec<&str> = self.history.runs.iter().map(|r| r.map_id.as_str()).collect();
        ids.sort_unstable();
        ids.dedup();
        ids.into_iter()
            .map(|id| (id.to_string(), self.stats(id, min_level)))
            .filter(|(_, s)| s.runs > 0)
            .collect()
    }

    fn stats_where(&self, keep: impl Fn(&MapRun) -> bool, min_level: u32) -> MapStats {
        let runs: Vec<&MapRun> =
            self.history.runs.iter().filter(|r| keep(r) && r.level >= min_level && r.secs > 0).collect();
        if runs.is_empty() {
            return MapStats::default();
        }
        let total: u64 = runs.iter().map(|r| r.secs).sum();
        MapStats {
            runs: runs.len(),
            avg_secs: (total as f64 / runs.len() as f64).round() as u64,
            best_secs: runs.iter().map(|r| r.secs).min().unwrap_or(0),
            death_runs: runs.iter().filter(|r| r.deaths > 0).count(),
            deaths: runs.iter().map(|r| r.deaths).sum(),
        }
    }

    /// Latest runs of a map with time above zero, newest first.
    pub fn recent(&self, map_id: &str, n: usize) -> Vec<&MapRun> {
        self.history.runs.iter().rev().filter(|r| r.map_id == map_id && r.secs > 0).take(n).collect()
    }

    pub fn clear(&mut self) {
        self.history.runs.clear();
        self.open = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_ids_from_areas() {
        assert_eq!(map_id_of("mapaugury").as_deref(), Some("augury"));
        assert_eq!(map_id_of("MapAugury_NoBoss").as_deref(), Some("augury"));
        assert_eq!(map_id_of("maphideoutfelled"), None);
        assert_eq!(map_id_of("g1_1"), None);
        assert_eq!(boss_label("lord of the pit + bone colossus"), "Lord of the Pit + Bone Colossus");
        assert_eq!(boss_label("blackjaw2"), "Blackjaw");
        assert_eq!(format_mss(75), "1:15");
        assert_eq!(format_mss(4503), "75:03");
    }

    #[test]
    fn runs_follow_portals_and_deaths() {
        let d = GameData::load();
        let mut t = MapTracker::new(MapHistory::default());
        assert!(t.on_area(&d, "mapaugury", Some("11"), 75, 0));
        assert_eq!(t.current.as_deref(), Some("augury"));
        assert!(t.on_death());
        // Hideout and back through the portal: same run.
        t.on_area(&d, "hideoutfelled", Some("1"), 1, 60_000);
        assert_eq!(t.current, None);
        assert!(!t.on_death(), "deaths outside maps do not count");
        t.on_area(&d, "mapaugury", Some("11"), 75, 90_000);
        t.on_area(&d, "hideoutfelled", Some("1"), 1, 120_000);
        assert_eq!(t.history.runs.len(), 1);
        let run = &t.history.runs[0];
        assert_eq!((run.secs, run.deaths), (90, 1));
        // A new instance is a new run; a trip over an hour is dropped.
        t.on_area(&d, "mapaugury", Some("12"), 80, 200_000);
        t.on_login(200_000 + 4_000_000);
        assert_eq!(t.history.runs.len(), 2);
        assert_eq!(t.history.runs[1].secs, 0);
        let s = t.stats("augury", 0);
        assert_eq!((s.runs, s.avg_secs, s.best_secs, s.death_rate()), (1, 90, 90, 100));
        assert_eq!(t.stats("augury", 80).runs, 0);
        assert_eq!(t.recent("augury", 8).len(), 1);
        // Areas outside the catalog are not tracked.
        assert!(!t.on_area(&d, "mapuberboss_monolith", Some("5"), 82, 300_000));
        assert_eq!(t.history.runs.len(), 2);
    }
}
