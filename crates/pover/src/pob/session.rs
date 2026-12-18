//! The Build page's state: the PoB install, the player's builds, the build loaded and its numbers, and the item
//! compared with it. The worker does the calculating; answers that come after the player moved on are dropped.

use std::io::Read;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use gpui::Context;
use pover_core::item_lang;
use pover_core::pob::{self, BuildFile, Compare, Install, InstallError, Request, Selection, Summary};
use pover_core::pob_account;
use pover_core::tr;

use super::Pob;
use crate::state::Pover;
use crate::win32::shell;

#[derive(Default)]
pub struct PobState {
    /// Looked for PoB and the builds (on the first visit to the Build page).
    pub checked: bool,
    pub install: Option<Install>,
    /// Why the folder picked isn't usable.
    pub install_error: Option<String>,
    pub(crate) client: Option<Pob>,
    pub builds_dir: Option<PathBuf>,
    pub builds: Vec<BuildFile>,
    /// The build shown: its name, and PoB's numbers once calculated.
    pub build_name: Option<String>,
    pub summary: Option<Summary>,
    /// A load or a new pick is being calculated.
    pub busy: bool,
    pub error: Option<String>,
    /// The item compared: its name as copied, then PoB's answer.
    pub compare_item: Option<String>,
    pub compare: Option<Result<Compare, String>>,
    pub comparing: bool,
    /// The item compared was made on the Crafting page, not copied in game.
    pub compare_crafted: bool,
    /// An item to compare once the build is calculated, and where its answer goes.
    pending_compare: Option<(String, Target)>,
    /// The item copied in game (its text, as the popup has it) and PoB's answer for the item popup.
    pub popup: Option<(String, Option<Result<Compare, String>>)>,
    /// Upgrades of a slot searched on trade.
    pub upgrades: super::upgrades::Upgrades,
    /// The Skills tab: the gems of a group, the supports ranked for a socket, the gem changes tried.
    pub skills: super::skills::Skills,
    /// The Passive tree tab: the tree drawn, the passive changes tried.
    pub tree: super::tree::Tree,
    /// The passive trees' pictures, by tree version: the Passive tree tab's and the guide's.
    pub art: super::art::Store,
    /// Item changes: a copied item put on, items changed by hand.
    pub items: super::items::Items,
    /// The order the gem, passive and item changes were made in (for Undo).
    pub changes: Vec<super::changes::Change>,
    /// What the last change did: the boss and map numbers before it (set when a calculation comes back with a
    /// different number of changes than the one before; none after a pick or a load).
    pub change_before: Option<(pover_core::pob::Stats, pover_core::pob::Stats)>,
    /// The number of changes the last calculation had.
    pub(crate) answered_changes: usize,
    /// The character the build shown was imported from (PoB's hash of its name), and the account's characters.
    pub character_hash: Option<String>,
    pub characters: super::account::Characters,
    /// Bumped by every load and pick: answers to an older one are dropped.
    pub(crate) generation: u64,
    /// When the build file loaded was last saved, when Pover last looked, and a newer save seen once (loaded
    /// when seen twice: PoB is done writing).
    pub build_modified: Option<SystemTime>,
    watched_at: Option<Instant>,
    build_saved: Option<SystemTime>,
    /// The sets to pick once the next build loaded is calculated (a guide's step opened on the Build page).
    pub next_pick: Option<Selection>,
}

/// How often Pover looks whether PoB saved the build again.
const WATCH_EVERY: Duration = Duration::from_secs(2);

fn install_error(e: InstallError) -> String {
    match e {
        InstallError::NotPob => tr!("This folder doesn't have Path of Building in it").to_string(),
        InstallError::Poe1 => tr!("This is Path of Building for Path of Exile 1: Pover needs the PoE2 one").to_string(),
    }
}

/// The build XML in a PoB build code.
fn code_xml(code: &str) -> Result<String, String> {
    let bad = || tr!("That isn't a Path of Building build code").to_string();
    let bytes = pob::code_bytes(code).ok_or_else(bad)?;
    let mut xml = String::new();
    flate2::read::ZlibDecoder::new(&bytes[..]).read_to_string(&mut xml).map_err(|_| bad())?;
    if !xml.contains("<PathOfBuilding") {
        return Err(bad());
    }
    Ok(xml)
}

/// Where a comparison is shown.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Target {
    Page,
    Popup,
}

