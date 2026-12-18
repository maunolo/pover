//! Campaign guide: which step the player is on, moved automatically by the areas in the log.

use crate::config::GuideConfig;
use crate::data::{CAMPAIGN_ACTS, GameData, Step, StepTag};

/// After a manual prev/next, area changes are ignored for this long (the player is correcting the guide).
const MANUAL_GRACE_MS: u64 = 2000;
/// How many steps ahead to look when the player skipped part of the route.
const SYNC_LOOKAHEAD: usize = 8;
/// After a death, the next area within this window is just the respawn.
const RESPAWN_WINDOW_MS: u64 = 5 * 60 * 1000;

#[derive(Debug, Clone, Default)]
pub struct Guide {
    current_id: Option<String>,
    /// The last step was completed (there is no next step to move to).
    ended: bool,
    last_manual: Option<u64>,
    /// Going back to an earlier act is allowed (app just opened or the player switched characters).
    allow_backward: bool,
    respawn_pending: Option<u64>,
    last_area: Option<String>,
}

impl Guide {
    pub fn new(saved_step: Option<String>, finished: bool) -> Self {
        Self { current_id: saved_step, ended: finished, allow_backward: true, ..Default::default() }
    }

    /// Step id to save.
    pub fn saved_step(&self) -> Option<&str> {
        self.current_id.as_deref()
    }

    pub fn ended_flag(&self) -> bool {
        self.ended
    }

    /// Indices (into `data.steps`) of the steps visible under the current settings.
    pub fn visible(data: &GameData, cfg: &GuideConfig) -> Vec<usize> {
        data.steps
            .iter()
            .enumerate()
            .filter(|(_, s)| {
                let has = |t| s.tags.contains(&t);
                !(has(StepTag::Optional) && !cfg.show_optionals
                    || has(StepTag::Leaguestart) && !cfg.league_start
                    || has(StepTag::Twink) && cfg.league_start)
            })
            .map(|(i, _)| i)
            .collect()
    }

    /// Position of the current step inside `visible`.
    fn position(&self, data: &GameData, vis: &[usize]) -> Option<usize> {
        if vis.is_empty() {
            return None;
        }
        let Some(id) = &self.current_id else {
            return Some(0);
        };
        if let Some(i) = vis.iter().position(|&k| data.steps[k].id == *id) {
            return Some(i);
        }
        // The current step was hidden by a filter: use the next visible one in the original order.
        let from = data.steps.iter().position(|s| s.id == *id).map_or(0, |p| p + 1);
        (from..data.steps.len()).find_map(|k| vis.iter().position(|&v| v == k)).or(Some(vis.len() - 1))
    }

