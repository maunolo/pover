//! Campaign timer: total and per-act time, paused on focus loss, AFK, hideout, login screen or by hand.

use serde::{Deserialize, Serialize};

use crate::config::{TimerConfig, new_id};
use crate::data::{CAMPAIGN_ACTS, ENDGAME_ACT, GameData};
use crate::tr;

/// The first area of the campaign: the timer auto-starts here.
pub const FIRST_AREA: &str = "g1_1";
const HISTORY_LIMIT: usize = 50;
/// A new character within this time (and under 20 minutes of play) takes over the run instead of restarting it.
const YOUNG_RUN_MS: u64 = 20 * 60_000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TimerRun {
    pub id: String,
    /// Epoch milliseconds.
    pub started_at: u64,
    /// Seconds per act (index 0 = act 1).
    pub acts: Vec<f64>,
    pub finished: bool,
    /// Character that owns the run (another new character restarts it).
    pub character: Option<String>,
    /// Last act of the campaign when the run finished (records only compare runs with the same last act).
    pub last_act: Option<u32>,
}

impl Default for TimerRun {
    fn default() -> Self {
        Self {
            id: new_id(),
            started_at: 0,
            acts: vec![0.0; CAMPAIGN_ACTS as usize],
            finished: false,
            character: None,
            last_act: None,
        }
    }
}

