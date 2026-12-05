//! Crafting simulator: an item, the modifiers it can roll, and what each currency, essence, omen and abyssal bone
//! does to it, with the odds of the next step.
//!
//! The pools come from poe2db (`data/craft-mods.json`, see `tools/gen_craft_mods.py`): every prefix and suffix an
//! item kind can roll, with its modifier level, family, spawn weight and roll ranges. A new modifier is drawn among
//! the ones the item can take (item level, room for a prefix or suffix, one modifier per family, the currency's
//! minimum modifier level, what the omens allow), each as likely as its weight.
//!
//! The game does not publish the choices offered when a desecrated modifier is revealed, so they are a guess: one
//! of the Abyssal Lords' own modifiers from item level 65 (or of the lord an omen asked for), then two of the usual
//! ones.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::LazyLock;

use regex::Regex;
use serde::Deserialize;

use crate::item::{ModKind, ParsedItem};
use crate::item_lang::PtDicts;
use crate::tr;

const CRAFT_JSON: &str = include_str!("../../../data/craft-mods.json");

/// Modifier generation types, as poe2db numbers them.
pub const PREFIX: u8 = 1;
pub const SUFFIX: u8 = 2;

/// Samples drawn when the odds of a step can't be worked out exactly (Orb of Alchemy's four modifiers).
const SAMPLES: usize = 4000;
/// Item level from which a revealed desecrated modifier offers one of the Abyssal Lords' own.
const LORD_LEVEL: u32 = 65;

/// A prefix or suffix of the pools.
#[derive(Debug, Deserialize)]
pub struct ModDef {
    /// Affix name ("of the Lynx"), or the essence for an essence modifier.
    pub name: String,
    /// `PREFIX` or `SUFFIX`.
    #[serde(rename = "gen")]
    pub affix: u8,
    #[serde(default)]
    pub fam: Vec<String>,
    /// Modifier level: the item level it needs.
    pub lvl: u32,
    /// Lines with their roll ranges: "+(9-12) to Dexterity".
    pub text: Vec<String>,
    /// Crafting tags (life, attribute, fire...): a Homogenising omen adds a modifier sharing one.
    #[serde(default)]
    pub tags: Vec<String>,
    /// Abyssal Lord of a desecrated modifier only they give: "amanamu", "kurgal" or "ulaman".
    #[serde(default)]
    pub lord: String,
    #[serde(default)]
    pub essence: bool,
}

#[derive(Debug, Deserialize)]
pub struct EssenceDef {
    pub name: String,
    #[serde(rename = "mod")]
    pub id: usize,
    /// Perfect and corrupted essences remove a modifier of a rare item first; the others make a magic item rare.
    pub removes: bool,
}

/// An item kind with its own pool: "Boots" for strength bases, "Bows", "Ruby"...
#[derive(Debug, Deserialize)]
pub struct KindDef {
    pub id: String,
    /// Item class, as on the "Item Class:" line.
    pub cls: String,
    pub group: String,
    /// Attribute variant of armour ("str", "dex_int"...), empty for the others.
    #[serde(default)]
    pub attr: String,
    pub prefixes: u8,
    pub suffixes: u8,
    pub bases: Vec<String>,
    /// Each base's picture on poe2db's image server ("Art/2DItems/Rings/Basetypes/IronRing.webp"), as `bases`.
    #[serde(default)]
    pub art: Vec<String>,
    /// (modifier, spawn weight).
    pub mods: Vec<(usize, u32)>,
    #[serde(default)]
    pub desecrated: Vec<usize>,
    #[serde(default)]
    pub essences: Vec<EssenceDef>,
    /// Announced for the next league, not in the game yet.
    #[serde(default)]
    pub upcoming: bool,
    /// The pool by kind of modifier, each with its tiers.
    #[serde(skip)]
    pub groups: Vec<ModGroup>,
    /// Modifier → (group, tier).
    #[serde(skip)]
    tier_of: HashMap<usize, (usize, u8)>,
}

/// One kind of modifier and all its tiers: "+# to Dexterity", best tier first.
#[derive(Debug, Clone)]
pub struct ModGroup {
    pub affix: u8,
    /// The text with "#" for its numbers.
    pub label: String,
    /// (modifier, spawn weight), highest modifier level first: tier 1 is `tiers[0]`.
    pub tiers: Vec<(usize, u32)>,
    /// Desecrated modifiers only the Abyssal Lords give (no spawn weight: weights are 0).
    pub desecrated: bool,
}

impl KindDef {
    /// The picture of a base, on poe2db's image server.
    pub fn art_of(&self, base: &str) -> Option<&str> {
        let i = self.bases.iter().position(|b| b == base)?;
        self.art.get(i).map(String::as_str).filter(|a| !a.is_empty())
    }

    /// Tier of a modifier of the pool (1 is the best) and how many tiers its group has.
    pub fn tier(&self, id: usize) -> Option<(u8, u8)> {
        let &(g, t) = self.tier_of.get(&id)?;
        Some((t, self.groups[g].tiers.len() as u8))
    }

    /// Group of a modifier of the pool.
    pub fn group_of(&self, id: usize) -> Option<usize> {
        self.tier_of.get(&id).map(|&(g, _)| g)
    }

    /// Essence names that work on an item of this rarity, in the data's order.
    pub fn essence_names(&self, rarity: Rarity) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        for e in &self.essences {
            let fits = if e.removes { rarity == Rarity::Rare } else { rarity == Rarity::Magic };
            if fits && !out.contains(&e.name.as_str()) {
                out.push(&e.name);
            }
        }
        out
    }

    /// Abyssal bone part for this kind: weapons and quivers take jawbones, armour ribs, jewellery collarbones.
    pub fn bone(&self) -> Option<&'static str> {
        match self.group.as_str() {
            "Weapons" => Some("Jawbone"),
            "Off-hand" if self.cls == "Quivers" => Some("Jawbone"),
            "Armour" | "Off-hand" => Some("Rib"),
            "Jewellery" => Some("Collarbone"),
            _ => None,
        }
    }
}

pub struct CraftData {
    pub mods: Vec<ModDef>,
    pub kinds: Vec<KindDef>,
    /// Currency, essence, omen and bone name → picture on the official image server ("/gen/image/…png"), as the
    /// trade site listed them when the data was made.
    pub pictures: HashMap<String, String>,
}

#[derive(Deserialize)]
struct RawData {
    mods: Vec<ModDef>,
    kinds: Vec<KindDef>,
    #[serde(default)]
    pictures: HashMap<String, String>,
}

static DATA: LazyLock<CraftData> = LazyLock::new(|| match serde_json::from_str::<RawData>(CRAFT_JSON) {
    Ok(raw) => {
        let mut data = CraftData { mods: raw.mods, kinds: raw.kinds, pictures: raw.pictures };
        for kind in &mut data.kinds {
            build_groups(&data.mods, kind);
        }
        data
    }
    Err(err) => {
        log::error!("data/craft-mods.json: {err}");
        CraftData { mods: Vec::new(), kinds: Vec::new(), pictures: HashMap::new() }
    }
});

/// The pools (empty if the data could not be read).
pub fn data() -> &'static CraftData {
    &DATA
}

fn build_groups(mods: &[ModDef], kind: &mut KindDef) {
    let mut index: HashMap<(bool, u8, String), usize> = HashMap::new();
    let mut groups: Vec<ModGroup> = Vec::new();
    // The usual pool, then the Abyssal Lords' own modifiers (in groups of their own, after the others).
    let pool = kind.mods.iter().map(|&(id, w)| (id, w, false)).chain(kind.desecrated.iter().map(|&id| (id, 0, true)));
    for (id, w, desecrated) in pool {
        let d = &mods[id];
        let label = template(&d.text);
        let key = (desecrated, d.affix, format!("{}|{label}", d.fam.join(",")));
        let g = *index.entry(key).or_insert_with(|| {
            groups.push(ModGroup { affix: d.affix, label, tiers: Vec::new(), desecrated });
            groups.len() - 1
        });
        groups[g].tiers.push((id, w));
    }
    for g in &mut groups {
        g.tiers.sort_by(|a, b| mods[b.0].lvl.cmp(&mods[a.0].lvl));
    }
    for (gi, g) in groups.iter().enumerate() {
        for (t, &(id, _)) in g.tiers.iter().enumerate() {
            kind.tier_of.insert(id, (gi, t as u8 + 1));
        }
    }
    kind.groups = groups;
}

// ------------------------------------------------------------------ text and rolls

static RANGE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\((-?\d+(?:\.\d+)?)-(-?\d+(?:\.\d+)?)\)").unwrap());
static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d+(?:\.\d+)?").unwrap());

/// The roll ranges of a line as written: ["(9-12)"].
pub fn range_texts(line: &str) -> Vec<String> {
    RANGE.find_iter(line).map(|m| m.as_str().to_string()).collect()
}

/// Lines with roll ranges ("+(9-12) to Dexterity") in Portuguese: each range goes through the translation as a
/// number of its own and comes back in place. A line the lists don't know stays in English.
pub fn pt_ranged(text: &[String], d: &PtDicts) -> Vec<String> {
    text.iter()
        .map(|l| {
            let found = range_texts(l);
            let mut marked = l.clone();
            for (i, r) in found.iter().enumerate() {
                marked = marked.replacen(r.as_str(), &(9001 + i).to_string(), 1);
            }
            let mut out = d.pt_stat(&marked, None);
            for (i, r) in found.iter().enumerate() {
                let mark = (9001 + i).to_string();
                if !out.contains(&mark) {
                    return l.clone();
                }
                out = out.replacen(&mark, r, 1);
            }
            out
        })
        .collect()
}

/// The lines with "#" for every number: "+# to Dexterity".
pub fn template(text: &[String]) -> String {
    text.iter()
        .map(|l| NUMBER.replace_all(&RANGE.replace_all(l, "#"), "#").into_owned())
        .collect::<Vec<_>>()
        .join(" / ")
}

fn decimals(s: &str) -> usize {
    s.split('.').nth(1).map_or(0, str::len)
}

