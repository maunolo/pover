//! Quest rewards and permanent bonuses shown on the HUD.

use std::sync::LazyLock;

use regex::Regex;

use crate::data::{BonusCategory, CampaignBonus, GameData, GuideOptional, Step};
use crate::tr;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RewardIcon {
    SkillGem,
    SupportGem,
    SpiritGem,
    Gold,
    Book,
    Passive,
    Charm,
    Rune,
    Ring,
    Amulet,
    Orb,
    Waystone,
    Flask,
    Potion,
    Relic,
    Tool,
}

impl RewardIcon {
    /// Rewards that matter in the campaign (gold and common items are left out).
    fn important(self) -> bool {
        matches!(
            self,
            Self::SkillGem
                | Self::SupportGem
                | Self::SpiritGem
                | Self::Book
                | Self::Passive
                | Self::Potion
                | Self::Relic
        )
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RewardItem {
    pub icon: RewardIcon,
    /// Short label ("Uncut Skill Gem · lv. 5").
    pub label: String,
    /// Text as written in the data.
    pub title: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StepReward {
    pub from: Option<String>,
    pub items: Vec<RewardItem>,
}

macro_rules! re {
    ($s:expr) => {
        LazyLock::new(|| Regex::new($s).unwrap())
    };
}

static ICONS: LazyLock<Vec<(Regex, RewardIcon)>> = LazyLock::new(|| {
    use RewardIcon::*;
    [
        (r"(?i)support gem", SupportGem),
        (r"(?i)spirit gem", SpiritGem),
        (r"(?i)skill gem|uncut", SkillGem),
        (r"(?i)gold", Gold),
        (r"(?i)book|tome|scroll", Book),
        (r"(?i)passive", Passive),
        (r"(?i)resistance|maximum (life|mana|spirit)|spirit$|attributes?$", Passive),
        (r"(?i)charm", Charm),
        (r"(?i)rune", Rune),
        (r"(?i)ring$", Ring),
        (r"(?i)amulet", Amulet),
        (r"(?i)orb", Orb),
        (r"(?i)waystone", Waystone),
        (r"(?i)flask", Flask),
        (r"(?i)potion|draught", Potion),
        (r"(?i)tattoo|lesson", Relic),
        (r"(?i)weapon", Tool),
        (r"(?i)spikes|verisium|charter|horn", Tool),
    ]
    .into_iter()
    .map(|(s, i)| (Regex::new(s).unwrap(), i))
    .collect()
});

static QTY_PREFIX: LazyLock<Regex> = re!(r"^(\d+)\s+");
static QTY_X: LazyLock<Regex> = re!(r"(?i)\bx(\d+)\b");
static LEVEL: LazyLock<Regex> = re!(r"(?i)Level (\d+)");
static TIER: LazyLock<Regex> = re!(r"(?i)Tier (\d+)");
static STRIP: LazyLock<Regex> = re!(r"(?i)\(Level \d+\)|Level \d+|\(Tier \d+\)|\bx\d+\b");
static SKIP: LazyLock<Regex> = re!(r"(?i)\[(DNT|UNUSED)|respec");

/// "100 Gold, Uncut Skill Gem (Level 5)" → items with an icon and a short label.
pub fn parse_items(items: &str, only_important: bool) -> Vec<RewardItem> {
    items
        .split(',')
        .map(str::trim)
        .filter(|p| !p.is_empty() && !SKIP.is_match(p))
        .map(|part| {
            let qty = QTY_PREFIX.captures(part).or_else(|| QTY_X.captures(part)).map(|c| c[1].to_string());
            let level = LEVEL.captures(part).map(|c| c[1].to_string());
            let tier = TIER.captures(part).map(|c| c[1].to_string());
            let name = STRIP.replace_all(part, "");
            let name = QTY_PREFIX.replace(name.trim(), "").trim().to_string();
            let icon = ICONS.iter().find(|(re, _)| re.is_match(&name)).map_or(RewardIcon::Relic, |(_, i)| *i);
            let mut label = name;
            if let Some(l) = level {
                label += &format!(" · {}", tr!("lv. {}", l));
            }
            if let Some(t) = tier {
                label += &format!(" · T{t}");
            }
            if let Some(q) = qty {
                label = format!("{q} {label}");
            }
            RewardItem { icon, label, title: part.to_string() }
        })
        .filter(|it| !only_important || it.icon.important())
        .collect()
}

/// Reward items already covered by a permanent bonus of each kind (not listed twice on the same step).
fn covered(cat: BonusCategory) -> Option<&'static Regex> {
    static RESIST: LazyLock<Regex> = re!(r"(?i)Resistance");
    static SPIRIT: LazyLock<Regex> = re!(r"(?i)^\+\d+ Spirit$");
    static VITALS: LazyLock<Regex> = re!(r"(?i)Maximum (Life|Mana)");
    static PASSIVE: LazyLock<Regex> = re!(r"(?i)Passive|Book of Speciali[sz]ation");
    static CHOICE: LazyLock<Regex> = re!(r"(?i)Venom Draught");
    Some(match cat {
        BonusCategory::Resist => &RESIST,
        BonusCategory::Spirit => &SPIRIT,
        BonusCategory::Vitals => &VITALS,
        BonusCategory::Passive => &PASSIVE,
        BonusCategory::Choice => &CHOICE,
        BonusCategory::Other => return None,
    })
}

fn without_bonuses(items: Vec<RewardItem>, bonuses: &[&CampaignBonus]) -> Vec<RewardItem> {
    items
        .into_iter()
        .filter(|it| !bonuses.iter().any(|b| covered(b.cat).is_some_and(|re| re.is_match(&it.title))))
        .collect()
}

/// Step that shows a bonus: the one in its area; else the one with the area as an optional, or that leads to it;
/// otherwise the last step of the act.
pub fn bonus_step<'a>(data: &'a GameData, b: &CampaignBonus) -> Option<&'a Step> {
    let act: Vec<&Step> = data.steps.iter().filter(|s| s.act == b.act).collect();
    let area = b.area.as_deref();
    let find = |f: &dyn Fn(&Step) -> bool| act.iter().copied().find(|s| f(s));
    let found = if b.at_end {
        None
    } else {
        find(&|s| Some(s.area.as_str()) == area)
            .or_else(|| find(&|s| s.optionals.iter().any(|o| o.area.as_deref() == area && area.is_some())))
            .or_else(|| find(&|s| s.target.as_deref() == area && area.is_some()))
    };
    found.or(act.last().copied())
}

