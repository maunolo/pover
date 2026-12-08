//! The Build page's inventory: where each of Path of Building's item slots sits, as the game's inventory panel
//! draws it, and each item base's picture and class.
//!
//! Pictures are poe2db's art, from the crafting data (only the bases, their classes and their art are read from it,
//! not its modifier pools), and from poe2db's flask and charm lists.

use std::collections::HashMap;
use std::sync::LazyLock;

use serde::Deserialize;

/// A slot's place in the inventory, in cells of the game's inventory grid.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

const fn at(x: f32, y: f32, w: f32, h: f32) -> Place {
    Place { x, y, w, h }
}

/// The inventory's size, in cells.
pub const WIDTH: f32 = 11.8;
pub const HEIGHT: f32 = 9.25;

/// How a build's panel is drawn.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Layout {
    /// The second weapon set is in use: its weapons take the big slots.
    pub second_set: bool,
    /// Charm 4–6 hold something (up to six charm slots since 1.0): the charms take two rows of three.
    pub two_charm_rows: bool,
}

/// Where the charm rows sit when there are two, between the flasks.
const CHARM_ROWS: [f32; 2] = [7.25, 8.3];

/// The slots the game draws, where it draws them, and whether they show when empty. The weapon set in use is the
/// big pair; the other set's weapons are the small slots beside them.
const SLOTS: &[(&str, Place, bool)] = &[
    ("Weapon 1 Swap", at(0.0, 0.8, 0.9, 1.9), true),
    ("Weapon 1", at(1.0, 0.8, 2.0, 4.0), true),
    ("Ring 3", at(3.45, 2.6, 1.0, 1.0), false),
    ("Ring 1", at(3.45, 3.75, 1.0, 1.0), true),
    ("Helmet", at(4.9, 0.5, 2.0, 2.0), true),
    ("Body Armour", at(4.9, 2.7, 2.0, 3.0), true),
    ("Belt", at(4.9, 5.9, 2.0, 0.8), true),
    ("Amulet", at(7.35, 2.6, 1.0, 1.0), true),
    ("Ring 2", at(7.35, 3.75, 1.0, 1.0), true),
    ("Weapon 2", at(8.8, 0.8, 2.0, 4.0), true),
    ("Weapon 2 Swap", at(10.9, 0.8, 0.9, 1.9), true),
    ("Gloves Jewel Socket 1", at(1.75, 5.7, 0.6, 0.6), false),
    ("Gloves", at(2.45, 5.0, 2.0, 2.0), true),
    ("Boots", at(7.35, 5.0, 2.0, 2.0), true),
    ("Boots Jewel Socket 1", at(9.45, 5.7, 0.6, 0.6), false),
    ("Flask 1", at(3.0, 7.25, 1.0, 2.0), true),
    ("Charm 1", at(4.4, 7.75, 0.95, 0.95), true),
    ("Charm 2", at(5.425, 7.75, 0.95, 0.95), true),
    ("Charm 3", at(6.45, 7.75, 0.95, 0.95), true),
    // Shown when they hold a charm; Charm 1–3 then move up a row (`laid_out`).
    ("Charm 4", at(4.4, CHARM_ROWS[1], 0.95, 0.95), false),
    ("Charm 5", at(5.425, CHARM_ROWS[1], 0.95, 0.95), false),
    ("Charm 6", at(6.45, CHARM_ROWS[1], 0.95, 0.95), false),
    ("Flask 2", at(7.8, 7.25, 1.0, 2.0), true),
];

/// The weapon slot drawn in the place of another: with the second set in use, its weapons take the big slots.
fn drawn_as(slot: &str, second_set: bool) -> &str {
    if !second_set {
        return slot;
    }
    match slot {
        "Weapon 1" => "Weapon 1 Swap",
        "Weapon 1 Swap" => "Weapon 1",
        "Weapon 2" => "Weapon 2 Swap",
        "Weapon 2 Swap" => "Weapon 2",
        other => other,
    }
}

/// A slot's place in this layout: with two charm rows, the first three charms take the upper one.
fn laid_out(slot: &str, p: Place, layout: Layout) -> Place {
    match slot {
        "Charm 1" | "Charm 2" | "Charm 3" if layout.two_charm_rows => Place { y: CHARM_ROWS[0], ..p },
        _ => p,
    }
}

/// Where a slot of PoB is drawn; None for the jewels (in the tree, or in an item's other sockets), drawn in a row
/// below.
pub fn place(slot: &str, layout: Layout) -> Option<Place> {
    let slot = drawn_as(slot, layout.second_set);
    SLOTS.iter().find(|(s, _, _)| *s == slot).map(|(s, p, _)| laid_out(s, *p, layout))
}

