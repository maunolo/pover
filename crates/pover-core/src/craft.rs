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
//!
//! Also from the community rather than the game: the Vaal Orb's four outcomes as equally likely, and Omen of
//! Catalysing Exaltation making the modifiers of the quality's type 1 + 0.2 × quality times as likely.
//!
//! The Conquerors of Wraeclast's Forgemarks and Bloodmarks (1.0) follow their keywords' text. Guesses where it says
//! nothing: a Forgemark becomes a modifier of the side it replaced, by weight, and a Bloodmark's Bloodforged
//! modifiers are each as likely.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::LazyLock;

use regex::Regex;
use serde::Deserialize;

use crate::augment;
use crate::item::{ModKind, ParsedItem, covers_class};
use crate::item_lang::PtDicts;
use crate::tr;

pub(crate) const CRAFT_JSON: &str = include_str!("../../../data/craft-mods.json");
const BASE_STATS_JSON: &str = include_str!("../../../data/base-stats.json");

/// Modifier generation types, as poe2db numbers them.
pub const PREFIX: u8 = 1;
pub const SUFFIX: u8 = 2;

/// Samples drawn when the odds of a step can't be worked out exactly (Orb of Alchemy's four modifiers).
const SAMPLES: usize = 4000;
/// The Reforging Bench's draws are cheap: more of them, so equal chances read as equal.
const REFORGE_SAMPLES: usize = 40_000;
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
    /// Abyssal Lord of a desecrated modifier only they give: "amanamu", "kurgal" or "ulaman".
    #[serde(default)]
    pub lord: String,
    /// A crafted modifier: from an essence, an alloy or a Liquid Emotion.
    #[serde(default)]
    pub essence: bool,
    /// As poe2db tags it: "life", "fire"... Catalyst quality enhances the modifiers of its tags.
    #[serde(default)]
    pub tags: Vec<String>,
    /// Faction of a Bloodforged modifier (a Bloodmark reforged): "karui", "ezomyte", "maraketh" or "vampire".
    #[serde(default)]
    pub blood: String,
}

#[derive(Debug, Deserialize)]
pub struct EssenceDef {
    pub name: String,
    #[serde(rename = "mod")]
    pub id: usize,
    /// Perfect and corrupted essences, alloys and Liquid Emotions remove a modifier of a rare item first; the other
    /// essences make a magic item rare.
    pub removes: bool,
    /// "alloy", "liquid" (a Liquid Emotion), or empty for an essence.
    #[serde(default)]
    src: String,
}

/// What adds a crafted modifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Crafted {
    Essence,
    /// From Remnants (Runes of Aldur): replaces a modifier, as a Perfect essence does.
    Alloy,
    /// On jewels: replaces a modifier.
    Liquid,
}

impl EssenceDef {
    pub fn source(&self) -> Crafted {
        match self.src.as_str() {
            "alloy" => Crafted::Alloy,
            "liquid" => Crafted::Liquid,
            _ => Crafted::Essence,
        }
    }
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
    /// Each base's implicit modifier lines with their roll ranges, as `bases`: "(2-4) Life Regeneration per
    /// second", "-1 Prefix Modifier allowed"...
    #[serde(default)]
    pub implicits: Vec<Vec<String>>,
    /// (modifier, spawn weight).
    pub mods: Vec<(usize, u32)>,
    #[serde(default)]
    pub desecrated: Vec<usize>,
    /// The Bloodforged modifiers a Bloodmark can become (Conquerors of Wraeclast), each as likely.
    #[serde(default)]
    pub bloodmarks: Vec<usize>,
    #[serde(default)]
    pub essences: Vec<EssenceDef>,
    /// The enchantments a Vaal Orb can add, each as likely.
    #[serde(default)]
    pub enchants: Vec<usize>,
    /// What an Orb of Sacrifice upgrades each of `enchants` into (the same family, larger values), as `enchants`.
    #[serde(default)]
    pub upgrades: Vec<Option<usize>>,
    /// Equivalent resistance modifiers, as fluxes turn them: [fire, cold, lightning, chaos], -1 where none.
    #[serde(default)]
    pub flux: Vec<[i64; 4]>,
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
    /// Bloodforged modifiers, only from a Bloodmark (no spawn weight either).
    pub blood: bool,
}

impl KindDef {
    /// The picture of a base, on poe2db's image server.
    pub fn art_of(&self, base: &str) -> Option<&str> {
        let i = self.bases.iter().position(|b| b == base)?;
        self.art.get(i).map(String::as_str).filter(|a| !a.is_empty())
    }

    /// A base's implicit modifier lines, with their roll ranges.
    pub fn implicits_of(&self, base: &str) -> &[String] {
        let i = self.bases.iter().position(|b| b == base);
        i.and_then(|i| self.implicits.get(i)).map_or(&[], Vec::as_slice)
    }

    /// How many more prefixes and suffixes a base allows, from its implicits: [-1, -1] on an Absent Amulet ("-1
    /// Prefix Modifier allowed", "-1 Suffix Modifier allowed"), [2, -2] on a Penumbra Ring.
    pub fn allowed(&self, base: &str) -> [i32; 2] {
        let mut out = [0, 0];
        for line in self.implicits_of(base) {
            let Some((n, rest)) = line.split_once(' ') else { continue };
            let Ok(n) = n.parse::<i32>() else { continue };
            let side = match rest.trim_end_matches(" allowed").trim_end_matches('s') {
                "Prefix Modifier" => 0,
                "Suffix Modifier" => 1,
                _ => continue,
            };
            out[side] += n;
        }
        out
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

    /// Names of the essences (or alloys, or Liquid Emotions) that work on an item of this rarity, in the data's order.
    pub fn essence_names(&self, rarity: Rarity, source: Crafted) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        for e in self.essences.iter().filter(|e| e.source() == source) {
            let fits = if e.removes { rarity == Rarity::Rare } else { rarity == Rarity::Magic };
            if fits && !out.contains(&e.name.as_str()) {
                out.push(&e.name);
            }
        }
        out
    }

    pub fn is_jewel(&self) -> bool {
        self.cls == "Jewels"
    }

    /// Catalysts work on rings and amulets, and (refined ones) on jewels.
    pub fn takes_catalysts(&self) -> bool {
        matches!(self.cls.as_str(), "Rings" | "Amulets") || self.is_jewel()
    }

    /// Armour, weapons and off-hands (not quivers) have augment sockets for runes.
    pub fn takes_runes(&self) -> bool {
        matches!(self.group.as_str(), "Armour" | "Weapons" | "Off-hand") && self.cls != "Quivers"
    }

    /// What the Vaal Orb's fourth outcome does on this kind.
    pub fn vaal_special(&self) -> VaalSpecial {
        if self.is_jewel() {
            return VaalSpecial::Affix;
        }
        match (self.group.as_str(), self.cls.as_str()) {
            ("Armour", _) => VaalSpecial::Socket,
            ("Off-hand", "Quivers") => VaalSpecial::Nothing,
            ("Off-hand", _) => VaalSpecial::Socket,
            ("Weapons", "Wands" | "Staves") => VaalSpecial::Quality,
            ("Weapons", "Sceptres") => VaalSpecial::Nothing,
            ("Weapons", _) => VaalSpecial::Socket,
            _ => VaalSpecial::Nothing,
        }
    }

    /// Abyssal bone part for this kind: weapons and quivers take jawbones, armour ribs, jewellery collarbones.
    /// The upgrade of a corruption enchantment, if it has one (an upgraded one has none).
    pub fn upgrade_of(&self, enchant: usize) -> Option<usize> {
        let i = self.enchants.iter().position(|&e| e == enchant)?;
        self.upgrades.get(i).copied().flatten()
    }

    /// The Orb of Sacrifice for items of this kind.
    pub fn sacrifice_name(&self) -> &'static str {
        if self.is_jewel() {
            return "Yugul's Orb of Sacrifice";
        }
        match self.bone() {
            Some("Jawbone") => "Yaomac's Orb of Sacrifice",
            Some("Collarbone") => "Kamasa's Orb of Sacrifice",
            _ => "Kopec's Orb of Sacrifice",
        }
    }

    pub fn bone(&self) -> Option<&'static str> {
        match self.group.as_str() {
            "Weapons" => Some("Jawbone"),
            "Off-hand" if self.cls == "Quivers" => Some("Jawbone"),
            "Armour" | "Off-hand" => Some("Rib"),
            "Jewellery" => Some("Collarbone"),
            _ => None,
        }
    }

    /// The Conquerors of Wraeclast's currency that puts this mark on items of this kind, if one does: Iron and
    /// Sanguar Resin for weapons and quivers, Hide and Sanguar Thread for armour, off-hands and belts, Gold and Sanguar Oil for rings and
    /// amulets, Raw Bloodstone (a plain Forgemark) for jewels. A Bloodvial only where its faction has Bloodforged
    /// modifiers for the kind.
    pub fn mark_currency(&self, mark: Mark) -> Option<&'static str> {
        if let Mark::Blood(f) = mark {
            return self.bloodmarks.iter().any(|&id| data().mods[id].blood == f.id()).then(|| f.vial_name());
        }
        let names: [&'static str; 4] = if self.is_jewel() {
            ["Raw Bloodstone", "", "", ""]
        } else if self.group == "Weapons" || self.cls == "Quivers" {
            ["Crimson Iron", "Sanguine Iron", "Sovereign Iron", "Sanguar Resin"]
        } else if matches!(self.group.as_str(), "Armour" | "Off-hand") || self.cls == "Belts" {
            ["Scarlet Hide", "Incurable Hide", "Undying Hide", "Sanguar Thread"]
        } else if matches!(self.cls.as_str(), "Rings" | "Amulets") {
            ["Vermilion Gold", "Auric Gold", "Eternal Gold", "Sanguar Oil"]
        } else {
            return None;
        };
        let name = match mark {
            Mark::Forge(g) => names[g as usize],
            _ => names[3],
        };
        Some(name).filter(|n| !n.is_empty())
    }

    /// The marks some currency puts on items of this kind.
    pub fn marks(&self) -> Vec<Mark> {
        Mark::all().into_iter().filter(|&m| self.mark_currency(m).is_some()).collect()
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

/// A base's defences, augment socket limit and most quality, from the game's base data as Path of Building ships it
/// (`data/base-stats.json`, see `tools/gen_base_stats.py`). Zero where the base has none.
#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct BaseStats {
    pub armour: f64,
    pub evasion: f64,
    pub es: f64,
    /// Runic Ward (Runeforged bases, 1.0).
    pub ward: f64,
    /// A shield's block chance, in percent.
    pub block: f64,
    pub sockets: u32,
    pub quality: u32,
    /// A weapon's damage, [min, max] by type; zero where it has none.
    pub phys: [f64; 2],
    pub fire: [f64; 2],
    pub cold: [f64; 2],
    pub lightning: [f64; 2],
    pub chaos: [f64; 2],
    /// A weapon's critical hit chance, in percent.
    pub crit: f64,
    /// A weapon's attacks per second.
    pub aps: f64,
}

/// A weapon's numbers as its tooltip shows them, with its modifiers, augments and quality.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct WeaponStats {
    pub phys: [f64; 2],
    /// Fire, cold and lightning together.
    pub ele: [f64; 2],
    pub chaos: [f64; 2],
    pub aps: f64,
    pub crit: f64,
}

impl WeaponStats {
    fn dps_of(&self, d: [f64; 2]) -> f64 {
        (d[0] + d[1]) / 2.0 * self.aps
    }
    pub fn pdps(&self) -> f64 {
        self.dps_of(self.phys)
    }
    pub fn edps(&self) -> f64 {
        self.dps_of(self.ele)
    }
    pub fn cdps(&self) -> f64 {
        self.dps_of(self.chaos)
    }
    pub fn dps(&self) -> f64 {
        self.pdps() + self.edps() + self.cdps()
    }
}

static LOCAL_ADDS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^Adds (\d+(?:\.\d+)?) to (\d+(?:\.\d+)?) (Physical|Fire|Cold|Lightning|Chaos) Damage$").unwrap()
});
static LOCAL_INC: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(\d+(?:\.\d+)?)% (increased|reduced) (Physical Damage|Attack Speed|Critical Hit Chance)$").unwrap()
});
static LOCAL_CRIT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\+(\d+(?:\.\d+)?)% to Critical Hit Chance$").unwrap());

#[derive(Deserialize)]
struct RawBaseStats {
    bases: HashMap<String, BaseStats>,
}

static BASE_STATS: LazyLock<HashMap<String, BaseStats>> =
    LazyLock::new(|| match serde_json::from_str::<RawBaseStats>(BASE_STATS_JSON) {
        Ok(raw) => raw.bases,
        Err(err) => {
            log::error!("data/base-stats.json: {err}");
            HashMap::new()
        }
    });

/// A base's stats (all zero for a base the data doesn't list).
pub fn base_stats(base: &str) -> BaseStats {
    BASE_STATS.get(base).copied().unwrap_or_default()
}

/// A defence of the item itself, as its tooltip shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Defence {
    Armour,
    Evasion,
    EnergyShield,
    Ward,
    Block,
}

impl Defence {
    pub const ALL: [Defence; 5] =
        [Defence::Armour, Defence::Evasion, Defence::EnergyShield, Defence::Ward, Defence::Block];

    /// Its key among the game words (`i18n::game_word`).
    pub fn word(self) -> &'static str {
        match self {
            Defence::Armour => "armour",
            Defence::Evasion => "evasion_rating",
            Defence::EnergyShield => "energy_shield",
            Defence::Ward => "runic_ward",
            Defence::Block => "block_chance",
        }
    }

    fn of(self, s: &BaseStats) -> f64 {
        match self {
            Defence::Armour => s.armour,
            Defence::Evasion => s.evasion,
            Defence::EnergyShield => s.es,
            Defence::Ward => s.ward,
            Defence::Block => s.block,
        }
    }
}

/// One defence of the item: the base's value and the item's, with its modifiers, augments and quality.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DefenceValue {
    pub defence: Defence,
    pub base: f64,
    pub value: f64,
}

/// One defence's total, step by step: (base + flat) x (1 + increased %) x (1 + quality %).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DefenceBreakdown {
    pub defence: Defence,
    pub base: f64,
    pub flat: f64,
    /// Increased %, all lines added together.
    pub increased: f64,
    pub quality: u32,
    pub value: f64,
}

/// What adds to the item's defences: a modifier, an enchantment or a socketed augment (by position), or the quality.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DefenceSource {
    Mod(usize),
    Enchant(usize),
    Socket(usize),
    Quality,
}

static FLAT_DEFENCE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\+(\d+(?:\.\d+)?) to (Armour|Evasion Rating|maximum Energy Shield|maximum Runic Ward)$").unwrap()
});
static MORE_DEFENCE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^(\d+(?:\.\d+)?)% (increased|reduced) (Armour|Evasion Rating|Energy Shield|Runic Ward|Block chance|Armour and Evasion(?: Rating)?|Armour and Energy Shield|Evasion and Energy Shield|Armour, Evasion and Energy Shield)$",
    )
    .unwrap()
});
static FLAT_BLOCK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\+(\d+(?:\.\d+)?)% to Block chance$").unwrap());

/// What a line of the item adds to its own defences: (defence, flat, increased %) for each one it changes. On armour
/// these are local: "+40 to Armour", "30% increased Armour and Evasion", a rune's "16% increased Armour, Evasion and
/// Energy Shield". Global ones ("increased Global Evasion Rating") don't change the item's own.
fn local_defence(line: &str) -> Vec<(Defence, f64, f64)> {
    use Defence::*;
    if let Some(c) = FLAT_DEFENCE.captures(line) {
        let v: f64 = c[1].parse().unwrap_or(0.0);
        let d = match &c[2] {
            "Armour" => Armour,
            "Evasion Rating" => Evasion,
            "maximum Energy Shield" => EnergyShield,
            _ => Ward,
        };
        return vec![(d, v, 0.0)];
    }
    if let Some(c) = FLAT_BLOCK.captures(line) {
        return vec![(Block, c[1].parse().unwrap_or(0.0), 0.0)];
    }
    let Some(c) = MORE_DEFENCE.captures(line) else { return Vec::new() };
    let v: f64 = c[1].parse::<f64>().unwrap_or(0.0) * if &c[2] == "reduced" { -1.0 } else { 1.0 };
    let what: &[Defence] = match &c[3] {
        "Armour" => &[Armour],
        "Evasion Rating" => &[Evasion],
        "Energy Shield" => &[EnergyShield],
        "Runic Ward" => &[Ward],
        "Block chance" => &[Block],
        "Armour and Energy Shield" => &[Armour, EnergyShield],
        "Evasion and Energy Shield" => &[Evasion, EnergyShield],
        "Armour, Evasion and Energy Shield" => &[Armour, Evasion, EnergyShield],
        _ => &[Armour, Evasion],
    };
    what.iter().map(|&d| (d, 0.0, v)).collect()
}

/// Rounded as Path of Building rounds the item's defences (half up).
fn round_half_up(x: f64) -> f64 {
    (x + 0.5).floor()
}

fn build_groups(mods: &[ModDef], kind: &mut KindDef) {
    let mut index: HashMap<(bool, u8, String), usize> = HashMap::new();
    let mut groups: Vec<ModGroup> = Vec::new();
    // The usual pool, then the Abyssal Lords' own modifiers and the Bloodforged ones (in groups of their own, after
    // the others).
    let pool = kind
        .mods
        .iter()
        .map(|&(id, w)| (id, w, false))
        .chain(kind.desecrated.iter().map(|&id| (id, 0, true)))
        .chain(kind.bloodmarks.iter().map(|&id| (id, 0, false)));
    for (id, w, desecrated) in pool {
        let d = &mods[id];
        let label = template(&d.text);
        let blood = !d.blood.is_empty();
        let key = (desecrated || blood, d.affix, format!("{}|{}|{label}", d.blood, d.fam.join(",")));
        let g = *index.entry(key).or_insert_with(|| {
            groups.push(ModGroup { affix: d.affix, label, tiers: Vec::new(), desecrated, blood });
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
/// A roll range (its ends captured) or a fixed number: the values in a modifier's line.
static VALUE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\((-?\d+(?:\.\d+)?)-(-?\d+(?:\.\d+)?)\)|\d+(?:\.\d+)?").unwrap());

/// A value raised by catalyst quality, rounded toward zero to its decimals as the game does.
fn quality_boost(v: f64, quality: u32, decimals: usize) -> f64 {
    let scale = 10f64.powi(decimals as i32);
    let x = v * (1.0 + f64::from(quality) / 100.0) * scale;
    (x.abs() + 1e-9).floor().copysign(x) / scale
}

/// A fixed number of a modifier's line raised by catalyst quality: "3" is "4" at 40%.
fn boost_number(number: &str, quality: u32) -> String {
    let dec = decimals(number);
    format_value(quality_boost(number.parse().unwrap_or(0.), quality, dec), dec)
}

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

/// The roll ranges of a modifier's lines, in order: (lowest, highest, decimals) for each.
pub fn ranges(text: &[String]) -> Vec<(f64, f64, usize)> {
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

/// Values rolled within the lines' ranges, each as likely.
pub fn roll(text: &[String], rng: &mut Rng) -> Vec<f64> {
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

/// Catalyst quality types: each enhances the modifiers of some tags, on rings and amulets (and, refined, on jewels).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Catalyst {
    Flesh,
    Neural,
    Carapace,
    UulNetol,
    Xoph,
    Tul,
    Esh,
    Chayula,
    Reaver,
    Sibilant,
    Skittering,
    Adaptive,
    Necrotic,
}

/// Most catalyst quality an item can have, without "+X% to Maximum Quality" (`CraftItem::catalyst_limit`).
pub const MAX_QUALITY: u32 = 20;

/// Essences whose modifier comes fractured (1.0): the Essence of the Breach's "+20% to Maximum Quality", and the
/// "+1 Prefix/Suffix Modifier allowed" of the Ancient Contempt emotions on time-lost jewels.
const FRACTURED_ESSENCES: [&str; 3] =
    ["Essence of the Breach", "Ancient Potent Liquid Contempt", "Ancient Liquid Contempt"];

impl Catalyst {
    pub const ALL: [Catalyst; 13] = [
        Catalyst::Flesh,
        Catalyst::Neural,
        Catalyst::Carapace,
        Catalyst::UulNetol,
        Catalyst::Xoph,
        Catalyst::Tul,
        Catalyst::Esh,
        Catalyst::Chayula,
        Catalyst::Reaver,
        Catalyst::Sibilant,
        Catalyst::Skittering,
        Catalyst::Adaptive,
        Catalyst::Necrotic,
    ];

    fn word(self) -> &'static str {
        match self {
            Catalyst::Flesh => "Flesh",
            Catalyst::Neural => "Neural",
            Catalyst::Carapace => "Carapace",
            Catalyst::UulNetol => "Uul-Netol's",
            Catalyst::Xoph => "Xoph's",
            Catalyst::Tul => "Tul's",
            Catalyst::Esh => "Esh's",
            Catalyst::Chayula => "Chayula's",
            Catalyst::Reaver => "Reaver",
            Catalyst::Sibilant => "Sibilant",
            Catalyst::Skittering => "Skittering",
            Catalyst::Adaptive => "Adaptive",
            Catalyst::Necrotic => "Necrotic",
        }
    }

    /// "Flesh Catalyst", or "Refined Flesh Catalyst" for jewels.
    pub fn name(self, refined: bool) -> String {
        format!("{}{} Catalyst", if refined { "Refined " } else { "" }, self.word())
    }

    /// The modifier tags its quality enhances.
    pub fn tags(self) -> &'static [&'static str] {
        match self {
            Catalyst::Flesh => &["life"],
            Catalyst::Neural => &["mana"],
            Catalyst::Carapace => &["armour", "evasion", "energy_shield", "defences"],
            Catalyst::UulNetol => &["physical"],
            Catalyst::Xoph => &["fire"],
            Catalyst::Tul => &["cold"],
            Catalyst::Esh => &["lightning"],
            Catalyst::Chayula => &["chaos"],
            Catalyst::Reaver => &["attack"],
            Catalyst::Sibilant => &["caster"],
            Catalyst::Skittering => &["speed"],
            Catalyst::Adaptive => &["attribute"],
            Catalyst::Necrotic => &["minion"],
        }
    }

    /// What it enhances, as the game words it: "Life modifiers".
    pub fn label(self) -> &'static str {
        match self {
            Catalyst::Flesh => tr!("Life modifiers"),
            Catalyst::Neural => tr!("Mana modifiers"),
            Catalyst::Carapace => tr!("Armour, Evasion and Energy Shield modifiers"),
            Catalyst::UulNetol => tr!("Physical modifiers"),
            Catalyst::Xoph => tr!("Fire modifiers"),
            Catalyst::Tul => tr!("Cold modifiers"),
            Catalyst::Esh => tr!("Lightning modifiers"),
            Catalyst::Chayula => tr!("Chaos modifiers"),
            Catalyst::Reaver => tr!("Attack modifiers"),
            Catalyst::Sibilant => tr!("Caster modifiers"),
            Catalyst::Skittering => tr!("Speed modifiers"),
            Catalyst::Adaptive => tr!("Attribute modifiers"),
            Catalyst::Necrotic => tr!("Minion modifiers"),
        }
    }

    pub fn enhances(self, d: &ModDef) -> bool {
        d.tags.iter().any(|t| self.tags().contains(&t.as_str()))
    }
}

/// Element a flux turns resistances into: the columns of `KindDef::flux`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Element {
    Fire,
    Cold,
    Lightning,
    Chaos,
}

impl Element {
    pub const ALL: [Element; 4] = [Element::Fire, Element::Cold, Element::Lightning, Element::Chaos];

    fn column(self) -> usize {
        self as usize
    }

    pub fn flux_name(self) -> &'static str {
        match self {
            Element::Fire => "Blazing Flux",
            Element::Cold => "Chilling Flux",
            Element::Lightning => "Crackling Flux",
            Element::Chaos => "Void Flux",
        }
    }
}