impl Pover {
    /// The Build page opened: find PoB and the builds the first time, and calculate the last build again.
    pub fn pob_open(&mut self, cx: &mut Context<Self>) {
        if self.pob.checked {
            return;
        }
        self.pob.checked = true;
        self.pob_find(cx);
        if self.pob.summary.is_none()
            && !self.pob.busy
            && let Some(path) = self.config.pob.build.clone()
            && path.is_file()
        {
            self.pob_load_file(path, cx);
        }
    }

    /// Looks for PoB (in the folder picked, else where its installer puts it) and lists the builds.
    pub fn pob_find(&mut self, cx: &mut Context<Self>) {
        let chosen = self.config.pob.dir.clone();
        let found = match &chosen {
            Some(dir) => pob::check_install(dir).map_err(install_error),
            None => pob::find_install(None).ok_or_else(|| tr!("Path of Building (PoE2) not found").to_string()),
        };
        let same = matches!((&found, &self.pob.install), (Ok(a), Some(b)) if a.dir == b.dir);
        match found {
            Ok(install) => {
                if !same {
                    let documents = shell::documents();
                    self.pob.client = Some(Pob::new(install.dir.clone(), documents));
                    self.pob.summary = None;
                }
                self.pob.install = Some(install);
                self.pob.install_error = None;
            }
            Err(e) => {
                self.pob.install = None;
                self.pob.client = None;
                self.pob.summary = None;
                self.pob.install_error = Some(e);
            }
        }
        self.pob_list_builds();
        cx.notify();
    }

    pub fn pob_list_builds(&mut self) {
        let dir = shell::documents().map(|d| pob::builds_dir(&d));
        self.pob.builds = dir.as_deref().map(pob::list_builds).unwrap_or_default();
        self.pob.builds_dir = dir;
    }

    /// The player typed PoB's folder ("" = look for it again).
    pub fn pob_set_dir(&mut self, dir: &str, cx: &mut Context<Self>) {
        let dir = dir.trim().trim_matches('"');
        self.config.pob.dir = (!dir.is_empty()).then(|| PathBuf::from(dir));
        self.config_changed(cx);
        self.pob_find(cx);
        if self.pob.install.is_some()
            && self.pob.summary.is_none()
            && let Some(path) = self.config.pob.build.clone()
        {
            self.pob_load_file(path, cx);
        }
    }

    /// Loads a build file (again). The main skill and sets picked are kept for the same build, reset for another.
    pub fn pob_load_file(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let modified = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        let xml = match std::fs::read_to_string(&path) {
            Ok(xml) => xml,
            Err(e) => {
                self.pob.error = Some(tr!("Could not read the build: {}", e));
                cx.notify();
                return;
            }
        };
        let again = self.config.pob.build.as_ref() == Some(&path) && self.pob.summary.is_some();
        if self.config.pob.build.as_ref() != Some(&path) {
            let boss = self.config.pob.selection.boss;
            self.config.pob.selection = Selection { boss, ..Default::default() };
            self.config.pob.upgrade_focus.clear();
        }
        self.config.pob.build = Some(path);
        self.config_changed(cx);
        self.pob.character_hash = pob_account::build_character(&xml);
        self.pob.build_modified = modified;
        self.pob.build_saved = None;
        self.pob_load(xml, name, again, cx);
    }

    /// The build file saved again by PoB (after importing the character, or any change): loaded again, a couple
    /// of seconds later.
    pub(crate) fn pob_watch(&mut self, now: Instant, cx: &mut Context<Self>) {
        if self.pob.summary.is_none() || self.pob.busy || self.pob.watched_at.is_some_and(|t| now - t < WATCH_EVERY) {
            return;
        }
        self.pob.watched_at = Some(now);
        let Some(path) = self.config.pob.build.clone() else { return };
        let Ok(modified) = std::fs::metadata(&path).and_then(|m| m.modified()) else { return };
        if self.pob.build_modified.is_none_or(|m| m == modified) {
            self.pob.build_saved = None;
            return;
        }
        if self.pob.build_saved == Some(modified) {
            log::info!("Path of Building saved the build again: loading it");
            self.pob_load_file(path, cx);
        } else {
            self.pob.build_saved = Some(modified);
        }
    }

    /// Loads a build from a code exported by PoB.
    pub fn pob_load_code(&mut self, code: &str, cx: &mut Context<Self>) {
        self.pob_load_code_as(code, tr!("Imported build").to_string(), cx);
    }

