//! Build guides: a build split into steps (the author's trees, skill sets and item sets in a Path of Building build,
//! or the steps of a Maxroll planner), each with the level it starts at, its skill gems, its passive tree and its
//! gear, and the author's notes. A guide is imported from a link or a code ([`link`]) and followed by the
//! character's level: the step shown is the last one whose level has been reached.
//!
//! Not to be confused with [`crate::guide`], the campaign guide.

pub mod link;
pub mod maxroll;
pub mod notes;
pub mod pob_data;
pub mod pob_xml;

use std::collections::{BTreeMap, HashSet};
use std::io::Read;
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::data::{BonusCategory, GameData};

/// Serde: a zero is left out of the file.
fn is_zero(v: &u64) -> bool {
    *v == 0
}

/// How this version reads a guide: 1, trees with their weapon set passives ([`StepTree::weapon_sets`]). A guide saved
/// by an older one is read again from its code or file when loaded ([`take_weapon_sets`]).
pub const FORMAT: u64 = 1;

/// Where a guide came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Site {
    /// A Path of Building code pasted.
    Code,
    /// A build in Path of Building's builds folder.
    PobFile,
    Pobbin,
    Ninja,
    Maxroll,
    Poe2db,
    Pastebin,
    Rentry,
    Mobalytics,
}

impl Site {
    /// The site's name as it writes it.
    pub fn label(self) -> &'static str {
        match self {
            Site::Code => "Path of Building",
            Site::PobFile => "Path of Building",
            Site::Pobbin => "pobb.in",
            Site::Ninja => "poe.ninja",
            Site::Maxroll => "Maxroll",
            Site::Poe2db => "poe2db",
            Site::Pastebin => "Pastebin",
            Site::Rentry => "Rentry",
            Site::Mobalytics => "Mobalytics",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    pub site: Site,
    /// The link it was imported from (Update fetches it again); `None` for a pasted code.
    #[serde(default)]
    pub link: Option<String>,
    /// The build file it was read from (a build of the player's own).
    #[serde(default)]
    pub file: Option<String>,
    /// The Path of Building code it was read from, for Open in Build.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Guide {
    /// Its file's name in Pover's guides folder.
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub class: Option<String>,
    #[serde(default)]
    pub ascendancy: Option<String>,
    pub source: Source,
    /// When it was imported or last updated (ms since 1970).
    pub imported_ms: u64,
    /// When it was last checked for a new version (0 never), changed or not.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub checked_ms: u64,
    /// The build's notes as the author wrote them (Path of Building's colour codes kept).
    #[serde(default)]
    pub notes: String,
    pub steps: Vec<Step>,
    /// The [`FORMAT`] it was read in (0: before weapon set passives were kept).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub format: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Step {
    pub title: String,
    /// The part of the guide it belongs to ("Leveling", "Endgame": a planner's profiles); empty when there is one.
    #[serde(default)]
    pub group: String,
    /// The level it starts at, from the guide or its title.
    #[serde(default)]
    pub level: Option<u32>,
    /// The level the player set for it (kept when the guide is updated).
    #[serde(default)]
    pub level_set: Option<u32>,
    #[serde(default)]
    pub skills: Vec<SkillGroup>,
    #[serde(default)]
    pub tree: Option<StepTree>,
    #[serde(default)]
    pub items: Vec<StepItem>,
    /// The step's own notes (a planner's notes for it).
    #[serde(default)]
    pub notes: String,
    /// The step's sets in the Path of Building build it came from (Open in Build picks them).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pob_sets: Option<PobSets>,
}

/// A step's sets in a Path of Building build: its passive tree (from 1, in the build's order), skill set and item set
/// (their ids), as Path of Building picks them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PobSets {
    #[serde(default)]
    pub spec: Option<u32>,
    #[serde(default)]
    pub skill_set: Option<u32>,
    #[serde(default)]
    pub item_set: Option<u32>,
}

impl Step {
    /// The level it starts at: the player's, else the guide's.
    pub fn start(&self) -> Option<u32> {
        self.level_set.or(self.level)
    }

    /// Every gem name in the step (enabled groups and gems).
    pub fn gem_names(&self) -> HashSet<&str> {
        self.skills
            .iter()
            .filter(|g| g.enabled)
            .flat_map(|g| g.gems.iter().filter(|x| x.enabled))
            .map(|g| g.name.as_str())
            .collect()
    }
}

/// A skill and its supports (a Path of Building socket group).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillGroup {
    #[serde(default)]
    pub label: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    pub gems: Vec<StepGem>,
}

impl SkillGroup {
    pub fn skills(&self) -> impl Iterator<Item = &StepGem> {
        self.gems.iter().filter(|g| !g.support)
    }

