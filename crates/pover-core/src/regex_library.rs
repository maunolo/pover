//! Ready-made stash and vendor searches (port of Guia do Exilado's library): essentials, and the useful
//! modifiers of each weapon class. The quotes are part of the search text.

use crate::config::SavedSearch;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibraryGroup {
    Essentials,
    Weapons,
}

impl LibraryGroup {
    pub fn label(self) -> &'static str {
        match self {
            Self::Essentials => "Essentials",
            Self::Weapons => "Weapons",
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
}

const ESSENTIALS: [(&str, &str, &str, &str); 9] = [
    ("lib-ms", "Boots with movement speed", "Boots with movement speed.", r#""s: boo" "movement speed""#),
    (
        "lib-res",
        "Elemental resistances",
        "Fire, cold, lightning or all resistances.",
        r#""(fire|cold|lightning) res|all elemental res""#,
    ),
    ("lib-chaosres", "Chaos resistance", "Gear with chaos resistance.", r#""os res""#),
    ("lib-life", "Maximum life", "Gear with maximum life.", r#""to maximum life""#),
    (
        "lib-adds",
        "Adds physical and elemental damage",
        "Adds Physical Damage or Adds Elemental Damage (weapons, rings, gloves).",
        r#""adds.*phy|adds.*(fi|co|li)""#,
    ),
    ("lib-aspd", "Attack speed", "Gear with attack speed.", r#""ck sp""#),
    ("lib-cspd", "Cast speed", "Gear with cast speed.", r#""st sp""#),
    ("lib-gems", "+ level of skills", r#"Any "+# to Level of all ... Skills"."#, r#""^\+.*ills$""#),
    (
        "lib-spellskills",
        "+ level of spell skills",
        r#""+# to Level of all Spell Skills" and per-element spell skills."#,
        r#""^\+.*all sp.*ls$|^\+.*re sp.*ls$|^\+.*ld sp.*ls$|^\+.*ng sp.*ls$|^\+.*os sp.*ls$|^\+.*al sp.*ls$""#,
    ),
];

/// Attack weapons: class name and its item class snippet.
const ATTACK_CLASSES: [(&str, &str, &str); 15] = [
    ("bow", "Bow", "s: bow"),
    ("crossbow", "Crossbow", "s: cr"),
    ("dagger", "Dagger", "s: da"),
    ("sword1", "One Hand Sword", "s: one hand sw"),
    ("sword2", "Two Hand Sword", "s: two hand sw"),
    ("axe1", "One Hand Axe", "s: one hand ax"),
    ("axe2", "Two Hand Axe", "s: two hand ax"),
    ("mace1", "One Hand Mace", "s: one hand m"),
    ("mace2", "Two Hand Mace", "s: two hand m"),
    ("quarterstaff", "Quarterstaff", "s: qua"),
    ("spear", "Spear", "s: spe"),
    ("claw", "Claw", "s: cl"),
    ("flail", "Flail", "s: fl"),
    ("talisman", "Talisman", "s: ta"),
    ("trap", "Trap", "s: tra"),
];
const ATTACK_MODS: &str = r#""adds.*phy|adds.*(fi|co|li)|d phy|ck sp|^\+.*ills$""#;
const ATTACK_DESC: &str = "Added physical and elemental damage, physical damage, attack speed and +level of skills.";

const SPELL_CLASSES: [(&str, &str, &str, &str); 4] = [
    ("wand", "Wand", r#""s: wa" "ell da|st sp|^\+.*ills$""#, "Spell damage, cast speed and +level of skills."),
    ("staff", "Staff", r#""s: st" "ell da|st sp|^\+.*ills$""#, "Spell damage, cast speed and +level of skills."),
    (
        "sceptre",
        "Sceptre",
        r#""s: sc" "o spi|^\+.*ills$|^\+.*ion sk.*ls$""#,
        "Spirit, minion bonuses and +level of skills.",
    ),
    (
        "focus",
        "Focus",
        r#""s: fo" "m ene|ell da|st sp|^\+.*ills$""#,
        "Energy shield, spell damage, cast speed and +level of skills.",
    ),
];

/// Every library search, essentials first.
pub fn entries() -> Vec<LibraryEntry> {
    let mut out: Vec<LibraryEntry> = ESSENTIALS
        .iter()
        .map(|(id, name, desc, text)| LibraryEntry {
            id: id.to_string(),
            group: LibraryGroup::Essentials,
            name: name.to_string(),
            desc: desc.to_string(),
            text: text.to_string(),
        })
        .collect();
    out.extend(ATTACK_CLASSES.iter().map(|(id, name, cls)| LibraryEntry {
        id: format!("lib-w-{id}"),
        group: LibraryGroup::Weapons,
        name: name.to_string(),
        desc: ATTACK_DESC.to_string(),
        text: format!("\"{cls}\" {ATTACK_MODS}"),
    }));
    out.extend(SPELL_CLASSES.iter().map(|(id, name, text, desc)| LibraryEntry {
        id: format!("lib-w-{id}"),
        group: LibraryGroup::Weapons,
        name: name.to_string(),
        desc: desc.to_string(),
        text: text.to_string(),
    }));
    out
}

/// A library search is a favorite when a starred saved search holds its text.
pub fn is_favorite(saved: &[SavedSearch], text: &str) -> bool {
    saved.iter().any(|s| s.fav && s.variants.iter().any(|v| v == text))
}

/// Star of a library search: the first time it becomes a starred saved search ("Library"); after that the star
/// flips every saved search holding the text. Returns true when a saved search was added.
pub fn toggle_favorite(saved: &mut Vec<SavedSearch>, entry: &LibraryEntry) -> bool {
    let holds = |s: &SavedSearch| s.variants.iter().any(|v| *v == entry.text);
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
        assert_eq!(all.len(), 9 + 15 + 4);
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
