//! Trade site reference data (`/api/trade2/data/*`): leagues, stat ids, unique items and bulk exchange items,
//! and the matching of item modifier lines to trade stat ids.
//!
//! A line matches a stat when both read the same once numbers become `#`: "+23 to maximum Life" and
//! "# to maximum Life". Weapons prefer the "(Local)" stat, armour only for its defences and block (see [`Local`]),
//! and "reduced" falls back to "increased" with the value negated, as the trade site lists only one of the two. Other
//! wordings the site does not list ("Loads 2 additional bolts" for "Loads an additional bolt") come from
//! `data/stat-wordings.json`; for the stats it has none of (tablets' and maps'), a count in the plural is read as the
//! site's singular ("spawn 2 additional Rare Monsters" for "spawn an additional Rare Monster"), and a note only the
//! site writes ("(Gold Piles)") is left out.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use regex::Regex;
use serde::Deserialize;

#[derive(Deserialize)]
struct Wrapped<T> {
    result: Vec<T>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct League {
    pub id: String,
    #[serde(default)]
    pub realm: String,
}

#[derive(Deserialize)]
struct RawStatGroup {
    id: String,
    entries: Vec<RawStat>,
}

#[derive(Deserialize)]
struct RawStat {
    id: String,
    text: String,
}

#[derive(Deserialize)]
struct RawItemGroup {
    id: String,
    entries: Vec<RawItem>,
}

#[derive(Deserialize)]
struct RawItem {
    #[serde(rename = "type")]
    base: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    disc: Option<String>,
    #[serde(default)]
    flags: RawFlags,
}

#[derive(Default, Deserialize)]
struct RawFlags {
    #[serde(default)]
    unique: bool,
}

#[derive(Deserialize)]
struct RawStaticGroup {
    id: String,
    #[serde(default)]
    label: Option<String>,
    entries: Vec<RawStatic>,
}

#[derive(Deserialize)]
struct RawStatic {
    id: String,
    text: String,
    #[serde(default)]
    image: Option<String>,
}

/// One searchable stat ("explicit.stat_3299347043", "# to maximum Life").
#[derive(Debug, Clone, PartialEq)]
pub struct Stat {
    pub id: String,
    pub text: String,
    /// Group on the trade site: "explicit", "implicit", "rune", "pseudo"...
    pub domain: String,
    /// The text has a `#`: filters can carry a min and max.
    pub has_value: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Unique {
    pub name: String,
    pub base: String,
    pub legacy: bool,
}

/// An item sold in bulk on the exchange (currency, runes, fragments...).
#[derive(Debug, Clone, PartialEq)]
pub struct ExchangeItem {
    pub id: String,
    pub text: String,
    /// "Currency", "Runes", "Fragments"...
    pub group: String,
    pub image: Option<String>,
}

/// A modifier line matched to a trade stat.
#[derive(Debug, Clone, PartialEq)]
pub struct StatMatch {
    pub stat: Stat,
    /// The value to filter on: the rolled number, the average for "Adds # to #", negated for "reduced", or what
    /// another wording of the stat stands for.
    pub value: Option<f64>,
}

pub struct TradeData {
    pub leagues: Vec<League>,
    stats: Vec<Stat>,
    /// (domain, template) → stat.
    by_text: HashMap<(String, String), usize>,
    /// (domain, plural key) → stat: the stats read with their words in the singular (see [`plural_key`]).
    by_plural: HashMap<(String, String), usize>,
    /// (domain, plural key without the site's note) → stat, for the stats the site writes with a note in brackets
    /// ("#% increased Gold found in Map (Gold Piles)"); `None` where two stats have the same.
    by_note: HashMap<(String, String), Option<usize>>,
    by_id: HashMap<String, usize>,
    pub uniques: Vec<Unique>,
    /// Every base type of the site's item list ("Masked Greathelm", "Runeforged Abyssal Cuirass").
    bases: HashSet<String>,
    pub exchange: Vec<ExchangeItem>,
    exchange_by_text: HashMap<String, usize>,
    /// Item categories of the trade site: (id, name), "weapon.onesword" / "One-Handed Sword".
    pub categories: Vec<(String, String)>,
    /// Groups of the currency exchange with items: (id, label), "Abyss" / "Abyssal Bones".
    pub exchange_groups: Vec<(String, String)>,
}

static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[+-]?\d+(?:\.\d+)?").unwrap());

/// The game's other wordings of stats the trade site lists in one wording, from `tools/gen_stat_wordings.py`.
const STAT_WORDINGS_JSON: &str = include_str!("../../../data/stat-wordings.json");

/// How the site's value comes from the numbers of a line in another wording.
#[derive(Debug, Clone, Copy, PartialEq)]
enum WordingValue {
    /// The first number, times this: -1 for a wording that turns the value round ("Lose 5 Life" is -5 "Gain").
    Number(f64),
    /// The mean of the numbers: several values the site files as one (The Taming's three chances).
    Mean,
    /// A wording without a number stands for this value ("Avoid Chaos Damage from Hits" is a 100% chance).
    Fixed(f64),
}

/// Template of a wording → (template of the site's wording, its value).
static WORDINGS: LazyLock<HashMap<String, Vec<(String, WordingValue)>>> = LazyLock::new(|| {
    #[derive(Deserialize)]
    struct File {
        wordings: Vec<(String, String, serde_json::Value)>,
    }
    let file: File = match serde_json::from_str(STAT_WORDINGS_JSON) {
        Ok(f) => f,
        Err(err) => {
            log::error!("data/stat-wordings.json: {err}");
            return HashMap::new();
        }
    };
    let mut out: HashMap<String, Vec<(String, WordingValue)>> = HashMap::new();
    for (text, site, value) in file.wordings {
        let value = match (&value, value.as_f64()) {
            (_, Some(v)) => WordingValue::Fixed(v),
            (serde_json::Value::String(s), _) if s == "n" => WordingValue::Number(1.0),
            (serde_json::Value::String(s), _) if s == "-n" => WordingValue::Number(-1.0),
            (serde_json::Value::String(s), _) if s == "mean" => WordingValue::Mean,
            _ => {
                log::error!("data/stat-wordings.json: unknown value {value} for {text:?}");
                continue;
            }
        };
        out.entry(text).or_default().push((site, value));
    }
    out
});

/// Line with numbers as `#`, lowercased, signs and spaces normalized: the key both sides are compared on.
pub fn template(text: &str) -> String {
    let t = NUMBER.replace_all(text, "#");
    t.lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ").replace("+#", "#").to_lowercase())
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Numbers in a line, signs kept.
pub fn numbers(text: &str) -> Vec<f64> {
    NUMBER.find_iter(text).filter_map(|m| m.as_str().parse().ok()).collect()
}

/// `part` is in `text` as whole words ("Ring" is in "Iron Ring", not in "Ringmail").
pub fn has_words(text: &str, part: &str) -> bool {
    !part.is_empty()
        && text.match_indices(part).any(|(at, _)| {
            let end = at + part.len();
            (at == 0 || text[..at].ends_with(' ')) && (end == text.len() || text[end..].starts_with(' '))
        })
}

/// "increased" ↔ "reduced", "more" ↔ "less", "faster" ↔ "slower": the trade site often lists only one wording.
fn flipped(template: &str) -> Option<String> {
    const PAIRS: [(&str, &str); 6] = [
        (" increased ", " reduced "),
        (" reduced ", " increased "),
        (" more ", " less "),
        (" less ", " more "),
        (" faster ", " slower "),
        (" slower ", " faster "),
    ];
    let padded = format!(" {template} ");
    PAIRS.iter().find(|(a, _)| padded.contains(a)).map(|(a, b)| padded.replacen(a, b, 1).trim().to_string())
}

/// Which "(Local)" stats of the trade site an item's lines are: the ones that change the item itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Local {
    /// Jewellery, jewels, flasks...: the global stat, unless the site has only the local one.
    Never,
    /// A weapon's attack speed, accuracy and damage are its own.
    Weapon,
    /// Armour's own are its defences and a shield's block. Its other lines are the character's: gloves'
    /// "increased Attack Speed" and helmets' "to Accuracy Rating" are global.
    Armour,
}

impl Local {
    fn prefers(self, template: &str) -> bool {
        match self {
            Local::Never => false,
            Local::Weapon => true,
            Local::Armour => {
                ["armour", "evasion", "energy shield", "block chance"].iter().any(|w| template.contains(w))
            }
        }
    }
}

/// The site's stats where less is better: requirements, damage taken, what debuffs do to the player, and "Require
/// # additional enemies to be Surrounded" (a Constricting Command's "Require 4 fewer enemies" is -4 on it). The
/// game writes the good rolls of most of them with "reduced" or a minus ("15% reduced Slowing Potency of Debuffs on
/// You" is -15), so a search for one as good wants a max, not a min.
const LOWER_BETTER: [&str; 24] = [
    "require # additional enemies to be surrounded",
    "# strength requirement",
    "# dexterity requirement",
    "# intelligence requirement",
    "#% increased attribute requirements",
    "#% increased strength requirement",
    "equipment and skill gems have #% increased attribute requirements",
    "#% increased damage taken",
    "every rage also grants #% increased physical damage taken",
    "# physical damage taken from hits",
    "# physical damage taken from attack hits",
    "# physical damage taken from projectile attacks",
    "# physical damage taken on minion death",
    "you take #% of damage from blocked hits",
    "you take #% of damage from blocked hits while blocking",
    "#% increased duration of ailments on you",
    "#% increased duration of bleeding on you",
    "#% increased duration of curses on you",
    "#% increased poison duration on you",
    "#% increased slowing potency of debuffs on you",
    "#% increased effect of non-damaging ailments on you",
    "#% chance to be poisoned",
    "hits against you have #% increased critical hit chance while you are chilled",
    "#% increased cost of skills for each # total mana spent recently",
];

/// A lower value of the site's stat `text` is the better one ([`LOWER_BETTER`]), also granted in a passive's radius
/// or as a Bonded augment.
pub fn lower_is_better(text: &str) -> bool {
    let t = template(text);
    let bare =
        ["bonded: ", "notable passive skills in radius also grant ", "small passive skills in radius also grant "]
            .iter()
            .find_map(|p| t.strip_prefix(p))
            .unwrap_or(&t);
    LOWER_BETTER.contains(&bare)
}

/// A template as [`plural_key`] reads it.
#[derive(Debug, PartialEq)]
struct PluralKey {
    /// The template with its words in the singular, and a count of something additional as `#`: "spawn 2
    /// additional Rare Monsters" and "spawn an additional Rare Monster" have the same, "1 buried Strongbox" and
    /// "2 buried Strongboxes" too.
    key: String,
    /// Which `#` of the key the count of something additional is (the first `#` without one).
    at: usize,
    /// The count is written as a word ("an additional"): one.
    word: bool,
}

/// A word in the singular ("monsters" → "monster", "strongboxes" → "strongbox", "abysses" → "abyss"). Only a key:
/// other words change the same way on both sides.
fn singular(word: &str) -> String {
    if word.len() <= 3 || !word.ends_with('s') || ["ss", "us", "is"].iter().any(|e| word.ends_with(e)) {
        return word.to_string();
    }
    if let Some(stem) = word.strip_suffix("ies") {
        return format!("{stem}y");
    }
    if ["xes", "ches", "shes", "sses", "zes"].iter().any(|e| word.ends_with(e)) {
        return word[..word.len() - 2].to_string();
    }
    word[..word.len() - 1].to_string()
}

/// The game writes a count of one in the singular, often in words ("Unstable Breaches in Map spawn an additional
/// Rare Monster when Stabilised"), and other counts with the number and the plural ("spawn 2 additional Rare
/// Monsters"); the trade site often lists only one of the two, and files the other under it. Tablets' and maps'
/// stats aren't in the stat descriptions `data/stat-wordings.json` comes from, so this reads both the same instead.
fn plural_key(template: &str) -> PluralKey {
    let (mut at, mut word, mut found, mut before) = (0, false, false, 0);
    let mut lines = Vec::new();
    for line in template.split('\n') {
        let mut words: Vec<&str> = line.split(' ').collect();
        if !found
            && let Some(i) =
                (1..words.len()).find(|&i| words[i] == "additional" && matches!(words[i - 1], "#" | "an" | "a"))
        {
            found = true;
            word = words[i - 1] != "#";
            at = before + words[..i - 1].iter().map(|w| w.matches('#').count()).sum::<usize>();
            words[i - 1] = "#";
        }
        before += line.matches('#').count();
        lines.push(words.iter().map(|w| singular(w)).collect::<Vec<_>>().join(" "));
    }
    PluralKey { key: lines.join("\n"), at, word }
}

/// A template without the note the site writes some stats with ("(Gold Piles)", "(Jewel)"; not "(Local)").
fn without_note(template: &str) -> Option<&str> {
    let (bare, note) = template.strip_suffix(')')?.rsplit_once(" (")?;
    (note != "local" && !note.contains('\n')).then_some(bare)
}

impl TradeData {
    /// Builds the data from the four JSON answers of the trade site.
    pub fn from_json(leagues: &str, stats: &str, items: &str, statics: &str) -> Result<Self, String> {
        let leagues: Wrapped<League> = serde_json::from_str(leagues).map_err(|e| format!("leagues: {e}"))?;
        let groups: Wrapped<RawStatGroup> = serde_json::from_str(stats).map_err(|e| format!("stats: {e}"))?;
        let items: Wrapped<RawItemGroup> = serde_json::from_str(items).map_err(|e| format!("items: {e}"))?;
        let statics: Wrapped<RawStaticGroup> = serde_json::from_str(statics).map_err(|e| format!("static: {e}"))?;

        let mut data = TradeData {
            leagues: leagues.result.into_iter().filter(|l| l.realm.is_empty() || l.realm == "poe2").collect(),
            stats: Vec::new(),
            by_text: HashMap::new(),
            by_plural: HashMap::new(),
            by_note: HashMap::new(),
            by_id: HashMap::new(),
            uniques: Vec::new(),
            bases: HashSet::new(),
            exchange: Vec::new(),
            exchange_by_text: HashMap::new(),
            categories: Vec::new(),
            exchange_groups: Vec::new(),
        };
        for group in groups.result {
            for e in group.entries {
                let stat = Stat { has_value: e.text.contains('#'), id: e.id, text: e.text, domain: group.id.clone() };
                let (tpl, at) = (template(&stat.text), data.stats.len());
                data.by_plural.entry((group.id.clone(), plural_key(&tpl).key)).or_insert(at);
                if let Some(bare) = without_note(&tpl) {
                    let stats = &data.stats;
                    data.by_note
                        .entry((group.id.clone(), plural_key(bare).key))
                        .and_modify(|i| *i = i.filter(|&i| stats[i].id == stat.id))
                        .or_insert(Some(at));
                }
                data.by_text.entry((group.id.clone(), tpl)).or_insert(at);
                data.by_id.entry(stat.id.clone()).or_insert(at);
                data.stats.push(stat);
            }
        }
        for group in items.result {
            let _ = group.id;
            for e in group.entries {
                if !data.bases.contains(&e.base) {
                    data.bases.insert(e.base.clone());
                }
                if let Some(name) = e.name.filter(|_| e.flags.unique) {
                    data.uniques.push(Unique { name, base: e.base, legacy: e.disc.as_deref() == Some("legacy") });
                }
            }
        }
        for group in statics.result {
            if group.entries.iter().any(|e| e.id != "sep") {
                let label = group.label.clone().unwrap_or_else(|| group.id.clone());
                data.exchange_groups.push((group.id.clone(), label));
            }
            for e in group.entries.into_iter().filter(|e| e.id != "sep") {
                data.exchange_by_text.entry(e.text.to_lowercase()).or_insert(data.exchange.len());
                data.exchange.push(ExchangeItem { id: e.id, text: e.text, group: group.id.clone(), image: e.image });
            }
        }
        if data.stats.is_empty() {
            return Err("the trade site sent no stats".into());
        }
        Ok(data)
    }

