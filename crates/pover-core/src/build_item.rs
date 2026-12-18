//! An item a build wears, read into the Crafting page's model so the Build page can change it by hand (as on the
//! Crafting page), and the change written back for Path of Building.

use crate::augment;
use crate::craft::{BuildLine, CraftItem, CraftMod, PREFIX, Rarity, SUFFIX};
use crate::pob::{ExplicitLine, ItemEdit, WornItem};
use crate::tr;

/// An item worn, as the hand editor has it.
#[derive(Debug, Clone)]
pub struct BuildItem {
    /// PoB's slot name.
    pub slot: String,
    /// The item's name, as the build has it.
    pub name: String,
    /// Base, rarity, item level, quality, sockets with their augments, and the explicit lines read as modifiers.
    pub craft: CraftItem,
    /// The explicit lines no modifier of the pool reads: kept as they are, after the modifiers.
    pub others: Vec<ExplicitLine>,
    /// PoB's name of the augment in each socket ("" for none), for those Pover doesn't know.
    pub runes: Vec<String>,
    /// A unique: only its quality and sockets change.
    pub unique: bool,
}

/// PoB's rarity of the simulator's.
fn pob_rarity(r: Rarity) -> &'static str {
    match r {
        Rarity::Normal => "NORMAL",
        Rarity::Magic => "MAGIC",
        Rarity::Rare => "RARE",
    }
}

impl BuildItem {
    /// Whether [`BuildItem::read`] reads the item: Pover has its base's modifiers and knows its rarity.
    pub fn can_read(worn: &WornItem) -> bool {
        let known = matches!(worn.rarity.as_deref(), Some("NORMAL" | "MAGIC" | "RARE" | "UNIQUE"));
        known
            && worn
                .base
                .as_deref()
                .is_some_and(|b| crate::craft::data().kinds.iter().any(|k| k.bases.iter().any(|x| x == b)))
    }

    /// Reads an item worn. `None` when Pover has no modifier pool for its base (most uniques' bases have one).
    pub fn read(worn: &WornItem) -> Option<BuildItem> {
        let base = worn.base.as_deref()?;
        let (rarity, unique) = match worn.rarity.as_deref()? {
            "NORMAL" => (Rarity::Normal, false),
            "MAGIC" => (Rarity::Magic, false),
            "RARE" => (Rarity::Rare, false),
            "UNIQUE" => (Rarity::Rare, true),
            _ => return None,
        };
        let explicit: Vec<&crate::pob::ItemLine> = worn.lines.iter().filter(|l| l.explicit).collect();
        let lines: Vec<BuildLine> = explicit
            .iter()
            .map(|l| BuildLine {
                text: l.text.clone(),
                affix: match l.affix.as_deref() {
                    Some("prefix") => Some(PREFIX),
                    Some("suffix") => Some(SUFFIX),
                    _ => None,
                },
                fractured: l.kind == "fractured",
                desecrated: l.kind == "desecrated",
                crafted: l.kind == "crafted",
            })
            .collect();
        let ilvl = worn.item_level.unwrap_or(1);
        // A unique's lines aren't the pool's: none read.
        let (mut craft, unread) = if unique {
            let (craft, _) = CraftItem::from_lines(base, ilvl, rarity, &[])?;
            (craft, (0..lines.len()).collect())
        } else {
            CraftItem::from_lines(base, ilvl, rarity, &lines)?
        };
        craft.corrupted = worn.corrupted;
        craft.item_quality = worn.quality.unwrap_or(0);
        let count = worn.sockets.unwrap_or(0) as usize;
        let mut runes = worn.runes.clone();
        runes.resize(count, String::new());
        let all = augment::all();
        craft.sockets = runes.iter().map(|name| all.iter().position(|a| !name.is_empty() && a.name == *name)).collect();
        let others = unread
            .into_iter()
            .map(|i| ExplicitLine {
                text: lines[i].text.clone(),
                fractured: lines[i].fractured,
                desecrated: lines[i].desecrated,
                crafted: lines[i].crafted,
            })
            .collect();
        let name = worn.name.clone().unwrap_or_else(|| base.to_string());
        Some(BuildItem { slot: worn.slot.clone(), name, craft, others, runes, unique })
    }