impl TimerRun {
    pub fn total(&self) -> f64 {
        self.acts.iter().sum()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TimerState {
    pub run: Option<TimerRun>,
    pub current_act: u32,
    pub manual_pause: bool,
    /// Finished (or replaced) runs, newest first.
    pub history: Vec<TimerRun>,
}

impl Default for TimerState {
    fn default() -> Self {
        Self { run: None, current_act: 1, manual_pause: false, history: Vec::new() }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PauseReason {
    Manual,
    Login,
    Hideout,
    Focus,
    Afk,
}

impl PauseReason {
    pub fn label(self) -> &'static str {
        match self {
            PauseReason::Manual => tr!("manual pause"),
            PauseReason::Login => tr!("at login screen"),
            PauseReason::Hideout => tr!("in hideout"),
            PauseReason::Focus => tr!("game not focused"),
            PauseReason::Afk => tr!("idle (AFK)"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimerStatus {
    Idle,
    Running,
    Paused,
    Finished,
}

/// What the timer needs to know about the game right now.
#[derive(Debug, Clone, Copy, Default)]
pub struct TimerEnv<'a> {
    pub on_login_screen: bool,
    pub area_id: Option<&'a str>,
    /// Focus detection works on this system.
    pub focus_detection: bool,
    pub game_focused: bool,
    pub idle_secs: u32,
}

pub struct CampaignTimer {
    pub state: TimerState,
    last_tick: Option<u64>,
    /// When the character last entered the first area (so a new character's first minutes count).
    first_area_at: Option<u64>,
}

impl CampaignTimer {
    pub fn new(state: TimerState) -> Self {
        let mut state = state;
        state.current_act = state.current_act.clamp(1, CAMPAIGN_ACTS);
        Self { state, last_tick: None, first_area_at: None }
    }

    pub fn pause_reason(&self, cfg: &TimerConfig, env: &TimerEnv) -> Option<PauseReason> {
        if self.state.manual_pause {
            Some(PauseReason::Manual)
        } else if env.on_login_screen {
            Some(PauseReason::Login)
        } else if cfg.pause_in_hideout && env.area_id.is_some_and(GameData::is_hideout) {
            Some(PauseReason::Hideout)
        } else if cfg.pause_on_focus_loss && env.focus_detection && !env.game_focused {
            Some(PauseReason::Focus)
        } else if cfg.pause_afk && env.idle_secs >= cfg.afk_seconds {
            Some(PauseReason::Afk)
        } else {
            None
        }
    }

    pub fn status(&self, cfg: &TimerConfig, env: &TimerEnv) -> TimerStatus {
        match &self.state.run {
            None => TimerStatus::Idle,
            Some(r) if r.finished => TimerStatus::Finished,
            Some(_) if self.pause_reason(cfg, env).is_some() => TimerStatus::Paused,
            Some(_) => TimerStatus::Running,
        }
    }

    pub fn total_seconds(&self) -> f64 {
        self.state.run.as_ref().map_or(0.0, TimerRun::total)
    }

    pub fn act_seconds(&self, last_act: u32) -> f64 {
        let Some(r) = &self.state.run else { return 0.0 };
        let act = if r.finished { r.last_act.unwrap_or(last_act) } else { self.state.current_act };
        r.acts.get(act.saturating_sub(1) as usize).copied().unwrap_or(0.0)
    }

    /// Adds the time since the last tick. Returns true when the run changed.
    pub fn tick(&mut self, cfg: &TimerConfig, env: &TimerEnv, now: u64) -> bool {
        // Caps the step so time the PC was asleep or frozen is not added.
        let delta = self.last_tick.map_or(0.0, |t| (now.saturating_sub(t) as f64 / 1000.0).min(2.0));
        self.last_tick = Some(now);
        if !cfg.enabled || self.pause_reason(cfg, env).is_some() {
            return false;
        }
        let act = self.state.current_act;
        let Some(r) = self.state.run.as_mut().filter(|r| !r.finished) else {
            return false;
        };
        if let Some(slot) = r.acts.get_mut(act.saturating_sub(1) as usize) {
            *slot += delta;
        }
        delta > 0.0
    }

    /// Starts a new run (or resumes one paused by hand).
    pub fn start(&mut self, data: &GameData, area_id: Option<&str>, character: &str, now: u64) {
        if let Some(r) = &self.state.run
            && !r.finished
        {
            self.state.manual_pause = false;
            return;
        }
        let act = area_id.and_then(|a| data.act_of(a)).unwrap_or(1).clamp(1, data.last_act());
        self.state.run = Some(TimerRun {
            started_at: now,
            character: (!character.is_empty()).then(|| character.to_string()),
            ..Default::default()
        });
        self.state.current_act = act;
        self.state.manual_pause = false;
    }

    pub fn toggle_pause(&mut self, data: &GameData, area_id: Option<&str>, character: &str, now: u64) {
        if self.state.run.is_none() {
            self.start(data, area_id, character, now);
        } else {
            self.state.manual_pause = !self.state.manual_pause;
        }
    }

    pub fn reset(&mut self) {
        self.state.run = None;
        self.state.current_act = 1;
        self.state.manual_pause = false;
    }

    fn push_history(&mut self, run: TimerRun) {
        self.state.history.retain(|r| r.id != run.id);
        self.state.history.insert(0, run);
        self.state.history.truncate(HISTORY_LIMIT);
    }

    /// A level-up from the log. A new character (level ≤ 2, another name) restarts the run.
    pub fn on_level(&mut self, data: &GameData, area_id: Option<&str>, character: &str, level: u32, now: u64) {
        if character.is_empty() {
            return;
        }
        let area_act = area_id.and_then(|a| data.act_of(a));
        let total = self.total_seconds();
        let current_act = self.state.current_act;
        let Some(r) = self.state.run.as_mut().filter(|r| !r.finished) else {
            return;
        };
        match &r.character {
            Some(owner) if owner == character => {
                // The owner levelling in a later act confirms a jump the area alone would not accept.
                let act = area_act.unwrap_or(0);
                if act <= data.last_act() && act > current_act {
                    self.state.current_act = act;
                }
                return;
            }
            None if level > 2 => {
                r.character = Some(character.to_string());
                return;
            }
            Some(_) if level > 2 => return,
            _ => {}
        }
        // Only at the start of the campaign: a party member at level 2 elsewhere is not a new character.
        if area_act.unwrap_or(1) > 1 {
            return;
        }
        let young = now.saturating_sub(r.started_at) < YOUNG_RUN_MS && total < 1200.0;
        if young {
            r.character = Some(character.to_string());
            return;
        }
        let old = r.clone();
        if total > 0.0 {
            self.push_history(old);
        }
        let mut acts = vec![0.0; CAMPAIGN_ACTS as usize];
        acts[0] = self.first_area_at.map_or(0.0, |t| (now.saturating_sub(t) as f64 / 1000.0).min(600.0));
        self.state.run =
            Some(TimerRun { started_at: now, acts, character: Some(character.to_string()), ..Default::default() });
        self.state.current_act = 1;
        self.state.manual_pause = false;
    }

    /// An area entered live (not from history).
    pub fn on_area(&mut self, data: &GameData, cfg: &TimerConfig, area_id: &str, character: &str, now: u64) {
        if area_id == FIRST_AREA {
            self.first_area_at = Some(now);
        }
        let no_live_run = self.state.run.as_ref().is_none_or(|r| r.finished);
        if cfg.enabled && cfg.auto_start && area_id == FIRST_AREA && no_live_run {
            self.start(data, Some(area_id), character, now);
            return;
        }
        if no_live_run {
            return;
        }
        let Some(act) = data.act_of(area_id) else {
            return;
        };
        let last = data.last_act();
        if act >= ENDGAME_ACT || act > last {
            // Past the last act: the campaign is over, but only for a run that reached the last act.
            if self.state.current_act >= last {
                self.finish(last);
            }
            return;
        }
        // One act at a time: a bigger jump is most likely another character.
        if act == self.state.current_act + 1 {
            self.state.current_act = act;
        }
    }

    fn finish(&mut self, last_act: u32) {
        let current = self.state.current_act;
        let Some(r) = self.state.run.as_mut() else {
            return;
        };
        r.finished = true;
        r.last_act = Some(r.last_act.unwrap_or(last_act).max(current));
        let done = r.clone();
        self.push_history(done);
    }

    /// Best finished run for each act (fastest act split), comparing runs with the same last act.
    pub fn best_splits(&self, last_act: u32) -> Vec<Option<f64>> {
        (0..CAMPAIGN_ACTS as usize)
            .map(|i| {
                self.state
                    .history
                    .iter()
                    .filter(|r| r.finished && r.last_act.unwrap_or(last_act) == last_act)
                    .filter_map(|r| r.acts.get(i).copied().filter(|s| *s > 0.0))
                    .min_by(f64::total_cmp)
            })
            .collect()
    }
}

impl CampaignTimer {
    /// The fastest finished run with the same last act (the record the current run is compared with).
    pub fn best_run(&self, last_act: u32) -> Option<&TimerRun> {
        self.state
            .history
            .iter()
            .filter(|r| r.finished && r.last_act.unwrap_or(last_act) == last_act && r.total() > 0.0)
            .fold(None, |best: Option<&TimerRun>, r| match best {
                Some(b) if b.total() <= r.total() => Some(b),
                _ => Some(r),
            })
    }

    pub fn delete_run(&mut self, id: &str) -> bool {
        let before = self.state.history.len();
        self.state.history.retain(|r| r.id != id);
        self.state.history.len() != before
    }

    /// The current run (when not already in the history) followed by the history, newest first.
    pub fn all_runs(&self) -> Vec<&TimerRun> {
        let mut out = Vec::new();
        if let Some(r) = &self.state.run
            && !self.state.history.iter().any(|h| h.id == r.id)
        {
            out.push(r);
        }
        out.extend(self.state.history.iter());
        out
    }

    /// Every run as a spreadsheet (`;` separated, every cell quoted, UTF-8 with BOM so Excel reads it).
    pub fn csv(&self, date: impl Fn(u64) -> String) -> String {
        let cell = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
        let mut lines = Vec::new();
        let mut head = vec![cell("Date"), cell("Character")];
        head.extend((1..=CAMPAIGN_ACTS).map(|a| cell(&format!("Act {a}"))));
        head.extend([cell("Total"), cell("Finished")]);
        lines.push(head.join(";"));
        for r in self.all_runs() {
            let mut row = vec![cell(&date(r.started_at)), cell(r.character.as_deref().unwrap_or(""))];
            row.extend((0..CAMPAIGN_ACTS as usize).map(|i| {
                let s = r.acts.get(i).copied().unwrap_or(0.0);
                cell(&if s > 0.0 { format_seconds(s) } else { String::new() })
            }));
            row.extend([cell(&format_seconds(r.total())), cell(if r.finished { "yes" } else { "no" })]);
            lines.push(row.join(";"));
        }
        format!("\u{feff}{}", lines.join("\r\n"))
    }
}

/// `-75` → "−01:15", `75` → "+01:15" (a difference to the record).
pub fn format_signed(diff: f64) -> String {
    format!("{}{}", if diff < 0.0 { "−" } else { "+" }, format_seconds(diff.abs()))
}

/// `75` → "01:15"; `3725` → "1:02:05".
pub fn format_seconds(total: f64) -> String {
    let s = total.max(0.0).floor() as u64;
    let (h, m, sec) = (s / 3600, (s % 3600) / 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{sec:02}") } else { format!("{m:02}:{sec:02}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env<'a>(area: &'a str) -> TimerEnv<'a> {
        TimerEnv {
            on_login_screen: false,
            area_id: Some(area),
            focus_detection: true,
            game_focused: true,
            idle_secs: 0,
        }
    }

    #[test]
    fn auto_starts_and_counts_per_act() {
        let d = GameData::load();
        let cfg = TimerConfig::default();
        let mut t = CampaignTimer::new(TimerState::default());
        t.on_area(&d, &cfg, FIRST_AREA, "Hero", 0);
        assert!(t.state.run.is_some());
        t.tick(&cfg, &env("g1_1"), 0);
        t.tick(&cfg, &env("g1_1"), 1000);
        t.tick(&cfg, &env("g1_1"), 2000);
        assert_eq!(t.total_seconds(), 2.0);
        // Time asleep is not counted.
        t.tick(&cfg, &env("g1_1"), 60_000);
        assert_eq!(t.total_seconds(), 4.0);
        t.tick(&cfg, &env("g1_1"), 61_000);
        t.on_area(&d, &cfg, "g2_1", "Hero", 61_000);
        assert_eq!(t.state.current_act, 2);
        t.tick(&cfg, &env("g2_1"), 62_000);
        assert_eq!(t.act_seconds(d.last_act()), 1.0);
    }

    #[test]
    fn pauses_for_focus_hideout_and_afk() {
        let d = GameData::load();
        let cfg = TimerConfig::default();
        let mut t = CampaignTimer::new(TimerState::default());
        t.start(&d, Some("g1_1"), "Hero", 0);
        let mut e = env("g1_1");
        e.game_focused = false;
        assert_eq!(t.pause_reason(&cfg, &e), Some(PauseReason::Focus));
        assert_eq!(t.pause_reason(&cfg, &env("hideoutfelled")), Some(PauseReason::Hideout));
        let mut e = env("g1_1");
        e.idle_secs = 30;
        assert_eq!(t.pause_reason(&cfg, &e), Some(PauseReason::Afk));
        t.toggle_pause(&d, None, "Hero", 0);
        assert_eq!(t.status(&cfg, &env("g1_1")), TimerStatus::Paused);
    }

    #[test]
    fn finishes_past_the_last_act() {
        let d = GameData::load();
        let cfg = TimerConfig::default();
        let mut t = CampaignTimer::new(TimerState::default());
        t.start(&d, Some("g1_1"), "Hero", 0);
        t.state.current_act = d.last_act();
        t.on_area(&d, &cfg, "g8_town", "Hero", 1000);
        assert_eq!(t.status(&cfg, &env("g8_town")), TimerStatus::Finished);
        assert_eq!(t.state.history.len(), 1);
    }

    #[test]
    fn times_acts_5_and_6_since_1_0() {
        let d = GameData::load();
        let cfg = TimerConfig::default();
        let mut t = CampaignTimer::new(TimerState::default());
        t.start(&d, Some("g4_town"), "Hero", 0);
        t.state.current_act = 4;
        // Act 5 no longer ends the run, even before the guide has its steps.
        t.on_area(&d, &cfg, "g5_1", "Hero", 1000);
        assert_eq!((t.state.current_act, t.status(&cfg, &env("g5_1"))), (5, TimerStatus::Running));
        t.on_area(&d, &cfg, "g6_1", "Hero", 2000);
        assert_eq!(t.state.current_act, 6);
        assert!(t.state.history.is_empty());
        t.on_area(&d, &cfg, "g_endgame_town", "Hero", 3000);
        assert_eq!(t.status(&cfg, &env("g_endgame_town")), TimerStatus::Finished);
        assert_eq!(t.state.history[0].last_act, Some(6));
    }

    #[test]
    fn new_character_restarts_old_run() {
        let d = GameData::load();
        let cfg = TimerConfig::default();
        let mut t = CampaignTimer::new(TimerState::default());
        t.start(&d, Some("g1_1"), "Old", 0);
        t.state.run.as_mut().unwrap().acts[0] = 3000.0;
        t.on_area(&d, &cfg, "g1_1", "Old", 40 * 60_000);
        t.on_level(&d, Some("g1_1"), "Fresh", 2, 40 * 60_000 + 30_000);
        let run = t.state.run.as_ref().unwrap();
        assert_eq!(run.character.as_deref(), Some("Fresh"));
        assert_eq!(run.acts[0], 30.0);
        assert_eq!(t.state.history[0].character.as_deref(), Some("Old"));
    }

    #[test]
    fn formats_times() {
        assert_eq!(format_seconds(75.4), "01:15");
        assert_eq!(format_seconds(3725.0), "1:02:05");
        assert_eq!(format_signed(-75.0), "−01:15");
        assert_eq!(format_signed(0.0), "+00:00");
    }

    #[test]
    fn record_history_and_csv() {
        let run = |id: &str, acts: [f64; 4], finished: bool| TimerRun {
            id: id.into(),
            started_at: 0,
            acts: acts.iter().copied().chain([0.0, 0.0]).collect(),
            finished,
            character: Some("He\"ro".into()),
            last_act: Some(4),
        };
        let mut t = CampaignTimer::new(TimerState {
            run: Some(run("now", [100.0, 0.0, 0.0, 0.0], false)),
            history: vec![
                run("a", [600.0, 600.0, 600.0, 600.0], true),
                run("b", [500.0, 500.0, 500.0, 500.0], true),
                run("c", [10.0, 0.0, 0.0, 0.0], false),
            ],
            ..Default::default()
        });
        assert_eq!(t.best_run(4).map(|r| r.id.as_str()), Some("b"));
        assert_eq!(t.all_runs().len(), 4);
        let csv = t.csv(|_| "today".into());
        assert!(csv.starts_with('\u{feff}'));
        let lines: Vec<&str> = csv.trim_start_matches('\u{feff}').split("\r\n").collect();
        assert_eq!(lines.len(), 5);
        assert_eq!(lines[1], r#""today";"He""ro";"01:40";"";"";"";"";"";"01:40";"no""#);
        assert!(t.delete_run("b"));
        assert_eq!(t.best_run(4).map(|r| r.id.as_str()), Some("a"));
    }
}