    /// Reads the trade site's filter list (`/data/filters`) for its item categories.
    pub fn set_filters(&mut self, json: &str) -> Result<(), String> {
        let v: serde_json::Value = serde_json::from_str(json).map_err(|e| format!("filters: {e}"))?;
        let options = v["result"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|group| group["filters"].as_array().into_iter().flatten())
            .find(|f| f["id"] == "category")
            .and_then(|f| f["option"]["options"].as_array())
            .ok_or("filters: no item categories")?;
        self.categories = options
            .iter()
            .filter_map(|o| Some((o["id"].as_str()?.to_string(), o["text"].as_str()?.to_string())))
            .collect();
        Ok(())
    }

    /// The trade category of an item class, by the site's own names ("One Hand Swords" → "weapon.onesword",
    /// "Jewels" → "jewel"), so item types a new league adds are found too.
    pub fn category_for(&self, item_class: &str) -> Option<&str> {
        let key = category_key(item_class);
        if key.is_empty() {
            return None;
        }
        // A category of its own first ("Bow"), then a group named "Any ..." ("Any Jewel").
        let find = |any: bool| {
            self.categories.iter().find(|(_, name)| match name.trim().strip_prefix("Any ") {
                Some(rest) => any && category_key(rest) == key,
                None => !any && category_key(name) == key,
            })
        };
        find(false).or_else(|| find(true)).map(|(id, _)| id.as_str())
    }