/// Runes that change the crafting rules, socketed into an augment socket (Runes of Aldur).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MetaRune {
    /// +1 Suffix Modifier allowed.
    SerlesTriumph,
    /// Can have 1 additional Crafted Modifier.
    AstridsCreativity,
}

impl MetaRune {
    pub const ALL: [MetaRune; 2] = [MetaRune::SerlesTriumph, MetaRune::AstridsCreativity];

    pub fn name(self) -> &'static str {
        match self {
            MetaRune::SerlesTriumph => "Serle's Triumph",
            MetaRune::AstridsCreativity => "Astrid's Creativity",
        }
    }

    /// Socketing it.
    pub fn action(self) -> Action {
        Action::Rune(self.name().to_string())
    }
}

/// Highest item level an Upgrading Forgemark works on.
pub const UPGRADE_LEVEL: u32 = 35;

/// Whose Bloodforged modifiers a Bloodvial's Bloodmark becomes (Conquerors of Wraeclast).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Faction {
    Karui,
    Ezomyte,
    Maraketh,
    Vampire,
}

impl Faction {
    pub const ALL: [Faction; 4] = [Faction::Karui, Faction::Ezomyte, Faction::Maraketh, Faction::Vampire];

    /// As `ModDef::blood` names it.
    pub fn id(self) -> &'static str {
        match self {
            Faction::Karui => "karui",
            Faction::Ezomyte => "ezomyte",
            Faction::Maraketh => "maraketh",
            Faction::Vampire => "vampire",
        }
    }

    pub fn vial_name(self) -> &'static str {
        match self {
            Faction::Karui => "Bloodvial of Komaki",
            Faction::Ezomyte => "Bloodvial of Eldra",
            Faction::Maraketh => "Bloodvial of Rithva",
            Faction::Vampire => "Bloodvial of Sevira",
        }
    }
}

/// What the Conquerors of Wraeclast's currency (found in castle treasuries) puts in place of a modifier of the
/// player's choice. The Reforging Bench then turns every mark of the item into a fractured modifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Mark {
    /// A new modifier of the item's usual pool: from modifier level 35 for a Greater Forgemark, 50 for a Perfect one.
    Forge(Grade),
    /// Put on a modifier rather than in its place: it becomes one tier better (items up to level 35).
    Upgrade,
    /// A Bloodforged modifier of the faction, in place of a suffix; one per item.
    Blood(Faction),
}

impl Mark {
    /// The marks, in the order the currency is shown.
    pub fn all() -> Vec<Mark> {
        let mut out: Vec<Mark> = Grade::ALL.map(Mark::Forge).to_vec();
        out.push(Mark::Upgrade);
        out.extend(Faction::ALL.map(Mark::Blood));
        out
    }

    /// The keyword, as the game names it.
    pub fn name(self) -> &'static str {
        match self {
            Mark::Forge(Grade::Normal) => "Forgemark",
            Mark::Forge(Grade::Greater) => "Greater Forgemark",
            Mark::Forge(Grade::Perfect) => "Perfect Forgemark",
            Mark::Upgrade => "Upgrading Forgemark",
            Mark::Blood(_) => "Bloodmark",
        }
    }

    /// Lowest level of the modifier a Forgemark becomes.
    pub fn min_level(self) -> u32 {
        match self {
            Mark::Forge(Grade::Greater) => 35,
            Mark::Forge(Grade::Perfect) => 50,
            _ => 0,
        }
    }
}

/// The Vaal Orb's fourth outcome, by item kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VaalSpecial {
    /// Armour, shields, foci and martial weapons gain a socket, past the usual limit.
    Socket,
    /// Wands and staves gain quality, up to 23%.
    Quality,
    /// Jewels gain or lose a modifier, past the usual limits.
    Affix,
    Nothing,
}

/// What a Vaal Orb did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Vaal {
    Nothing,
    /// That many modifiers replaced by new ones.
    Rerolled(u8),
    Enchanted,
    Socket,
    Quality,
    Added,
    Removed,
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
    /// Corrupts the item, with one of four outcomes.
    Vaal,
    /// Corrupts a corrupted item again: an enchantment more, or the item is destroyed.
    Architect,
    /// An Orb of Sacrifice (the one of the item's type): a corruption enchantment upgraded, a modifier removed.
    Sacrifice,
    /// Hinekora's Lock: the item foresees the result of the next currency used on it.
    Lock,
    /// Fills the item's quality with this catalyst's type.
    Catalyst(Catalyst),
    /// Turns the resistances of the other elements into this one.
    Flux(Element),
    /// An Artificer's Orb: one more augment socket.
    Artificer,
    /// An augment (rune, soul core, idol...) socketed into the first empty augment socket, by name.
    Rune(String),
    /// A Conquerors of Wraeclast currency on the modifier at this position (`None`: not on a modifier yet).
    Mark(Mark, Option<usize>),
    /// The Reforging Bench: every mark becomes a fractured modifier.
    Reforge,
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
            Action::Vaal => "Vaal Orb".into(),
            Action::Architect => "Architect's Orb".into(),
            Action::Sacrifice => kind.sacrifice_name().into(),
            Action::Lock => "Hinekora's Lock".into(),
            Action::Catalyst(c) => c.name(kind.is_jewel()),
            Action::Flux(e) => e.flux_name().into(),
            Action::Artificer => "Artificer's Orb".into(),
            Action::Rune(name) => name.clone(),
            Action::Mark(m, _) => kind.mark_currency(*m).unwrap_or_default().into(),
            // The bench takes no currency.
            Action::Reforge => String::new(),
        }
    }

    /// Steps that change the item without using currency: they work on a corrupted item, and aren't foreseen.
    fn is_reveal(&self) -> bool {
        matches!(self, Action::Reveal { .. } | Action::Reroll(_))
    }

    /// Vaal currency from Atziri's Temple, which only works on corrupted items.
    pub fn for_corrupted(&self) -> bool {
        matches!(self, Action::Architect | Action::Sacrifice)
    }

    /// The game's one change to a corrupted item that isn't Vaal currency: an augment in an empty socket (the Vaal
    /// Orb can add one).
    fn socketing(&self) -> bool {
        matches!(self, Action::Rune(_))
    }
}

/// What an omen changes, and which step uses it up. Only the crafting omens a player can get in the current
/// leagues: Greater Annulment and the Coronation and Alchemy omens stopped dropping in 0.3.0, the Homogenising ones
/// are Standard-only since 0.4.0, and Omen of Corruption since 0.5.0. Omen of the Blessed (a Divine Orb that rerolls
/// only implicit modifiers) is left out: the simulator shows a base's implicits but doesn't roll them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Omen {
    SinistralExaltation,
    DextralExaltation,
    GreaterExaltation,
    /// The Exalted Orb uses up the catalyst quality to favour the modifiers of its type.
    CatalysingExaltation,
    SinistralErasure,
    DextralErasure,
    Whittling,
    SinistralAnnulment,
    DextralAnnulment,
    Light,
    SinistralCrystallisation,
    DextralCrystallisation,
    /// A Divine Orb on a rare item sanctifies it.
    Sanctification,
    SinistralNecromancy,
    DextralNecromancy,
    Sovereign,
    Liege,
    Blackblooded,
    /// The desecration replaces every modifier with unrevealed ones and corrupts the item.
    Putrefaction,
    AbyssalEchoes,
}

/// The step an omen works on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OmenFor {
    Exalted,
    Chaos,
    Annulment,
    Essence,
    Divine,
    Desecration,
    Reveal,
}

impl Omen {
    /// The omens kept on with a toggle (Abyssal Echoes is used from the reveal choices instead).
    pub const TOGGLES: [Omen; 19] = [
        Omen::SinistralExaltation,
        Omen::DextralExaltation,
        Omen::GreaterExaltation,
        Omen::CatalysingExaltation,
        Omen::SinistralErasure,
        Omen::DextralErasure,
        Omen::Whittling,
        Omen::SinistralAnnulment,
        Omen::DextralAnnulment,
        Omen::Light,
        Omen::SinistralCrystallisation,
        Omen::DextralCrystallisation,
        Omen::Sanctification,
        Omen::SinistralNecromancy,
        Omen::DextralNecromancy,
        Omen::Sovereign,
        Omen::Liege,
        Omen::Blackblooded,
        Omen::Putrefaction,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Omen::SinistralExaltation => "Omen of Sinistral Exaltation",
            Omen::DextralExaltation => "Omen of Dextral Exaltation",
            Omen::GreaterExaltation => "Omen of Greater Exaltation",
            Omen::CatalysingExaltation => "Omen of Catalysing Exaltation",
            Omen::Sanctification => "Omen of Sanctification",
            Omen::Putrefaction => "Omen of Putrefaction",
            Omen::SinistralErasure => "Omen of Sinistral Erasure",
            Omen::DextralErasure => "Omen of Dextral Erasure",
            Omen::Whittling => "Omen of Whittling",
            Omen::SinistralAnnulment => "Omen of Sinistral Annulment",
            Omen::DextralAnnulment => "Omen of Dextral Annulment",
            Omen::Light => "Omen of Light",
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
            SinistralExaltation | DextralExaltation | GreaterExaltation | CatalysingExaltation => OmenFor::Exalted,
            SinistralErasure | DextralErasure | Whittling => OmenFor::Chaos,
            SinistralAnnulment | DextralAnnulment | Light => OmenFor::Annulment,
            SinistralCrystallisation | DextralCrystallisation => OmenFor::Essence,
            Sanctification => OmenFor::Divine,
            SinistralNecromancy | DextralNecromancy | Sovereign | Liege | Blackblooded | Putrefaction => {
                OmenFor::Desecration
            }
            AbyssalEchoes => OmenFor::Reveal,
        }
    }

    /// The omen that can't be on at the same time (the other side, or another Abyssal Lord; Putrefaction replaces
    /// every modifier, so it goes with no other desecration omen).
    pub fn clashes_with(self, other: Omen) -> bool {
        use Omen::*;
        let pair = |a: Omen, b: Omen| (self == a && other == b) || (self == b && other == a);
        pair(SinistralExaltation, DextralExaltation)
            || pair(SinistralErasure, DextralErasure)
            || pair(SinistralAnnulment, DextralAnnulment)
            || pair(SinistralCrystallisation, DextralCrystallisation)
            || pair(SinistralNecromancy, DextralNecromancy)
            || pair(Sovereign, Liege)
            || pair(Sovereign, Blackblooded)
            || pair(Liege, Blackblooded)
            || (self != other
                && (self == Putrefaction || other == Putrefaction)
                && self.works_on() == OmenFor::Desecration
                && other.works_on() == OmenFor::Desecration)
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
        Action::Essence(_) => Some(OmenFor::Essence),
        Action::Divine => Some(OmenFor::Divine),
        Action::Desecrate(_) => Some(OmenFor::Desecration),
        _ => None,
    }
}

/// The omens of `omens` this action uses up on `item`.
pub fn omens_used(action: &Action, omens: &BTreeSet<Omen>, item: &CraftItem) -> Vec<Omen> {
    let Some(on) = omen_for(action) else { return Vec::new() };
    let kind = item.kind();
    // Perfect and corrupted essences and alloys only: the others don't remove anything. (Since 1.0 the
    // Crystallisation omens name alloys too; Liquid Emotions take no omen.)
    if let Action::Essence(name) = action
        && !kind.essences.iter().any(|e| &e.name == name && e.removes && e.source() != Crafted::Liquid)
    {
        return Vec::new();
    }
    omens
        .iter()
        .copied()
        .filter(|o| o.works_on() == on)
        // The lords' omens work on weapons and jewellery only.
        .filter(|o| o.lord().is_none() || matches!(kind.bone(), Some("Jawbone" | "Collarbone")))
        // Catalysing Exaltation needs catalyst quality to use up; Sanctification a rare item.
        .filter(|o| *o != Omen::CatalysingExaltation || item.quality.is_some())
        .filter(|o| *o != Omen::Sanctification || item.rarity == Rarity::Rare)
        .collect()
}

