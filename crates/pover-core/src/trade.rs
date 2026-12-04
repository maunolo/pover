//! Price check on the official trade site (modelled on Exiled Exchange 2): a copied item becomes a set of
//! filters the player can adjust, then a search body; the answers become listings and a price estimate.
//! Items sold in bulk (currency, runes, fragments...) use the exchange instead.
//!
//! Defaults: rare items search by category and modifiers (each at 90% of its roll), magic and normal items by
//! base, uniques by name. Weapon damage and armour defences become DPS and defence filters, which already sum
//! the local modifiers; elemental resistances become one "total elemental resistance" filter.

use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::item::{ModKind, ParsedItem, encode};
use crate::trade_data::{ExchangeItem, StatMatch, TradeData};

pub const SITE: &str = "https://www.pathofexile.com";
/// Listings fetched per request (the site's maximum).
pub const FETCH_PAGE: usize = 10;

/// Which listings to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ListingStatus {
    /// Instant buyout and online sellers.
    #[default]
    Available,
    /// Instant buyout only.
    Securable,
    /// Online sellers (in person).
    Online,
    Any,
}

impl ListingStatus {
    pub const ALL: [ListingStatus; 4] = [Self::Available, Self::Securable, Self::Online, Self::Any];

    fn option(self) -> &'static str {
        match self {
            Self::Available => "available",
            Self::Securable => "securable",
            Self::Online => "online",
            Self::Any => "any",
        }
    }

    /// The exchange has no instant buyout: online sellers, or everyone.
    fn exchange_option(self) -> &'static str {
        if self == Self::Any { "any" } else { "online" }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Available => "Instant + online",
            Self::Securable => "Instant buyout",
            Self::Online => "Online in person",
            Self::Any => "Any",
        }
    }
}

// ---------------------------------------------------------------- filters

/// What a filter searches: a stat id, or an item property ("equipment_filters" / "pdps").
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    Stat(String),
    Prop { group: &'static str, field: &'static str },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FilterGroup {
    Property,
    Pseudo,
    Enchant,
    Implicit,
    Explicit,
    Fractured,
    Desecrated,
    Rune,
    Skill,
}