/// The ranges of the lines, in order: (low, high, decimals).
fn ranges(text: &[String]) -> Vec<(f64, f64, usize)> {
    text.iter()
        .flat_map(|l| {
            RANGE.captures_iter(l).map(|c| {
                let (a, b) = (&c[1], &c[2]);
                let (lo, hi) = (a.parse::<f64>().unwrap_or(0.), b.parse::<f64>().unwrap_or(0.));
                (lo.min(hi), lo.max(hi), decimals(a).max(decimals(b)))
            })
        })
        .collect()
}

fn roll(text: &[String], rng: &mut Rng) -> Vec<f64> {
    ranges(text)
        .into_iter()
        .map(|(lo, hi, d)| {
            let scale = 10f64.powi(d as i32);
            let (lo, hi) = ((lo * scale).round(), (hi * scale).round());
            (lo + rng.below((hi - lo) as usize + 1) as f64) / scale
        })
        .collect()
}

/// A rolled value as the game writes it: "7", "0.8".
pub fn format_value(v: f64, decimals: usize) -> String {
    let s = format!("{v:.decimals$}");
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s }
}

/// The lines with their values in place of the ranges.
pub fn fill(text: &[String], values: &[f64]) -> Vec<String> {
    let mut next = values.iter();
    text.iter()
        .map(|l| {
            RANGE
                .replace_all(l, |c: &regex::Captures| match next.next() {
                    Some(v) => format_value(*v, decimals(&c[1]).max(decimals(&c[2]))),
                    None => c[0].to_string(),
                })
                .into_owned()
        })
        .collect()
}

/// Reads the values of `text` (with ranges) out of copied lines, or `None` if they are another modifier.
fn read_values(text: &[String], lines: &[String]) -> Option<Vec<f64>> {
    if text.len() != lines.len() {
        return None;
    }
    let mut values = Vec::new();
    for (t, l) in text.iter().zip(lines) {
        let mut pattern = String::from("^");
        let mut last = 0;
        for m in RANGE.find_iter(t) {
            pattern.push_str(&regex::escape(&t[last..m.start()]));
            pattern.push_str(r"([+-]?\d+(?:\.\d+)?)");
            last = m.end();
        }
        pattern.push_str(&regex::escape(&t[last..]));
        pattern.push('$');
        let caps = Regex::new(&pattern).ok()?.captures(l.trim())?;
        values.extend(caps.iter().skip(1).flatten().filter_map(|c| c.as_str().parse::<f64>().ok()));
    }
    Some(values)
}

// ------------------------------------------------------------------ randomness

/// Small random number source (SplitMix64): the simulator needs no more.
#[derive(Debug, Clone)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// Seeded from the clock.
    pub fn from_time() -> Self {
        let nanos =
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
        Self(nanos ^ 0x9e37_79b9_7f4a_7c15)
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// A number from 0 to `n - 1` (0 when `n` is 0).
    pub fn below(&mut self, n: usize) -> usize {
        if n == 0 { 0 } else { (self.next() % n as u64) as usize }
    }
}

/// One of `list`, each as likely as its weight.
fn pick_weighted(list: &[(usize, u32)], rng: &mut Rng) -> Option<usize> {
    let total: u64 = list.iter().map(|&(_, w)| u64::from(w)).sum();
    if total == 0 {
        return None;
    }
    let mut r = rng.next() % total;
    for &(id, w) in list {
        if r < u64::from(w) {
            return Some(id);
        }
        r -= u64::from(w);
    }
    list.last().map(|&(id, _)| id)
}

// ------------------------------------------------------------------ currency

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum Rarity {
    #[default]
    Normal,
    Magic,
    Rare,
}

impl Rarity {
    /// As the game writes it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Normal => "Normal",
            Self::Magic => "Magic",
            Self::Rare => "Rare",
        }
    }
}

/// Plain, Greater or Perfect version of an orb: the better ones only add modifiers from a minimum level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum Grade {
    #[default]
    Normal,
    Greater,
    Perfect,
}

impl Grade {
    pub const ALL: [Grade; 3] = [Grade::Normal, Grade::Greater, Grade::Perfect];
}

/// Gnawed bones only work up to item level 64; Ancient ones only add modifiers from level 40.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Bone {
    Gnawed,
    Preserved,
    Ancient,
}

impl Bone {
    pub const ALL: [Bone; 3] = [Bone::Gnawed, Bone::Preserved, Bone::Ancient];

    fn word(self) -> &'static str {
        match self {
            Bone::Gnawed => "Gnawed",
            Bone::Preserved => "Preserved",
            Bone::Ancient => "Ancient",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Action {
    Transmutation(Grade),
    Augmentation(Grade),
    Regal(Grade),
    Alchemy,
    Exalted(Grade),
    Chaos(Grade),
    Annulment,
    Divine,
    Fracturing,
    /// By name: some essences add a different modifier per item kind, or a prefix or a suffix.
    Essence(String),
    Desecrate(Bone),
    /// Takes one of the choices offered for the unrevealed modifier at this position.
    Reveal {
        at: usize,
        pick: usize,
    },
    /// New choices for the unrevealed modifier at this position (Omen of Abyssal Echoes, once).
    Reroll(usize),
}

impl Action {
    /// The game name of what it uses up ("Greater Exalted Orb", "Ancient Rib").
    pub fn item_name(&self, kind: &KindDef) -> String {
        let graded = |g: Grade, plain: &str, orb: &str| match g {
            Grade::Normal => plain.to_string(),
            Grade::Greater => format!("Greater {orb}"),
            Grade::Perfect => format!("Perfect {orb}"),
        };
        match self {
            Action::Transmutation(g) => graded(*g, "Orb of Transmutation", "Orb of Transmutation"),
            Action::Augmentation(g) => graded(*g, "Orb of Augmentation", "Orb of Augmentation"),
            Action::Regal(g) => graded(*g, "Regal Orb", "Regal Orb"),
            Action::Alchemy => "Orb of Alchemy".into(),
            Action::Exalted(g) => graded(*g, "Exalted Orb", "Exalted Orb"),
            Action::Chaos(g) => graded(*g, "Chaos Orb", "Chaos Orb"),
            Action::Annulment => "Orb of Annulment".into(),
            Action::Divine => "Divine Orb".into(),
            Action::Fracturing => "Fracturing Orb".into(),
            Action::Essence(name) => name.clone(),
            Action::Desecrate(b) => format!("{} {}", b.word(), kind.bone().unwrap_or("Bone")),
            Action::Reveal { .. } => String::new(),
            Action::Reroll(_) => Omen::AbyssalEchoes.name().into(),
        }
    }
}

/// What an omen changes, and which step uses it up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Omen {
    SinistralExaltation,
    DextralExaltation,
    GreaterExaltation,
    HomogenisingExaltation,
    SinistralErasure,
    DextralErasure,
    Whittling,
    SinistralAnnulment,
    DextralAnnulment,
    GreaterAnnulment,
    Light,
    SinistralCoronation,
    DextralCoronation,
    HomogenisingCoronation,
    SinistralAlchemy,
    DextralAlchemy,
    SinistralCrystallisation,
    DextralCrystallisation,
    SinistralNecromancy,
    DextralNecromancy,
    Sovereign,
    Liege,
    Blackblooded,
    AbyssalEchoes,
}

/// The step an omen works on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OmenFor {
    Exalted,
    Chaos,
    Annulment,
    Regal,
    Alchemy,
    Essence,
    Desecration,
    Reveal,
}

impl Omen {
    /// The omens kept on with a toggle (Abyssal Echoes is used from the reveal choices instead).
    pub const TOGGLES: [Omen; 23] = [
        Omen::SinistralExaltation,
        Omen::DextralExaltation,
        Omen::GreaterExaltation,
        Omen::HomogenisingExaltation,
        Omen::SinistralErasure,
        Omen::DextralErasure,
        Omen::Whittling,
        Omen::SinistralAnnulment,
        Omen::DextralAnnulment,
        Omen::GreaterAnnulment,
        Omen::Light,
        Omen::SinistralCoronation,
        Omen::DextralCoronation,
        Omen::HomogenisingCoronation,
        Omen::SinistralAlchemy,
        Omen::DextralAlchemy,
        Omen::SinistralCrystallisation,
        Omen::DextralCrystallisation,
        Omen::SinistralNecromancy,
        Omen::DextralNecromancy,
        Omen::Sovereign,
        Omen::Liege,
        Omen::Blackblooded,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Omen::SinistralExaltation => "Omen of Sinistral Exaltation",
            Omen::DextralExaltation => "Omen of Dextral Exaltation",
            Omen::GreaterExaltation => "Omen of Greater Exaltation",
            Omen::HomogenisingExaltation => "Omen of Homogenising Exaltation",
            Omen::SinistralErasure => "Omen of Sinistral Erasure",
            Omen::DextralErasure => "Omen of Dextral Erasure",
            Omen::Whittling => "Omen of Whittling",
            Omen::SinistralAnnulment => "Omen of Sinistral Annulment",
            Omen::DextralAnnulment => "Omen of Dextral Annulment",
            Omen::GreaterAnnulment => "Omen of Greater Annulment",
            Omen::Light => "Omen of Light",
            Omen::SinistralCoronation => "Omen of Sinistral Coronation",
            Omen::DextralCoronation => "Omen of Dextral Coronation",
            Omen::HomogenisingCoronation => "Omen of Homogenising Coronation",
            Omen::SinistralAlchemy => "Omen of Sinistral Alchemy",
            Omen::DextralAlchemy => "Omen of Dextral Alchemy",
            Omen::SinistralCrystallisation => "Omen of Sinistral Crystallisation",
            Omen::DextralCrystallisation => "Omen of Dextral Crystallisation",
            Omen::SinistralNecromancy => "Omen of Sinistral Necromancy",
            Omen::DextralNecromancy => "Omen of Dextral Necromancy",
            Omen::Sovereign => "Omen of the Sovereign",
            Omen::Liege => "Omen of the Liege",
            Omen::Blackblooded => "Omen of the Blackblooded",
            Omen::AbyssalEchoes => "Omen of Abyssal Echoes",
        }
    }

    pub fn works_on(self) -> OmenFor {
        use Omen::*;
        match self {
            SinistralExaltation | DextralExaltation | GreaterExaltation | HomogenisingExaltation => OmenFor::Exalted,
            SinistralErasure | DextralErasure | Whittling => OmenFor::Chaos,
            SinistralAnnulment | DextralAnnulment | GreaterAnnulment | Light => OmenFor::Annulment,
            SinistralCoronation | DextralCoronation | HomogenisingCoronation => OmenFor::Regal,
            SinistralAlchemy | DextralAlchemy => OmenFor::Alchemy,
            SinistralCrystallisation | DextralCrystallisation => OmenFor::Essence,
            SinistralNecromancy | DextralNecromancy | Sovereign | Liege | Blackblooded => OmenFor::Desecration,
            AbyssalEchoes => OmenFor::Reveal,
        }
    }

    /// The omen that can't be on at the same time (the other side, or another Abyssal Lord).
    pub fn clashes_with(self, other: Omen) -> bool {
        use Omen::*;
        let pair = |a: Omen, b: Omen| (self == a && other == b) || (self == b && other == a);
        pair(SinistralExaltation, DextralExaltation)
            || pair(SinistralErasure, DextralErasure)
            || pair(SinistralAnnulment, DextralAnnulment)
            || pair(SinistralCoronation, DextralCoronation)
            || pair(SinistralAlchemy, DextralAlchemy)
            || pair(SinistralCrystallisation, DextralCrystallisation)
            || pair(SinistralNecromancy, DextralNecromancy)
            || pair(Sovereign, Liege)
            || pair(Sovereign, Blackblooded)
            || pair(Liege, Blackblooded)
    }

    /// The lord whose modifier a desecration then offers.
    fn lord(self) -> Option<&'static str> {
        match self {
            Omen::Sovereign => Some("ulaman"),
            Omen::Liege => Some("amanamu"),
            Omen::Blackblooded => Some("kurgal"),
            _ => None,
        }
    }
}