/// Why an omen would do nothing on `item` even when the currency it changes works there (None: it would work).
pub fn omen_why_not(o: Omen, item: &CraftItem) -> Option<&'static str> {
    let kind = item.kind();
    if o.lord().is_some() && !matches!(kind.bone(), Some("Jawbone" | "Collarbone")) {
        return Some(tr!("Works on weapons and jewellery only."));
    }
    if o == Omen::CatalysingExaltation && item.quality.is_none() {
        return Some(if kind.takes_catalysts() {
            tr!("Needs catalyst quality on the item first.")
        } else {
            tr!("Only rings, amulets and jewels take catalyst quality.")
        });
    }
    if o == Omen::Sanctification && item.rarity != Rarity::Rare {
        return Some(tr!("Works on rare items only."));
    }
    // Omens that pick a side: adding needs room on it, removing needs a modifier there that can go.
    if item.rarity != Rarity::Normal {
        use Omen::*;
        let side = match o {
            SinistralExaltation
            | SinistralNecromancy
            | SinistralErasure
            | SinistralAnnulment
            | SinistralCrystallisation => Some(PREFIX),
            DextralExaltation | DextralNecromancy | DextralErasure | DextralAnnulment | DextralCrystallisation => {
                Some(SUFFIX)
            }
            _ => None,
        };
        if let Some(side) = side {
            let adds = matches!(o, SinistralExaltation | DextralExaltation | SinistralNecromancy | DextralNecromancy);
            if adds && !item.room(side) {
                return Some(if side == PREFIX {
                    tr!("No room for another prefix on the item.")
                } else {
                    tr!("No room for another suffix on the item.")
                });
            }
            let allowed = if side == PREFIX { [true, false] } else { [false, true] };
            if !adds && item.removable(allowed).is_empty() {
                return Some(if side == PREFIX {
                    tr!("No prefix on the item that can be removed.")
                } else {
                    tr!("No suffix on the item that can be removed.")
                });
            }
        }
    }
    None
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
    /// A Forgemark or Bloodmark in place of a modifier (no `def` then), or an Upgrading Forgemark on it.
    pub mark: Option<Mark>,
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
            mark: None,
        }
    }

    /// A mark in place of a modifier, on its side.
    fn marked(affix: u8, mark: Mark) -> Self {
        Self {
            def: None,
            affix,
            values: Vec::new(),
            copied: Vec::new(),
            fractured: false,
            desecrated: false,
            unrevealed: None,
            mark: Some(mark),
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
    /// Corrupted (a Vaal Orb, Omen of Putrefaction): unrevealed modifiers can still be revealed, and Vaal currency
    /// from Atziri's Temple still works (Architect's Orb, Orbs of Sacrifice).
    pub corrupted: bool,
    /// Corrupted again by an Architect's Orb: only an Orb of Sacrifice still changes it.
    pub twice: bool,
    /// An Architect's Orb destroyed it.
    pub destroyed: bool,
    /// Sanctified (Omen of Sanctification): it can't be changed any more.
    pub sanctified: bool,
    /// Corruption enchantments: from a Vaal Orb, one more from an Architect's Orb.
    pub enchants: Vec<CraftMod>,
    /// Catalyst quality: its type and how much.
    pub quality: Option<(Catalyst, u32)>,
    /// Quality of armour and weapons, in percent: it raises their defences.
    pub item_quality: u32,
    /// Its augment sockets, each with the augment in it (an index into `augment::all()`), if any. Serle's Triumph
    /// and Astrid's Creativity in a socket change the crafting rules.
    pub sockets: Vec<Option<usize>>,
    /// What the Vaal Orb did.
    pub vaal: Option<Vaal>,
    /// Hinekora's Lock: the seed of the results it foresees.
    pub locked: Option<u64>,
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
    /// Catalyst quality used up to favour the modifiers of its type (Omen of Catalysing Exaltation).
    boost: Option<(Catalyst, u32)>,
}

impl Draw {
    /// A prefix or a suffix, of level `min_lvl` or more.
    #[cfg(test)]
    fn any(min_lvl: u32) -> Self {
        Self { gens: [true, true], min_lvl, boost: None }
    }
}

/// Weight of a modifier in a draw. Every weight is counted five times so a boost of 1 + 0.2 × quality stays whole.
fn draw_weight(d: &ModDef, w: u32, boost: Option<(Catalyst, u32)>) -> u32 {
    match boost {
        Some((c, q)) if c.enhances(d) => w.saturating_mul(5 + q),
        Some(_) => w.saturating_mul(5),
        None => w,
    }
}

/// What an orb does: it may change the rarity, drop every modifier, remove some and add some.
struct Plan {
    rarity: Rarity,
    clear: bool,
    /// Positions that can be removed: one of them is.
    remove: Vec<usize>,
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

/// The seed of what Hinekora's Lock foresees for one currency, with its omens.
fn foresee_seed(seed: u64, action: &Action, omens: &BTreeSet<Omen>) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (seed, action, omens).hash(&mut h);
    h.finish()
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

/// A corruption enchantment with rolled values.
fn enchantment(id: usize, rng: &mut Rng) -> CraftMod {
    let mut m = CraftMod::new(id, roll(&data().mods[id].text, rng));
    m.affix = 0;
    m
}

impl CraftItem {
    pub fn new(kind: usize, base: &str, ilvl: u32) -> Self {
        Self {
            kind,
            base: base.to_string(),
            ilvl,
            rarity: Rarity::Normal,
            mods: Vec::new(),
            corrupted: false,
            sanctified: false,
            twice: false,
            destroyed: false,
            enchants: Vec::new(),
            quality: None,
            item_quality: 0,
            sockets: Vec::new(),
            vaal: None,
            locked: None,
        }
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

    /// Most prefixes (or suffixes) the item can have at its rarity: on a rare one, more with Serle's Triumph or a
    /// modifier that allows one more ("+1 Suffix Modifier allowed", from a Liquid Emotion). The base's implicits
    /// change it at every rarity: an Absent Amulet ("-1 Prefix Modifier allowed", "-1 Suffix Modifier allowed")
    /// has room for 2 and 2 when rare, and for none when magic, as the magic ones listed for sale show.
    pub fn max(&self, affix: u8) -> usize {
        let most = match self.rarity {
            Rarity::Normal => return 0,
            Rarity::Magic => 1,
            Rarity::Rare => {
                let base = usize::from(if affix == PREFIX { self.kind().prefixes } else { self.kind().suffixes });
                let rune = affix == SUFFIX && self.has_rune(MetaRune::SerlesTriumph);
                let line = if affix == PREFIX { "+1 Prefix Modifier allowed" } else { "+1 Suffix Modifier allowed" };
                let allowed =
                    self.mods.iter().filter(|m| m.def().is_some_and(|d| d.text.iter().any(|t| t == line))).count();
                base + usize::from(rune) + allowed
            }
        };
        let change = self.kind().allowed(&self.base)[affix_index(affix)];
        most.saturating_add_signed(change as isize)
    }

    /// Whether the item's modifiers fit on another base of its kind: one whose implicits allow fewer prefixes or
    /// suffixes may not have room for them.
    pub fn fits_base(&self, base: &str) -> bool {
        let mut other = self.clone();
        other.base = base.to_string();
        [PREFIX, SUFFIX].into_iter().all(|g| other.count(g) <= other.max(g))
    }

    /// Crafted modifiers (essences, alloys, Liquid Emotions) the item can have: one, two with Astrid's Creativity.
    pub fn crafted_max(&self) -> usize {
        1 + usize::from(self.has_rune(MetaRune::AstridsCreativity))
    }

    /// Whether this rune is in one of the item's sockets.
    pub fn has_rune(&self, rune: MetaRune) -> bool {
        self.sockets.iter().flatten().any(|&a| augment::all().get(a).is_some_and(|a| a.name == rune.name()))
    }

    /// How many augment sockets the item can have: its base's limit, on armour, weapons and off-hands.
    pub fn socket_limit(&self) -> usize {
        if self.kind().takes_runes() { base_stats(&self.base).sockets as usize } else { 0 }
    }

    /// The most quality currency gives the item (armour and weapons): 0 when it takes none.
    pub fn quality_limit(&self) -> u32 {
        if self.kind().takes_runes() { self.most_quality(base_stats(&self.base).quality) } else { 0 }
    }

    /// The most catalyst quality the item can have (rings, amulets and jewels): 20%, more with "+X% to Maximum
    /// Quality" (the Essence of the Breach's 40%); 0 when it takes none.
    pub fn catalyst_limit(&self) -> u32 {
        if self.kind().takes_catalysts() { self.most_quality(MAX_QUALITY) } else { 0 }
    }

    /// The most quality, `usual` but for the item's own lines: "+N% to Maximum Quality" adds to it, "Maximum Quality
    /// is N%" (a Legacy rune's) sets it.
    fn most_quality(&self, usual: u32) -> u32 {
        let number = |s: &str| s.trim_start_matches('+').parse::<i64>().ok();
        let (mut most, mut more) = (i64::from(usual), 0);
        for line in self.local_lines(None) {
            if let Some(n) = line.strip_suffix("% to Maximum Quality").and_then(number) {
                more += n;
            } else if let Some(n) =
                line.strip_prefix("Maximum Quality is ").and_then(|s| s.strip_suffix('%')).and_then(number)
            {
                most = n;
            }
        }
        u32::try_from(most + more).unwrap_or(0)
    }

    /// The catalyst quality within the most the item can have now: a hand edit may take away what raised it.
    fn quality_fitted(mut self) -> Self {
        let most = self.catalyst_limit();
        if let Some((_, q)) = self.quality.as_mut() {
            *q = (*q).min(most);
        }
        self
    }

    /// The augments that do something in the item's sockets, as indexes into `augment::all()`.
    pub fn augment_choices(&self) -> Vec<usize> {
        if self.socket_limit() == 0 { Vec::new() } else { augment::choices(&self.kind().cls) }
    }

    /// The lines the socketed augments add, each socket's own (without hidden lines).
    pub fn socket_lines(&self, socket: usize) -> Vec<String> {
        let Some(Some(a)) = self.sockets.get(socket) else { return Vec::new() };
        let Some(a) = augment::all().get(*a) else { return Vec::new() };
        augment::lines_on(a, &self.kind().cls).into_iter().filter(|l| !l.contains('[')).map(str::to_string).collect()
    }

    /// The augments' lines as the item shows them: the same stat added together.
    pub fn augment_lines(&self) -> Vec<String> {
        let lines: Vec<String> = (0..self.sockets.len()).flat_map(|s| self.socket_lines(s)).collect();
        augment::merge(&lines)
    }

    /// The item's own defences (those its base has), with its modifiers, enchantments, augments and quality:
    /// (base + flat) × (1 + increased %) × (1 + quality %), rounded, as Path of Building works them out; block
    /// chance without the quality, rounded down.
    pub fn defences(&self) -> Vec<DefenceValue> {
        let stats = base_stats(&self.base);
        let values = self.defence_values(None);
        Defence::ALL
            .into_iter()
            .filter(|d| d.of(&stats) > 0.0)
            .map(|d| DefenceValue { defence: d, base: d.of(&stats), value: values[d as usize] })
            .collect()
    }

    /// How much one source adds to each of the item's defences: the defences with it, less those without it.
    pub fn defence_gain(&self, source: DefenceSource) -> Vec<(Defence, f64)> {
        let stats = base_stats(&self.base);
        let with = self.defence_values(None);
        let without = self.defence_values(Some(source));
        Defence::ALL
            .into_iter()
            .filter(|d| d.of(&stats) > 0.0)
            .map(|d| (d, with[d as usize] - without[d as usize]))
            .filter(|(_, v)| v.abs() >= 0.5)
            .collect()
    }

    /// The lines of the item's modifiers, enchantments and augments, without those of `skip`.
    fn local_lines(&self, skip: Option<DefenceSource>) -> Vec<String> {
        let mut lines: Vec<String> = Vec::new();
        for (i, m) in self.mods.iter().enumerate() {
            if skip != Some(DefenceSource::Mod(i)) && m.unrevealed.is_none() {
                lines.extend(self.lines_of(m));
            }
        }
        for (i, m) in self.enchants.iter().enumerate() {
            if skip != Some(DefenceSource::Enchant(i)) {
                lines.extend(m.lines());
            }
        }
        for s in 0..self.sockets.len() {
            if skip != Some(DefenceSource::Socket(s)) {
                lines.extend(self.socket_lines(s));
            }
        }
        lines
    }

    /// A weapon's damage, attack speed and critical hit chance, with its modifiers, augments and quality, as Path of
    /// Building works them out: (base + added) × (1 + (increased + quality) %) for physical damage, added damage for
    /// the others, base × (1 + increased %) for speed and crit. `None` for items that aren't weapons.
    pub fn weapon(&self) -> Option<WeaponStats> {
        self.weapon_values(None)
    }

    /// The weapon's base numbers, without modifiers or quality.
    pub fn weapon_base(&self) -> Option<WeaponStats> {
        let b = base_stats(&self.base);
        (b.aps > 0.0).then(|| WeaponStats {
            phys: b.phys,
            ele: [b.fire[0] + b.cold[0] + b.lightning[0], b.fire[1] + b.cold[1] + b.lightning[1]],
            chaos: b.chaos,
            aps: b.aps,
            crit: b.crit,
        })
    }

    /// How much one source adds to the weapon's total damage per second (0 for other items).
    pub fn dps_gain(&self, source: DefenceSource) -> f64 {
        match (self.weapon_values(None), self.weapon_values(Some(source))) {
            (Some(with), Some(without)) => with.dps() - without.dps(),
            _ => 0.0,
        }
    }

    fn weapon_values(&self, skip: Option<DefenceSource>) -> Option<WeaponStats> {
        let b = base_stats(&self.base);
        if b.aps <= 0.0 {
            return None;
        }
        // Added damage by type (physical, fire, cold, lightning, chaos), then increased physical, speed and crit.
        let mut added = [[0.0f64; 2]; 5];
        let (mut inc_phys, mut inc_speed, mut inc_crit, mut flat_crit) = (0.0, 0.0, 0.0, 0.0);
        for line in self.local_lines(skip) {
            if let Some(c) = LOCAL_ADDS.captures(&line) {
                let i =
                    ["Physical", "Fire", "Cold", "Lightning", "Chaos"].iter().position(|t| *t == &c[3]).unwrap_or(0);
                added[i][0] += c[1].parse::<f64>().unwrap_or(0.0);
                added[i][1] += c[2].parse::<f64>().unwrap_or(0.0);
            } else if let Some(c) = LOCAL_INC.captures(&line) {
                let v = c[1].parse::<f64>().unwrap_or(0.0) * if &c[2] == "reduced" { -1.0 } else { 1.0 };
                match &c[3] {
                    "Physical Damage" => inc_phys += v,
                    "Attack Speed" => inc_speed += v,
                    _ => inc_crit += v,
                }
            } else if let Some(c) = LOCAL_CRIT.captures(&line) {
                flat_crit += c[1].parse::<f64>().unwrap_or(0.0);
            }
        }
        let quality = if skip == Some(DefenceSource::Quality) { 0.0 } else { f64::from(self.item_quality) };
        let more = 1.0 + (inc_phys + quality) / 100.0;
        let phys = [round_half_up((b.phys[0] + added[0][0]) * more), round_half_up((b.phys[1] + added[0][1]) * more)];
        let types = [b.fire, b.cold, b.lightning];
        let ele = (0..2).map(|k| (0..3).map(|t| types[t][k] + added[t + 1][k]).sum::<f64>()).collect::<Vec<_>>();
        let r2 = |x: f64| (x * 100.0).round() / 100.0;
        Some(WeaponStats {
            phys,
            ele: [ele[0], ele[1]],
            chaos: [b.chaos[0] + added[4][0], b.chaos[1] + added[4][1]],
            aps: r2(b.aps * (1.0 + inc_speed / 100.0)),
            crit: r2((b.crit + flat_crit) * (1.0 + inc_crit / 100.0)),
        })
    }

    /// The flat and increased amounts the item's local lines add to each defence, without those of `skip`.
    fn defence_adds(&self, skip: Option<DefenceSource>) -> ([f64; 5], [f64; 5]) {
        let mut flat = [0.0; 5];
        let mut inc = [0.0; 5];
        for line in &self.local_lines(skip) {
            for (d, f, p) in local_defence(line) {
                flat[d as usize] += f;
                inc[d as usize] += p;
            }
        }
        (flat, inc)
    }

    /// How each defence's total is made: (base + flat) x (1 + increased) x (1 + quality), the way the game counts it.
    pub fn defence_breakdown(&self) -> Vec<DefenceBreakdown> {
        let stats = base_stats(&self.base);
        let (flat, inc) = self.defence_adds(None);
        let values = self.defence_values(None);
        Defence::ALL
            .into_iter()
            .filter(|d| d.of(&stats) > 0.0 && *d != Defence::Block)
            .map(|d| DefenceBreakdown {
                defence: d,
                base: d.of(&stats),
                flat: flat[d as usize],
                increased: inc[d as usize],
                quality: self.item_quality,
                value: values[d as usize],
            })
            .collect()
    }

    fn defence_values(&self, skip: Option<DefenceSource>) -> [f64; 5] {
        let stats = base_stats(&self.base);
        let (flat, inc) = self.defence_adds(skip);
        let quality = if skip == Some(DefenceSource::Quality) { 0 } else { self.item_quality };
        let mut out = [0.0; 5];
        for d in Defence::ALL {
            let base = d.of(&stats);
            if base <= 0.0 {
                continue;
            }
            let i = d as usize;
            let raw = (base + flat[i]) * (1.0 + inc[i] / 100.0);
            out[i] =
                if d == Defence::Block { raw.floor() } else { round_half_up(raw * (1.0 + f64::from(quality) / 100.0)) }
                    .max(0.0);
        }
        out
    }

    pub fn crafted_count(&self) -> usize {
        self.mods.iter().filter(|m| m.def().is_some_and(|d| d.essence)).count()
    }

    /// The lines of a modifier as the item shows them: with the catalyst quality's boost when it enhances it, on its
    /// rolled values and its fixed ones ("+3 to Level of all Spell Skills" is +4 at 40%), rounded down as the game
    /// does.
    pub fn lines_of(&self, m: &CraftMod) -> Vec<String> {
        match (m.def(), self.quality) {
            (Some(d), Some((c, q))) if c.enhances(d) => {
                let mut rolled = m.values.iter();
                let line = |l: &String| {
                    VALUE
                        .replace_all(l, |c: &regex::Captures| match (c.get(1), c.get(2)) {
                            (Some(a), Some(b)) => {
                                let dec = decimals(a.as_str()).max(decimals(b.as_str()));
                                match rolled.next() {
                                    Some(&v) => format_value(quality_boost(v, q, dec), dec),
                                    None => c[0].to_string(),
                                }
                            }
                            _ => boost_number(&c[0], q),
                        })
                        .into_owned()
                };
                d.text.iter().map(line).collect()
            }
            _ => m.lines(),
        }
    }

    /// The modifier's lines with their ranges and fixed values as the catalyst quality makes them ("+(96-118)" for
    /// "+(80-99)" at 20%), rounded down as the game does; `None` when the quality doesn't enhance it.
    pub fn boosted_text(&self, m: &CraftMod) -> Option<Vec<String>> {
        let (d, (_, q)) = (m.def()?, self.quality?);
        if !self.enhanced(m) {
            return None;
        }
        Some(
            d.text
                .iter()
                .map(|l| {
                    VALUE
                        .replace_all(l, |c: &regex::Captures| match (c.get(1), c.get(2)) {
                            (Some(a), Some(b)) => {
                                let dec = decimals(a.as_str()).max(decimals(b.as_str()));
                                let boost = |v: &str| format_value(quality_boost(v.parse().unwrap_or(0.), q, dec), dec);
                                format!("({}-{})", boost(a.as_str()), boost(b.as_str()))
                            }
                            _ => boost_number(&c[0], q),
                        })
                        .into_owned()
                })
                .collect(),
        )
    }

    /// Whether the catalyst quality enhances this modifier.
    pub fn enhanced(&self, m: &CraftMod) -> bool {
        matches!((m.def(), self.quality), (Some(d), Some((c, _))) if c.enhances(d))
    }

    /// The groups of the pool the targets are in, and how many of them the item has a target of.
    pub fn targets_met(&self, targets: &BTreeSet<usize>) -> (usize, usize) {
        let kind = self.kind();
        let wanted: BTreeSet<usize> = targets.iter().filter_map(|&t| kind.group_of(t)).collect();
        let have = wanted
            .iter()
            .filter(|&&g| {
                self.mods.iter().any(|m| m.def.is_some_and(|d| targets.contains(&d) && kind.group_of(d) == Some(g)))
            })
            .count();
        (have, wanted.len())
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

    /// Whether the pool modifier could join the item (level, family, room), ignoring the currency.
    fn fits(&self, d: &ModDef, fams: &HashSet<&str>) -> bool {
        d.lvl <= self.ilvl && !d.fam.iter().any(|f| fams.contains(f.as_str()))
    }

    /// The pool modifiers a draw can add, with their weights.
    fn candidates(&self, draw: Draw) -> Vec<(usize, u32)> {
        let mods = &data().mods;
        let fams = self.families();
        let room = [self.room(PREFIX), self.room(SUFFIX)];
        self.kind()
            .mods
            .iter()
            .copied()
            .filter(|&(id, _)| {
                let d = &mods[id];
                let g = affix_index(d.affix);
                draw.gens[g] && room[g] && d.lvl >= draw.min_lvl && self.fits(d, &fams)
            })
            .map(|(id, w)| (id, draw_weight(&mods[id], w, draw.boost)))
            .collect()
    }

    fn add(&mut self, id: usize, rng: &mut Rng) {
        let values = roll(&data().mods[id].text, rng);
        self.mods.push(CraftMod::new(id, values));
    }

    /// Positions of the modifiers a currency can remove (not fractured, no mark), of the allowed kinds.
    fn removable(&self, allowed: [bool; 2]) -> Vec<usize> {
        (0..self.mods.len())
            .filter(|&i| {
                let m = &self.mods[i];
                !m.fractured && m.mark.is_none() && allowed[affix_index(m.affix)]
            })
            .collect()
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
        let boost = self.quality.filter(|_| omens.contains(&Omen::CatalysingExaltation));
        let draw = |gens: [bool; 2]| Draw { gens, min_lvl, boost: None };
        let mut plan = Plan { rarity: self.rarity, clear: false, remove: Vec::new(), draws: Vec::new() };
        match action {
            Action::Transmutation(_) => {
                self.need(&[Rarity::Normal])?;
                plan.rarity = Rarity::Magic;
                plan.draws.push(draw(gens(true, true)));
            }
            Action::Augmentation(_) => {
                self.need(&[Rarity::Magic])?;
                if !self.room(PREFIX) && !self.room(SUFFIX) {
                    return Err(Self::no_room(gens(true, true)));
                }
                plan.draws.push(draw(gens(true, true)));
            }
            Action::Regal(_) => {
                self.need(&[Rarity::Magic])?;
                plan.rarity = Rarity::Rare;
                plan.draws.push(draw(gens(true, true)));
            }
            Action::Alchemy => {
                self.need(&[Rarity::Normal, Rarity::Magic])?;
                plan.rarity = Rarity::Rare;
                plan.clear = true;
                plan.draws = vec![draw(gens(true, true)); 4];
            }
            Action::Exalted(_) => {
                self.need(&[Rarity::Rare])?;
                let allowed = Self::sided(omens, Omen::SinistralExaltation, Omen::DextralExaltation);
                if !((allowed[0] && self.room(PREFIX)) || (allowed[1] && self.room(SUFFIX))) {
                    return Err(Self::no_room(allowed));
                }
                let n = if omens.contains(&Omen::GreaterExaltation) { 2 } else { 1 };
                plan.draws = vec![Draw { boost, ..draw(allowed) }; n];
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
                plan.draws.push(draw(gens(true, true)));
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
                plan.remove = remove;
            }
            _ => unreachable!("not an orb that adds or removes"),
        }
        Ok(plan)
    }

    /// The item after the plan's removal (a position picked from `plan.remove`), rarity change and clear.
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
        let gone: Vec<usize> = plan.remove.get(rng.below(plan.remove.len())).copied().into_iter().collect();
        let mut it = self.without(plan, &gone);
        // A base that leaves no room at the new rarity (a magic Absent Amulet) takes the orb but no modifier.
        let roomless = it.max(PREFIX) == 0 && it.max(SUFFIX) == 0;
        let mut added = 0;
        for d in &plan.draws {
            if let Some(id) = pick_weighted(&it.candidates(*d), rng) {
                it.add(id, rng);
                added += 1;
            }
        }
        if !plan.draws.is_empty() && added == 0 && !roomless {
            return Err(tr!("No modifier can roll on this item with these choices."));
        }
        Ok(it)
    }

    /// Uses `action` on a copy of the item. `omens` are the ones on; those it uses are listed in the outcome.
    ///
    /// With Hinekora's Lock on, each currency (with its omens) has one result, the same however many times it is
    /// looked at; using one removes the lock.
    pub fn apply(&self, action: &Action, omens: &BTreeSet<Omen>, rng: &mut Rng) -> Result<Outcome, &'static str> {
        let kind = self.kind();
        let used_omens = omens_used(action, omens, self);
        let on: BTreeSet<Omen> = used_omens.iter().copied().collect();
        if self.destroyed {
            return Err(tr!("The item was destroyed."));
        }
        if self.twice && !action.is_reveal() && *action != Action::Sacrifice {
            return Err(tr!("Only an Orb of Sacrifice can still change a twice corrupted item."));
        }
        if self.corrupted && !action.is_reveal() && !action.for_corrupted() && !action.socketing() {
            return Err(tr!("Only Vaal currency from Atziri's Temple can still change a corrupted item."));
        }
        if !self.corrupted && action.for_corrupted() {
            return Err(tr!("Needs a corrupted item."));
        }
        if self.sanctified && !action.is_reveal() {
            return Err(tr!("A sanctified item can't be changed."));
        }
        let mut foreseen;
        let rng = match self.locked {
            Some(seed) if !action.is_reveal() && *action != Action::Lock => {
                foreseen = Rng::new(foresee_seed(seed, action, &on));
                &mut foreseen
            }
            _ => rng,
        };
        let mut item = match action {
            Action::Transmutation(_)
            | Action::Augmentation(_)
            | Action::Regal(_)
            | Action::Alchemy
            | Action::Exalted(_)
            | Action::Chaos(_)
            | Action::Annulment => self.run(&self.plan(action, &on)?, rng)?,
            Action::Divine if on.contains(&Omen::Sanctification) => self.sanctify(rng)?,
            Action::Divine => self.divine(rng)?,
            Action::Fracturing => self.fracture(rng)?,
            Action::Essence(name) => self.essence(name, &on, rng)?,
            Action::Desecrate(bone) => self.desecrate(*bone, &on, rng)?,
            Action::Reveal { at, pick } => self.reveal(*at, *pick, rng)?,
            Action::Reroll(at) => self.reroll(*at, rng)?,
            Action::Vaal => self.vaal(rng),
            Action::Architect => self.architect(rng),
            Action::Sacrifice => self.sacrifice(rng)?,
            Action::Lock => {
                if self.locked.is_some() {
                    return Err(tr!("The item already foresees its next result."));
                }
                let mut it = self.clone();
                it.locked = Some(rng.next());
                it
            }
            Action::Catalyst(c) => self.catalyse(*c)?,
            Action::Flux(e) => self.flux(*e, rng)?,
            Action::Artificer => {
                if self.socket_limit() == 0 {
                    return Err(tr!("This item has no augment sockets."));
                }
                if self.sockets.len() >= self.socket_limit() {
                    return Err(tr!("The item has all the augment sockets it can have."));
                }
                let mut it = self.clone();
                it.sockets.push(None);
                it
            }
            Action::Rune(name) => {
                if !kind.takes_runes() {
                    return Err(tr!("This item has no augment sockets."));
                }
                let Some(a) = augment::all().iter().position(|a| a.name == *name) else {
                    return Err(tr!("This rune does nothing on this item."));
                };
                let Some(slot) = self.sockets.iter().position(Option::is_none) else {
                    return Err(tr!("The item has no empty augment socket: add one with an Artificer's Orb."));
                };
                self.with_augment(slot, Some(a))?
            }
            Action::Mark(mark, at) => self.mark(*mark, *at)?,
            Action::Reforge => self.reforge(rng)?,
        };
        if on.contains(&Omen::CatalysingExaltation) {
            item.quality = None;
        }
        // Changing the item in any way ends what Hinekora's Lock foresees.
        if *action != Action::Lock {
            item.locked = None;
        }
        let mut used = Vec::new();
        let name = action.item_name(kind);
        // How many catalysts fill the quality depends on the item level: they aren't counted.
        if !name.is_empty() && !matches!(action, Action::Catalyst(_)) {
            used.push(name);
        }
        used.extend(used_omens.iter().map(|o| o.name().to_string()));
        Ok(Outcome { item, used })
    }

    /// Why `action` can't be used now, if it can't.
    pub fn check(&self, action: &Action, omens: &BTreeSet<Omen>) -> Result<(), &'static str> {
        // A fixed seed: only whether it works matters here.
        match self.apply(action, omens, &mut Rng::new(1)) {
            Ok(_) => Ok(()),
            // A mark not put on a modifier yet: the item takes it.
            Err(e) if matches!(action, Action::Mark(_, None)) && e == tr!("Drop it on the modifier it goes on.") => {
                Ok(())
            }
            Err(e) => Err(e),
        }
    }

    /// Omen of Sanctification: every modifier's values multiplied by 0.78 to 1.22 (each modifier its own), rounded
    /// up; then the item can't be changed.
    fn sanctify(&self, rng: &mut Rng) -> Result<CraftItem, &'static str> {
        self.need(&[Rarity::Rare])?;
        let mut it = self.clone();
        for m in it.mods.iter_mut().filter(|m| m.unrevealed.is_none()) {
            let Some(d) = m.def() else { continue };
            let factor = f64::from(78 + rng.below(45) as u32) / 100.0;
            for (v, (_, _, dec)) in m.values.iter_mut().zip(ranges(&d.text)) {
                let scale = 10f64.powi(dec as i32);
                let x = *v * factor * scale;
                // Up, away from zero.
                *v = (if x >= 0.0 { (x - 1e-9).ceil() } else { (x + 1e-9).floor() }) / scale;
            }
        }
        it.sanctified = true;
        Ok(it)
    }

    /// A Vaal Orb: corrupts the item with one of four outcomes, each as likely: nothing more, one to three modifiers
    /// replaced by new ones, an enchantment, or the kind's own (a socket, quality, or a modifier more or less).
    fn vaal(&self, rng: &mut Rng) -> CraftItem {
        let mut it = self.clone();
        it.corrupted = true;
        let kind = self.kind();
        let outcome = match rng.below(4) {
            0 => Vaal::Nothing,
            1 => it.vaal_reroll(rng),
            2 if !kind.enchants.is_empty() => {
                let id = kind.enchants[rng.below(kind.enchants.len())];
                it.enchants.push(enchantment(id, rng));
                Vaal::Enchanted
            }
            2 => Vaal::Nothing,
            _ => match kind.vaal_special() {
                // Past the usual limit.
                VaalSpecial::Socket => {
                    it.sockets.push(None);
                    Vaal::Socket
                }
                // How much isn't known: the quality stays as it was (set it by hand).
                VaalSpecial::Quality => Vaal::Quality,
                VaalSpecial::Affix if rng.below(2) == 0 => {
                    // Past the usual limits.
                    let fams = it.families();
                    let pool: Vec<(usize, u32)> =
                        kind.mods.iter().copied().filter(|&(id, _)| it.fits(&data().mods[id], &fams)).collect();
                    match pick_weighted(&pool, rng) {
                        Some(id) => {
                            it.add(id, rng);
                            Vaal::Added
                        }
                        None => Vaal::Nothing,
                    }
                }
                VaalSpecial::Affix => {
                    let remove = it.removable([true, true]);
                    if remove.is_empty() {
                        Vaal::Nothing
                    } else {
                        it.mods.remove(remove[rng.below(remove.len())]);
                        Vaal::Removed
                    }
                }
                VaalSpecial::Nothing => Vaal::Nothing,
            },
        };
        it.vaal = Some(outcome);
        it
    }

    /// One to three modifiers (not fractured, not unrevealed, no mark) replaced by new ones of the same side.
    fn vaal_reroll(&mut self, rng: &mut Rng) -> Vaal {
        let mut pool: Vec<usize> = (0..self.mods.len())
            .filter(|&i| {
                let m = &self.mods[i];
                !m.fractured && m.unrevealed.is_none() && m.mark.is_none()
            })
            .collect();
        if pool.is_empty() {
            return Vaal::Nothing;
        }
        let n = (1 + rng.below(3)).min(pool.len());
        let mut gone = Vec::new();
        for _ in 0..n {
            gone.push(pool.swap_remove(rng.below(pool.len())));
        }
        gone.sort_unstable_by(|a, b| b.cmp(a));
        let sides: Vec<u8> = gone.iter().map(|&i| self.mods.remove(i).affix).collect();
        for affix in sides {
            let draw = Draw { gens: gens(affix == PREFIX, affix == SUFFIX), min_lvl: 0, boost: None };
            if let Some(id) = pick_weighted(&self.candidates(draw), rng) {
                self.add(id, rng);
            }
        }
        Vaal::Rerolled(n as u8)
    }

    /// An Architect's Orb on a corrupted item: destroyed, or twice corrupted with a corruption enchantment more (of
    /// another kind than the one it has). Half and half, as players count it: the game doesn't publish the odds.
    fn architect(&self, rng: &mut Rng) -> CraftItem {
        let mut it = self.clone();
        if rng.below(2) == 0 {
            it.destroyed = true;
            return it;
        }
        it.twice = true;
        let fams: HashSet<&str> =
            self.enchants.iter().filter_map(CraftMod::def).flat_map(|d| d.fam.iter().map(String::as_str)).collect();
        let pool: Vec<usize> = self
            .kind()
            .enchants
            .iter()
            .copied()
            .filter(|&id| !data().mods[id].fam.iter().any(|f| fams.contains(f.as_str())))
            .collect();
        if !pool.is_empty() {
            it.enchants.push(enchantment(pool[rng.below(pool.len())], rng));
        }
        it
    }

    /// What an Orb of Sacrifice picks from, each evenly: the enchantments it can upgrade and the modifiers it can
    /// remove (positions).
    pub fn sacrifice_choices(&self) -> (Vec<usize>, Vec<usize>) {
        let kind = self.kind();
        let up = (0..self.enchants.len())
            .filter(|&i| self.enchants[i].def.is_some_and(|d| kind.upgrade_of(d).is_some()))
            .collect();
        (up, self.removable([true, true]))
    }

    /// An Orb of Sacrifice on a rare corrupted item: one of its corruption enchantments upgraded (the same kind,
    /// larger values; once each) and a random modifier removed (not a fractured one).
    fn sacrifice(&self, rng: &mut Rng) -> Result<CraftItem, &'static str> {
        self.need(&[Rarity::Rare])?;
        let kind = self.kind();
        let can: Vec<(usize, usize)> = (0..self.enchants.len())
            .filter_map(|i| self.enchants[i].def.and_then(|d| kind.upgrade_of(d)).map(|up| (i, up)))
            .collect();
        if can.is_empty() {
            return Err(tr!("The item has no corruption enchantment left to upgrade."));
        }
        let mut it = self.clone();
        let (at, up) = can[rng.below(can.len())];
        it.enchants[at] = enchantment(up, rng);
        let remove = it.removable([true, true]);
        if !remove.is_empty() {
            it.mods.remove(remove[rng.below(remove.len())]);
        }
        Ok(it)
    }

    /// A catalyst: the item's quality becomes this type, filled to the most it can have, 20% or more with "+X% to
    /// Maximum Quality" (how many catalysts that takes depends on the item level, so they aren't counted).
    fn catalyse(&self, c: Catalyst) -> Result<CraftItem, &'static str> {
        if !self.kind().takes_catalysts() {
            return Err(tr!("Catalysts only work on rings, amulets and jewels."));
        }
        let most = self.catalyst_limit();
        if self.quality.is_some_and(|(had, q)| had == c && q >= most) {
            return Err(tr!("The item already has the most quality of this type."));
        }
        let mut it = self.clone();
        it.quality = Some((c, most));
        Ok(it)
    }

    /// A flux (since 1.0): one random resistance modifier of another element (not fractured) becomes its
    /// equivalent of this one, its values at the same place in the new ranges. It never makes a second modifier of
    /// its element.
    fn flux(&self, to: Element, rng: &mut Rng) -> Result<CraftItem, &'static str> {
        self.need(&[Rarity::Magic, Rarity::Rare])?;
        let kind = self.kind();
        let col = to.column();
        let of_element = |id: usize| kind.flux.iter().any(|r| r[col] == id as i64);
        if self.mods.iter().any(|m| m.def.is_some_and(of_element)) {
            return Err(tr!("The item already has a resistance modifier of this element."));
        }
        // What each modifier would become. Chaos resistance is never turned into another.
        let turned = |m: &CraftMod| {
            let id = m.def.filter(|_| !m.fractured && m.unrevealed.is_none() && m.mark.is_none())? as i64;
            let row = kind.flux.iter().find(|r| (0..3).any(|c| c != col && r[c] == id))?;
            usize::try_from(row[col]).ok()
        };
        let pool: Vec<(usize, usize)> =
            self.mods.iter().enumerate().filter_map(|(i, m)| Some((i, turned(m)?))).collect();
        if pool.is_empty() {
            return Err(tr!("There is no resistance modifier it can change."));
        }
        let (at, new) = pool[rng.below(pool.len())];
        let mut it = self.clone();
        let m = &mut it.mods[at];
        let old = m.def.unwrap_or(new);
        let (old_ranges, new_ranges) = (ranges(&data().mods[old].text), ranges(&data().mods[new].text));
        m.values = new_ranges
            .iter()
            .enumerate()
            .map(|(i, &(lo, hi, dec))| {
                let at = match (old_ranges.get(i), m.values.get(i)) {
                    (Some(&(a, b, _)), Some(&v)) if b > a => ((v - a) / (b - a)).clamp(0.0, 1.0),
                    _ => 0.5,
                };
                let scale = 10f64.powi(dec as i32);
                ((lo + at * (hi - lo)) * scale).round() / scale
            })
            .collect();
        m.def = Some(new);
        m.affix = data().mods[new].affix;
        Ok(it)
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

    /// Fracturing Orb: one random modifier becomes fractured. Since 1.0 a desecrated modifier (revealed or not)
    /// can't be fractured, and the item needs at least 4 that can. A mark not yet reforged counts toward the 4 and can
    /// be the one fractured: it then stays a mark the Reforging Bench can't reforge (seen in game). If another
    /// modifier is fractured, the bench later adds a fractured modifier of its own; once reforged, the item has a
    /// fractured modifier and takes no orb.
    fn fracture(&self, rng: &mut Rng) -> Result<CraftItem, &'static str> {
        self.need(&[Rarity::Rare])?;
        let pool: Vec<usize> =
            (0..self.mods.len()).filter(|&i| !self.mods[i].desecrated && self.mods[i].unrevealed.is_none()).collect();
        if pool.len() < 4 {
            return Err(tr!("Needs a rare item with at least 4 modifiers that can be fractured (not desecrated)."));
        }
        if self.mods.iter().any(|m| m.fractured) {
            return Err(tr!("The item already has a fractured modifier."));
        }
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
        // One crafted modifier at a time (two with Astrid's Creativity) since 0.5.0.
        if self.crafted_count() >= self.crafted_max() {
            return Err(tr!("The item can't have another crafted modifier."));
        }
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
            it.fracture_essence(name);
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
        it.fracture_essence(name);
        Ok(it)
    }

    /// Since 1.0 the modifier of some essences (the one just added) comes fractured: see `FRACTURED_ESSENCES`.
    fn fracture_essence(&mut self, name: &str) {
        if FRACTURED_ESSENCES.contains(&name)
            && let Some(m) = self.mods.last_mut()
        {
            m.fractured = true;
        }
    }

    fn desecrate(&self, bone: Bone, omens: &BTreeSet<Omen>, rng: &mut Rng) -> Result<CraftItem, &'static str> {
        if self.kind().bone().is_none() {
            return Err(tr!("Abyssal bones don't work on this item."));
        }
        self.need(&[Rarity::Rare])?;
        if bone == Bone::Gnawed && self.ilvl > 64 {
            return Err(tr!("Gnawed bones only work up to item level 64."));
        }
        if omens.contains(&Omen::Putrefaction) {
            return Ok(self.putrefy(bone, rng));
        }
        if self.mods.iter().any(|m| m.desecrated) {
            return Err(tr!("The item already has a desecrated modifier."));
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
            mark: None,
        };
        let options = it.reveal_options(affix, min_level, lord, rng);
        if let Some(u) = m.unrevealed.as_mut() {
            u.options = options;
        }
        it.mods.push(m);
        Ok(it)
    }

    /// Omen of Putrefaction: every modifier but the fractured ones replaced by unrevealed ones, as many as the item
    /// has room for, and the item corrupted.
    fn putrefy(&self, bone: Bone, rng: &mut Rng) -> CraftItem {
        let mut it = self.clone();
        it.mods.retain(|m| m.fractured);
        let min_level = if bone == Bone::Ancient { 40 } else { 0 };
        while let Some(affix) = [PREFIX, SUFFIX].into_iter().filter(|&g| it.room(g)).min_by_key(|&g| it.count(g)) {
            let options = it.reveal_options(affix, min_level, None, rng);
            it.mods.push(CraftMod {
                def: None,
                affix,
                values: Vec::new(),
                copied: Vec::new(),
                fractured: false,
                desecrated: true,
                unrevealed: Some(Unrevealed { min_level, lord: None, options, rerolled: false }),
                mark: None,
            });
        }
        it.corrupted = true;
        it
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
        // Another modifier revealed since may have taken its family.
        let fams = self.families();
        if data().mods[id].fam.iter().any(|f| fams.contains(f.as_str())) {
            return Err(tr!("The item already has a modifier of this kind."));
        }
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

    /// A Conquerors of Wraeclast currency on the modifier at `at`: a Forgemark or Bloodmark takes its place (on its
    /// side: an assumption, the game doesn't say), an Upgrading Forgemark goes on it. A rare item only, with no
    /// fractured modifier (so a reforged item takes no more marks).
    fn mark(&self, mark: Mark, at: Option<usize>) -> Result<CraftItem, &'static str> {
        if self.kind().mark_currency(mark).is_none() {
            return Err(match mark {
                Mark::Blood(_) => tr!("This Bloodvial has no Bloodforged modifier for this item."),
                _ => tr!("This currency doesn't work on this item."),
            });
        }
        self.need(&[Rarity::Rare])?;
        if self.mods.iter().any(|m| m.fractured) {
            return Err(tr!("An item with a fractured modifier can't be marked."));
        }
        if mark == Mark::Upgrade && self.ilvl > UPGRADE_LEVEL {
            return Err(tr!("Upgrading Forgemarks only work on items up to level 35."));
        }
        if let Mark::Blood(f) = mark {
            if self.mods.iter().any(|m| matches!(m.mark, Some(Mark::Blood(_)))) {
                return Err(tr!("The item already has a Bloodmark: one per item."));
            }
            if self.blood_pool(f).is_empty() {
                return Err(tr!("Bloodforged modifiers need item level 65."));
            }
        }
        let Some(at) = at else {
            return Err(tr!("Drop it on the modifier it goes on."));
        };
        let Some(m) = self.mods.get(at) else {
            return Err(tr!("Drop it on the modifier it goes on."));
        };
        if m.mark.is_some() {
            return Err(tr!("That modifier already has a mark."));
        }
        if m.unrevealed.is_some() {
            return Err(tr!("Reveal the modifier first."));
        }
        let mut it = self.clone();
        match mark {
            Mark::Upgrade => {
                if m.desecrated {
                    return Err(tr!("A desecrated modifier can't be fractured, so it can't be upgraded."));
                }
                if self.upgraded(at).is_none() {
                    return Err(tr!("That modifier has no better tier for this item."));
                }
                it.mods[at].mark = Some(mark);
            }
            Mark::Blood(_) => {
                if m.affix != SUFFIX {
                    return Err(tr!("A Bloodmark goes in place of a suffix."));
                }
                it.mods[at] = CraftMod::marked(SUFFIX, mark);
            }
            Mark::Forge(_) => {
                it.mods[at] = CraftMod::marked(m.affix, mark);
                if it.forge_pool(at).is_empty() {
                    return Err(tr!("No modifier can roll in its place."));
                }
            }
        }
        Ok(it)
    }

    /// What the Forgemark at `at` can become: a modifier of the usual pool on its side, from its level, that the item
    /// can take, by weight.
    fn forge_pool(&self, at: usize) -> Vec<(usize, u32)> {
        let Some(m) = self.mods.get(at) else { return Vec::new() };
        let Some(mark @ Mark::Forge(_)) = m.mark else { return Vec::new() };
        let mods = &data().mods;
        let fams = self.families();
        self.kind()
            .mods
            .iter()
            .copied()
            .filter(|&(id, w)| {
                let d = &mods[id];
                w > 0 && d.affix == m.affix && d.lvl >= mark.min_level() && self.fits(d, &fams)
            })
            .collect()
    }

    /// The faction's Bloodforged modifiers the item level allows.
    fn blood_pool(&self, f: Faction) -> Vec<usize> {
        let mods = &data().mods;
        self.kind()
            .bloodmarks
            .iter()
            .copied()
            .filter(|&id| mods[id].blood == f.id() && mods[id].lvl <= self.ilvl)
            .collect()
    }

    /// The modifier at `at` one tier better, if its group has one the item level allows.
    fn upgraded(&self, at: usize) -> Option<usize> {
        let kind = self.kind();
        let id = self.mods.get(at)?.def?;
        let (tier, _) = kind.tier(id)?;
        let group = &kind.groups[kind.group_of(id)?];
        if group.desecrated || group.blood || tier < 2 {
            return None;
        }
        let (better, _) = group.tiers[usize::from(tier) - 2];
        (data().mods[better].lvl <= self.ilvl).then_some(better)
    }

    /// What the mark at `at` can become at the Reforging Bench, with weights: each as likely for a Bloodmark, the one
    /// better tier for an Upgrading Forgemark.
    fn reforge_pool(&self, at: usize) -> Vec<(usize, u32)> {
        match self.mods.get(at).and_then(|m| m.mark) {
            Some(Mark::Forge(_)) => self.forge_pool(at),
            Some(Mark::Upgrade) => self.upgraded(at).map(|id| (id, 1)).into_iter().collect(),
            Some(Mark::Blood(f)) => self.blood_pool(f).into_iter().map(|id| (id, 1)).collect(),
            None => Vec::new(),
        }
    }

    /// The Reforging Bench: every mark becomes a fractured modifier with new values (`reforge_pool`), in order, each
    /// taking its families before the next one is drawn. A mark a Fracturing Orb fractured stays as it is.
    fn reforge(&self, rng: &mut Rng) -> Result<CraftItem, &'static str> {
        if !self.mods.iter().any(|m| m.mark.is_some() && !m.fractured) {
            return Err(if self.mods.iter().any(|m| m.mark.is_some()) {
                tr!("A fractured mark can't be reforged.")
            } else {
                tr!("No modifier has a mark: put one on with a Conquerors of Wraeclast currency first.")
            });
        }
        let mut it = self.clone();
        for at in 0..it.mods.len() {
            if it.mods[at].mark.is_none() || it.mods[at].fractured {
                continue;
            }
            let Some(id) = pick_weighted(&it.reforge_pool(at), rng) else {
                return Err(tr!("No modifier can roll in place of a mark."));
            };
            let d = &data().mods[id];
            let m = &mut it.mods[at];
            m.def = Some(id);
            m.affix = d.affix;
            m.values = roll(&d.text, rng);
            m.mark = None;
            m.fractured = true;
        }
        Ok(it)
    }

    /// The odds of a step that adds modifiers: how likely each pool modifier is to be added, and how likely at least
    /// one of `targets` is. `None` for steps that add nothing at random, or can't be used now.
    ///
    /// For an abyssal bone, how likely each modifier is to be among the three choices offered when the desecrated
    /// modifier is revealed.
    pub fn odds(&self, action: &Action, omens: &BTreeSet<Omen>, targets: &HashSet<usize>) -> Option<Odds> {
        if *action == Action::Reforge {
            self.check(action, omens).ok()?;
            return Some(self.reforge_odds(targets));
        }
        if let Action::Desecrate(bone) = action {
            self.check(action, omens).ok()?;
            let on: BTreeSet<Omen> = omens_used(action, omens, self).into_iter().collect();
            if on.contains(&Omen::Putrefaction) {
                return None;
            }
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
        // A corrupted or sanctified item takes no orb.
        self.check(action, omens).ok()?;
        let on: BTreeSet<Omen> = omens_used(action, omens, self).into_iter().collect();
        let plan = self.plan(action, &on).ok()?;
        let mut odds = Odds { per_mod: HashMap::new(), any: 0.0, exact: true, rerolled: None, lost: 0.0 };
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
        // Every removal is as likely.
        let removals: Vec<Vec<usize>> =
            if plan.remove.is_empty() { vec![Vec::new()] } else { plan.remove.iter().map(|&i| vec![i]).collect() };
        let share = 1.0 / removals.len() as f64;
        for gone in removals {
            if gone.iter().any(|&i| self.mods[i].def.is_some_and(|d| targets.contains(&d))) {
                odds.lost += share;
            }
            let it = self.without(&plan, &gone);
            it.draw_odds(&plan.draws, share, false, targets, &mut odds);
        }
        Some(odds)
    }

    /// `odds` of the Reforging Bench: exact with one mark, counted over samples with more (each mark's draw takes
    /// families from the next).
    fn reforge_odds(&self, targets: &HashSet<usize>) -> Odds {
        let marks: Vec<usize> =
            (0..self.mods.len()).filter(|&i| self.mods[i].mark.is_some() && !self.mods[i].fractured).collect();
        let mut odds = Odds { per_mod: HashMap::new(), any: 0.0, exact: true, rerolled: None, lost: 0.0 };
        if let [at] = marks[..] {
            let pool = self.reforge_pool(at);
            let total: f64 = pool.iter().map(|&(_, w)| f64::from(w)).sum();
            for (id, w) in pool {
                let p = f64::from(w) / total;
                *odds.per_mod.entry(id).or_default() += p;
                if targets.contains(&id) {
                    odds.any += p;
                }
            }
            return odds;
        }
        odds.exact = false;
        let mut rng = Rng::new(0x5eed);
        let share = 1.0 / REFORGE_SAMPLES as f64;
        for _ in 0..REFORGE_SAMPLES {
            let Ok(it) = self.reforge(&mut rng) else { continue };
            let added: HashSet<usize> = marks.iter().filter_map(|&i| it.mods[i].def).collect();
            for id in &added {
                *odds.per_mod.entry(*id).or_default() += share;
            }
            if added.iter().any(|d| targets.contains(d)) {
                odds.any += share;
            }
        }
        odds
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
        let mut odds = Odds { per_mod: HashMap::new(), any: 0.0, exact: true, rerolled: None, lost: 0.0 };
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
            .position(|k| covers_class(&k.cls, &item.item_class) && k.bases.contains(&item.base))
            .or_else(|| d.kinds.iter().position(|k| k.cls == item.item_class))
            .or_else(|| d.kinds.iter().position(|k| covers_class(&k.cls, &item.item_class)))
        else {
            return Err(tr!("Pover has no modifier list for this item."));
        };
        if item.unidentified {
            return Err(tr!("Identify the item first."));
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
            .chain(k.bloodmarks.iter().copied())
            .chain(k.essences.iter().map(|e| e.id))
            .collect();
        let mut out = CraftItem::new(kind, &item.base, item.item_level.unwrap_or(1));
        out.rarity = rarity;
        out.corrupted = item.corrupted;
        out.twice = item.twice_corrupted;
        out.sanctified = item.sanctified;
        // Its corruption enchantments: a Vaal Orb's, or their Orb of Sacrifice upgrades.
        let enchant_pool: Vec<usize> = k.enchants.iter().copied().chain(k.upgrades.iter().flatten().copied()).collect();
        for m in item.mods.iter().filter(|m| m.kind == ModKind::Enchant) {
            // An enchantment and its upgrade read the same: the values tell them apart.
            let read: Vec<(usize, Vec<f64>)> = enchant_pool
                .iter()
                .filter_map(|&id| read_values(&d.mods[id].text, &m.lines).map(|v| (id, v)))
                .collect();
            let fits = |(id, v): &&(usize, Vec<f64>)| {
                ranges(&d.mods[*id].text).iter().zip(v).all(|(&(lo, hi, _), &x)| (lo..=hi).contains(&x))
            };
            let found = read.iter().find(fits).or(read.first()).cloned();
            out.enchants.push(match found {
                Some((id, values)) => {
                    let mut cm = CraftMod::new(id, values);
                    cm.affix = 0;
                    cm
                }
                None => CraftMod {
                    def: None,
                    affix: 0,
                    values: Vec::new(),
                    copied: m.lines.clone(),
                    fractured: false,
                    desecrated: false,
                    unrevealed: None,
                    mark: None,
                },
            });
        }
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
                    mark: None,
                },
            };
            cm.fractured = m.fractured;
            cm.desecrated = m.desecrated;
            out.mods.push(cm);
        }
        // Armour and weapons: their quality, sockets and the augments in them (as far as their lines tell).
        if out.quality_limit() > 0 {
            out.item_quality = item.quality.unwrap_or(0);
        }
        if out.kind().takes_runes() && item.sockets > 0 {
            let n = item.sockets as usize;
            let mut sockets = augment::guess(item).unwrap_or_default();
            sockets.resize(n, None);
            out.sockets = sockets;
        }
        Ok(out)
    }
}

