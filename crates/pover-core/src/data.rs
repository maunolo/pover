//! Game data bundled with the app (MIT, from Guia do Exilado / Exile-UI, see NOTICE.md):
//! areas, the campaign guide, permanent campaign bonuses, waystone modifier patterns and endgame maps.

use std::collections::HashMap;
use std::sync::OnceLock;

use serde::Deserialize;

use crate::atlas::AtlasMap;
use crate::i18n::Lang;

const AREAS_JSON: &str = include_str!("../../../data/areas.json");
const GUIDE_JSON: &str = include_str!("../../../data/guide.json");
const GUIDE_EN_JSON: &str = include_str!("../../../data/en/guide.json");
const BONUSES_JSON: &str = include_str!("../../../data/campaign-bonuses.json");
const BONUSES_EN_JSON: &str = include_str!("../../../data/en/campaign-bonuses.json");
const MAP_MODS_JSON: &str = include_str!("../../../data/map-mods.json");
const ATLAS_JSON: &str = include_str!("../../../data/atlas-maps.json");

/// Story acts the app knows (1 to 6). Acts with no steps are not shown.
pub const CAMPAIGN_ACTS: u32 = 6;
/// Act number of the endgame town in the area data.
pub const ENDGAME_ACT: u32 = 8;

#[derive(Debug, Clone, Deserialize)]
pub struct Area {
    pub id: String,
    pub act: u32,
    pub name: String,
    #[serde(default)]
    pub town: bool,
    /// Monster level range (some areas have half levels, e.g. 16.5).
    #[serde(rename = "levelMin")]
    pub level_min: Option<f32>,
    #[serde(rename = "levelMax")]
    pub level_max: Option<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StepKind {
    Boss,
    Quest,
    Travel,
    Optional,
    Town,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StepTag {
    Optional,
    Leaguestart,
    Twink,
}

/// Official quest reward (item names in English, as in game: "100 Gold, Uncut Support Gem").
#[derive(Debug, Clone, Deserialize)]
pub struct QuestReward {
    pub quest: String,
    pub items: String,
    pub from: Option<String>,
}

/// Optional content shown under the main objective (not a separate step).
#[derive(Debug, Clone)]
pub struct GuideOptional {
    pub text: String,
    pub items: Option<String>,
    pub reward: Option<QuestReward>,
    /// Its own area: when the player enters it, the HUD shows this optional instead of the main objective.
    pub area: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Step {
    pub id: String,
    pub act: u32,
    pub area: String,
    pub kind: StepKind,
    pub title: String,
    pub target: Option<String>,
    pub notes: Vec<String>,
    pub optionals: Vec<GuideOptional>,
    pub rewards: Vec<QuestReward>,
    pub tags: Vec<StepTag>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BonusCategory {
    Resist,
    Spirit,
    Passive,
    Vitals,
    Choice,
    Other,
}

/// Permanent campaign bonus (resistances, passive points, spirit...).
#[derive(Debug, Clone, Deserialize)]
pub struct CampaignBonus {
    pub act: u32,
    pub cat: BonusCategory,
    pub title: String,
    #[serde(rename = "where")]
    pub place: String,
    pub area: Option<String>,
    pub how: String,
    /// Passive points, spirit or resistance it gives (for the totals).
    pub value: Option<u32>,
    /// What the player picks from (choice bonuses).
    #[serde(default)]
    pub options: Vec<String>,
    /// A permanent choice to think about first.
    pub warn: Option<String>,
    #[serde(rename = "atEnd", default)]
    pub at_end: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MapModType {
    Props,
    Player,
    Monsters,
    Bosses,
    Area,
}

/// A waystone modifier: one or more alternative patterns, each a set of lines that must all appear.
#[derive(Debug, Clone, Deserialize)]
pub struct MapModDef {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: MapModType,
    pub patterns: Vec<Vec<String>>,
    /// The same patterns as the Portuguese client writes them (from the Portuguese trade site), for when a line
    /// could not be translated.
    #[serde(default, rename = "ptPatterns")]
    pub pt_patterns: Vec<Vec<String>>,
}

impl MapModDef {
    /// The modifier as the game client writes it (its first pattern), in the client's language when known.
    pub fn game_text(&self) -> Option<String> {
        let pt = crate::i18n::game_lang() == crate::i18n::Lang::Pt;
        if pt && !self.pt_patterns.is_empty() {
            return self.pt_patterns.first().map(|p| p.join(" / "));
        }
        // The English patterns lost their "%" ("Monsters deal # of Damage as Extra Fire"): every number on a
        // waystone is a percentage except a count of things ("# additional Modifier", "# additional packs").
        self.patterns.first().map(|p| {
            p.iter()
                .map(|l| {
                    let mut out = String::new();
                    let mut rest = l.as_str();
                    while let Some(at) = rest.find('#') {
                        out.push_str(&rest[..=at]);
                        rest = &rest[at + 1..];
                        if rest.starts_with(' ') && !rest.starts_with(" additional") {
                            out.push('%');
                        }
                    }
                    out.push_str(rest);
                    out
                })
                .collect::<Vec<_>>()
                .join(" / ")
        })
    }
}

pub struct GameData {
    pub areas: Vec<Area>,
    area_index: HashMap<String, usize>,
    /// All campaign steps in order (English text), before any filtering by settings.
    pub steps: Vec<Step>,
    pub bonuses: Vec<CampaignBonus>,
    pub map_mods: Vec<MapModDef>,
    /// Endgame maps and their bosses, by name.
    pub atlas: Vec<AtlasMap>,
    map_tokens: OnceLock<HashMap<String, String>>,
}

#[derive(Deserialize)]
struct AreasFile {
    areas: Vec<Area>,
}

#[derive(Deserialize)]
struct GuideFile {
    acts: Vec<GuideActRaw>,
}

#[derive(Deserialize)]
struct GuideActRaw {
    act: u32,
    steps: Vec<GuideStepRaw>,
}

#[derive(Deserialize)]
struct GuideStepRaw {
    id: String,
    area: String,
    kind: StepKind,
    title: String,
    target: Option<String>,
    #[serde(default)]
    notes: Vec<String>,
    #[serde(default)]
    optionals: Vec<OptionalRaw>,
    #[serde(default)]
    rewards: Vec<QuestReward>,
    #[serde(default)]
    tags: Vec<StepTag>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum OptionalRaw {
    Text(String),
    Full { text: String, en: Option<String>, items: Option<String>, reward: Option<QuestReward>, area: Option<String> },
}

#[derive(Deserialize, Default)]
struct StepText {
    title: Option<String>,
    notes: Option<Vec<String>>,
}

#[derive(Deserialize)]
struct BonusesFile {
    bonuses: Vec<CampaignBonus>,
}

#[derive(Deserialize, Default)]
struct BonusText {
    title: Option<String>,
    how: Option<String>,
    options: Option<Vec<String>>,
    warn: Option<String>,
}

#[derive(Deserialize)]
struct MapModsFile {
    mods: Vec<MapModDef>,
}

#[derive(Deserialize)]
struct AtlasFile {
    maps: Vec<AtlasMap>,
}

/// Every area's id and English name.
pub fn area_names() -> Vec<(String, String)> {
    let areas: AreasFile = serde_json::from_str(AREAS_JSON).expect("data/areas.json");
    areas.areas.into_iter().map(|a| (a.id, a.name)).collect()
}

impl GameData {
    /// The bundled data with the guide in `lang` and the campaign's names in the game client's language
    /// ([`crate::i18n::game_lang`]), loaded once for each.
    pub fn get(lang: Lang) -> &'static Self {
        static DATA: [OnceLock<GameData>; 4] = [const { OnceLock::new() }; 4];
        let game = crate::i18n::game_lang();
        let at = (lang as usize) * 2 + game as usize;
        DATA[at].get_or_init(|| Self::load_with(lang, game))
    }

    /// Loads the bundled data in English.
    pub fn load() -> Self {
        Self::load_in(Lang::En)
    }

    /// Loads the bundled data with English names.
    pub fn load_in(lang: Lang) -> Self {
        Self::load_with(lang, Lang::En)
    }

    /// Loads the bundled data. The guide and the campaign bonuses are written in Portuguese, with an English
    /// version of their text on top; with a Portuguese game client (`game`), the areas, bosses and quests take the
    /// names it shows. The JSON is part of the binary, so a parse error is a build bug.
    pub fn load_with(lang: Lang, game: Lang) -> Self {
        let english = lang == Lang::En;
        let areas: AreasFile = serde_json::from_str(AREAS_JSON).expect("data/areas.json");
        let guide: GuideFile = serde_json::from_str(GUIDE_JSON).expect("data/guide.json");
        let guide_en: HashMap<String, StepText> = serde_json::from_str(GUIDE_EN_JSON).expect("data/en/guide.json");
        let bonuses: BonusesFile = serde_json::from_str(BONUSES_JSON).expect("data/campaign-bonuses.json");
        let bonuses_en: Vec<BonusText> = serde_json::from_str(BONUSES_EN_JSON).expect("data/en/campaign-bonuses.json");
        let map_mods: MapModsFile = serde_json::from_str(MAP_MODS_JSON).expect("data/map-mods.json");
        let mut atlas: AtlasFile = serde_json::from_str(ATLAS_JSON).expect("data/atlas-maps.json");
        atlas.maps.sort_by(|a, b| a.name.cmp(&b.name));

        let steps = guide
            .acts
            .into_iter()
            .flat_map(|act| {
                let n = act.act;
                act.steps.into_iter().map(move |s| (n, s))
            })
            .map(|(act, s)| {
                let en = guide_en.get(&s.id).filter(|_| english);
                Step {
                    act,
                    title: en.and_then(|t| t.title.clone()).unwrap_or(s.title),
                    notes: en.and_then(|t| t.notes.clone()).unwrap_or(s.notes),
                    optionals: s
                        .optionals
                        .into_iter()
                        .map(|o| match o {
                            OptionalRaw::Text(text) => GuideOptional { text, items: None, reward: None, area: None },
                            OptionalRaw::Full { text, en, items, reward, area } => {
                                GuideOptional { text: en.filter(|_| english).unwrap_or(text), items, reward, area }
                            }
                        })
                        .collect(),
                    id: s.id,
                    area: s.area,
                    kind: s.kind,
                    target: s.target,
                    rewards: s.rewards,
                    tags: s.tags,
                }
            })
            .collect();

        // The English file overrides the text of each bonus by position (only when the lists line up).
        let mut bonuses = bonuses.bonuses;
        if english && bonuses_en.len() == bonuses.len() {
            for (b, en) in bonuses.iter_mut().zip(bonuses_en) {
                if let Some(t) = en.title {
                    b.title = t;
                }
                if let Some(h) = en.how {
                    b.how = h;
                }
                if let Some(o) = en.options {
                    b.options = o;
                }
                if en.warn.is_some() {
                    b.warn = en.warn;
                }
            }
        }

        let mut areas = areas;
        let mut steps: Vec<Step> = steps;
        if game == Lang::Pt {
            let pt_text = lang == Lang::Pt;
            let names = |t: &mut String| *t = crate::campaign_names::in_text(t, pt_text);
            for a in &mut areas.areas {
                if let Some(pt) = crate::campaign_names::area(&a.id) {
                    a.name = pt.to_string();
                }
            }
            for s in &mut steps {
                names(&mut s.title);
                s.notes.iter_mut().for_each(names);
                s.optionals.iter_mut().for_each(|o| names(&mut o.text));
            }
            for b in &mut bonuses {
                names(&mut b.place);
                names(&mut b.how);
            }
        }
        let area_index = areas.areas.iter().enumerate().map(|(i, a)| (a.id.clone(), i)).collect();
        Self {
            areas: areas.areas,
            area_index,
            steps,
            bonuses,
            map_mods: map_mods.mods,
            atlas: atlas.maps,
            map_tokens: OnceLock::new(),
        }
    }

    /// Endgame map by catalog id ("augury").
    pub fn atlas_map(&self, id: &str) -> Option<&AtlasMap> {
        self.atlas.iter().find(|m| m.id == id)
    }

    /// Stash search snippet of each waystone modifier (computed on first use).
    pub fn map_tokens(&self) -> &HashMap<String, String> {
        self.map_tokens.get_or_init(|| crate::map_search::mod_tokens(&self.map_mods))
    }

    pub fn area(&self, id: &str) -> Option<&Area> {
        self.area_index.get(&id.to_lowercase()).map(|&i| &self.areas[i])
    }

    /// An area's English name, or its id when the data doesn't know it; a hideout the data doesn't list is "Hideout" (not its id, "hideoutsummit").
    pub fn area_name<'a>(&'a self, id: &'a str) -> &'a str {
        match self.area(id) {
            Some(a) => a.name.as_str(),
            None if id.starts_with("hideout") => crate::tr!("Hideout"),
            None => id,
        }
    }

    /// Act (1..6) of an area; 8 = endgame. Unknown areas of later acts are read from the id (`g5_`, `g6_`).
    pub fn act_of(&self, area_id: &str) -> Option<u32> {
        if let Some(a) = self.area(area_id) {
            return Some(a.act);
        }
        let id = area_id.strip_prefix("c_").unwrap_or(area_id);
        let b = id.as_bytes();
        (b.len() > 2 && b[0] == b'g' && b[1].is_ascii_digit() && b[2] == b'_').then(|| (b[1] - b'0') as u32)
    }

    pub fn is_town(area_id: &str) -> bool {
        area_id.ends_with("_town") || area_id.starts_with("hideout")
    }

    pub fn is_hideout(area_id: &str) -> bool {
        area_id.to_lowercase().starts_with("hideout")
    }

    /// Last act of the campaign: the timer ends the run there (Act 6 since 1.0, which removed the Interludes),
    /// whether or not the guide has its steps yet.
    pub fn last_act(&self) -> u32 {
        CAMPAIGN_ACTS
    }

    /// Last act that has guide steps.
    pub fn last_guide_act(&self) -> u32 {
        self.steps.iter().map(|s| s.act).max().unwrap_or(1).clamp(1, CAMPAIGN_ACTS)
    }

    /// Recommended level range for an area ("12" or "12–14").
    pub fn recommended_level(&self, area_id: &str) -> Option<String> {
        let a = self.area(area_id)?;
        let min = a.level_min?;
        Some(match a.level_max {
            Some(max) if max != min => format!("{min}–{max}"),
            _ => format!("{min}"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_bundled_data_in_english() {
        let d = GameData::load();
        assert!(d.steps.len() > 50);
        assert_eq!(d.steps[0].id, "a1-01");
        assert_eq!(d.steps[0].title, "Defeat The Bloated Miller");
        assert_eq!(d.area_name("g1_1"), "The Riverbank");
        assert_eq!(d.act_of("g1_town"), Some(1));
        assert_eq!(d.act_of("g6_3"), Some(6));
        assert_eq!(d.act_of("hideoutfelled"), None);
        assert!(GameData::is_town("g1_town"));
        assert_eq!(d.last_act(), 6);
        assert_eq!(d.last_guide_act(), 6);
        assert!(d.map_mods.iter().any(|m| m.id == "048"));
        assert!(d.bonuses.iter().any(|b| b.title == "+10% Cold Resistance" && b.value == Some(10)));
        assert!(d.bonuses.iter().any(|b| b.warn.as_deref() == Some("All three choices are permanent.")));
        assert_eq!(d.atlas_map("augury").map(|m| m.name.as_str()), Some("Augury"));
        let beira = d.steps.iter().find(|s| s.id == "a1-05").unwrap();
        assert_eq!(beira.optionals[1].text, "Mysterious Camp");
    }

    #[test]
    fn the_guide_in_portuguese_follows_the_same_steps() {
        let en = GameData::get(Lang::En);
        let pt = GameData::get(Lang::Pt);
        assert_eq!(pt.steps[0].title, "Derrote The Bloated Miller");
        let ids = |d: &GameData| d.steps.iter().map(|s| s.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(en), ids(pt), "switching language keeps the place in the guide");
        assert_eq!(en.bonuses.len(), pt.bonuses.len());
        assert!(en.bonuses.iter().zip(&pt.bonuses).any(|(a, b)| a.how != b.how));
    }
}