fn omen_for(action: &Action) -> Option<OmenFor> {
    match action {
        Action::Exalted(_) => Some(OmenFor::Exalted),
        Action::Chaos(_) => Some(OmenFor::Chaos),
        Action::Annulment => Some(OmenFor::Annulment),
        Action::Regal(_) => Some(OmenFor::Regal),
        Action::Alchemy => Some(OmenFor::Alchemy),
        Action::Essence(_) => Some(OmenFor::Essence),
        Action::Desecrate(_) => Some(OmenFor::Desecration),
        _ => None,
    }
}

/// The omens of `omens` this action uses up.
pub fn omens_used(action: &Action, omens: &BTreeSet<Omen>, kind: &KindDef) -> Vec<Omen> {
    let Some(on) = omen_for(action) else { return Vec::new() };
    // Perfect and corrupted essences only: the others don't remove anything.
    if let Action::Essence(name) = action
        && !kind.essences.iter().any(|e| &e.name == name && e.removes)
    {
        return Vec::new();
    }
    omens
        .iter()
        .copied()
        .filter(|o| o.works_on() == on)
        // The lords' omens work on weapons and jewellery only.
        .filter(|o| o.lord().is_none() || matches!(kind.bone(), Some("Jawbone" | "Collarbone")))
        .collect()
}

// ------------------------------------------------------------------ the item

/// A desecrated modifier not revealed yet, with the choices the Well of Souls offers for it.
#[derive(Debug, Clone, PartialEq)]
pub struct Unrevealed {
    pub min_level: u32,
    /// Lord an omen asked for.
    pub lord: Option<&'static str>,
    pub options: Vec<usize>,
    /// The choices were rolled again (Omen of Abyssal Echoes).
    pub rerolled: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CraftMod {
    /// Index in `CraftData::mods`; `None` for a modifier of a copied item the pool doesn't know.
    pub def: Option<usize>,
    pub affix: u8,
    pub values: Vec<f64>,
    /// Lines of a modifier the pool doesn't know, as copied.
    pub copied: Vec<String>,
    pub fractured: bool,
    pub desecrated: bool,
    pub unrevealed: Option<Unrevealed>,
}

impl CraftMod {
    fn new(def: usize, values: Vec<f64>) -> Self {
        Self {
            def: Some(def),
            affix: data().mods[def].affix,
            values,
            copied: Vec::new(),
            fractured: false,
            desecrated: false,
            unrevealed: None,
        }
    }

    pub fn def(&self) -> Option<&'static ModDef> {
        self.def.map(|d| &data().mods[d])
    }

    /// The lines as the game shows them.
    pub fn lines(&self) -> Vec<String> {
        match self.def() {
            Some(d) => fill(&d.text, &self.values),
            None => self.copied.clone(),
        }
    }

    pub fn level(&self) -> Option<u32> {
        self.def().map(|d| d.lvl)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CraftItem {
    /// Index in `CraftData::kinds`.
    pub kind: usize,
    pub base: String,
    pub ilvl: u32,
    pub rarity: Rarity,
    pub mods: Vec<CraftMod>,
}

/// What a step did.
#[derive(Debug, Clone)]
pub struct Outcome {
    pub item: CraftItem,
    /// Game names of what it used up: the currency and the omens.
    pub used: Vec<String>,
}

/// How a step draws a new modifier.
#[derive(Debug, Clone, Copy)]
struct Draw {
    /// Prefix, suffix allowed.
    gens: [bool; 2],
    min_lvl: u32,
    /// Must share a crafting tag with a modifier already there.
    homog: bool,
}

/// What an orb does: it may change the rarity, drop every modifier, remove some and add some.
struct Plan {
    rarity: Rarity,
    clear: bool,
    /// Positions that can be removed, and how many are.
    remove: Vec<usize>,
    removals: usize,
    draws: Vec<Draw>,
}

/// Modifiers of a pool with the same families: one draw takes the families, so one of them at most.
struct Unit {
    fams: &'static [String],
    /// (modifier, weight).
    mods: Vec<(usize, f64)>,
    weight: f64,
    /// Weight of the targets among them.
    target: f64,
}

/// Weighted draws without two of the same family, worked out over every order.
struct Draws<'a> {
    units: &'a [Unit],
    /// Units that can't be drawn once a unit is (itself and those sharing a family).
    clash: &'a [Vec<usize>],
    /// Chance each unit is drawn.
    drawn: Vec<f64>,
    /// Chance a target is drawn.
    hit: f64,
}

impl Draws<'_> {
    /// `left` more draws among the `avail` units, on a path as likely as `p`, where no target was drawn with the
    /// chance `miss`.
    fn go(&mut self, avail: &[bool], left: usize, p: f64, miss: f64) {
        let total: f64 = self.units.iter().zip(avail).filter(|&(_, &a)| a).map(|(u, _)| u.weight).sum();
        if left == 0 || total <= 0.0 {
            self.hit += p * (1.0 - miss);
            return;
        }
        for i in (0..self.units.len()).filter(|&i| avail[i]) {
            let u = &self.units[i];
            let pi = p * u.weight / total;
            let missed = miss * (1.0 - u.target / u.weight);
            self.drawn[i] += pi;
            let mut next = avail.to_vec();
            for &j in &self.clash[i] {
                next[j] = false;
            }
            self.go(&next, left - 1, pi, missed);
        }
    }
}

fn gens(prefix: bool, suffix: bool) -> [bool; 2] {
    [prefix, suffix]
}

fn affix_index(affix: u8) -> usize {
    if affix == PREFIX { 0 } else { 1 }
}

fn min_level(action: &Action) -> u32 {
    match action {
        Action::Transmutation(Grade::Greater) | Action::Augmentation(Grade::Greater) => 44,
        Action::Transmutation(Grade::Perfect) | Action::Augmentation(Grade::Perfect) => 70,
        Action::Regal(Grade::Greater) | Action::Exalted(Grade::Greater) | Action::Chaos(Grade::Greater) => 35,
        Action::Regal(Grade::Perfect) | Action::Exalted(Grade::Perfect) | Action::Chaos(Grade::Perfect) => 50,
        _ => 0,
    }
}

impl CraftItem {
    pub fn new(kind: usize, base: &str, ilvl: u32) -> Self {
        Self { kind, base: base.to_string(), ilvl, rarity: Rarity::Normal, mods: Vec::new() }
    }

