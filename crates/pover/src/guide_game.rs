//! The build guide in game: a notice over the game when a new step starts (the character's level reaches it, or an
//! area of its level is entered first, once per step), and the step's card on its hotkey (Alt+B), where Q and E go
//! through the steps while the pointer is on it. Both stay over the game without taking the focus; Esc closes them.

use std::time::{Duration, Instant};

use gpui::Context;
use pover_core::build_guide as bg;
use pover_core::config::NoticeAt;

use crate::overlay::{PARK, Placement};
use crate::state::Pover;
use crate::win32::window as native;

/// Try it (Settings): the notice comes this long after the click, time enough to switch to the game.
const TRY_IN: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeKind {
    /// The character's level reached the step.
    Level,
    /// An area of the step's level was entered before the character reached it.
    Area { area_level: u32 },
}

/// A notice over the game: a step of a guide starts (or can start here).
#[derive(Debug, Clone)]
pub struct StepNotice {
    pub guide: String,
    pub step: usize,
    pub kind: NoticeKind,
    pub shown: Instant,
}

/// The step's card: the guide (empty when there is none yet) and the step shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepCard {
    pub guide: String,
    pub step: usize,
}

impl Pover {
    /// The character went from level `before` to `level`: a notice when that starts a step of the guide followed.
    pub(crate) fn guide_on_level(&mut self, before: Option<u32>, level: u32) {
        let c = &self.config.build_guide;
        if !c.notices || !c.on_level {
            return;
        }
        let Some(before) = before.filter(|b| *b < level) else { return };
        let Some(g) = self.guide_followed() else { return };
        let now = bg::current_step(&g.steps, level);
        if let Some(i) = now
            && now != bg::current_step(&g.steps, before)
        {
            let guide = g.id.clone();
            self.guide_notice(guide, i, NoticeKind::Level);
        }
    }

    /// An area of `area_level` was entered: a notice when the next step starts at that level and the character isn't
    /// there yet. Once per step.
    pub(crate) fn guide_on_area(&mut self, area_level: u32) {
        let c = &self.config.build_guide;
        if !c.notices || !c.on_area {
            return;
        }
        let (Some(level), Some(g)) = (self.game.char_level, self.guide_followed()) else { return };
        let next = match bg::current_step(&g.steps, level) {
            Some(i) => bg::next_step(&g.steps, i),
            None => (0..g.steps.len()).filter(|&i| g.steps[i].start().is_some()).min_by_key(|&i| g.steps[i].start()),
        };
        let Some(n) = next else { return };
        let Some(start) = g.steps[n].start() else { return };
        let guide = g.id.clone();
        if area_level >= start && level < start && self.guides.told.insert((guide.clone(), n)) {
            self.guide_notice(guide, n, NoticeKind::Area { area_level });
        }
    }

    pub(crate) fn guide_notice(&mut self, guide: String, step: usize, kind: NoticeKind) {
        log::info!("build guide: notice for step {} ({kind:?})", step + 1);
        self.guides.notice = Some(StepNotice { guide, step, kind, shown: Instant::now() });
    }

    /// Try it (Settings): the current step's notice in a few seconds.
    pub fn guide_notice_try(&mut self) {
        self.guides.notice_due = Some(Instant::now() + TRY_IN);
    }

    pub fn guide_notice_close(&mut self) {
        self.guides.notice = None;
        if let Some(slot) = &self.windows.notice {
            slot.hide();
        }
    }

    /// The card's hotkey: opens the card at the step of the notice shown, else at the character's step; closes it.
    pub(crate) fn guide_card_toggle(&mut self, cx: &mut Context<Self>) {
        if self.guides.card.is_some() {
            self.guide_card_close();
            return;
        }
        let card = match (self.guide_followed(), &self.guides.notice) {
            (Some(g), Some(n)) if n.guide == g.id => StepCard { guide: g.id.clone(), step: n.step },
            (Some(g), _) => StepCard { guide: g.id.clone(), step: self.guide_step_now().unwrap_or(0) },
            (None, _) => StepCard { guide: String::new(), step: 0 },
        };
        // The passives' names come from Path of Building's drawing of the tree.
        let version = self
            .guide_followed()
            .and_then(|g| g.steps.get(card.step))
            .and_then(|s| s.tree.as_ref())
            .map(|t| t.version.clone());
        if let Some(v) = version {
            self.guide_tree_want(&v, cx);
        }
        self.guides.card = Some(card);
        cx.notify();
    }

