//! Upgrades on trade, without an account: PoB weighs every mod a slot can roll for the build, the trade site
//! finds items with several of the mods that help most, and PoB puts each item listed in the slot to show what
//! it would change.

use gpui::Context;
use pover_core::pob::{self, Compare, Request, UpgradeFocus, Weights};
use pover_core::tr;
use pover_core::trade::{self, FETCH_PAGE, Listing, SearchResult};

use crate::net::{Answer, Api, NetError};
use crate::state::Pover;

#[derive(Debug, Clone, Default, PartialEq)]
pub enum UpgradePhase {
    #[default]
    Idle,
    /// PoB weighs the slot's mods.
    Weighing,
    Searching,
    /// Listings are fetched, then compared one by one.
    Comparing,
    Done,
    Failed(String),
    /// A private league: the site searches it only for its members, so the search opens in the browser.
    Private,
}

/// A listing and what it would change in the slot.
#[derive(Debug, Clone)]
pub struct Upgrade {
    pub listing: Listing,
    /// The item as PoB reads it.
    pub text: String,
    pub compare: Option<Result<Compare, String>>,
}

impl Upgrade {
    /// How much it helps for what the upgrade should improve (see [`pob::SlotCompare::score_for`]),
    /// once compared.
    pub fn score(&self, focus: UpgradeFocus) -> Option<f64> {
        self.compare.as_ref()?.as_ref().ok()?.slots.first().map(|s| s.score_for(focus))
    }
}

#[derive(Debug, Default)]
pub struct Upgrades {
    /// The slot to search (PoB's name).
    pub slot: Option<String>,
    /// What an upgrade should improve.
    pub focus: UpgradeFocus,
    pub phase: UpgradePhase,
    pub weights: Option<Weights>,
    /// The search sent, for the trade site's page, and how many of the mods it asks for.
    pub body: Option<serde_json::Value>,
    pub count: usize,
    pub league: String,
    pub search: Option<SearchResult>,
    pub listings: Vec<Upgrade>,
    pub fetching: bool,
    /// Search once the build is calculated (asked for while it was).
    pub(crate) waiting: bool,
    /// Bumped by each search: answers to an older one are dropped.
    generation: u64,
    /// The build's calculation the search was made for.
    build: u64,
}

impl Upgrades {
    /// Listings not compared yet.
    pub fn pending(&self) -> usize {
        self.listings.iter().filter(|u| u.compare.is_none()).count()
    }

    pub fn more_to_fetch(&self) -> bool {
        self.search.as_ref().is_some_and(|s| s.ids.len() > self.listings.len())
    }

    /// Every listing is compared and none would help.
    /// While comparing: some compared already, and none of them beats what is worn (yet).
    pub fn none_better_yet(&self) -> bool {
        self.phase == UpgradePhase::Comparing
            && self.listings.iter().any(|u| u.score(self.focus).is_some())
            && self.listings.iter().all(|u| u.score(self.focus).is_none_or(|s| s <= 0.0))
    }

    pub fn none_better(&self) -> bool {
        self.phase == UpgradePhase::Done
            && !self.listings.is_empty()
            && self.listings.iter().all(|u| u.score(self.focus).is_none_or(|s| s <= 0.0))
    }

    /// The listings, the best upgrades first; the ones not compared yet (or that failed) last.
    pub fn ranked(&self) -> Vec<&Upgrade> {
        let mut list: Vec<&Upgrade> = self.listings.iter().collect();
        list.sort_by(|a, b| match (b.score(self.focus), a.score(self.focus)) {
            (Some(x), Some(y)) => x.total_cmp(&y),
            (x, y) => x.is_some().cmp(&y.is_some()),
        });
        list
    }
}

fn dropped<T>(r: Result<Answer, T>) -> Answer {
    r.unwrap_or_else(|_| Err(NetError::Failed(tr!("request dropped").into())))
}