    pub fn kind(&self) -> &'static KindDef {
        &data().kinds[self.kind]
    }

    /// The name the game would show: the magic affixes around the base, or the base.
    pub fn title(&self) -> String {
        if self.rarity != Rarity::Magic {
            return self.base.clone();
        }
        let name =
            |affix: u8| self.mods.iter().find(|m| m.affix == affix).and_then(|m| m.def()).map(|d| d.name.as_str());
        [name(PREFIX), Some(self.base.as_str()), name(SUFFIX)].into_iter().flatten().collect::<Vec<_>>().join(" ")
    }

    /// Most prefixes (or suffixes) the item can have at its rarity.
    pub fn max(&self, affix: u8) -> usize {
        match self.rarity {
            Rarity::Normal => 0,
            Rarity::Magic => 1,
            Rarity::Rare => usize::from(if affix == PREFIX { self.kind().prefixes } else { self.kind().suffixes }),
        }
    }

    pub fn count(&self, affix: u8) -> usize {
        self.mods.iter().filter(|m| m.affix == affix).count()
    }

    fn room(&self, affix: u8) -> bool {
        self.count(affix) < self.max(affix)
    }

    fn families(&self) -> HashSet<&'static str> {
        self.mods.iter().filter_map(|m| m.def()).flat_map(|d| d.fam.iter().map(String::as_str)).collect()
    }

    fn tags(&self) -> HashSet<&'static str> {
        self.mods.iter().filter_map(|m| m.def()).flat_map(|d| d.tags.iter().map(String::as_str)).collect()
    }

    /// Whether the pool modifier could join the item (level, family, room), ignoring the currency.
    fn fits(&self, d: &ModDef, fams: &HashSet<&str>) -> bool {
        d.lvl <= self.ilvl && !d.fam.iter().any(|f| fams.contains(f.as_str()))
    }

    /// The pool modifiers a draw can add, with their weights.
    fn candidates(&self, draw: Draw) -> Vec<(usize, u32)> {
        let mods = &data().mods;
        let fams = self.families();
        let room = [self.room(PREFIX), self.room(SUFFIX)];
        let tags = draw.homog.then(|| self.tags()).filter(|t| !t.is_empty());
        self.kind()
            .mods
            .iter()
            .copied()
            .filter(|&(id, _)| {
                let d = &mods[id];
                let g = affix_index(d.affix);
                draw.gens[g]
                    && room[g]
                    && d.lvl >= draw.min_lvl
                    && self.fits(d, &fams)
                    && tags.as_ref().is_none_or(|t| d.tags.iter().any(|x| t.contains(x.as_str())))
            })
            .collect()
    }

    fn add(&mut self, id: usize, rng: &mut Rng) {
        let values = roll(&data().mods[id].text, rng);
        self.mods.push(CraftMod::new(id, values));
    }

    /// Positions of the modifiers a currency can remove (not fractured), of the allowed kinds.
    fn removable(&self, allowed: [bool; 2]) -> Vec<usize> {
        (0..self.mods.len()).filter(|&i| !self.mods[i].fractured && allowed[affix_index(self.mods[i].affix)]).collect()
    }

    fn sided(omens: &BTreeSet<Omen>, left: Omen, right: Omen) -> [bool; 2] {
        match (omens.contains(&left), omens.contains(&right)) {
            (true, false) => gens(true, false),
            (false, true) => gens(false, true),
            _ => gens(true, true),
        }
    }

    fn no_room(allowed: [bool; 2]) -> &'static str {
        match allowed {
            [true, false] => tr!("The item has no room for a prefix."),
            [false, true] => tr!("The item has no room for a suffix."),
            _ => tr!("The item has no room for another modifier."),
        }
    }

    fn need(&self, rarity: &[Rarity]) -> Result<(), &'static str> {
        if rarity.contains(&self.rarity) {
            return Ok(());
        }
        Err(match rarity {
            [Rarity::Normal] => tr!("Needs a normal item."),
            [Rarity::Magic] => tr!("Needs a magic item."),
            [Rarity::Rare] => tr!("Needs a rare item."),
            _ => tr!("Needs a normal or magic item."),
        })
    }

    /// What an orb that adds or removes modifiers will do, or why it can't be used.
    fn plan(&self, action: &Action, omens: &BTreeSet<Omen>) -> Result<Plan, &'static str> {
        let min_lvl = min_level(action);
        let draw = |gens: [bool; 2], homog: bool| Draw { gens, min_lvl, homog };
        let mut plan = Plan { rarity: self.rarity, clear: false, remove: Vec::new(), removals: 0, draws: Vec::new() };
        match action {
            Action::Transmutation(_) => {
                self.need(&[Rarity::Normal])?;
                plan.rarity = Rarity::Magic;
                plan.draws.push(draw(gens(true, true), false));
            }
            Action::Augmentation(_) => {
                self.need(&[Rarity::Magic])?;
                if !self.room(PREFIX) && !self.room(SUFFIX) {
                    return Err(Self::no_room(gens(true, true)));
                }
                plan.draws.push(draw(gens(true, true), false));
            }
            Action::Regal(_) => {
                self.need(&[Rarity::Magic])?;
                plan.rarity = Rarity::Rare;
                let allowed = Self::sided(omens, Omen::SinistralCoronation, Omen::DextralCoronation);
                plan.draws.push(draw(allowed, omens.contains(&Omen::HomogenisingCoronation)));
            }
            Action::Alchemy => {
                self.need(&[Rarity::Normal, Rarity::Magic])?;
                plan.rarity = Rarity::Rare;
                plan.clear = true;
                let (p, s) = match Self::sided(omens, Omen::SinistralAlchemy, Omen::DextralAlchemy) {
                    [true, false] => (3, 1),
                    [false, true] => (1, 3),
                    _ => (0, 0),
                };
                if p + s == 0 {
                    plan.draws = vec![draw(gens(true, true), false); 4];
                } else {
                    plan.draws =
                        [vec![draw(gens(true, false), false); p], vec![draw(gens(false, true), false); s]].concat();
                }
            }
            Action::Exalted(_) => {
                self.need(&[Rarity::Rare])?;
                let allowed = Self::sided(omens, Omen::SinistralExaltation, Omen::DextralExaltation);
                if !((allowed[0] && self.room(PREFIX)) || (allowed[1] && self.room(SUFFIX))) {
                    return Err(Self::no_room(allowed));
                }
                let homog = omens.contains(&Omen::HomogenisingExaltation);
                let n = if omens.contains(&Omen::GreaterExaltation) { 2 } else { 1 };
                plan.draws = vec![draw(allowed, homog); n];
            }
            Action::Chaos(_) => {
                self.need(&[Rarity::Rare])?;
                let allowed = Self::sided(omens, Omen::SinistralErasure, Omen::DextralErasure);
                let mut remove = self.removable(allowed);
                if omens.contains(&Omen::Whittling) {
                    // The lowest level modifier; a copied modifier the pool doesn't know has no level to compare.
                    let known: Vec<usize> =
                        remove.iter().copied().filter(|&i| self.mods[i].level().is_some()).collect();
                    if let Some(low) = known.iter().filter_map(|&i| self.mods[i].level()).min() {
                        remove = known.into_iter().filter(|&i| self.mods[i].level() == Some(low)).collect();
                    }
                }
                if remove.is_empty() {
                    return Err(tr!("There is no modifier it can remove."));
                }
                plan.remove = remove;
                plan.removals = 1;
                plan.draws.push(draw(gens(true, true), false));
            }
            Action::Annulment => {
                self.need(&[Rarity::Magic, Rarity::Rare])?;
                let allowed = Self::sided(omens, Omen::SinistralAnnulment, Omen::DextralAnnulment);
                let mut remove = self.removable(allowed);
                if omens.contains(&Omen::Light) {
                    remove.retain(|&i| self.mods[i].desecrated);
                }
                if remove.is_empty() {
                    return Err(tr!("There is no modifier it can remove."));
                }
                plan.removals = if omens.contains(&Omen::GreaterAnnulment) { 2 } else { 1 }.min(remove.len());
                plan.remove = remove;
            }
            _ => unreachable!("not an orb that adds or removes"),
        }
        Ok(plan)
    }

    /// The item after the plan's removals (positions picked from `plan.remove`), rarity change and clear.
    fn without(&self, plan: &Plan, gone: &[usize]) -> CraftItem {
        let mut it = self.clone();
        it.rarity = plan.rarity;
        if plan.clear {
            it.mods.clear();
        } else {
            let mut gone = gone.to_vec();
            gone.sort_unstable_by(|a, b| b.cmp(a));
            for i in gone {
                it.mods.remove(i);
            }
        }
        it
    }

    fn run(&self, plan: &Plan, rng: &mut Rng) -> Result<CraftItem, &'static str> {
        let mut pool = plan.remove.clone();
        let mut gone = Vec::new();
        for _ in 0..plan.removals {
            if pool.is_empty() {
                break;
            }
            gone.push(pool.swap_remove(rng.below(pool.len())));
        }
        let mut it = self.without(plan, &gone);
        let mut added = 0;
        for d in &plan.draws {
            if let Some(id) = pick_weighted(&it.candidates(*d), rng) {
                it.add(id, rng);
                added += 1;
            }
        }
        if !plan.draws.is_empty() && added == 0 {
            return Err(tr!("No modifier can roll on this item with these choices."));
        }
        Ok(it)
    }

    /// Uses `action` on a copy of the item. `omens` are the ones on; those it uses are listed in the outcome.
    pub fn apply(&self, action: &Action, omens: &BTreeSet<Omen>, rng: &mut Rng) -> Result<Outcome, &'static str> {
        let kind = self.kind();
        let used_omens = omens_used(action, omens, kind);
        let on: BTreeSet<Omen> = used_omens.iter().copied().collect();
        let item = match action {
            Action::Transmutation(_)
            | Action::Augmentation(_)
            | Action::Regal(_)
            | Action::Alchemy
            | Action::Exalted(_)
            | Action::Chaos(_)
            | Action::Annulment => self.run(&self.plan(action, &on)?, rng)?,
            Action::Divine => self.divine(rng)?,
            Action::Fracturing => self.fracture(rng)?,
            Action::Essence(name) => self.essence(name, &on, rng)?,
            Action::Desecrate(bone) => self.desecrate(*bone, &on, rng)?,
            Action::Reveal { at, pick } => self.reveal(*at, *pick, rng)?,
            Action::Reroll(at) => self.reroll(*at, rng)?,
        };
        let mut used = Vec::new();
        let name = action.item_name(kind);
        if !name.is_empty() {
            used.push(name);
        }
        used.extend(used_omens.iter().map(|o| o.name().to_string()));
        Ok(Outcome { item, used })
    }

    /// Why `action` can't be used now, if it can't.
    pub fn check(&self, action: &Action, omens: &BTreeSet<Omen>) -> Result<(), &'static str> {
        // A fixed seed: only whether it works matters here.
        self.apply(action, omens, &mut Rng::new(1)).map(|_| ())
    }

    fn divine(&self, rng: &mut Rng) -> Result<CraftItem, &'static str> {
        let mut it = self.clone();
        let mut any = false;
        for m in it.mods.iter_mut().filter(|m| !m.fractured && m.unrevealed.is_none()) {
            if let Some(d) = m.def().filter(|d| !ranges(&d.text).is_empty()) {
                m.values = roll(&d.text, rng);
                any = true;
            }
        }
        if !any {
            return Err(tr!("No modifier has values to reroll."));
        }
        Ok(it)
    }

    fn fracture(&self, rng: &mut Rng) -> Result<CraftItem, &'static str> {
        self.need(&[Rarity::Rare])?;
        if self.mods.len() < 4 {
            return Err(tr!("Needs a rare item with at least 4 modifiers."));
        }
        if self.mods.iter().any(|m| m.fractured) {
            return Err(tr!("The item already has a fractured modifier."));
        }
        let pool: Vec<usize> = (0..self.mods.len()).filter(|&i| self.mods[i].unrevealed.is_none()).collect();
        let mut it = self.clone();
        it.mods[pool[rng.below(pool.len())]].fractured = true;
        Ok(it)
    }

    fn essence(&self, name: &str, omens: &BTreeSet<Omen>, rng: &mut Rng) -> Result<CraftItem, &'static str> {
        let entries: Vec<&EssenceDef> = self.kind().essences.iter().filter(|e| e.name == name).collect();
        let Some(first) = entries.first() else {
            return Err(tr!("This essence does nothing on this item."));
        };
        let mods = &data().mods;
        let fams = self.families();
        let conflict = |id: usize| mods[id].fam.iter().any(|f| fams.contains(f.as_str()));
        if !first.removes {
            self.need(&[Rarity::Magic])?;
            let mut it = self.clone();
            it.rarity = Rarity::Rare;
            let fit: Vec<usize> =
                entries.iter().map(|e| e.id).filter(|&id| it.room(mods[id].affix) && !conflict(id)).collect();
            if fit.is_empty() {
                return Err(tr!("The item already has a modifier of this kind."));
            }
            it.add(fit[rng.below(fit.len())], rng);
            return Ok(it);
        }
        self.need(&[Rarity::Rare])?;
        let allowed = Self::sided(omens, Omen::SinistralCrystallisation, Omen::DextralCrystallisation);
        // Each way to use it: the modifier it adds and the ones it can remove to make room.
        let mut ways: Vec<(usize, Vec<usize>)> = Vec::new();
        for id in entries.iter().map(|e| e.id).filter(|&id| !conflict(id)) {
            let affix = mods[id].affix;
            let mut remove = self.removable(allowed);
            if !self.room(affix) {
                remove.retain(|&i| self.mods[i].affix == affix);
            }
            if !remove.is_empty() {
                ways.push((id, remove));
            }
        }
        if ways.is_empty() {
            return Err(if entries.iter().all(|e| conflict(e.id)) {
                tr!("The item already has a modifier of this kind.")
            } else {
                tr!("There is no modifier it can remove.")
            });
        }
        let (id, remove) = &ways[rng.below(ways.len())];
        let mut it = self.clone();
        it.mods.remove(remove[rng.below(remove.len())]);
        it.add(*id, rng);
        Ok(it)
    }

    fn desecrate(&self, bone: Bone, omens: &BTreeSet<Omen>, rng: &mut Rng) -> Result<CraftItem, &'static str> {
        if self.kind().bone().is_none() {
            return Err(tr!("Abyssal bones don't work on this item."));
        }
        self.need(&[Rarity::Rare])?;
        if self.mods.iter().any(|m| m.desecrated) {
            return Err(tr!("The item already has a desecrated modifier."));
        }
        if bone == Bone::Gnawed && self.ilvl > 64 {
            return Err(tr!("Gnawed bones only work up to item level 64."));
        }
        let allowed = Self::sided(omens, Omen::SinistralNecromancy, Omen::DextralNecromancy);
        let mut it = self.clone();
        let open: Vec<u8> = [PREFIX, SUFFIX].into_iter().filter(|&g| allowed[affix_index(g)] && it.room(g)).collect();
        let affix = if open.is_empty() {
            // A full item loses a modifier first.
            let remove = it.removable(allowed);
            if remove.is_empty() {
                return Err(tr!("There is no modifier it can remove."));
            }
            let i = remove[rng.below(remove.len())];
            let affix = it.mods[i].affix;
            it.mods.remove(i);
            affix
        } else {
            open[rng.below(open.len())]
        };
        let lord = omens.iter().find_map(|o| o.lord());
        let min_level = if bone == Bone::Ancient { 40 } else { 0 };
        let mut m = CraftMod {
            def: None,
            affix,
            values: Vec::new(),
            copied: Vec::new(),
            fractured: false,
            desecrated: true,
            unrevealed: Some(Unrevealed { min_level, lord, options: Vec::new(), rerolled: false }),
        };
        let options = it.reveal_options(affix, min_level, lord, rng);
        if let Some(u) = m.unrevealed.as_mut() {
            u.options = options;
        }
        it.mods.push(m);
        Ok(it)
    }

    /// Three choices for a desecrated modifier: one of the lords' own (from item level 65, or of the lord an omen
    /// asked for), then usual ones by weight. Different families each.
    fn reveal_options(&self, affix: u8, min_level: u32, lord: Option<&str>, rng: &mut Rng) -> Vec<usize> {
        let d = data();
        let fams = self.families();
        let mut taken: HashSet<&str> = HashSet::new();
        let mut out = Vec::new();
        let ok = |m: &ModDef, taken: &HashSet<&str>| {
            m.affix == affix
                && m.lvl >= min_level
                && self.fits(m, &fams)
                && !m.fam.iter().any(|f| taken.contains(f.as_str()))
        };
        if lord.is_some() || self.ilvl >= LORD_LEVEL {
            let own: Vec<usize> = self
                .kind()
                .desecrated
                .iter()
                .copied()
                .filter(|&id| ok(&d.mods[id], &taken) && lord.is_none_or(|l| d.mods[id].lord == l))
                .collect();
            if !own.is_empty() {
                let id = own[rng.below(own.len())];
                taken.extend(d.mods[id].fam.iter().map(String::as_str));
                out.push(id);
            }
        }
        while out.len() < 3 {
            let pool: Vec<(usize, u32)> =
                self.kind().mods.iter().copied().filter(|&(id, _)| ok(&d.mods[id], &taken)).collect();
            let Some(id) = pick_weighted(&pool, rng) else { break };
            taken.extend(d.mods[id].fam.iter().map(String::as_str));
            out.push(id);
        }
        out
    }

    fn unrevealed_at(&self, at: usize) -> Result<&Unrevealed, &'static str> {
        self.mods.get(at).and_then(|m| m.unrevealed.as_ref()).ok_or_else(|| tr!("That modifier is already revealed."))
    }

    fn reveal(&self, at: usize, pick: usize, rng: &mut Rng) -> Result<CraftItem, &'static str> {
        let u = self.unrevealed_at(at)?;
        let Some(&id) = u.options.get(pick) else {
            return Err(tr!("That modifier is already revealed."));
        };
        let mut it = self.clone();
        let m = &mut it.mods[at];
        m.def = Some(id);
        m.values = roll(&data().mods[id].text, rng);
        m.unrevealed = None;
        Ok(it)
    }

    fn reroll(&self, at: usize, rng: &mut Rng) -> Result<CraftItem, &'static str> {
        let u = self.unrevealed_at(at)?;
        if u.rerolled {
            return Err(tr!("The choices were already rolled again."));
        }
        let (affix, min_level, lord) = (self.mods[at].affix, u.min_level, u.lord);
        let mut it = self.clone();
        let options = it.reveal_options(affix, min_level, lord, rng);
        if let Some(u) = it.mods[at].unrevealed.as_mut() {
            u.options = options;
            u.rerolled = true;
        }
        Ok(it)
    }

    /// The odds of a step that adds modifiers: how likely each pool modifier is to be added, and how likely at least
    /// one of `targets` is. `None` for steps that add nothing at random, or can't be used now.
    ///
    /// For an abyssal bone, how likely each modifier is to be among the three choices offered when the desecrated
    /// modifier is revealed.
    pub fn odds(&self, action: &Action, omens: &BTreeSet<Omen>, targets: &HashSet<usize>) -> Option<Odds> {
        if let Action::Desecrate(bone) = action {
            self.check(action, omens).ok()?;
            let on: BTreeSet<Omen> = omens_used(action, omens, self.kind()).into_iter().collect();
            return Some(self.bone_odds(*bone, &on, targets));
        }
        if !matches!(
            action,
            Action::Transmutation(_)
                | Action::Augmentation(_)
                | Action::Regal(_)
                | Action::Alchemy
                | Action::Exalted(_)
                | Action::Chaos(_)
        ) {
            return None;
        }
        let on: BTreeSet<Omen> = omens_used(action, omens, self.kind()).into_iter().collect();
        let plan = self.plan(action, &on).ok()?;
        let mut odds = Odds { per_mod: HashMap::new(), any: 0.0, exact: true, rerolled: None };
        if plan.draws.len() > 2 {
            // Too many ways for four draws: count over samples.
            odds.exact = false;
            let mut rng = Rng::new(0x5eed);
            for _ in 0..SAMPLES {
                let Ok(it) = self.run(&plan, &mut rng) else { continue };
                // Only Orb of Alchemy gets here, and it starts from no modifier.
                let added: HashSet<usize> = it.mods.iter().filter_map(|m| m.def).collect();
                for id in &added {
                    *odds.per_mod.entry(*id).or_default() += 1.0 / SAMPLES as f64;
                }
                if added.iter().any(|d| targets.contains(d)) {
                    odds.any += 1.0 / SAMPLES as f64;
                }
            }
            return Some(odds);
        }
        // Every removal is as likely; Greater Annulment does not add, so removals here are one at most.
        let removals: Vec<Vec<usize>> =
            if plan.removals == 0 { vec![Vec::new()] } else { plan.remove.iter().map(|&i| vec![i]).collect() };
        let share = 1.0 / removals.len() as f64;
        for gone in removals {
            let it = self.without(&plan, &gone);
            it.draw_odds(&plan.draws, share, false, targets, &mut odds);
        }
        Some(odds)
    }

    /// `odds` of an abyssal bone, worked out the way `desecrate` and `reveal_options` pick.
    fn bone_odds(&self, bone: Bone, omens: &BTreeSet<Omen>, targets: &HashSet<usize>) -> Odds {
        let allowed = Self::sided(omens, Omen::SinistralNecromancy, Omen::DextralNecromancy);
        let open: Vec<u8> = [PREFIX, SUFFIX].into_iter().filter(|&g| allowed[affix_index(g)] && self.room(g)).collect();
        // Where the new modifier goes: a side with room, or (a full item) the side of the modifier it loses.
        let branches: Vec<(CraftItem, u8)> = if open.is_empty() {
            self.removable(allowed)
                .into_iter()
                .map(|i| {
                    let mut it = self.clone();
                    let affix = it.mods.remove(i).affix;
                    (it, affix)
                })
                .collect()
        } else {
            open.into_iter().map(|affix| (self.clone(), affix)).collect()
        };
        let lord = omens.iter().find_map(|o| o.lord());
        let min_level = if bone == Bone::Ancient { 40 } else { 0 };
        let share = 1.0 / branches.len().max(1) as f64;
        let mut odds = Odds { per_mod: HashMap::new(), any: 0.0, exact: true, rerolled: None };
        let mut rerolled = 0.0;
        for (it, affix) in &branches {
            let (offered, hit) = it.choice_odds(*affix, min_level, lord, targets);
            for (id, p) in offered {
                *odds.per_mod.entry(id).or_default() += share * p;
            }
            odds.any += share * hit;
            // Omen of Abyssal Echoes rolls the choices again for the same item: a second try, as likely.
            rerolled += share * (1.0 - (1.0 - hit).powi(2));
        }
        odds.rerolled = Some(rerolled);
        odds
    }

    /// How likely each modifier is to be among the choices `reveal_options` offers, and a target.
    fn choice_odds(
        &self,
        affix: u8,
        min_level: u32,
        lord: Option<&str>,
        targets: &HashSet<usize>,
    ) -> (HashMap<usize, f64>, f64) {
        let d = data();
        let fams = self.families();
        let ok = |m: &ModDef| m.affix == affix && m.lvl >= min_level && self.fits(m, &fams);
        // The usual pool by families: a choice takes its families, so one modifier of each unit at most.
        let mut units: Vec<Unit> = Vec::new();
        let mut index: HashMap<&[String], usize> = HashMap::new();
        for &(id, w) in &self.kind().mods {
            let m = &d.mods[id];
            if w == 0 || !ok(m) {
                continue;
            }
            let u = *index.entry(m.fam.as_slice()).or_insert_with(|| {
                units.push(Unit { fams: &m.fam, mods: Vec::new(), weight: 0.0, target: 0.0 });
                units.len() - 1
            });
            let w = f64::from(w);
            units[u].mods.push((id, w));
            units[u].weight += w;
            if targets.contains(&id) {
                units[u].target += w;
            }
        }
        let clash: Vec<Vec<usize>> = (0..units.len())
            .map(|i| {
                (0..units.len())
                    .filter(|&j| i == j || units[j].fams.iter().any(|f| units[i].fams.contains(f)))
                    .collect()
            })
            .collect();
        let mut draws = Draws { units: &units, clash: &clash, drawn: vec![0.0; units.len()], hit: 0.0 };
        let mut offered: HashMap<usize, f64> = HashMap::new();
        let lords: Vec<usize> = if lord.is_some() || self.ilvl >= LORD_LEVEL {
            let kind = self.kind();
            kind.desecrated
                .iter()
                .copied()
                .filter(|&id| ok(&d.mods[id]) && lord.is_none_or(|l| d.mods[id].lord == l))
                .collect()
        } else {
            Vec::new()
        };
        if lords.is_empty() {
            draws.go(&vec![true; units.len()], 3, 1.0, 1.0);
        } else {
            // One of the lords' own, as likely each, then two of the usual ones.
            let p = 1.0 / lords.len() as f64;
            for &id in &lords {
                *offered.entry(id).or_default() += p;
                let taken = &d.mods[id].fam;
                let avail: Vec<bool> = units.iter().map(|u| !u.fams.iter().any(|f| taken.contains(f))).collect();
                draws.go(&avail, 2, p, if targets.contains(&id) { 0.0 } else { 1.0 });
            }
        }
        for (u, &p) in units.iter().zip(&draws.drawn) {
            for &(id, w) in &u.mods {
                *offered.entry(id).or_default() += p * w / u.weight;
            }
        }
        (offered, draws.hit)
    }

    fn draw_odds(&self, draws: &[Draw], weight: f64, hit: bool, targets: &HashSet<usize>, odds: &mut Odds) {
        let Some((first, rest)) = draws.split_first() else {
            if hit {
                odds.any += weight;
            }
            return;
        };
        let pool = self.candidates(*first);
        let total: u64 = pool.iter().map(|&(_, w)| u64::from(w)).sum();
        if total == 0 {
            self.draw_odds(rest, weight, hit, targets, odds);
            return;
        }
        for (id, w) in pool {
            let p = weight * w as f64 / total as f64;
            *odds.per_mod.entry(id).or_default() += p;
            if rest.is_empty() {
                if hit || targets.contains(&id) {
                    odds.any += p;
                }
                continue;
            }
            let mut next = self.clone();
            next.mods.push(CraftMod::new(id, Vec::new()));
            next.draw_odds(rest, p, hit || targets.contains(&id), targets, odds);
        }
    }

    /// Reads an item copied in game (Ctrl+Alt+C) into the simulator.
    pub fn from_parsed(item: &ParsedItem) -> Result<CraftItem, &'static str> {
        let d = data();
        // Its base's pool, or (a base poe2db doesn't list yet) the first of its item class.
        let Some(kind) = d
            .kinds
            .iter()
            .position(|k| k.cls == item.item_class && k.bases.contains(&item.base))
            .or_else(|| d.kinds.iter().position(|k| k.cls == item.item_class))
        else {
            return Err(tr!("Pover has no modifier list for this item."));
        };
        if item.unidentified {
            return Err(tr!("Identify the item first."));
        }
        if item.corrupted {
            return Err(tr!("A corrupted item can't be changed."));
        }
        let rarity = match item.rarity.as_str() {
            "Normal" => Rarity::Normal,
            "Magic" => Rarity::Magic,
            "Rare" => Rarity::Rare,
            _ => return Err(tr!("Only normal, magic and rare items can be crafted.")),
        };
        let explicit = |k: ModKind| matches!(k, ModKind::Prefix | ModKind::Suffix);
        if !item.advanced && item.mods.iter().any(|m| m.kind == ModKind::Explicit) {
            return Err(tr!("Copy the item with Ctrl+Alt+C, so its prefixes and suffixes show."));
        }
        let k = &d.kinds[kind];
        let pool: Vec<usize> = k
            .mods
            .iter()
            .map(|&(id, _)| id)
            .chain(k.desecrated.iter().copied())
            .chain(k.essences.iter().map(|e| e.id))
            .collect();
        let mut out = CraftItem::new(kind, &item.base, item.item_level.unwrap_or(1));
        out.rarity = rarity;
        for m in item.mods.iter().filter(|m| explicit(m.kind)) {
            let affix = if m.kind == ModKind::Prefix { PREFIX } else { SUFFIX };
            let found = |by_name: bool| {
                pool.iter().find_map(|&id| {
                    let def = &d.mods[id];
                    let named = !by_name || m.name.as_deref().is_none_or(|n| n == def.name);
                    (def.affix == affix && named).then(|| read_values(&def.text, &m.lines).map(|v| (id, v))).flatten()
                })
            };
            let mut cm = match found(true).or_else(|| found(false)) {
                Some((id, values)) => CraftMod::new(id, values),
                None => CraftMod {
                    def: None,
                    affix,
                    values: Vec::new(),
                    copied: m.lines.clone(),
                    fractured: false,
                    desecrated: false,
                    unrevealed: None,
                },
            };
            cm.fractured = m.fractured;
            cm.desecrated = m.desecrated;
            out.mods.push(cm);
        }
        Ok(out)
    }
}