/// The slots drawn even when nothing is in them, with the slot of PoB each one shows.
pub fn always(layout: Layout) -> impl Iterator<Item = (&'static str, Place)> {
    SLOTS
        .iter()
        .filter(|(_, _, always)| *always)
        .map(move |(s, p, _)| (drawn_as(s, layout.second_set), laid_out(s, *p, layout)))
}

/// The item class a slot holds, as the trade site and the class icons name it ("Helmets"), for an empty slot or
/// an item whose base Pover doesn't know.
pub fn slot_class(slot: &str) -> Option<&'static str> {
    Some(match slot {
        "Helmet" => "Helmets",
        "Body Armour" => "Body Armours",
        "Gloves" => "Gloves",
        "Boots" => "Boots",
        "Belt" => "Belts",
        "Amulet" => "Amulets",
        "Flask 1" => "Life Flasks",
        "Flask 2" => "Mana Flasks",
        s if s.starts_with("Ring") => "Rings",
        s if s.starts_with("Charm") => "Charms",
        s if s.starts_with("Jewel") || s.contains("Jewel Socket") => "Jewels",
        _ => return None,
    })
}

/// A jewel: in a tree socket ("Jewel 26725") or in an item's own socket ("Gloves Jewel Socket 1").
pub fn is_jewel(slot: &str) -> bool {
    slot.starts_with("Jewel ") || slot.contains(" Jewel Socket ")
}

#[derive(Deserialize)]
struct ArtData {
    kinds: Vec<ArtKind>,
}

#[derive(Deserialize)]
struct ArtKind {
    cls: String,
    bases: Vec<String>,
    #[serde(default)]
    art: Vec<String>,
}

/// Base → (class, art path on poe2db's image server, "" when none).
static BASES: LazyLock<HashMap<String, (String, String)>> = LazyLock::new(|| {
    let data: ArtData = match serde_json::from_str(crate::craft::CRAFT_JSON) {
        Ok(d) => d,
        Err(e) => {
            log::warn!("item bases not read: {e}");
            return HashMap::new();
        }
    };
    let mut out = HashMap::new();
    for kind in data.kinds {
        for (i, base) in kind.bases.into_iter().enumerate() {
            let art = kind.art.get(i).cloned().unwrap_or_default();
            out.entry(base).or_insert_with(|| (kind.cls.clone(), art));
        }
    }
    // The bases the crafting data doesn't have: flasks and charms (`data/base-art.json`, from poe2db's base lists:
    // `tools/gen_base_art.py`).
    let more: HashMap<String, (String, String)> = serde_json::from_str(include_str!("../../../data/base-art.json"))
        .unwrap_or_else(|e| {
            log::warn!("flask and charm pictures not read: {e}");
            HashMap::new()
        });
    for (base, found) in more {
        out.entry(base).or_insert(found);
    }
    out
});

/// A base's picture, as a path on poe2db's image server ("Art/2DItems/Rings/…webp").
pub fn base_art(base: &str) -> Option<&'static str> {
    BASES.get(base).map(|(_, art)| art.as_str()).filter(|a| !a.is_empty())
}

/// A base's item class ("Spears").
pub fn base_class(base: &str) -> Option<&'static str> {
    BASES.get(base).map(|(cls, _)| cls.as_str())
}

/// Unique name → its own picture (`data/unique-art.json`, from poe2db's unique list: `tools/gen_unique_art.py`).
static UNIQUES: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../data/unique-art.json")).unwrap_or_else(|e| {
        log::warn!("unique pictures not read: {e}");
        HashMap::new()
    })
});

/// A unique's own picture, as a path on poe2db's image server ("Art/2DItems/Rings/Uniques/…webp").
pub fn unique_art(name: &str) -> Option<&'static str> {
    UNIQUES.get(name).map(String::as_str)
}

/// Gem name → its icon (`data/gem-art.json`, from poe2db's gem list: `tools/gen_gem_art.py`).
static GEMS: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../data/gem-art.json")).unwrap_or_else(|e| {
        log::warn!("gem pictures not read: {e}");
        HashMap::new()
    })
});

