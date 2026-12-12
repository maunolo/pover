//! Augments (runes, soul cores, idols...) and what they do on each kind of item, from `data/augments.json` (built by
//! `tools/gen_augments.py` from poe2db). The price check uses them to price an item with other augments in its
//! sockets: which ones are in there now, and the item as it would be with others.

use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;
use serde::Deserialize;

use crate::item::{ItemMod, ModKind, ParsedItem, SHIELD_CLASSES};
use crate::trade::format_number;

const AUGMENTS_JSON: &str = include_str!("../../../data/augments.json");

#[derive(Debug, Clone, Deserialize)]
pub struct Augment {
    pub name: String,
    /// "Rune", "Soul Core", "Idol", "Abyssal Eye" or "Other".
    pub kind: String,
    pub level: Option<u32>,
    pub effects: Vec<Effect>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Effect {
    /// poe2db's item group: "Martial Weapon", "Wand or Staff", "Armour", "Helmets", "Bows"...
    pub on: String,
    pub lines: Vec<String>,
}

pub fn all() -> &'static [Augment] {
    static ALL: LazyLock<Vec<Augment>> = LazyLock::new(|| {
        serde_json::from_str(AUGMENTS_JSON).unwrap_or_else(|e| {
            log::warn!("augments: {e}");
            Vec::new()
        })
    });
    &ALL
}

/// "Bows" → "bow", "Quarterstaves" → "quarterstaff", "Foci" → "focus".
fn singular(name: &str) -> String {
    let n = name.trim().to_lowercase();
    if let Some(stem) = n.strip_suffix("staves") {
        return format!("{stem}staff");
    }
    if n == "foci" {
        return "focus".into();
    }
    n.strip_suffix('s').map(str::to_string).unwrap_or(n)
}

const CASTER: [&str; 2] = ["wand", "staff"];
// Traps (1.0) take the martial weapons' effects (an Iron Rune adds physical damage to them).
const MARTIAL: [&str; 13] = [
    "bow",
    "crossbow",
    "one hand mace",
    "two hand mace",
    "one hand sword",
    "two hand sword",
    "one hand axe",
    "two hand axe",
    "quarterstaff",
    "spear",
    "talisman",
    "dagger",
    "trap",
];
const ARMOUR: [&str; 7] = ["body armour", "helmet", "glove", "boot", "shield", "buckler", "focus"];

/// Does an effect for this item group apply to an item of this class?
fn applies(on: &str, item_class: &str) -> bool {
    let class = singular(item_class);
    // Tower Shields, Crest Shields and Targes (1.0) are still Shields.
    let shield = SHIELD_CLASSES.contains(&item_class.trim()) || class == "shield";
    // 1.0 counts Bucklers as shields too, its "Parrying Shields"; the others are its "Other Shields".
    let buckler = class == "buckler";
    let martial = MARTIAL.contains(&class.as_str());
    let caster = CASTER.contains(&class.as_str());
    let armour = shield || ARMOUR.contains(&class.as_str());
    on.split(", ").flat_map(|p| p.split(" or ")).flat_map(|p| p.split(" and ")).any(|group| {
        match singular(group).as_str() {
            "all equipment" => martial || caster || armour,
            "weapon" => martial || caster,
            "martial weapon" => martial,
            "caster weapon" => caster,
            "armour" => armour,
            "shield" => shield || buckler,
            "parrying shield" => buckler,
            "other shield" => shield,
            "sword" => class.ends_with(" sword"),
            other => other == class,
        }
    })
}

/// The lines an augment adds to an item of this class (none when it does nothing there).
pub fn lines_on<'a>(a: &'a Augment, item_class: &str) -> Vec<&'a str> {
    a.effects.iter().filter(|e| applies(&e.on, item_class)).flat_map(|e| e.lines.iter().map(String::as_str)).collect()
}

/// The augments that do something on an item of this class, as indexes into [`all`].
pub fn choices(item_class: &str) -> Vec<usize> {
    all().iter().enumerate().filter(|(_, a)| !lines_on(a, item_class).is_empty()).map(|(i, _)| i).collect()
}

static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d+(?:\.\d+)?").unwrap());

/// Lines of the same stat added together, as the game shows them ("16% increased Physical Damage" twice →
/// "32% increased Physical Damage"), in the order first seen.
pub fn merge<S: AsRef<str>>(lines: &[S]) -> Vec<String> {
    let mut order: Vec<String> = Vec::new();
    let mut sums: HashMap<String, Vec<f64>> = HashMap::new();
    for line in lines {
        let line = line.as_ref();
        let template = NUMBER.replace_all(line, "#").into_owned();
        let numbers: Vec<f64> = NUMBER.find_iter(line).filter_map(|m| m.as_str().parse().ok()).collect();
        match sums.get_mut(&template) {
            Some(sum) => sum.iter_mut().zip(&numbers).for_each(|(s, n)| *s += n),
            None => {
                order.push(template.clone());
                sums.insert(template, numbers);
            }
        }
    }
    order
        .into_iter()
        .map(|template| {
            let mut numbers = sums[&template].iter();
            let mut out = String::new();
            for (n, part) in template.split('#').enumerate() {
                if n > 0 {
                    out.push_str(&numbers.next().map(|v| format_number(*v)).unwrap_or_default());
                }
                out.push_str(part);
            }
            out
        })
        .collect()
}