/// How likely the next step is to add each modifier, and any of the targets.
#[derive(Debug, Clone, Default)]
pub struct Odds {
    pub per_mod: HashMap<usize, f64>,
    pub any: f64,
    /// Worked out exactly, or counted over samples.
    pub exact: bool,
    /// Abyssal bones: the chance of a target with the choices rolled again once (Omen of Abyssal Echoes).
    pub rerolled: Option<f64>,
}

// ------------------------------------------------------------------ a session

/// A state of the item, with the omens used up by the step from or to it.
#[derive(Debug, Clone)]
struct Step {
    item: CraftItem,
    spent: BTreeMap<String, u32>,
    omens: Vec<Omen>,
}

/// An item being crafted: its steps can be undone and redone, and what they used up is counted.
#[derive(Debug, Clone)]
pub struct Session {
    pub item: CraftItem,
    /// Game name → how many.
    pub spent: BTreeMap<String, u32>,
    /// The states before each step, with the omens the step used up.
    history: Vec<Step>,
    /// The states undone, the next one to redo last.
    undone: Vec<Step>,
    /// Goes up with every change, so odds worked out for one state can be kept.
    pub version: u64,
}

impl Session {
    pub fn new(item: CraftItem) -> Self {
        Self { item, spent: BTreeMap::new(), history: Vec::new(), undone: Vec::new(), version: 0 }
    }

