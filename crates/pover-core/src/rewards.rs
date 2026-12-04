//! Quest rewards and permanent bonuses shown on the HUD.

use std::sync::LazyLock;

use regex::Regex;

use crate::data::{BonusCategory, CampaignBonus, GameData, GuideOptional, Step};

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
                label += &format!(" · lv. {l}");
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