    /// Loads a build code under a name of its own (a guide's).
    pub fn pob_load_code_as(&mut self, code: &str, name: String, cx: &mut Context<Self>) {
        match code_xml(code) {
            Ok(xml) => {
                let boss = self.config.pob.selection.boss;
                self.config.pob.selection = Selection { boss, ..Default::default() };
                self.config.pob.upgrade_focus.clear();
                self.config.pob.build = None;
                self.config_changed(cx);
                self.pob.character_hash = pob_account::build_character(&xml);
                self.pob.build_modified = None;
                self.pob_load(xml, name, false, cx);
            }
            Err(e) => {
                self.pob.error = Some(e);
                cx.notify();
            }
        }
    }

    /// Loads a build; `again` when it is the build shown, saved again: its numbers stay until the new ones come,
    /// and the item compared and the upgrades found are compared again.
    fn pob_load(&mut self, xml: String, name: String, again: bool, cx: &mut Context<Self>) {
        let Some(client) = self.pob.client.clone() else { return };
        self.pob.generation += 1;
        let generation = self.pob.generation;
        self.pob.build_name = Some(name.clone());
        // The worker loads the build's own gems, passives and items.
        self.pob_skills_reset();
        self.pob_tree_reset();
        self.pob_items_reset();
        if again {
            if let Some(text) = self.pob.compare.is_some().then(|| self.pob.compare_item.clone()).flatten() {
                self.pob.pending_compare = Some((text, Target::Page));
            }
        } else {
            self.pob.summary = None;
            self.pob.compare = None;
            self.pob.compare_item = None;
            self.pob_upgrades_reset();
        }
        self.pob.error = None;
        self.pob.busy = true;
        if let Some(pick) = self.pob.next_pick.take() {
            self.config.pob.selection.merge(&pick);
            self.config_changed(cx);
        }
        let selection = self.config.pob.selection.clone();
        cx.spawn(async move |this, cx| {
            let mut answer = client.get::<Summary>(Request::Load { xml, name, boss: selection.boss }).await;
            // The main skill and sets picked last time for this build.
            let rest = Selection { boss: None, ..selection };
            if answer.is_ok() && rest != Selection::default() {
                answer = client.get::<Summary>(Request::Set(rest)).await.or(answer);
            }
            let _ = this.update(cx, |s, cx| s.pob_answer(generation, answer, cx));
        })
        .detach();
        cx.notify();
    }