/// Kind of a bonus on the rewards page (life and mana split the "vitals" category).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BonusKind {
    Passive,
    Spirit,
    Resist,
    Life,
    Mana,
    Choice,
    Other,
}

impl BonusKind {
    pub fn of(b: &CampaignBonus) -> Self {
        match b.cat {
            BonusCategory::Passive => Self::Passive,
            BonusCategory::Spirit => Self::Spirit,
            BonusCategory::Resist => Self::Resist,
            BonusCategory::Vitals if b.title.to_lowercase().contains("mana") => Self::Mana,
            BonusCategory::Vitals => Self::Life,
            BonusCategory::Choice => Self::Choice,
            BonusCategory::Other => Self::Other,
        }
    }

    /// Hidden words the search also matches, in English and in Pover's language.
    fn words(self) -> [&'static str; 2] {
        match self {
            Self::Passive => ["passive points", tr!("passive points")],
            Self::Spirit => ["spirit", tr!("spirit")],
            Self::Resist => ["resistance", tr!("resistance")],
            Self::Life => ["life", tr!("life")],
            Self::Mana => ["mana", tr!("mana")],
            Self::Choice => ["bonus choice", tr!("bonus choice")],
            Self::Other => ["other", tr!("other")],
        }
    }
}

/// A permanent bonus on the rewards page, placed in the campaign.
#[derive(Debug, Clone)]
pub struct BonusRow<'a> {
    pub index: usize,
    pub bonus: &'a CampaignBonus,
    pub kind: BonusKind,
    /// Step the bonus shows on (and that "Go to this step" opens).
    pub step: Option<&'a Step>,
    /// Position of `step` in the campaign.
    pub pos: Option<usize>,
    /// The guide is past the point where the bonus is taken.
    pub behind: bool,
    /// The bonus is on the current step.
    pub now: bool,
}

