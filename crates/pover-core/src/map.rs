//! Waystone check: recognizes the modifiers of a copied waystone and rates them with the player's
//! danger ratings (0–4) and farm interest (0–3).

use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;

use crate::config::MapInfoConfig;
use crate::data::{MapModDef, MapModType};
use crate::item::{ModKind, ParsedItem};
use crate::tr;

/// Ratings cycle through 0..RANK_COUNT.
pub const RANK_COUNT: u8 = 5;
/// The "unknown modifiers" pseudo id.
pub const UNKNOWN_MOD: &str = "000";

/// Waystone properties that can be starred, with the property label in the item text.
pub const MAP_PROPS: [(&str, &str); 6] = [
    ("p-rarity", "Item Rarity"),
    ("p-quantity", "Item Quantity"),
    ("p-pack", "Monster Pack Size"),
    ("p-monsterRarity", "Monster Rarity"),
    ("p-waystones", "Waystone Drop Chance"),
    ("p-effectiveness", "Monster Effectiveness"),
];

/// Properties shown in the summary.
const SUMMARY_PROPS: [&str; 9] = [
    "Item Quantity",
    "Item Rarity",
    "Monster Pack Size",
    "Pack Size",
    "Monster Rarity",
    "Rare Monsters",
    "Monster Effectiveness",
    "Waystone Drop Chance",
    "Revives Available",
];

/// Modifiers that still roll on current waystones (the others are from older versions of the game).
pub fn is_current_mod(id: &str) -> bool {
    id.starts_with("p-") || id == "013" || id.parse::<u32>().is_ok_and(|n| (26..=59).contains(&n))
}

/// Short name of a modifier for lists ("Extra fire damage"), in Pover's language; the game text is the fallback.
pub fn short_label(id: &str) -> Option<&'static str> {
    Some(match id {
        UNKNOWN_MOD => tr!("Modifiers Pover can't read yet"),
        "001" => tr!("Item quantity (old)"),
        "002" => tr!("Item rarity (old)"),
        "003" => tr!("Gold"),
        "004" => tr!("Experience"),
        "005" => tr!("Pack size (old)"),
        "006" => tr!("Extra packs"),
        "007" => tr!("Extra chests"),
        "008" => tr!("Magic monsters"),
        "010" => tr!("Magic chests"),
        "011" => tr!("Rare chests"),
        "012" => tr!("Magic pack size"),
        "013" => tr!("Extra modifiers on rares"),
        "014" => tr!("Extra shrine"),
        "015" => tr!("Extra strongbox"),
        "016" => tr!("Extra essence"),
        "017" => tr!("Undead packs"),
        "018" => tr!("Beast packs"),
        "019" => tr!("Ezomyte packs"),
        "020" => tr!("Faridun packs"),
        "021" => tr!("Vaal packs"),
        "022" => tr!("Iron Guard packs"),
        "023" => tr!("Plagued packs"),
        "024" => tr!("Transcended packs"),
        "025" => tr!("Bramble packs"),
        "026" => tr!("Extra fire damage"),
        "027" => tr!("Extra cold damage"),
        "028" => tr!("Extra lightning damage"),
        "029" => tr!("Monster damage"),
        "030" => tr!("Monster speed"),
        "031" => tr!("Monster critical hits"),
        "032" => tr!("More monster life"),
        "033" => tr!("Monster elemental resistances"),
        "034" => tr!("Armoured monsters"),
        "035" => tr!("Evasive monsters"),
        "036" => tr!("Monster life as energy shield"),
        "037" => tr!("Poison chance"),
        "038" => tr!("Bleed chance"),
        "039" => tr!("Stun and ailment threshold"),
        "040" => tr!("Armour break"),
        "041" => tr!("Monster accuracy"),
        "042" => tr!("Extra chaos damage"),
        "043" => tr!("Stun buildup"),
        "044" => tr!("Ailment application"),
        "045" => tr!("Extra projectiles"),
        "046" => tr!("Monster area of effect"),
        "047" => tr!("Curse: Enfeeble"),
        "048" => tr!("Curse: Temporal Chains"),
        "049" => tr!("Curse: Elemental Weakness"),
        "050" => tr!("Burning ground"),
        "051" => tr!("Chilling ground"),
        "052" => tr!("Shocked ground"),
        "053" => tr!("Elemental penetration"),
        "054" => tr!("Lower player max resistances"),
        "055" => tr!("Fewer flask charges"),
        "056" => tr!("Less life and ES recovery"),
        "057" => tr!("Less cooldown recovery"),
        "058" => tr!("Monster critical hit resistance"),
        "059" => tr!("Less curse effect"),
        "060" => tr!("Charge steal"),
        "201" => tr!("Delirium"),
        "202" => tr!("Waystones (old)"),
        "203" => tr!("Tablets"),
        "204" => tr!("Simulacrum splinters"),
        "205" => tr!("Chance of extra modifier on rares"),
        "206" => tr!("Extra modifiers on uniques"),
        "p-rarity" => tr!("Item rarity"),
        "p-quantity" => tr!("Item quantity"),
        "p-pack" => tr!("Pack size"),
        "p-monsterRarity" => tr!("Monster rarity"),
        "p-waystones" => tr!("Waystone chance"),
        "p-effectiveness" => tr!("Monster effectiveness"),
        _ => return None,
    })
}