// ------------------------------------------------------------------ an item a build wears

/// An explicit line of an item a build wears, as Path of Building has it: one game line, with its side when known.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BuildLine {
    pub text: String,
    pub affix: Option<u8>,
    pub fractured: bool,
    pub desecrated: bool,
    pub crafted: bool,
}

/// A line with its numbers (ranges or values) as `#` and no signs: lines that can be the same modifier look alike.
fn line_shape(line: &str) -> String {
    let shape = RANGE.replace_all(line.trim(), "#");
    NUMBER.replace_all(&shape, "#").replace(['+', '-'], "")
}

impl CraftItem {
    /// An item a build wears, read from its explicit lines: each run of lines that one modifier of the item's pool
    /// reads, the longest first, with its values within its ranges, on its side when known and no family twice. The
    /// lines no modifier reads are answered by index, to keep as they are. `None` when Pover has no pool for the base.
    pub fn from_lines(base: &str, ilvl: u32, rarity: Rarity, lines: &[BuildLine]) -> Option<(CraftItem, Vec<usize>)> {
        let d = data();
        let kind = d.kinds.iter().position(|k| k.bases.iter().any(|b| b == base))?;
        let k = &d.kinds[kind];
        let mut out = CraftItem::new(kind, base, ilvl.max(1));
        out.rarity = rarity;
        let essences: Vec<usize> = k.essences.iter().map(|e| e.id).collect();
        let usual: Vec<usize> = k
            .mods
            .iter()
            .map(|&(id, _)| id)
            .chain(k.desecrated.iter().copied())
            .chain(k.bloodmarks.iter().copied())
            .collect();
        let shapes: HashMap<usize, Vec<String>> = usual
            .iter()
            .chain(&essences)
            .map(|&id| (id, d.mods[id].text.iter().map(|l| line_shape(l)).collect()))
            .collect();
        let longest = shapes.values().map(Vec::len).max().unwrap_or(1);
        let line_shapes: Vec<String> = lines.iter().map(|l| line_shape(&l.text)).collect();
        let mut fams: HashSet<&str> = HashSet::new();
        let mut unread = Vec::new();
        let mut i = 0;
        while i < lines.len() {
            let mut found: Option<(usize, Vec<f64>, usize)> = None;
            'sizes: for n in (1..=longest.min(lines.len() - i)).rev() {
                let run = &lines[i..i + n];
                // A modifier's lines share its state and its side.
                let first = &run[0];
                let same = run.iter().all(|l| {
                    (l.fractured, l.desecrated, l.crafted) == (first.fractured, first.desecrated, first.crafted)
                });
                let sides: HashSet<u8> = run.iter().filter_map(|l| l.affix).collect();
                if !same || sides.len() > 1 {
                    continue;
                }
                let side = sides.into_iter().next();
                let texts: Vec<String> = run.iter().map(|l| l.text.clone()).collect();
                let pool: Box<dyn Iterator<Item = &usize>> = if first.crafted {
                    Box::new(essences.iter().chain(&usual))
                } else {
                    Box::new(usual.iter().chain(&essences))
                };
                for &id in pool {
                    let def = &d.mods[id];
                    let shape = &shapes[&id];
                    if shape.len() != n || shape.iter().zip(&line_shapes[i..i + n]).any(|(a, b)| a != b) {
                        continue;
                    }
                    if side.is_some_and(|s| s != def.affix) || def.fam.iter().any(|f| fams.contains(f.as_str())) {
                        continue;
                    }
                    let Some(values) = read_values(&def.text, &texts) else { continue };
                    let within = ranges(&def.text)
                        .iter()
                        .zip(&values)
                        .all(|(&(lo, hi, _), &v)| v >= lo - 1e-9 && v <= hi + 1e-9);
                    if within {
                        found = Some((id, values, n));
                        break 'sizes;
                    }
                }
            }
            match found {
                Some((id, values, n)) => {
                    let mut m = CraftMod::new(id, values);
                    m.fractured = lines[i].fractured;
                    m.desecrated = lines[i].desecrated;
                    fams.extend(d.mods[id].fam.iter().map(String::as_str));
                    out.mods.push(m);
                    i += n;
                }
                None => {
                    unread.push(i);
                    i += 1;
                }
            }
        }
        Some((out, unread))
    }
}