fn rune_lines(item: &ParsedItem) -> Vec<String> {
    item.mods.iter().filter(|m| m.kind == ModKind::Rune).flat_map(|m| m.lines.iter().cloned()).collect()
}

fn sorted(mut lines: Vec<String>) -> Vec<String> {
    lines.sort();
    lines
}

/// Which augments are in the item's sockets (indexes into [`all`], `None` for an empty socket), from its augment
/// lines. `None` when no set of augments gives those lines (changed values, an augment poe2db does not list).
pub fn guess(item: &ParsedItem) -> Option<Vec<Option<usize>>> {
    let sockets = item.sockets as usize;
    let have = sorted(merge(&rune_lines(item)));
    if have.is_empty() {
        return Some(vec![None; sockets]);
    }
    let templates: Vec<String> = have.iter().map(|l| NUMBER.replace_all(l, "#").into_owned()).collect();
    let fits = |i: &usize| {
        let lines = lines_on(&all()[*i], &item.item_class);
        lines.iter().all(|l| templates.contains(&NUMBER.replace_all(l, "#").into_owned()))
    };
    let candidates: Vec<usize> = choices(&item.item_class).into_iter().filter(fits).collect();
    // Fullest sets first: a socket is rarely left empty.
    for size in (1..=sockets).rev() {
        let mut pick = Vec::with_capacity(size);
        if search(&candidates, 0, size, &mut pick, &have, &item.item_class) {
            let mut out: Vec<Option<usize>> = pick.into_iter().map(Some).collect();
            out.resize(sockets, None);
            return Some(out);
        }
    }
    None
}

/// Sets of `size` candidates (repeats allowed, in order) whose lines add up to `have`.
fn search(candidates: &[usize], from: usize, size: usize, pick: &mut Vec<usize>, have: &[String], class: &str) -> bool {
    if pick.len() == size {
        let lines: Vec<&str> = pick.iter().flat_map(|i| lines_on(&all()[*i], class)).collect();
        return sorted(merge(&lines)) == have;
    }
    for c in from..candidates.len() {
        pick.push(candidates[c]);
        if search(candidates, c, size, pick, have, class) {
            return true;
        }
        pick.pop();
    }
    false
}

static PHYS_INC: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(\d+(?:\.\d+)?)% increased Physical Damage$").unwrap());
static DEF_INC: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(\d+(?:\.\d+)?)% increased ((?:Armour|Evasion Rating|Evasion|Energy Shield)(?:(?:, | and )(?:Armour|Evasion Rating|Evasion|Energy Shield))*)$").unwrap()
});
static ADDS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^Adds (\d+) to (\d+) (Physical|Fire|Cold|Lightning|Chaos) Damage$").unwrap());
static RANGE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\d+)-(\d+)").unwrap());

const DEFENCES: [(&str, &str); 3] =
    [("Armour", "Armour"), ("Evasion Rating", "Evasion"), ("Energy Shield", "Energy Shield")];

/// Local increases a set of lines gives: physical damage (weapons), then armour, evasion and energy shield.
fn increases<S: AsRef<str>>(lines: &[S], weapon: bool) -> [f64; 4] {
    let mut out = [0.0; 4];
    for line in lines {
        let line = line.as_ref();
        if weapon {
            if let Some(c) = PHYS_INC.captures(line) {
                out[0] += c[1].parse::<f64>().unwrap_or(0.0);
            }
        } else if let Some(c) = DEF_INC.captures(line) {
            let v = c[1].parse::<f64>().unwrap_or(0.0);
            for (n, (_, word)) in DEFENCES.iter().enumerate() {
                if c[2].contains(word) {
                    out[n + 1] += v;
                }
            }
        }
    }
    out
}

/// Damage a set of lines adds, per type: (type, low, high).
fn added<S: AsRef<str>>(lines: &[S]) -> Vec<(String, f64, f64)> {
    lines
        .iter()
        .filter_map(|l| ADDS.captures(l.as_ref()))
        .filter_map(|c| Some((c[3].to_string(), c[1].parse().ok()?, c[2].parse().ok()?)))
        .collect()
}

fn ranges(value: &str) -> Vec<(f64, f64)> {
    RANGE.captures_iter(value).filter_map(|c| Some((c[1].parse().ok()?, c[2].parse().ok()?))).collect()
}