/// Default danger ratings (everything else starts neutral).
fn default_rank(id: &str) -> u8 {
    match id {
        UNKNOWN_MOD => 3,
        "048" => 4, // Players are cursed with Temporal Chains
        _ => 0,
    }
}

pub fn rank(cfg: &MapInfoConfig, id: &str) -> u8 {
    cfg.ranks.get(id).copied().unwrap_or_else(|| default_rank(id))
}

pub fn interest(cfg: &MapInfoConfig, id: &str) -> u8 {
    cfg.interest.get(id).copied().unwrap_or(0)
}

/// Skulls shown for a rating: 1 = caution (rating 2), 2 = dangerous (3), 3 = avoid (4). Rating 1 ("easy") has none.
pub fn skulls(rank: u8) -> u8 {
    if rank >= 2 { (rank - 1).min(3) } else { 0 }
}

#[derive(Debug, Clone, PartialEq)]
pub struct MapModHit {
    pub id: String,
    pub kind: MapModType,
    pub label: String,
    pub value: String,
    pub rank: u8,
    pub interest: u8,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SummaryStat {
    /// Property label as in the item text ("Item Rarity").
    pub prop: String,
    pub value: String,
    /// Meets the player's minimum (only set for starred properties or ones with a minimum).
    pub ok: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RiskLevel {
    Good,
    Low,
    Medium,
    High,
}

impl RiskLevel {
    pub fn title(self) -> &'static str {
        match self {
            RiskLevel::Good => tr!("Good"),
            RiskLevel::Low => tr!("Low risk"),
            RiskLevel::Medium => tr!("Medium risk"),
            RiskLevel::High => tr!("High risk"),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct MapInfo {
    pub name: String,
    pub tier: Option<u32>,
    pub summary: Vec<SummaryStat>,
    pub mods: Vec<MapModHit>,
    /// Modifier lines no pattern recognized.
    pub unknown: Vec<String>,
    pub corrupted: bool,
    /// Highest rating among the modifiers.
    pub danger: u8,
}

/// What the popup shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Verdict {
    pub risk: RiskLevel,
    /// Modifiers that matter (rating 3–4; or 2 if there is nothing worse).
    pub key: Vec<MapModHit>,
    /// Starred modifiers below the cut.
    pub wanted: Vec<MapModHit>,
    /// Everything else that is not neutral.
    pub rest: Vec<MapModHit>,
    /// How many farm criteria the waystone meets.
    pub farm_hits: usize,
}

static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[+-]?\d+(?:\.\d+)?%?").unwrap());
static RANGE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\(([+-]?\d+(?:\.\d+)?)[-–]([+-]?\d+(?:\.\d+)?)\)").unwrap());
static SPACES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").unwrap());
static TIER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"Tier (\d+)").unwrap());

/// "21% increased Pack size" → "# increased pack size".
pub fn normalize_mod_line(line: &str) -> String {
    let s = line.to_lowercase();
    let s = RANGE.replace_all(&s, "");
    let s = NUMBER.replace_all(&s, "#");
    let s = s.replace("#%", "#");
    SPACES.replace_all(&s, " ").trim().to_string()
}

fn numbers(line: &str) -> Vec<String> {
    let s = RANGE.replace_all(line, "");
    NUMBER.find_iter(&s).map(|m| m.as_str().to_string()).collect()
}

/// Pattern lines normalized once.
pub struct MapMatcher<'a> {
    defs: Vec<(&'a MapModDef, Vec<Vec<String>>)>,
}

impl<'a> MapMatcher<'a> {
    pub fn new(defs: &'a [MapModDef]) -> Self {
        Self {
            defs: defs
                .iter()
                .map(|d| {
                    let pats = d.patterns.iter().chain(&d.pt_patterns);
                    (d, pats.map(|p| p.iter().map(|l| normalize_mod_line(l)).collect()).collect())
                })
                .collect(),
        }
    }