/// A gem's icon (skill, spirit, support or lineage gem, by PoB's name for it), as a path on poe2db's image server.
pub fn gem_art(name: &str) -> Option<&'static str> {
    GEMS.get(name).map(String::as_str)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: Layout = Layout { second_set: false, two_charm_rows: false };
    const TWO: Layout = Layout { second_set: true, two_charm_rows: false };

    #[test]
    fn slots_sit_where_the_game_draws_them() {
        let helmet = place("Helmet", ONE).unwrap();
        let body = place("Body Armour", ONE).unwrap();
        assert_eq!(helmet.x, body.x);
        assert!(helmet.y + helmet.h <= body.y);
        // Jewels are drawn below the inventory; a glove's socket beside the gloves.
        assert_eq!(place("Jewel 26725", ONE), None);
        assert_eq!(place("Helmet Jewel Socket 1", ONE), None);
        assert!(place("Gloves Jewel Socket 1", ONE).is_some());
        // Nothing overlaps, and everything fits, with one row of charms (no Charm 4–6) or two.
        for two_charm_rows in [false, true] {
            let layout = Layout { second_set: false, two_charm_rows };
            let shown = |s: &&str| two_charm_rows || !matches!(*s, "Charm 4" | "Charm 5" | "Charm 6");
            let slots: Vec<(&str, Place)> =
                SLOTS.iter().map(|(s, _, _)| *s).filter(shown).map(|s| (s, place(s, layout).unwrap())).collect();
            for (i, (a, pa)) in slots.iter().enumerate() {
                assert!(pa.x >= 0.0 && pa.y >= 0.0 && pa.x + pa.w <= WIDTH && pa.y + pa.h <= HEIGHT, "{a}");
                for (b, pb) in &slots[i + 1..] {
                    let apart =
                        pa.x + pa.w <= pb.x || pb.x + pb.w <= pa.x || pa.y + pa.h <= pb.y || pb.y + pb.h <= pa.y;
                    assert!(apart, "{a} overlaps {b} ({layout:?})");
                }
            }
        }
    }

    #[test]
    fn six_charms_take_two_rows() {
        let rows = Layout { second_set: false, two_charm_rows: true };
        let (c1, c4) = (place("Charm 1", rows).unwrap(), place("Charm 4", rows).unwrap());
        assert_eq!(c1.x, c4.x);
        assert!(c1.y + c1.h <= c4.y);
        // One row as before when the build has three.
        assert_eq!(place("Charm 1", ONE).unwrap().y, 7.75);
        assert!(!always(ONE).any(|(slot, _)| slot == "Charm 4"));
        assert!(always(rows).any(|(slot, p)| slot == "Charm 2" && p.y == CHARM_ROWS[0]));
    }

    #[test]
    fn the_weapon_set_in_use_is_the_big_one() {
        let big = place("Weapon 1", ONE).unwrap();
        let small = place("Weapon 1 Swap", ONE).unwrap();
        assert!(big.h > small.h);
        assert_eq!(place("Weapon 1 Swap", TWO), Some(big));
        assert_eq!(place("Weapon 1", TWO), Some(small));
        assert!(always(TWO).any(|(slot, p)| slot == "Weapon 2 Swap" && p == place("Weapon 2", ONE).unwrap()));
        assert!(!always(ONE).any(|(slot, _)| slot == "Ring 3" || is_jewel(slot)));
    }

    #[test]
    fn bases_have_pictures_and_classes() {
        assert_eq!(base_class("Emerald"), Some("Jewels"));
        assert!(base_art("Emerald").is_some_and(|a| a.starts_with("Art/2DItems/Jewels/")));
        assert_eq!(base_class("Hunting Spear"), Some("Spears"));
        assert_eq!(base_art("Not A Base"), None);
        assert_eq!(base_class("Ultimate Life Flask"), Some("Life Flasks"));
        assert!(base_art("Ultimate Life Flask").is_some_and(|a| a.starts_with("Art/2DItems/Flasks/")));
        assert!(base_art("Stone Charm").is_some_and(|a| a.starts_with("Art/2DItems/Charms/")));
        assert!(unique_art("The Wicked Quill").is_some_and(|a| a.contains("/Uniques/")));
        assert_eq!(unique_art("Iron Ring"), None);
        assert!(gem_art("Ice Nova").is_some_and(|a| a.to_lowercase().contains("skillicons")));
        assert!(gem_art("Brutality I").is_some_and(|a| a.to_lowercase().contains("/support/")));
        assert_eq!(gem_art("Iron Ring"), None);
        assert_eq!(slot_class("Flask 2"), Some("Mana Flasks"));
        assert_eq!(slot_class("Weapon 1"), None);
        assert!(is_jewel("Gloves Jewel Socket 1") && is_jewel("Jewel 26725") && !is_jewel("Gloves"));
    }
}
