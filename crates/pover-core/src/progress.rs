//! Progress inside an area, read from the log.
//!
//! The game does not log quests, waypoints or most boss kills. It does log every permanent bonus the character
//! receives ("Hero has received +10% to [Resistances|Cold Resistance].", or "You have received ..." in older
//! versions) and the dying words of a few bosses. A bonus that drops from a boss also proves the boss is dead.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::data::{BonusCategory, CAMPAIGN_ACTS, CampaignBonus, GameData};
use crate::rewards::bonus_step;

/// How a permanent bonus shows up in the log.
struct BonusRule {
    /// The bonus in the data: its area and category.
    area: &'static str,
    cat: BonusCategory,
    /// Regex on the received text without the game's markup ("+10% to Cold Resistance").
    log: &'static str,
    /// Receiving it means the objective of its step is done (it drops from the step's boss).
    completes: bool,
}

const PASSIVE_BOOK: &str = r"^(\d+|a) Passive Skill Points?$";

const RULES: &[BonusRule] = &[
    // Act 1
    BonusRule { area: "g1_2", cat: BonusCategory::Resist, log: r"^\+10% to Cold Resistance$", completes: true },
    BonusRule { area: "g1_11", cat: BonusCategory::Passive, log: PASSIVE_BOOK, completes: true },
    BonusRule { area: "g1_12", cat: BonusCategory::Spirit, log: r"^\+30 to Spirit$", completes: true },
    BonusRule { area: "g1_13_1", cat: BonusCategory::Passive, log: PASSIVE_BOOK, completes: false },
    // Candlemass is on the way to Count Geonor, who ends the step.
    BonusRule { area: "g1_15", cat: BonusCategory::Vitals, log: r"^\+20 to maximum Life$", completes: false },
    // Act 2
    BonusRule { area: "g2_4_1", cat: BonusCategory::Passive, log: PASSIVE_BOOK, completes: true },
    BonusRule { area: "g2_6", cat: BonusCategory::Choice, log: r"Charm", completes: true },
    BonusRule { area: "g2_8", cat: BonusCategory::Passive, log: PASSIVE_BOOK, completes: false },
    // A shrine next to Tor Gul, not Tor Gul himself.
    BonusRule { area: "g2_9_2", cat: BonusCategory::Resist, log: r"^\+10% to Lightning Resistance$", completes: false },
    // Act 3
    BonusRule { area: "g3_3", cat: BonusCategory::Passive, log: PASSIVE_BOOK, completes: true },
    BonusRule {
        area: "g3_4",
        cat: BonusCategory::Choice,
        log: r"Mana Regeneration Rate|Elemental Ailment Threshold|Stun Threshold|^\+\d+ to all Attributes$",
        completes: false,
    },
    BonusRule { area: "g3_6_1", cat: BonusCategory::Resist, log: r"^\+10% to Fire Resistance$", completes: true },
    BonusRule { area: "g3_7", cat: BonusCategory::Spirit, log: r"^\+30 to Spirit$", completes: false },
    BonusRule { area: "g3_16", cat: BonusCategory::Passive, log: PASSIVE_BOOK, completes: false },
    // Act 4
    BonusRule { area: "g4_2_2", cat: BonusCategory::Passive, log: PASSIVE_BOOK, completes: true },
    BonusRule { area: "g4_4_1", cat: BonusCategory::Vitals, log: r"^5% increased maximum Mana$", completes: false },
    // Tattoos.
    BonusRule {
        area: "g4_4_2",
        cat: BonusCategory::Choice,
        log: r"^\+5 to (Strength|Dexterity|Intelligence)$|^\+5% to (Fire|Cold|Lightning) Resistance$",
        completes: false,
    },
    BonusRule { area: "g4_4_2", cat: BonusCategory::Passive, log: PASSIVE_BOOK, completes: true },
    BonusRule { area: "g4_5_1", cat: BonusCategory::Choice, log: r"Recovery from Flasks", completes: false },
    BonusRule {
        area: "g4_3_1",
        cat: BonusCategory::Choice,
        log: r"increased Global (Armour|Defences)",
        completes: false,
    },
    // Act 5: none finishes a step (handed in at The Hideaway, or on an optional). 1.0 logs only the books; the
    // others are ticked by hand until it logs them too.
    BonusRule { area: "g5_3_1", cat: BonusCategory::Vitals, log: r"^5% increased maximum Life$", completes: false },
    // Handed in at The Hideaway.
    BonusRule { area: "g5_6", cat: BonusCategory::Passive, log: PASSIVE_BOOK, completes: false },
    BonusRule { area: "g5_8_2", cat: BonusCategory::Spirit, log: r"^\+40 to Spirit$", completes: false },
    BonusRule { area: "g5_4", cat: BonusCategory::Passive, log: PASSIVE_BOOK, completes: false },
    // Act 6
    // Dropped by Oriana in her dream, like Mighty Silverfist's.
    BonusRule { area: "g6_5", cat: BonusCategory::Passive, log: PASSIVE_BOOK, completes: true },
    // The Beast's: handed in by Doryani at the endgame town.
    BonusRule { area: "g6_6_2", cat: BonusCategory::Passive, log: PASSIVE_BOOK, completes: false },
];