    /// Label of a modifier: the game text of its first pattern.
    pub fn label(&self, id: &str) -> String {
        // A property by the same short name everywhere (the tiles, the farm criteria, the profiles).
        if let Some((pid, prop)) = MAP_PROPS.iter().find(|(pid, _)| *pid == id) {
            return short_label(pid).map_or_else(|| prop.to_string(), str::to_string);
        }
        if id == UNKNOWN_MOD {
            return tr!("Modifiers Pover can't read yet").into();
        }
        self.defs.iter().find(|(d, _)| d.id == id).and_then(|(d, _)| d.game_text()).unwrap_or_else(|| id.to_string())
    }

    pub fn parse(&self, item: &ParsedItem, cfg: &MapInfoConfig) -> MapInfo {
        let hidden = |id: &str| cfg.hidden.get(id).copied().unwrap_or(false);
        let tier = item.property("Waystone Tier").and_then(|v| v.trim().parse().ok()).or_else(|| {
            TIER.captures(if item.base.is_empty() { &item.name } else { &item.base }).and_then(|c| c[1].parse().ok())
        });
        let mut info = MapInfo {
            name: item.name.clone(),
            tier,
            summary: item
                .properties
                .iter()
                .filter(|(l, _)| SUMMARY_PROPS.contains(&l.as_str()))
                // Two wordings of one property: kept under one name, so a star on it counts either way.
                .map(|(l, v)| SummaryStat {
                    prop: if l == "Rare Monsters" { "Monster Rarity".into() } else { l.clone() },
                    value: v.clone(),
                    ok: None,
                })
                .collect(),
            mods: Vec::new(),
            unknown: Vec::new(),
            corrupted: item.corrupted,
            danger: 0,
        };

        let mut found: Vec<MapModHit> = Vec::new();
        let mut index: HashMap<String, usize> = HashMap::new();
        for m in item.mods.iter().filter(|m| m.kind != ModKind::Implicit) {
            let norms: Vec<String> = m.lines.iter().map(|l| normalize_mod_line(l)).collect();
            let hit = self.defs.iter().find_map(|(def, pats)| {
                pats.iter().find_map(|pat| {
                    // Multi-line pattern: every part must appear in the modifier.
                    let idx: Option<Vec<usize>> = pat
                        .iter()
                        .map(|p| norms.iter().position(|n| n == p || (!p.contains('#') && n.contains(p.as_str()))))
                        .collect();
                    idx.map(|idx| (*def, idx))
                })
            });
            let Some((def, idx)) = hit else {
                if !m.lines.is_empty() {
                    info.unknown.push(m.lines.join(" / "));
                }
                continue;
            };
            if hidden(&def.id) {
                continue;
            }
            let value =
                idx.iter().filter_map(|&i| numbers(&m.lines[i]).into_iter().next()).collect::<Vec<_>>().join("/");
            if let Some(&i) = index.get(&def.id) {
                let prev = &mut found[i];
                if !value.is_empty() {
                    prev.value = if prev.value.is_empty() { value } else { format!("{} + {value}", prev.value) };
                }
            } else {
                index.insert(def.id.clone(), found.len());
                found.push(MapModHit {
                    id: def.id.clone(),
                    kind: def.kind,
                    label: self.label(&def.id),
                    value,
                    rank: rank(cfg, &def.id),
                    interest: interest(cfg, &def.id),
                });
            }
        }
        found.sort_by(|a, b| b.rank.cmp(&a.rank).then_with(|| a.label.cmp(&b.label)));
        info.mods = found;
        if !info.unknown.is_empty() && !hidden(UNKNOWN_MOD) {
            info.danger = info.danger.max(rank(cfg, UNKNOWN_MOD));
        }
        info.danger = info.mods.iter().map(|m| m.rank).fold(info.danger, u8::max);

        // Starred properties (rarity, pack size...): do they reach the minimum (or any value above zero)?
        for stat in &mut info.summary {
            let Some((id, _)) = MAP_PROPS.iter().find(|(_, p)| *p == stat.prop) else {
                continue;
            };
            let key = id.trim_start_matches("p-");
            let star = interest(cfg, id);
            let min = cfg.mins.get(key).copied().unwrap_or(0);
            if star == 0 && min == 0 {
                continue;
            }
            let digits: String = stat.value.chars().filter(|c| c.is_ascii_digit() || *c == '-').collect();
            let ok = digits.parse::<i64>().unwrap_or(0) >= min.max(1) as i64;
            stat.ok = Some(ok);
            if star > 0 && ok {
                info.mods.push(MapModHit {
                    id: id.to_string(),
                    kind: MapModType::Props,
                    label: self.label(id),
                    value: stat.value.clone(),
                    rank: 0,
                    interest: star,
                });
            }
        }
        info
    }
}

pub fn verdict(info: &MapInfo) -> Verdict {
    let cut = if info.mods.iter().any(|m| m.rank >= 3) { 3 } else { 2 };
    let key: Vec<_> = info.mods.iter().filter(|m| m.rank >= cut).cloned().collect();
    let mut wanted: Vec<_> = info.mods.iter().filter(|m| m.interest > 0 && m.rank < cut).cloned().collect();
    wanted.sort_by_key(|m| std::cmp::Reverse(m.interest));
    // Neutral modifiers (rating 0) never show up in the full list.
    let rest = info.mods.iter().filter(|m| m.rank < cut && m.interest == 0 && m.rank != 0).cloned().collect();
    let risk = match info.danger {
        d if d >= 4 => RiskLevel::High,
        3 => RiskLevel::Medium,
        2 => RiskLevel::Low,
        _ => RiskLevel::Good,
    };
    let farm_hits = info.mods.iter().filter(|m| m.interest > 0).count();
    Verdict { risk, key, wanted, rest, farm_hits }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::GameData;
    use crate::item::parse_item;

    const WAYSTONE: &str = "Item Class: Waystones
Rarity: Rare
Grim Haven
Waystone (Tier 15)
--------
Waystone Tier: 15
Item Rarity: +45%
Monster Rarity: +30%
Waystone Drop Chance: +120%
--------
Item Level: 79
--------
{ Prefix Modifier \"Cursed\" (Tier: 1) }
Players are periodically Cursed with Temporal Chains
{ Suffix Modifier \"of Mystery\" }
Totally new thing nobody knows
--------
Corrupted";

    #[test]
    fn rates_a_waystone() {
        let d = GameData::load();
        let cfg = MapInfoConfig::default();
        let item = parse_item(WAYSTONE).unwrap();
        assert!(item.is_waystone());
        let m = MapMatcher::new(&d.map_mods);
        let info = m.parse(&item, &cfg);
        assert_eq!(info.tier, Some(15));
        assert!(info.corrupted);
        assert_eq!(info.unknown.len(), 1);
        assert!(info.mods.iter().any(|h| h.id == "048" && h.rank == 4));
        assert_eq!(info.danger, 4);
        // Rarity is starred by default and above zero.
        assert!(info.mods.iter().any(|h| h.id == "p-rarity" && h.interest == 2));
        let v = verdict(&info);
        assert_eq!(v.risk, RiskLevel::High);
        assert!(v.key.iter().any(|h| h.id == "048"));
        assert!(v.farm_hits >= 2);
    }

    #[test]
    fn normalizes_lines() {
        assert_eq!(normalize_mod_line("21% increased Pack size"), "# increased pack size");
        assert_eq!(normalize_mod_line("Monsters deal 30(25-35)% extra Damage"), "monsters deal # extra damage");
    }
}