    pub fn supports(&self) -> impl Iterator<Item = &StepGem> {
        self.gems.iter().filter(|g| g.support)
    }
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StepGem {
    pub name: String,
    #[serde(default)]
    pub support: bool,
    #[serde(default)]
    pub level: u32,
    #[serde(default)]
    pub quality: u32,
    #[serde(default = "yes")]
    pub enabled: bool,
}

/// The step's passive tree: the passives taken (Path of Building's node ids).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StepTree {
    /// Path of Building's tree version ("0_3"); empty when the source doesn't say.
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub class_id: u32,
    #[serde(default)]
    pub ascendancy_id: u32,
    /// The ascendancy by the game's id for it ("Ranger1"), when the source names it that way (a planner).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub ascendancy: String,
    pub nodes: Vec<u32>,
    /// The passives among `nodes` taken with a weapon set's points (Path of Building's `<WeaponSet1>`,
    /// `<WeaponSet2>`...): node id → the set, 1 to 3. The others take the tree's.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub weapon_sets: BTreeMap<u32, u8>,
}

impl StepTree {
    /// The points passive `id` takes: 0 the tree's, 1 to 3 a weapon set's.
    pub fn set_of(&self, id: u32) -> u8 {
        self.weapon_sets.get(&id).copied().unwrap_or(0)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Rarity {
    #[default]
    Normal,
    Magic,
    Rare,
    Unique,
}

impl Rarity {
    pub fn parse(text: &str) -> Self {
        match text.trim().to_ascii_lowercase().as_str() {
            "magic" => Rarity::Magic,
            "rare" => Rarity::Rare,
            "unique" | "relic" => Rarity::Unique,
            _ => Rarity::Normal,
        }
    }
}

/// An item of the step, in a Path of Building slot ("Weapon 1", "Body Armour", "Ring 2", "Flask 1", "Charm 1").
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StepItem {
    pub slot: String,
    pub rarity: Rarity,
    /// Empty for an item without a name of its own (a normal or magic item, an unnamed rare of a planner).
    #[serde(default)]
    pub name: String,
    /// Empty when the source doesn't say (a planner's rares).
    #[serde(default)]
    pub base: String,
    #[serde(default)]
    pub implicits: Vec<String>,
    #[serde(default)]
    pub mods: Vec<String>,
    /// The item as Path of Building writes it, when it came from a build.
    #[serde(default)]
    pub text: String,
}

impl StepItem {
    /// Same item as `other` (the step keeps it).
    pub fn same(&self, other: &StepItem) -> bool {
        self.rarity == other.rarity
            && self.name == other.name
            && self.base == other.base
            && self.implicits == other.implicits
            && self.mods == other.mods
    }

    /// The item as text to paste (in Path of Building, or anywhere): Path of Building's own when it came from a
    /// build, else written the same way.
    pub fn to_text(&self) -> String {
        if !self.text.trim().is_empty() {
            return self.text.trim().to_string();
        }
        let rarity = match self.rarity {
            Rarity::Normal => "NORMAL",
            Rarity::Magic => "MAGIC",
            Rarity::Rare => "RARE",
            Rarity::Unique => "UNIQUE",
        };
        let mut lines = vec![format!("Rarity: {rarity}")];
        lines.extend([&self.name, &self.base].into_iter().filter(|t| !t.is_empty()).cloned());
        lines.push(format!("Implicits: {}", self.implicits.len()));
        lines.extend(self.implicits.iter().cloned());
        lines.extend(self.mods.iter().cloned());
        lines.join("\n")
    }
}

/// The game's stash search (Ctrl+F) for gems by name, as many as fit in its 250 characters, and how many did.
pub fn gem_search(names: &[String]) -> (String, usize) {
    const LIMIT: usize = 250;
    let mut parts: Vec<String> = Vec::new();
    for name in names {
        // Letters, digits, spaces and apostrophes as they are; anything else matches any character.
        let part: String = name
            .to_lowercase()
            .chars()
            .map(|c| if c.is_alphanumeric() || c == ' ' || c == '\'' { c } else { '.' })
            .collect();
        let len = parts.iter().map(|p| p.chars().count() + 1).sum::<usize>() + part.chars().count() + 1;
        if part.trim().is_empty() || len > LIMIT {
            continue;
        }
        parts.push(part);
    }
    let n = parts.len();
    if n == 0 { (String::new(), 0) } else { (format!("\"{}\"", parts.join("|")), n) }
}

/// What a step changes from the one before it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Changes {
    /// Gems it adds, and the ones it no longer has (by name, in the step's order).
    pub new_gems: Vec<String>,
    pub gone_gems: Vec<String>,
    /// Passives it takes, and the ones it refunds.
    pub new_nodes: Vec<u32>,
    pub gone_nodes: Vec<u32>,
    /// The slots whose item changes (or that get one).
    pub items: Vec<String>,
}

/// What `step` changes from `before` (the step before it; `None` for the first one, where everything is new).
pub fn changes(before: Option<&Step>, step: &Step) -> Changes {
    let empty = Step::default();
    let before = before.unwrap_or(&empty);
    let had = before.gem_names();
    let has = step.gem_names();
    let mut out = Changes::default();
    let mut seen = HashSet::new();
    for g in step.skills.iter().filter(|g| g.enabled).flat_map(|g| &g.gems).filter(|g| g.enabled) {
        if !had.contains(g.name.as_str()) && seen.insert(g.name.as_str()) {
            out.new_gems.push(g.name.clone());
        }
    }
    let mut seen = HashSet::new();
    for g in before.skills.iter().filter(|g| g.enabled).flat_map(|g| &g.gems).filter(|g| g.enabled) {
        if !has.contains(g.name.as_str()) && seen.insert(g.name.as_str()) {
            out.gone_gems.push(g.name.clone());
        }
    }
    let old: HashSet<u32> = before.tree.iter().flat_map(|t| t.nodes.iter().copied()).collect();
    let new: HashSet<u32> = step.tree.iter().flat_map(|t| t.nodes.iter().copied()).collect();
    out.new_nodes = step.tree.iter().flat_map(|t| t.nodes.iter().copied()).filter(|n| !old.contains(n)).collect();
    out.gone_nodes = before.tree.iter().flat_map(|t| t.nodes.iter().copied()).filter(|n| !new.contains(n)).collect();
    for item in &step.items {
        let kept = before.items.iter().any(|b| b.slot == item.slot && b.same(item));
        if !kept {
            out.items.push(item.slot.clone());
        }
    }
    out
}

/// The step to follow at `level`: the one with the highest start reached (the first of those that start together).
/// Steps without a level are skipped. `None` when no step has started yet.
pub fn current_step(steps: &[Step], level: u32) -> Option<usize> {
    let mut best: Option<(usize, u32)> = None;
    for (i, s) in steps.iter().enumerate() {
        let Some(start) = s.start() else { continue };
        if start <= level && best.is_none_or(|(_, b)| start > b) {
            best = Some((i, start));
        }
    }
    best.map(|(i, _)| i)
}

/// Whether step `i` is behind the player at step `now`: it starts before `now` does (or with it, listed before it).
/// A step without a level never is.
pub fn step_done(steps: &[Step], i: usize, now: usize) -> bool {
    match (steps.get(i).and_then(Step::start), steps.get(now).and_then(Step::start)) {
        (Some(a), Some(b)) => i != now && (a < b || (a == b && i < now)),
        _ => false,
    }
}

/// The step after `index` that starts later (the next one to come at a higher level).
pub fn next_step(steps: &[Step], index: usize) -> Option<usize> {
    let from = steps.get(index)?.start()?;
    steps
        .iter()
        .enumerate()
        .filter(|(_, s)| s.start().is_some_and(|l| l > from))
        .min_by_key(|(i, s)| (s.start(), *i))
        .map(|(i, _)| i)
}

/// The last level the author's title gives a step ("Act 4 (lvl 36-47)": 47), when it is past its start.
pub fn title_end(step: &Step) -> Option<u32> {
    RE_RANGE
        .captures(&step.title)
        .and_then(|c| c.get(2)?.as_str().parse::<u32>().ok())
        .filter(|&end| end <= 100 && step.start().is_some_and(|s| end > s))
}

/// The last level of step `index`: one below the next step's start.
pub fn step_end(steps: &[Step], index: usize) -> Option<u32> {
    next_step(steps, index).and_then(|n| steps[n].start()).map(|l| l.saturating_sub(1))
}

// -------------------------------------------------------------------- levels from titles

/// A step's title as shown next to its level range: without a level range in brackets that repeats it ("Act 4
/// (lvl 36-47)" → "Act 4"). The title as it is when nothing else is left.
pub fn short_title(title: &str) -> String {
    let short = RE_TITLE_RANGE.replace_all(title, "");
    let short = short.trim();
    if short.is_empty() { title.to_string() } else { short.to_string() }
}

static RE_TITLE_RANGE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\s*[(\[]\s*(?:level|lvl|lv|nível|nivel)?\.?\s*\d{1,3}\s*(?:(?:-|–|—|to|a|até)\s*\d{1,3}|\+)?\s*[)\]]",
    )
    .unwrap()
});
static RE_RANGE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(?:^|[^\d.])(\d{1,3})\s*(?:-|–|—|to|a|até)\s*(\d{1,3})(?:$|[^\d%])").unwrap());
static RE_LABELED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b(?:level|lvl|lv|nível|nivel)\.?\s*(\d{1,3})\b").unwrap());
static RE_PLUS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:^|[^\d])(\d{1,3})\s*\+").unwrap());
static RE_UP_TO: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:up\s*to|until|till|before|até|<)\s*(?:level|lvl|lv|nível)?\.?\s*(\d{1,3})\b").unwrap()
});
static RE_ACT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:acts?|ato|atos)\s*(\d)\b").unwrap());
static RE_MAPS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b(?:maps|mapping|map|endgame|end\s*game|atlas|mapas)\b").unwrap());