    pub fn view<'a>(&self, data: &'a GameData, cfg: &GuideConfig) -> GuideView<'a> {
        let vis = Self::visible(data, cfg);
        let index = self.position(data, &vis);
        let current = index.map(|i| &data.steps[vis[i]]);
        let is_last = index.is_some_and(|i| i + 1 == vis.len());
        GuideView {
            current,
            index: index.unwrap_or(0),
            total: vis.len(),
            has_prev: index.is_some_and(|i| i > 0),
            has_next: index.is_some_and(|i| i + 1 < vis.len()),
            finished: self.ended && is_last,
            steps: vis.iter().map(|&k| &data.steps[k]).collect(),
        }
    }

    fn set_position(&mut self, data: &GameData, vis: &[usize], pos: usize, manual: bool, now: u64) {
        let Some(&k) = vis.get(pos) else { return };
        let step = &data.steps[k];
        if manual {
            self.last_manual = Some(now);
        }
        if self.current_id.as_deref() != Some(step.id.as_str()) {
            self.ended = false;
        }
        self.current_id = Some(step.id.clone());
    }

    pub fn next(&mut self, data: &GameData, cfg: &GuideConfig, now: u64) {
        self.step_forward(data, cfg, true, now);
    }

    fn step_forward(&mut self, data: &GameData, cfg: &GuideConfig, manual: bool, now: u64) {
        let vis = Self::visible(data, cfg);
        let Some(pos) = self.position(data, &vis) else {
            return;
        };
        if pos + 1 < vis.len() {
            self.set_position(data, &vis, pos + 1, manual, now);
        } else {
            self.ended = true;
        }
    }

    pub fn prev(&mut self, data: &GameData, cfg: &GuideConfig, now: u64) {
        let vis = Self::visible(data, cfg);
        if let Some(pos) = self.position(data, &vis)
            && pos > 0
        {
            self.set_position(data, &vis, pos - 1, true, now);
        }
    }

    pub fn go_to(&mut self, data: &GameData, cfg: &GuideConfig, id: &str, now: u64) {
        let vis = Self::visible(data, cfg);
        if let Some(pos) = vis.iter().position(|&k| data.steps[k].id == id) {
            self.set_position(data, &vis, pos, true, now);
        }
    }

    /// The objective of a step is done inside its area (a boss bonus or dying words in the log). Moves past it when
    /// it is the current step or a few steps ahead (the player skipped some); finishing an earlier step changes
    /// nothing. Returns whether the guide moved.
    pub fn complete(&mut self, data: &GameData, cfg: &GuideConfig, step_id: &str, now: u64) -> bool {
        if !cfg.auto_advance {
            return false;
        }
        let vis = Self::visible(data, cfg);
        let Some(pos) = self.position(data, &vis) else {
            return false;
        };
        let Some(k) = vis.iter().position(|&i| data.steps[i].id == step_id) else {
            return false;
        };
        if k < pos || k > pos + SYNC_LOOKAHEAD || (k == pos && self.ended) {
            return false;
        }
        if k + 1 < vis.len() {
            self.set_position(data, &vis, k + 1, false, now);
        } else {
            self.set_position(data, &vis, k, false, now);
            self.ended = true;
        }
        true
    }

    pub fn reset(&mut self, data: &GameData, cfg: &GuideConfig, now: u64) {
        let vis = Self::visible(data, cfg);
        self.set_position(data, &vis, 0, true, now);
        self.ended = false;
    }

    /// Back at character selection: the next character may be anywhere in the campaign.
    pub fn on_login(&mut self) {
        self.allow_backward = true;
        self.respawn_pending = None;
        self.last_area = None;
    }

    pub fn on_death(&mut self, now: u64) {
        self.respawn_pending = Some(now);
    }

    /// An area from the log (`initial` = recovered from history when the app opened).
    pub fn on_area(&mut self, data: &GameData, cfg: &GuideConfig, area_id: &str, initial: bool, now: u64) {
        let prev_area = self.last_area.replace(area_id.to_string());
        // Respawn after a death: not entering the destination.
        if let Some(t) = self.respawn_pending.take()
            && !initial
            && now.saturating_sub(t) < RESPAWN_WINDOW_MS
        {
            return;
        }
        let backward = self.allow_backward || initial;
        self.allow_backward = false;
        // Same area again (respawn at checkpoint, reload): the player did not go anywhere.
        if !initial && prev_area.as_deref() == Some(area_id) {
            return;
        }
        if !cfg.auto_advance {
            return;
        }
        if !initial && self.last_manual.is_some_and(|t| now.saturating_sub(t) < MANUAL_GRACE_MS) {
            return;
        }
        let vis = Self::visible(data, cfg);
        let Some(pos) = self.position(data, &vis) else {
            return;
        };
        let cur: &Step = &data.steps[vis[pos]];
        let is_last = pos + 1 == vis.len();
        let reached = data.act_of(area_id);

        // Reached the destination of the last step, or went past its act: the campaign is over.
        if is_last && (cur.target.as_deref() == Some(area_id) || reached.is_some_and(|r| r > cur.act)) {
            self.ended = true;
            return;
        }
        if !initial && cur.target.as_deref() == Some(area_id) {
            self.step_forward(data, cfg, false, now);
            return;
        }

        // Character in another act: jump there. Backwards only right after opening or a login, so taking a
        // waypoint back to an earlier act does not undo progress.
        if let Some(act) = reached
            && act <= CAMPAIGN_ACTS
            && act != cur.act
            && (act > cur.act || backward)
        {
            let found = vis
                .iter()
                .position(|&k| data.steps[k].act == act && data.steps[k].area == area_id)
                .or_else(|| vis.iter().position(|&k| data.steps[k].act == act));
            if let Some(k) = found {
                self.set_position(data, &vis, k, false, now);
            }
            return;
        }
        // Another character in the same act: go to the step of that area when it is unrelated to the current one.
        if let Some(act) = reached
            && act == cur.act
            && backward
            && !GameData::is_town(area_id)
            && cur.area != area_id
            && cur.target.as_deref() != Some(area_id)
            && let Some(k) = vis.iter().position(|&k| data.steps[k].act == act && data.steps[k].area == area_id)
        {
            self.set_position(data, &vis, k, false, now);
            return;
        }
        if initial || GameData::is_town(area_id) || cur.area == area_id {
            return;
        }
        // The player skipped stages: look a few steps ahead for one in this area.
        let end = vis.len().min(pos + 1 + SYNC_LOOKAHEAD);
        if let Some(k) = (pos + 1..end).find(|&k| data.steps[vis[k]].area == area_id) {
            self.set_position(data, &vis, k, false, now);
        }
    }
}