    pub fn stat_text(&self, id: &str) -> Option<&str> {
        self.by_id.get(id).map(|i| self.stats[*i].text.as_str())
    }

    pub fn stat_by_text(&self, domain: &str, text: &str) -> Option<&Stat> {
        self.by_text.get(&(domain.to_string(), template(text))).map(|i| &self.stats[*i])
    }

    fn lookup(&self, domain: &str, template: &str, local: Local) -> Option<&Stat> {
        self.lookup_in(&self.by_text, domain, template, local)
    }

    fn lookup_in(
        &self,
        map: &HashMap<(String, String), usize>,
        domain: &str,
        template: &str,
        local: Local,
    ) -> Option<&Stat> {
        let get = |t: &str| map.get(&(domain.to_string(), t.to_string())).map(|i| &self.stats[*i]);
        let local_tpl = format!("{template} (local)");
        if local.prefers(template) {
            get(&local_tpl).or_else(|| get(template))
        } else {
            get(template).or_else(|| get(&local_tpl))
        }
    }

    /// Matches one modifier text (one line, or several joined with `\n`) in the first domain that has it.
    pub fn match_text(&self, text: &str, domains: &[&str], local: Local) -> Option<StatMatch> {
        let values = numbers(text);
        let tpl = template(text);
        if tpl.is_empty() {
            return None;
        }
        let candidates = std::iter::once((tpl.clone(), 1.0)).chain(flipped(&tpl).map(|t| (t, -1.0)));
        for (t, sign) in candidates {
            for domain in domains {
                let Some(stat) = self.lookup(domain, &t, local) else {
                    continue;
                };
                let value = if !stat.has_value || values.is_empty() {
                    None
                } else if t.starts_with("adds # to #") && values.len() >= 2 {
                    Some((values[0] + values[1]) / 2.0)
                } else {
                    Some(values[0] * sign)
                };
                return Some(StatMatch { stat: stat.clone(), value });
            }
        }
        // Another wording of a stat. The site files it with its value even where its own wording shows no number
        // ("Loads 2 additional bolts" is 2 on "Loads an additional bolt").
        for (site, rule) in WORDINGS.get(&tpl).into_iter().flatten() {
            for domain in domains {
                let Some(stat) = self.lookup(domain, site, local) else {
                    continue;
                };
                let value = match *rule {
                    WordingValue::Number(factor) => values.first().map(|v| v * factor),
                    WordingValue::Mean => {
                        (!values.is_empty()).then(|| values.iter().sum::<f64>() / values.len() as f64)
                    }
                    WordingValue::Fixed(v) => Some(v),
                };
                return Some(StatMatch { stat: stat.clone(), value });
            }
        }
        // Another count in the other wording ("spawn 2 additional Rare Monsters" for "spawn an additional Rare
        // Monster", "2 buried Strongboxes" for "1 buried Strongbox"), filed with its count like the others; else the
        // site's wording with a note in brackets the game doesn't write ("(Gold Piles)"), when only one stat has it.
        let plural = plural_key(&tpl);
        let mut numbers = values;
        if plural.word {
            numbers.insert(plural.at.min(numbers.len()), 1.0);
        }
        let found = |domain: &str| {
            self.lookup_in(&self.by_plural, domain, &plural.key, local).or_else(|| {
                let i = self.by_note.get(&(domain.to_string(), plural.key.clone()))?;
                i.map(|i| &self.stats[i])
            })
        };
        let stat = domains.iter().find_map(|d| found(d))?;
        // The site's value is its wording's first number; one without a number is filed by the count.
        let value = if stat.has_value {
            let site_word = plural_key(&template(&stat.text)).word;
            numbers.get(usize::from(site_word && plural.at == 0)).copied()
        } else {
            numbers.get(plural.at).copied()
        };
        Some(StatMatch { stat: stat.clone(), value })
    }