/// The first level of maps, for steps named after them ("Early maps", "Endgame").
pub const MAPS_LEVEL: u32 = 65;

/// What a step's title says of its levels: where it starts, or only where it ends ("up to 30").
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TitleLevel {
    pub start: Option<u32>,
    pub end: Option<u32>,
}

/// The levels a step's title gives: "24-35", "Level 24", "lv24", "65+", "up to 30", "Act 3" (the act's first area
/// level), "Early maps" ([`MAPS_LEVEL`]).
pub fn title_level(title: &str, data: &GameData) -> TitleLevel {
    let ok = |n: u32| (1..=100).contains(&n);
    let num = |c: &regex::Captures, i: usize| c.get(i).and_then(|m| m.as_str().parse::<u32>().ok());
    if let Some(c) = RE_RANGE.captures(title)
        && let (Some(a), Some(b)) = (num(&c, 1), num(&c, 2))
        && ok(a)
        && ok(b)
        && a < b
        // "Act 2-3" names acts.
        && !RE_ACT.find_iter(title).any(|m| m.end() == c.get(1).map_or(0, |g| g.end()))
    {
        return TitleLevel { start: Some(a), end: Some(b) };
    }
    if let Some(c) = RE_LABELED.captures(title)
        && let Some(a) = num(&c, 1).filter(|&a| ok(a))
    {
        return TitleLevel { start: Some(a), end: None };
    }
    if let Some(c) = RE_UP_TO.captures(title)
        && let Some(b) = num(&c, 1).filter(|&b| ok(b))
    {
        return TitleLevel { start: None, end: Some(b) };
    }
    if let Some(c) = RE_PLUS.captures(title)
        && let Some(a) = num(&c, 1).filter(|&a| ok(a))
    {
        return TitleLevel { start: Some(a), end: None };
    }
    if let Some(c) = RE_ACT.captures(title)
        && let Some(act) = num(&c, 1)
        && let Some(level) = act_level(act, data)
    {
        return TitleLevel { start: Some(level), end: None };
    }
    if RE_MAPS.is_match(title) {
        return TitleLevel { start: Some(MAPS_LEVEL), end: None };
    }
    TitleLevel::default()
}