static RULE_RES: LazyLock<Vec<Regex>> = LazyLock::new(|| RULES.iter().map(|r| Regex::new(r.log).unwrap()).collect());

/// Dying words of campaign bosses that give no bonus, with the step they finish. Each was the boss's last line
/// in every fight found in real logs.
const DEATH_LINES: &[(&str, &str, &str)] = &[
    ("Count Geonor", "After! All! I've! Given! You!", "a1-23"),
    ("Jamanra, the Abomination", "You have accomplished... nothing.", "a2-24"),
    ("Queen of Filth", "I would have preferred to eat you alive", "a3-14"),
];

fn rule_of(b: &CampaignBonus) -> Option<usize> {
    RULES.iter().position(|r| Some(r.area) == b.area.as_deref() && r.cat == b.cat)
}

/// Key of a bonus in the saved checks: its area and category ("bonus:g1_2:resist").
pub fn bonus_key(b: &CampaignBonus) -> String {
    format!("bonus:{}:{:?}", b.area.as_deref().unwrap_or(&b.place), b.cat).to_lowercase()
}

/// Key of a step's optional in the saved checks.
pub fn optional_key(step_id: &str, index: usize) -> String {
    format!("opt:{step_id}:{index}")
}

/// Received text without the game's markup: "+10% to [Resistances|Cold Resistance]." → "+10% to Cold Resistance".
pub fn clean_received(text: &str) -> String {
    static MARKUP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[(?:[^\]|]*\|)?([^\]|]*)\]").unwrap());
    MARKUP.replace_all(text.trim().trim_end_matches('.'), "$1").trim().to_string()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BonusHit {
    /// Index into `GameData::bonuses`.
    pub index: usize,
    /// The objective of the bonus's step is done.
    pub completes: bool,
}

/// Where a received line came from and what the guide shows, to tell apart bonuses with the same text.
#[derive(Debug, Clone, Copy, Default)]
pub struct Context<'a> {
    /// Act the bonus belongs to: the act of the area it was received in, or the act being played.
    pub act: u32,
    /// Area it was received in.
    pub area: Option<&'a str>,
    /// Current guide step.
    pub step: Option<&'a str>,
}

/// The campaign bonus a received line is about. Bonuses can share a text (most acts have several books of
/// passive points). In order: the bonus of the area it was received in, the bonus of the current guide step,
/// the first one not checked yet.
pub fn match_bonus(data: &GameData, ctx: Context<'_>, text: &str, checked: impl Fn(&str) -> bool) -> Option<BonusHit> {
    let Context { act, area, step } = ctx;
    if !(1..=CAMPAIGN_ACTS).contains(&act) {
        return None;
    }
    let text = clean_received(text);
    let found: Vec<BonusHit> = data
        .bonuses
        .iter()
        .enumerate()
        .filter(|(_, b)| b.act == act)
        .filter_map(|(index, b)| {
            let r = rule_of(b)?;
            RULE_RES[r].is_match(&text).then_some(BonusHit { index, completes: RULES[r].completes })
        })
        .collect();
    found
        .iter()
        .find(|h| area.is_some() && data.bonuses[h.index].area.as_deref() == area)
        .or_else(|| {
            found
                .iter()
                .find(|h| step.is_some() && bonus_step(data, &data.bonuses[h.index]).map(|s| s.id.as_str()) == step)
        })
        .or_else(|| found.iter().find(|h| !checked(&bonus_key(&data.bonuses[h.index]))))
        .or(found.first())
        .copied()
}

/// Optionals a received bonus proves done: those in the bonus's own area (Ignagduk's +30 Spirit, the Venom
/// Crypts' potion). Returns their keys for the saved checks.
pub fn optionals_done_by(data: &GameData, bonus: &CampaignBonus) -> Vec<String> {
    let Some(area) = bonus.area.as_deref() else { return Vec::new() };
    data.steps
        .iter()
        .flat_map(|s| s.optionals.iter().enumerate().map(move |(i, o)| (s, i, o)))
        .filter(|(_, _, o)| o.area.as_deref() == Some(area))
        .map(|(s, i, _)| optional_key(&s.id, i))
        .collect()
}