    /// Matches the lines of one modifier: as a whole first (multi-line stats), else line by line.
    /// Returns each line (or the joined lines) with its match.
    pub fn match_lines(&self, lines: &[String], domains: &[&str], local: Local) -> Vec<(String, Option<StatMatch>)> {
        if lines.len() > 1 {
            let joined = lines.join("\n");
            if let Some(m) = self.match_text(&joined, domains, local) {
                return vec![(joined, Some(m))];
            }
        }
        lines.iter().map(|l| (l.clone(), self.match_text(l, domains, local))).collect()
    }

    pub fn uniques_for_base(&self, base: &str) -> Vec<&Unique> {
        let mut out: Vec<&Unique> = self.uniques.iter().filter(|u| u.base == base && !u.legacy).collect();
        out.dedup_by(|a, b| a.name == b.name);
        out
    }

    /// The base type the site lists in a name: the name itself, or the longest base in it as whole words, for
    /// words the game writes around a base ("Exceptional Masked Greathelm", or a magic item's affix names when it
    /// was copied without them). None without the site's list.
    pub fn base_in(&self, name: &str) -> Option<&str> {
        if let Some(base) = self.bases.get(name) {
            return Some(base);
        }
        // The longest wins ("Iron Ring" over "Ring"), and the same one every time on a tie.
        self.bases
            .iter()
            .filter(|b| has_words(name, b))
            .max_by(|a, b| a.len().cmp(&b.len()).then(b.cmp(a)))
            .map(String::as_str)
    }

    pub fn exchange_by_text(&self, text: &str) -> Option<&ExchangeItem> {
        self.exchange_by_text.get(&text.trim().to_lowercase()).map(|i| &self.exchange[*i])
    }