/// The level an act starts at: its lowest area level (1 for Act 1). `None` for an act the game data doesn't have.
pub fn act_level(act: u32, data: &GameData) -> Option<u32> {
    if act == 1 {
        return Some(1);
    }
    data.areas.iter().filter(|a| a.act == act && !a.town).filter_map(|a| a.level_min).map(|l| l.round() as u32).min()
}

/// The act a title names when the game data doesn't have it yet ("Act 5" before the data has Acts 5–6).
fn unknown_act(title: &str, data: &GameData) -> Option<u32> {
    RE_ACT.captures(title).and_then(|c| c.get(1)?.as_str().parse().ok()).filter(|&act| act_level(act, data).is_none())
}

/// Gives every step without a level from its source one from its title, else the level after the step before
/// ended ("up to 30" ends at 30). The first step starts at 1 when nothing says otherwise. A step named after an act
/// the game data doesn't have yet gets none: its level is unknown, not the next one.
pub fn fill_levels(steps: &mut [Step], data: &GameData) {
    let mut prev_end: Option<u32> = None;
    for (i, step) in steps.iter_mut().enumerate() {
        let t = title_level(&step.title, data);
        if step.level.is_none() {
            step.level = match t.start {
                Some(l) => Some(l),
                None if unknown_act(&step.title, data).is_some() => None,
                None => prev_end.map(|e| e + 1).or((i == 0).then_some(1)),
            };
        }
        prev_end = t.end;
    }
}

/// Puts the steps in the order of their levels, as an author may have saved "Act 5" before "Act 1": by a step's
/// level (the player's, the guide's, else its title's), a step named after an act the game data doesn't have yet
/// after the acts it has, and a step with nothing to go by after the step before it. Steps that start together keep
/// their order. A guide in parts (a planner's profiles) is left as it is.
pub fn order_steps(steps: &mut [Step], data: &GameData) {
    if steps.iter().any(|s| s.group != steps[0].group) {
        return;
    }
    // The highest level of the acts the data has: the acts it doesn't have come after it, in their order.
    let known = data.areas.iter().filter(|a| !a.town).filter_map(|a| a.level_max.or(a.level_min)).fold(0., f32::max);
    let mut keys = Vec::with_capacity(steps.len());
    let mut prev = 0.;
    for s in steps.iter() {
        let key = s
            .start()
            .or_else(|| title_level(&s.title, data).start)
            .map(|l| l as f32)
            .or_else(|| unknown_act(&s.title, data).map(|act| known + act as f32 / 100.))
            .unwrap_or(prev);
        keys.push(key);
        prev = key;
    }
    let mut order: Vec<usize> = (0..steps.len()).collect();
    order.sort_by(|&a, &b| keys[a].total_cmp(&keys[b]));
    let sorted: Vec<Step> = order.iter().map(|&i| steps[i].clone()).collect();
    steps.clone_from_slice(&sorted);
}