    /// The explicit lines of `craft`'s modifiers, then the lines kept as they are (but `drop`, an index into
    /// `others`).
    fn explicits(&self, craft: &CraftItem, drop: Option<usize>) -> Vec<ExplicitLine> {
        let mods = craft.mods.iter().filter(|m| m.def.is_some() && m.unrevealed.is_none() && m.mark.is_none());
        let mut out: Vec<ExplicitLine> = mods
            .flat_map(|m: &CraftMod| {
                let crafted = m.def().is_some_and(|d| d.essence);
                craft.lines_of(m).into_iter().map(move |text| ExplicitLine {
                    text,
                    fractured: m.fractured,
                    desecrated: m.desecrated,
                    crafted,
                })
            })
            .collect();
        out.extend(self.others.iter().enumerate().filter(|&(i, _)| Some(i) != drop).map(|(_, l)| l.clone()));
        out
    }

    /// The change that makes the item `new` (this item's `craft` changed by hand): only what changed.
    pub fn edit(&self, new: &CraftItem) -> ItemEdit {
        let old = &self.craft;
        let mut edit = ItemEdit { slot: self.slot.clone(), ..Default::default() };
        if !self.unique && (old.mods != new.mods || old.rarity != new.rarity) {
            edit.explicits = Some(self.explicits(new, None));
        }
        if old.rarity != new.rarity && !self.unique {
            edit.rarity = Some(pob_rarity(new.rarity).into());
        }
        if old.item_quality != new.item_quality {
            edit.quality = Some(new.item_quality);
        }
        if old.sockets != new.sockets {
            let all = augment::all();
            edit.sockets = Some(new.sockets.len() as u32);
            edit.runes = Some(
                new.sockets
                    .iter()
                    .enumerate()
                    .map(|(i, a)| match a {
                        Some(a) => all[*a].name.clone(),
                        // Not changed: an augment Pover doesn't know stays.
                        None if old.sockets.get(i) == Some(&None) => self.runes.get(i).cloned().unwrap_or_default(),
                        None => String::new(),
                    })
                    .collect(),
            );
        }
        edit
    }

    /// The change that takes off the line kept as it is at `at` (an index into `others`).
    pub fn without_other(&self, at: usize) -> ItemEdit {
        ItemEdit {
            slot: self.slot.clone(),
            explicits: Some(self.explicits(&self.craft, Some(at))),
            ..Default::default()
        }
    }
}

/// How the game client writes the words of a label: a modifier's lines, and an augment's name.
pub struct GameWords<'a> {
    pub lines: &'a dyn Fn(&[String]) -> Vec<String>,
    pub name: &'a dyn Fn(&str) -> String,
}

fn same_lines(lines: &[String]) -> Vec<String> {
    lines.to_vec()
}

fn same_name(name: &str) -> String {
    name.to_string()
}

impl GameWords<'_> {
    /// As Pover has them (in English).
    pub const AS_THEY_ARE: GameWords<'static> = GameWords { lines: &same_lines, name: &same_name };

    /// A modifier by all its lines ("39% increased Energy Shield / +33 to maximum Mana").
    fn modifier(&self, item: &CraftItem, m: &CraftMod) -> String {
        (self.lines)(&item.lines_of(m)).join(" / ")
    }
}