/// The guide as the UI sees it.
pub struct GuideView<'a> {
    pub current: Option<&'a Step>,
    /// Position of the current step among the visible ones.
    pub index: usize,
    pub total: usize,
    pub has_prev: bool,
    pub has_next: bool,
    pub finished: bool,
    pub steps: Vec<&'a Step>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (GameData, GuideConfig) {
        (GameData::load(), GuideConfig::default())
    }

    #[test]
    fn starts_at_first_step_and_advances_on_target() {
        let (d, cfg) = setup();
        let mut g = Guide::new(None, false);
        let v = g.view(&d, &cfg);
        assert_eq!(v.current.unwrap().id, "a1-01");
        let target = v.current.unwrap().target.clone().unwrap();
        g.on_area(&d, &cfg, "g1_1", true, 0);
        g.on_area(&d, &cfg, &target, false, 10_000);
        assert_eq!(g.view(&d, &cfg).current.unwrap().id, "a1-02");
    }

    #[test]
    fn respawn_after_death_does_not_advance() {
        let (d, cfg) = setup();
        let mut g = Guide::new(Some("a1-01".into()), false);
        g.on_area(&d, &cfg, "g1_1", true, 0);
        g.on_death(5_000);
        g.on_area(&d, &cfg, "g1_town", false, 6_000);
        assert_eq!(g.view(&d, &cfg).current.unwrap().id, "a1-01");
    }

    #[test]
    fn manual_moves_suppress_auto_advance_briefly() {
        let (d, cfg) = setup();
        let mut g = Guide::new(Some("a1-01".into()), false);
        g.on_area(&d, &cfg, "g1_1", true, 0);
        g.next(&d, &cfg, 1_000);
        assert_eq!(g.view(&d, &cfg).current.unwrap().id, "a1-02");
        g.on_area(&d, &cfg, "g1_2", false, 1_500);
        assert_eq!(g.view(&d, &cfg).current.unwrap().id, "a1-02");
        g.prev(&d, &cfg, 5_000);
        assert_eq!(g.view(&d, &cfg).current.unwrap().id, "a1-01");
    }

    #[test]
    fn opening_in_a_later_act_jumps_there() {
        let (d, cfg) = setup();
        let mut g = Guide::new(None, false);
        let act3 = d.steps.iter().find(|s| s.act == 3).unwrap();
        let area = act3.area.clone();
        g.on_area(&d, &cfg, &area, true, 0);
        assert_eq!(g.view(&d, &cfg).current.unwrap().act, 3);
        // A waypoint back to act 1 later on does not undo progress.
        g.on_area(&d, &cfg, "g1_2", false, 10_000);
        assert_eq!(g.view(&d, &cfg).current.unwrap().act, 3);
    }

    #[test]
    fn skipping_ahead_syncs_within_lookahead() {
        let (d, cfg) = setup();
        let mut g = Guide::new(Some("a1-01".into()), false);
        g.on_area(&d, &cfg, "g1_1", true, 0);
        let vis = Guide::visible(&d, &cfg);
        let ahead = &d.steps[vis[4]];
        let ahead_area = ahead.area.clone();
        if !GameData::is_town(&ahead_area) {
            g.on_area(&d, &cfg, &ahead_area, false, 10_000);
            assert_eq!(g.view(&d, &cfg).current.unwrap().area, ahead_area);
        }
    }

    #[test]
    fn completing_a_step_inside_its_area() {
        let (d, cfg) = setup();
        let mut g = Guide::new(Some("a1-05".into()), false);
        g.on_area(&d, &cfg, "g1_2", true, 0);
        // Beira's bonus: the next step shows while the player is still in Clearfell.
        assert!(g.complete(&d, &cfg, "a1-05", 10_000));
        assert_eq!(g.view(&d, &cfg).current.unwrap().id, "a1-06");
        // Then walking into the next step's area changes nothing.
        g.on_area(&d, &cfg, "g1_4", false, 20_000);
        assert_eq!(g.view(&d, &cfg).current.unwrap().id, "a1-06");
        // Finishing an earlier step again does not move the guide back.
        assert!(!g.complete(&d, &cfg, "a1-05", 30_000));
        assert_eq!(g.view(&d, &cfg).current.unwrap().id, "a1-06");
        // Off when auto-advance is off.
        let manual = GuideConfig { auto_advance: false, ..cfg.clone() };
        assert!(!g.complete(&d, &manual, "a1-06", 40_000));
    }

    #[test]
    fn last_step_finishes_campaign() {
        let (d, cfg) = setup();
        let vis = Guide::visible(&d, &cfg);
        let last = &d.steps[*vis.last().unwrap()];
        let mut g = Guide::new(Some(last.id.clone()), false);
        g.on_area(&d, &cfg, &last.area, true, 0);
        g.next(&d, &cfg, 1_000);
        assert!(g.view(&d, &cfg).finished);
        g.reset(&d, &cfg, 2_000);
        let v = g.view(&d, &cfg);
        assert!(!v.finished);
        assert_eq!(v.index, 0);
    }

    #[test]
    fn acts_four_to_six_lead_on_to_the_endgame_town() {
        let (d, cfg) = setup();
        // Act 4's last step sails on to Oriath Harbour.
        let mut g = Guide::new(Some("a4-22".into()), false);
        g.on_area(&d, &cfg, "g4_11_2", true, 0);
        g.on_area(&d, &cfg, "g5_1", false, 10_000);
        assert_eq!(g.view(&d, &cfg).current.unwrap().id, "a5-01");
        // A dream visited out of order keeps the guide on the Corrupted Expanse step.
        let mut g = Guide::new(Some("a6-02".into()), false);
        g.on_area(&d, &cfg, "g6_1", true, 0);
        g.on_area(&d, &cfg, "g6_3", false, 10_000);
        assert_eq!(g.view(&d, &cfg).current.unwrap().id, "a6-02");
        // The Beast's step ends the campaign in the endgame town.
        let last = d.steps.last().unwrap();
        assert_eq!(last.target.as_deref(), Some("g_endgame_town"));
        let mut g = Guide::new(Some(last.id.clone()), false);
        g.on_area(&d, &cfg, &last.area, true, 0);
        g.on_area(&d, &cfg, "g_endgame_town", false, 10_000);
        assert!(g.view(&d, &cfg).finished);
    }
}