impl FilterGroup {
    pub fn label(self) -> &'static str {
        match self {
            Self::Property => "Property",
            Self::Pseudo => "Total",
            Self::Enchant => "Enchant",
            Self::Implicit => "Implicit",
            Self::Explicit => "",
            Self::Fractured => "Fractured",
            Self::Desecrated => "Desecrated",
            Self::Rune => "Augment",
            Self::Skill => "Skill",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Filter {
    pub target: Target,
    pub group: FilterGroup,
    /// As the item shows it ("+45 to maximum Life"), or the property name.
    pub label: String,
    /// The item's own value.
    pub value: Option<f64>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub enabled: bool,
    pub tier: Option<u32>,
}

impl Filter {
    fn new(target: Target, group: FilterGroup, label: String, value: Option<f64>) -> Self {
        Self { target, group, label, value, min: None, max: None, enabled: true, tier: None }
    }

    /// Min at `1 - spread` of the item's value (values below zero keep no bound).
    pub fn set_spread(&mut self, spread: f64) {
        self.min = self.value.filter(|v| *v > 0.0).map(|v| round_down(v * (1.0 - spread.clamp(0.0, 0.9))));
        self.max = None;
    }

    /// Step for the − / + buttons: about 5% of the value, at least 1 (0.1 for small decimals).
    pub fn step(&self) -> f64 {
        let v = self.value.or(self.min).unwrap_or(1.0).abs();
        if v < 2.0 && v.fract() != 0.0 { 0.1 } else { (v * 0.05).round().max(1.0) }
    }
}

fn round_down(v: f64) -> f64 {
    if v.abs() >= 10.0 || v.fract() == 0.0 { v.floor() } else { (v * 10.0).floor() / 10.0 }
}

/// Short number: "35", "1.25", "0.4".
pub fn format_number(v: f64) -> String {
    if v.fract() == 0.0 || v.abs() >= 100.0 {
        format!("{:.0}", v.round())
    } else if v.abs() >= 10.0 {
        format!("{v:.1}").trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        format!("{v:.2}").trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

// ---------------------------------------------------------------- item → query

/// Trade category of an item class ("Bows" → "weapon.bow").
pub fn category_of(item_class: &str) -> Option<&'static str> {
    const TABLE: &[(&str, &str)] = &[
        ("one hand sword", "weapon.onesword"),
        ("one hand axe", "weapon.oneaxe"),
        ("one hand mace", "weapon.onemace"),
        ("two hand sword", "weapon.twosword"),
        ("two hand axe", "weapon.twoaxe"),
        ("two hand mace", "weapon.twomace"),
        ("quarterstaves", "weapon.warstaff"),
        ("quarterstaff", "weapon.warstaff"),
        ("claw", "weapon.claw"),
        ("dagger", "weapon.dagger"),
        ("spear", "weapon.spear"),
        ("flail", "weapon.flail"),
        ("crossbow", "weapon.crossbow"),
        ("bow", "weapon.bow"),
        ("wand", "weapon.wand"),
        ("sceptre", "weapon.sceptre"),
        ("talisman", "weapon.talisman"),
        ("fishing rod", "weapon.rod"),
        ("stave", "weapon.staff"),
        ("staff", "weapon.staff"),
        ("helmet", "armour.helmet"),
        ("body armour", "armour.chest"),
        ("glove", "armour.gloves"),
        ("boot", "armour.boots"),
        ("quiver", "armour.quiver"),
        ("shield", "armour.shield"),
        ("foci", "armour.focus"),
        ("focus", "armour.focus"),
        ("buckler", "armour.buckler"),
        ("amulet", "accessory.amulet"),
        ("belt", "accessory.belt"),
        ("ring", "accessory.ring"),
        ("support gem", "gem.supportgem"),
        ("meta gem", "gem.metagem"),
        ("skill gem", "gem.activegem"),
        ("jewel", "jewel"),
        ("life flask", "flask.life"),
        ("mana flask", "flask.mana"),
        ("charm", "flask.charm"),
        ("waystone", "map.waystone"),
        ("map fragment", "map.fragment"),
        ("logbook", "map.logbook"),
        ("breachstone", "map.breachstone"),
        ("pinnacle key", "map.bosskey"),
        ("tablet", "map.tablet"),
        ("ultimatum", "map.ultimatum"),
        ("barya", "map.barya"),
        ("relic", "sanctum.relic"),
        ("omen", "currency.omen"),
        ("soul core", "currency.soulcore"),
        ("idol", "currency.idol"),
        ("rune", "currency.rune"),
    ];
    let c = item_class.to_lowercase();
    TABLE.iter().find(|(k, _)| c.contains(k)).map(|(_, v)| *v)
}

static RANGE_PAIR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\d+(?:\.\d+)?)-(\d+(?:\.\d+)?)").unwrap());
static FIRST_NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d+(?:\.\d+)?").unwrap());

/// Sum of the averages of "a-b" ranges ("5-10, 3-30" → 24).
fn avg_damage(text: &str) -> f64 {
    RANGE_PAIR
        .captures_iter(text)
        .filter_map(|c| Some((c[1].parse::<f64>().ok()? + c[2].parse::<f64>().ok()?) / 2.0))
        .sum()
}

fn first_number(text: &str) -> Option<f64> {
    FIRST_NUMBER.find(text).and_then(|m| m.as_str().parse().ok())
}

/// Weapon damage per second: (physical, elemental, chaos).
pub fn weapon_dps(item: &ParsedItem) -> Option<(f64, f64, f64)> {
    let aps = item.property("Attacks per Second").and_then(first_number)?;
    let (mut phys, mut ele, mut chaos) = (0.0, 0.0, 0.0);
    for (label, value) in &item.properties {
        let l = label.to_lowercase();
        if !l.ends_with("damage") {
            continue;
        }
        let avg = avg_damage(value);
        if l.starts_with("physical") {
            phys += avg;
        } else if l.starts_with("chaos") {
            chaos += avg;
        } else if ["fire", "cold", "lightning", "elemental"].iter().any(|e| l.starts_with(e)) {
            ele += avg;
        }
    }
    let r = |v: f64| (v * aps * 10.0).round() / 10.0;
    Some((r(phys), r(ele), r(chaos)))
}

fn mod_group(kind: ModKind, fractured: bool, desecrated: bool) -> FilterGroup {
    if fractured {
        return FilterGroup::Fractured;
    }
    if desecrated {
        return FilterGroup::Desecrated;
    }
    match kind {
        ModKind::Implicit => FilterGroup::Implicit,
        ModKind::Rune => FilterGroup::Rune,
        ModKind::Enchant => FilterGroup::Enchant,
        ModKind::Desecrated => FilterGroup::Desecrated,
        _ => FilterGroup::Explicit,
    }
}

/// Trade domains to try for a modifier group, best first.
fn domains(group: FilterGroup) -> &'static [&'static str] {
    match group {
        FilterGroup::Implicit => &["implicit", "explicit", "skill"],
        FilterGroup::Rune => &["rune", "explicit"],
        FilterGroup::Enchant => &["enchant", "explicit", "implicit"],
        FilterGroup::Fractured => &["fractured", "explicit"],
        FilterGroup::Desecrated => &["desecrated", "explicit"],
        _ => &["explicit", "skill", "implicit", "desecrated", "sanctum"],
    }
}

/// How an elemental resistance stat counts: (number of elements, is chaos). `None` for other stats.
fn resistance_of(stat_text: &str) -> Option<(f64, bool)> {
    let t = stat_text.to_lowercase();
    if !t.starts_with("#% to ") || !t.contains("resistance") || t.contains("maximum") {
        return None;
    }
    if t.contains("chaos") {
        return Some((0.0, true));
    }
    if t.contains("all elemental") {
        return Some((3.0, false));
    }
    let n = ["fire", "cold", "lightning"].iter().filter(|e| t.contains(*e)).count() as f64;
    (n > 0.0).then_some((n, false))
}

/// The search the player can adjust before (and after) asking the trade site.
#[derive(Debug, Clone, PartialEq)]
pub struct PriceQuery {
    /// Unique name, searched with the base.
    pub name: Option<String>,
    pub base: String,
    /// Search this exact base; otherwise the whole category.
    pub by_base: bool,
    pub category: Option<&'static str>,
    pub rarity: Option<&'static str>,
    /// `Some(x)`: only items whose corrupted state is x.
    pub corrupted: Option<bool>,
    pub identified: Option<bool>,
    pub filters: Vec<Filter>,
    /// Modifier lines the trade site has no stat for.
    pub unmatched: Vec<String>,
    /// Unidentified unique: the uniques this base can be.
    pub unique_choices: Vec<String>,
}

impl PriceQuery {
    /// Applies a new spread to every filter with a value.
    pub fn set_spread(&mut self, spread: f64) {
        for f in &mut self.filters {
            f.set_spread(spread);
        }
    }

