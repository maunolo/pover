//! Ready-made stash and vendor searches (port of Guia do Exilado's library): essentials, and the useful
//! modifiers of each weapon class. The quotes are part of the search text.

use crate::config::SavedSearch;
use crate::tr;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibraryGroup {
    Essentials,
    Weapons,
    OffHand,
}

impl LibraryGroup {
    pub fn label(self) -> &'static str {
        match self {
            Self::Essentials => tr!("Essentials"),
            Self::Weapons => tr!("Weapons"),
            Self::OffHand => tr!("Off-hand"),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LibraryEntry {
    pub id: String,
    pub group: LibraryGroup,
    pub name: String,
    pub desc: String,
    pub text: String,
    /// The item class it looks for, in English ("Bows"), or the stat ("stat-life"): its icon.
    pub class: Option<&'static str>,
}

/// (id, name, description, search) of the essentials; the name and description in Pover's language.
fn essentials() -> [(&'static str, &'static str, &'static str, &'static str); 9] {
    [
        ("lib-ms", tr!("Boots with movement speed"), tr!("Boots with movement speed."), r#""s: boo" "movement speed""#),
        (
            "lib-res",
            tr!("Elemental resistances"),
            tr!("Fire, cold, lightning or all resistances."),
            r#""(fire|cold|lightning) res|all elemental res""#,
        ),
        ("lib-chaosres", tr!("Chaos resistance"), tr!("Gear with chaos resistance."), r#""os res""#),
        ("lib-life", tr!("Maximum life"), tr!("Gear with maximum life."), r#""to maximum life""#),
        (
            "lib-adds",
            tr!("Physical & elemental damage"),
            tr!("Adds Physical Damage or Adds Elemental Damage (weapons, rings, gloves)."),
            r#""adds.*phy|adds.*(fi|co|li)""#,
        ),
        ("lib-aspd", tr!("Attack speed"), tr!("Gear with attack speed."), r#""ck sp""#),
        ("lib-cspd", tr!("Cast speed"), tr!("Gear with cast speed."), r#""st sp""#),
        ("lib-gems", tr!("+ Level of skills"), tr!("Any \"+# to Level of all ... Skills\"."), r#""^\+.*ills$""#),
        (
            "lib-spellskills",
            tr!("+ level of spell skills"),
            tr!("\"+# to Level of all Spell Skills\" and per-element spell skills."),
            r#""^\+.*all sp.*ls$|^\+.*re sp.*ls$|^\+.*ld sp.*ls$|^\+.*ng sp.*ls$|^\+.*os sp.*ls$|^\+.*al sp.*ls$""#,
        ),
    ]
}

/// Attack weapons: class name (the game's, not translated) and its item class snippet.
const ATTACK_CLASSES: [(&str, &str, &str, &str); 11] = [
    ("bow", "Bow", "s: bow", "Bows"),
    ("crossbow", "Crossbow", "s: cr", "Crossbows"),
    ("dagger", "Dagger", "s: da", "Daggers"),
    ("sword1", "One Hand Sword", "s: one hand sw", "One Hand Swords"),
    ("sword2", "Two Hand Sword", "s: two hand sw", "Two Hand Swords"),
    ("mace1", "One Hand Mace", "s: one hand m", "One Hand Maces"),
    ("mace2", "Two Hand Mace", "s: two hand m", "Two Hand Maces"),
    ("quarterstaff", "Quarterstaff", "s: qua", "Quarterstaves"),
    ("spear", "Spear", "s: spe", "Spears"),
    ("talisman", "Talisman", "s: ta", "Talismans"),
    ("trap", "Trap", "s: tra", "Traps"),
];
const ATTACK_MODS: &str = r#""adds.*phy|adds.*(fi|co|li)|d phy|ck sp|^\+.*ills$""#;

/// Spell weapons: (id, class name, search, description).
fn spell_classes() -> [(&'static str, &'static str, &'static str, &'static str); 4] {
    let spells = tr!("Spell damage, cast speed and +level of skills.");
    [
        ("wand", "Wand", r#""s: wa" "ell da|st sp|^\+.*ills$""#, spells),
        ("staff", "Staff", r#""s: st" "ell da|st sp|^\+.*ills$""#, spells),
        (
            "sceptre",
            "Sceptre",
            r#""s: sc" "o spi|^\+.*ills$|^\+.*ion sk.*ls$""#,
            tr!("Spirit, minion bonuses and +level of skills."),
        ),
        (
            "focus",
            "Focus",
            r#""s: fo" "m ene|ell da|st sp|^\+.*ills$""#,
            tr!("Energy shield, spell damage, cast speed and +level of skills."),
        ),
    ]
}

/// Every library search, essentials first.
pub fn entries() -> Vec<LibraryEntry> {
    let attack_desc = tr!("Added physical and elemental damage, physical damage, attack speed and +level of skills.");
    let mut out: Vec<LibraryEntry> = essentials()
        .iter()
        .map(|(id, name, desc, text)| LibraryEntry {
            id: id.to_string(),
            group: LibraryGroup::Essentials,
            name: name.to_string(),
            desc: desc.to_string(),
            text: text.to_string(),
            // What it looks for, as an icon: the boots, or the stat (`stat-` icons of the app).
            class: Some(match *id {
                "lib-ms" => "Boots",
                "lib-res" => "stat-resistances",
                "lib-chaosres" => "stat-chaos",
                "lib-life" => "stat-life",
                "lib-adds" => "stat-damage",
                "lib-aspd" => "stat-attack-speed",
                "lib-cspd" => "stat-cast-speed",
                _ => "stat-skills",
            }),
        })
        .collect();
    out.extend(ATTACK_CLASSES.iter().map(|(id, name, cls, class)| LibraryEntry {
        id: format!("lib-w-{id}"),
        group: LibraryGroup::Weapons,
        name: name.to_string(),
        desc: attack_desc.to_string(),
        text: format!("\"{cls}\" {ATTACK_MODS}"),
        class: Some(class),
    }));
    out.extend(spell_classes().iter().map(|(id, name, text, desc)| LibraryEntry {
        id: format!("lib-w-{id}"),
        group: if *id == "focus" { LibraryGroup::OffHand } else { LibraryGroup::Weapons },
        name: name.to_string(),
        desc: desc.to_string(),
        text: text.to_string(),
        class: Some(match *id {
            "wand" => "Wands",
            "staff" => "Staves",
            "sceptre" => "Sceptres",
            _ => "Foci",
        }),
    }));
    // The other off-hands: what each is worn for.
    let off_hands: [(&str, &str, &str, &str, &'static str); 3] = [
        (
            "quiver",
            "Quiver",
            r#""s: qu" "adds.*phy|adds.*(fi|co|li)|ck sp|^\+.*ills$""#,
            "Quivers",
            tr!("Added damage to attacks, attack speed and +level of projectile skills."),
        ),
        (
            "shield",
            // 1.0 split Shields into Tower Shields, Crest Shields and Targes: none has "s: sh" (the old class) any
            // more, so the search names the three (and the old class, for items from before).
            "Tower & Crest Shields, Targes",
            r#""s: (sh|tow|cre|targ)" "to maximum life|(fire|cold|lightning) res|all elemental res""#,
            "Shields",
            tr!("Maximum life and elemental resistances."),
        ),
        (
            "buckler",
            "Buckler",
            r#""s: bu" "to maximum life|(fire|cold|lightning) res|all elemental res""#,
            "Bucklers",
            tr!("Maximum life and elemental resistances."),
        ),
    ];
    out.extend(off_hands.iter().map(|(id, name, text, class, desc)| LibraryEntry {
        id: format!("lib-w-{id}"),
        group: LibraryGroup::OffHand,
        name: name.to_string(),
        desc: desc.to_string(),
        text: text.to_string(),
        class: Some(class),
    }));
    out
}

/// A library search is a favorite when a starred saved search holds its text.
pub fn is_favorite(saved: &[SavedSearch], text: &str) -> bool {
    saved.iter().any(|s| s.fav && s.variants.iter().any(|v| v == text))
}

/// The library search a saved search holds, if any (for its icon).
pub fn entry_of(search: &SavedSearch) -> Option<LibraryEntry> {
    entries().into_iter().find(|e| search.variants.contains(&e.text))
}

/// Star of a library search: the first time it becomes a starred saved search ("Library"); after that the star
/// flips every saved search holding the text. Returns true when a saved search was added.
pub fn toggle_favorite(saved: &mut Vec<SavedSearch>, entry: &LibraryEntry) -> bool {
    let holds = |s: &SavedSearch| s.variants.contains(&entry.text);
    if !saved.iter().any(holds) {
        saved.insert(
            0,
            SavedSearch {
                name: entry.name.clone(),
                category: "Library".into(),
                variants: vec![entry.text.clone()],
                fav: true,
                ..Default::default()
            },
        );
        return true;
    }
    let fav = !is_favorite(saved, &entry.text);
    for s in saved.iter_mut().filter(|s| holds(s)) {
        s.fav = fav;
    }
    false
}

/// Library searches matching a filter text (name, description or the search itself).
pub fn matches(entry: &LibraryEntry, query: &str) -> bool {
    let q = query.trim().to_lowercase();
    q.is_empty() || [&entry.name, &entry.desc, &entry.text].iter().any(|t| t.to_lowercase().contains(&q))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_has_valid_searches() {
        let all = entries();
        assert_eq!(all.len(), 9 + 11 + 4 + 3);
        let bow = all.iter().find(|e| e.id == "lib-w-bow").unwrap();
        assert_eq!(bow.text, r#""s: bow" "adds.*phy|adds.*(fi|co|li)|d phy|ck sp|^\+.*ills$""#);
        for e in &all {
            assert!(e.text.len() <= 250, "{}", e.id);
            // Every quoted part is a valid regex.
            for part in e.text.split('"').skip(1).step_by(2) {
                regex::Regex::new(part).unwrap_or_else(|err| panic!("{}: {err}", e.id));
            }
        }
        assert!(matches(bow, "BOW") && matches(bow, "attack speed") && !matches(bow, "wand"));
    }

    #[test]
    fn star_adds_then_flips() {
        let mut saved = Vec::new();
        let e = &entries()[0];
        assert!(!is_favorite(&saved, &e.text));
        assert!(toggle_favorite(&mut saved, e));
        assert_eq!(saved.len(), 1);
        assert!(is_favorite(&saved, &e.text));
        assert!(!toggle_favorite(&mut saved, e));
        assert_eq!(saved.len(), 1);
        assert!(!is_favorite(&saved, &e.text));
    }
}