/// Every permanent bonus in campaign order, with where the guide is. A bonus taken in an optional area counts as
/// "should have" only after the act's last step.
pub fn bonus_rows<'a>(data: &'a GameData, current: Option<&str>, finished: bool) -> Vec<BonusRow<'a>> {
    let pos_of = |id: &str| data.steps.iter().position(|s| s.id == id);
    let cur = current.and_then(pos_of);
    let mut rows: Vec<BonusRow> = data
        .bonuses
        .iter()
        .enumerate()
        .map(|(index, b)| {
            let act: Vec<&Step> = data.steps.iter().filter(|s| s.act == b.act).collect();
            let area = b.area.as_deref();
            let own = (!b.at_end).then(|| act.iter().copied().find(|s| Some(s.area.as_str()) == area)).flatten();
            let side = (!b.at_end && own.is_none() && area.is_some())
                .then(|| act.iter().copied().find(|s| s.optionals.iter().any(|o| o.area.as_deref() == area)))
                .flatten();
            let step = bonus_step(data, b);
            let done = if side.is_some() { act.last().copied() } else { step };
            let pos = step.and_then(|s| pos_of(&s.id));
            let done_pos = done.and_then(|s| pos_of(&s.id));
            let behind = done_pos.is_some_and(|d| finished || cur.is_some_and(|c| d < c));
            let now = !behind && step.is_some_and(|s| Some(s.id.as_str()) == current);
            BonusRow { index, bonus: b, kind: BonusKind::of(b), step, pos, behind, now }
        })
        .collect();
    // By act first: an act without guide steps yet (Acts 5-6) keeps its data order after the others.
    rows.sort_by_key(|r| (r.bonus.act, r.pos, r.index));
    rows
}

/// Rewards page search: every word must appear ("act 3", or "ato 3" in Portuguese, filters by act). Returns the act
/// asked for, if any, and whether the bonus matches the words.
pub fn search_bonus(data: &GameData, row: &BonusRow, query: &str) -> (Option<u32>, bool) {
    static ACT: LazyLock<Regex> = re!(r"\b(?:act|ato)\s*([1-6])\b");
    let q = query.trim().to_lowercase();
    let act = ACT.captures(&q).and_then(|c| c[1].parse().ok());
    let rest = ACT.replace(&q, " ");
    let b = row.bonus;
    let mut hay: Vec<String> = row.kind.words().map(str::to_string).into();
    hay.extend([b.title.clone(), b.place.clone(), b.how.clone()]);
    if let Some(a) = b.area.as_deref() {
        hay.push(data.area_name(a).to_string());
    }
    hay.extend(b.options.iter().cloned());
    hay.extend(b.warn.iter().cloned());
    let hay = hay.join(" ").to_lowercase();
    // "int" alone is inside "points": it means intelligence.
    let ok = rest.split_whitespace().all(|w| match w {
        "int" => hay.contains("intelligence") || hay.contains("inteligência"),
        _ => hay.contains(w),
    });
    (act, ok)
}

/// Permanent bonuses obtainable on this step.
pub fn bonuses_of<'a>(data: &'a GameData, step: &Step) -> Vec<&'a CampaignBonus> {
    data.bonuses.iter().filter(|b| bonus_step(data, b).is_some_and(|s| s.id == step.id)).collect()
}