    /// The JSON body for `/api/trade2/search`.
    pub fn search_body(&self, status: ListingStatus) -> Value {
        let mut stats = Vec::new();
        let mut groups: serde_json::Map<String, Value> = serde_json::Map::new();
        let mut put = |group: &str, field: &str, value: Value| {
            let g = groups.entry(group.to_string()).or_insert_with(|| json!({ "filters": {} }));
            g["filters"][field] = value;
        };
        let range = |f: &Filter| {
            let mut v = serde_json::Map::new();
            if let Some(min) = f.min {
                v.insert("min".into(), json!(min));
            }
            if let Some(max) = f.max {
                v.insert("max".into(), json!(max));
            }
            Value::Object(v)
        };
        for f in self.filters.iter().filter(|f| f.enabled) {
            match &f.target {
                Target::Stat(id) => stats.push(json!({ "id": id, "value": range(f), "disabled": false })),
                Target::Prop { group, field } => put(group, field, range(f)),
            }
        }
        if let Some(cat) = self.category.filter(|_| !self.by_base) {
            put("type_filters", "category", json!({ "option": cat }));
        }
        if let Some(r) = self.rarity {
            put("type_filters", "rarity", json!({ "option": r }));
        }
        if let Some(c) = self.corrupted {
            put("misc_filters", "corrupted", json!({ "option": if c { "true" } else { "false" } }));
        }
        if let Some(i) = self.identified {
            put("misc_filters", "identified", json!({ "option": if i { "true" } else { "false" } }));
        }
        let mut query = json!({
            "status": { "option": status.option() },
            "stats": [{ "type": "and", "filters": stats }],
        });
        if let Some(name) = &self.name {
            query["name"] = json!(name);
            query["type"] = json!(self.base);
        } else if self.by_base && !self.base.is_empty() {
            query["type"] = json!(self.base);
        }
        if !groups.is_empty() {
            query["filters"] = Value::Object(groups);
        }
        json!({ "query": query, "sort": { "price": "asc" } })
    }
}

/// Builds the default search for an item.
pub fn build_query(item: &ParsedItem, data: &TradeData, spread: f64) -> PriceQuery {
    let category = category_of(&item.item_class);
    let cat = category.unwrap_or("");
    let is_weapon = cat.starts_with("weapon.");
    let is_armour = cat.starts_with("armour.") && cat != "armour.quiver";
    let prefer_local = is_weapon || is_armour;
    let unique = item.rarity == "Unique";
    let rare = item.rarity == "Rare";
    let gem = cat.starts_with("gem.") || item.rarity == "Gem";

    let mut q = PriceQuery {
        name: None,
        base: if item.base.is_empty() { item.name.clone() } else { item.base.clone() },
        by_base: true,
        category,
        rarity: None,
        corrupted: None,
        identified: None,
        filters: Vec::new(),
        unmatched: Vec::new(),
        unique_choices: Vec::new(),
    };
    match item.rarity.as_str() {
        "Unique" if item.unidentified => {
            q.rarity = Some("unique");
            q.unique_choices = data.uniques_for_base(&q.base).into_iter().map(|u| u.name.clone()).collect();
            if q.unique_choices.len() == 1 {
                q.name = q.unique_choices.first().cloned();
            }
        }
        "Unique" => {
            q.rarity = Some("unique");
            q.name = Some(item.name.clone());
        }
        "Rare" => {
            q.rarity = Some("nonunique");
            // Rares sell on their modifiers: any base of the category (waystones stay by tier).
            q.by_base = category.is_none() || item.unidentified;
        }
        "Magic" => q.rarity = Some("magic"),
        "Normal" => q.rarity = Some("normal"),
        _ => {}
    }
    if item.corrupted {
        q.corrupted = Some(true);
    } else if unique || gem {
        q.corrupted = Some(false);
    }
    if item.unidentified {
        q.identified = Some(false);
    }

    // ---- properties
    let mut props = Vec::new();
    let mut prop = |group: &'static str, field: &'static str, label: &str, value: f64, enabled: bool| {
        let mut f = Filter::new(Target::Prop { group, field }, FilterGroup::Property, label.into(), Some(value));
        f.enabled = enabled;
        props.push(f);
    };
    let mut local_summed = (false, false); // (weapon damage, armour defences) covered by property filters
    if is_weapon && let Some((p, e, c)) = weapon_dps(item) {
        let total = p + e + c;
        if total > 0.0 {
            let main_phys = p >= e;
            prop("equipment_filters", "dps", "Total DPS", total, false);
            if p > 0.0 {
                prop("equipment_filters", "pdps", "Physical DPS", p, rare && main_phys);
            }
            if e > 0.0 {
                prop("equipment_filters", "edps", "Elemental DPS", e, rare && !main_phys);
            }
            local_summed.0 = rare;
        }
    }
    if is_armour {
        for (label, field, name) in
            [("Armour", "ar", "Armour"), ("Evasion Rating", "ev", "Evasion"), ("Energy Shield", "es", "Energy Shield")]
        {
            if let Some(v) = item.property(label).and_then(first_number) {
                prop("equipment_filters", field, name, v, rare);
                local_summed.1 |= rare;
            }
        }
        if let Some(v) = item.property("Block chance").and_then(first_number) {
            prop("equipment_filters", "block", "Block", v, false);
        }
    }
    if let Some(v) = item.property("Spirit").and_then(first_number) {
        prop("equipment_filters", "spirit", "Spirit", v, false);
    }
    if let Some(v) = item.property("Waystone Tier").and_then(first_number) {
        prop("map_filters", "map_tier", "Waystone tier", v, true);
        q.by_base = false;
    }
    if gem && let Some(v) = item.property("Level").and_then(first_number) {
        prop("misc_filters", "gem_level", "Gem level", v, true);
    }
    if let Some(qual) = item.quality.filter(|q| *q > 0) {
        prop("type_filters", "quality", "Quality", qual as f64, gem);
    }
    if item.sockets > 0 && !gem {
        prop("equipment_filters", "rune_sockets", "Augment sockets", item.sockets as f64, false);
    }
    if let Some(ilvl) = item.item_level.filter(|_| !gem && !unique) {
        let base_item = matches!(item.rarity.as_str(), "Normal" | "Magic") || item.unidentified;
        let mut f = Filter::new(
            Target::Prop { group: "type_filters", field: "ilvl" },
            FilterGroup::Property,
            "Item level".into(),
            Some(ilvl as f64),
        );
        f.enabled = base_item && item.mods.iter().all(|m| m.kind != ModKind::Prefix && m.kind != ModKind::Suffix);
        f.min = Some(ilvl as f64);
        props.push(f);
    }
    for f in &mut props {
        if f.min.is_none() {
            // Item level and tiers are exact minimums; numbers that roll get the spread.
            let exact = matches!(&f.target, Target::Prop { field: "gem_level" | "map_tier" | "rune_sockets", .. });
            if exact { f.min = f.value } else { f.set_spread(spread) }
        }
    }

    // ---- modifiers
    let mut stats: Vec<Filter> = Vec::new();
    let mut ele_res = (0.0, 0usize);
    let mut chaos_res = (0.0, 0usize);
    let mut life = (0.0, 0usize);
    for m in &item.mods {
        let group = mod_group(m.kind, m.fractured, m.desecrated);
        for (line, hit) in data.match_lines(&m.lines, domains(group), prefer_local) {
            let Some(StatMatch { stat, value }) = hit else {
                q.unmatched.push(line);
                continue;
            };
            let group = match stat.domain.as_str() {
                "skill" => FilterGroup::Skill,
                _ => group,
            };
            let mut f = Filter::new(Target::Stat(stat.id.clone()), group, line, value);
            f.tier = m.tier;
            f.set_spread(spread);
            let text = stat.text.to_lowercase();
            let local = text.ends_with("(local)");
            // Weapon damage stats are local on a weapon even when the site does not say so.
            let weapon_damage = (local && (text.contains("damage") || text.contains("attack speed")))
                || (text.starts_with("adds # to #") && !text.contains(" to attacks") && !text.contains(" to spells"))
                || text == "#% increased physical damage";
            let defence = local && ["armour", "evasion", "energy shield"].iter().any(|d| text.contains(d));
            let summed_by_props = (local_summed.0 && weapon_damage) || (local_summed.1 && defence);
            f.enabled = match group {
                FilterGroup::Implicit | FilterGroup::Rune | FilterGroup::Skill => false,
                _ => !unique && !summed_by_props,
            };
            if let (Some(v), Some((n, chaos))) = (value, resistance_of(&stat.text)) {
                if chaos {
                    chaos_res = (chaos_res.0 + v, chaos_res.1 + 1);
                } else {
                    ele_res = (ele_res.0 + v * n, ele_res.1 + 1);
                }
            }
            if let Some(v) = value.filter(|_| text == "# to maximum life") {
                life = (life.0 + v, life.1 + 1);
            }
            stats.push(f);
        }
    }

    // ---- totals: one filter for resistances (and life from several sources)
    let mut pseudo = Vec::new();
    let mut add_total = |text: &str, value: f64, replaces: &dyn Fn(&Filter) -> bool, stats: &mut Vec<Filter>| {
        let Some(stat) = data.stat_by_text("pseudo", text) else {
            return;
        };
        let mut f = Filter::new(
            Target::Stat(stat.id.clone()),
            FilterGroup::Pseudo,
            stat.text.replace('#', &format_number(value)),
            Some(value),
        );
        f.set_spread(spread);
        f.enabled = !unique;
        for s in stats.iter_mut().filter(|s| replaces(s)) {
            s.enabled = false;
        }
        pseudo.push(f);
    };
    let stat_text = |f: &Filter| match &f.target {
        Target::Stat(id) => data.stat_text(id).map(str::to_lowercase).unwrap_or_default(),
        _ => String::new(),
    };
    if ele_res.1 > 0 && !unique {
        let is_ele = |f: &Filter| resistance_of(&stat_text(f)).is_some_and(|(n, c)| n > 0.0 && !c);
        add_total("+#% total Elemental Resistance", ele_res.0, &is_ele, &mut stats);
    }
    if chaos_res.1 > 1 && !unique {
        let is_chaos = |f: &Filter| resistance_of(&stat_text(f)).is_some_and(|(_, c)| c);
        add_total("+#% total to Chaos Resistance", chaos_res.0, &is_chaos, &mut stats);
    }
    if life.1 > 1 && !unique {
        let is_life = |f: &Filter| stat_text(f) == "# to maximum life";
        add_total("+# total maximum Life", life.0, &is_life, &mut stats);
    }

    q.filters = props;
    q.filters.extend(pseudo);
    stats.sort_by_key(|f| f.group);
    q.filters.extend(stats);
    q
}

// ---------------------------------------------------------------- bulk exchange

/// The exchange item an item is (currency, runes, fragments, normal waystones...), if any.
pub fn exchange_item<'a>(item: &ParsedItem, data: &'a TradeData) -> Option<&'a ExchangeItem> {
    if matches!(item.rarity.as_str(), "Magic" | "Rare" | "Unique") {
        return None;
    }
    let mut names = vec![item.name.clone(), item.base.clone()];
    if let Some(level) = item.property("Level").and_then(first_number) {
        names.push(format!("{} (Level {level})", item.name));
    }
    names.iter().filter(|n| !n.is_empty()).find_map(|n| data.exchange_by_text(n))
}