impl Pover {
    /// The slot to search upgrades for.
    pub fn pob_upgrade_slot(&mut self, slot: String, cx: &mut Context<Self>) {
        // poe.ninja's currency prices from the start: every listing's price is also shown in the currency picked.
        self.ensure_ninja("Currency", cx);
        let focus = self.config.pob.upgrade_focus.get(&slot).copied().unwrap_or(UpgradeFocus::default_for(&slot));
        let u = &mut self.pob.upgrades;
        if u.slot.as_deref() == Some(slot.as_str()) {
            return;
        }
        u.generation += 1;
        *u = Upgrades { slot: Some(slot), focus, generation: u.generation, ..Default::default() };
        cx.notify();
    }

    /// What an upgrade of the slot picked should improve, kept for that slot. What was found is for the old
    /// weighing: the slot is searched again.
    pub fn pob_upgrade_focus(&mut self, focus: UpgradeFocus, cx: &mut Context<Self>) {
        let Some(slot) = self.pob.upgrades.slot.clone() else { return };
        if self.pob.upgrades.focus == focus {
            return;
        }
        // Kept only when it isn't the slot's default.
        if focus == UpgradeFocus::default_for(&slot) {
            self.config.pob.upgrade_focus.remove(&slot);
        } else {
            self.config.pob.upgrade_focus.insert(slot.clone(), focus);
        }
        self.config_changed(cx);
        let u = &mut self.pob.upgrades;
        *u = Upgrades { slot: Some(slot), focus, generation: u.generation + 1, ..Default::default() };
        cx.notify();
    }

    /// The top price, as the trade site takes it: exalted orbs' worth, or divine orbs when their rate isn't known.
    fn upgrade_price(&self) -> Option<(f64, Option<&'static str>)> {
        let max = self.config.pob.upgrade_max.filter(|m| *m > 0.0)?;
        if !self.config.pob.upgrade_divine {
            return Some((max, None));
        }
        match self.market.rates {
            Some(r) if r.exalted > 0.0 => Some(((max * r.exalted).round(), None)),
            _ => Some((max, Some("divine"))),
        }
    }

    /// Searches the trade site for upgrades of the slot picked.
    pub fn pob_upgrade_search(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.pob.client.clone() else { return };
        // poe.ninja's currency prices: every card's price also in the currency picked for the top price.
        self.ensure_ninja("Currency", cx);
        if self.pob.summary.is_none() || self.pob.busy {
            self.pob.upgrades.waiting = true;
            cx.notify();
            return;
        }
        let build = self.pob.generation;
        let u = &mut self.pob.upgrades;
        let Some(slot) = u.slot.clone() else { return };
        let focus = u.focus;
        u.generation += 1;
        *u = Upgrades { slot: Some(slot.clone()), focus, generation: u.generation, build, ..Default::default() };
        u.phase = UpgradePhase::Weighing;
        let generation = u.generation;
        cx.spawn(async move |this, cx| {
            let answer = client.get::<Weights>(Request::Weights { slot, focus }).await;
            let _ = this.update(cx, |s, cx| s.on_upgrade_weights(generation, answer, cx));
        })
        .detach();
        cx.notify();
    }

    /// The upgrades shown are for this search and the build as calculated now.
    fn upgrades_current(&self, generation: u64) -> bool {
        self.pob.upgrades.generation == generation && self.pob.upgrades.build == self.pob.generation
    }

    fn on_upgrade_weights(&mut self, generation: u64, answer: Result<Weights, String>, cx: &mut Context<Self>) {
        if !self.upgrades_current(generation) {
            return;
        }
        let weights = match answer {
            Ok(w) => w,
            Err(e) => {
                self.pob.upgrades.phase = UpgradePhase::Failed(e);
                cx.notify();
                return;
            }
        };
        let count = weights.needed();
        let league = self.league();
        let private = self.private_league();
        let u = &mut self.pob.upgrades;
        u.weights = Some(weights);
        u.league = league;
        if u.weights.as_ref().is_some_and(|w| w.searched().is_empty()) {
            u.phase = UpgradePhase::Failed(tr!("No mod this slot can roll would help the build").to_string());
            cx.notify();
            return;
        }
        if private {
            let body = self.upgrade_body(count);
            let u = &mut self.pob.upgrades;
            u.count = count;
            u.body = body;
            u.phase = UpgradePhase::Private;
            cx.notify();
            return;
        }
        self.upgrade_send(generation, count, cx);
    }