fn show_ranges(ranges: &[(f64, f64)]) -> String {
    ranges.iter().map(|(a, b)| format!("{}-{}", a.round(), b.round())).collect::<Vec<_>>().join(", ")
}

/// The item with these augments in its sockets (indexes into [`all`]) instead of its own: its augment lines
/// replaced, and its damage and defences worked out again for the increases and added damage that change.
pub fn with_augments(item: &ParsedItem, picks: &[Option<usize>]) -> ParsedItem {
    let class = &item.item_class;
    let old = rune_lines(item);
    let new_lines: Vec<&str> =
        picks.iter().flatten().filter_map(|i| all().get(*i)).flat_map(|a| lines_on(a, class)).collect();
    let new = merge(&new_lines);
    let weapon = item.property("Attacks per Second").is_some();
    let quality = item.quality.unwrap_or(0) as f64;
    let every: Vec<&String> = item.mods.iter().flat_map(|m| m.lines.iter()).collect();
    let (total, was, now) = (increases(&every, weapon), increases(&old, weapon), increases(&new, weapon));
    let scale = |n: usize| (100.0 + total[n] - was[n] + now[n] + quality) / (100.0 + total[n] + quality);
    let (adds_was, adds_now) = (added(&old), added(&new));

    let mut out = item.clone();
    let mut seen_types: Vec<String> = Vec::new();
    for (label, value) in &mut out.properties {
        let Some(kind) = label.strip_suffix(" Damage").map(str::to_string) else {
            if let Some(n) = DEFENCES.iter().position(|(l, _)| l == label)
                && !weapon
                && let Some(v) = NUMBER.find(value).and_then(|m| m.as_str().parse::<f64>().ok())
            {
                *value = format_number((v * scale(n + 1)).round());
            }
            continue;
        };
        seen_types.push(kind.clone());
        let mut list = ranges(value);
        if kind == "Physical" {
            let m_old = (100.0 + total[0] + quality) / 100.0;
            let m_new = m_old * scale(0);
            let flat = |adds: &[(String, f64, f64)]| {
                adds.iter().filter(|a| a.0 == "Physical").fold((0.0, 0.0), |s, a| (s.0 + a.1, s.1 + a.2))
            };
            let (fw, fn_) = (flat(&adds_was), flat(&adds_now));
            if let Some((lo, hi)) = list.first_mut() {
                *lo = (*lo / m_old - fw.0 + fn_.0) * m_new;
                *hi = (*hi / m_old - fw.1 + fn_.1) * m_new;
            }
        } else {
            for (_, lo, hi) in adds_was.iter().filter(|a| a.0 == kind) {
                if let Some(r) = list.iter_mut().find(|r| r.0 >= *lo && r.1 >= *hi) {
                    (r.0, r.1) = (r.0 - lo, r.1 - hi);
                }
            }
            list.retain(|r| r.1 > 0.0);
            list.extend(adds_now.iter().filter(|a| a.0 == kind).map(|a| (a.1, a.2)));
        }
        *value = show_ranges(&list);
    }
    out.properties.retain(|(label, value)| !label.ends_with(" Damage") || !value.is_empty());
    // Damage of a type the weapon had none of, after its physical damage.
    if weapon {
        let at = out.properties.iter().position(|(l, _)| l == "Physical Damage").map_or(0, |i| i + 1);
        for (n, (kind, lo, hi)) in adds_now.iter().enumerate() {
            if kind != "Physical" && !seen_types.contains(kind) {
                out.properties.insert(at + n, (format!("{kind} Damage"), show_ranges(&[(*lo, *hi)])));
            }
        }
    }

    // The augment lines, where the old ones were.
    let at = item.mods.iter().position(|m| m.kind == ModKind::Rune).unwrap_or(0);
    out.mods.retain(|m| m.kind != ModKind::Rune);
    let runes = new.into_iter().map(|line| ItemMod {
        kind: ModKind::Rune,
        name: None,
        tier: None,
        tags: None,
        lines: vec![line.clone()],
        ranged: vec![line],
        fractured: false,
        desecrated: false,
        crafted: false,
    });
    let at = at.min(out.mods.len());
    out.mods.splice(at..at, runes);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item::parse_item;

    fn index(name: &str) -> usize {
        all().iter().position(|a| a.name == name).unwrap_or_else(|| panic!("{name} missing"))
    }

    #[test]
    fn effects_follow_the_item() {
        let iron = &all()[index("Iron Rune")];
        assert_eq!(lines_on(iron, "Bows"), ["16% increased Physical Damage"]);
        assert_eq!(lines_on(iron, "Staves"), ["40% increased Spell Damage"]);
        assert_eq!(lines_on(iron, "Helmets"), ["16% increased Armour, Evasion and Energy Shield"]);
        assert!(lines_on(iron, "Rings").is_empty());
        assert!(applies("Crossbow, Bow or Spear", "Crossbows") && !applies("Crossbow, Bow or Spear", "Wands"));
        assert!(applies("Shields and Bucklers", "Bucklers"));
        assert!(applies("Shields", "Targes") && applies("Shields and Bucklers", "Tower Shields"));
        assert!(applies("Armour", "Crest Shields") && !applies("Martial Weapons", "Targes"));
        assert!(applies("Tower Shields", "Tower Shields") && !applies("Tower Shields", "Targes"));
        assert!(applies("Quarterstaff or Spear", "Quarterstaves"));
        // 1.0's groups: Bucklers are shields too ("Parrying Shields"), the others "Other Shields"; "Sword" is both.
        assert!(applies("Shields", "Bucklers") && applies("Parrying Shields", "Bucklers"));
        assert!(!applies("Parrying Shields", "Targes") && applies("Other Shields", "Targes"));
        assert!(!applies("Other Shields", "Bucklers") && applies("Other Shields", "Shields"));
        assert!(
            applies("Sword", "Two Hand Swords") && applies("Sword", "One Hand Swords") && !applies("Sword", "Daggers")
        );
        assert!(applies("Martial Weapon", "Traps") && applies("Traps", "Traps") && !applies("Caster Weapon", "Traps"));
        assert!(choices("Bows").contains(&index("Iron Rune")));
    }

    #[test]
    fn same_stats_add_up() {
        let lines = ["16% increased Physical Damage", "Adds 7 to 11 Fire Damage", "16% increased Physical Damage"];
        assert_eq!(merge(&lines), ["32% increased Physical Damage", "Adds 7 to 11 Fire Damage"]);
        assert_eq!(merge(&["+14% to Fire Resistance", "+10% to Fire Resistance"]), ["+24% to Fire Resistance"]);
    }

    const BOW: &str = "Item Class: Bows
Rarity: Rare
Grim Bane
Expert Shortbow
--------
Quality: +10% (augmented)
Physical Damage: 60-120 (augmented)
Fire Damage: 7-11 (augmented)
Critical Hit Chance: 5.00%
Attacks per Second: 1.20
--------
Requires: Level 55
--------
Sockets: S S
--------
Item Level: 70
--------
16% increased Physical Damage (rune)
Adds 7 to 11 Fire Damage (rune)
--------
34% increased Physical Damage
+15% to Critical Hit Chance
";

    #[test]
    fn finds_the_socketed_augments() {
        let item = parse_item(BOW).unwrap();
        let mut found = guess(&item).unwrap();
        found.sort();
        let mut want = vec![Some(index("Iron Rune")), Some(index("Desert Rune"))];
        want.sort();
        assert_eq!(found, want);
        let mut plain = item.clone();
        plain.mods.retain(|m| m.kind != ModKind::Rune);
        assert_eq!(guess(&plain), Some(vec![None, None]));
    }

    #[test]
    fn other_augments_change_the_damage() {
        let item = parse_item(BOW).unwrap();
        // Two Iron Runes: 16% more increased physical damage, the fire damage gone.
        let iron = index("Iron Rune");
        let two = with_augments(&item, &[Some(iron), Some(iron)]);
        // 60-120 at 100+50+10 → (60/1.6)×1.76 = 66.
        assert_eq!(two.property("Physical Damage"), Some("66-132"));
        assert_eq!(two.property("Fire Damage"), None);
        let runes: Vec<&str> = two
            .mods
            .iter()
            .filter(|m| m.kind == ModKind::Rune)
            .flat_map(|m| m.lines.iter().map(String::as_str))
            .collect();
        assert_eq!(runes, ["32% increased Physical Damage"]);
        // Empty sockets: no rune increase, no fire.
        let empty = with_augments(&item, &[None, None]);
        assert_eq!(empty.property("Physical Damage"), Some("54-108"));
        assert!(empty.mods.iter().all(|m| m.kind != ModKind::Rune));
        // A cold rune adds its own line.
        let cold = with_augments(&item, &[Some(index("Glacial Rune")), None]);
        assert!(cold.property("Cold Damage").is_some());
    }

    #[test]
    fn armour_defences_scale() {
        let text = "Item Class: Body Armours
Rarity: Rare
Doom Shell
Full Plate
--------
Armour: 520 (augmented)
--------
Sockets: S
--------
Item Level: 80
--------
16% increased Armour, Evasion and Energy Shield (rune)
--------
44% increased Armour
";
        let item = parse_item(text).unwrap();
        assert_eq!(guess(&item), Some(vec![Some(index("Iron Rune"))]));
        let none = with_augments(&item, &[None]);
        // 520 × 144/160.
        assert_eq!(none.property("Armour"), Some("468"));
    }
}