/// The JSON body for `/api/trade2/exchange`: sellers of `want` who take `have`.
pub fn exchange_body(want: &str, have: &[&str], status: ListingStatus) -> Value {
    json!({
        "query": { "status": { "option": status.exchange_option() }, "have": have, "want": [want] },
        "sort": { "have": "asc" },
        "engine": "new",
    })
}

// ---------------------------------------------------------------- answers

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SellerStatus {
    Online,
    Afk,
    Offline,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Price {
    pub amount: f64,
    pub currency: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Listing {
    pub id: String,
    pub price: Option<Price>,
    pub seller: String,
    pub character: Option<String>,
    pub status: SellerStatus,
    /// Bought on the site without meeting the seller (gold fee).
    pub instant: bool,
    pub fee: Option<u32>,
    /// When it was listed (ISO 8601).
    pub indexed: String,
    pub whisper: Option<String>,
    pub name: String,
    pub ilvl: Option<u32>,
    pub corrupted: bool,
    pub mods: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SearchResult {
    pub id: String,
    pub total: u32,
    pub ids: Vec<String>,
}

#[derive(Deserialize)]
struct SiteError {
    error: SiteErrorBody,
}

#[derive(Deserialize)]
struct SiteErrorBody {
    #[serde(default)]
    message: String,
}

/// The message of an error answer (`{"error":{"code":2,"message":"..."}}`), if it is one.
pub fn site_error(text: &str) -> Option<String> {
    serde_json::from_str::<SiteError>(text).ok().map(|e| e.error.message)
}

pub fn parse_search(text: &str) -> Result<SearchResult, String> {
    if let Some(msg) = site_error(text) {
        return Err(msg);
    }
    let v: Value = serde_json::from_str(text).map_err(|e| format!("bad answer: {e}"))?;
    let ids: Vec<String> = v["result"]
        .as_array()
        .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
        .unwrap_or_default();
    Ok(SearchResult {
        id: v["id"].as_str().unwrap_or_default().to_string(),
        total: v["total"].as_u64().unwrap_or(ids.len() as u64) as u32,
        ids,
    })
}

fn seller_status(account: &Value) -> SellerStatus {
    match &account["online"] {
        Value::Null => SellerStatus::Offline,
        o if o["status"].as_str() == Some("afk") => SellerStatus::Afk,
        _ => SellerStatus::Online,
    }
}

fn mod_texts(item: &Value) -> Vec<String> {
    let mut out = Vec::new();
    for key in ["enchantMods", "implicitMods", "fracturedMods", "explicitMods", "desecratedMods", "runeMods"] {
        for m in item[key].as_array().into_iter().flatten() {
            let text = m.as_str().or_else(|| m["description"].as_str()).unwrap_or_default();
            if !text.is_empty() {
                out.push(text.to_string());
            }
        }
    }
    out
}

pub fn parse_fetch(text: &str) -> Result<Vec<Listing>, String> {
    if let Some(msg) = site_error(text) {
        return Err(msg);
    }
    let v: Value = serde_json::from_str(text).map_err(|e| format!("bad answer: {e}"))?;
    let mut out = Vec::new();
    for r in v["result"].as_array().into_iter().flatten().filter(|r| !r.is_null()) {
        let l = &r["listing"];
        let item = &r["item"];
        let price = l["price"]["amount"]
            .as_f64()
            .map(|amount| Price { amount, currency: l["price"]["currency"].as_str().unwrap_or_default().to_string() });
        let name = [item["name"].as_str(), item["typeLine"].as_str()]
            .into_iter()
            .flatten()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        let fee = l["fee"].as_u64().map(|f| f as u32);
        out.push(Listing {
            id: r["id"].as_str().unwrap_or_default().to_string(),
            price,
            seller: l["account"]["name"].as_str().unwrap_or_default().to_string(),
            character: l["account"]["lastCharacterName"].as_str().map(String::from),
            status: seller_status(&l["account"]),
            instant: fee.is_some() || l["whisper"].is_null(),
            fee,
            indexed: l["indexed"].as_str().unwrap_or_default().to_string(),
            whisper: l["whisper"].as_str().map(String::from),
            name,
            ilvl: item["ilvl"].as_u64().map(|i| i as u32),
            corrupted: item["corrupted"].as_bool().unwrap_or(false),
            mods: mod_texts(item),
        });
    }
    Ok(out)
}

/// One seller's offer on the exchange: `pay` of `pay_currency` for `get` of the item.
#[derive(Debug, Clone, PartialEq)]
pub struct Offer {
    pub seller: String,
    pub character: Option<String>,
    pub status: SellerStatus,
    pub indexed: String,
    pub pay: f64,
    pub pay_currency: String,
    pub get: f64,
    pub get_currency: String,
    pub stock: u32,
    pub whisper: Option<String>,
}

impl Offer {
    /// Price of one item, in the paid currency.
    pub fn rate(&self) -> f64 {
        if self.get > 0.0 { self.pay / self.get } else { f64::INFINITY }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExchangeResult {
    pub id: String,
    pub total: u32,
    pub offers: Vec<Offer>,
}

pub fn parse_exchange(text: &str) -> Result<ExchangeResult, String> {
    if let Some(msg) = site_error(text) {
        return Err(msg);
    }
    let v: Value = serde_json::from_str(text).map_err(|e| format!("bad answer: {e}"))?;
    let entries: Vec<&Value> = match &v["result"] {
        Value::Object(map) => map.values().collect(),
        Value::Array(list) => list.iter().collect(),
        _ => Vec::new(),
    };
    let mut offers = Vec::new();
    for e in entries {
        let l = &e["listing"];
        for o in l["offers"].as_array().into_iter().flatten() {
            let (ex, it) = (&o["exchange"], &o["item"]);
            let pay = ex["amount"].as_f64().unwrap_or(0.0);
            let get = it["amount"].as_f64().unwrap_or(0.0);
            let fill = |w: &Value, n: f64| w.as_str().map(|w| w.replace("{0}", &format_number(n)));
            let whisper = match (l["whisper"].as_str(), fill(&it["whisper"], get), fill(&ex["whisper"], pay)) {
                (Some(t), Some(item_part), Some(pay_part)) => {
                    Some(t.replace("{0}", &item_part).replace("{1}", &pay_part))
                }
                _ => None,
            };
            offers.push(Offer {
                seller: l["account"]["name"].as_str().unwrap_or_default().to_string(),
                character: l["account"]["lastCharacterName"].as_str().map(String::from),
                status: seller_status(&l["account"]),
                indexed: l["indexed"].as_str().unwrap_or_default().to_string(),
                pay,
                pay_currency: ex["currency"].as_str().unwrap_or_default().to_string(),
                get,
                get_currency: it["currency"].as_str().unwrap_or_default().to_string(),
                stock: it["stock"].as_u64().unwrap_or(0) as u32,
                whisper,
            });
        }
    }
    Ok(ExchangeResult {
        id: v["id"].as_str().unwrap_or_default().to_string(),
        total: v["total"].as_u64().unwrap_or(offers.len() as u64) as u32,
        offers,
    })
}

// ---------------------------------------------------------------- estimate and display

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Confidence {
    Low,
    Medium,
    High,
}

impl Confidence {
    pub fn label(self) -> &'static str {
        match self {
            Self::Low => "low confidence",
            Self::Medium => "medium confidence",
            Self::High => "high confidence",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Estimate {
    pub value: f64,
    pub low: f64,
    pub high: f64,
    pub count: usize,
    pub confidence: Confidence,
}

/// Value of an item from the cheapest listings (all in one currency): the median of up to 10, after dropping
/// listings far below the next one (price fixing, mistakes).
pub fn estimate(prices: &[f64]) -> Option<Estimate> {
    let mut p: Vec<f64> = prices.iter().copied().filter(|v| v.is_finite() && *v > 0.0).collect();
    p.sort_by(f64::total_cmp);
    while p.len() >= 4 && p[0] < p[1] * 0.5 {
        p.remove(0);
    }
    let n = p.len().min(10);
    if n == 0 {
        return None;
    }
    let s = &p[..n];
    let value = if n % 2 == 1 { s[n / 2] } else { (s[n / 2 - 1] + s[n / 2]) / 2.0 };
    let (low, high) = (s[0], s[n - 1]);
    let spread = high / low;
    let confidence = if n >= 8 && spread <= 2.0 {
        Confidence::High
    } else if n >= 4 && spread <= 4.0 {
        Confidence::Medium
    } else {
        Confidence::Low
    };
    Some(Estimate { value, low, high, count: n, confidence })
}

/// Short currency name for prices ("exalted" → "ex").
pub fn currency_short(id: &str) -> &str {
    match id {
        "exalted" => "ex",
        "divine" => "div",
        "chaos" => "chaos",
        "transmute" => "trans",
        "aug" => "aug",
        "alch" => "alch",
        "regal" => "regal",
        "vaal" => "vaal",
        "annul" => "annul",
        "mirror" => "mirror",
        other => other,
    }
}

/// Seconds since the Unix epoch of an ISO 8601 time ("2026-06-23T13:37:16Z" or "+00:00").
pub fn iso_to_unix(iso: &str) -> Option<i64> {
    let b = iso.as_bytes();
    if b.len() < 19 {
        return None;
    }
    let n = |a: usize, z: usize| iso.get(a..z)?.parse::<i64>().ok();
    let (y, mo, d, h, mi, s) = (n(0, 4)?, n(5, 7)?, n(8, 10)?, n(11, 13)?, n(14, 16)?, n(17, 19)?);
    // Days from civil (Howard Hinnant).
    let y2 = if mo <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * (mo + if mo > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    Some(days * 86400 + h * 3600 + mi * 60 + s)
}

/// "5m", "3h", "2d", "4w" since an ISO time.
pub fn age_label(iso: &str, now_unix: i64) -> String {
    let Some(t) = iso_to_unix(iso) else {
        return String::new();
    };
    let s = (now_unix - t).max(0);
    match s {
        0..3600 => format!("{}m", s / 60),
        3600..86400 => format!("{}h", s / 3600),
        86400..1_209_600 => format!("{}d", s / 86400),
        _ => format!("{}w", s / 604_800),
    }
}

// ---------------------------------------------------------------- URLs

pub fn search_api(league: &str) -> String {
    format!("{SITE}/api/trade2/search/poe2/{}", encode(league))
}

pub fn fetch_api(ids: &[String], query_id: &str) -> String {
    format!("{SITE}/api/trade2/fetch/{}?query={}&realm=poe2", ids.join(","), encode(query_id))
}

pub fn exchange_api(league: &str) -> String {
    format!("{SITE}/api/trade2/exchange/poe2/{}", encode(league))
}

pub fn data_api(what: &str) -> String {
    format!("{SITE}/api/trade2/data/{what}")
}

/// The search on the trade site, for the browser.
pub fn search_page(league: &str, query_id: &str) -> String {
    format!("{SITE}/trade2/search/poe2/{}/{}", encode(league), encode(query_id))
}

pub fn exchange_page(league: &str, query_id: &str) -> String {
    format!("{SITE}/trade2/exchange/poe2/{}/{}", encode(league), encode(query_id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item::parse_item;
    use crate::trade_data::tests::data;

    const RING: &str = "Item Class: Rings
Rarity: Rare
Storm Loop
Gold Ring
--------
Requires: Level 40
--------
Item Level: 81
--------
{ Implicit Modifier — Drop }
12(6-15)% increased Rarity of Items found (implicit)
--------
{ Prefix Modifier \"Virile\" (Tier: 1) — Life }
+102(100-119) to maximum Life
{ Suffix Modifier \"of the Tundra\" (Tier: 3) — Elemental, Cold, Resistance }
+30(26-30)% to Cold Resistance
{ Suffix Modifier \"of the Rainbow\" (Tier: 4) — Elemental, Resistance }
+8(6-9)% to all Elemental Resistances
{ Suffix Modifier \"of Legerdemain\" (Tier: 1) — Caster, Speed }
23(22-24)% increased Cast Speed
{ Suffix Modifier \"of Mystery\" }
Some unknown modifier 5";

    const BOW: &str = "Item Class: Bows
Rarity: Rare
Grim Bane
Expert Shortbow
--------
Physical Damage: 40-80 (augmented)
Cold Damage: 10-20 (augmented)
Attacks per Second: 1.20
--------
Item Level: 70
--------
{ Prefix Modifier \"Tempered\" (Tier: 2) — Damage, Physical, Attack }
Adds 10(8-12) to 20(18-22) Physical Damage
{ Suffix Modifier \"of Skill\" (Tier: 4) — Attack, Speed }
12(11-13)% increased Attack Speed
--------
Corrupted";

    #[test]
    fn categories() {
        assert_eq!(category_of("Bows"), Some("weapon.bow"));
        assert_eq!(category_of("Crossbows"), Some("weapon.crossbow"));
        assert_eq!(category_of("Quarterstaves"), Some("weapon.warstaff"));
        assert_eq!(category_of("Staves"), Some("weapon.staff"));
        assert_eq!(category_of("Two Hand Maces"), Some("weapon.twomace"));
        assert_eq!(category_of("Body Armours"), Some("armour.chest"));
        assert_eq!(category_of("Rings"), Some("accessory.ring"));
        assert_eq!(category_of("Waystones"), Some("map.waystone"));
        assert_eq!(category_of("Stackable Currency"), None);
    }

    #[test]
    fn rare_ring_query() {
        let d = data();
        let item = parse_item(RING).unwrap();
        let q = build_query(&item, &d, 0.1);
        assert_eq!(q.rarity, Some("nonunique"));
        assert!(!q.by_base);
        assert_eq!(q.category, Some("accessory.ring"));
        assert_eq!(q.unmatched, vec!["Some unknown modifier 5"]);
        let by_id = |id: &str| q.filters.iter().find(|f| f.target == Target::Stat(id.into())).unwrap();
        // Life at 90%, implicit off.
        let life = by_id("explicit.stat_3299347043");
        assert_eq!((life.min, life.enabled, life.tier), (Some(91.0), true, Some(1)));
        assert!(!by_id("implicit.stat_3917489142").enabled);
        // Resistances: one total filter, the single ones off.
        let total = by_id("pseudo.pseudo_total_elemental_resistance");
        assert_eq!((total.value, total.min, total.enabled), (Some(54.0), Some(48.0), true));
        assert!(!by_id("explicit.stat_4220027924").enabled);
        assert!(!by_id("explicit.stat_2901986750").enabled);
        assert!(by_id("explicit.stat_2891184298").enabled);

        let body = q.search_body(ListingStatus::Available);
        assert_eq!(body["query"]["status"]["option"], "available");
        assert_eq!(body["query"]["filters"]["type_filters"]["filters"]["category"]["option"], "accessory.ring");
        assert!(body["query"].get("type").is_none());
        let stats = body["query"]["stats"][0]["filters"].as_array().unwrap();
        assert_eq!(stats.len(), 3); // life, total resistance, cast speed
        assert_eq!(body["sort"]["price"], "asc");
    }

    #[test]
    fn weapon_query_uses_dps() {
        let d = data();
        let item = parse_item(BOW).unwrap();
        assert_eq!(weapon_dps(&item), Some((72.0, 18.0, 0.0)));
        let q = build_query(&item, &d, 0.1);
        let prop = |field: &str| {
            q.filters.iter().find(|f| matches!(&f.target, Target::Prop { field: x, .. } if *x == field)).unwrap()
        };
        assert!(prop("pdps").enabled);
        assert_eq!(prop("pdps").min, Some(64.0));
        assert!(!prop("edps").enabled);
        // Local damage and speed are in the DPS already.
        assert!(q.filters.iter().filter(|f| matches!(f.target, Target::Stat(_))).all(|f| !f.enabled));
        assert_eq!(q.corrupted, Some(true));
        let body = q.search_body(ListingStatus::Online);
        assert_eq!(body["query"]["filters"]["equipment_filters"]["filters"]["pdps"]["min"], 64.0);
        assert_eq!(body["query"]["filters"]["misc_filters"]["filters"]["corrupted"]["option"], "true");
    }

    #[test]
    fn unique_and_exchange_items() {
        let d = data();
        let item = parse_item("Item Class: Rings\nRarity: Unique\nAndvarius\nGold Ring\n--------\nItem Level: 50\n--------\n+40 to maximum Life").unwrap();
        let q = build_query(&item, &d, 0.1);
        assert_eq!(q.name.as_deref(), Some("Andvarius"));
        assert_eq!(q.corrupted, Some(false));
        assert!(q.filters.iter().all(|f| !f.enabled));
        let body = q.search_body(ListingStatus::Available);
        assert_eq!(
            (body["query"]["name"].as_str(), body["query"]["type"].as_str()),
            (Some("Andvarius"), Some("Gold Ring"))
        );

        let unid = parse_item(
            "Item Class: Rings\nRarity: Unique\nGold Ring\n--------\nItem Level: 50\n--------\nUnidentified",
        )
        .unwrap();
        let q = build_query(&unid, &d, 0.1);
        assert_eq!(q.unique_choices, vec!["Andvarius"]);
        assert_eq!(q.name.as_deref(), Some("Andvarius"));
        assert_eq!(q.identified, Some(false));

        let orb =
            parse_item("Item Class: Stackable Currency\nRarity: Currency\nExalted Orb\n--------\nStack Size: 3/20")
                .unwrap();
        assert_eq!(exchange_item(&orb, &d).unwrap().id, "exalted");
        let gem =
            parse_item("Item Class: Uncut Skill Gems\nRarity: Currency\nUncut Skill Gem\n--------\nLevel: 19").unwrap();
        assert_eq!(exchange_item(&gem, &d).unwrap().id, "uncut-skill-gem-19");
        assert!(exchange_item(&parse_item(RING).unwrap(), &d).is_none());
        let body = exchange_body("divine", &["exalted"], ListingStatus::Available);
        assert_eq!(body["query"]["status"]["option"], "online");
        assert_eq!(body["query"]["want"][0], "divine");
    }

    #[test]
    fn parses_answers() {
        let s = parse_search(r#"{"id":"Q1","complexity":3,"result":["a","b"],"total":250}"#).unwrap();
        assert_eq!((s.id.as_str(), s.total, s.ids.len()), ("Q1", 250, 2));
        assert_eq!(parse_search(r#"{"error":{"code":2,"message":"Invalid query"}}"#), Err("Invalid query".into()));

        let fetch = r#"{"result":[{"id":"a","listing":{"method":"psapi","indexed":"2026-12-04T10:00:00Z",
            "price":{"type":"~price","amount":2,"currency":"exalted"},
            "account":{"name":"Seller#1","online":{"league":"X"},"lastCharacterName":"Char"},
            "whisper":"@Char Hi, I would like to buy your ring"},
            "item":{"name":"","typeLine":"Gold Ring","ilvl":81,"explicitMods":[{"description":"+102 to maximum Life"}],
            "implicitMods":["12% increased Rarity of Items found"]}},
            {"id":"b","listing":{"indexed":"2026-11-01T00:00:00+00:00","fee":1458,"price":{"amount":1,"currency":"divine"},
            "account":{"name":"Other#2","online":null}},"item":{"typeLine":"Gold Ring","corrupted":true}},null]}"#;
        let l = parse_fetch(fetch).unwrap();
        assert_eq!(l.len(), 2);
        assert_eq!(l[0].price, Some(Price { amount: 2.0, currency: "exalted".into() }));
        assert_eq!((l[0].status, l[0].instant), (SellerStatus::Online, false));
        assert_eq!(l[0].mods, vec!["12% increased Rarity of Items found", "+102 to maximum Life"]);
        assert_eq!(
            (l[1].status, l[1].instant, l[1].fee, l[1].corrupted),
            (SellerStatus::Offline, true, Some(1458), true)
        );

        let ex = r#"{"id":"E1","result":{"x":{"id":"x","item":null,"listing":{"indexed":"2026-12-04T17:31:25+00:00",
            "account":{"name":"S#1","online":{"league":"L","status":"afk"},"lastCharacterName":"Saiyi"},
            "offers":[{"exchange":{"currency":"exalted","amount":2,"whisper":"{0} Exalted Orb"},
            "item":{"currency":"lesser-desert-rune","amount":1,"stock":4,"whisper":"{0} Lesser Desert Rune"}}],
            "whisper":"@Saiyi Hi, I'd like to buy your {0} for my {1} in L"}}},"total":1}"#;
        let r = parse_exchange(ex).unwrap();
        assert_eq!(r.offers.len(), 1);
        let o = &r.offers[0];
        assert_eq!((o.status, o.rate(), o.stock), (SellerStatus::Afk, 2.0, 4));
        assert_eq!(
            o.whisper.as_deref(),
            Some("@Saiyi Hi, I'd like to buy your 1 Lesser Desert Rune for my 2 Exalted Orb in L")
        );
        assert!(parse_exchange(r#"{"id":"E","result":[],"total":0}"#).unwrap().offers.is_empty());
    }

    #[test]
    fn estimate_and_display() {
        let e = estimate(&[1.0, 10.0, 11.0, 12.0, 12.0, 13.0, 14.0, 15.0, 16.0]).unwrap();
        assert_eq!((e.count, e.value, e.low), (8, 12.5, 10.0));
        assert_eq!(e.confidence, Confidence::High);
        assert_eq!(estimate(&[5.0]).unwrap().confidence, Confidence::Low);
        assert!(estimate(&[]).is_none());
        assert_eq!(format_number(35.0), "35");
        assert_eq!(format_number(1.25), "1.25");
        assert_eq!(format_number(12.34), "12.3");
        assert_eq!(iso_to_unix("1970-01-02T00:00:00Z"), Some(86400));
        assert_eq!(iso_to_unix("2026-12-04T10:00:00Z"), Some(1_796_378_400));
        assert_eq!(age_label("2026-12-04T10:00:00Z", 1_796_378_400 + 7200), "2h");
        assert_eq!(currency_short("divine"), "div");
        assert_eq!(
            search_page("Runes of Aldur", "Q1"),
            "https://www.pathofexile.com/trade2/search/poe2/Runes%20of%20Aldur/Q1"
        );
    }
}