// ------------------------------------------------------------------ editing by hand

/// Values kept within their ranges, at the ranges' decimals.
fn clamp_values(text: &[String], values: &[f64]) -> Vec<f64> {
    ranges(text)
        .into_iter()
        .zip(values)
        .map(|((lo, hi, d), &v)| {
            let scale = 10f64.powi(d as i32);
            (v.clamp(lo, hi) * scale).round() / scale
        })
        .collect()
}

/// Values moved from one tier's ranges to another's, each at the same place within its range.
fn rescale(from: &[String], to: &[String], values: &[f64]) -> Vec<f64> {
    let old = ranges(from);
    let new = ranges(to);
    let moved: Vec<f64> = new
        .iter()
        .enumerate()
        .map(|(i, &(lo, hi, _))| match (old.get(i), values.get(i)) {
            (Some(&(a, b, _)), Some(&v)) if b > a => lo + (v - a) / (b - a) * (hi - lo),
            _ => hi,
        })
        .collect();
    clamp_values(to, &moved)
}

impl CraftItem {
    /// Every modifier that can be put on the item by hand: its pool's, the Abyssal Lords' own, the Bloodforged ones
    /// and the crafted ones its essences, alloys and Liquid Emotions add.
    pub fn hand_pool(&self) -> Vec<usize> {
        let k = self.kind();
        let mut seen = HashSet::new();
        k.mods
            .iter()
            .map(|&(id, _)| id)
            .chain(k.desecrated.iter().copied())
            .chain(k.bloodmarks.iter().copied())
            .chain(k.essences.iter().map(|e| e.id))
            .filter(|id| seen.insert(*id))
            .collect()
    }

    /// The crafted modifiers of the item's essences, alloys and Liquid Emotions, each with the names of those that
    /// add it, prefixes first. Modifiers with the same text are one (the data has a copy of Essence of Enhancement's
    /// for each kind of defence, and one of Essence of the Infinite's for each attribute).
    pub fn crafted_pool(&self) -> Vec<(usize, Vec<&'static str>)> {
        let mods = &data().mods;
        let mut out: Vec<(usize, Vec<&'static str>)> = Vec::new();
        for e in &self.kind().essences {
            let same = |id: &usize| mods[*id].affix == mods[e.id].affix && mods[*id].text == mods[e.id].text;
            match out.iter_mut().find(|(id, _)| same(id)) {
                Some((_, names)) if !names.contains(&e.name.as_str()) => names.push(&e.name),
                Some(_) => {}
                None => out.push((e.id, vec![&e.name])),
            }
        }
        out.sort_by_key(|(id, _)| data().mods[*id].affix);
        out
    }

    /// Whether a modifier can be desecrated on this item: on items abyssal bones work on, but crafted and
    /// Bloodforged ones (the Abyssal Lords' own always are).
    pub fn can_desecrate(&self, id: usize) -> bool {
        let d = &data().mods[id];
        self.kind().bone().is_some() && !d.essence && d.blood.is_empty()
    }

    /// A modifier's marks as the item allows them: the Abyssal Lords' own are always desecrated, Bloodforged ones
    /// always fractured (the Reforging Bench makes them so).
    fn marked_as(&self, m: &mut CraftMod, fractured: bool, desecrated: bool) {
        let Some(id) = m.def else { return };
        m.fractured = fractured || !data().mods[id].blood.is_empty();
        m.desecrated = self.kind().desecrated.contains(&id) || (desecrated && self.can_desecrate(id));
    }

    /// The item with `m` in place of the modifier at `at`, or added (`None`). The rarity goes up when the item needs
    /// it (a first modifier makes a normal item magic, a second prefix a magic one rare); the item's limits still hold:
    /// room for prefixes and suffixes, one modifier of a family, its crafted modifiers.
    fn placed(&self, m: CraftMod, at: Option<usize>) -> Result<CraftItem, &'static str> {
        let Some(id) = m.def else { return Err(tr!("This modifier can't roll on this item.")) };
        if !self.hand_pool().contains(&id) {
            return Err(tr!("This modifier can't roll on this item."));
        }
        let d = &data().mods[id];
        let others: HashSet<&str> = self
            .mods
            .iter()
            .enumerate()
            .filter(|&(i, _)| Some(i) != at)
            .filter_map(|(_, m)| m.def())
            .flat_map(|d| d.fam.iter().map(String::as_str))
            .collect();
        if d.fam.iter().any(|f| others.contains(f.as_str())) {
            return Err(tr!("The item already has a modifier of this kind."));
        }
        let mut it = self.clone();
        match at {
            Some(i) if i < it.mods.len() => it.mods[i] = m,
            Some(_) => return Err(tr!("This modifier can't roll on this item.")),
            None => it.mods.push(m),
        }
        if d.essence && it.crafted_count() > it.crafted_max() {
            return Err(tr!("The item can't have another crafted modifier."));
        }
        if it.rarity == Rarity::Normal {
            it.rarity = Rarity::Magic;
        }
        let over = |it: &CraftItem| [PREFIX, SUFFIX].into_iter().find(|&g| it.count(g) > it.max(g));
        if it.rarity == Rarity::Magic && over(&it).is_some() {
            it.rarity = Rarity::Rare;
        }
        if let Some(g) = over(&it) {
            return Err(Self::no_room(gens(g == PREFIX, g == SUFFIX)));
        }
        it.locked = None;
        Ok(it.quality_fitted())
    }

    /// The item with this modifier of its pool added by hand, its values rolled.
    pub fn with_mod(
        &self,
        id: usize,
        fractured: bool,
        desecrated: bool,
        rng: &mut Rng,
    ) -> Result<CraftItem, &'static str> {
        let Some(d) = data().mods.get(id) else { return Err(tr!("This modifier can't roll on this item.")) };
        let mut m = CraftMod::new(id, roll(&d.text, rng));
        self.marked_as(&mut m, fractured, desecrated);
        self.placed(m, None)
    }

    /// The modifier at `at` as another tier of its group, its values at the same place within the new ranges.
    pub fn with_tier(&self, at: usize, id: usize) -> Result<CraftItem, &'static str> {
        let Some(old) = self.mods.get(at).filter(|m| m.unrevealed.is_none()) else {
            return Err(tr!("This modifier can't roll on this item."));
        };
        let (Some(from), Some(to)) = (old.def(), data().mods.get(id)) else {
            return Err(tr!("This modifier can't roll on this item."));
        };
        let mut m = CraftMod::new(id, rescale(&from.text, &to.text, &old.values));
        m.mark = old.mark;
        self.marked_as(&mut m, old.fractured, old.desecrated);
        self.placed(m, Some(at))
    }

    /// The modifier at `at` with these values, each kept within its range.
    pub fn with_values(&self, at: usize, values: &[f64]) -> Result<CraftItem, &'static str> {
        let Some(m) = self.mods.get(at).filter(|m| m.unrevealed.is_none()) else {
            return Err(tr!("This modifier can't roll on this item."));
        };
        let Some(d) = m.def() else { return Err(tr!("This modifier can't roll on this item.")) };
        let mut values: Vec<f64> = values.to_vec();
        values.resize(m.values.len(), 0.0);
        let mut it = self.clone();
        it.mods[at].values = clamp_values(&d.text, &values);
        it.locked = None;
        Ok(it)
    }

    /// The modifier at `at` fractured or not, desecrated or not (as far as the item allows).
    pub fn with_marks(&self, at: usize, fractured: bool, desecrated: bool) -> Result<CraftItem, &'static str> {
        let Some(m) = self.mods.get(at).filter(|m| m.def.is_some() && m.unrevealed.is_none()) else {
            return Err(tr!("This modifier can't roll on this item."));
        };
        let mut m = m.clone();
        self.marked_as(&mut m, fractured, desecrated);
        self.placed(m, Some(at))
    }

    /// The item without the modifier at `at`.
    pub fn without_mod(&self, at: usize) -> Result<CraftItem, &'static str> {
        if at >= self.mods.len() {
            return Err(tr!("There is no modifier it can remove."));
        }
        let mut it = self.clone();
        it.mods.remove(at);
        it.locked = None;
        Ok(it.quality_fitted())
    }

    /// The item at another rarity: a normal item has no modifiers, a magic one a prefix and a suffix at most.
    pub fn with_rarity(&self, rarity: Rarity) -> Result<CraftItem, &'static str> {
        let mut it = self.clone();
        it.rarity = rarity;
        if rarity == Rarity::Normal && !it.mods.is_empty() {
            return Err(tr!("A normal item has no modifiers: remove them first."));
        }
        if [PREFIX, SUFFIX].into_iter().any(|g| it.count(g) > it.max(g)) {
            return Err(match rarity {
                Rarity::Magic => tr!("A magic item has one prefix and one suffix at most."),
                _ => tr!("The item has no room for another modifier."),
            });
        }
        it.locked = None;
        Ok(it)
    }

    /// The item with this much quality (armour and weapons).
    pub fn with_quality(&self, quality: u32) -> Result<CraftItem, &'static str> {
        let limit = self.quality_limit().max(self.item_quality);
        if limit == 0 {
            return Err(tr!("This item has no quality."));
        }
        let mut it = self.clone();
        it.item_quality = quality.min(limit);
        Ok(it)
    }

    /// The item with this many augment sockets: those beyond lose their augments.
    pub fn with_socket_count(&self, count: usize) -> Result<CraftItem, &'static str> {
        let limit = self.socket_limit().max(self.sockets.len());
        if limit == 0 {
            return Err(tr!("This item has no augment sockets."));
        }
        let mut it = self.clone();
        it.sockets.resize(count.min(limit), None);
        Ok(it)
    }

    /// The item with this augment in a socket (`None`: emptied). Serle's Triumph and Astrid's Creativity go in one
    /// socket of an item at most; a rune that takes away room the item's modifiers use can't come out.
    pub fn with_augment(&self, socket: usize, augment: Option<usize>) -> Result<CraftItem, &'static str> {
        if socket >= self.sockets.len() {
            return Err(tr!("This item has no augment sockets."));
        }
        if let Some(a) = augment {
            if !self.augment_choices().contains(&a) {
                return Err(tr!("This rune does nothing on this item."));
            }
            let name = augment::all()[a].name.as_str();
            let meta = MetaRune::ALL.iter().any(|r| r.name() == name);
            let elsewhere = self
                .sockets
                .iter()
                .enumerate()
                .any(|(i, s)| i != socket && s.is_some_and(|b| augment::all()[b].name == name));
            if meta && elsewhere {
                return Err(tr!("The item already has this rune: one per item."));
            }
        }
        let mut it = self.clone();
        it.sockets[socket] = augment;
        if [PREFIX, SUFFIX].into_iter().any(|g| it.count(g) > it.max(g)) {
            return Err(tr!("The item's modifiers need the room this rune gives."));
        }
        if it.crafted_count() > it.crafted_max() {
            return Err(tr!("The item's crafted modifiers need this rune."));
        }
        it.locked = None;
        Ok(it)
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
    /// The chance the step removes a target modifier already on the item (a Chaos Orb's removal).
    pub lost: f64,
}

// ------------------------------------------------------------------ a session