    /// Q / E on the card (or its arrows): the step before or after.
    pub fn guide_card_move(&mut self, delta: i32, cx: &mut Context<Self>) {
        let len = self.guide_followed().map_or(0, |g| g.steps.len());
        if let Some(card) = &mut self.guides.card
            && len > 0
        {
            card.step = (card.step as i32 + delta).clamp(0, len as i32 - 1) as usize;
            cx.notify();
        }
    }

    pub fn guide_card_close(&mut self) {
        self.guides.card = None;
        if let Some(slot) = &self.windows.card {
            slot.hide();
        }
    }

    /// The pointer is on the card: Q and E are its keys then (and only then).
    pub(crate) fn guide_card_hovered(&self) -> bool {
        let cursor = native::cursor();
        self.guides.card.is_some()
            && self.windows.card.as_ref().and_then(|s| s.rect()).is_some_and(|r| r.contains(cursor.0, cursor.1))
    }

    /// Each tick: the notice that was due, the notice's time, and where the card and the notice go (over the game,
    /// only while it is in front).
    pub(crate) fn guide_overlays(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        // Shown once the game is in front (given up after a minute).
        let due = self.guides.notice_due.filter(|t| now >= *t);
        if due.is_some_and(|t| now - t > Duration::from_secs(60)) {
            self.guides.notice_due = None;
        } else if due.is_some() && (self.game.focused || self.demo) {
            self.guides.notice_due = None;
            if let Some(g) = self.guide_followed() {
                let step = self.guide_step_now().unwrap_or(0);
                let guide = g.id.clone();
                self.guide_notice(guide, step, NoticeKind::Level);
            }
        }
        if !self.demo {
            let secs = self.config.build_guide.notice_secs;
            let expired = self.guides.notice.as_ref().is_some_and(|n| {
                let hovered = self.windows.notice.as_ref().and_then(|s| s.rect()).is_some_and(|r| {
                    let c = native::cursor();
                    r.contains(c.0, c.1)
                });
                secs > 0 && !hovered && n.shown.elapsed() > Duration::from_secs(secs as u64)
            });
            if expired || (!self.game.focused && self.guides.notice.is_some()) {
                self.guide_notice_close();
            }
            if !self.game.focused && self.guides.card.is_some() {
                self.guide_card_close();
            }
        }
        let game = if self.game.hwnd != 0 { native::window_rect(self.game.hwnd) } else { native::monitor_at(0, 0) };
        let park = Placement::At { x: PARK.0, y: PARK.1 };
        if let Some(slot) = self.windows.card.clone() {
            if self.guides.card.is_some() {
                let at = if self.guides.park {
                    park
                } else {
                    Placement::Right { right: game.x + game.w - 16, y: game.y + game.h / 9 }
                };
                slot.show(at, cx);
            } else {
                slot.hide();
            }
        }
        if let Some(slot) = self.windows.notice.clone() {
            if self.guides.notice.is_some() {
                let top = Placement::TopCenter { x: game.x + game.w / 2, y: game.y + game.h / 14 };
                let under_hud = match self.config.build_guide.notice_at {
                    NoticeAt::UnderHud => self.windows.hud.as_ref().and_then(|h| h.rect()),
                    NoticeAt::TopCentre => None,
                };
                let at = match under_hud {
                    _ if self.guides.park => park,
                    Some(h) => Placement::At { x: h.x, y: h.y + h.h + 8 },
                    None => top,
                };
                slot.show(at, cx);
            } else {
                slot.hide();
            }
        }
    }
}