    pub fn apply(&mut self, action: &Action, omens: &BTreeSet<Omen>, rng: &mut Rng) -> Result<Outcome, &'static str> {
        let out = self.item.apply(action, omens, rng)?;
        let used = omens_used(action, omens, self.item.kind());
        let before = std::mem::replace(&mut self.item, out.item.clone());
        self.history.push(Step { item: before, spent: self.spent.clone(), omens: used });
        for u in &out.used {
            *self.spent.entry(u.clone()).or_default() += 1;
        }
        self.undone.clear();
        self.version += 1;
        Ok(out)
    }

    pub fn can_undo(&self) -> bool {
        !self.history.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.undone.is_empty()
    }

    /// Goes back one step. Returns the omens that step used up, to put them back.
    pub fn undo(&mut self) -> Option<Vec<Omen>> {
        let step = self.history.pop()?;
        let omens = step.omens.clone();
        let now = Step {
            item: std::mem::replace(&mut self.item, step.item),
            spent: std::mem::replace(&mut self.spent, step.spent),
            omens: step.omens,
        };
        self.undone.push(now);
        self.version += 1;
        Some(omens)
    }

    /// Takes the last step undone again, with the same result. Returns the omens it uses up.
    pub fn redo(&mut self) -> Option<Vec<Omen>> {
        let step = self.undone.pop()?;
        let omens = step.omens.clone();
        let before = Step {
            item: std::mem::replace(&mut self.item, step.item),
            spent: std::mem::replace(&mut self.spent, step.spent),
            omens: step.omens,
        };
        self.history.push(before);
        self.version += 1;
        Some(omens)
    }

    pub fn steps(&self) -> usize {
        self.history.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item::parse_item;

    fn kind(id: &str) -> usize {
        data().kinds.iter().position(|k| k.id == id).unwrap_or_else(|| panic!("no kind {id}"))
    }

    fn item(id: &str, ilvl: u32) -> CraftItem {
        let k = kind(id);
        CraftItem::new(k, &data().kinds[k].bases[0], ilvl)
    }

    fn none() -> BTreeSet<Omen> {
        BTreeSet::new()
    }

    fn with(omens: &[Omen]) -> BTreeSet<Omen> {
        omens.iter().copied().collect()
    }

    fn rare(id: &str, mods: usize, rng: &mut Rng) -> CraftItem {
        let mut it = item(id, 82).apply(&Action::Alchemy, &none(), rng).unwrap().item;
        while it.mods.len() < mods {
            it = it.apply(&Action::Exalted(Grade::Normal), &none(), rng).unwrap().item;
        }
        it
    }

    #[test]
    fn data_loads_with_tiers() {
        let d = data();
        assert!(d.kinds.len() > 40, "{} kinds", d.kinds.len());
        for k in &d.kinds {
            assert!(!k.bases.is_empty() && !k.mods.is_empty(), "{}", k.id);
            for g in &k.groups {
                let levels: Vec<u32> = g.tiers.iter().map(|&(id, _)| d.mods[id].lvl).collect();
                assert!(levels.windows(2).all(|w| w[0] >= w[1]), "{} {}: {levels:?}", k.id, g.label);
            }
            for e in &k.essences {
                assert!(d.mods[e.id].essence, "{} {}", k.id, e.name);
            }
        }
        let boots = &d.kinds[kind("boots_dex")];
        let lynx = d.mods.iter().position(|m| m.name == "of the Lynx" && m.text == ["+(9-12) to Dexterity"]).unwrap();
        let (tier, of) = boots.tier(lynx).unwrap();
        assert_eq!(of - tier, 1, "of the Lynx is the second lowest Dexterity tier");
        // Every base has its picture; the Abyssal Lords' modifiers have groups of their own.
        for k in &d.kinds {
            assert!(k.bases.iter().all(|b| k.art_of(b).is_some_and(|a| a.starts_with("Art/"))), "{}", k.id);
        }
        let rings = &d.kinds[kind("rings")];
        let lords: Vec<&ModGroup> = rings.groups.iter().filter(|g| g.desecrated).collect();
        assert!(!lords.is_empty());
        assert!(lords.iter().all(|g| g.tiers.iter().all(|&(id, w)| w == 0 && rings.desecrated.contains(&id))));
        assert_eq!(rings.tier(rings.desecrated[0]).map(|(t, _)| t >= 1), Some(true));
    }

    /// The bone odds against many desecrations: how often each modifier is among the choices, and a target.
    #[test]
    fn bone_odds_match_the_reveals() {
        let mut rng = Rng::new(11);
        let cases = [
            (rare("rings", 4, &mut rng), none(), Bone::Preserved),
            (rare("rings", 6, &mut rng), with(&[Omen::Liege]), Bone::Ancient),
            (rare("bows", 3, &mut rng), with(&[Omen::DextralNecromancy]), Bone::Preserved),
        ];
        let n = 6000;
        for (it, omens, bone) in cases {
            let k = it.kind();
            // A usual modifier and one of the lords' as targets.
            let targets: HashSet<usize> = [k.mods[5].0, k.desecrated[0]].into_iter().collect();
            let action = Action::Desecrate(bone);
            let odds = it.odds(&action, &omens, &targets).unwrap();
            assert!(odds.exact);
            let sum: f64 = odds.per_mod.values().sum();
            assert!((sum - 3.0).abs() < 1e-9, "three choices: {sum}");
            let (mut seen, mut hit) = (HashMap::<usize, f64>::new(), 0.0);
            for _ in 0..n {
                let out = it.apply(&action, &omens, &mut rng).unwrap().item;
                let u = out.mods.iter().find_map(|m| m.unrevealed.as_ref()).unwrap();
                for &id in &u.options {
                    *seen.entry(id).or_default() += 1.0 / n as f64;
                }
                if u.options.iter().any(|id| targets.contains(id)) {
                    hit += 1.0 / n as f64;
                }
            }
            for (id, &p) in odds.per_mod.iter().chain(&seen) {
                let (want, got) = (odds.per_mod.get(id).copied().unwrap_or(0.0), seen.get(id).copied().unwrap_or(0.0));
                assert!(
                    (want - got).abs() < 0.025,
                    "{} {}: {want} worked out, {got} seen ({p})",
                    k.id,
                    data().mods[*id].name
                );
            }
            assert!((odds.any - hit).abs() < 0.025, "{}: {} worked out, {hit} seen", k.id, odds.any);
            let again = odds.rerolled.unwrap();
            assert!(again >= odds.any && again <= 2.0 * odds.any + 1e-9);
        }
        // Ancient bones offer modifiers of level 40 or more.
        let it = rare("rings", 3, &mut rng);
        let odds = it.odds(&Action::Desecrate(Bone::Ancient), &none(), &HashSet::new()).unwrap();
        assert!(odds.per_mod.keys().all(|&id| data().mods[id].lvl >= 40));
        assert!(it.odds(&Action::Desecrate(Bone::Gnawed), &none(), &HashSet::new()).is_none(), "item level 82");
    }

    #[test]
    fn values_roll_in_range_and_fill_the_text() {
        let text = vec!["Adds (8-12) to (14-21) Physical Damage".to_string(), "(0.75-1) charges".to_string()];
        let mut rng = Rng::new(7);
        for _ in 0..200 {
            let v = roll(&text, &mut rng);
            assert!((8.0..=12.0).contains(&v[0]) && (14.0..=21.0).contains(&v[1]) && (0.75..=1.0).contains(&v[2]));
            assert_eq!(v[2], (v[2] * 100.).round() / 100.);
        }
        assert_eq!(fill(&text, &[9., 20., 0.8]), ["Adds 9 to 20 Physical Damage", "0.8 charges"]);
        assert_eq!(template(&text), "Adds # to # Physical Damage / # charges");
        assert_eq!(read_values(&text[..1], &["Adds 9 to 20 Physical Damage".into()]), Some(vec![9., 20.]));
        assert_eq!(read_values(&text[..1], &["Adds 9 to 20 Fire Damage".into()]), None);
    }

    #[test]
    fn magic_then_rare() {
        let mut rng = Rng::new(1);
        let it = item("boots_dex", 82);
        assert!(it.check(&Action::Augmentation(Grade::Normal), &none()).is_err());
        let it = it.apply(&Action::Transmutation(Grade::Normal), &none(), &mut rng).unwrap().item;
        assert_eq!((it.rarity, it.mods.len()), (Rarity::Magic, 1));
        let it = it.apply(&Action::Augmentation(Grade::Normal), &none(), &mut rng).unwrap().item;
        assert_eq!((it.count(PREFIX), it.count(SUFFIX)), (1, 1));
        assert!(it.check(&Action::Augmentation(Grade::Normal), &none()).is_err(), "magic is full");
        let it = it.apply(&Action::Regal(Grade::Normal), &none(), &mut rng).unwrap().item;
        assert_eq!((it.rarity, it.mods.len()), (Rarity::Rare, 3));
        let mut it = it;
        for _ in 0..3 {
            it = it.apply(&Action::Exalted(Grade::Normal), &none(), &mut rng).unwrap().item;
        }
        assert_eq!((it.count(PREFIX), it.count(SUFFIX)), (3, 3));
        assert!(it.check(&Action::Exalted(Grade::Normal), &none()).is_err(), "rare is full");
        let fams: Vec<&str> = it.mods.iter().flat_map(|m| m.def().unwrap().fam.iter().map(String::as_str)).collect();
        let unique: HashSet<&str> = fams.iter().copied().collect();
        assert_eq!(fams.len(), unique.len(), "one modifier per family");
        assert!(it.mods.iter().all(|m| m.level().unwrap() <= 82));
    }

    #[test]
    fn better_orbs_and_item_level_set_the_levels() {
        let mut rng = Rng::new(2);
        for _ in 0..50 {
            let it = item("rings", 82).apply(&Action::Transmutation(Grade::Perfect), &none(), &mut rng).unwrap().item;
            assert!(it.mods[0].level().unwrap() >= 70);
            let low = item("rings", 20).apply(&Action::Transmutation(Grade::Normal), &none(), &mut rng).unwrap().item;
            assert!(low.mods[0].level().unwrap() <= 20);
        }
        assert!(item("rings", 30).check(&Action::Transmutation(Grade::Perfect), &none()).is_err());
    }

    #[test]
    fn omens_steer_the_orbs() {
        let mut rng = Rng::new(3);
        for _ in 0..30 {
            let it = rare("helmets_int", 4, &mut rng);
            let p = it.count(PREFIX);
            let out = it.apply(&Action::Exalted(Grade::Normal), &with(&[Omen::SinistralExaltation]), &mut rng);
            match out {
                Ok(o) => {
                    assert_eq!(o.item.count(PREFIX), p + 1);
                    assert!(o.used.contains(&"Omen of Sinistral Exaltation".to_string()));
                }
                Err(_) => assert_eq!(p, 3),
            }
            if it.mods.len() <= 4 {
                let two =
                    it.apply(&Action::Exalted(Grade::Normal), &with(&[Omen::GreaterExaltation]), &mut rng).unwrap();
                assert_eq!(two.item.mods.len(), it.mods.len() + 2);
            }
            let s = it.count(SUFFIX);
            let chaos = it.apply(&Action::Chaos(Grade::Normal), &with(&[Omen::DextralErasure]), &mut rng).unwrap().item;
            assert_eq!(chaos.mods.len(), it.mods.len());
            assert!(chaos.count(SUFFIX) <= s, "only a suffix leaves");
            let gone = it.apply(&Action::Annulment, &with(&[Omen::GreaterAnnulment]), &mut rng).unwrap().item;
            assert_eq!(gone.mods.len(), it.mods.len() - 2);
        }
        let alch =
            item("amulets", 82).apply(&Action::Alchemy, &with(&[Omen::SinistralAlchemy]), &mut rng).unwrap().item;
        assert_eq!((alch.count(PREFIX), alch.count(SUFFIX)), (3, 1));
        // An omen for another orb stays on.
        let o = item("amulets", 82).apply(&Action::Alchemy, &with(&[Omen::Whittling]), &mut rng).unwrap();
        assert_eq!(o.used, ["Orb of Alchemy"]);
    }

    #[test]
    fn whittling_and_fractures() {
        let mut rng = Rng::new(4);
        for _ in 0..30 {
            let it = rare("gloves_str", 5, &mut rng);
            let low = it.mods.iter().filter_map(|m| m.level()).min().unwrap();
            let plan = it.plan(&Action::Chaos(Grade::Normal), &with(&[Omen::Whittling])).unwrap();
            assert!(plan.remove.iter().all(|&i| it.mods[i].level() == Some(low)));
            let fr = it.apply(&Action::Fracturing, &none(), &mut rng).unwrap().item;
            let at = fr.mods.iter().position(|m| m.fractured).unwrap();
            let kept = fr.mods[at].clone();
            let mut x = fr;
            for _ in 0..10 {
                x = x.apply(&Action::Chaos(Grade::Normal), &none(), &mut rng).unwrap().item;
                assert!(x.mods.contains(&kept), "a fractured modifier stays");
            }
            assert!(x.check(&Action::Fracturing, &none()).is_err());
        }
    }

    #[test]
    fn essences() {
        let mut rng = Rng::new(5);
        let k = &data().kinds[kind("body_armours_str")];
        let magic =
            item("body_armours_str", 82).apply(&Action::Transmutation(Grade::Normal), &none(), &mut rng).unwrap().item;
        let names = k.essence_names(Rarity::Magic);
        assert!(names.contains(&"Essence of the Body"));
        let body = Action::Essence("Essence of the Body".into());
        match magic.apply(&body, &none(), &mut rng) {
            Ok(o) => {
                assert_eq!(o.item.rarity, Rarity::Rare);
                assert!(o.item.mods.iter().any(|m| m.def().unwrap().essence));
            }
            Err(e) => assert!(magic.mods[0].def().unwrap().fam.contains(&"IncreasedLife".to_string()), "{e}"),
        }
        let rare = rare("body_armours_str", 6, &mut rng);
        let perfect = k.essence_names(Rarity::Rare)[0].to_string();
        if let Ok(o) = rare.apply(&Action::Essence(perfect.clone()), &with(&[Omen::DextralCrystallisation]), &mut rng) {
            assert_eq!(o.item.mods.len(), 6);
            assert!(o.item.mods.iter().any(|m| m.def().unwrap().essence));
        }
    }

    #[test]
    fn desecration_and_reveal() {
        let mut rng = Rng::new(6);
        let it = rare("rings", 6, &mut rng);
        let liege = with(&[Omen::Liege]);
        let out = it.apply(&Action::Desecrate(Bone::Preserved), &liege, &mut rng).unwrap();
        assert_eq!(out.used, ["Preserved Collarbone", "Omen of the Liege"]);
        let it = out.item;
        assert_eq!(it.mods.len(), 6, "a full item loses one first");
        let at = it.mods.iter().position(|m| m.unrevealed.is_some()).unwrap();
        let options = it.mods[at].unrevealed.as_ref().unwrap().options.clone();
        assert_eq!(options.len(), 3);
        assert_eq!(data().mods[options[0]].lord, "amanamu");
        assert!(it.check(&Action::Desecrate(Bone::Preserved), &none()).is_err(), "one desecrated modifier");
        let again = it.apply(&Action::Reroll(at), &none(), &mut rng).unwrap().item;
        assert!(again.check(&Action::Reroll(at), &none()).is_err());
        let shown = it.apply(&Action::Reveal { at, pick: 1 }, &none(), &mut rng).unwrap().item;
        assert_eq!(shown.mods[at].def, Some(options[1]));
        assert!(shown.mods[at].desecrated);
        let light = shown.apply(&Action::Annulment, &with(&[Omen::Light]), &mut rng).unwrap().item;
        assert!(light.mods.iter().all(|m| !m.desecrated));
        assert!(
            item("rings", 70)
                .apply(&Action::Alchemy, &none(), &mut rng)
                .unwrap()
                .item
                .check(&Action::Desecrate(Bone::Gnawed), &none())
                .is_err()
        );
    }

    #[test]
    fn odds_add_up() {
        let mut rng = Rng::new(8);
        let it = rare("bows", 4, &mut rng);
        let targets: HashSet<usize> = HashSet::new();
        let one = it.odds(&Action::Exalted(Grade::Normal), &none(), &targets).unwrap();
        let sum: f64 = one.per_mod.values().sum();
        assert!((sum - 1.0).abs() < 1e-9, "{sum}");
        // A target's chance is its share of the weights.
        let pool = it.candidates(Draw { gens: [true, true], min_lvl: 0, homog: false });
        let total: f64 = pool.iter().map(|&(_, w)| w as f64).sum();
        let (id, w) = pool[0];
        let hit = it.odds(&Action::Exalted(Grade::Normal), &none(), &HashSet::from([id])).unwrap();
        assert!((hit.any - w as f64 / total).abs() < 1e-9);
        let two = it.odds(&Action::Exalted(Grade::Normal), &with(&[Omen::GreaterExaltation]), &targets).unwrap();
        let sum: f64 = two.per_mod.values().sum();
        assert!((sum - 2.0).abs() < 1e-9, "{sum}");
        let chaos = it.odds(&Action::Chaos(Grade::Normal), &none(), &targets).unwrap();
        assert!((chaos.per_mod.values().sum::<f64>() - 1.0).abs() < 1e-9);
        let alch = item("bows", 82).odds(&Action::Alchemy, &none(), &targets).unwrap();
        assert!(!alch.exact && (alch.per_mod.values().sum::<f64>() - 4.0).abs() < 0.01);
        assert!(it.odds(&Action::Divine, &none(), &targets).is_none());
    }

    #[test]
    fn reads_a_copied_item() {
        let text = "Item Class: Bows
Rarity: Rare
Grim Bane
Shortbow
--------
Item Level: 70
--------
{ Prefix Modifier \"Honed\" (Tier: 6) — Damage, Physical, Attack }
Adds 10(8-12) to 20(14-21) Physical Damage
{ Suffix Modifier \"of Skill\" (Tier: 6) — Attack, Speed }
6(5-7)% increased Attack Speed
{ Fractured Suffix Modifier \"of the Lynx\" (Tier: 7) — Attribute }
+10(9-12) to Dexterity
{ Prefix Modifier \"Unknown\" }
Something no pool has";
        let parsed = parse_item(text).unwrap();
        let it = CraftItem::from_parsed(&parsed).unwrap();
        assert_eq!((it.rarity, it.ilvl, it.mods.len()), (Rarity::Rare, 70, 4));
        assert_eq!(it.mods[0].lines(), ["Adds 10 to 20 Physical Damage"]);
        assert_eq!(it.mods[0].values, [10., 20.]);
        assert_eq!(it.mods[1].def().unwrap().name, "of Skill");
        assert!(it.mods[2].fractured && it.mods[2].def.is_some());
        assert_eq!((it.mods[3].def, it.mods[3].lines()), (None, vec!["Something no pool has".to_string()]));
        let mut corrupted = parsed.clone();
        corrupted.corrupted = true;
        assert!(CraftItem::from_parsed(&corrupted).is_err());
    }

    /// With the trade site's lists (`POVER_TRADE_DIR`, as in `item_lang`), most pool lines read in Portuguese.
    #[test]
    #[ignore]
    fn pool_in_portuguese() {
        let dir = std::path::PathBuf::from(std::env::var("POVER_TRADE_DIR").expect("POVER_TRADE_DIR"));
        let read = |f: &str| std::fs::read_to_string(dir.join(f)).unwrap();
        let d = PtDicts::from_trade(
            &read("trade-br-stats.json"),
            &read("trade-stats.json"),
            &read("trade-br-items.json"),
            &read("trade-items.json"),
            &read("trade-br-static.json"),
            &read("trade-static.json"),
        )
        .unwrap();
        let k = &data().kinds[kind("boots_dex")];
        let (mut ok, mut lines) = (0, 0);
        for &(id, _) in &k.mods {
            let text = &data().mods[id].text;
            let pt = pt_ranged(text, &d);
            for (en, pt) in text.iter().zip(&pt) {
                lines += 1;
                if en != pt && range_texts(en) == range_texts(pt) {
                    ok += 1;
                } else {
                    println!("stays English: {en}");
                }
            }
        }
        println!("{ok} of {lines} lines in Portuguese, e.g. {:?}", pt_ranged(&data().mods[k.mods[0].0].text, &d));
        assert!(ok * 10 >= lines * 8, "{ok} of {lines}");
    }

    #[test]
    fn session_counts_and_undoes() {
        let mut rng = Rng::new(9);
        let mut s = Session::new(item("belts", 82));
        s.apply(&Action::Transmutation(Grade::Greater), &none(), &mut rng).unwrap();
        s.apply(&Action::Regal(Grade::Normal), &with(&[Omen::SinistralCoronation, Omen::Light]), &mut rng).unwrap();
        assert_eq!(s.spent["Greater Orb of Transmutation"], 1);
        assert_eq!(s.spent["Omen of Sinistral Coronation"], 1);
        assert!(!s.spent.contains_key("Omen of Light"));
        let rare = s.item.clone();
        assert_eq!(s.undo(), Some(vec![Omen::SinistralCoronation]), "the omen comes back");
        assert_eq!(s.item.rarity, Rarity::Magic);
        assert!(!s.spent.contains_key("Regal Orb"));
        assert_eq!(s.steps(), 1);
        // Redo takes the same step again, with the same result.
        assert!(s.can_redo());
        assert_eq!(s.redo(), Some(vec![Omen::SinistralCoronation]));
        assert_eq!(s.item, rare);
        assert_eq!((s.steps(), s.spent["Regal Orb"]), (2, 1));
        assert_eq!(s.redo(), None);
        // A new step drops what was undone.
        s.undo();
        s.undo();
        assert_eq!((s.steps(), s.item.rarity), (0, Rarity::Normal));
        s.apply(&Action::Transmutation(Grade::Normal), &none(), &mut rng).unwrap();
        assert!(!s.can_redo());
    }
}