/// A saved guide brought up to date with the game data and these rules: a step's level comes from its title (and
/// the steps around it) only, so it's worked out again, as when the guide is read (a title naming an act the data
/// didn't have when it was imported now gets its level), with the steps in the order of their levels. The levels the
/// player set are kept.
pub fn refresh_levels(steps: &mut [Step], data: &GameData) {
    for s in steps.iter_mut() {
        s.level = None;
    }
    order_steps(steps, data);
    fill_levels(steps, data);
}

/// Keeps the levels the player set in `old` on the steps of `new` with the same title (and group).
pub fn keep_levels(new: &mut [Step], old: &[Step]) {
    for step in new.iter_mut() {
        if let Some(o) = old.iter().find(|o| o.title == step.title && o.group == step.group) {
            step.level_set = o.level_set;
        }
    }
}

/// What a new version of a guide changes: the steps (by title) whose gems, tree, items, notes or level changed, the
/// steps it adds and the ones it no longer has, and whether the build's notes changed.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GuideChanges {
    pub changed: Vec<String>,
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub notes: bool,
}

impl GuideChanges {
    pub fn is_empty(&self) -> bool {
        self.changed.is_empty() && self.added.is_empty() && self.removed.is_empty() && !self.notes
    }
}

/// What `new` (the steps and notes read again) changes from `old`. The levels the player set, and where the steps sit
/// in a Path of Building build, are not changes.
/// Weapon set passives from `fresh`, the same build read again, onto `steps` read before trees kept them: each step's
/// tree takes those of the step with its title and group, when both trees have the same passives. True when any did.
pub fn take_weapon_sets(steps: &mut [Step], fresh: &[Step]) -> bool {
    let mut took = false;
    for step in steps.iter_mut() {
        let Some(tree) = step.tree.as_mut() else { continue };
        let same = fresh.iter().find(|f| f.title == step.title && f.group == step.group).and_then(|f| f.tree.as_ref());
        if let Some(f) = same.filter(|f| f.nodes == tree.nodes && !f.weapon_sets.is_empty()) {
            tree.weapon_sets = f.weapon_sets.clone();
            took = true;
        }
    }
    took
}

pub fn compare(old: &[Step], old_notes: &str, new: &[Step], new_notes: &str) -> GuideChanges {
    let plain = |s: &Step| Step { level_set: None, pob_sets: None, ..s.clone() };
    let same_step = |a: &Step, b: &Step| a.title == b.title && a.group == b.group;
    let mut out = GuideChanges { notes: old_notes.trim() != new_notes.trim(), ..Default::default() };
    let mut matched = vec![false; old.len()];
    for step in new {
        let found = old.iter().enumerate().position(|(k, o)| !matched[k] && same_step(o, step));
        match found {
            Some(k) => {
                matched[k] = true;
                if plain(&old[k]) != plain(step) {
                    out.changed.push(step.title.clone());
                }
            }
            None => out.added.push(step.title.clone()),
        }
    }
    out.removed = old.iter().zip(&matched).filter(|(_, m)| !**m).map(|(o, _)| o.title.clone()).collect();
    out
}

// -------------------------------------------------------------------- pairing the author's sets