/// A state of the item, with the omens used up by the step from or to it.
#[derive(Debug, Clone)]
struct Step {
    item: CraftItem,
    spent: BTreeMap<String, u32>,
    free: BTreeMap<FreeStep, u32>,
    omens: Vec<Omen>,
}

/// A step that used up nothing with a price: listed beside what was used, so every step shows.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum FreeStep {
    /// Quality from catalysts (game name): how many fill it depends on the item level, so they aren't counted.
    Catalyst(String),
    /// A desecrated modifier revealed.
    Reveal,
    /// The Reforging Bench.
    Reforge,
    /// The item changed by hand.
    Hand,
}

impl FreeStep {
    /// What a step that used nothing up was (`None`: it used something up).
    fn of(action: &Action, kind: &KindDef, used: &[String]) -> Option<Self> {
        if !used.is_empty() {
            return None;
        }
        Some(match action {
            Action::Catalyst(_) => FreeStep::Catalyst(action.item_name(kind)),
            Action::Reveal { .. } => FreeStep::Reveal,
            Action::Reforge => FreeStep::Reforge,
            _ => FreeStep::Hand,
        })
    }
}

/// An item being crafted: its steps can be undone and redone, and what they used up is counted.
#[derive(Debug, Clone)]
pub struct Session {
    pub item: CraftItem,
    /// Game name → how many.
    pub spent: BTreeMap<String, u32>,
    /// The steps that used nothing up, by what they were → how many.
    pub free: BTreeMap<FreeStep, u32>,
    /// The states before each step, with the omens the step used up.
    history: Vec<Step>,
    /// The states undone, the next one to redo last.
    undone: Vec<Step>,
    /// Goes up with every change, so odds worked out for one state can be kept.
    pub version: u64,
}

impl Session {
    pub fn new(item: CraftItem) -> Self {
        Self {
            item,
            spent: BTreeMap::new(),
            free: BTreeMap::new(),
            history: Vec::new(),
            undone: Vec::new(),
            version: 0,
        }
    }