/// Step finished by a boss's dying words.
pub fn boss_defeated(speaker: &str, text: &str) -> Option<&'static str> {
    let text = text.trim().to_lowercase();
    DEATH_LINES.iter().find(|(s, t, _)| speaker == *s && text.starts_with(&t.to_lowercase())).map(|d| d.2)
}

/// Whether a speaker is a boss with known dying words (the log reader only reports their lines).
pub fn is_tracked_speaker(speaker: &str) -> bool {
    DEATH_LINES.iter().any(|(s, _, _)| *s == speaker)
}

/// What is ticked on the guide, per character: bonuses received and optionals done.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Checks(BTreeMap<String, BTreeSet<String>>);

impl Checks {
    fn who(character: &str) -> String {
        character.trim().to_lowercase()
    }

    pub fn is_checked(&self, character: &str, key: &str) -> bool {
        self.0.get(&Self::who(character)).is_some_and(|s| s.contains(key))
    }

    /// Returns whether anything changed.
    pub fn set(&mut self, character: &str, key: &str, on: bool) -> bool {
        let who = Self::who(character);
        if on {
            self.0.entry(who).or_default().insert(key.to_string())
        } else {
            let changed = self.0.get_mut(&who).is_some_and(|s| s.remove(key));
            if self.0.get(&who).is_some_and(BTreeSet::is_empty) {
                self.0.remove(&who);
            }
            changed
        }
    }

    pub fn toggle(&mut self, character: &str, key: &str) {
        let on = !self.is_checked(character, key);
        self.set(character, key, on);
    }

    /// New run for this character: nothing ticked.
    pub fn clear(&mut self, character: &str) {
        self.0.remove(&Self::who(character));
    }

    /// Every (character, key) ticked.
    pub fn pairs(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0.iter().flat_map(|(who, keys)| keys.iter().map(move |k| (who.as_str(), k.as_str())))
    }

    pub fn from_pairs(pairs: impl IntoIterator<Item = (String, String)>) -> Self {
        let mut checks = Self::default();
        for (who, key) in pairs {
            checks.set(&who, &key, true);
        }
        checks
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_rule_names_one_bonus() {
        let d = GameData::load();
        for r in RULES {
            let n = d.bonuses.iter().filter(|b| b.area.as_deref() == Some(r.area) && b.cat == r.cat).count();
            assert_eq!(n, 1, "rule for {} {:?}", r.area, r.cat);
        }
        let keys: BTreeSet<String> = d.bonuses.iter().map(bonus_key).collect();
        assert_eq!(keys.len(), d.bonuses.len(), "bonus keys are unique");
        for (_, _, step) in DEATH_LINES {
            assert!(d.steps.iter().any(|s| s.id == *step), "{step}");
        }
    }

    #[test]
    fn bonuses_that_complete_belong_to_a_boss_step() {
        let d = GameData::load();
        for b in &d.bonuses {
            if let Some(r) = rule_of(b)
                && RULES[r].completes
            {
                let step = bonus_step(&d, b).unwrap();
                assert_eq!(step.area, b.area.clone().unwrap(), "{} is not on its step's area", b.title);
            }
        }
    }

    #[test]
    fn cleans_markup() {
        assert_eq!(clean_received("+10% to [Resistances|Cold Resistance]."), "+10% to Cold Resistance");
        assert_eq!(clean_received("+1 [Charm] Slot."), "+1 Charm Slot");
        assert_eq!(
            clean_received("30% increased Global [Armour], [Evasion] and [EnergyShield|Energy Shield]."),
            "30% increased Global Armour, Evasion and Energy Shield"
        );
    }

    fn at(act: u32, area: Option<&str>) -> Context<'_> {
        Context { act, area, step: None }
    }