/// Where a bonus is, only when it is not the area already on screen.
pub fn bonus_place(b: &CampaignBonus, shown_area: &str) -> Option<String> {
    let plain = |n: &str| n.trim_start_matches("The ").trim_start_matches("the ").to_lowercase();
    (plain(&b.place) != plain(shown_area)).then(|| b.place.clone())
}

/// Important quest rewards of a step, minus what its bonuses already show.
pub fn rewards_of(data: &GameData, step: &Step) -> Vec<StepReward> {
    let bonuses = bonuses_of(data, step);
    step.rewards
        .iter()
        .map(|r| StepReward { from: r.from.clone(), items: without_bonuses(parse_items(&r.items, true), &bonuses) })
        .filter(|r| !r.items.is_empty())
        .collect()
}

/// An optional with the important items it gives.
pub fn optional_items(data: &GameData, step: &Step, o: &GuideOptional) -> Vec<RewardItem> {
    let mut items = o.items.as_deref().map(|s| parse_items(s, true)).unwrap_or_default();
    if let Some(r) = &o.reward {
        items.extend(parse_items(&r.items, true));
    }
    without_bonuses(items, &bonuses_of(data, step))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_reward_lists() {
        let items = parse_items("100 Gold, Uncut Skill Gem (Level 5), Book of Specialisation", false);
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].icon, RewardIcon::Gold);
        assert_eq!(items[0].label, "100 Gold");
        assert_eq!(items[1].icon, RewardIcon::SkillGem);
        assert_eq!(items[1].label, "Uncut Skill Gem · lv. 5");
        let important = parse_items("100 Gold, Uncut Support Gem", true);
        assert_eq!(important.len(), 1);
    }

    #[test]
    fn rewards_page_rows() {
        let d = GameData::load();
        let rows = bonus_rows(&d, Some("a2-01"), false);
        assert_eq!(rows.len(), d.bonuses.len());
        let cold = rows.iter().find(|r| r.bonus.title == "+10% Cold Resistance").unwrap();
        assert!(cold.behind && !cold.now);
        let act3 = rows.iter().find(|r| r.bonus.act == 3).unwrap();
        assert!(!act3.behind);
        // Campaign order.
        let acts: Vec<u32> = rows.iter().map(|r| r.bonus.act).collect();
        assert!(acts.windows(2).all(|w| w[0] <= w[1]));
        let mana = rows.iter().find(|r| r.bonus.title.contains("Mana")).unwrap();
        assert_eq!(mana.kind, BonusKind::Mana);
        // A finished guide: behind on every bonus it has a step for, not on those of Acts 5-6 (no steps yet).
        assert!(bonus_rows(&d, None, true).iter().all(|r| r.behind == r.step.is_some()));
        assert!(rows.iter().any(|r| r.bonus.act == 6 && r.step.is_none()));

        let (act, ok) = search_bonus(&d, cold, "act 1 cold");
        assert_eq!((act, ok), (Some(1), true));
        assert_eq!(search_bonus(&d, cold, "ato 1").0, Some(1));
        assert!(!search_bonus(&d, cold, "spirit").1);
        assert!(search_bonus(&d, cold, "resistance").1);
        let tattoo = rows.iter().find(|r| r.bonus.options.iter().any(|o| o.contains("Intelligence"))).unwrap();
        assert!(search_bonus(&d, tattoo, "int").1);
    }

    #[test]
    fn beira_step_shows_cold_res_bonus_once() {
        let d = GameData::load();
        let beira = d.steps.iter().find(|s| s.id == "a1-05").unwrap();
        let bonuses = bonuses_of(&d, beira);
        assert!(bonuses.iter().any(|b| b.title == "+10% Cold Resistance"));
        // The quest reward "+10% Cold Resistance" is covered by the bonus, so it is not repeated.
        let rewards = rewards_of(&d, beira);
        assert!(rewards.iter().all(|r| r.items.iter().all(|i| !i.title.contains("Cold Resistance"))));
    }
}