    pub fn apply(&mut self, action: &Action, omens: &BTreeSet<Omen>, rng: &mut Rng) -> Result<Outcome, &'static str> {
        let out = self.item.apply(action, omens, rng)?;
        let used = omens_used(action, omens, &self.item);
        let free = FreeStep::of(action, self.item.kind(), &out.used);
        let before = std::mem::replace(&mut self.item, out.item.clone());
        self.history.push(Step { item: before, spent: self.spent.clone(), free: self.free.clone(), omens: used });
        for u in &out.used {
            *self.spent.entry(u.clone()).or_default() += 1;
        }
        if let Some(f) = free {
            *self.free.entry(f).or_default() += 1;
        }
        self.undone.clear();
        self.version += 1;
        Ok(out)
    }

    /// Uses `action` again and again, with the same omens each time (each one bought anew), until the item has a
    /// modifier of every target group in `done` or `max` tries are spent. It all is one step to undo. Returns how
    /// many tries it took; it stops early when the action no longer works on the item.
    pub fn repeat(
        &mut self,
        action: &Action,
        omens: &BTreeSet<Omen>,
        max: u32,
        done: &BTreeSet<usize>,
        rng: &mut Rng,
    ) -> Result<u32, &'static str> {
        let finished = |it: &CraftItem| {
            let (have, of) = it.targets_met(done);
            of > 0 && have == of
        };
        if finished(&self.item) {
            return Err(tr!("The item already has every target."));
        }
        let mut item = self.item.clone();
        let mut spent = self.spent.clone();
        let mut free = self.free.clone();
        let mut used = Vec::new();
        let mut tries = 0;
        while tries < max {
            let out = match item.apply(action, omens, rng) {
                Ok(out) => out,
                Err(e) if tries == 0 => return Err(e),
                Err(_) => break,
            };
            if tries == 0 {
                used = omens_used(action, omens, &item);
            }
            if tries == 0
                && let Some(f) = FreeStep::of(action, item.kind(), &out.used)
            {
                *free.entry(f).or_default() += 1;
            }
            for u in &out.used {
                *spent.entry(u.clone()).or_default() += 1;
            }
            item = out.item;
            tries += 1;
            if finished(&item) {
                break;
            }
        }
        let before = std::mem::replace(&mut self.item, item);
        let spent_before = std::mem::replace(&mut self.spent, spent);
        let free_before = std::mem::replace(&mut self.free, free);
        self.history.push(Step { item: before, spent: spent_before, free: free_before, omens: used });
        self.undone.clear();
        self.version += 1;
        Ok(tries)
    }

    /// The item changed by hand: one step to undo, nothing used up.
    pub fn edit(&mut self, item: CraftItem) {
        if item == self.item {
            return;
        }
        let before = std::mem::replace(&mut self.item, item);
        self.history.push(Step { item: before, spent: self.spent.clone(), free: self.free.clone(), omens: Vec::new() });
        *self.free.entry(FreeStep::Hand).or_default() += 1;
        self.undone.clear();
        self.version += 1;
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
            free: std::mem::replace(&mut self.free, step.free),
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
            free: std::mem::replace(&mut self.free, step.free),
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

    /// Omens that pick a side are greyed when that side is full (adding) or has nothing removable (removing).
    #[test]
    fn side_omens_need_their_side() {
        let mut rng = Rng::new(5);
        let mut it = rare("rings", 2, &mut rng);
        while it.count(PREFIX) < it.max(PREFIX) {
            it = it.apply(&Action::Exalted(Grade::Normal), &with(&[Omen::SinistralExaltation]), &mut rng).unwrap().item;
        }
        assert!(omen_why_not(Omen::SinistralNecromancy, &it).is_some());
        assert!(omen_why_not(Omen::SinistralExaltation, &it).is_some());
        assert!(omen_why_not(Omen::SinistralAnnulment, &it).is_none());
        if it.count(SUFFIX) < it.max(SUFFIX) {
            assert!(omen_why_not(Omen::DextralNecromancy, &it).is_none());
        }
        if it.count(SUFFIX) == 0 {
            assert!(omen_why_not(Omen::DextralAnnulment, &it).is_some());
        }
    }

    /// The defence breakdown's steps give the total the item shows.
    #[test]
    fn defence_breakdown_adds_up() {
        let mut rng = Rng::new(3);
        for id in ["body_armours_str", "boots_dex", "helmets_str_int"] {
            let Some(_) = data().kinds.iter().position(|k| k.id == id) else { continue };
            let it = rare(id, 6, &mut rng);
            for b in it.defence_breakdown() {
                let raw = (b.base + b.flat) * (1.0 + b.increased / 100.0) * (1.0 + f64::from(b.quality) / 100.0);
                assert!((raw - b.value).abs() <= 0.5 + 1e-6, "{id} {:?}: {raw} vs {}", b.defence, b.value);
            }
        }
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
            let p = it.count(PREFIX);
            let gone = it.apply(&Action::Annulment, &with(&[Omen::SinistralAnnulment]), &mut rng);
            match gone {
                Ok(o) => assert_eq!((o.item.mods.len(), o.item.count(PREFIX)), (it.mods.len() - 1, p - 1)),
                Err(_) => assert_eq!(p, 0),
            }
        }
        let alch = item("amulets", 82).apply(&Action::Alchemy, &none(), &mut rng).unwrap().item;
        assert_eq!((alch.rarity, alch.mods.len()), (Rarity::Rare, 4));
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
        let names = k.essence_names(Rarity::Magic, Crafted::Essence);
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
        let perfect = k.essence_names(Rarity::Rare, Crafted::Essence)[0].to_string();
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
        let pool = it.candidates(Draw::any(0));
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
        // A corrupted item loads, for the currency that works on corrupted items.
        let mut corrupted = parsed.clone();
        corrupted.corrupted = true;
        let it = CraftItem::from_parsed(&corrupted).unwrap();
        assert!(it.corrupted && !it.twice);
        assert!(it.check(&Action::Exalted(Grade::Normal), &none()).is_err());
        // Twice corrupted, with a Vaal Orb's enchantment, an upgraded one and one no pool has.
        let text = "Item Class: Rings
Rarity: Rare
Grim Loop
Ruby Ring
--------
Item Level: 80
--------
{ Corruption Enhancement }
+22(20-25) to maximum Mana
{ Corruption Enhancement }
+40(31-47)% to Chaos Resistance
{ Corruption Enhancement }
Something else
--------
{ Prefix Modifier \"Hale\" (Tier: 9) — Life }
+12(10-14) to maximum Life
--------
Twice Corrupted";
        let it = CraftItem::from_parsed(&parse_item(text).unwrap()).unwrap();
        assert!(it.corrupted && it.twice);
        assert_eq!(it.enchants.len(), 3);
        let k = it.kind();
        assert_eq!(it.enchants[0].def, Some(k.enchants[0]));
        assert_eq!(it.enchants[0].values, [22.]);
        assert_eq!(it.enchants[1].def, k.upgrade_of(k.enchants[1]));
        assert_eq!((it.enchants[2].def, it.enchants[2].lines()), (None, vec!["Something else".to_string()]));
        assert!(it.check(&Action::Architect, &none()).is_err());
        assert!(it.check(&Action::Sacrifice, &none()).is_ok(), "the Mana one can still be upgraded");
    }

    /// Bases whose implicits change how many prefixes and suffixes they allow.
    #[test]
    fn base_implicits_change_the_room() {
        let d = data();
        let (amulets, rings) = (kind("amulets"), kind("rings"));
        let on = |k: usize, base: &str| {
            assert!(d.kinds[k].bases.iter().any(|b| b == base), "{base}");
            CraftItem::new(k, base, 82)
        };
        assert_eq!(d.kinds[amulets].allowed("Absent Amulet"), [-1, -1]);
        assert_eq!(d.kinds[amulets].implicits_of("Crimson Amulet"), ["(2-4) Life Regeneration per second"]);
        assert_eq!(d.kinds[amulets].allowed("Crimson Amulet"), [0, 0]);
        let room = |it: &CraftItem| (it.max(PREFIX), it.max(SUFFIX));
        let mut rng = Rng::new(9);

        // Absent Amulet: 2 and 2 when rare, none when magic.
        let absent = on(amulets, "Absent Amulet");
        let magic = absent.apply(&Action::Transmutation(Grade::Normal), &none(), &mut rng).unwrap().item;
        assert_eq!((magic.rarity, magic.mods.len(), room(&magic)), (Rarity::Magic, 0, (0, 0)));
        assert!(magic.check(&Action::Augmentation(Grade::Normal), &none()).is_err());
        let regal = magic.apply(&Action::Regal(Grade::Normal), &none(), &mut rng).unwrap().item;
        assert_eq!((regal.rarity, regal.mods.len(), room(&regal)), (Rarity::Rare, 1, (2, 2)));
        for _ in 0..50 {
            let it = absent.apply(&Action::Alchemy, &none(), &mut rng).unwrap().item;
            assert_eq!((it.count(PREFIX), it.count(SUFFIX)), (2, 2));
            assert!(it.check(&Action::Exalted(Grade::Normal), &none()).is_err(), "no room left");
        }

        // Penumbra Ring: 5 prefixes and 1 suffix when rare.
        let mut it = on(rings, "Penumbra Ring").apply(&Action::Alchemy, &none(), &mut rng).unwrap().item;
        assert_eq!(room(&it), (5, 1));
        while it.check(&Action::Exalted(Grade::Normal), &none()).is_ok() {
            it = it.apply(&Action::Exalted(Grade::Normal), &none(), &mut rng).unwrap().item;
        }
        assert_eq!((it.count(PREFIX), it.count(SUFFIX)), (5, 1));

        // A rare amulet with 3 prefixes doesn't fit an Absent Amulet; one with 2 and 2 does.
        let mut full = on(amulets, "Crimson Amulet").apply(&Action::Alchemy, &none(), &mut rng).unwrap().item;
        while full.count(PREFIX) < 3 {
            full = full
                .apply(&Action::Exalted(Grade::Normal), &with(&[Omen::SinistralExaltation]), &mut rng)
                .unwrap()
                .item;
        }
        assert!(!full.fits_base("Absent Amulet") && full.fits_base("Gold Amulet"));
        let fit = absent.apply(&Action::Alchemy, &none(), &mut rng).unwrap().item;
        assert!(fit.fits_base("Crimson Amulet"));
    }

    #[test]
    fn architects_orb_corrupts_twice_or_destroys() {
        let mut rng = Rng::new(5);
        let fresh = rare("rings", 4, &mut rng);
        assert!(fresh.check(&Action::Architect, &none()).is_err(), "needs a corrupted item");
        let mut once = fresh.clone();
        once.corrupted = true;
        let (mut destroyed, mut twice) = (0, 0);
        for _ in 0..2000 {
            let out = once.apply(&Action::Architect, &none(), &mut rng).unwrap();
            assert_eq!(out.used, ["Architect's Orb"]);
            let it = out.item;
            if it.destroyed {
                destroyed += 1;
                assert!(it.check(&Action::Sacrifice, &none()).is_err());
                continue;
            }
            twice += 1;
            assert!(it.twice && it.enchants.len() == 1 && it.mods == once.mods);
            assert!(it.check(&Action::Architect, &none()).is_err(), "only once");
        }
        assert!((f64::from(destroyed) / 2000. - 0.5).abs() < 0.04, "{destroyed} of 2000");
        assert!(twice > 0);
        // A second enchantment of another kind than the first.
        let mut enchanted = once.clone();
        let first = enchanted.kind().enchants[0];
        enchanted.enchants.push(enchantment(first, &mut rng));
        for _ in 0..200 {
            let it = enchanted.apply(&Action::Architect, &none(), &mut rng).unwrap().item;
            if it.twice {
                assert_eq!(it.enchants.len(), 2);
                assert_ne!(data().mods[it.enchants[1].def.unwrap()].fam, data().mods[first].fam);
            }
        }
    }

    #[test]
    fn orb_of_sacrifice_upgrades_an_enchantment() {
        let mut rng = Rng::new(8);
        let mut it = rare("rings", 5, &mut rng);
        assert_eq!(it.kind().sacrifice_name(), "Kamasa's Orb of Sacrifice");
        assert_eq!(data().kinds[kind("bows")].sacrifice_name(), "Yaomac's Orb of Sacrifice");
        assert_eq!(data().kinds[kind("quivers")].sacrifice_name(), "Yaomac's Orb of Sacrifice");
        assert_eq!(data().kinds[kind("foci")].sacrifice_name(), "Kopec's Orb of Sacrifice");
        assert_eq!(data().kinds[kind("ruby")].sacrifice_name(), "Yugul's Orb of Sacrifice");
        it.corrupted = true;
        assert!(it.check(&Action::Sacrifice, &none()).is_err(), "no enchantment to upgrade");
        let base = it.kind().enchants[0];
        let up = it.kind().upgrade_of(base).unwrap();
        assert_eq!(data().mods[base].fam, data().mods[up].fam);
        it.enchants.push(enchantment(base, &mut rng));
        let out = it.apply(&Action::Sacrifice, &none(), &mut rng).unwrap();
        assert_eq!(out.used, ["Kamasa's Orb of Sacrifice"]);
        let done = out.item;
        assert_eq!(done.enchants[0].def, Some(up));
        assert_eq!(done.mods.len(), 4, "a modifier removed");
        assert!(done.check(&Action::Sacrifice, &none()).is_err(), "upgraded once");
        // Twice corrupted: still takes one, for its other enchantment.
        let mut twice = done.clone();
        twice.twice = true;
        twice.enchants.push(enchantment(it.kind().enchants[1], &mut rng));
        assert!(twice.check(&Action::Sacrifice, &none()).is_ok());
        assert!(twice.check(&Action::Architect, &none()).is_err());
        // Rare items only.
        let mut magic = item("rings", 82);
        magic.rarity = Rarity::Magic;
        magic.corrupted = true;
        magic.enchants.push(enchantment(base, &mut rng));
        assert!(magic.check(&Action::Sacrifice, &none()).is_err());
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
    fn vaal_orb_corrupts() {
        let mut rng = Rng::new(21);
        let mut seen = HashMap::<&str, u32>::new();
        let n = 4000;
        for _ in 0..n {
            let it = rare("body_armours_str", 6, &mut rng);
            let out = it.apply(&Action::Vaal, &none(), &mut rng).unwrap();
            assert_eq!(out.used, ["Vaal Orb"]);
            let v = out.item;
            assert!(v.corrupted);
            let what = match v.vaal.unwrap() {
                Vaal::Nothing => "nothing",
                Vaal::Rerolled(k) => {
                    assert!((1..=3).contains(&k));
                    assert_eq!(v.mods.len(), 6);
                    "rerolled"
                }
                Vaal::Enchanted => {
                    assert!(v.enchants.len() == 1 && it.kind().enchants.contains(&v.enchants[0].def.unwrap()));
                    "enchanted"
                }
                Vaal::Socket => "socket",
                other => panic!("{other:?} on body armour"),
            };
            *seen.entry(what).or_default() += 1;
        }
        for (what, &c) in &seen {
            let p = f64::from(c) / f64::from(n);
            assert!((p - 0.25).abs() < 0.03, "{what}: {p}");
        }
        let corrupted = item("rings", 82).apply(&Action::Vaal, &none(), &mut rng).unwrap().item;
        assert!(corrupted.check(&Action::Transmutation(Grade::Normal), &none()).is_err());
        assert!(corrupted.check(&Action::Vaal, &none()).is_err());
        assert!(corrupted.odds(&Action::Transmutation(Grade::Normal), &none(), &HashSet::new()).is_none());
        // Jewels gain or lose a modifier past the limits.
        let jewel = rare("ruby", 4, &mut rng);
        let changed = (0..200)
            .filter_map(|_| match jewel.apply(&Action::Vaal, &none(), &mut rng).unwrap().item {
                v if v.vaal == Some(Vaal::Added) => Some(v.mods.len() == 5),
                v if v.vaal == Some(Vaal::Removed) => Some(v.mods.len() == 3),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert!(!changed.is_empty() && changed.iter().all(|&ok| ok));
    }

    #[test]
    fn hinekoras_lock_foresees() {
        let mut rng = Rng::new(22);
        let it = rare("gloves_dex", 4, &mut rng);
        let locked = it.apply(&Action::Lock, &none(), &mut rng).unwrap().item;
        assert!(locked.locked.is_some() && locked.mods == it.mods);
        assert!(locked.check(&Action::Lock, &none()).is_err(), "it already foresees");
        let chaos = Action::Chaos(Grade::Normal);
        let a = locked.apply(&chaos, &none(), &mut Rng::new(1)).unwrap().item;
        let b = locked.apply(&chaos, &none(), &mut Rng::new(2)).unwrap().item;
        assert_eq!(a, b, "the same result however it is looked at");
        assert!(a.locked.is_none(), "using it ends the foresight");
        let whittled = locked.apply(&chaos, &with(&[Omen::Whittling]), &mut Rng::new(3)).unwrap().item;
        let again = locked.apply(&chaos, &with(&[Omen::Whittling]), &mut Rng::new(4)).unwrap().item;
        assert_eq!(whittled, again);
    }

    #[test]
    fn catalysts_enhance_and_steer() {
        let mut rng = Rng::new(23);
        assert!(item("boots_dex", 82).check(&Action::Catalyst(Catalyst::Flesh), &none()).is_err());
        let it = rare("rings", 3, &mut rng);
        let q = it.apply(&Action::Catalyst(Catalyst::Flesh), &none(), &mut rng).unwrap();
        assert!(q.used.is_empty(), "catalysts aren't counted");
        let q = q.item;
        assert_eq!(q.quality, Some((Catalyst::Flesh, MAX_QUALITY)));
        assert!(q.check(&Action::Catalyst(Catalyst::Flesh), &none()).is_err());
        assert!(q.check(&Action::Catalyst(Catalyst::Xoph), &none()).is_ok(), "another type replaces it");
        // A life modifier reads 20% higher.
        let life =
            it.kind().mods.iter().map(|&(id, _)| id).find(|&id| Catalyst::Flesh.enhances(&data().mods[id])).unwrap();
        let mut with_life = q.clone();
        with_life.mods.push(CraftMod::new(life, vec![50.0; ranges(&data().mods[life].text).len()]));
        let m = with_life.mods.last().unwrap();
        assert!(with_life.enhanced(m));
        assert!(with_life.lines_of(m)[0].contains("60"), "{:?}", with_life.lines_of(m));
        // Catalysing Exaltation: modifiers of the quality's type five times as likely at 20%.
        let ex = Action::Exalted(Grade::Normal);
        let cat = with(&[Omen::CatalysingExaltation]);
        let plain = q.odds(&ex, &none(), &HashSet::new()).unwrap();
        let steered = q.odds(&ex, &cat, &HashSet::new()).unwrap();
        let other = plain.per_mod.keys().copied().find(|&id| !Catalyst::Flesh.enhances(&data().mods[id])).unwrap();
        let ratio = |id: usize| steered.per_mod[&id] / plain.per_mod[&id];
        let boosted = plain.per_mod.keys().copied().find(|&id| Catalyst::Flesh.enhances(&data().mods[id])).unwrap();
        assert!((ratio(boosted) / ratio(other) - 5.0).abs() < 1e-6);
        let out = q.apply(&ex, &cat, &mut rng).unwrap();
        assert!(out.used.contains(&"Omen of Catalysing Exaltation".to_string()));
        assert_eq!(out.item.quality, None, "the quality is used up");
        // Without quality the omen stays on.
        assert_eq!(it.apply(&ex, &cat, &mut rng).unwrap().used, ["Exalted Orb"]);
    }

    #[test]
    fn fluxes_turn_resistances() {
        let mut rng = Rng::new(24);
        let k = &data().kinds[kind("rings")];
        let row = k.flux.iter().find(|r| data().mods[r[0] as usize].text[0].contains("(16-20)")).unwrap();
        let mut it = item("rings", 82);
        it.rarity = Rarity::Magic;
        it.mods.push(CraftMod::new(row[0] as usize, vec![20.0]));
        assert!(it.check(&Action::Flux(Element::Fire), &none()).is_err(), "nothing to change");
        let cold = it.apply(&Action::Flux(Element::Cold), &none(), &mut rng).unwrap();
        assert_eq!(cold.used, ["Chilling Flux"]);
        assert_eq!((cold.item.mods[0].def, cold.item.mods[0].values.as_slice()), (Some(row[1] as usize), &[20.0][..]));
        let chaos = it.apply(&Action::Flux(Element::Chaos), &none(), &mut rng).unwrap().item;
        assert_eq!((chaos.mods[0].def, chaos.mods[0].values.as_slice()), (Some(row[3] as usize), &[15.0][..]));
        // Chaos resistance stays, and so does a fractured modifier.
        assert!(chaos.check(&Action::Flux(Element::Fire), &none()).is_err());
        let mut fractured = it.clone();
        fractured.mods[0].fractured = true;
        assert!(fractured.check(&Action::Flux(Element::Cold), &none()).is_err());
        assert!(item("rings", 82).check(&Action::Flux(Element::Cold), &none()).is_err(), "a normal item");
    }

    #[test]
    fn fluxes_turn_one_modifier_since_1_0() {
        let k = &data().kinds[kind("rings")];
        let row = k.flux.iter().find(|r| data().mods[r[0] as usize].text[0].contains("(16-20)")).unwrap();
        let mut it = item("rings", 82);
        it.rarity = Rarity::Rare;
        it.mods.push(CraftMod::new(row[0] as usize, vec![18.0]));
        it.mods.push(CraftMod::new(row[1] as usize, vec![18.0]));
        let (fire, cold, lightning) = (Some(row[0] as usize), Some(row[1] as usize), Some(row[2] as usize));
        let mut turned = [false; 2];
        for seed in 0..20 {
            let out = it.apply(&Action::Flux(Element::Lightning), &none(), &mut Rng::new(seed)).unwrap().item;
            let defs: Vec<Option<usize>> = out.mods.iter().map(|m| m.def).collect();
            assert_eq!(defs.iter().filter(|d| **d == lightning).count(), 1, "one modifier: {defs:?}");
            turned[usize::from(defs.contains(&fire))] = true;
            // Never a second modifier of its element.
            assert!(out.check(&Action::Flux(Element::Lightning), &none()).is_err());
        }
        assert_eq!(turned, [true, true], "either one, at random");
        // Nor when the item already has one.
        assert!(it.check(&Action::Flux(Element::Fire), &none()).is_err());
        assert!(it.check(&Action::Flux(Element::Cold), &none()).is_err());
        assert_eq!(it.mods[1].def, cold);
    }

    #[test]
    fn fracturing_skips_desecrated_modifiers_since_1_0() {
        let mut rng = Rng::new(31);
        let mut four = rare("gloves_str", 4, &mut rng);
        assert!(four.check(&Action::Fracturing, &none()).is_ok());
        four.mods[0].desecrated = true;
        assert!(four.check(&Action::Fracturing, &none()).is_err(), "3 that can be fractured");
        let mut five = rare("gloves_str", 5, &mut rng);
        five.mods[0].desecrated = true;
        for seed in 0..20 {
            let out = five.apply(&Action::Fracturing, &none(), &mut Rng::new(seed)).unwrap().item;
            assert!(!out.mods[0].fractured && out.mods.iter().filter(|m| m.fractured).count() == 1);
        }
    }

    #[test]
    fn a_marked_modifier_counts_for_the_fracturing_orb_and_once_fractured_cant_be_reforged() {
        let mut rng = Rng::new(32);
        let four = rare("bows", 4, &mut rng);
        let marked = four.apply(&Action::Mark(Mark::Forge(Grade::Normal), Some(0)), &none(), &mut rng).unwrap().item;
        assert!(marked.check(&Action::Fracturing, &none()).is_ok(), "3 modifiers and a Forgemark: 4 in game");
        let (mut mark_fractured, mut other_fractured) = (0, 0);
        for seed in 0..40 {
            let fr = marked.apply(&Action::Fracturing, &none(), &mut Rng::new(seed)).unwrap().item;
            assert_eq!(fr.mods.iter().filter(|m| m.fractured).count(), 1);
            assert!(fr.mods[0].mark.is_some(), "still a mark");
            if fr.mods[0].fractured {
                // The mark fractured: the bench can't reforge it (seen in game).
                mark_fractured += 1;
                assert_eq!(fr.check(&Action::Reforge, &none()), Err("A fractured mark can't be reforged."));
                assert!(fr.odds(&Action::Reforge, &none(), &HashSet::new()).is_none());
                continue;
            }
            other_fractured += 1;
            let r = fr.apply(&Action::Reforge, &none(), &mut Rng::new(seed)).unwrap().item;
            assert_eq!(r.mods.iter().filter(|m| m.fractured).count(), 2, "the bench adds the second one");
            assert!(r.mods[0].fractured && r.mods[0].mark.is_none());
        }
        assert!(mark_fractured > 0 && other_fractured > 0, "{mark_fractured} {other_fractured}");
        // Revealed first, the Forgemark is a fractured modifier: the orb no longer works.
        let revealed = marked.apply(&Action::Reforge, &none(), &mut rng).unwrap().item;
        assert_eq!(revealed.mods.iter().filter(|m| m.fractured).count(), 1);
        assert_eq!(
            revealed.apply(&Action::Fracturing, &none(), &mut rng).unwrap_err(),
            "The item already has a fractured modifier."
        );
        // Every modifier a Forgemark: the orb fractures one, the bench reforges the other three.
        let mut all = marked.clone();
        for at in 1..all.mods.len() {
            all = all.apply(&Action::Mark(Mark::Forge(Grade::Normal), Some(at)), &none(), &mut rng).unwrap().item;
        }
        let fr = all.apply(&Action::Fracturing, &none(), &mut rng).unwrap().item;
        let r = fr.apply(&Action::Reforge, &none(), &mut rng).unwrap().item;
        assert_eq!(r.mods.iter().filter(|m| m.mark.is_some()).count(), 1, "the fractured mark stays");
        assert!(r.mods.iter().all(|m| m.fractured));
        assert_eq!(r.check(&Action::Reforge, &none()), Err("A fractured mark can't be reforged."));
    }

    #[test]
    fn the_breach_essence_comes_fractured() {
        let mut rng = Rng::new(32);
        let it = rare("rings", 4, &mut rng);
        let out = it.apply(&Action::Essence("Essence of the Breach".into()), &none(), &mut rng).unwrap().item;
        let m = out.mods.iter().find(|m| m.fractured).expect("a fractured modifier");
        assert_eq!(m.def().map(|d| d.text[0].as_str()), Some("+20% to Maximum Quality"));
        assert!(out.check(&Action::Fracturing, &none()).is_err(), "already fractured");
        // Other essences don't.
        let body = item("body_armours_str", 82).apply(&Action::Transmutation(Grade::Normal), &none(), &mut rng);
        let body = body.unwrap().item.apply(&Action::Essence("Essence of the Body".into()), &none(), &mut rng);
        assert!(body.unwrap().item.mods.iter().all(|m| !m.fractured));
        // The Ancient Contempt emotions' "+1 ... Modifier allowed" on time-lost jewels does.
        let jewel = rare("time-lost_emerald", 4, &mut rng);
        let contempt = Action::Essence("Ancient Potent Liquid Contempt".into());
        let out = jewel.apply(&contempt, &none(), &mut rng).unwrap().item;
        let m = out.mods.iter().find(|m| m.fractured).expect("a fractured modifier");
        assert!(m.def().is_some_and(|d| d.text[0].ends_with("Modifier allowed")), "{:?}", m.def().map(|d| &d.text));
    }

    #[test]
    fn the_breach_essence_raises_the_most_quality() {
        let mut rng = Rng::new(33);
        let it = rare("amulets", 4, &mut rng);
        let sibilant = Action::Catalyst(Catalyst::Sibilant);
        let at20 = it.apply(&sibilant, &none(), &mut rng).unwrap().item;
        assert_eq!((at20.catalyst_limit(), at20.quality), (MAX_QUALITY, Some((Catalyst::Sibilant, 20))));
        let breach = at20.apply(&Action::Essence("Essence of the Breach".into()), &none(), &mut rng).unwrap().item;
        assert_eq!(breach.catalyst_limit(), 40);
        assert_eq!(breach.quality, Some((Catalyst::Sibilant, 20)), "the essence adds no quality itself");
        let at40 = breach.apply(&sibilant, &none(), &mut rng).unwrap().item;
        assert_eq!(at40.quality, Some((Catalyst::Sibilant, 40)));
        assert!(at40.check(&sibilant, &none()).is_err(), "full");
        assert_eq!(
            at40.apply(&Action::Catalyst(Catalyst::Flesh), &none(), &mut rng).unwrap().item.quality,
            Some((Catalyst::Flesh, 40)),
            "another type fills to 40% too"
        );
        // Caster modifiers read 40% higher: a fixed +3 too, and the ranges.
        let pool = |text: &str| {
            it.kind().mods.iter().map(|&(id, _)| id).find(|&id| data().mods[id].text == [text]).expect(text)
        };
        let mut caster = at40.clone();
        caster.mods.retain(|m| m.fractured);
        caster.mods.push(CraftMod::new(pool("+3 to Level of all Spell Skills"), Vec::new()));
        caster.mods.push(CraftMod::new(pool("(9-12)% increased Cast Speed"), vec![12.0]));
        let [_, spells, speed] = &caster.mods[..] else { panic!("{:?}", caster.mods) };
        assert_eq!(caster.lines_of(spells), ["+4 to Level of all Spell Skills"]);
        assert_eq!(caster.boosted_text(spells).unwrap(), ["+4 to Level of all Spell Skills"]);
        assert_eq!(caster.lines_of(speed), ["16% increased Cast Speed"]);
        assert_eq!(caster.boosted_text(speed).unwrap(), ["(12-16)% increased Cast Speed"]);
        let mut at20 = caster.clone();
        at20.quality = Some((Catalyst::Sibilant, 20));
        assert_eq!(at20.lines_of(spells), ["+3 to Level of all Spell Skills"], "3.6 rounds down");
        // The Breach modifier taken off by hand: the quality is back within 20%.
        assert_eq!(caster.without_mod(0).unwrap().quality, Some((Catalyst::Sibilant, 20)));
    }

    #[test]
    fn sanctify_and_putrefaction_end_the_craft() {
        let mut rng = Rng::new(25);
        let it = rare("amulets", 5, &mut rng);
        let out = it.apply(&Action::Divine, &with(&[Omen::Sanctification]), &mut rng).unwrap();
        assert_eq!(out.used, ["Divine Orb", "Omen of Sanctification"]);
        let s = out.item;
        assert!(s.sanctified);
        for (old, new) in it.mods.iter().zip(&s.mods) {
            for (a, b) in old.values.iter().zip(&new.values) {
                let lo = (a * 0.78).min(a * 1.22) - 1.0;
                let hi = (a * 0.78).max(a * 1.22) + 1.0;
                assert!((lo..=hi).contains(b), "{a} became {b}");
            }
        }
        assert!(s.check(&Action::Chaos(Grade::Normal), &none()).is_err());
        // A magic item ignores the omen.
        let magic = item("amulets", 82).apply(&Action::Transmutation(Grade::Normal), &none(), &mut rng).unwrap().item;
        assert_eq!(
            magic.apply(&Action::Divine, &with(&[Omen::Sanctification]), &mut rng).unwrap().used,
            ["Divine Orb"]
        );

        let mut it = rare("rings", 5, &mut rng);
        it.mods[0].fractured = true;
        let putrid = with(&[Omen::Putrefaction]);
        assert!(it.odds(&Action::Desecrate(Bone::Preserved), &putrid, &HashSet::new()).is_none());
        let out = it.apply(&Action::Desecrate(Bone::Preserved), &putrid, &mut rng).unwrap();
        assert_eq!(out.used, ["Preserved Collarbone", "Omen of Putrefaction"]);
        let p = out.item;
        assert!(p.corrupted);
        assert_eq!(p.mods[0], it.mods[0], "the fractured modifier stays");
        assert_eq!((p.mods.len(), p.count(PREFIX), p.count(SUFFIX)), (6, 3, 3));
        assert!(p.mods[1..].iter().all(|m| m.desecrated && m.unrevealed.is_some()));
        assert!(p.check(&Action::Chaos(Grade::Normal), &none()).is_err());
        // Each still reveals, one family at a time.
        let mut x = p;
        for at in 1..x.mods.len() {
            let pick = (0..3).find(|&pick| x.check(&Action::Reveal { at, pick }, &none()).is_ok());
            if let Some(pick) = pick {
                x = x.apply(&Action::Reveal { at, pick }, &none(), &mut rng).unwrap().item;
            }
        }
        let fams: Vec<&str> =
            x.mods.iter().filter_map(|m| m.def()).flat_map(|d| d.fam.iter().map(String::as_str)).collect();
        assert_eq!(fams.len(), fams.iter().collect::<HashSet<_>>().len());
    }

    #[test]
    fn crafted_limit_and_runes() {
        let mut rng = Rng::new(26);
        let k = &data().kinds[kind("body_armours_str")];
        let magic =
            item("body_armours_str", 82).apply(&Action::Transmutation(Grade::Normal), &none(), &mut rng).unwrap().item;
        let body = Action::Essence("Essence of the Body".into());
        let Ok(o) = magic.apply(&body, &none(), &mut rng) else { return };
        let perfect = Action::Essence(k.essence_names(Rarity::Rare, Crafted::Essence)[0].to_string());
        assert_eq!(o.item.check(&perfect, &none()), Err("The item can't have another crafted modifier."));
        // A rune needs an empty socket.
        let rune = MetaRune::AstridsCreativity.action();
        assert_eq!(
            o.item.check(&rune, &none()),
            Err("The item has no empty augment socket: add one with an Artificer's Orb.")
        );
        let socketed = o.item.with_socket_count(1).unwrap();
        let astrid = socketed.apply(&rune, &none(), &mut rng).unwrap();
        assert_eq!(astrid.used, ["Astrid's Creativity"]);
        assert!(astrid.item.check(&MetaRune::AstridsCreativity.action(), &none()).is_err(), "one per item");
        assert_ne!(astrid.item.check(&perfect, &none()), Err("The item can't have another crafted modifier."));
        let alloys = k.essence_names(Rarity::Rare, Crafted::Alloy);
        assert!(!alloys.is_empty() && alloys.iter().all(|n| n.ends_with(" Alloy")));
        assert!(k.essence_names(Rarity::Rare, Crafted::Essence).iter().all(|n| !n.ends_with(" Alloy")));
        // Serle's Triumph: a fourth suffix.
        let mut it = rare("body_armours_str", 6, &mut rng).with_socket_count(2).unwrap();
        assert!(it.check(&Action::Exalted(Grade::Normal), &none()).is_err());
        it = it.apply(&MetaRune::SerlesTriumph.action(), &none(), &mut rng).unwrap().item;
        let more = it.apply(&Action::Exalted(Grade::Normal), &none(), &mut rng).unwrap().item;
        assert_eq!((more.count(PREFIX), more.count(SUFFIX)), (3, 4));
        assert!(item("rings", 82).check(&MetaRune::SerlesTriumph.action(), &none()).is_err());
    }

    #[test]
    fn artificers_orb_and_any_augment() {
        let mut rng = Rng::new(3);
        let body = item("body_armours_str", 82);
        let mut it = body.clone();
        for _ in 0..body.socket_limit() {
            it = it.apply(&Action::Artificer, &none(), &mut rng).unwrap().item;
        }
        assert_eq!(it.sockets, vec![None; body.socket_limit()]);
        assert_eq!(it.check(&Action::Artificer, &none()), Err("The item has all the augment sockets it can have."));
        assert_eq!(item("rings", 82).check(&Action::Artificer, &none()), Err("This item has no augment sockets."));
        // Any augment, by name, goes in the first empty socket.
        let iron = Action::Rune("Iron Rune".into());
        let out = it.apply(&iron, &none(), &mut rng).unwrap();
        assert_eq!(out.used, ["Iron Rune"]);
        assert_eq!(out.item.sockets[0], augment::all().iter().position(|a| a.name == "Iron Rune"));
        assert_eq!(out.item.sockets[1], None);
        // One that does nothing on body armours.
        let bow_only = augment::all()
            .iter()
            .find(|a| augment::lines_on(a, "Body Armours").is_empty() && !augment::lines_on(a, "Bows").is_empty())
            .expect("an augment for weapons only");
        let bow_only = Action::Rune(bow_only.name.clone());
        assert_eq!(it.check(&bow_only, &none()), Err("This rune does nothing on this item."));
        // A corrupted item still takes augments in its empty sockets, but no more sockets.
        let mut corrupted = body.with_socket_count(1).unwrap();
        corrupted.corrupted = true;
        assert_eq!(corrupted.check(&iron, &none()), Ok(()));
        assert!(corrupted.check(&Action::Artificer, &none()).is_err());
    }

    /// The highest tier of a kind's pool modifier with exactly these lines ("#" for each roll range).
    fn top_tier(kind_id: &str, lines: &str) -> usize {
        let k = &data().kinds[kind(kind_id)];
        k.groups
            .iter()
            .find(|g| g.label == lines && !g.desecrated && !g.blood)
            .map(|g| g.tiers[0].0)
            .unwrap_or_else(|| panic!("no {lines:?} on {kind_id}"))
    }

    fn augment_named(name: &str) -> usize {
        augment::all().iter().position(|a| a.name == name).unwrap()
    }

    #[test]
    fn base_defences_with_mods_quality_and_runes() {
        let body = item("body_armours_str", 82);
        assert_eq!(body.base, "Rusted Cuirass");
        assert_eq!(base_stats("Rusted Cuirass").armour, 45.0);
        assert_eq!((body.socket_limit(), body.quality_limit()), (4, 20));
        let d = body.defences();
        assert_eq!(d, vec![DefenceValue { defence: Defence::Armour, base: 45.0, value: 45.0 }]);
        let mut rng = Rng::new(40);
        let flat = top_tier("body_armours_str", "+# to Armour");
        let more = top_tier("body_armours_str", "#% increased Armour");
        let it = body.with_mod(flat, false, false, &mut rng).unwrap().with_values(0, &[300.0]).unwrap();
        let it = it.with_mod(more, false, false, &mut rng).unwrap().with_values(1, &[101.0]).unwrap();
        let it = it.with_quality(20).unwrap().with_socket_count(1).unwrap();
        let it = it.with_augment(0, Some(augment_named("Iron Rune"))).unwrap();
        assert_eq!(it.augment_lines(), ["16% increased Armour, Evasion and Energy Shield"]);
        // (45 + 300) × (1 + (101 + 16) / 100) × 1.2 = 898.38 (the top tier is 101-110%).
        assert_eq!(it.defences()[0].value, 898.0);
        // Without the quality: 748.65; without the flat armour: 45 × 2.17 × 1.2 = 117.18.
        assert_eq!(it.defence_gain(DefenceSource::Quality), vec![(Defence::Armour, 149.0)]);
        assert_eq!(it.defence_gain(DefenceSource::Mod(0)), vec![(Defence::Armour, 781.0)]);
        assert_eq!(it.defence_gain(DefenceSource::Socket(0)).len(), 1);
        // Lines that don't change the item's own defences, and the rings that have none.
        assert!(local_defence("20% increased Global Evasion Rating").is_empty());
        assert_eq!(
            local_defence("30% increased Evasion and Energy Shield"),
            vec![(Defence::Evasion, 0.0, 30.0), (Defence::EnergyShield, 0.0, 30.0)]
        );
        assert!(item("rings", 82).defences().is_empty());
        assert_eq!(item("rings", 82).socket_limit(), 0);
    }

    #[test]
    fn weapon_damage_with_mods_and_quality() {
        let bow = item("bows", 82);
        assert_eq!(bow.base, "Crude Bow");
        let base = bow.weapon_base().unwrap();
        // Crude Bow: 6-9 physical, 1.2 attacks per second, 5% crit.
        assert_eq!((base.phys, base.aps, base.crit), ([6.0, 9.0], 1.2, 5.0));
        assert_eq!(bow.weapon().unwrap().pdps(), 9.0);
        let mut rng = Rng::new(42);
        let adds = top_tier("bows", "Adds # to # Physical Damage");
        let inc = top_tier("bows", "#% increased Physical Damage");
        let speed = top_tier("bows", "#% increased Attack Speed");
        let it = bow.with_mod(adds, false, false, &mut rng).unwrap();
        let it = it.with_mod(inc, false, false, &mut rng).unwrap();
        let it = it.with_mod(speed, false, false, &mut rng).unwrap().with_quality(20).unwrap();
        let value = |id: usize| it.mods.iter().find(|m| m.def == Some(id)).unwrap().values.clone();
        let (a, i, s) = (value(adds), value(inc)[0], value(speed)[0]);
        let w = it.weapon().unwrap();
        // (base + added) × (1 + (increased + quality) / 100), rounded; speed: base × (1 + increased / 100).
        let more = 1.0 + (i + 20.0) / 100.0;
        assert_eq!(w.phys, [((6.0 + a[0]) * more + 0.5).floor(), ((9.0 + a[1]) * more + 0.5).floor()]);
        assert_eq!(w.aps, ((1.2 * (1.0 + s / 100.0)) * 100.0).round() / 100.0);
        assert!((w.pdps() - (w.phys[0] + w.phys[1]) / 2.0 * w.aps).abs() < 1e-9);
        assert!(it.dps_gain(DefenceSource::Quality) > 0.0);
        assert!(item("rings", 82).weapon().is_none());
        assert!(item("body_armours_str", 82).weapon().is_none());
    }

    #[test]
    fn editing_by_hand() {
        let mut rng = Rng::new(41);
        let body = item("body_armours_str", 82);
        let life = top_tier("body_armours_str", "+# to maximum Life");
        let flat = top_tier("body_armours_str", "+# to Armour");
        let more = top_tier("body_armours_str", "#% increased Armour");
        // A first modifier makes it magic, a second prefix rare.
        let magic = body.with_mod(life, false, false, &mut rng).unwrap();
        assert_eq!((magic.rarity, magic.count(PREFIX)), (Rarity::Magic, 1));
        let rare = magic.with_mod(flat, true, false, &mut rng).unwrap();
        assert_eq!(rare.rarity, Rarity::Rare);
        assert!(rare.mods[1].fractured);
        // One modifier of a family: a second "+# to maximum Life" can't join.
        let lower =
            data().kinds[kind("body_armours_str")].groups.iter().find(|g| g.tiers[0].0 == life).unwrap().tiers[1].0;
        assert_eq!(
            rare.with_mod(lower, false, false, &mut rng).err(),
            Some("The item already has a modifier of this kind.")
        );
        // Room: a fourth prefix can't.
        let full = rare.with_mod(more, false, false, &mut rng).unwrap();
        let fams = full.families();
        let fourth = full
            .hand_pool()
            .into_iter()
            .find(|&id| {
                let d = &data().mods[id];
                d.affix == PREFIX
                    && !d.essence
                    && d.blood.is_empty()
                    && !full.kind().desecrated.contains(&id)
                    && !d.fam.iter().any(|f| fams.contains(f.as_str()))
            })
            .unwrap();
        assert_eq!(full.with_mod(fourth, false, false, &mut rng).err(), Some("The item has no room for a prefix."));
        // Another tier keeps the values' place within the range; values stay within it.
        let lower_tier = full.with_tier(0, lower).unwrap();
        assert_eq!(lower_tier.mods[0].def, Some(lower));
        let (lo, hi, _) = ranges(&data().mods[lower].text)[0];
        assert!((lo..=hi).contains(&lower_tier.mods[0].values[0]));
        let clamped = full.with_values(0, &[100000.0]).unwrap();
        assert_eq!(clamped.mods[0].values[0], ranges(&data().mods[life].text)[0].1);
        // Desecrated on items abyssal bones work on; an Abyssal Lord's own always.
        let marked = full.with_marks(0, false, true).unwrap();
        assert!(marked.mods[0].desecrated && !marked.mods[0].fractured);
        let ring = item("rings", 82);
        let k = ring.kind();
        {
            let lord = *k.desecrated.first().expect("the Abyssal Lords' own ring modifiers");
            let it = ring.with_mod(lord, false, false, &mut rng).unwrap();
            assert!(it.mods[0].desecrated);
        }
        // Rarity by hand: a normal item has no modifiers, a magic one a prefix and a suffix at most.
        assert!(full.with_rarity(Rarity::Normal).is_err());
        assert!(full.with_rarity(Rarity::Magic).is_err());
        assert_eq!(magic.with_rarity(Rarity::Rare).unwrap().rarity, Rarity::Rare);
        assert_eq!(full.without_mod(2).unwrap().mods.len(), 2);
        // Crafted modifiers: one, two with Astrid's Creativity in a socket. Those with the same text are listed once.
        let crafted: Vec<usize> = body.crafted_pool().into_iter().map(|(id, _)| id).collect();
        let texts: HashSet<(u8, &Vec<String>)> =
            crafted.iter().map(|&id| (data().mods[id].affix, &data().mods[id].text)).collect();
        assert_eq!(texts.len(), crafted.len());
        let fits = |it: &CraftItem, id: usize| {
            let fams = it.families();
            !data().mods[id].fam.iter().any(|f| fams.contains(f.as_str()))
        };
        let mut it = body.with_mod(more, false, false, &mut rng).unwrap().with_rarity(Rarity::Rare).unwrap();
        let first = crafted.iter().copied().find(|&id| fits(&it, id)).unwrap();
        it = it.with_mod(first, false, false, &mut rng).unwrap();
        let second =
            crafted.iter().copied().find(|&id| fits(&it, id) && data().mods[id].affix != data().mods[first].affix);
        {
            let second = second.expect("a crafted modifier of the other side");
            assert_eq!(
                it.with_mod(second, false, false, &mut rng).err(),
                Some("The item can't have another crafted modifier.")
            );
            let astrid = augment_named("Astrid's Creativity");
            let socketed = it.with_socket_count(1).unwrap().with_augment(0, Some(astrid)).unwrap();
            let two = socketed.with_mod(second, false, false, &mut rng).unwrap();
            assert_eq!((two.crafted_count(), two.crafted_max()), (2, 2));
            // The rune can't come out while the item has two.
            assert!(two.with_augment(0, None).is_err());
            assert!(two.with_socket_count(2).unwrap().with_augment(1, Some(astrid)).is_err(), "one per item");
        }
        // A step to undo.
        let mut s = Session::new(body.clone());
        s.edit(magic.clone());
        assert_eq!((s.steps(), s.spent.len()), (1, 0));
        assert_eq!(s.free.get(&FreeStep::Hand), Some(&1), "a change by hand is listed as a free step");
        s.undo();
        assert_eq!(s.item, body);
        assert!(s.free.is_empty());
        s.redo();
        assert_eq!(s.free.get(&FreeStep::Hand), Some(&1));
    }

    #[test]
    fn every_step_is_listed_spent_or_free() {
        let mut rng = Rng::new(3);
        let ring = data().kinds.iter().position(|k| k.id == "rings").unwrap();
        let mut s = Session::new(CraftItem::new(ring, "Sapphire Ring", 82));
        let none = BTreeSet::new();
        s.apply(&Action::Alchemy, &none, &mut rng).unwrap();
        s.apply(&Action::Catalyst(Catalyst::Flesh), &none, &mut rng).unwrap();
        s.apply(&Action::Lock, &none, &mut rng).unwrap();
        let counted: u32 = s.spent.values().sum::<u32>() + s.free.values().sum::<u32>();
        assert_eq!((s.steps(), counted), (3, 3));
        assert!(s.free.keys().any(|f| matches!(f, FreeStep::Catalyst(_))));
    }

    #[test]
    fn copied_quality_sockets_and_runes() {
        let text = "Item Class: Body Armours\nRarity: Rare\nGale Shell\nRusted Cuirass\n--------\nQuality: +20% (augmented)\nArmour: 104 (augmented)\n--------\nSockets: S S \n--------\nItem Level: 82\n--------\n16% increased Armour, Evasion and Energy Shield (rune)\n--------\n{ Prefix Modifier \"Hale\" (Tier: 11) — Life }\n+17(10-19) to maximum Life\n";
        let parsed = parse_item(text).unwrap();
        let it = CraftItem::from_parsed(&parsed).unwrap();
        assert_eq!(it.item_quality, 20);
        assert_eq!(it.sockets.len(), 2);
        assert_eq!(it.sockets.iter().flatten().count(), 1);
        assert_eq!(it.augment_lines(), ["16% increased Armour, Evasion and Energy Shield"]);
    }

    #[test]
    fn repeat_until_a_target() {
        let mut rng = Rng::new(27);
        let mut s = Session::new(rare("helmets_int", 5, &mut rng));
        let before = s.item.clone();
        let tries = s.repeat(&Action::Chaos(Grade::Normal), &none(), 10, &BTreeSet::new(), &mut rng).unwrap();
        assert_eq!((tries, s.spent["Chaos Orb"], s.steps()), (10, 10, 1));
        assert_eq!(s.undo(), Some(vec![]));
        assert_eq!(s.item, before);
        // Until the item has a modifier of a target's group.
        let k = s.item.kind();
        let target =
            k.mods.iter().map(|&(id, _)| id).find(|&id| !s.item.mods.iter().any(|m| m.def == Some(id))).unwrap();
        let done = BTreeSet::from([target]);
        let tries = s.repeat(&Action::Chaos(Grade::Normal), &with(&[Omen::Whittling]), 2000, &done, &mut rng).unwrap();
        assert!(tries >= 1);
        if tries < 2000 {
            assert_eq!(s.item.targets_met(&done), (1, 1));
            assert_eq!(
                s.repeat(&Action::Chaos(Grade::Normal), &none(), 5, &done, &mut rng),
                Err("The item already has every target.")
            );
        }
        assert_eq!(s.spent["Omen of Whittling"], tries);
        assert!(s.repeat(&Action::Transmutation(Grade::Normal), &none(), 5, &BTreeSet::new(), &mut rng).is_err());
    }

    #[test]
    fn session_counts_and_undoes() {
        let mut rng = Rng::new(9);
        let mut s = Session::new(item("belts", 82));
        s.apply(&Action::Transmutation(Grade::Greater), &none(), &mut rng).unwrap();
        s.apply(&Action::Regal(Grade::Normal), &none(), &mut rng).unwrap();
        let rare = s.item.clone();
        s.apply(&Action::Exalted(Grade::Normal), &with(&[Omen::SinistralExaltation, Omen::Light]), &mut rng).unwrap();
        assert_eq!(s.spent["Greater Orb of Transmutation"], 1);
        assert_eq!(s.spent["Omen of Sinistral Exaltation"], 1);
        assert!(!s.spent.contains_key("Omen of Light"));
        let exalted = s.item.clone();
        assert_eq!(s.undo(), Some(vec![Omen::SinistralExaltation]), "the omen comes back");
        assert_eq!(s.item, rare);
        assert!(!s.spent.contains_key("Exalted Orb"));
        assert_eq!(s.steps(), 2);
        // Redo takes the same step again, with the same result.
        assert!(s.can_redo());
        assert_eq!(s.redo(), Some(vec![Omen::SinistralExaltation]));
        assert_eq!(s.item, exalted);
        assert_eq!((s.steps(), s.spent["Exalted Orb"]), (3, 1));
        assert_eq!(s.redo(), None);
        // A new step drops what was undone.
        s.undo();
        s.undo();
        s.undo();
        assert_eq!((s.steps(), s.item.rarity), (0, Rarity::Normal));
        s.apply(&Action::Transmutation(Grade::Normal), &none(), &mut rng).unwrap();
        assert!(!s.can_redo());
    }

    #[test]
    fn conquerors_currency_by_kind() {
        let d = data();
        let k = |id: &str| &d.kinds[kind(id)];
        assert_eq!(k("bows").mark_currency(Mark::Forge(Grade::Greater)), Some("Sanguine Iron"));
        assert_eq!(k("quivers").mark_currency(Mark::Upgrade), Some("Sanguar Resin"));
        assert_eq!(k("belts").mark_currency(Mark::Forge(Grade::Normal)), Some("Scarlet Hide"));
        assert_eq!(k("tower_shields").mark_currency(Mark::Forge(Grade::Perfect)), Some("Undying Hide"));
        assert_eq!(k("rings").mark_currency(Mark::Upgrade), Some("Sanguar Oil"));
        assert_eq!(k("ruby").marks(), [Mark::Forge(Grade::Normal)], "jewels: Raw Bloodstone only");
        // Bloodvials where their faction has Bloodforged modifiers.
        let vials = |id: &str| k(id).marks().into_iter().filter(|m| matches!(m, Mark::Blood(_))).collect::<Vec<_>>();
        assert_eq!(vials("bows"), [Mark::Blood(Faction::Karui)]);
        assert_eq!(vials("belts"), [Mark::Blood(Faction::Vampire)]);
        assert_eq!(vials("amulets"), [Mark::Blood(Faction::Maraketh), Mark::Blood(Faction::Vampire)]);
        assert_eq!(vials("helmets_str"), [Mark::Blood(Faction::Ezomyte)]);
        assert!(vials("foci").is_empty());
        // Bloodforged modifiers: suffixes, in groups of their own; every currency has its picture.
        for kd in &d.kinds {
            assert!(kd.groups.iter().filter(|g| g.blood).all(|g| g.affix == SUFFIX && !g.desecrated), "{}", kd.id);
            for m in kd.marks() {
                let name = kd.mark_currency(m).unwrap();
                assert!(d.pictures.contains_key(name), "{name}");
            }
        }
        assert!(k("bows").groups.iter().any(|g| g.blood));
    }

    #[test]
    fn forgemarks_reforge_into_fractured_modifiers() {
        let mut rng = Rng::new(40);
        let it = rare("bows", 6, &mut rng);
        let perfect = Action::Mark(Mark::Forge(Grade::Perfect), None);
        assert!(it.check(&perfect, &none()).is_ok(), "the currency tile works on the item");
        assert_eq!(it.apply(&perfect, &none(), &mut rng).unwrap_err(), "Drop it on the modifier it goes on.");
        assert!(it.check(&Action::Reforge, &none()).is_err(), "no mark to reforge");
        let affix = it.mods[0].affix;
        let out = it.apply(&Action::Mark(Mark::Forge(Grade::Perfect), Some(0)), &none(), &mut rng).unwrap();
        assert_eq!(out.used, ["Sovereign Iron"]);
        let marked = out.item;
        let m = &marked.mods[0];
        assert_eq!((m.mark, m.def, m.affix, marked.mods.len()), (Some(Mark::Forge(Grade::Perfect)), None, affix, 6));
        assert!(marked.check(&Action::Mark(Mark::Forge(Grade::Normal), Some(0)), &none()).is_err(), "one mark each");
        // Other currency leaves the mark alone.
        for seed in 0..20 {
            let chaos = marked.apply(&Action::Chaos(Grade::Normal), &none(), &mut Rng::new(seed)).unwrap().item;
            assert_eq!(chaos.mods[0].mark, Some(Mark::Forge(Grade::Perfect)));
        }
        let one = marked.odds(&Action::Reforge, &none(), &HashSet::new()).unwrap();
        assert!(one.exact && (one.per_mod.values().sum::<f64>() - 1.0).abs() < 1e-9);
        assert!(one.per_mod.keys().all(|&id| d_lvl(id) >= 50 && data().mods[id].affix == affix));
        let two = marked.apply(&Action::Mark(Mark::Forge(Grade::Normal), Some(1)), &none(), &mut rng).unwrap().item;
        assert!(!two.odds(&Action::Reforge, &none(), &HashSet::new()).unwrap().exact);
        for seed in 0..30 {
            let out = two.apply(&Action::Reforge, &none(), &mut Rng::new(seed)).unwrap();
            assert!(out.used.is_empty(), "the bench takes no currency");
            let r = out.item;
            let d = r.mods[0].def().unwrap();
            assert!(r.mods[0].fractured && r.mods[0].mark.is_none() && d.affix == affix && (50..=82).contains(&d.lvl));
            assert!(r.mods[1].fractured && r.mods[1].def.is_some());
            assert_eq!(r.mods.iter().filter(|m| m.fractured).count(), 2);
            let fams: Vec<&String> = r.mods.iter().filter_map(|m| m.def()).flat_map(|d| &d.fam).collect();
            assert_eq!(fams.iter().collect::<HashSet<_>>().len(), fams.len(), "one modifier per family");
            assert!(r.check(&Action::Mark(Mark::Forge(Grade::Normal), Some(2)), &none()).is_err(), "fractured now");
        }
        let magic = item("bows", 82).apply(&Action::Transmutation(Grade::Normal), &none(), &mut rng).unwrap().item;
        assert!(magic.check(&Action::Mark(Mark::Forge(Grade::Normal), Some(0)), &none()).is_err(), "rare only");
    }

    fn d_lvl(id: usize) -> u32 {
        data().mods[id].lvl
    }

    #[test]
    fn bloodmarks_become_bloodforged_suffixes() {
        let mut rng = Rng::new(41);
        let it = rare("bows", 6, &mut rng);
        let blood = Mark::Blood(Faction::Karui);
        let prefix = it.mods.iter().position(|m| m.affix == PREFIX).unwrap();
        let suffix = it.mods.iter().position(|m| m.affix == SUFFIX).unwrap();
        assert_eq!(
            it.check(&Action::Mark(blood, Some(prefix)), &none()),
            Err("A Bloodmark goes in place of a suffix.")
        );
        assert_eq!(
            it.check(&Action::Mark(Mark::Blood(Faction::Vampire), Some(suffix)), &none()),
            Err("This Bloodvial has no Bloodforged modifier for this item.")
        );
        let mut low = it.clone();
        low.ilvl = 60;
        assert_eq!(
            low.check(&Action::Mark(blood, Some(suffix)), &none()),
            Err("Bloodforged modifiers need item level 65.")
        );
        let out = it.apply(&Action::Mark(blood, Some(suffix)), &none(), &mut rng).unwrap();
        assert_eq!(out.used, ["Bloodvial of Komaki"]);
        let marked = out.item;
        let other = (0..marked.mods.len()).find(|&i| i != suffix && marked.mods[i].affix == SUFFIX).unwrap();
        assert_eq!(
            marked.check(&Action::Mark(blood, Some(other)), &none()),
            Err("The item already has a Bloodmark: one per item.")
        );
        let odds = marked.odds(&Action::Reforge, &none(), &HashSet::new()).unwrap();
        let p: Vec<f64> = odds.per_mod.values().copied().collect();
        assert!(p.len() > 1 && p.iter().all(|&x| (x - p[0]).abs() < 1e-9), "each as likely");
        let r = marked.apply(&Action::Reforge, &none(), &mut rng).unwrap().item;
        let m = &r.mods[suffix];
        assert!(m.fractured && m.def().is_some_and(|d| d.blood == "karui" && d.affix == SUFFIX));
    }

    #[test]
    fn upgrading_forgemarks_raise_a_tier() {
        let kind_id = kind("bows");
        let k = &data().kinds[kind_id];
        // A level 30 item with a modifier that has a better tier the item level allows.
        let (it, at) = (0..50)
            .find_map(|seed| {
                let it = item("bows", 30).apply(&Action::Alchemy, &none(), &mut Rng::new(seed)).ok()?.item;
                let at = (0..it.mods.len()).find(|&i| it.upgraded(i).is_some())?;
                Some((it, at))
            })
            .expect("an upgradable modifier");
        let up = Action::Mark(Mark::Upgrade, Some(at));
        let out = it.apply(&up, &none(), &mut Rng::new(1)).unwrap();
        assert_eq!(out.used, ["Sanguar Resin"]);
        let before = it.mods[at].def.unwrap();
        assert_eq!(out.item.mods[at].def, Some(before), "the modifier stays until reforged");
        let r = out.item.apply(&Action::Reforge, &none(), &mut Rng::new(2)).unwrap().item;
        let after = r.mods[at].def.unwrap();
        assert_eq!(k.group_of(after), k.group_of(before));
        assert_eq!(k.tier(after).unwrap().0 + 1, k.tier(before).unwrap().0);
        assert!(r.mods[at].fractured && r.mods[at].mark.is_none());
        let mut high = it.clone();
        high.ilvl = 36;
        assert_eq!(high.check(&up, &none()), Err("Upgrading Forgemarks only work on items up to level 35."));
    }

    #[test]
    fn crystallisation_omens_steer_alloys_too() {
        let mut rng = Rng::new(43);
        let d = data();
        let alloy_of =
            |k: &KindDef| k.essences.iter().find(|e| e.removes && e.source() == Crafted::Alloy).map(|e| e.name.clone());
        let (id, alloy) = d.kinds.iter().find_map(|k| Some((k.id.clone(), alloy_of(k)?))).unwrap();
        let it = rare(&id, 4, &mut rng);
        let omens = with(&[Omen::DextralCrystallisation]);
        assert_eq!(omens_used(&Action::Essence(alloy), &omens, &it), [Omen::DextralCrystallisation]);
    }
}