    pub fn exchange_by_id(&self, id: &str) -> Option<&ExchangeItem> {
        self.exchange.iter().find(|e| e.id == id)
    }
}

/// An item class or category name reduced for comparison: "One Hand Swords" and "One-Handed Sword" become
/// "one hand sword", "Quarterstaves" and "Quarterstaff" "quarterstaff", "Foci" and "Focus" "focus".
fn category_key(name: &str) -> String {
    let lower = name.to_lowercase().replace("-handed", " hand");
    let words: Vec<&str> = lower.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let singular = |w: &str| -> String {
        if w == "foci" {
            "focus".into()
        } else if let Some(stem) = w.strip_suffix("staves") {
            format!("{stem}staff")
        } else if w.len() > 3 && w.ends_with('s') && !w.ends_with("ss") && !w.ends_with("us") {
            w[..w.len() - 1].to_string()
        } else {
            w.to_string()
        }
    };
    let last = words.len().saturating_sub(1);
    words
        .iter()
        .enumerate()
        .map(|(i, w)| if i == last { singular(w) } else { w.to_string() })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The league to use when the player did not pick one: the newest challenge league that poe.ninja follows,
/// else the newest softcore trade league, else Standard.
pub fn pick_league(leagues: &[League], ninja_indexed: &[String]) -> String {
    let softcore = |id: &str| {
        let l = id.to_lowercase();
        !l.starts_with("hc ") && !l.contains("hardcore") && !l.contains("ssf") && l != "standard"
    };
    leagues
        .iter()
        .find(|l| softcore(&l.id) && ninja_indexed.iter().any(|n| n == &l.id))
        .or_else(|| leagues.iter().find(|l| softcore(&l.id)))
        .map(|l| l.id.clone())
        .unwrap_or_else(|| "Standard".into())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub const LEAGUES: &str = r##"{"result":[{"id":"Forbidden Rites","realm":"poe2","text":"Forbidden Rites"},
        {"id":"Runes of Aldur","realm":"poe2"},{"id":"HC Runes of Aldur","realm":"poe2"},{"id":"Standard","realm":"poe2"}]}"##;
    pub const STATS: &str = r##"{"result":[
        {"id":"pseudo","label":"Pseudo","entries":[
            {"id":"pseudo.pseudo_total_elemental_resistance","text":"+#% total Elemental Resistance","type":"pseudo"},
            {"id":"pseudo.pseudo_total_chaos_resistance","text":"+#% total to Chaos Resistance","type":"pseudo"},
            {"id":"pseudo.pseudo_total_life","text":"+# total maximum Life","type":"pseudo"}]},
        {"id":"explicit","label":"Explicit","entries":[
            {"id":"explicit.stat_3299347043","text":"# to maximum Life","type":"explicit"},
            {"id":"explicit.stat_4220027924","text":"#% to Cold Resistance","type":"explicit"},
            {"id":"explicit.stat_3372524247","text":"#% to Fire Resistance","type":"explicit"},
            {"id":"explicit.stat_2901986750","text":"#% to all Elemental Resistances","type":"explicit"},
            {"id":"explicit.stat_2923486259","text":"#% to Chaos Resistance","type":"explicit"},
            {"id":"explicit.stat_1509134228","text":"#% increased Physical Damage","type":"explicit"},
            {"id":"explicit.stat_1940865751","text":"Adds # to # Physical Damage (Local)","type":"explicit"},
            {"id":"explicit.stat_3032590688","text":"Adds # to # Physical Damage to Attacks","type":"explicit"},
            {"id":"explicit.stat_210067635","text":"#% increased Attack Speed (Local)","type":"explicit"},
            {"id":"explicit.stat_681332047","text":"#% increased Attack Speed","type":"explicit"},
            {"id":"explicit.stat_2891184298","text":"#% increased Cast Speed","type":"explicit"},
            {"id":"explicit.stat_691932474","text":"# to Accuracy Rating (Local)","type":"explicit"},
            {"id":"explicit.stat_803737631","text":"# to Accuracy Rating","type":"explicit"},
            {"id":"explicit.stat_3484657501","text":"# to Armour (Local)","type":"explicit"},
            {"id":"explicit.stat_809229260","text":"# to Armour","type":"explicit"},
            {"id":"explicit.stat_1062208444","text":"#% increased Armour (Local)","type":"explicit"},
            {"id":"explicit.stat_2866361420","text":"#% increased Armour","type":"explicit"},
            {"id":"explicit.stat_2451402625","text":"#% increased Armour and Evasion","type":"explicit"},
            {"id":"explicit.stat_2250533757","text":"#% increased Movement Speed","type":"explicit"},
            {"id":"explicit.stat_1","text":"#% increased Mana Regeneration Rate","type":"explicit"},
            {"id":"explicit.stat_2","text":"Grants 1 additional Skill Slot","type":"explicit"},
            {"id":"explicit.stat_77","text":"#% to Cold and Chaos Resistances","type":"explicit"},
            {"id":"explicit.stat_1967051901","text":"Loads an additional bolt","type":"explicit"},
            {"id":"explicit.stat_3","text":"Gain # Life per enemy killed","type":"explicit"},
            {"id":"explicit.stat_4","text":"#% chance to Avoid Chaos Damage from Hits","type":"explicit"},
            {"id":"explicit.stat_3762913035","text":"Unstable Breaches in Map spawn an additional Rare Monster when Stabilised","type":"explicit"},
            {"id":"explicit.stat_3240183538","text":"Map contains # additional Strongboxes","type":"explicit"},
            {"id":"explicit.stat_6","text":"Map contains an additional Shrine with #% more Rewards","type":"explicit"},
            {"id":"explicit.stat_7","text":"Expeditions contain 1 buried Strongbox in Map","type":"explicit"},
            {"id":"explicit.stat_8","text":"#% increased Gold found in Map (Gold Piles)","type":"explicit"},
            {"id":"explicit.stat_2541588185","text":"#% increased Duration (Charm)","type":"explicit"},
            {"id":"explicit.stat_1256719186","text":"#% increased Duration (Flask)","type":"explicit"},
            {"id":"explicit.stat_9","text":"Delirium Fog in Map dissipates #% faster","type":"explicit"},
            {"id":"explicit.stat_554899692","text":"# Charm Slot (Global)","type":"explicit"},
            {"id":"explicit.stat_2582079000","text":"Has # Charm Slot","type":"explicit"},
            {"id":"explicit.stat_2267564181","text":"Require # additional enemies to be Surrounded","type":"explicit"},
            {"id":"explicit.stat_924253255","text":"#% increased Slowing Potency of Debuffs on You","type":"explicit"},
            {"id":"explicit.stat_1555892157","text":"Wind Skills which can be boosted by Elemental Ground Surfaces have #% chance\nto count as being boosted by Ignited Ground","type":"explicit"}]},
        {"id":"implicit","label":"Implicit","entries":[
            {"id":"implicit.stat_3917489142","text":"#% increased Rarity of Items found","type":"implicit"},
            {"id":"implicit.stat_3299347043","text":"# to maximum Life","type":"implicit"},
            {"id":"implicit.stat_2219129443","text":"Adds an Otherworldy Breach to a Map \n# use remaining","type":"implicit"}]},
        {"id":"fractured","label":"Fractured","entries":[
            {"id":"fractured.stat_3299347043","text":"# to maximum Life","type":"fractured"}]},
        {"id":"desecrated","label":"Desecrated","entries":[
            {"id":"desecrated.stat_3299347043","text":"# to maximum Life","type":"desecrated"},
            {"id":"desecrated.stat_77","text":"#% to Cold and Chaos Resistances","type":"desecrated"}]},
        {"id":"crafted","label":"Crafted","entries":[
            {"id":"crafted.stat_2891184298","text":"#% increased Cast Speed","type":"crafted"}]},
        {"id":"rune","label":"Augment","entries":[
            {"id":"rune.stat_3372524247","text":"#% to Fire Resistance","type":"augment"}]}]}"##;
    pub const ITEMS: &str = r##"{"result":[{"id":"accessory","label":"Accessories","entries":[
        {"type":"Gold Ring"},{"type":"Ring"},{"type":"Iron Ring"},
        {"type":"Gold Ring","text":"Andvarius Gold Ring","name":"Andvarius","flags":{"unique":true}},
        {"type":"Gold Ring","text":"Old Gold Ring (Legacy)","name":"Old","disc":"legacy","flags":{"unique":true}}]}]}"##;
    pub const STATIC: &str = r##"{"result":[{"id":"Currency","label":"Currency","entries":[
        {"id":"exalted","text":"Exalted Orb","image":"/x.png"},{"id":"divine","text":"Divine Orb"}]},
        {"id":"UncutGems","label":"Uncut Gems","entries":[{"id":"sep","text":"Uncut Skill Gems"},
        {"id":"uncut-skill-gem-19","text":"Uncut Skill Gem (Level 19)"}]}]}"##;

    pub const FILTERS: &str = r##"{"result":[{"id":"status_filters","filters":[]},{"id":"type_filters","filters":[
        {"id":"category","option":{"options":[{"id":null,"text":"Any"},{"id":"weapon","text":"Any Weapon"},
        {"id":"weapon.onemelee","text":"Any One-Handed Melee Weapon"},{"id":"weapon.onesword","text":"One-Handed Sword"},
        {"id":"weapon.twomace","text":"Two-Handed Mace"},{"id":"weapon.warstaff","text":"Quarterstaff"},
        {"id":"weapon.staff","text":"Staff"},{"id":"weapon.bow","text":"Bow"},{"id":"armour.chest","text":"Body Armour"},
        {"id":"armour.gloves","text":"Gloves"},{"id":"armour.focus","text":"Focus"},{"id":"accessory.ring","text":"Ring"},
        {"id":"jewel","text":"Any Jewel"},{"id":"weapon.glaive","text":"Glaive"}]}},
        {"id":"rarity","option":{"options":[{"id":null,"text":"Any"}]}}]}]}"##;

    pub fn data() -> TradeData {
        let mut d = TradeData::from_json(LEAGUES, STATS, ITEMS, STATIC).unwrap();
        d.set_filters(FILTERS).unwrap();
        d
    }

    #[test]
    fn categories_by_the_sites_names() {
        let mut d = data();
        for (class, id) in [
            ("One Hand Swords", Some("weapon.onesword")),
            ("Two Hand Maces", Some("weapon.twomace")),
            ("Quarterstaves", Some("weapon.warstaff")),
            ("Staves", Some("weapon.staff")),
            ("Bows", Some("weapon.bow")),
            ("Body Armours", Some("armour.chest")),
            ("Gloves", Some("armour.gloves")),
            ("Foci", Some("armour.focus")),
            ("Rings", Some("accessory.ring")),
            ("Jewels", Some("jewel")),
            // A type a new league adds: found by name, no update needed.
            ("Glaives", Some("weapon.glaive")),
            ("Stackable Currency", None),
            ("", None),
        ] {
            assert_eq!(d.category_for(class), id, "{class}");
        }
        assert!(d.set_filters(r#"{"result":[]}"#).is_err());
    }

    #[test]
    fn base_types_in_names() {
        let d = data();
        assert_eq!(d.base_in("Gold Ring"), Some("Gold Ring"));
        assert_eq!(d.base_in("Exceptional Iron Ring"), Some("Iron Ring"));
        // The longest base in it, as whole words.
        assert_eq!(d.base_in("Shining Iron Ring of the Fox"), Some("Iron Ring"));
        assert_eq!(d.base_in("Ringmail"), None);
        assert_eq!(d.base_in("Masked Greathelm"), None);
        assert!(has_words("Superior Ring", "Ring") && !has_words("Iron Rings", "Ring") && !has_words("Ring", ""));
    }

    #[test]
    fn templates_and_numbers() {
        assert_eq!(template("+23 to maximum Life"), "# to maximum life");
        assert_eq!(template("Adds 5 to 10 Physical Damage"), "adds # to # physical damage");
        assert_eq!(template("+#% total Elemental Resistance"), "#% total elemental resistance");
        assert_eq!(numbers("Adds 5 to 10.5 Physical Damage"), vec![5.0, 10.5]);
        assert_eq!(numbers("-10% to Fire Resistance"), vec![-10.0]);
    }

    #[test]
    fn matches_lines_to_stats() {
        let d = data();
        let ex = ["explicit"];
        let m = d.match_text("+45 to maximum Life", &ex, Local::Never).unwrap();
        assert_eq!((m.stat.id.as_str(), m.value), ("explicit.stat_3299347043", Some(45.0)));
        // Weapons take the local stat, other items the global one.
        let m = d.match_text("Adds 10 to 20 Physical Damage", &ex, Local::Weapon).unwrap();
        assert_eq!((m.stat.id.as_str(), m.value), ("explicit.stat_1940865751", Some(15.0)));
        let m = d.match_text("12% increased Attack Speed", &ex, Local::Never).unwrap();
        assert_eq!(m.stat.id, "explicit.stat_681332047");
        let m = d.match_text("12% increased Attack Speed", &ex, Local::Weapon).unwrap();
        assert_eq!(m.stat.id, "explicit.stat_210067635");
        // Armour takes the local stat only for its defences and block: gloves' attack speed is the character's.
        let m = d.match_text("16% increased Attack Speed", &ex, Local::Armour).unwrap();
        assert_eq!(m.stat.id, "explicit.stat_681332047");
        let m = d.match_text("+295 to Accuracy Rating", &ex, Local::Armour).unwrap();
        assert_eq!(m.stat.id, "explicit.stat_803737631");
        let m = d.match_text("+295 to Accuracy Rating", &ex, Local::Weapon).unwrap();
        assert_eq!(m.stat.id, "explicit.stat_691932474");
        let m = d.match_text("40% increased Armour", &ex, Local::Armour).unwrap();
        assert_eq!(m.stat.id, "explicit.stat_1062208444");
        let m = d.match_text("40% increased Armour", &ex, Local::Never).unwrap();
        assert_eq!(m.stat.id, "explicit.stat_2866361420");
        // Only the local version exists: found even without the preference.
        let m = d.match_text("+40 to Armour", &ex, Local::Weapon).unwrap();
        assert_eq!(m.stat.id, "explicit.stat_3484657501");
        // "reduced" searches the "increased" stat with a negative value.
        let m = d.match_text("10% reduced Mana Regeneration Rate", &ex, Local::Never).unwrap();
        assert_eq!((m.stat.id.as_str(), m.value), ("explicit.stat_1", Some(-10.0)));
        // A stat without a number in its text carries no value.
        let m = d.match_text("Grants 1 additional Skill Slot", &ex, Local::Never).unwrap();
        assert_eq!(m.value, None);
        assert!(d.match_text("Something unknown 5", &ex, Local::Never).is_none());
        // Domains are tried in order.
        let m = d.match_text("+20 to maximum Life", &["implicit", "explicit"], Local::Never).unwrap();
        assert_eq!(m.stat.domain, "implicit");
    }

    #[test]
    fn other_wordings_of_a_stat() {
        let d = data();
        let ex = ["explicit"];
        // The site lists one wording of a stat and files the others under it, with their value even where its own
        // wording shows no number.
        let m = d.match_text("Loads 2 additional bolts", &ex, Local::Never).unwrap();
        assert_eq!((m.stat.id.as_str(), m.value), ("explicit.stat_1967051901", Some(2.0)));
        let m = d.match_text("Lose 5 Life per enemy killed", &ex, Local::Never).unwrap();
        assert_eq!((m.stat.id.as_str(), m.value), ("explicit.stat_3", Some(-5.0)));
        let m = d.match_text("Avoid Chaos Damage from Hits", &ex, Local::Never).unwrap();
        assert_eq!((m.stat.id.as_str(), m.value), ("explicit.stat_4", Some(100.0)));
        // The site's own wording still carries no value.
        assert_eq!(d.match_text("Loads an additional bolt", &ex, Local::Never).unwrap().value, None);

        // The Taming: three chances on four lines, filed as their mean under the wording with the first one.
        let lines = [
            "Wind Skills which can be boosted by Elemental Ground Surfaces have:",
            "32% chance to count as being boosted by Ignited Ground,",
            "34% chance to count as being boosted by Shocked Ground,",
            "46% chance to count as being boosted by Chilled Ground",
        ]
        .map(String::from);
        let hits = d.match_lines(&lines, &ex, Local::Never);
        assert_eq!(hits.len(), 1);
        let m = hits[0].1.clone().unwrap();
        assert_eq!(m.stat.id, "explicit.stat_1555892157");
        assert!((m.value.unwrap() - 112.0 / 3.0).abs() < 1e-9);
    }

    #[test]
    fn stats_where_less_is_better() {
        let d = data();
        let ex = ["explicit"];
        // "fewer" is the site's "additional" turned round: -4, where less is better.
        let m = d.match_text("Require 4 fewer enemies to be Surrounded", &ex, Local::Never).unwrap();
        assert_eq!((m.stat.id.as_str(), m.value), ("explicit.stat_2267564181", Some(-4.0)));
        assert!(lower_is_better(&m.stat.text));
        let m = d.match_text("15% reduced Slowing Potency of Debuffs on You", &ex, Local::Never).unwrap();
        assert_eq!((m.stat.id.as_str(), m.value), ("explicit.stat_924253255", Some(-15.0)));
        assert!(lower_is_better(&m.stat.text));
        // In a passive's radius and as a Bonded augment too.
        assert!(lower_is_better("Bonded: #% increased Slowing Potency of Debuffs on You"));
        assert!(lower_is_better(
            "Notable Passive Skills in Radius also grant #% increased Slowing Potency of Debuffs on You"
        ));
        // Others: more is better, a downside's negative value too ("Lose 5 Life per enemy killed").
        for text in [
            "# to maximum Life",
            "Gain # Life per enemy killed",
            "# to Level of all Skills with a Strength Requirement",
        ] {
            assert!(!lower_is_better(text), "{text}");
        }
    }

    #[test]
    fn counts_of_something_additional() {
        let d = data();
        let ex = ["explicit"];
        // A Breach Tablet's: the site lists the wording for one, and files the count under it.
        let m = d.match_text(
            "Unstable Breaches in Map spawn 2 additional Rare Monsters when Stabilised",
            &ex,
            Local::Never,
        );
        let m = m.unwrap();
        assert_eq!((m.stat.id.as_str(), m.value), ("explicit.stat_3762913035", Some(2.0)));
        // The other way round: "an additional" is one.
        let m = d.match_text("Map contains an additional Strongbox", &ex, Local::Never).unwrap();
        assert_eq!((m.stat.id.as_str(), m.value), ("explicit.stat_3240183538", Some(1.0)));
        let m = d.match_text("Map contains 3 additional Strongboxes", &ex, Local::Never).unwrap();
        assert_eq!(m.value, Some(3.0));
        // Another number on the line: the site's value is its own first number.
        let m = d.match_text("Map contains 2 additional Shrines with 15% more Rewards", &ex, Local::Never).unwrap();
        assert_eq!((m.stat.id.as_str(), m.value), ("explicit.stat_6", Some(15.0)));
        // The rest of the line still has to be the same.
        assert!(d.match_text("Map contains 2 additional Rare Chests", &ex, Local::Never).is_none());
        // A count the site writes as "1", in the singular.
        let m = d.match_text("Expeditions contain 2 buried Strongboxes in Map", &ex, Local::Never).unwrap();
        assert_eq!((m.stat.id.as_str(), m.value), ("explicit.stat_7", Some(2.0)));
        // A Breach Tablet's implicit: "10 uses remaining" on the item, "# use remaining" on the site.
        let lines = ["Adds an Otherworldy Breach to a Map", "10 uses remaining"].map(String::from);
        let hits = d.match_lines(&lines, &["implicit"], Local::Never);
        assert_eq!(hits.len(), 1);
        let m = hits[0].1.clone().unwrap();
        assert_eq!((m.stat.id.as_str(), m.value), ("implicit.stat_2219129443", Some(10.0)));
        // "slower" is "faster" turned round.
        let m = d.match_text("Delirium Fog in Map dissipates 20% slower", &ex, Local::Never).unwrap();
        assert_eq!((m.stat.id.as_str(), m.value), ("explicit.stat_9", Some(-20.0)));

        let key = |t: &str| {
            let k = plural_key(&template(t));
            (k.key, k.at, k.word)
        };
        assert_eq!(key("Contains 2 additional Abysses"), ("contain # additional abyss".into(), 0, false));
        assert_eq!(key("Contains an additional Abyss"), ("contain # additional abyss".into(), 0, true));
        assert_eq!(key("10% chance for an additional Ability"), ("#% chance for # additional ability".into(), 1, true));
        assert_eq!(key("Contains 2 additional Abilities").0, key("Contains an additional Ability").0);
        assert_eq!(key("+45 to maximum Life"), ("# to maximum life".into(), 0, false));
    }

    #[test]
    fn wordings_with_the_sites_note() {
        let d = data();
        let ex = ["explicit"];
        // The site writes "(Gold Piles)" after a tablet's gold, the game doesn't.
        let m = d.match_text("12% increased Gold found in Map", &ex, Local::Never).unwrap();
        assert_eq!((m.stat.id.as_str(), m.value), ("explicit.stat_8", Some(12.0)));
        // In the plural too.
        let m = d.match_text("+2 Charm Slots", &ex, Local::Never).unwrap();
        assert_eq!((m.stat.id.as_str(), m.value), ("explicit.stat_554899692", Some(2.0)));
        // Two stats with the same wording but their notes: neither.
        assert!(d.match_text("20% increased Duration", &ex, Local::Never).is_none());
        assert_eq!(without_note("#% increased duration (charm)"), Some("#% increased duration"));
        assert_eq!(without_note("# to armour (local)"), None);
        assert_eq!(without_note("# to armour"), None);
    }

    #[test]
    fn stat_wordings_file() {
        // The tool writes the app's templates: a wording it wrote differently would never be found.
        assert!(WORDINGS.len() > 100);
        for (text, sites) in WORDINGS.iter() {
            assert_eq!(&template(text), text);
            for (site, _) in sites {
                assert_eq!(&template(site), site);
                assert_ne!(site, text);
            }
        }
    }

    #[test]
    fn reference_lists() {
        let d = data();
        assert_eq!(d.leagues.len(), 4);
        assert_eq!(d.uniques_for_base("Gold Ring").len(), 1);
        assert_eq!(d.exchange_by_text("exalted orb").unwrap().id, "exalted");
        assert_eq!(d.exchange_by_text("Uncut Skill Gem (Level 19)").unwrap().group, "UncutGems");
        assert!(d.exchange_by_text("Uncut Skill Gems").is_none());
        let indexed = vec!["Runes of Aldur".to_string()];
        assert_eq!(pick_league(&d.leagues, &indexed), "Runes of Aldur");
        assert_eq!(pick_league(&d.leagues, &[]), "Forbidden Rites");
        assert_eq!(pick_league(&[], &[]), "Standard");
    }
}

/// Checks the matcher against a real data dump: `POVER_TRADE_DATA=<folder with leagues/stats/items/static.json>
/// cargo test -p pover-core real_data -- --ignored --nocapture`.
#[cfg(test)]
mod real_data {
    use super::*;

    #[test]
    #[ignore]
    fn real_data() {
        let dir = std::env::var("POVER_TRADE_DATA").expect("POVER_TRADE_DATA");
        let read = |f: &str| std::fs::read_to_string(format!("{dir}/{f}.json")).unwrap();
        let d = TradeData::from_json(&read("leagues"), &read("stats"), &read("items"), &read("static")).unwrap();
        let lines = [
            ("+102 to maximum Life", false),
            ("+30% to Cold Resistance", false),
            ("+8% to all Elemental Resistances", false),
            ("+12% to Chaos Resistance", false),
            ("23% increased Cast Speed", false),
            ("+15 to Dexterity", false),
            ("+25 to Strength", false),
            ("+18 to Intelligence", false),
            ("+50 to maximum Mana", false),
            ("35% increased Movement Speed", true),
            ("+45 to maximum Energy Shield", true),
            ("45% increased Physical Damage", true),
            ("Adds 10 to 20 Physical Damage", true),
            ("Adds 5 to 9 Fire Damage to Attacks", false),
            ("+2 to Level of all Projectile Skills", false),
            ("+1 to Level of all Minion Skills", false),
            ("+2 to Level of all Spell Skills", false),
            ("+65 to Accuracy Rating", true),
            ("Gain 12% of Damage as Extra Fire Damage", false),
            ("Leeches 6% of Physical Damage as Life", true),
            ("15% increased Rarity of Items found", false),
            ("+25 to Spirit", false),
            ("+40% to Critical Damage Bonus", false),
            ("+1.5% to Critical Hit Chance", true),
            ("30% increased Spell Damage", false),
            ("20% increased Armour", true),
            ("+100 to Armour", true),
            ("+50 to Evasion Rating", true),
            ("12% increased Attack Speed", true),
            ("10% reduced Attribute Requirements", true),
            ("Recover 3% of maximum Life on Kill", false),
            ("Gain 3 Life per Enemy Killed", false),
            ("8% increased maximum Life", false),
            ("+20 to all Attributes", false),
            ("10% increased Global Defences", false),
            ("+1 to Maximum Endurance Charges", false),
        ];
        let mut missing = 0;
        for (l, local) in lines {
            match d.match_text(l, &["explicit"], if local { Local::Weapon } else { Local::Never }) {
                Some(m) => println!("ok   {l:45} -> {} [{}] {:?}", m.stat.id, m.stat.text, m.value),
                None => {
                    missing += 1;
                    println!("MISS {l}");
                }
            }
        }
        println!(
            "{missing} missing, {} leagues, {} uniques, {} exchange items",
            d.leagues.len(),
            d.uniques.len(),
            d.exchange.len()
        );
    }
}