/// The text a title is matched on: lowercase letters and digits.
fn key(title: &str) -> String {
    title.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// Pairs lists of titled sets into steps: the longest list drives (the first of the longest), and each step takes
/// from the other lists the set with the same title, else the last one whose title level has been reached, else
/// the one at its place (or the last). A list of one set gives it to every step. Returns, for each step, its title
/// and the index taken from each list (`None` for an empty list).
pub fn pair(lists: &[Vec<String>], data: &GameData) -> Vec<(String, Vec<Option<usize>>)> {
    let Some(driver) = (0..lists.len()).max_by_key(|&i| (lists[i].len(), std::cmp::Reverse(i))) else {
        return Vec::new();
    };
    let count = lists[driver].len().max(1);
    let level = |t: &str| title_level(t, data).start;
    (0..count)
        .map(|i| {
            let title = lists[driver].get(i).cloned().unwrap_or_default();
            let picks = lists
                .iter()
                .enumerate()
                .map(|(l, list)| {
                    if list.is_empty() {
                        return None;
                    }
                    if l == driver {
                        return Some(i);
                    }
                    if list.len() == 1 {
                        return Some(0);
                    }
                    let k = key(&title);
                    if !k.is_empty()
                        && let Some(j) = list.iter().position(|t| key(t) == k)
                    {
                        return Some(j);
                    }
                    if let Some(at) = level(&title) {
                        let reached = list
                            .iter()
                            .enumerate()
                            .filter_map(|(j, t)| level(t).map(|l| (j, l)))
                            .filter(|&(_, l)| l <= at)
                            .max_by_key(|&(j, l)| (l, std::cmp::Reverse(j)));
                        if let Some((j, _)) = reached {
                            return Some(j);
                        }
                    }
                    Some(i.min(list.len() - 1))
                })
                .collect();
            (title, picks)
        })
        .collect()
}

// -------------------------------------------------------------------- passive points by level

/// Passive points a character has at `level`: one per level after the first, and the campaign's quest points
/// whose area is at or below that level.
pub fn passive_points(level: u32, data: &GameData) -> u32 {
    let quests: u32 = data
        .bonuses
        .iter()
        .filter(|b| b.cat == BonusCategory::Passive)
        .filter(|b| {
            let area_level = b.area.as_deref().and_then(|a| data.area(a)).and_then(|a| a.level_min);
            area_level.is_some_and(|l| l.round() as u32 <= level)
        })
        .filter_map(|b| b.value)
        .sum();
    level.saturating_sub(1) + quests
}

// -------------------------------------------------------------------- build codes

/// The build XML in a Path of Building code (base64 of zlib). `None` when it isn't one.
pub fn code_xml(code: &str) -> Option<String> {
    let bytes = crate::pob::code_bytes(code)?;
    let mut xml = String::new();
    flate2::read::ZlibDecoder::new(&bytes[..]).read_to_string(&mut xml).ok()?;
    xml.contains("<PathOfBuilding").then_some(xml)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_titles_drop_a_repeated_range() {
        assert_eq!(short_title("Act 4 (lvl 36-47)"), "Act 4");
        assert_eq!(short_title("Early maps [65+]"), "Early maps");
        assert_eq!(short_title("Leveling (Level 1 – 12)"), "Leveling");
        assert_eq!(short_title("Act 2 (Deshar)"), "Act 2 (Deshar)");
        assert_eq!(short_title("(lvl 1-10)"), "(lvl 1-10)");
    }

    fn data() -> &'static GameData {
        GameData::get(crate::i18n::Lang::En)
    }

    #[test]
    fn gem_searches_fit_the_game() {
        let names = vec!["Chain I".to_string(), "Wind Serpent's Fury".into(), "Herald of Ice (Old)".into()];
        assert_eq!(gem_search(&names), ("\"chain i|wind serpent's fury|herald of ice .old.\"".into(), 3));
        assert_eq!(gem_search(&[]), (String::new(), 0));
        // Only what fits in 250 characters.
        let many: Vec<String> = (0..40).map(|i| format!("Some long gem name {i}")).collect();
        let (text, n) = gem_search(&many);
        assert!(text.chars().count() <= 250 && n < 40 && n > 5, "{n} {}", text.len());
    }

    #[test]
    fn items_written_as_text() {
        let item = StepItem {
            slot: "Body Armour".into(),
            rarity: Rarity::Rare,
            name: "Dread Shroud".into(),
            base: "Quilted Vest".into(),
            implicits: vec![],
            mods: vec!["+64 to maximum Life".into()],
            text: String::new(),
        };
        assert_eq!(item.to_text(), "Rarity: RARE\nDread Shroud\nQuilted Vest\nImplicits: 0\n+64 to maximum Life");
        let own = StepItem { text: "  Rarity: MAGIC\nRing  ".into(), ..item };
        assert_eq!(own.to_text(), "Rarity: MAGIC\nRing");
    }

    fn step(title: &str) -> Step {
        Step { title: title.into(), ..Default::default() }
    }

    #[test]
    fn levels_from_titles() {
        let d = data();
        let lv = |t: &str| title_level(t, d);
        assert_eq!(lv("Level 24-35"), TitleLevel { start: Some(24), end: Some(35) });
        assert_eq!(lv("24 to 35"), TitleLevel { start: Some(24), end: Some(35) });
        assert_eq!(lv("lv24 Act 3").start, Some(24));
        assert_eq!(lv("Lvl. 12").start, Some(12));
        assert_eq!(lv("65+").start, Some(65));
        assert_eq!(lv("Up to 30"), TitleLevel { start: None, end: Some(30) });
        assert_eq!(lv("Act 1").start, Some(1));
        assert!(lv("Act 2").start.is_some_and(|l| l > 1 && l < 30));
        assert_eq!(lv("Early maps").start, Some(MAPS_LEVEL));
        assert_eq!(lv("Bossing"), TitleLevel::default());
        // "Act 2-3" is acts, not levels 2 to 3.
        assert_eq!(lv("Act 2-3").start, act_level(2, d));
        // A percentage is not a level range.
        assert_eq!(lv("20-30% more damage"), TitleLevel::default());
    }

    #[test]
    fn levels_filled_in_order() {
        let mut steps = vec![step("Campaign start"), step("Up to 30"), step("Next"), step("Bossing"), step("Level 50")];
        steps[3].level = Some(70);
        fill_levels(&mut steps, data());
        let got: Vec<_> = steps.iter().map(|s| s.level).collect();
        assert_eq!(got, [Some(1), None, Some(31), Some(70), Some(50)]);
    }

    #[test]
    fn steps_go_in_the_order_of_their_levels() {
        let d = data();
        let titles = |steps: &[Step]| steps.iter().map(|s| s.title.clone()).collect::<Vec<_>>();
        // Trees saved out of order, as an author may save them; Act 9 is an act the data doesn't have, and Bossing
        // has nothing to go by, so it stays after the step before it.
        let mut steps: Vec<Step> = ["Act 9", "Bossing", "Act 1", "Act 3, 4", "Act 2"].map(step).to_vec();
        order_steps(&mut steps, d);
        fill_levels(&mut steps, d);
        assert_eq!(titles(&steps), ["Act 1", "Act 2", "Act 3, 4", "Act 9", "Bossing"]);
        let levels: Vec<_> = steps.iter().map(|s| s.level).collect();
        assert_eq!(levels, [Some(1), act_level(2, d), act_level(3, d), None, None]);
        // At level 20 the player is at Act 2: Act 1 is behind, the others not, wherever they're listed.
        let now = current_step(&steps, 20).unwrap();
        assert_eq!(steps[now].title, "Act 2");
        let done: Vec<bool> = (0..steps.len()).map(|i| step_done(&steps, i, now)).collect();
        assert_eq!(done, [true, false, false, false, false]);
        // Steps of a guide in parts stay where they are.
        let mut parts: Vec<Step> = ["Act 2", "Act 1"].map(step).to_vec();
        parts[1].group = "Endgame".into();
        order_steps(&mut parts, d);
        assert_eq!(titles(&parts), ["Act 2", "Act 1"]);
    }

    #[test]
    fn acts_five_and_six_have_their_levels() {
        let d = data();
        // 1.0's area levels: Act 2 starts at 16, Act 5 at 54, Act 6 at 61.
        assert_eq!((act_level(2, d), act_level(5, d), act_level(6, d)), (Some(16), Some(54), Some(61)));
        let mut steps: Vec<Step> = ["Act 5, 6", "Act 1"].map(step).to_vec();
        refresh_levels(&mut steps, d);
        assert_eq!((steps[1].title.as_str(), steps[1].level), ("Act 5, 6", Some(54)));
    }

    #[test]
    fn a_saved_guide_takes_the_levels_of_now() {
        let d = data();
        // Saved before: Act 9 given level 1 as the first step, and listed first. The player's level is kept.
        let mut steps: Vec<Step> = ["Act 9", "Act 1", "Act 2"].map(step).to_vec();
        steps[0].level = Some(1);
        steps[1].level = Some(1);
        steps[2].level_set = Some(10);
        refresh_levels(&mut steps, d);
        let got: Vec<_> = steps.iter().map(|s| (s.title.as_str(), s.level, s.level_set)).collect();
        assert_eq!(got, [("Act 1", Some(1), None), ("Act 2", act_level(2, d), Some(10)), ("Act 9", None, None)]);
        // Done goes by level, not by place: a step listed first that starts later isn't behind the player.
        let mut odd: Vec<Step> = ["Late", "Early"].map(step).to_vec();
        odd[0].level = Some(40);
        odd[1].level = Some(1);
        assert!(!step_done(&odd, 0, 1) && step_done(&odd, 1, 0));
        assert!(!step_done(&steps, 2, 0), "a step without a level is never behind");
    }

    #[test]
    fn the_step_of_a_level() {
        let mut steps: Vec<Step> = ["a", "b", "c", "d"].map(step).to_vec();
        steps[0].level = Some(1);
        steps[1].level = Some(12);
        steps[2].level = Some(24);
        steps[3].level_set = Some(65);
        assert_eq!(current_step(&steps, 1), Some(0));
        assert_eq!(current_step(&steps, 23), Some(1));
        assert_eq!(current_step(&steps, 31), Some(2));
        assert_eq!(current_step(&steps, 90), Some(3));
        assert_eq!(next_step(&steps, 2), Some(3));
        assert_eq!(step_end(&steps, 1), Some(23));
        assert_eq!(next_step(&steps, 3), None);
        steps[0].level = Some(5);
        assert_eq!(current_step(&steps, 3), None);
    }

    #[test]
    fn sets_paired_by_title_then_level_then_place() {
        let d = data();
        let s = |v: &[&str]| v.iter().map(|t| t.to_string()).collect::<Vec<_>>();
        let lists = vec![s(&["Act 1", "Act 2", "Act 3", "Act 4"]), s(&["Act 1", "Act 3"]), s(&["Tree"]), vec![]];
        let got = pair(&lists, d);
        let picks: Vec<_> = got.iter().map(|(_, p)| p.clone()).collect();
        assert_eq!(got[2].0, "Act 3");
        assert_eq!(picks[0], [Some(0), Some(0), Some(0), None]);
        // Act 2 has no item set of its own: Act 1's, the last reached.
        assert_eq!(picks[1], [Some(1), Some(0), Some(0), None]);
        assert_eq!(picks[2], [Some(2), Some(1), Some(0), None]);
        assert_eq!(picks[3], [Some(3), Some(1), Some(0), None]);
        // No titles to go by: by place.
        let lists = vec![s(&["a", "b"]), s(&["x", "y", "z"])];
        let got = pair(&lists, d);
        assert_eq!(got.len(), 3);
        assert_eq!(got[2].1, [Some(1), Some(2)]);
    }

    #[test]
    fn what_a_step_changes() {
        let gem = |n: &str, support: bool| StepGem { name: n.into(), support, level: 1, quality: 0, enabled: true };
        let group = |g: Vec<StepGem>| SkillGroup { label: String::new(), enabled: true, gems: g };
        let item = |slot: &str, name: &str| StepItem { slot: slot.into(), name: name.into(), ..Default::default() };
        let a = Step {
            skills: vec![group(vec![gem("Twister", false), gem("Pierce I", true)])],
            tree: Some(StepTree { nodes: vec![1, 2], ..Default::default() }),
            items: vec![item("Body Armour", "Old"), item("Helmet", "Hat")],
            ..Default::default()
        };
        let b = Step {
            skills: vec![
                group(vec![gem("Lightning Spear", false), gem("Chain I", true)]),
                group(vec![gem("Twister", false)]),
            ],
            tree: Some(StepTree { nodes: vec![1, 3, 4], ..Default::default() }),
            items: vec![item("Body Armour", "New"), item("Helmet", "Hat"), item("Ring 1", "Loop")],
            ..Default::default()
        };
        let c = changes(Some(&a), &b);
        assert_eq!(c.new_gems, ["Lightning Spear", "Chain I"]);
        assert_eq!(c.gone_gems, ["Pierce I"]);
        assert_eq!(c.new_nodes, [3, 4]);
        assert_eq!(c.gone_nodes, [2]);
        assert_eq!(c.items, ["Body Armour", "Ring 1"]);
        assert_eq!(changes(None, &a).new_gems.len(), 2);
    }

    #[test]
    fn levels_kept_on_update() {
        let mut old = vec![step("Bossing")];
        old[0].level_set = Some(80);
        let mut new = vec![step("Act 1"), step("Bossing")];
        keep_levels(&mut new, &old);
        assert_eq!(new[1].level_set, Some(80));
        assert_eq!(new[0].level_set, None);
    }

    #[test]
    fn updates_tell_what_changed() {
        let mut old = vec![step("Act 1"), step("Act 2"), step("Bossing")];
        old[0].level_set = Some(3);
        old[1].tree = Some(StepTree { nodes: vec![1, 2], ..Default::default() });
        let mut new = old.clone();
        new[0].level_set = None;
        new[0].pob_sets = Some(PobSets { spec: Some(2), ..Default::default() });
        assert!(compare(&old, "notes", &new, "notes ").is_empty(), "the player's levels are not changes");
        new[1].tree = Some(StepTree { nodes: vec![1, 2, 3], ..Default::default() });
        new.remove(2);
        new.push(step("Early maps"));
        let c = compare(&old, "notes", &new, "new notes");
        assert_eq!(c.changed, ["Act 2"]);
        assert_eq!(c.added, ["Early maps"]);
        assert_eq!(c.removed, ["Bossing"]);
        assert!(c.notes);
    }

    #[test]
    fn weapon_sets_taken_from_the_build_read_again() {
        let tree = |nodes: Vec<u32>, sets: &[(u32, u8)]| {
            Some(StepTree { nodes, weapon_sets: sets.iter().copied().collect(), ..Default::default() })
        };
        let mut old = vec![step("Act 1"), step("Act 2"), step("Bossing")];
        old[0].tree = tree(vec![1, 2], &[]);
        old[1].tree = tree(vec![1, 2, 3, 4], &[]);
        old[2].tree = tree(vec![1, 2, 5], &[]);
        let mut fresh = old.clone();
        fresh[1].tree = tree(vec![1, 2, 3, 4], &[(3, 1), (4, 2)]);
        // Bossing changed since: its passives aren't the same, so it keeps none.
        fresh[2].tree = tree(vec![1, 2, 6], &[(6, 1)]);
        assert!(take_weapon_sets(&mut old, &fresh));
        assert_eq!(old[1].tree.as_ref().unwrap().set_of(4), 2);
        assert!(old[0].tree.as_ref().unwrap().weapon_sets.is_empty());
        assert!(old[2].tree.as_ref().unwrap().weapon_sets.is_empty());
        // Nothing to take: false.
        let mut plain = vec![step("Act 1")];
        assert!(!take_weapon_sets(&mut plain, &fresh));
    }

    #[test]
    fn passive_points_grow_with_level() {
        let d = data();
        assert_eq!(passive_points(1, d), 0);
        assert!(passive_points(30, d) > 29);
        assert!(passive_points(60, d) >= passive_points(30, d) + 30);
    }
}
