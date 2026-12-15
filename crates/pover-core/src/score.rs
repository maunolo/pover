//! A score per modifier of a price check: how much the line usually drives an item's price, from 0 to 10.
//!
//! It multiplies two parts, both shown with the score:
//! - the stat's weight on this kind of item (movement speed on boots, levels of skills on weapons, life on armour
//!   and jewellery, light radius almost nowhere), from a hand-made table;
//! - how good the roll is: its tier first (tier 1 is the best), then where the value sits in the tier's range.
//!
//! A rough guide to pick lines with, not a measure of the market. Lines already counted in DPS or defences,
//! augments (they can be replaced), implicits and totals have no score.

use std::sync::LazyLock;

use regex::Regex;

use crate::trade::{Filter, FilterGroup};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LineScore {
    /// 0 to 10, one decimal.
    pub value: f64,
    /// The stat's weight on this kind of item, 0 to 1.
    pub weight: f64,
    /// How good the roll is, 0 to 1.
    pub roll: f64,
}

impl LineScore {
    /// "weight 0.9 × roll 0.85".
    pub fn explain(&self) -> String {
        format!("weight {:.2} × roll {:.2}", self.weight, self.roll)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Weapon,
    Caster,
    Armour,
    Boots,
    Jewellery,
    Other,
}

fn kind_of(item_class: &str) -> Kind {
    let c = item_class.to_lowercase();
    if c == "boots" {
        return Kind::Boots;
    }
    const CASTER: [&str; 4] = ["wand", "staves", "sceptre", "foci"];
    const WEAPON: [&str; 10] =
        ["bow", "crossbow", "mace", "sword", "axe", "spear", "quarterstaves", "dagger", "talisman", "trap"];
    const ARMOUR: [&str; 6] = ["helmet", "body armour", "glove", "shield", "buckler", "targe"];
    const JEWELLERY: [&str; 3] = ["amulet", "ring", "belt"];
    if CASTER.iter().any(|k| c.contains(k)) {
        Kind::Caster
    } else if WEAPON.iter().any(|k| c.contains(k)) {
        Kind::Weapon
    } else if ARMOUR.iter().any(|k| c.contains(k)) {
        Kind::Armour
    } else if JEWELLERY.iter().any(|k| c.contains(k)) {
        Kind::Jewellery
    } else {
        Kind::Other
    }
}

/// The stat's weight on this kind of item.
fn weight(text: &str, kind: Kind) -> f64 {
    let t = text.to_lowercase();
    let has = |k: &str| t.contains(k);
    let offence = matches!(kind, Kind::Weapon | Kind::Caster);
    if has("to level of all") {
        return if offence || kind == Kind::Jewellery { 1.0 } else { 0.8 };
    }
    if has("movement speed") {
        return if kind == Kind::Boots { 1.0 } else { 0.5 };
    }
    if has("spirit") {
        return 0.9;
    }
    if has("as extra") {
        return 0.8;
    }
    if has("spell damage") {
        return if kind == Kind::Caster { 0.85 } else { 0.5 };
    }
    if has("maximum life") {
        return if offence { 0.4 } else { 0.8 };
    }
    if has("energy shield") {
        return if offence { 0.3 } else { 0.65 };
    }
    if has("critical damage bonus") || has("critical hit chance") || has("critical spell") {
        return 0.6;
    }
    if has("cast speed") {
        return if kind == Kind::Caster { 0.7 } else { 0.5 };
    }
    if has("attack speed") {
        return 0.6;
    }
    if has("all elemental resistances") {
        return 0.7;
    }
    if has("chaos resistance") {
        return 0.6;
    }
    if has("resistance") {
        return 0.5;
    }
    if has("rarity of items") {
        return 0.55;
    }
    if has("damage") && offence {
        return 0.6;
    }
    if has("all attributes") {
        return 0.4;
    }
    if has("strength") || has("dexterity") || has("intelligence") {
        return 0.3;
    }
    if has("light radius") {
        return 0.05;
    }
    if has("accuracy") || has("stun") || has("thorns") || has("mana") || has("leech") || has("regenerat") {
        return 0.25;
    }
    0.35
}

/// Tier 1 is the best; past tier 5 the roll is worth little more than the stat's presence.
fn tier_factor(tier: Option<u32>) -> f64 {
    match tier {
        Some(1) => 1.0,
        Some(2) => 0.85,
        Some(3) => 0.72,
        Some(4) => 0.6,
        Some(5) => 0.5,
        Some(t) => (0.5 - 0.06 * (t as f64 - 5.0)).max(0.2),
        None => 0.6,
    }
}

/// Where the rolls sit in their ranges ("331(310-358)"), 0 to 1, averaged; 0.5 without ranges.
fn roll_position(text: &str) -> f64 {
    static ROLL: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"([+-]?\d+(?:\.\d+)?)\(([+-]?\d+(?:\.\d+)?)[-–]([+-]?\d+(?:\.\d+)?)\)").unwrap());
    let spots: Vec<f64> = ROLL
        .captures_iter(text)
        .filter_map(|c| {
            let (v, lo, hi) = (c[1].parse::<f64>().ok()?, c[2].parse::<f64>().ok()?, c[3].parse::<f64>().ok()?);
            (hi > lo).then(|| ((v - lo) / (hi - lo)).clamp(0.0, 1.0))
        })
        .collect();
    if spots.is_empty() { 0.5 } else { spots.iter().sum::<f64>() / spots.len() as f64 }
}

/// The score of one line, or None for lines without one.
pub fn line_score(f: &Filter, item_class: &str) -> Option<LineScore> {
    if f.covered_by.is_some() || !f.searchable() {
        return None;
    }
    if !matches!(
        f.group,
        FilterGroup::Explicit | FilterGroup::Crafted | FilterGroup::Fractured | FilterGroup::Desecrated
    ) {
        return None;
    }
    let weight = weight(&f.label, kind_of(item_class));
    let roll = tier_factor(f.tier) * (0.8 + 0.2 * roll_position(&f.text));
    let value = (10.0 * weight * roll * 10.0).round() / 10.0;
    Some(LineScore { value, weight, roll })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weights_follow_the_item() {
        assert_eq!(weight("#% increased Movement Speed", Kind::Boots), 1.0);
        assert_eq!(weight("#% increased Movement Speed", Kind::Armour), 0.5);
        assert_eq!(weight("+# to Level of all Attack Skills", kind_of("Crossbows")), 1.0);
        assert_eq!(weight("+# to maximum Life", kind_of("Body Armours")), 0.8);
        assert_eq!(weight("+# to maximum Life", kind_of("Bows")), 0.4);
        assert_eq!(weight("#% increased Spell Damage", kind_of("Wands")), 0.85);
        assert_eq!(weight("+# to Light Radius", kind_of("Rings")), 0.05);
        assert_eq!(kind_of("Two Hand Maces"), Kind::Weapon);
        assert_eq!(kind_of("Foci"), Kind::Caster);
        assert_eq!(kind_of("Targes"), Kind::Armour);
        assert_eq!(kind_of("Tower Shields"), Kind::Armour);
    }

    #[test]
    fn rolls_count_tier_then_range() {
        assert_eq!(roll_position("Adds 8(1-19) to 19(1-19) Lightning Damage"), (7.0 / 18.0 + 1.0) / 2.0);
        assert_eq!(roll_position("+3 to Level of all Attack Skills"), 0.5);
        assert!(tier_factor(Some(1)) > tier_factor(Some(2)));
        assert_eq!(tier_factor(Some(12)), 0.2);
    }
}