/// What a change by hand did, for the changes bar ("+86 to maximum Life removed"), in the game client's words.
pub fn change_label(old: &CraftItem, new: &CraftItem, game: &GameWords) -> String {
    if new.mods.len() < old.mods.len() {
        let gone = old.mods.iter().enumerate().find(|&(i, m)| new.mods.get(i) != Some(m));
        if let Some((_, m)) = gone {
            return tr!("{} removed", game.modifier(old, m));
        }
    }
    if new.mods.len() > old.mods.len() {
        let added = new.mods.iter().find(|m| !old.mods.contains(m));
        if let Some(m) = added {
            return tr!("{} added", game.modifier(new, m));
        }
    }
    if let Some((was, now)) = old.mods.iter().zip(&new.mods).find(|(a, b)| a != b) {
        let kind = new.kind();
        let text = game.modifier(new, now);
        return match (was.def, now.def) {
            (Some(a), Some(b)) if a != b => match kind.tier(b) {
                Some((t, _)) => tr!("changed to {} (T{})", text, t),
                None => tr!("changed to {}", text),
            },
            _ if now.fractured && !was.fractured => tr!("{}: {}", text, crate::i18n::game_word("fractured")),
            _ if now.desecrated && !was.desecrated => tr!("{}: {}", text, crate::i18n::game_word("desecrated")),
            _ => tr!("changed to {}", text),
        };
    }
    if old.rarity != new.rarity {
        return crate::i18n::game_word(&new.rarity.name().to_lowercase());
    }
    if old.item_quality != new.item_quality {
        return tr!("{}: {}%", crate::i18n::game_word("quality"), new.item_quality);
    }
    if old.sockets.len() != new.sockets.len() {
        return tr!("{} sockets", new.sockets.len());
    }
    if let Some(a) = new.sockets.iter().zip(&old.sockets).find(|(a, b)| a != b).map(|(a, _)| *a) {
        return match a {
            Some(a) => tr!("{} socketed", (game.name)(&augment::all()[a].name)),
            None => tr!("Socket emptied").to_string(),
        };
    }
    tr!("Changed by hand").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::craft::Rng;
    use crate::pob::ItemLine;

    fn line(text: &str, kind: &str) -> ItemLine {
        ItemLine { text: text.into(), kind: kind.into(), explicit: true, ..Default::default() }
    }

    fn helmet() -> WornItem {
        WornItem {
            slot: "Helmet".into(),
            name: Some("Storm Visor".into()),
            base: Some("Ancestral Tiara".into()),
            rarity: Some("RARE".into()),
            lines: vec![
                ItemLine {
                    text: "16% increased Armour, Evasion and Energy Shield".into(),
                    kind: "rune".into(),
                    ..Default::default()
                },
                line("+66 to maximum Energy Shield", "explicit"),
                line("39% increased Energy Shield", "explicit"),
                line("+30 to maximum Mana", "explicit"),
                line("+38% to Fire Resistance", "fractured"),
                line("+36% to Cold Resistance", "explicit"),
                line("Something Pover doesn't know", "explicit"),
            ],
            active: true,
            item_level: Some(82),
            quality: Some(20),
            sockets: Some(2),
            runes: vec!["Not a known rune".into(), "Iron Rune".into()],
            corrupted: false,
            dps: None,
        }
    }

    #[test]
    fn reads_an_item_worn_and_writes_its_changes() {
        let item = BuildItem::read(&helmet()).expect("a helmet's pool");
        let texts: Vec<Vec<String>> = item.craft.mods.iter().map(|m| item.craft.lines_of(m)).collect();
        assert_eq!(texts.len(), 5, "{texts:?}");
        assert_eq!(texts[0], vec!["+66 to maximum Energy Shield".to_string()]);
        assert!(item.craft.mods[3].fractured, "the fire resistance");
        assert_eq!(item.others.len(), 1);
        assert_eq!(item.others[0].text, "Something Pover doesn't know");
        assert_eq!(item.craft.item_quality, 20);
        assert_eq!(item.craft.sockets.len(), 2);
        assert!(item.craft.sockets[0].is_none() && item.craft.sockets[1].is_some());
        // Nothing changed: nothing to send.
        assert_eq!(item.edit(&item.craft), ItemEdit { slot: "Helmet".into(), ..Default::default() });

        // A modifier removed: every explicit line again, the unknown one kept last.
        let fewer = item.craft.without_mod(2).unwrap();
        let edit = item.edit(&fewer);
        let lines: Vec<&str> = edit.explicits.as_ref().unwrap().iter().map(|l| l.text.as_str()).collect();
        assert_eq!(
            lines,
            vec![
                "+66 to maximum Energy Shield",
                "39% increased Energy Shield",
                "+38% to Fire Resistance",
                "+36% to Cold Resistance",
                "Something Pover doesn't know"
            ]
        );
        assert!(edit.explicits.as_ref().unwrap()[2].fractured);
        assert!(edit.quality.is_none() && edit.runes.is_none());
        assert_eq!(change_label(&item.craft, &fewer, &GameWords::AS_THEY_ARE), "+30 to maximum Mana removed");

        // The second socket emptied: the rune Pover doesn't know stays in the first.
        let emptied = item.craft.with_augment(1, None).unwrap();
        let edit = item.edit(&emptied);
        assert_eq!(edit.runes, Some(vec!["Not a known rune".to_string(), String::new()]));
        assert_eq!(edit.sockets, Some(2));
        assert!(edit.explicits.is_none());

        // Quality.
        let q = item.craft.with_quality(10).unwrap();
        assert_eq!(item.edit(&q).quality, Some(10));

        // The line kept as it is, taken off.
        let edit = item.without_other(0);
        assert_eq!(edit.explicits.unwrap().len(), 5);

        // A modifier added.
        let mut rng = Rng::new(3);
        let pool = item.craft.hand_pool();
        let added =
            pool.iter().find_map(|&id| item.craft.with_mod(id, false, false, &mut rng).ok()).expect("room for one");
        assert!(change_label(&item.craft, &added, &GameWords::AS_THEY_ARE).ends_with(" added"));
    }

    #[test]
    fn a_unique_keeps_its_lines() {
        let mut worn = helmet();
        worn.rarity = Some("UNIQUE".into());
        let item = BuildItem::read(&worn).unwrap();
        assert!(item.unique && item.craft.mods.is_empty());
        assert_eq!(item.others.len(), 6);
        let q = item.craft.with_quality(5).unwrap();
        let edit = item.edit(&q);
        assert_eq!(edit.quality, Some(5));
        assert!(edit.explicits.is_none() && edit.rarity.is_none());
    }

    #[test]
    fn a_hybrid_modifier_reads_as_one() {
        // Within the ranges of one tier of the hybrid (Angel's): one modifier.
        let mut worn = helmet();
        worn.lines = vec![line("39% increased Energy Shield", "explicit"), line("+33 to maximum Mana", "explicit")];
        let item = BuildItem::read(&worn).unwrap();
        assert_eq!(item.craft.mods.len(), 1);
        assert_eq!(item.craft.lines_of(&item.craft.mods[0]).len(), 2);
        assert!(item.others.is_empty());
        // The label names it by both lines.
        let gone = item.craft.without_mod(0).unwrap();
        assert_eq!(
            change_label(&item.craft, &gone, &GameWords::AS_THEY_ARE),
            "39% increased Energy Shield / +33 to maximum Mana removed"
        );
    }

    #[test]
    fn labels_in_the_game_clients_words() {
        let item = BuildItem::read(&helmet()).unwrap();
        let game = GameWords { lines: &|l| l.iter().map(|l| format!("<{l}>")).collect(), name: &|n| format!("[{n}]") };
        let fewer = item.craft.without_mod(0).unwrap();
        assert_eq!(change_label(&item.craft, &fewer, &game), "<+66 to maximum Energy Shield> removed");
        let rune = augment::all().iter().position(|a| a.name == "Iron Rune").unwrap();
        let socketed = item.craft.with_augment(0, Some(rune)).unwrap();
        assert_eq!(change_label(&item.craft, &socketed, &game), "[Iron Rune] socketed");
    }
}