    #[test]
    fn matches_received_lines_to_bonuses() {
        let d = GameData::load();
        let none = |_: &str| false;
        let hit = match_bonus(&d, at(1, Some("g1_2")), "+10% to [Resistances|Cold Resistance].", none).unwrap();
        assert_eq!(d.bonuses[hit.index].title, "+10% Cold Resistance");
        assert!(hit.completes);
        // Used later in town: still Beira's.
        let hit = match_bonus(&d, at(1, Some("g1_town")), "+10% to [Resistances|Cold Resistance].", none).unwrap();
        assert_eq!(d.bonuses[hit.index].area.as_deref(), Some("g1_2"));
        // Two books in act 1: the area decides, then the first one not ticked.
        let crowbell = match_bonus(&d, at(1, Some("g1_11")), "2 Passive Skill Points.", none).unwrap();
        assert_eq!(d.bonuses[crowbell.index].area.as_deref(), Some("g1_11"));
        let key = bonus_key(&d.bonuses[crowbell.index]);
        let lute = match_bonus(&d, at(1, Some("g1_town")), "2 Passive Skill Points.", |k| k == key).unwrap();
        assert_eq!(d.bonuses[lute.index].area.as_deref(), Some("g1_13_1"));
        assert!(!lute.completes);
        // Not campaign bonuses.
        assert_eq!(match_bonus(&d, at(1, Some("g1_town")), "2 Weapon Set Passive Skill Points.", none), None);
        assert_eq!(match_bonus(&d, at(8, Some("mapbluff")), "2 Passive Skill Points.", none), None);
        // A bonus of another act does not count.
        assert_eq!(match_bonus(&d, at(2, Some("g2_town")), "+10% to [Resistances|Cold Resistance].", none), None);
        let charm = match_bonus(&d, at(2, Some("g2_6")), "+1 [Charm] Slot.", none).unwrap();
        assert_eq!(d.bonuses[charm.index].area.as_deref(), Some("g2_6"));
        // A book used in town while the guide is on Halls of the Dead: that step's book, not Journey's End's.
        let ctx = Context { act: 4, area: Some("g4_town"), step: Some("a4-17") };
        let yama = match_bonus(&d, ctx, "2 Passive Skill Points.", none).unwrap();
        assert_eq!(d.bonuses[yama.index].area.as_deref(), Some("g4_4_2"));
    }

    #[test]
    fn books_of_acts_five_and_six() {
        // Where 1.0 logged them: The Hideaway (The Grand Arena's), Den of Pleasure, Oriana's Dream and the endgame
        // town (The Beast's).
        let d = GameData::load();
        let none = |_: &str| false;
        let book = "2 Passive Skill Points.";
        let area_of = |h: Option<BonusHit>| d.bonuses[h.unwrap().index].area.as_deref();
        assert_eq!(area_of(match_bonus(&d, at(5, Some("g5_town")), book, none)), Some("g5_6"));
        assert_eq!(area_of(match_bonus(&d, at(5, Some("g5_4")), book, none)), Some("g5_4"));
        assert_eq!(area_of(match_bonus(&d, at(6, Some("g6_5")), book, none)), Some("g6_5"));
        // Oriana's drops in her dream and finishes her step; the others are handed in elsewhere.
        assert!(match_bonus(&d, at(6, Some("g6_5")), book, none).unwrap().completes);
        assert!(!match_bonus(&d, at(5, Some("g5_4")), book, none).unwrap().completes);
        let oriana = bonus_key(&d.bonuses[match_bonus(&d, at(6, Some("g6_5")), book, none).unwrap().index]);
        let beast = match_bonus(&d, at(6, Some("g_endgame_town")), book, |k| k == oriana);
        assert_eq!(area_of(beast), Some("g6_6_2"));
        assert!(!beast.unwrap().completes);
    }

    #[test]
    fn bonuses_tick_their_optionals() {
        let d = GameData::load();
        let none = |_: &str| false;
        let spirit = match_bonus(&d, at(3, Some("g3_7")), "+30 to [Spirit].", none).unwrap();
        assert_eq!(optionals_done_by(&d, &d.bonuses[spirit.index]), vec![optional_key("a3-12", 0)]);
        let potion = match_bonus(&d, at(3, Some("g3_town")), "25% increased [Stun] Threshold.", none).unwrap();
        assert_eq!(optionals_done_by(&d, &d.bonuses[potion.index]), vec![optional_key("a3-03", 0)]);
        // Act 1's spirit is not an optional.
        let spirit1 = match_bonus(&d, at(1, Some("g1_12")), "+30 to [Spirit].", none).unwrap();
        assert!(optionals_done_by(&d, &d.bonuses[spirit1.index]).is_empty());
    }

    #[test]
    fn dying_words() {
        assert_eq!(boss_defeated("Count Geonor", "After! All! I've! Given! You!"), Some("a1-23"));
        assert_eq!(
            boss_defeated(
                "Jamanra, the Abomination",
                "You have accomplished... Nothing. Oriana will prevail... And the Faridun will rule!"
            ),
            Some("a2-24")
        );
        assert_eq!(boss_defeated("Count Geonor", "Easy prey!"), None);
        assert!(is_tracked_speaker("Queen of Filth"));
        assert!(!is_tracked_speaker("Renly"));
    }

    #[test]
    fn checks_are_per_character() {
        let mut c = Checks::default();
        assert!(c.set("Hero", "k", true));
        assert!(!c.set("hero", "k", true));
        assert!(c.is_checked("HERO", "k"));
        assert!(!c.is_checked("Other", "k"));
        c.toggle("Hero", "k");
        assert!(!c.is_checked("Hero", "k"));
        assert_eq!(c, Checks::default());
    }
}