    /// The player picked a main skill, a set or the boss kind.
    pub fn pob_select(&mut self, pick: Selection, cx: &mut Context<Self>) {
        let Some(client) = self.pob.client.clone() else { return };
        if self.pob.summary.is_none() {
            return;
        }
        self.config.pob.selection.merge(&pick);
        self.config_changed(cx);
        // Another skill set or tree: the worker drops the gems or passives changed.
        if pick.loadout.is_some() || pick.skill_set.is_some() {
            self.pob_skills_reset();
        }
        if pick.loadout.is_some() || pick.spec.is_some() {
            self.pob_tree_reset();
        }
        if pick.loadout.is_some() || pick.item_set.is_some() {
            self.pob_items_reset();
        }
        self.pob.generation += 1;
        let generation = self.pob.generation;
        self.pob.busy = true;
        // The item compared was calculated against the old picks: compare it again.
        let item = self.pob.compare.is_some().then(|| self.pob.compare_item.clone()).flatten();
        cx.spawn(async move |this, cx| {
            let answer = client.get::<Summary>(Request::Set(pick)).await;
            let _ = this.update(cx, |s, cx| {
                s.pob_answer(generation, answer, cx);
                if let Some(text) = item {
                    s.pob_compare_text(text, cx);
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn pob_answer(&mut self, generation: u64, answer: Result<Summary, String>, cx: &mut Context<Self>) {
        if generation != self.pob.generation {
            return;
        }
        self.pob.busy = false;
        match answer {
            Ok(summary) => {
                let count = self.pob_changes().0;
                self.pob.change_before = match &self.pob.summary {
                    Some(old) if count != self.pob.answered_changes && count > 0 => {
                        Some((old.boss.clone(), old.map.clone()))
                    }
                    _ => None,
                };
                self.pob.answered_changes = count;
                self.pob.summary = Some(summary);
                self.pob.error = None;
                self.pob_upgrades_recompare(cx);
                self.pob_skills_recalculated(cx);
                self.pob_tree_recalculated(cx);
                if let Some((text, target)) = self.pob.pending_compare.take() {
                    self.pob_compare(text, target, cx);
                }
            }
            Err(e) => {
                self.pob.error = Some(e);
                self.pob.upgrades.waiting = false;
            }
        }
        // Passive changes made while PoB calculated go now.
        if self.pob.tree.waiting {
            self.pob_tree_push(cx);
        }
        cx.notify();
    }

    /// Compares the item on the clipboard (copied in game with Ctrl+C) with the build.
    pub fn pob_compare_clipboard(&mut self, cx: &mut Context<Self>) {
        self.pob.compare_crafted = false;
        match crate::win32::clipboard::read_text().filter(|t| pover_core::item::looks_like_item(t)) {
            Some(text) => self.pob_compare_text(text, cx),
            None => {
                self.pob.compare_item = None;
                self.pob.compare =
                    Some(Err(tr!("No item on the clipboard: hover one in game and press Ctrl+C").to_string()));
                cx.notify();
            }
        }
    }

    /// Compares an item's text with the build on the Build page. Items copied on a Portuguese client are read in
    /// English first.
    pub fn pob_compare_text(&mut self, text: String, cx: &mut Context<Self>) {
        self.pob_compare(text, Target::Page, cx);
    }

    /// An item made on the Crafting page (its text as PoB keeps items), compared with the build on the Build page:
    /// PoB is started and the build loaded if need be, and the comparison waits for it.
    pub fn pob_compare_crafted(&mut self, text: String, cx: &mut Context<Self>) {
        self.pob_open(cx);
        self.pob.compare = None;
        self.pob.compare_item = None;
        self.pob.compare_crafted = true;
        self.pob_compare(text, Target::Page, cx);
    }

    /// An item copied in game, in English, shown in the item popup: compared with the build when the player has
    /// one (PoB is started and the build loaded if need be).
    pub fn pob_popup_compare(&mut self, item_class: &str, raw: &str, cx: &mut Context<Self>) {
        self.pob.popup = None;
        if self.config.pob.no_popup || !pob::is_equipment(item_class) {
            return;
        }
        if self.pob.summary.is_none() && !self.pob.busy {
            if self.config.pob.build.is_none() {
                return;
            }
            self.pob_open(cx);
        }
        if self.pob.client.is_none() {
            return;
        }
        self.pob.popup = Some((raw.to_string(), None));
        self.pob_compare(raw.to_string(), Target::Popup, cx);
    }

    fn pob_compare(&mut self, text: String, target: Target, cx: &mut Context<Self>) {
        let Some(client) = self.pob.client.clone() else { return };
        if self.pob.summary.is_none() || self.pob.busy {
            // Compared once the build is calculated.
            self.pob.pending_compare = Some((text, target));
            return;
        }
        let english = if item_lang::is_pt_item(&text) {
            match self.translate_pt(&text, cx) {
                Some(en) => en,
                None => {
                    if target == Target::Page {
                        self.pob.compare =
                            Some(Err(tr!("Reading the Portuguese item… try again in a moment").to_string()));
                    }
                    cx.notify();
                    return;
                }
            }
        } else {
            text.clone()
        };
        let generation = self.pob.generation;
        if target == Target::Page {
            self.pob.compare_item = Some(text.clone());
            self.pob.comparing = true;
        }
        cx.spawn(async move |this, cx| {
            let answer = client.get::<Compare>(Request::Compare { item: english, slot: None }).await;
            let _ = this.update(cx, |s, cx| {
                if generation != s.pob.generation {
                    return;
                }
                match target {
                    Target::Page => {
                        s.pob.comparing = false;
                        s.pob.compare = Some(answer);
                    }
                    // Only while the popup still shows that item.
                    Target::Popup => {
                        if let Some((raw, result)) = &mut s.pob.popup
                            && *raw == text
                        {
                            *result = Some(answer);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// The item popup's comparison, opened on the Build page.
    pub fn pob_popup_to_page(&mut self) {
        if let Some((raw, Some(result))) = self.pob.popup.clone() {
            self.pob.compare_crafted = false;
            self.pob.compare_item = Some(raw);
            self.pob.compare = Some(result);
        }
    }
}