    fn upgrade_body(&self, count: usize) -> Option<serde_json::Value> {
        let w = self.pob.upgrades.weights.as_ref()?;
        w.search_body(count, self.config.trade.status, self.config.trade.listed, self.upgrade_price())
    }

    /// Searches for items with `count` of the mods; with fewer if none has that many.
    fn upgrade_send(&mut self, generation: u64, count: usize, cx: &mut Context<Self>) {
        let Some(body) = self.upgrade_body(count) else { return };
        let u = &mut self.pob.upgrades;
        u.count = count;
        u.body = Some(body.clone());
        u.phase = UpgradePhase::Searching;
        let rx = self.market.net.request(Api::Search, trade::search_api(&u.league), Some(body.to_string()));
        cx.spawn(async move |this, cx| {
            let answer = dropped(rx.await);
            let _ = this.update(cx, |s, cx| {
                if !s.upgrades_current(generation) {
                    return;
                }
                match answer.map_err(|e| e.to_string()).and_then(|t| trade::parse_search(&t)) {
                    Ok(r) if r.ids.is_empty() => {
                        let least = s.pob.upgrades.weights.as_ref().map_or(count, Weights::least);
                        if count > least {
                            log::info!("upgrades: nothing with {count} of the mods, looking for {least}");
                            s.upgrade_send(generation, least, cx);
                        } else {
                            s.pob.upgrades.search = Some(r);
                            s.pob.upgrades.phase = UpgradePhase::Done;
                        }
                    }
                    Ok(r) => {
                        s.pob.upgrades.search = Some(r);
                        s.pob_upgrade_fetch(cx);
                    }
                    Err(e) => s.pob.upgrades.phase = UpgradePhase::Failed(e),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Fetches the next page of listings found, then compares them.
    pub fn pob_upgrade_fetch(&mut self, cx: &mut Context<Self>) {
        let u = &mut self.pob.upgrades;
        let Some(search) = &u.search else { return };
        if u.fetching {
            return;
        }
        let ids: Vec<String> = search.ids.iter().skip(u.listings.len()).take(FETCH_PAGE).cloned().collect();
        if ids.is_empty() {
            return;
        }
        u.fetching = true;
        u.phase = UpgradePhase::Comparing;
        let generation = u.generation;
        let rx = self.market.net.request(Api::Fetch, trade::fetch_api(&ids, &search.id), None);
        cx.spawn(async move |this, cx| {
            let answer = dropped(rx.await);
            let _ = this.update(cx, |s, cx| s.on_upgrade_fetch(generation, answer, cx));
        })
        .detach();
        cx.notify();
    }

    fn on_upgrade_fetch(&mut self, generation: u64, answer: Answer, cx: &mut Context<Self>) {
        if !self.upgrades_current(generation) {
            return;
        }
        let u = &mut self.pob.upgrades;
        u.fetching = false;
        let text = match answer {
            Ok(t) => t,
            Err(e) => {
                if u.listings.is_empty() {
                    u.phase = UpgradePhase::Failed(e.to_string());
                } else {
                    u.phase = UpgradePhase::Done;
                    log::warn!("upgrades: more listings: {e}");
                }
                cx.notify();
                return;
            }
        };
        let listings = match trade::parse_fetch(&text) {
            Ok(l) => l,
            Err(e) => {
                u.phase = if u.listings.is_empty() { UpgradePhase::Failed(e) } else { UpgradePhase::Done };
                cx.notify();
                return;
            }
        };
        let mut texts = pob::listing_item_texts(&text);
        let start = u.listings.len();
        for listing in listings {
            let text = texts.remove(&listing.id).unwrap_or_default();
            u.listings.push(Upgrade { listing, text, compare: None });
        }
        let todo: Vec<(usize, String)> =
            u.listings.iter().enumerate().skip(start).map(|(i, x)| (i, x.text.clone())).collect();
        log::info!("upgrades: comparing {} listings", todo.len());
        self.pob_upgrade_compare(generation, todo, cx);
        cx.notify();
    }

    /// Puts each listing in the slot, one after the other, showing each answer as it comes.
    fn pob_upgrade_compare(&mut self, generation: u64, todo: Vec<(usize, String)>, cx: &mut Context<Self>) {
        let (Some(client), Some(slot)) = (self.pob.client.clone(), self.pob.upgrades.slot.clone()) else { return };
        cx.spawn(async move |this, cx| {
            for (index, item) in todo {
                let answer = client.get::<Compare>(Request::Compare { item, slot: Some(slot.clone()) }).await;
                let go_on = this
                    .update(cx, |s, cx| {
                        if !s.upgrades_current(generation) {
                            return false;
                        }
                        let u = &mut s.pob.upgrades;
                        if let Some(x) = u.listings.get_mut(index) {
                            x.compare = Some(answer);
                        }
                        if u.pending() == 0 && !u.fetching {
                            u.phase = UpgradePhase::Done;
                        }
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !go_on {
                    break;
                }
            }
        })
        .detach();
    }

    /// Another build: its upgrades are searched anew (the slot picked stays, if it has one, with what its upgrade
    /// should improve for this build).
    pub(crate) fn pob_upgrades_reset(&mut self) {
        let u = &mut self.pob.upgrades;
        let focus = u
            .slot
            .as_ref()
            .map(|s| self.config.pob.upgrade_focus.get(s).copied().unwrap_or(UpgradeFocus::default_for(s)))
            .unwrap_or_default();
        *u = Upgrades {
            slot: u.slot.take(),
            focus,
            generation: u.generation + 1,
            waiting: u.waiting,
            ..Default::default()
        };
    }

    /// The build was calculated again (another main skill, set or boss): the listings found are compared again.
    pub(crate) fn pob_upgrades_recompare(&mut self, cx: &mut Context<Self>) {
        let build = self.pob.generation;
        let u = &mut self.pob.upgrades;
        if std::mem::take(&mut u.waiting) {
            self.pob_upgrade_search(cx);
            return;
        }
        if u.build == build {
            return;
        }
        if u.listings.is_empty() {
            // A search under way was for the old calculation: it is dropped.
            if matches!(u.phase, UpgradePhase::Weighing | UpgradePhase::Searching | UpgradePhase::Comparing) {
                u.generation += 1;
                u.phase = UpgradePhase::Idle;
            }
            return;
        }
        u.generation += 1;
        u.build = build;
        u.fetching = false;
        u.phase = UpgradePhase::Comparing;
        let todo: Vec<(usize, String)> = u
            .listings
            .iter_mut()
            .enumerate()
            .map(|(i, x)| {
                x.compare = None;
                (i, x.text.clone())
            })
            .collect();
        let generation = u.generation;
        self.pob_upgrade_compare(generation, todo, cx);
    }

    /// Debug demo: a listing found (a fetch answer), compared with the build without searching the trade site.
    #[cfg(debug_assertions)]
    pub fn pob_upgrade_demo(&mut self, answer: &str, cx: &mut Context<Self>) {
        self.ensure_ninja("Currency", cx);
        let build = self.pob.generation;
        let u = &mut self.pob.upgrades;
        u.build = build;
        u.fetching = true;
        u.league = "Standard".into();
        u.search = Some(SearchResult { id: String::new(), total: 1, ids: vec!["demo".into()] });
        let generation = u.generation;
        self.on_upgrade_fetch(generation, Ok(answer.to_string()), cx);
    }

    /// The search on the trade site, in the browser.
    pub fn pob_upgrade_page(&self) -> Option<String> {
        let u = &self.pob.upgrades;
        match (&u.search, &u.body) {
            (Some(s), _) if !s.id.is_empty() => Some(trade::search_page(&u.league, &s.id)),
            (_, Some(body)) => Some(trade::search_link(&u.league, body)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use pover_core::pob::{LineGains, Summary};

    use super::*;

    /// The worker's item commands with the Path of Building installed: an item compared in the build, a slot's mods
    /// weighed for an upgrade search, and a copied item's lines weighed (prints the game's names and numbers only).
    /// PoB 0.24 changed how its items are made, which broke all three:
    /// `POVER_WORKER_EXE=<abs path>/target/debug/pover.exe cargo test -p pover item_commands -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn item_commands() {
        const XML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<PathOfBuilding2>
  <Build level="60" className="Duelist" ascendClassName="None" mainSocketGroup="1" targetVersion="0_1"/>
  <Tree activeSpec="1"><Spec title="Test" treeVersion="1_0" nodes=""/></Tree>
  <Items activeItemSet="1">
    <Item id="1">Rarity: RARE
Test Edge
Cutlass
Item Level: 80
Quality: 20
LevelReq: 45
Implicits: 2
Grants Skill: Parry
Ready Stance has 25% less Movement Speed Penalty
120% increased Physical Damage
Adds 20 to 35 Physical Damage</Item>
    <ItemSet id="1"><Slot name="Weapon 1" itemId="1"/></ItemSet>
  </Items>
  <Skills activeSkillSet="1"><SkillSet id="1"><Skill enabled="true" mainActiveSkill="1">
    <Gem nameSpec="Charged Slash" gemId="Metadata/Items/Gems/SkillGemChargedSlash" level="15" quality="0" enabled="true"/>
  </Skill></SkillSet></Skills>
</PathOfBuilding2>"#;
        const SWORD: &str = "Item Class: One Hand Swords\nRarity: Rare\nDoom Edge\nRunic Shortsword\n--------\n\
            Quality: +20% (augmented)\n--------\nRequires: Level 48, 40 Str, 55 Dex\n--------\nItem Level: 80\n\
            --------\nGrants Skill: Parry (implicit)\n+1 to maximum Sockets (implicit)\n--------\n\
            140% increased Physical Damage\nAdds 15 to 28 Physical Damage\n";
        let install = pob::find_install(None).expect("Path of Building installed");
        let client = crate::pob::Pob::new(install.dir.clone(), crate::win32::shell::documents());
        futures::executor::block_on(async {
            let own: Summary =
                client.get(Request::Load { xml: XML.into(), name: "test".into(), boss: None }).await.unwrap();
            println!("{:?}: boss DPS {:?}", own.main_skill, own.boss.dps());
            assert!(own.boss.dps().is_some_and(|d| d > 0.0));

            let c: Compare = client.get(Request::Compare { item: SWORD.into(), slot: None }).await.unwrap();
            let best = c.best_slot().expect("the sword fits");
            println!("compared in {}: boss DPS {:?} -> {:?}", best.slot, best.boss.before.dps(), best.boss.after.dps());
            assert_ne!(best.boss.before.dps(), best.boss.after.dps());

            let w: Weights =
                client.get(Request::Weights { slot: "Weapon 1".into(), focus: UpgradeFocus::Balanced }).await.unwrap();
            println!("{} ({}): {} mods, best {:?}", w.slot, w.category, w.mods.len(), w.mods.first().map(|m| &m.text));
            assert!(!w.mods.is_empty());

            let lines = vec!["80% increased Physical Damage".into(), "+25 to maximum Life".into()];
            let g: LineGains = client.get(Request::Lines { base: "Runic Shortsword".into(), lines }).await.unwrap();
            println!("lines in {}: {:?}", g.slot, g.gains);
            assert_eq!(g.gains.len(), 2);
            assert!(g.gains[0] > 0.0);

            // How long a price check waits for a whole rare's lines (see BUILD_PICK_WAIT).
            let rare = [
                "140% increased Physical Damage",
                "Adds 15 to 28 Physical Damage",
                "18% increased Attack Speed",
                "+25% to Critical Damage Bonus",
                "+30 to Strength",
                "Adds 5 to 80 Lightning Damage",
            ];
            for _ in 0..4 {
                let started = std::time::Instant::now();
                let lines = rare.iter().map(ToString::to_string).collect();
                let _: LineGains = client.get(Request::Lines { base: "Runic Shortsword".into(), lines }).await.unwrap();
                println!("{} lines weighed in {} ms", rare.len(), started.elapsed().as_millis());
            }
        });
    }
}
