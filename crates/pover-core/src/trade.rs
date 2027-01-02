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

use crate::item::{ItemMod, ModKind, ParsedItem, encode};
use crate::trade_data::{ExchangeItem, Local, StatMatch, TradeData, lower_is_better};

pub const SITE: &str = "https://www.pathofexile.com";
/// Listings fetched per request (the site's maximum).
pub const FETCH_PAGE: usize = 10;

/// Which listings to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ListingStatus {
    /// Instant buyout and online sellers.
    Available,
    /// Instant buyout only: the default since 0.6.8, the prices players can actually buy at.
    #[default]
    Securable,
    /// Online sellers (in person).
    Online,
    Any,
}

impl ListingStatus {
    /// Strict to loose, the default first.
    pub const ALL: [ListingStatus; 4] = [Self::Securable, Self::Available, Self::Online, Self::Any];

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
            Self::Available => crate::tr!("Instant + online"),
            Self::Securable => crate::tr!("Instant buyout"),
            Self::Online => crate::tr!("Online in person"),
            Self::Any => crate::tr!("Any"),
        }
    }
}

/// How recently the listings were put up or changed ("trade_filters" / "indexed"). Old listings are often
/// forgotten or priced to bait.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ListedWithin {
    #[default]
    AnyTime,
    Day,
    ThreeDays,
    Week,
    TwoWeeks,
    Month,
}

impl ListedWithin {
    pub const ALL: [ListedWithin; 6] =
        [Self::AnyTime, Self::Day, Self::ThreeDays, Self::Week, Self::TwoWeeks, Self::Month];

    fn option(self) -> Option<&'static str> {
        match self {
            Self::AnyTime => None,
            Self::Day => Some("1day"),
            Self::ThreeDays => Some("3days"),
            Self::Week => Some("1week"),
            Self::TwoWeeks => Some("2weeks"),
            Self::Month => Some("1month"),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::AnyTime => crate::tr!("Any time"),
            Self::Day => crate::tr!("Last day"),
            Self::ThreeDays => crate::tr!("Last 3 days"),
            Self::Week => crate::tr!("Last week"),
            Self::TwoWeeks => crate::tr!("Last 2 weeks"),
            Self::Month => crate::tr!("Last month"),
        }
    }
}

/// The currency the seller asks for ("trade_filters" / "price"). Any currency is sorted by its value in
/// exalted orbs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PricedIn {
    #[default]
    Any,
    ExaltedOrDivine,
    Exalted,
    Divine,
    Chaos,
}

impl PricedIn {
    pub const ALL: [PricedIn; 5] = [Self::Any, Self::ExaltedOrDivine, Self::Exalted, Self::Divine, Self::Chaos];

    fn option(self) -> Option<&'static str> {
        match self {
            Self::Any => None,
            Self::ExaltedOrDivine => Some("exalted_divine"),
            Self::Exalted => Some("exalted"),
            Self::Divine => Some("divine"),
            Self::Chaos => Some("chaos"),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Any => crate::tr!("Any currency"),
            Self::ExaltedOrDivine => crate::tr!("Exalted or divine"),
            Self::Exalted => "Exalted",
            Self::Divine => "Divine",
            Self::Chaos => "Chaos",
        }
    }
}

/// Which listings a search returns: who sells, how recent, what the price is asked in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ListingFilter {
    pub status: ListingStatus,
    pub listed: ListedWithin,
    pub priced: PricedIn,
}

impl From<ListingStatus> for ListingFilter {
    fn from(status: ListingStatus) -> Self {
        Self { status, ..Self::default() }
    }
}

// ---------------------------------------------------------------- filters

/// What a filter searches: a stat id, an item property ("equipment_filters" / "pdps"), or nothing (a line of
/// the item the trade site cannot search: shown, never sent).
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    Stat(String),
    Prop { group: &'static str, field: &'static str },
    None,
}

/// Where a line sits on the item, in the order of the game's tooltip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Section {
    /// Quality, damage, defences and the other properties.
    Stats,
    /// Required level, sockets, item level.
    Item,
    Enchant,
    Augment,
    Implicit,
    Prefix,
    Suffix,
    /// Modifiers of basic copies (no prefix or suffix header), uniques.
    Modifier,
    /// Pseudo totals and open affixes.
    Total,
}

impl Section {
    pub fn label(self) -> &'static str {
        match self {
            Self::Stats | Self::Item => "",
            Self::Enchant => crate::tr!("Enchants"),
            Self::Augment => crate::tr!("Augments"),
            Self::Implicit => crate::tr!("Implicit"),
            Self::Prefix => crate::tr!("Prefixes"),
            Self::Suffix => crate::tr!("Suffixes"),
            Self::Modifier => crate::tr!("Modifiers"),
            Self::Total => crate::tr!("Totals"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FilterGroup {
    Property,
    Pseudo,
    Enchant,
    Rune,
    Implicit,
    Explicit,
    Crafted,
    Fractured,
    Desecrated,
    Skill,
}

impl FilterGroup {
    pub fn label(self) -> &'static str {
        match self {
            Self::Property => "",
            Self::Pseudo => "Total",
            Self::Enchant => "Enchant",
            Self::Implicit => "Implicit",
            Self::Explicit => "",
            Self::Crafted => "Crafted",
            Self::Fractured => "Fractured",
            Self::Desecrated => "Desecrated",
            Self::Rune => "Augment",
            Self::Skill => "Skill",
        }
    }
}

/// How a fractured, desecrated or crafted line that also rolls as a normal modifier is searched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LineType {
    /// The modifier of any type: normal, or as on the item.
    #[default]
    Any,
    /// Only as on the item (fractured, desecrated or crafted).
    Only,
    /// Only as a normal modifier, on items without that kind of line.
    Normal,
}

impl LineType {
    /// The next one, for a switch that goes round.
    pub fn next(self) -> Self {
        match self {
            Self::Any => Self::Only,
            Self::Only => Self::Normal,
            Self::Normal => Self::Any,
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
    /// Lower is better (reload time, required level): the item's value is a max, not a min.
    pub lower_better: bool,
    /// Already counted by a property filter (local damage in DPS, local crit in Critical Hit Chance...): kept
    /// off. What counts it: "eDPS", "crit"...
    pub covered_by: Option<&'static str>,
    pub section: Section,
    /// The line as the item shows it, roll ranges included ("Adds 8(1-19) to 331(310-358) Lightning Damage",
    /// "Item Level: 81"). Several lines of one modifier are joined with a line break.
    pub text: String,
    /// Mark for the left gutter: "P1" (prefix, tier 1), "S", "I" (implicit), "A" (augment), "Σ" (total)...
    pub mark: String,
    /// A fractured, desecrated or crafted line: the same modifier as a normal one ("explicit.stat_…"). None for
    /// modifiers only desecration gives, and for lines of other kinds.
    pub normal: Option<String>,
    /// How a line with a [`Filter::normal`] version is searched: of any type (the default), only as on the item,
    /// or only as a normal modifier.
    pub line_type: LineType,
    /// The total that counts this line instead (its pseudo stat id): resistances, life from several lines.
    pub summed_in: Option<String>,
    /// Path of Building says the line matters to the player's build.
    pub for_build: bool,
    /// Weapon DPS and armour defences of an item that can still take quality: the other version of the line
    /// (value, text), at 20% quality while the item's own is shown, and back. See [`PriceQuery::set_quality20`].
    pub quality_swap: Option<(f64, String)>,
}

impl Filter {
    fn new(target: Target, group: FilterGroup, label: String, value: Option<f64>) -> Self {
        Self {
            target,
            group,
            text: label.clone(),
            label,
            value,
            min: None,
            max: None,
            enabled: true,
            tier: None,
            lower_better: false,
            covered_by: None,
            section: Section::Modifier,
            mark: String::new(),
            normal: None,
            line_type: LineType::Any,
            summed_in: None,
            for_build: false,
            quality_swap: None,
        }
    }

    /// A line the trade site cannot search.
    fn plain(section: Section, text: String, mark: String) -> Self {
        let mut f = Self::new(Target::None, FilterGroup::Property, text.clone(), None);
        f.section = section;
        f.mark = mark;
        f.enabled = false;
        f
    }

    /// Can be selected (the trade site has a filter for it).
    pub fn searchable(&self) -> bool {
        self.target != Target::None
    }

    /// "fractured", "desecrated" or "crafted": the state of the line on the item, if special.
    pub fn state(&self) -> Option<&'static str> {
        match self.group {
            FilterGroup::Fractured => Some("fractured"),
            FilterGroup::Desecrated => Some("desecrated"),
            FilterGroup::Crafted => Some("crafted"),
            _ => None,
        }
    }

    /// How the line is searched: [`Filter::line_type`] when it has a normal version, else only as on the item.
    pub fn searched_as(&self) -> LineType {
        if self.normal.is_some() { self.line_type } else { LineType::Only }
    }

    /// Min at `spread` below the item's value; for lower-is-better filters, a max at `spread` above it. A value
    /// below zero too ("15% reduced Slowing Potency of Debuffs on You" is -15 on the site's "increased" stat, a max
    /// as less is better there; "-12% to Cold Resistance" a min): the spread moves the bound towards the worse rolls.
    pub fn set_spread(&mut self, spread: f64) {
        let spread = spread.clamp(0.0, 0.9);
        let value = self.value.filter(|v| *v != 0.0);
        // Small whole numbers (+3 to skill levels, +1 charge, 4 fewer enemies) are worth exactly that much.
        let exact = |v: f64| v.fract() == 0.0 && v.abs() < 10.0;
        if self.lower_better {
            self.min = None;
            self.max = value.map(|v| if exact(v) { v } else { round_up(v + v.abs() * spread) });
        } else {
            self.min = value.map(|v| if exact(v) { v } else { round_down(v - v.abs() * spread) });
            self.max = None;
        }
    }

    /// Step for the − / + buttons and the mouse wheel: about 5% of the value, at least 1 (finer for small
    /// decimals: attacks per second, reload time).
    pub fn step(&self) -> f64 {
        let v = self.value.or(self.min).or(self.max).unwrap_or(1.0).abs();
        if v < 1.0 && v.fract() != 0.0 {
            0.05
        } else if v < 2.0 && v.fract() != 0.0 {
            0.1
        } else {
            (v * 0.05).round().max(1.0)
        }
    }

    /// Moves the min (or the max) by `steps` steps. An empty bound starts from the item's value. A bound below zero
    /// (a min at zero too) is dropped, unless the item's value is below zero ("Require 4 fewer enemies to be
    /// Surrounded" is -4).
    pub fn nudge(&mut self, max: bool, steps: f64) {
        let step = self.step();
        let signed = self.value.is_some_and(|v| v < 0.0);
        let bound = if max { &mut self.max } else { &mut self.min };
        let from = bound.or(self.value).unwrap_or(0.0);
        let next = ((from + steps * step) / step).round() * step;
        let next = (next * 100.0).round() / 100.0;
        *bound = (signed || next > 0.0 || (max && next >= 0.0)).then_some(next);
        self.enabled = true;
    }

    /// Clears a bound, or sets it to the item's value when empty.
    pub fn flip_bound(&mut self, max: bool) {
        let value = self.value;
        let bound = if max { &mut self.max } else { &mut self.min };
        *bound = if bound.is_some() { None } else { value };
        if bound.is_some() {
            self.enabled = true;
        }
    }
}

fn round_down(v: f64) -> f64 {
    if v.abs() >= 10.0 || v.fract() == 0.0 {
        v.floor()
    } else if v.abs() >= 1.0 {
        (v * 10.0).floor() / 10.0
    } else {
        (v * 100.0).floor() / 100.0
    }
}

fn round_up(v: f64) -> f64 {
    if v.abs() >= 10.0 || v.fract() == 0.0 {
        v.ceil()
    } else if v.abs() >= 1.0 {
        (v * 10.0).ceil() / 10.0
    } else {
        (v * 100.0).ceil() / 100.0
    }
}

/// An item state the search can require ("misc_filters" / "mirrored" = true).
#[derive(Debug, Clone, PartialEq)]
pub struct Toggle {
    pub field: &'static str,
    pub label: &'static str,
    pub enabled: bool,
}

/// Short number: "35", "1.25", "0.4".
/// [`format_number`] with a thousands separator, for reading (not for boxes the player types in): "145,356".
pub fn format_amount(v: f64) -> String {
    let s = format_number(v);
    let (int, frac) = s.split_once('.').map_or((s.as_str(), None), |(i, f)| (i, Some(f)));
    let (sign, digits) = int.strip_prefix('-').map_or(("", int), |d| ("-", d));
    let mut out = String::new();
    for (k, c) in digits.chars().enumerate() {
        if k > 0 && (digits.len() - k) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    match frac {
        Some(f) => format!("{sign}{out}.{f}"),
        None => format!("{sign}{out}"),
    }
}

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

/// A DPS as the trade site lists it: whole, or with its tenth ("80", "83.8"), cut and not rounded, so the
/// minimum under it never asks for more than the item has.
fn dps_number(v: f64) -> String {
    let t = floor_tenth(v);
    if t.fract() == 0.0 { format!("{t:.0}") } else { format!("{t:.1}") }
}

/// Down to the tenth: 79.95 → 79.9. A hair of slack keeps 72.0 (stored as 71.99999…) whole.
pub fn floor_tenth(v: f64) -> f64 {
    (v * 10.0 + 1e-6).floor() / 10.0
}

/// A weapon's damage line as the game writes it, with the DPS its filter searches: "Physical Damage: 40-80 · 72 pDPS".
fn damage_text(label: &str, hits: &str, field: &str, dps: f64) -> String {
    format!("{label}: {hits} · {} {}", dps_number(dps), if field == "pdps" { "pDPS" } else { "eDPS" })
}

/// The summed average hit of damage ranges as `physical_hits` writes them ("45-84, 10-20" → 79.5).
fn hits_avg(hits: &str) -> f64 {
    hits.split(", ")
        .filter_map(|r| {
            let (a, b) = r.split_once('-')?;
            Some((a.trim().parse::<f64>().ok()? + b.trim().parse::<f64>().ok()?) / 2.0)
        })
        .sum()
}

/// The physical damage ranges of a weapon ("40-80"), each end times `factor`.
fn physical_hits(item: &ParsedItem, factor: f64) -> String {
    let num = |t: &str| {
        t.trim().chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect::<String>().parse::<f64>().ok()
    };
    item.properties
        .iter()
        .filter(|(l, _)| {
            let l = l.to_lowercase();
            l.starts_with("physical") && l.ends_with(" damage")
        })
        .filter_map(|(_, v)| {
            let (a, b) = v.split_once('-')?;
            let (a, b) = ((num(a)? * factor).round(), (num(b)? * factor).round());
            Some(format!("{}-{}", format_number(a), format_number(b)))
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Trade category of an item class: by the trade site's own category names, else the built-in table.
pub fn category_for(item_class: &str, data: &TradeData) -> Option<String> {
    data.category_for(item_class).or_else(|| category_of(item_class)).map(str::to_string)
}

/// Trade category of an item class from the built-in table ("Bows" → "weapon.bow").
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
        ("dagger", "weapon.dagger"),
        ("spear", "weapon.spear"),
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
        ("targe", "armour.shield"),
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
    // Cut to the tenth, not rounded: a 79.95 pDPS bow searched at "80" would miss its own exact search.
    let r = |v: f64| floor_tenth(v * aps);
    Some((r(phys), r(ele), r(chaos)))
}

fn mod_group(m: &ItemMod) -> FilterGroup {
    if m.fractured {
        return FilterGroup::Fractured;
    }
    if m.desecrated {
        return FilterGroup::Desecrated;
    }
    if m.crafted {
        return FilterGroup::Crafted;
    }
    let kind = m.kind;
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
        FilterGroup::Crafted => &["crafted", "explicit"],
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
    pub category: Option<String>,
    pub rarity: Option<&'static str>,
    /// `Some(x)`: only items whose corrupted state is x.
    pub corrupted: Option<bool>,
    /// `Some(x)`: only items whose fractured state is x.
    pub fractured: Option<bool>,
    pub identified: Option<bool>,
    pub filters: Vec<Filter>,
    /// Modifier lines the trade site has no stat for.
    pub unmatched: Vec<String>,
    /// Unidentified unique: the uniques this base can be.
    pub unique_choices: Vec<String>,
    /// Item states the search can require (mirrored, crafted...), shown only when the item has them.
    pub toggles: Vec<Toggle>,
    /// DPS and defences are searched as if the item had 20% quality.
    pub at_quality20: bool,
}

impl PriceQuery {
    /// Applies a new spread to every filter with a value.
    pub fn set_spread(&mut self, spread: f64) {
        for f in &mut self.filters {
            f.set_spread(spread);
        }
    }

    /// Keeps what the player chose on `old`, the search of the same item before a change (other augments): the
    /// options, the lines picked, and the bounds of lines whose value did not change.
    pub fn carry_over(&mut self, old: &PriceQuery, spread: f64) {
        self.by_base = old.by_base;
        self.rarity = old.rarity;
        self.corrupted = old.corrupted;
        self.fractured = old.fractured;
        if old.name.is_some() && self.unique_choices.len() > 1 {
            self.name = old.name.clone();
        } else if old.name.is_none() && self.unique_choices.len() <= 1 {
            // A unique's base searched (its name clicked) stays so.
            self.name = None;
        }
        for t in &mut self.toggles {
            if let Some(o) = old.toggles.iter().find(|o| o.field == t.field) {
                t.enabled = o.enabled;
            }
        }
        let mut used = vec![false; old.filters.len()];
        for f in &mut self.filters {
            let same = |o: &Filter| {
                o.target == f.target && o.group == f.group && (f.target != Target::None || o.text == f.text)
            };
            let Some(n) = old.filters.iter().enumerate().position(|(n, o)| !used[n] && same(o)) else { continue };
            used[n] = true;
            let o = &old.filters[n];
            f.enabled = o.enabled;
            f.line_type = o.line_type;
            f.for_build = o.for_build;
            let shown = if old.at_quality20 { o.quality_swap.as_ref().map(|(v, _)| *v) } else { o.value };
            if shown == f.value {
                (f.min, f.max) = (o.min, o.max);
            }
        }
        if old.at_quality20 {
            self.set_quality20(true, spread);
        }
    }

    /// The lines Path of Building can weigh for the player's build: the item's own modifiers, not the ones its
    /// numbers already count (local damage in DPS...), as (filter index, the line as the item shows it).
    pub fn build_lines(&self) -> Vec<(usize, String)> {
        self.filters
            .iter()
            .enumerate()
            .filter(|(_, f)| {
                f.searchable()
                    && f.covered_by.is_none()
                    && matches!(
                        f.group,
                        FilterGroup::Explicit | FilterGroup::Crafted | FilterGroup::Fractured | FilterGroup::Desecrated
                    )
            })
            .map(|(i, f)| (i, f.label.clone()))
            .collect()
    }

    /// Starts with the lines that matter to the build ((filter index, matters) for [`PriceQuery::build_lines`]):
    /// those on and marked, the others off, and a total on only when a line it counts matters. Nothing changes
    /// when no line matters (an item the build can't use); false then.
    pub fn pick_for_build(&mut self, picks: &[(usize, bool)]) -> bool {
        if !picks.iter().any(|(_, matters)| *matters) {
            return false;
        }
        let mut totals: Vec<(String, bool)> = Vec::new();
        for &(i, matters) in picks {
            let Some(f) = self.filters.get_mut(i) else { continue };
            f.for_build = matters;
            match &f.summed_in {
                Some(total) => {
                    match totals.iter_mut().find(|(id, _)| id == total) {
                        Some((_, any)) => *any |= matters,
                        None => totals.push((total.clone(), matters)),
                    }
                    f.enabled = false;
                }
                None => f.enabled = matters,
            }
        }
        for f in &mut self.filters {
            if let Target::Stat(id) = &f.target
                && f.group == FilterGroup::Pseudo
                && let Some((_, any)) = totals.iter().find(|(total, _)| total == id)
            {
                f.enabled = *any;
            }
        }
        true
    }

    /// The search is limited to the item's base, any name (not a unique by name, not the whole category).
    pub fn searches_base(&self) -> bool {
        self.name.is_none() && self.by_base && !self.base.is_empty()
    }

    /// A click on the item's name can switch the search between its base and the wider default: a unique by name
    /// and any item on its base, or a base and its whole category. `unique` is the unique's name to search again
    /// (`None` for other items). Not for gems and waystones, whose base is the item.
    pub fn can_switch_base(&self, unique: Option<&str>) -> bool {
        let fixed = self.category.as_deref().is_some_and(|c| c.starts_with("gem.") || c.starts_with("map."))
            || self.filters.iter().any(|f| matches!(f.target, Target::Prop { field: "map_tier", .. }));
        !self.base.is_empty() && !fixed && (self.name.is_some() || unique.is_some() || self.category.is_some())
    }

    /// Switches as [`PriceQuery::can_switch_base`] says: a unique by name → any item on its base (the rarity can
    /// then change) → the unique again; other items between their base and their category.
    pub fn switch_base(&mut self, unique: Option<&str>) {
        if !self.can_switch_base(unique) {
            return;
        }
        if self.name.is_some() {
            self.name = None;
            self.by_base = true;
        } else if let Some(name) = unique {
            self.name = Some(name.to_string());
            self.rarity = Some("unique");
            self.by_base = true;
        } else if self.category.is_some() {
            self.by_base = !self.by_base;
        }
    }

    /// The rarity a click on the rarity icon searches next. Not while a unique is searched by name. Others: any
    /// non-unique → normal → magic → rare; a unique's base also goes through unique and any rarity at all.
    pub fn next_rarity(&mut self, item_unique: bool) {
        if self.name.is_some() {
            return;
        }
        self.rarity = if item_unique {
            match self.rarity {
                Some("unique") => None,
                None => Some("normal"),
                Some("normal") => Some("magic"),
                Some("magic") => Some("rare"),
                _ => Some("unique"),
            }
        } else {
            match self.rarity {
                Some("nonunique") | None => Some("normal"),
                Some("normal") => Some("magic"),
                Some("magic") => Some("rare"),
                _ => Some("nonunique"),
            }
        };
    }

    /// Corrupted: any → only corrupted → only not corrupted → any.
    pub fn next_corrupted(&mut self) {
        self.corrupted = match self.corrupted {
            None => Some(true),
            Some(true) => Some(false),
            Some(false) => None,
        };
    }

    /// Fractured: any → only fractured → only not fractured → any.
    pub fn next_fractured(&mut self) {
        self.fractured = match self.fractured {
            None => Some(true),
            Some(true) => Some(false),
            Some(false) => None,
        };
    }

    /// The search can find fractured items: equipment and jewels, not a unique by name.
    pub fn can_be_fractured(&self) -> bool {
        self.name.is_none()
            && self
                .category
                .as_deref()
                .is_some_and(|c| ["weapon", "armour", "accessory", "jewel"].iter().any(|k| c.starts_with(k)))
    }

    /// The item can take more quality, which would raise its DPS or defences.
    pub fn has_quality20(&self) -> bool {
        self.filters.iter().any(|f| f.quality_swap.is_some())
    }

    /// Searches the DPS and defences at 20% quality, or back at the item's own. Their bounds start again from
    /// the spread.
    pub fn set_quality20(&mut self, on: bool, spread: f64) {
        if on == self.at_quality20 {
            return;
        }
        self.at_quality20 = on;
        for f in &mut self.filters {
            if let Some((value, text)) = f.quality_swap.take() {
                let shown = (f.value.unwrap_or_default(), std::mem::replace(&mut f.text, text));
                f.value = Some(value);
                f.quality_swap = Some(shown);
                f.set_spread(spread);
            }
        }
    }

    /// The JSON body for `/api/trade2/search`.
    pub fn search_body(&self, listings: impl Into<ListingFilter>) -> Value {
        let listings = listings.into();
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
        // A fractured (desecrated, crafted) line searched as a normal modifier: items without a fractured
        // (desecrated, crafted) line, unless another line, or an item state the player asked for, needs one. Of any
        // type: the normal stat alone, which the site also matches on a fractured or desecrated modifier (a
        // "count" group per line would do the same, but an anonymous search takes only three of them: "Query is too
        // complex").
        let (mut as_normal, mut as_is): (Vec<&str>, Vec<&str>) = (Vec::new(), Vec::new());
        for f in self.filters.iter().filter(|f| f.enabled) {
            // Only items that aren't fractured: a fractured line can only be a normal one on them.
            let line_type = match f.searched_as() {
                LineType::Only if f.group == FilterGroup::Fractured && self.fractured == Some(false) => LineType::Any,
                t => t,
            };
            match &f.target {
                Target::Stat(id) => match (line_type, &f.normal) {
                    (LineType::Any, Some(normal)) => {
                        stats.push(json!({ "id": normal, "value": range(f), "disabled": false }))
                    }
                    (LineType::Normal, Some(normal)) => {
                        as_normal.extend(state_field(f.group));
                        stats.push(json!({ "id": normal, "value": range(f), "disabled": false }))
                    }
                    _ => {
                        as_is.extend(state_field(f.group));
                        stats.push(json!({ "id": id, "value": range(f), "disabled": false }))
                    }
                },
                Target::Prop { group, field } => put(group, field, range(f)),
                Target::None => {}
            }
        }
        for field in as_normal {
            let required = self.toggles.iter().any(|t| t.enabled && t.field == field);
            if !as_is.contains(&field) && !required {
                put("misc_filters", field, json!({ "option": "false" }));
            }
        }
        if let Some(cat) = self.category.as_deref().filter(|_| !self.by_base) {
            put("type_filters", "category", json!({ "option": cat }));
        }
        if let Some(r) = self.rarity {
            put("type_filters", "rarity", json!({ "option": r }));
        }
        if let Some(c) = self.corrupted {
            put("misc_filters", "corrupted", json!({ "option": if c { "true" } else { "false" } }));
        }
        if let Some(x) = self.fractured {
            put("misc_filters", "fractured_item", json!({ "option": if x { "true" } else { "false" } }));
        }
        if let Some(i) = self.identified {
            put("misc_filters", "identified", json!({ "option": if i { "true" } else { "false" } }));
        }
        for t in self.toggles.iter().filter(|t| t.enabled) {
            put("misc_filters", t.field, json!({ "option": "true" }));
        }
        if let Some(option) = listings.listed.option() {
            put("trade_filters", "indexed", json!({ "option": option }));
        }
        if let Some(option) = listings.priced.option() {
            put("trade_filters", "price", json!({ "option": option }));
        }
        let mut query = json!({
            "status": { "option": listings.status.option() },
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

/// A search for items of `category`, not unique, with at least so many of each group of stat filters ("count"
/// groups): the upgrade search, which works without an account. `price` is a top price, in exalted orbs' worth
/// or in the currency given.
pub fn upgrade_body(
    category: &str,
    groups: Vec<(Vec<Value>, usize)>,
    status: ListingStatus,
    listed: ListedWithin,
    price: Option<(f64, Option<&str>)>,
) -> Value {
    let stats: Vec<Value> = groups
        .into_iter()
        .map(|(filters, min)| json!({ "type": "count", "value": { "min": min }, "filters": filters }))
        .collect();
    let mut groups = json!({
        "type_filters": { "filters": { "category": { "option": category }, "rarity": { "option": "nonunique" } } },
    });
    let mut trade = serde_json::Map::new();
    if let Some(option) = listed.option() {
        trade.insert("indexed".into(), json!({ "option": option }));
    }
    if let Some((max, currency)) = price {
        let mut p = json!({ "max": max });
        if let Some(c) = currency {
            p["option"] = json!(c);
        }
        trade.insert("price".into(), p);
    }
    if !trade.is_empty() {
        groups["trade_filters"] = json!({ "filters": trade });
    }
    json!({
        "query": {
            "status": { "option": status.option() },
            "stats": stats,
            "filters": groups,
        },
        "sort": { "price": "asc" },
    })
}

/// A waystone's totals as the game names them (older wordings after), and the site's filter for each.
const WAYSTONE_TOTALS: [(&[&str], &str); 5] = [
    (&["Item Rarity"], "map_iir"),
    (&["Monster Rarity", "Rare Monsters"], "map_rare_monsters"),
    (&["Pack Size", "Monster Pack Size"], "map_packsize"),
    (&["Waystone Drop Chance"], "map_bonus"),
    (&["Monster Effectiveness"], "map_magic_monsters"),
];

/// Builds the default search for an item.
pub fn build_query(item: &ParsedItem, data: &TradeData, spread: f64) -> PriceQuery {
    let category = category_for(&item.item_class, data);
    let cat = category.as_deref().unwrap_or("");
    let is_weapon = cat.starts_with("weapon.");
    let is_armour = cat.starts_with("armour.") && cat != "armour.quiver";
    let local = if is_weapon {
        Local::Weapon
    } else if is_armour {
        Local::Armour
    } else {
        Local::Never
    };
    let unique = item.rarity == "Unique";
    let rare = item.rarity == "Rare";
    let gem = cat.starts_with("gem.") || item.rarity == "Gem";
    let waystone = item.is_waystone();
    let shown = if item.base.is_empty() { &item.name } else { &item.base };
    // A base read from a single name line is checked against the site's list: words the game adds to a name that
    // Pover doesn't know yet are left out, and so are a magic item's affix names when it was copied without them.
    let one_name_line = matches!(item.rarity.as_str(), "Normal" | "Magic") || item.unidentified;
    let base = if one_name_line { data.base_in(shown).unwrap_or(shown) } else { shown };

    let mut q = PriceQuery {
        name: None,
        base: base.to_string(),
        by_base: true,
        category: category.clone(),
        rarity: None,
        corrupted: None,
        fractured: None,
        identified: None,
        filters: Vec::new(),
        unmatched: Vec::new(),
        unique_choices: Vec::new(),
        toggles: Vec::new(),
        at_quality20: false,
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

    // ---- properties, in the tooltip's order
    let mut props: Vec<Filter> = Vec::new();
    let prop = |group: &'static str, field: &'static str, label: &str, value: f64, enabled: bool| {
        let mut f = Filter::new(Target::Prop { group, field }, FilterGroup::Property, label.into(), Some(value));
        f.enabled = enabled;
        f.section = Section::Stats;
        let shown = if field.ends_with("dps") { dps_number(value) } else { format_number(value) };
        f.text = format!("{label}: {shown}");
        f
    };
    // Properties a filter shows; the others are listed as they are.
    let mut used: Vec<String> = Vec::new();
    if let Some(qual) = item.quality.filter(|q| *q > 0) {
        let mut f = prop("type_filters", "quality", "Quality", qual as f64, gem);
        f.text = format!("Quality: +{qual}%");
        props.push(f);
    }
    let mut local_summed = (false, false); // (weapon damage, armour defences) covered by property filters
    let mut damage_kinds = (false, false); // the DPS has a physical, an elemental part
    if is_weapon && let Some((p, e, c)) = weapon_dps(item) {
        let total = p + e + c;
        if total > 0.0 {
            // Each damage type that makes a real share of the DPS (both on a mixed weapon).
            let (p_on, e_on) = (rare && p >= total * 0.15, rare && e >= total * 0.15);
            // The total only when it adds up more than one part: on a purely physical (or elemental) weapon it
            // would repeat the line under it.
            let parts = [p, e, c].iter().filter(|v| **v > 0.0).count();
            if parts > 1 || c > 0.0 {
                props.push(prop("equipment_filters", "dps", "DPS", total, rare && !p_on && !e_on));
            }
            let ranges = |elemental: bool| {
                let mut out = Vec::new();
                for (label, value) in &item.properties {
                    let l = label.to_lowercase();
                    let ele = ["fire", "cold", "lightning", "elemental"].iter().any(|e| l.starts_with(e));
                    if l.ends_with(" damage") && (if elemental { ele } else { l.starts_with("physical") }) {
                        out.push((label.clone(), value.clone()));
                    }
                }
                out
            };
            for (field, label, value, on, elemental) in
                [("pdps", "Physical DPS", p, p_on, false), ("edps", "Elemental DPS", e, e_on, true)]
            {
                if value <= 0.0 {
                    continue;
                }
                let mut f = prop("equipment_filters", field, label, value, on);
                let parts = ranges(elemental);
                if !parts.is_empty() {
                    // The game's own line ("Physical Damage: 43-80"), with the DPS the filter searches after it.
                    let values: Vec<&str> = parts.iter().map(|(_, v)| v.as_str()).collect();
                    let damage = if parts.len() == 1 { parts[0].0.as_str() } else { "Elemental Damage" };
                    f.text = damage_text(damage, &values.join(", "), field, value);
                    used.extend(parts.into_iter().map(|(l, _)| l));
                }
                props.push(f);
            }
            damage_kinds = (p > 0.0, e > 0.0);
            local_summed.0 = rare;
        }
    }
    let mut shown = |label: &str, f: &mut Filter| {
        if let Some(v) = item.property(label) {
            f.text = format!("{label}: {v}");
            used.push(label.to_string());
        }
    };
    if is_weapon {
        if let Some(v) = item.property("Critical Hit Chance").and_then(first_number) {
            let mut f = prop("equipment_filters", "crit", "Critical Hit Chance", v, false);
            shown("Critical Hit Chance", &mut f);
            props.push(f);
        }
        if let Some(v) = item.property("Attacks per Second").and_then(first_number) {
            let mut f = prop("equipment_filters", "aps", "Attacks per Second", v, false);
            shown("Attacks per Second", &mut f);
            props.push(f);
        }
        if let Some(v) = item.property("Reload Time").and_then(first_number) {
            let mut f = prop("equipment_filters", "reload_time", "Reload Time", v, false);
            f.lower_better = true;
            shown("Reload Time", &mut f);
            props.push(f);
        }
    }
    if is_armour {
        for (label, field, name) in
            [("Armour", "ar", "Armour"), ("Evasion Rating", "ev", "Evasion"), ("Energy Shield", "es", "Energy Shield")]
        {
            if let Some(v) = item.property(label).and_then(first_number) {
                let mut f = prop("equipment_filters", field, name, v, rare);
                shown(label, &mut f);
                props.push(f);
                local_summed.1 |= rare;
            }
        }
        if let Some(v) = item.property("Block chance").and_then(first_number) {
            let mut f = prop("equipment_filters", "block", "Block", v, false);
            shown("Block chance", &mut f);
            props.push(f);
        }
    }
    if let Some(v) = item.property("Spirit").and_then(first_number) {
        let mut f = prop("equipment_filters", "spirit", "Spirit", v, false);
        shown("Spirit", &mut f);
        props.push(f);
    }
    if let Some(v) = item.property("Waystone Tier").and_then(first_number) {
        let mut f = prop("map_filters", "map_tier", "Waystone tier", v, true);
        shown("Waystone Tier", &mut f);
        props.push(f);
        q.by_base = false;
        // What a waystone sells on: its totals, not the modifiers that add up to them.
        for (labels, field) in WAYSTONE_TOTALS {
            for label in labels {
                if let Some(v) = item.property(label).and_then(first_number).filter(|v| *v > 0.0) {
                    let mut f = prop("map_filters", field, label, v, true);
                    shown(label, &mut f);
                    props.push(f);
                    break;
                }
            }
        }
    }
    if gem && let Some(v) = item.property("Level").and_then(first_number) {
        let mut f = prop("misc_filters", "gem_level", "Gem level", v, true);
        shown("Level", &mut f);
        props.push(f);
    }
    if let Some(lvl) = item.level_req.filter(|l| *l > 0 && !gem) {
        // Off by default: for players who need an item they can wear now.
        let mut f = prop("req_filters", "lvl", "Required level", lvl as f64, false);
        f.lower_better = true;
        f.max = Some(lvl as f64);
        f.section = Section::Item;
        // The attributes too, as the tooltip writes them: the filter itself is on the level only.
        f.text = if item.attr_req.is_empty() {
            format!("Requires: Level {lvl}")
        } else {
            format!("Requires: Level {lvl}, {}", item.attr_req)
        };
        props.push(f);
    }
    if item.sockets > 0 && !gem {
        // A normal item sells on its base and its sockets (one more than usual makes it exceptional).
        let plain = item.rarity == "Normal";
        let mut f = prop("equipment_filters", "rune_sockets", "Augment sockets", item.sockets as f64, plain);
        f.section = Section::Item;
        f.text = format!("Augment Sockets: {}", item.sockets);
        props.push(f);
    }
    if let Some(ilvl) = item.item_level.filter(|_| !gem && !unique) {
        let base_item = matches!(item.rarity.as_str(), "Normal" | "Magic") || item.unidentified;
        let mut f = prop("type_filters", "ilvl", "Item level", ilvl as f64, false);
        f.enabled = base_item && item.mods.iter().all(|m| m.kind != ModKind::Prefix && m.kind != ModKind::Suffix);
        f.min = Some(ilvl as f64);
        f.section = Section::Item;
        f.text = format!("Item Level: {ilvl}");
        props.push(f);
    }
    for f in &mut props {
        if f.min.is_none() && f.max.is_none() {
            // Tiers and socket counts are exact minimums; numbers that roll get the spread.
            let exact = matches!(&f.target, Target::Prop { field: "gem_level" | "map_tier" | "rune_sockets", .. });
            if exact { f.min = f.value } else { f.set_spread(spread) }
        }
    }
    for (label, value) in item.properties.iter().filter(|(l, _)| !used.contains(l)) {
        props.push(Filter::plain(Section::Stats, format!("{label}: {value}"), String::new()));
    }

    // ---- modifiers
    let mut stats: Vec<Filter> = Vec::new();
    let mut ele_res = (0.0, 0usize);
    let mut chaos_res = (0.0, 0usize);
    let mut life = (0.0, 0usize);
    let (mut local_crit, mut local_speed) = (false, false);
    // Local "increased" physical damage, armour, evasion and energy shield, which quality adds to.
    let mut increased = [0.0f64; 4];
    for m in &item.mods {
        let group = mod_group(m);
        let (section, mark) = (section_of(m), mark_of(m));
        let hits = data.match_lines(&m.lines, domains(group), local);
        // One match for several lines: a multi-line stat.
        let joined = hits.len() < m.lines.len();
        for (i, (line, hit)) in hits.into_iter().enumerate() {
            let text = if joined { m.ranged.join("\n") } else { m.ranged.get(i).cloned().unwrap_or(line.clone()) };
            let Some(StatMatch { stat, value }) = hit else {
                q.unmatched.push(line);
                stats.push(Filter::plain(section, text, mark.clone()));
                continue;
            };
            let group = match stat.domain.as_str() {
                "skill" => FilterGroup::Skill,
                _ => group,
            };
            let mut f = Filter::new(Target::Stat(stat.id.clone()), group, line, value);
            f.tier = m.tier;
            f.section = section;
            f.text = text;
            f.mark = mark.clone();
            f.lower_better = lower_is_better(&stat.text);
            f.set_spread(spread);
            if matches!(group, FilterGroup::Fractured | FilterGroup::Desecrated | FilterGroup::Crafted)
                && !desecration_only(m, &item.item_class)
            {
                f.normal = stat
                    .id
                    .split_once('.')
                    .filter(|(domain, _)| matches!(*domain, "fractured" | "desecrated" | "crafted"))
                    .map(|(_, rest)| format!("explicit.{rest}"))
                    .filter(|id| data.stat_text(id).is_some());
            }
            let text = stat.text.to_lowercase();
            let local = text.ends_with("(local)");
            // Weapon damage, speed and crit stats are local on a weapon even when the site does not say so.
            let weapon_damage = (local && text.contains("damage"))
                || (text.starts_with("adds # to #") && !text.contains(" to attacks") && !text.contains(" to spells"))
                || text == "#% increased physical damage";
            let speed = is_weapon && text == "#% increased attack speed (local)";
            let crit = is_weapon && (text == "#% to critical hit chance" || (local && text.contains("critical hit")));
            let defences: Vec<&str> = [("armour", "armour"), ("evasion", "evasion"), ("energy shield", "ES")]
                .into_iter()
                .filter(|(d, _)| local && text.contains(d))
                .map(|(_, tag)| tag)
                .collect();
            let mods_part = matches!(group, FilterGroup::Explicit | FilterGroup::Crafted | FilterGroup::Fractured)
                || group == FilterGroup::Desecrated;
            f.covered_by = if !(rare && mods_part) {
                None
            } else if local_summed.0 && weapon_damage {
                Some(if damage_kinds.0 && text.contains("physical") {
                    "pDPS"
                } else if damage_kinds.1 && ["fire", "cold", "lightning", "elemental"].iter().any(|e| text.contains(e))
                {
                    "eDPS"
                } else {
                    "DPS"
                })
            } else if local_summed.1 && !defences.is_empty() {
                Some(if defences.len() > 1 { "defences" } else { defences[0] })
            } else if speed {
                Some("speed")
            } else if crit {
                Some("crit")
            } else {
                None
            };
            local_crit |= rare && mods_part && crit;
            local_speed |= rare && mods_part && speed;
            f.enabled = match group {
                FilterGroup::Implicit | FilterGroup::Rune | FilterGroup::Skill => false,
                _ => !unique && !waystone && f.covered_by.is_none(),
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
            if let Some(v) = value {
                for (sum, raises) in increased.iter_mut().zip(quality_kinds(&text, is_weapon, is_armour)) {
                    if raises {
                        *sum += v;
                    }
                }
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
        f.section = Section::Total;
        f.mark = "Σ".into();
        for s in stats.iter_mut().filter(|s| replaces(s)) {
            s.enabled = false;
            s.summed_in = Some(stat.id.clone());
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

    // Local crit and attack speed: searched on the weapon's own numbers instead.
    for f in &mut props {
        match &f.target {
            Target::Prop { field: "crit", .. } if local_crit => f.enabled = true,
            Target::Prop { field: "aps", .. } if local_speed => f.enabled = true,
            _ => {}
        }
    }

    // ---- 20% quality: on a weapon it raises the physical damage, on armour the defences, added to the local
    // "increased" modifiers. Corrupted and mirrored items cannot take more.
    let quality = item.quality.unwrap_or(0) as f64;
    if quality < 20.0 && !item.corrupted && !item.mirrored {
        let at20 = |v: f64, inc: f64| v * (120.0 + inc) / (100.0 + inc + quality);
        let pdps = props.iter().find(|f| matches!(&f.target, Target::Prop { field: "pdps", .. })).and_then(|f| f.value);
        for f in &mut props {
            let (Target::Prop { field, .. }, Some(v)) = (&f.target, f.value) else { continue };
            let raised = match (*field, pdps) {
                ("pdps", _) => floor_tenth(at20(v, increased[0])),
                ("dps", Some(p)) => floor_tenth(v - p + at20(p, increased[0])),
                ("ar", _) => at20(v, increased[1]).round(),
                ("ev", _) => at20(v, increased[2]).round(),
                ("es", _) => at20(v, increased[3]).round(),
                _ => continue,
            };
            if raised > v {
                let label = f.text.split_once(": ").map_or(f.label.as_str(), |(l, _)| l);
                // DPS with its tenth, as without the quality (the min under it reads as the value's floor); the physical
                // hit raised as the DPS is.
                let shown = if matches!(*field, "pdps" | "dps") { dps_number(raised) } else { format_number(raised) };
                let hits = if *field == "pdps" { physical_hits(item, raised / v) } else { String::new() };
                // The DPS beside the raised hits is worked out from those same (rounded) hits, so the line adds up as
                // the player reads it; the search keeps the exact figure.
                let line = if hits.is_empty() {
                    format!("{label}: {shown}")
                } else {
                    let aps = item.property("Attacks per Second").and_then(first_number);
                    let of_hits = aps.map(|aps| hits_avg(&hits) * aps).filter(|v| *v > 0.0).unwrap_or(raised);
                    damage_text(label, &hits, "pdps", of_hits)
                };
                // The price window tags the line "at 20% quality" while it searches the raised value.
                f.quality_swap = Some((raised, line));
            }
        }
    }

    // ---- open affixes (Ctrl+Alt+C copies of rares only: the headers say prefix or suffix)
    if let Some(open) = open_affixes(item).filter(|_| rare) {
        for (open, kind, text) in [
            (open[0], ModKind::Prefix, "# Empty Prefix Modifiers"),
            (open[1], ModKind::Suffix, "# Empty Suffix Modifiers"),
        ] {
            if open > 0
                && let Some(stat) = data.stat_by_text("pseudo", text)
            {
                let label = match (kind, open) {
                    (ModKind::Prefix, 1) => crate::tr!("1 open prefix").to_string(),
                    (ModKind::Prefix, n) => crate::tr!("{} open prefixes", n),
                    (_, 1) => crate::tr!("1 open suffix").to_string(),
                    (_, n) => crate::tr!("{} open suffixes", n),
                };
                let mut f = Filter::new(Target::Stat(stat.id.clone()), FilterGroup::Pseudo, label, Some(open as f64));
                f.min = Some(open as f64);
                f.enabled = false;
                f.section = Section::Total;
                // Not a total's "Σ": the slot it counts, as the tier column marks prefixes and suffixes.
                f.mark = if kind == ModKind::Prefix { "P+" } else { "S+" }.into();
                pseudo.push(f);
            }
        }
    }

    // ---- item states (a fractured, desecrated or crafted line has its own switch: any type, only as on the item,
    // or only normal)
    let mut toggle = |field, label, has: bool, enabled| {
        if has {
            q.toggles.push(Toggle { field, label, enabled });
        }
    };
    toggle("mirrored", "Mirrored", item.mirrored, true);
    toggle("sanctified", "Sanctified", item.sanctified, true);
    toggle("desecrated", "Desecrated", item.mods.iter().any(|m| m.desecrated), false);
    toggle("crafted", "Crafted", item.mods.iter().any(|m| m.crafted), false);

    // Every line of the item in the tooltip's order; modifiers keep the item's order within their section.
    q.filters = props;
    q.filters.extend(stats);
    q.filters.extend(pseudo);
    q.filters.sort_by_key(|f| f.section);
    q
}

/// What a local "increased" modifier raises the way quality does: [physical damage, armour, evasion, energy
/// shield]. Physical damage on weapons, defences on armour; "Global" and conditional ones do not count.
fn quality_kinds(stat_text: &str, is_weapon: bool, is_armour: bool) -> [bool; 4] {
    let text = stat_text.to_lowercase();
    let Some(rest) = text.trim_end_matches(" (local)").strip_prefix("#% increased ") else { return [false; 4] };
    if is_weapon {
        return [rest == "physical damage", false, false, false];
    }
    let defences_only = rest
        .split([' ', ','])
        .filter(|w| !w.is_empty())
        .all(|w| matches!(w, "armour" | "evasion" | "rating" | "energy" | "shield" | "and"));
    if !is_armour || !defences_only {
        return [false; 4];
    }
    [false, rest.contains("armour"), rest.contains("evasion"), rest.contains("energy shield")]
}

/// The item-state filter of a fractured, desecrated or crafted line ("misc_filters").
fn state_field(group: FilterGroup) -> Option<&'static str> {
    match group {
        FilterGroup::Fractured => Some("fractured_item"),
        FilterGroup::Desecrated => Some("desecrated"),
        FilterGroup::Crafted => Some("crafted"),
        _ => None,
    }
}

/// A desecrated modifier only desecration gives (the Abyssal Lords'...), with no normal modifier to price the item
/// as. The regex builder's data says which modifiers of an item class roll normally and which only come from
/// desecration (`tools/gen_item_mods.py` keeps it up to date); classes it does not have go by affix name.
fn desecration_only(m: &ItemMod, item_class: &str) -> bool {
    use crate::item_search::{ModSource, catalog, simplify};
    let lines: Vec<String> = m.lines.iter().map(|l| simplify(l)).collect();
    let mods: Vec<&crate::item_search::ItemMod> = catalog()
        .types
        .iter()
        .filter(|t| t.class.eq_ignore_ascii_case(item_class))
        .flat_map(|t| t.mods.iter())
        .filter(|x| lines.contains(&simplify(&x.text)))
        .collect();
    if mods.iter().any(|x| x.source == ModSource::Normal) {
        return false;
    }
    if mods.iter().any(|x| x.source == ModSource::Desecrated) {
        return true;
    }
    m.name.as_deref().is_some_and(desecration_only_name)
}

/// By affix name: the Abyssal Lords' (Amanamu's, of Kurgal...), and the jewel and waystone ones.
fn desecration_only_name(name: &str) -> bool {
    const LORDS: [&str; 3] = ["Amanamu", "Kurgal", "Ulaman"];
    const NAMES: [&str; 10] = [
        "Lightless",
        "of the Abyss",
        "Abyssal",
        "of Consumption",
        "of Cycling",
        "of Deceleration",
        "of Grasping",
        "of Retribution",
        "of Siphoning",
        "of Union",
    ];
    LORDS.iter().any(|l| name.contains(l)) || NAMES.contains(&name)
}

fn section_of(m: &ItemMod) -> Section {
    match m.kind {
        ModKind::Prefix => Section::Prefix,
        ModKind::Suffix => Section::Suffix,
        ModKind::Implicit => Section::Implicit,
        ModKind::Rune => Section::Augment,
        ModKind::Enchant => Section::Enchant,
        ModKind::Unique | ModKind::Desecrated | ModKind::Explicit => Section::Modifier,
    }
}

/// Gutter mark: "P1" for a tier 1 prefix, "S" for a crafted suffix, "I" for an implicit...
fn mark_of(m: &ItemMod) -> String {
    let tier = m.tier.map(|t| t.to_string()).unwrap_or_default();
    match m.kind {
        ModKind::Prefix => format!("P{tier}"),
        ModKind::Suffix => format!("S{tier}"),
        ModKind::Implicit => "I".into(),
        ModKind::Rune => "A".into(),
        ModKind::Enchant => "E".into(),
        _ => String::new(),
    }
}

// ---------------------------------------------------------------- open affixes

static ALLOWED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^([+-]\d+) (Prefix|Suffix) Modifiers? allowed$").unwrap());

/// How many prefixes and suffixes a rare item has room for: 3 each, 2 on jewels and tablets, changed by lines that
/// allow more or fewer: an Absent Amulet's "-1 Prefix Modifier allowed", a Penumbra Ring's "+2 Prefix Modifiers
/// allowed", Serle's Triumph's or an emotion's "+1 Suffix Modifier allowed".
pub fn affix_room(item: &ParsedItem) -> [usize; 2] {
    let class = item.item_class.to_lowercase();
    let most = if class.contains("jewel") || class.contains("tablet") { 2 } else { 3 };
    let mut room = [most; 2];
    for line in item.mods.iter().flat_map(|m| &m.lines) {
        if let Some(c) = ALLOWED.captures(line.trim())
            && let Ok(n) = c[1].parse::<i32>()
        {
            let side = usize::from(c[2].eq_ignore_ascii_case("suffix"));
            room[side] += n;
        }
    }
    room.map(|n| n.max(0) as usize)
}

/// The prefixes and suffixes a rare item still has room for, when its copy says which its modifiers are (Ctrl+Alt+C
/// headers on every one). None otherwise.
pub fn open_affixes(item: &ParsedItem) -> Option<[usize; 2]> {
    let affixes: Vec<&ItemMod> = item
        .mods
        .iter()
        .filter(|m| !matches!(m.kind, ModKind::Implicit | ModKind::Rune | ModKind::Enchant | ModKind::Unique))
        .collect();
    if item.rarity != "Rare"
        || !item.advanced
        || affixes.is_empty()
        || affixes.iter().any(|m| m.kind == ModKind::Explicit)
    {
        return None;
    }
    let room = affix_room(item);
    let count = |kind: ModKind| affixes.iter().filter(|m| m.kind == kind).count();
    Some([room[0].saturating_sub(count(ModKind::Prefix)), room[1].saturating_sub(count(ModKind::Suffix))])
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
    /// The listed item, for the preview.
    pub item: ListedItem,
    /// The player's own listing (set by the app, which knows who plays).
    pub own: bool,
}

/// A listed item as its tooltip shows it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ListedItem {
    /// "Rare", "Unique", "Magic", "Normal"...
    pub rarity: String,
    pub name: String,
    pub base: String,
    /// "Physical Damage: 35-139", "Quality: +20%". The item class line comes first, without a value.
    pub properties: Vec<String>,
    /// "Level 79 · 89 Str · 89 Dex".
    pub requirements: String,
    /// Total, physical and elemental DPS (weapons).
    pub dps: Option<(f64, f64, f64)>,
    pub lines: Vec<ListedLine>,
    pub sockets: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ListedLine {
    pub kind: ModKind,
    /// Crafted, fractured or desecrated.
    pub origin: Option<&'static str>,
    pub text: String,
    /// "P1", "S3"...
    pub tier: Option<String>,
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
    let v: Value = serde_json::from_str(text).map_err(|e| crate::tr!("bad answer: {}", e))?;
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

/// The site's text markup: "[Critical|Critical Hit] Chance" → "Critical Hit Chance", "[Physical] Damage" →
/// "Physical Damage".
pub fn clean_markup(text: &str) -> String {
    static MARKUP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[(?:[^\]|]*\|)?([^\]|]*)\]").unwrap());
    MARKUP.replace_all(text, "$1").into_owned()
}

/// The listed item's tooltip: properties, requirements and every modifier with its tier.
fn listed_item(item: &Value) -> ListedItem {
    let values = |p: &Value| {
        p["values"].as_array().into_iter().flatten().filter_map(|v| v[0].as_str()).collect::<Vec<_>>().join(", ")
    };
    let properties = item["properties"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|p| {
            let name = clean_markup(p["name"].as_str().unwrap_or_default());
            let v = values(p);
            if v.is_empty() { name } else { format!("{name}: {v}") }
        })
        .collect();
    let requirements = item["requirements"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|p| {
            let name = clean_markup(p["name"].as_str().unwrap_or_default());
            if name == "Level" { format!("Level {}", values(p)) } else { format!("{} {name}", values(p)) }
        })
        .collect::<Vec<_>>()
        .join(" · ");
    let x = &item["extended"];
    let dps = x["dps"].as_f64().map(|d| (d, x["pdps"].as_f64().unwrap_or(0.0), x["edps"].as_f64().unwrap_or(0.0)));
    let mut lines = Vec::new();
    let groups: [(&str, ModKind, Option<&'static str>); 8] = [
        ("enchantMods", ModKind::Enchant, None),
        ("runeMods", ModKind::Rune, None),
        ("implicitMods", ModKind::Implicit, None),
        ("fracturedMods", ModKind::Explicit, Some("fractured")),
        ("explicitMods", ModKind::Explicit, None),
        ("desecratedMods", ModKind::Explicit, Some("desecrated")),
        ("craftedMods", ModKind::Explicit, Some("crafted")),
        ("uniqueMods", ModKind::Unique, None),
    ];
    for (key, kind, origin) in groups {
        for m in item[key].as_array().into_iter().flatten() {
            let text = m.as_str().or_else(|| m["description"].as_str()).unwrap_or_default();
            if text.is_empty() {
                continue;
            }
            let tier = m["mods"][0]["tier"].as_str().filter(|t| !t.is_empty()).map(String::from);
            let kind = match (kind, tier.as_deref().and_then(|t| t.chars().next())) {
                (ModKind::Explicit, Some('P')) => ModKind::Prefix,
                (ModKind::Explicit, Some('S')) => ModKind::Suffix,
                (k, _) => k,
            };
            for line in clean_markup(text).lines() {
                lines.push(ListedLine { kind, origin, text: line.to_string(), tier: tier.clone() });
            }
        }
    }
    ListedItem {
        rarity: item["rarity"].as_str().unwrap_or_default().to_string(),
        name: item["name"].as_str().unwrap_or_default().to_string(),
        base: item["typeLine"].as_str().unwrap_or_default().to_string(),
        properties,
        requirements,
        dps,
        lines,
        sockets: item["sockets"].as_array().map_or(0, Vec::len),
    }
}

pub fn parse_fetch(text: &str) -> Result<Vec<Listing>, String> {
    if let Some(msg) = site_error(text) {
        return Err(msg);
    }
    let v: Value = serde_json::from_str(text).map_err(|e| crate::tr!("bad answer: {}", e))?;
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
            item: listed_item(item),
            own: false,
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
    let v: Value = serde_json::from_str(text).map_err(|e| crate::tr!("bad answer: {}", e))?;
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
            Self::Low => crate::tr!("low confidence"),
            Self::Medium => crate::tr!("medium confidence"),
            Self::High => crate::tr!("high confidence"),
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
    Some(Estimate { value, low, high, count: n, confidence: confidence(n, high / low) })
}

/// How far an estimate can be trusted: from the listings it took (`n`) and how far apart their prices are (the
/// highest over the lowest). A wide range is never "high", however many listings.
pub fn confidence(n: usize, spread: f64) -> Confidence {
    if n >= 8 && spread <= 2.0 {
        Confidence::High
    } else if n >= 4 && spread <= 4.0 {
        Confidence::Medium
    } else {
        Confidence::Low
    }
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
    age_text(now_unix - t)
}

/// An age in seconds in short: "5m", "2h", "3d", "4w".
pub fn age_text(seconds: i64) -> String {
    let s = seconds.max(0);
    match s {
        0..3600 => format!("{}m", s / 60),
        3600..86400 => format!("{}h", s / 3600),
        86400..1_209_600 => format!("{}d", s / 86400),
        _ => crate::tr!("{}w", s / 604_800),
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

/// The same list on the Portuguese trade site (same ids, Portuguese text): to read items copied on a Portuguese
/// client.
pub fn data_api_br(what: &str) -> String {
    format!("https://br.pathofexile.com/api/trade2/data/{what}")
}

/// The search on the trade site, for the browser.
pub fn search_page(league: &str, query_id: &str) -> String {
    format!("{SITE}/trade2/search/poe2/{}/{}", encode(league), encode(query_id))
}

pub fn exchange_page(league: &str, query_id: &str) -> String {
    format!("{SITE}/trade2/exchange/poe2/{}/{}", encode(league), encode(query_id))
}

/// A search for the browser with the search itself in the link (`?q=`), so it needs no query id: for when the
/// rate limit refused Pover's own search, or the filters changed since.
pub fn search_link(league: &str, body: &Value) -> String {
    format!("{SITE}/trade2/search/poe2/{}?q={}", encode(league), encode_json(&body.to_string()))
}

/// Same for the bulk exchange: `?q={"exchange": query}`.
pub fn exchange_link(league: &str, body: &Value) -> String {
    let q = json!({ "exchange": body["query"] });
    format!("{SITE}/trade2/exchange/poe2/{}?q={}", encode(league), encode_json(&q.to_string()))
}

/// Percent-encodes a JSON for a link, but keeps `{}[]:,` as they are: a URL query allows them, and they make
/// most of a JSON, so long searches stay well within the length a link handed to the browser can have.
fn encode_json(json: &str) -> String {
    let mut out = String::with_capacity(json.len() * 2);
    for b in json.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b'{' | b'}' | b'[' | b']' | b':' | b',' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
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
        for shield in ["Shields", "Tower Shields", "Crest Shields", "Targes"] {
            assert_eq!(category_of(shield), Some("armour.shield"), "{shield}");
        }
        assert_eq!(category_of("Stackable Currency"), None);
    }

    #[test]
    fn rare_ring_query() {
        let d = data();
        let item = parse_item(RING).unwrap();
        let q = build_query(&item, &d, 0.1);
        assert_eq!(q.rarity, Some("nonunique"));
        assert!(!q.by_base);
        assert_eq!(q.category.as_deref(), Some("accessory.ring"));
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
        // A fifth of the damage is elemental: both parts count.
        assert!(prop("edps").enabled);
        assert!(!prop("dps").enabled);
        // Local damage and speed are in the DPS and speed filters already: off and folded away.
        let mods: Vec<&Filter> = q.filters.iter().filter(|f| matches!(f.target, Target::Stat(_))).collect();
        assert!(!mods.is_empty() && mods.iter().all(|f| !f.enabled && f.covered_by.is_some()));
        let by_text = |t: &str| q.filters.iter().find(|f| f.text.starts_with(t)).unwrap();
        assert_eq!(by_text("Adds 10(8-12) to 20(18-22) Physical").covered_by, Some("pDPS"));
        assert_eq!(by_text("12(11-13)% increased Attack Speed").covered_by, Some("speed"));
        assert_eq!(prop("pdps").text, "Physical Damage: 40-80 · 72 pDPS");
        assert_eq!(prop("edps").text, "Cold Damage: 10-20 · 18 eDPS");
        assert_eq!(q.corrupted, Some(true));
        let body = q.search_body(ListingStatus::Online);
        assert_eq!(body["query"]["filters"]["equipment_filters"]["filters"]["pdps"]["min"], 64.0);
        assert_eq!(body["query"]["filters"]["misc_filters"]["filters"]["corrupted"]["option"], "true");
    }

    #[test]
    fn dps_min_never_above_the_item() {
        // 43-80 at 1.30 attacks per second is 79.95 pDPS: cut to 79.9, never rounded up to 80, so an exact
        // search still finds the item itself.
        let bow = BOW.replace(
            "Physical Damage: 40-80 (augmented)\nCold Damage: 10-20 (augmented)\nAttacks per Second: 1.20",
            "Physical Damage: 43-80 (augmented)\nAttacks per Second: 1.30",
        );
        let item = parse_item(&bow).unwrap();
        assert_eq!(weapon_dps(&item), Some((79.9, 0.0, 0.0)));
        let q = build_query(&item, &data(), 0.0);
        let pdps = q.filters.iter().find(|f| matches!(&f.target, Target::Prop { field: "pdps", .. })).unwrap();
        assert!(pdps.min.unwrap() <= 79.95, "{:?}", pdps.min);
        assert_eq!(pdps.text, "Physical Damage: 43-80 · 79.9 pDPS");
        assert_eq!(floor_tenth(72.0), 72.0);
        assert_eq!(floor_tenth(83.85), 83.8);
    }

    #[test]
    fn listing_age_and_currency() {
        let q = build_query(&parse_item(RING).unwrap(), &data(), 0.1);
        let body = q.search_body(ListingStatus::Securable);
        assert_eq!(body["query"]["status"]["option"], "securable");
        assert!(body["query"]["filters"].get("trade_filters").is_none());
        let picked = ListingFilter {
            status: ListingStatus::Available,
            listed: ListedWithin::ThreeDays,
            priced: PricedIn::ExaltedOrDivine,
        };
        let trade = &q.search_body(picked)["query"]["filters"]["trade_filters"]["filters"];
        assert_eq!(trade["indexed"]["option"], "3days");
        assert_eq!(trade["price"]["option"], "exalted_divine");
        let only_divine = ListingFilter { priced: PricedIn::Divine, ..picked };
        assert_eq!(
            q.search_body(only_divine)["query"]["filters"]["trade_filters"]["filters"]["price"]["option"],
            "divine"
        );
    }

    #[test]
    fn twenty_percent_quality() {
        let d = data();
        let prop = |q: &PriceQuery, field: &str| {
            q.filters
                .iter()
                .find(|f| matches!(&f.target, Target::Prop { field: x, .. } if *x == field))
                .cloned()
                .unwrap()
        };
        // Physical damage (60 average × 1.2) with 50% increased and 10% quality: (100 + 50 + 20) / (100 + 50 + 10).
        let bow = BOW.replace("--------\nCorrupted", "{ Prefix Modifier \"Cruel\" (Tier: 3) — Damage, Physical, Attack }\n50(45-55)% increased Physical Damage")
            .replace("Physical Damage: 40-80", "Quality: +10% (augmented)\nPhysical Damage: 40-80");
        let item = parse_item(&bow).unwrap();
        assert_eq!((item.quality, item.corrupted), (Some(10), false));
        let mut q = build_query(&item, &d, 0.1);
        assert!(q.has_quality20());
        assert_eq!(prop(&q, "pdps").quality_swap, Some((76.5, "Physical Damage: 43-85 · 76.8 pDPS".into())));
        assert_eq!(prop(&q, "dps").quality_swap.map(|(v, _)| v), Some(94.5));
        assert!(prop(&q, "edps").quality_swap.is_none(), "quality adds no elemental damage");

        q.set_quality20(true, 0.1);
        let pdps = prop(&q, "pdps");
        assert_eq!(
            (pdps.value, pdps.min, pdps.text.as_str()),
            (Some(76.5), Some(68.0), "Physical Damage: 43-85 · 76.8 pDPS")
        );
        let body = q.search_body(ListingStatus::Available);
        assert_eq!(body["query"]["filters"]["equipment_filters"]["filters"]["pdps"]["min"], 68.0);
        q.set_quality20(false, 0.1);
        let pdps = prop(&q, "pdps");
        assert_eq!(
            (pdps.value, pdps.min, pdps.text.as_str()),
            (Some(72.0), Some(64.0), "Physical Damage: 40-80 · 72 pDPS")
        );

        // Corrupted: no more quality.
        assert!(!build_query(&parse_item(BOW).unwrap(), &d, 0.1).has_quality20());

        // Armour: 45% increased Armour and 20% increased Armour and Evasion, 5% quality.
        let plate = parse_item(
            "Item Class: Body Armours
Rarity: Rare
Doom Shell
Full Plate
--------
Quality: +5% (augmented)
Armour: 500 (augmented)
--------
Item Level: 80
--------
{ Prefix Modifier \"Fortified\" (Tier: 2) — Defences, Armour }
+100(90-110) to Armour
{ Prefix Modifier \"Reinforced\" (Tier: 3) — Defences, Armour }
45(40-50)% increased Armour
{ Prefix Modifier \"Bulwark\" (Tier: 4) — Defences, Armour, Evasion }
20(15-25)% increased Armour and Evasion",
        )
        .unwrap();
        let q = build_query(&plate, &d, 0.1);
        assert_eq!(prop(&q, "ar").quality_swap, Some((544.0, "Armour: 544".into())));
        assert_eq!(
            quality_kinds("#% increased Armour, Evasion and Energy Shield", false, true),
            [false, true, true, true]
        );
        assert_eq!(quality_kinds("#% increased Global Armour, Evasion and Energy Shield", false, true), [false; 4]);
        assert_eq!(quality_kinds("#% increased Evasion Rating (Local)", false, true), [false, false, true, false]);
        assert_eq!(quality_kinds("#% increased Physical Damage", false, true), [false; 4]);
    }

    #[test]
    fn open_affixes_by_item_kind() {
        let rare = |class: &str, base: &str, body: &str| {
            parse_item(&format!(
                "Item Class: {class}\nRarity: Rare\nDemo Name\n{base}\n--------\nItem Level: 79\n--------\n{body}"
            ))
            .unwrap()
        };
        let p = |tier: u8, line: &str| format!("{{ Prefix Modifier \"P\" (Tier: {tier}) }}\n{line}\n");
        let s = |tier: u8, line: &str| format!("{{ Suffix Modifier \"S\" (Tier: {tier}) }}\n{line}\n");

        // A tablet has room for 2 and 2: full here (the screenshot's Delirium Tablet).
        let tablet = format!(
            "{}{}{}{}",
            p(1, "Monsters have 10(10-15)% increased Effectiveness"),
            p(1, "25(25-35)% increased Gold found in Map"),
            s(1, "Delirium Fog in Map spawns 30(15-30)% increased Fracturing Mirrors"),
            s(1, "36(30-40)% increased Quantity of Waystones found in Map"),
        );
        assert_eq!(open_affixes(&rare("Tablet", "Delirium Tablet", &tablet)), Some([0, 0]));
        // A jewel too: one of each left.
        let jewel = format!("{}{}", p(2, "+12(10-15) to maximum Life"), s(3, "+8(6-10)% to Fire Resistance"));
        assert_eq!(open_affixes(&rare("Jewels", "Emerald", &jewel)), Some([1, 1]));
        // Other equipment: 3 and 3.
        let ring = format!(
            "{}{}{}",
            p(1, "+60(55-69) to maximum Life"),
            p(2, "+30 to Spirit"),
            s(1, "+40% to Fire Resistance")
        );
        assert_eq!(open_affixes(&rare("Rings", "Gold Ring", &ring)), Some([1, 2]));
        // An Absent Amulet's implicits allow one fewer of each.
        let absent = format!(
            "{{ Implicit Modifier }}\n-1 Prefix Modifier allowed\n-1 Suffix Modifier allowed\n{}{}{}",
            p(1, "+60 to maximum Life"),
            p(2, "+30 to Spirit"),
            s(1, "+40% to Fire Resistance"),
        );
        assert_eq!(open_affixes(&rare("Amulets", "Absent Amulet", &absent)), Some([0, 1]));
        // A basic copy doesn't say which lines are prefixes.
        assert_eq!(open_affixes(&rare("Jewels", "Emerald", "+12 to maximum Life")), None);
    }

    #[test]
    fn name_click_switches_the_base_search() {
        let d = data();
        let filters = |b: &Value| b["query"]["filters"]["type_filters"]["filters"].clone();
        // A unique: by name → any unique on its base → by name again.
        let ring = parse_item("Item Class: Rings\nRarity: Unique\nAndvarius\nGold Ring\n--------\nItem Level: 50\n--------\n+40 to maximum Life").unwrap();
        let mut q = build_query(&ring, &d, 0.1);
        assert!(q.can_switch_base(Some("Andvarius")) && !q.searches_base());
        q.next_rarity(true);
        assert_eq!(q.rarity, Some("unique"), "fixed while the unique is searched by name");
        q.switch_base(Some("Andvarius"));
        assert!(q.searches_base());
        let body = q.search_body(ListingStatus::Securable);
        assert!(body["query"]["name"].is_null());
        assert_eq!(body["query"]["type"], "Gold Ring");
        assert_eq!(filters(&body)["rarity"]["option"], "unique");
        assert!(filters(&body)["category"].is_null());
        // Its rarity can change now: any rarity, then normal...
        q.next_rarity(true);
        assert_eq!(q.rarity, None);
        assert!(filters(&q.search_body(ListingStatus::Securable))["rarity"].is_null());
        q.next_rarity(true);
        assert_eq!(q.rarity, Some("normal"));
        q.switch_base(Some("Andvarius"));
        assert_eq!((q.name.as_deref(), q.rarity), (Some("Andvarius"), Some("unique")));

        // A rare: its category → its base → its category.
        let mut q = build_query(&parse_item(RING).unwrap(), &d, 0.1);
        assert!(q.can_switch_base(None) && !q.searches_base());
        q.switch_base(None);
        let body = q.search_body(ListingStatus::Securable);
        assert!(q.searches_base() && filters(&body)["category"].is_null() && body["query"]["type"].is_string());
        q.switch_base(None);
        assert!(!q.searches_base());
        // The rarity cycles through the non-unique ones.
        let seen: Vec<_> = (0..4)
            .map(|_| {
                q.next_rarity(false);
                q.rarity
            })
            .collect();
        assert_eq!(seen, vec![Some("normal"), Some("magic"), Some("rare"), Some("nonunique")]);
        // Corrupted: any → yes → no → any.
        q.corrupted = None;
        let seen: Vec<_> = (0..3)
            .map(|_| {
                q.next_corrupted();
                q.corrupted
            })
            .collect();
        assert_eq!(seen, vec![Some(true), Some(false), None]);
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

        // Ventor's Gamble: ranges with signs, from negative to positive.
        let gamble = parse_item(
            "Item Class: Rings\nRarity: Unique\nVentor's Gamble\nGold Ring\n--------\nItem Level: 80\n--------\n\
             { Unique Modifier — Elemental, Fire, Resistance }\n+23(-40-+40)% to Fire Resistance\n\
             { Unique Modifier — Elemental, Cold, Resistance }\n-12(-40-+40)% to Cold Resistance",
        )
        .unwrap();
        assert_eq!(gamble.mods[0].lines, ["+23% to Fire Resistance"]);
        assert_eq!(gamble.mods[0].ranged, ["+23(-40-+40)% to Fire Resistance"]);
        let q = build_query(&gamble, &d, 0.1);
        let res: Vec<(&str, Option<f64>)> =
            q.filters.iter().filter(|f| f.label.contains("% to")).map(|f| (f.label.as_str(), f.value)).collect();
        assert_eq!(res, [("+23% to Fire Resistance", Some(23.0)), ("-12% to Cold Resistance", Some(-12.0))]);
        assert!(q.filters.iter().filter(|f| f.label.contains("% to")).all(|f| f.searchable()));

        // A corruption changed a value that doesn't roll: the game shows the one it had, "(50)", not a range.
        let sigil = parse_item(
            "Item Class: Rings\nRarity: Unique\nAndvarius\nGold Ring\n--------\nItem Level: 80\n--------\n\
             { Unique Modifier }\n45(50)% to Fire Resistance\n{ Unique Modifier }\n+69(-60) to maximum Life\n\
             --------\nCorrupted",
        )
        .unwrap();
        assert_eq!(sigil.mods[0].lines, ["45% to Fire Resistance"]);
        assert_eq!(sigil.mods[0].ranged, ["45(50)% to Fire Resistance"]);
        let q = build_query(&sigil, &d, 0.0);
        assert!(q.unmatched.is_empty(), "{:?}", q.unmatched);

        // The Taming: one modifier on four lines, in a wording the site does not list.
        let taming = parse_item(
            "Item Class: Rings\nRarity: Unique\nThe Taming\nPrismatic Ring\n--------\nItem Level: 79\n--------\n\
             { Unique Modifier — Elemental, Fire, Cold, Lightning }\n\
             Wind Skills which can be boosted by Elemental Ground Surfaces have:\n\
             32(25-50)% chance to count as being boosted by Ignited Ground,\n\
             34(25-50)% chance to count as being boosted by Shocked Ground,\n\
             46(25-50)% chance to count as being boosted by Chilled Ground",
        )
        .unwrap();
        let q = build_query(&taming, &d, 0.0);
        let wind: Vec<&Filter> = q.filters.iter().filter(|f| f.text.contains("Ground")).collect();
        assert_eq!(wind.len(), 1);
        assert_eq!(wind[0].target, Target::Stat("explicit.stat_1555892157".into()));
        assert_eq!(wind[0].text.lines().count(), 4);
        assert_eq!(wind[0].min, Some(37.0));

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
        let link = exchange_link("Runes of Aldur", &body);
        let (page, q) = link.split_once("?q=").unwrap();
        assert_eq!(page, "https://www.pathofexile.com/trade2/exchange/poe2/Runes%20of%20Aldur");
        let q: Value = serde_json::from_str(&decode(q)).unwrap();
        assert_eq!(q, json!({ "exchange": body["query"] }));
    }

    #[test]
    fn searches_the_base_without_the_words_around_it() {
        let d = data();
        let searched = |text: &str| {
            let q = build_query(&parse_item(text).unwrap(), &d, 0.1);
            q.search_body(ListingStatus::Available)["query"]["type"].as_str().map(str::to_string)
        };
        let ring =
            |rarity: &str, name: &str| format!("Item Class: Rings\nRarity: {rarity}\n{name}\n--------\nItem Level: 80");
        // The words for quality.
        assert_eq!(searched(&ring("Normal", "Exceptional Gold Ring")).as_deref(), Some("Gold Ring"));
        assert_eq!(searched(&ring("Normal", "Superior Iron Ring")).as_deref(), Some("Iron Ring"));
        // Words Pover doesn't know yet, and a magic item copied without its affix names (Ctrl+C).
        assert_eq!(searched(&ring("Normal", "Gleaming Gold Ring")).as_deref(), Some("Gold Ring"));
        let magic = format!("{}\n--------\n+10 to Accuracy Rating", ring("Magic", "Shining Iron Ring of the Fox"));
        assert_eq!(searched(&magic).as_deref(), Some("Iron Ring"));
        // A name with no base the site lists stays as it is.
        assert_eq!(searched(&ring("Normal", "Golden Hoop")).as_deref(), Some("Golden Hoop"));
        // An unidentified unique with quality: its base's uniques.
        let unid = parse_item("Item Class: Rings\nRarity: Unique\nSuperior Gold Ring\n--------\nUnidentified").unwrap();
        assert_eq!(build_query(&unid, &d, 0.1).name.as_deref(), Some("Andvarius"));
    }

    /// Undoes [`encode`].
    fn decode(s: &str) -> String {
        let b = s.as_bytes();
        let mut out = Vec::new();
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'%' {
                out.push(u8::from_str_radix(&s[i + 1..i + 3], 16).unwrap());
                i += 3;
            } else {
                out.push(b[i]);
                i += 1;
            }
        }
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn search_in_the_link() {
        let q = build_query(&parse_item(RING).unwrap(), &data(), 0.1);
        let body = q.search_body(ListingFilter { listed: ListedWithin::Week, ..ListingFilter::default() });
        let link = search_link("Runes of Aldur", &body);
        let (page, query) = link.split_once("?q=").unwrap();
        assert_eq!(page, "https://www.pathofexile.com/trade2/search/poe2/Runes%20of%20Aldur");
        // No quote, space, & or # left to break the link or the command line that hands it to the browser.
        assert!(query.bytes().all(|c| c.is_ascii_alphanumeric() || b"-_.~%{}[]:,".contains(&c)));
        assert!(query.starts_with("{%22query%22:{"));
        let back: Value = serde_json::from_str(&decode(query)).unwrap();
        assert_eq!(back, body);
        assert_eq!(back["query"]["filters"]["trade_filters"]["filters"]["indexed"]["option"], "1week");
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
        let texts: Vec<&str> = l[0].item.lines.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(texts, ["12% increased Rarity of Items found", "+102 to maximum Life"]);
        assert_eq!(l[0].item.lines[0].kind, ModKind::Implicit);

        // Today's answers: modifiers with their tier, text markup, properties and DPS.
        let crossbow = r#"{"result":[{"id":"c","listing":{"indexed":"2026-06-18T10:41:11Z",
            "price":{"amount":4,"currency":"exalted"},"account":{"name":"Seller#9","lastCharacterName":"Bolt"}},
            "item":{"rarity":"Rare","name":"Dread Core","typeLine":"Siege Crossbow","ilvl":80,
            "properties":[{"name":"[Crossbow]","values":[]},{"name":"[Physical] Damage","values":[["35-139",1]]},
              {"name":"[Critical|Critical Hit] Chance","values":[["5.00%",0]]}],
            "requirements":[{"name":"Level","values":[["79",0]]},{"name":"[Strength|Str]","values":[["89",0]]}],
            "extended":{"dps":172.42,"pdps":172.42,"edps":0},
            "implicitMods":[{"description":"[Grenade] Skills Fire an additional [Projectile|Projectile]","mods":[{}]}],
            "explicitMods":[{"description":"21% increased [Physical] Damage","mods":[{"name":"Journeyman's","tier":"P7"}]},
              {"description":"+28 to [Strength|Strength]","mods":[{"name":"of the Leviathan","tier":"S2"}]}],
            "craftedMods":[{"description":"+3 to Level of all [Attack] Skills","mods":[{"tier":"S1"}]}]}}]}"#;
        let it = &parse_fetch(crossbow).unwrap()[0].item;
        assert_eq!((it.name.as_str(), it.base.as_str(), it.rarity.as_str()), ("Dread Core", "Siege Crossbow", "Rare"));
        assert_eq!(it.properties, ["Crossbow", "Physical Damage: 35-139", "Critical Hit Chance: 5.00%"]);
        assert_eq!(it.requirements, "Level 79 · 89 Str");
        assert_eq!(it.dps, Some((172.42, 172.42, 0.0)));
        let shown: Vec<(ModKind, Option<&str>, &str, Option<&str>)> =
            it.lines.iter().map(|m| (m.kind, m.origin, m.text.as_str(), m.tier.as_deref())).collect();
        assert_eq!(
            shown,
            [
                (ModKind::Implicit, None, "Grenade Skills Fire an additional Projectile", None),
                (ModKind::Prefix, None, "21% increased Physical Damage", Some("P7")),
                (ModKind::Suffix, None, "+28 to Strength", Some("S2")),
                (ModKind::Suffix, Some("crafted"), "+3 to Level of all Attack Skills", Some("S1")),
            ]
        );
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
    const CROSSBOW: &str = "Item Class: Crossbows
Rarity: Rare
Apocalypse Core
Siege Crossbow
--------
Quality: +20% (augmented)
Physical Damage: 35-138 (augmented)
Lightning Damage: 21-778 (augmented)
Critical Hit Chance: 10.00% (augmented)
Attacks per Second: 1.93 (augmented)
Reload Time: 0.64
--------
Requires: Level 79, 85 Str, 85 Dex
--------
Sockets: S S
--------
Item Level: 81
--------
Forged by the Ire of Aldur
Gain 5% of Damage as Extra Damage of all Elements (rune)
--------
{ Implicit Modifier }
Grenade Skills Fire an additional Projectile (implicit)
--------
{ Prefix Modifier \"Electrocuting\" (Tier: 1) — Damage, Elemental, Lightning, Attack }
Adds 8(1-19) to 331(310-358) Lightning Damage
{ Prefix Modifier \"Discharging\" (Tier: 2) — Damage, Elemental, Lightning, Attack }
Adds 6(1-16) to 259(239-300) Lightning Damage
{ Prefix Modifier \"Shocking\" (Tier: 3) — Damage, Elemental, Lightning, Attack }
Adds 7(1-13) to 188(168-231) Lightning Damage
{ Suffix Modifier \"of Destruction\" (Tier: 1) — Attack, Critical }
+5(4.41-5)% to Critical Hit Chance
{ Suffix Modifier \"of Celebration\" (Tier: 1) — Attack, Speed }
17(17-19)% increased Attack Speed
{ Crafted Suffix Modifier }
+3 to Level of all Attack Skills
--------
Corrupted";

    #[test]
    fn bounds_nudge_and_flip() {
        let mut f = Filter::new(
            Target::Prop { group: "equipment_filters", field: "pdps" },
            FilterGroup::Property,
            "pDPS".into(),
            Some(166.9),
        );
        f.set_spread(0.1);
        assert_eq!((f.min, f.max, f.step()), (Some(150.0), None, 8.0));
        f.nudge(false, 1.0);
        assert_eq!(f.min, Some(160.0)); // snaps to the step
        f.nudge(true, -1.0); // an empty max starts from the item's value
        assert_eq!(f.max, Some(160.0));
        f.flip_bound(true);
        assert_eq!(f.max, None);
        f.flip_bound(true);
        assert_eq!(f.max, Some(166.9));
        // Lower is better: the spread loosens the max.
        let mut reload = Filter::new(
            Target::Prop { group: "equipment_filters", field: "reload_time" },
            FilterGroup::Property,
            "Reload".into(),
            Some(0.64),
        );
        reload.lower_better = true;
        reload.set_spread(0.1);
        assert_eq!((reload.min, reload.max, reload.step()), (None, Some(0.71), 0.05));
        reload.nudge(true, -1.0);
        assert_eq!(reload.max, Some(0.65));
        // Small whole numbers stay exact.
        let mut lvl = Filter::new(Target::Stat("x".into()), FilterGroup::Explicit, "+3 to Level".into(), Some(3.0));
        lvl.set_spread(0.2);
        assert_eq!(lvl.min, Some(3.0));
    }

    #[test]
    fn armour_lines_that_are_the_characters() {
        let d = data();
        let gloves = parse_item(
            "Item Class: Gloves\nRarity: Rare\nDemo Grip\nOpulent Gloves\n--------\nArmour: 120\n--------\n\
             Item Level: 82\n--------\n\
             { Prefix Modifier \"P\" (Tier: 3) }\n+295(237-346) to Accuracy Rating\n\
             { Prefix Modifier \"P\" (Tier: 2) }\n40(35-45)% increased Armour\n\
             { Suffix Modifier \"S\" (Tier: 1) }\n16(14-16)% increased Attack Speed",
        )
        .unwrap();
        let q = build_query(&gloves, &d, 0.0);
        let id = |label: &str| q.filters.iter().find(|f| f.label.contains(label)).map(|f| f.target.clone());
        // Gloves' attack speed and accuracy are the character's; only their defences are the gloves' own.
        assert_eq!(id("Attack Speed"), Some(Target::Stat("explicit.stat_681332047".into())));
        assert_eq!(id("Accuracy"), Some(Target::Stat("explicit.stat_803737631".into())));
        assert_eq!(id("increased Armour"), Some(Target::Stat("explicit.stat_1062208444".into())));
    }

    #[test]
    fn lines_where_less_is_better() {
        let d = data();
        let cap = parse_item(
            "Item Class: Helmets\nRarity: Unique\nConstricting Command\nViper Cap\n--------\nEvasion Rating: 179\n\
             --------\nItem Level: 81\n--------\n\
             { Unique Modifier — Life }\n+80(80-120) to maximum Life\n\
             { Unique Modifier }\nRequire 4(4-2) fewer enemies to be Surrounded",
        )
        .unwrap();
        // The site's "additional" stat at -4: a max, so only as few enemies or fewer, at any spread.
        for spread in [0.0, 0.1, 0.3] {
            let q = build_query(&cap, &d, spread);
            let f = q.filters.iter().find(|f| f.label.contains("Surrounded")).unwrap();
            assert_eq!(f.target, Target::Stat("explicit.stat_2267564181".into()));
            assert_eq!((f.value, f.lower_better, f.min, f.max), (Some(-4.0), true, None, Some(-4.0)), "{spread}");
        }
        let mut q = build_query(&cap, &d, 0.0);
        let i = q.filters.iter().position(|f| f.label.contains("Surrounded")).unwrap();
        q.filters[i].enabled = true;
        let body = q.search_body(ListingStatus::Available);
        let stat = &body["query"]["stats"][0]["filters"][0];
        assert_eq!((stat["id"].as_str(), &stat["value"]), (Some("explicit.stat_2267564181"), &json!({ "max": -4.0 })));
        // The wheel moves it through zero and on.
        let f = &mut q.filters[i];
        f.nudge(true, 1.0);
        assert_eq!(f.max, Some(-3.0));
        for _ in 0..4 {
            f.nudge(true, 1.0);
        }
        assert_eq!(f.max, Some(1.0));

        // A rare's "reduced" line searched on the site's "increased" stat: a max, loosened by the spread.
        let boots = parse_item(
            "Item Class: Boots\nRarity: Rare\nDoom Track\nLeatherbound Boots\n--------\nItem Level: 80\n--------\n\
             15% reduced Slowing Potency of Debuffs on You",
        )
        .unwrap();
        let q = build_query(&boots, &d, 0.1);
        let f = q.filters.iter().find(|f| f.label.contains("Slowing")).unwrap();
        assert_eq!((f.value, f.min, f.max), (Some(-15.0), None, Some(-13.0)));
        // A downside below zero, where more is better: a min, as bad or less.
        let mut res = Filter::new(Target::Stat("x".into()), FilterGroup::Explicit, "-12% to Cold".into(), Some(-12.0));
        res.set_spread(0.1);
        assert_eq!((res.min, res.max), (Some(-14.0), None));
    }

    #[test]
    fn crafted_and_forged_lines() {
        let item = parse_item(CROSSBOW).unwrap();
        assert_eq!(item.forged.as_deref(), Some("Ire of Aldur"));
        assert_eq!((item.sockets, item.level_req, item.quality), (2, Some(79), Some(20)));
        let rune = item.mods.iter().find(|m| m.kind == ModKind::Rune).unwrap();
        assert_eq!(rune.lines, vec!["Gain 5% of Damage as Extra Damage of all Elements"]);
        let crafted: Vec<&ItemMod> = item.mods.iter().filter(|m| m.crafted).collect();
        assert_eq!(crafted.len(), 1);
        assert_eq!(
            (crafted[0].kind, crafted[0].lines[0].as_str()),
            (ModKind::Suffix, "+3 to Level of all Attack Skills")
        );
        // Basic copy: the "(crafted)" tag.
        let basic = parse_item(
            "Item Class: Rings
Rarity: Rare
A
Gold Ring
--------
Item Level: 80
--------
+3 to Level of all Attack Skills (crafted)",
        )
        .unwrap();
        assert!(basic.mods[0].crafted);
        assert_eq!(basic.mods[0].lines[0], "+3 to Level of all Attack Skills");
    }

    #[test]
    fn every_line_in_tooltip_order() {
        let d = data();
        let q = build_query(&parse_item(RING).unwrap(), &d, 0.1);
        let lines: Vec<(Section, &str, &str)> =
            q.filters.iter().map(|f| (f.section, f.mark.as_str(), f.text.as_str())).collect();
        assert_eq!(
            lines,
            vec![
                (Section::Item, "", "Requires: Level 40"),
                (Section::Item, "", "Item Level: 81"),
                (Section::Implicit, "I", "12(6-15)% increased Rarity of Items found"),
                (Section::Prefix, "P1", "+102(100-119) to maximum Life"),
                (Section::Suffix, "S3", "+30(26-30)% to Cold Resistance"),
                (Section::Suffix, "S4", "+8(6-9)% to all Elemental Resistances"),
                (Section::Suffix, "S1", "23(22-24)% increased Cast Speed"),
                (Section::Suffix, "S", "Some unknown modifier 5"),
                (Section::Total, "Σ", "+54% total Elemental Resistance"),
            ]
        );
        // The line the trade site does not know is shown, never searched.
        let unknown = &q.filters[7];
        assert!(!unknown.searchable() && !unknown.enabled);
        assert_eq!(
            q.search_body(ListingStatus::Available)["query"]["stats"][0]["filters"].as_array().unwrap().len(),
            3
        );
    }

    #[test]
    fn a_normal_base_starts_with_its_base_and_sockets() {
        let d = data();
        let text = "Item Class: Rings\nRarity: Normal\nGold Ring\n--------\nSockets: S S S\n--------\nItem Level: 81";
        let q = build_query(&parse_item(text).unwrap(), &d, 0.1);
        assert!(q.searches_base() && q.rarity == Some("normal"));
        let sockets = |q: &PriceQuery| {
            let f = q.filters.iter().find(|f| matches!(f.target, Target::Prop { field: "rune_sockets", .. })).unwrap();
            (f.enabled, f.min)
        };
        assert_eq!(sockets(&q), (true, Some(3.0)));
        let body = q.search_body(ListingStatus::Available);
        assert_eq!(body["query"]["type"], "Gold Ring");
        assert_eq!(body["query"]["filters"]["equipment_filters"]["filters"]["rune_sockets"]["min"], 3.0);
        // A rare sells on its modifiers: its sockets wait for a click.
        let rare = text.replace("Normal\n", "Rare\nGrim Turn\n");
        assert!(!sockets(&build_query(&parse_item(&rare).unwrap(), &d, 0.1)).0);
    }

    #[test]
    fn a_waystone_starts_with_its_totals() {
        let d = data();
        let text = "Item Class: Waystones\nRarity: Rare\nGrim Haven\nWaystone (Tier 15)\n--------\n\
                    Waystone Tier: 15\nRevives Available: 1\nItem Rarity: +45% (augmented)\n\
                    Monster Rarity: +30% (augmented)\nPack Size: +12% (augmented)\n\
                    Waystone Drop Chance: +120% (augmented)\nMonster Effectiveness: +13% (augmented)\n--------\n\
                    Item Level: 79\n--------\n{ Prefix Modifier \"Virile\" (Tier: 1) }\n+40 to maximum Life";
        let q = build_query(&parse_item(text).unwrap(), &d, 0.0);
        let on: Vec<(&str, Option<f64>)> = q
            .filters
            .iter()
            .filter(|f| f.enabled)
            .filter_map(|f| if let Target::Prop { field, .. } = f.target { Some((field, f.min)) } else { None })
            .collect();
        assert_eq!(
            on,
            [
                ("map_tier", Some(15.0)),
                ("map_iir", Some(45.0)),
                ("map_rare_monsters", Some(30.0)),
                ("map_packsize", Some(12.0)),
                ("map_bonus", Some(120.0)),
                ("map_magic_monsters", Some(13.0))
            ]
        );
        // None of its modifiers, but each can still be picked.
        let mods: Vec<&Filter> = q.filters.iter().filter(|f| matches!(f.target, Target::Stat(_))).collect();
        assert!(!mods.is_empty() && mods.iter().all(|f| !f.enabled));
        let body = q.search_body(ListingStatus::Available);
        assert_eq!(body["query"]["stats"][0]["filters"].as_array().unwrap().len(), 0);
        assert_eq!(body["query"]["filters"]["map_filters"]["filters"].as_object().unwrap().len(), 6);
    }

    #[test]
    fn fractured_items_any_only_or_none() {
        let d = data();
        let text = RING.replace("{ Prefix Modifier \"Virile\"", "{ Fractured Prefix Modifier \"Virile\"");
        let mut q = build_query(&parse_item(&text).unwrap(), &d, 0.1);
        let asked = |q: &PriceQuery| {
            let body = q.search_body(ListingStatus::Available)["query"].clone();
            let ids = body["stats"][0]["filters"].to_string();
            (body["filters"]["misc_filters"]["filters"]["fractured_item"]["option"].clone(), ids.contains("fractured."))
        };
        assert!(q.can_be_fractured());
        assert_eq!(asked(&q), (Value::Null, false));
        q.next_fractured();
        assert_eq!(asked(&q), (json!("true"), false));
        // A line set to fractured only can't be on an item that isn't: it counts as a normal one.
        for f in &mut q.filters {
            f.line_type = LineType::Only;
        }
        assert_eq!(asked(&q), (json!("true"), true));
        q.next_fractured();
        assert_eq!(asked(&q), (json!("false"), false));
        q.next_fractured();
        assert_eq!(q.fractured, None);
        let unique = parse_item("Item Class: Rings\nRarity: Unique\nAndvarius\nGold Ring").unwrap();
        assert!(!build_query(&unique, &d, 0.1).can_be_fractured());
    }

    #[test]
    fn fractured_line_searches_any_type_first() {
        let d = data();
        let text = RING.replace(
            "{ Prefix Modifier \"Virile\" (Tier: 1) — Life }",
            "{ Fractured Prefix Modifier \"Virile\" (Tier: 1) — Life }",
        );
        let item = parse_item(&text).unwrap();
        assert!(item.mods.iter().any(|m| m.fractured));
        let mut q = build_query(&item, &d, 0.1);
        assert!(q.toggles.iter().all(|t| t.field != "fractured_item"));
        let i = q.filters.iter().position(|f| f.group == FilterGroup::Fractured).unwrap();
        let life = &q.filters[i];
        assert_eq!(life.target, Target::Stat("fractured.stat_3299347043".into()));
        assert_eq!(life.normal.as_deref(), Some("explicit.stat_3299347043"));
        assert!(life.enabled && life.line_type == LineType::Any && life.state() == Some("fractured"));
        let stats = |q: &PriceQuery| q.search_body(ListingStatus::Available)["query"]["stats"].clone();
        let ids = |q: &PriceQuery| -> Vec<String> {
            stats(q)[0]["filters"].as_array().unwrap().iter().map(|f| f["id"].to_string()).collect()
        };
        let misc = |q: &PriceQuery| q.search_body(ListingStatus::Available)["query"]["filters"]["misc_filters"].clone();
        // Of any type (the default): the normal stat, which the site matches on the fractured modifier too, and
        // nothing about fractures. No group of its own: an anonymous search takes only three.
        let s = stats(&q);
        assert_eq!(s.as_array().unwrap().len(), 1);
        assert!(ids(&q).contains(&"\"explicit.stat_3299347043\"".to_string()));
        assert!(!ids(&q).contains(&"\"fractured.stat_3299347043\"".to_string()));
        let life = s[0]["filters"].as_array().unwrap().iter().find(|f| f["id"] == "explicit.stat_3299347043").unwrap();
        assert!(life["value"]["min"].is_number());
        assert!(misc(&q).is_null());
        // Only fractured.
        q.filters[i].line_type = q.filters[i].line_type.next();
        assert_eq!(q.filters[i].searched_as(), LineType::Only);
        assert!(ids(&q).contains(&"\"fractured.stat_3299347043\"".to_string()));
        assert_eq!(stats(&q).as_array().unwrap().len(), 1);
        assert!(misc(&q).is_null());
        // As if the line were a normal modifier: the explicit stat, on items without a fractured line.
        q.filters[i].line_type = q.filters[i].line_type.next();
        assert_eq!(q.filters[i].searched_as(), LineType::Normal);
        assert!(ids(&q).contains(&"\"explicit.stat_3299347043\"".to_string()));
        assert_eq!(misc(&q)["filters"]["fractured_item"]["option"], "false");
        // A dropped line asks nothing about fractures.
        q.filters[i].enabled = false;
        assert!(misc(&q).is_null());
        assert_eq!(stats(&q).as_array().unwrap().len(), 1);
        // Round again: any type.
        assert_eq!(LineType::Normal.next(), LineType::Any);
    }

    #[test]
    fn starts_with_the_lines_the_build_uses() {
        let d = data();
        let fresh = build_query(&parse_item(RING).unwrap(), &d, 0.1);
        let lines = fresh.build_lines();
        let labels: Vec<&str> = lines.iter().map(|(_, l)| l.as_str()).collect();
        assert_eq!(
            labels,
            vec![
                "+102 to maximum Life",
                "+30% to Cold Resistance",
                "+8% to all Elemental Resistances",
                "23% increased Cast Speed"
            ]
        );
        let on = |q: &PriceQuery, text: &str| q.filters.iter().find(|f| f.text.contains(text)).unwrap().enabled;
        let total = "total Elemental Resistance";

        // Life and the cold resistance matter: life on, the resistance through its total, cast speed off.
        let mut q = fresh.clone();
        let matter = [true, true, false, false];
        let picks: Vec<(usize, bool)> = lines.iter().map(|(i, _)| *i).zip(matter).collect();
        assert!(q.pick_for_build(&picks));
        assert!(on(&q, "maximum Life") && !on(&q, "Cast Speed") && !on(&q, "Cold Resistance") && on(&q, total));
        assert!(q.filters[lines[1].0].for_build && !q.filters[lines[3].0].for_build);

        // Only life: the resistances' total goes off too.
        let mut q = fresh.clone();
        let picks: Vec<(usize, bool)> = lines.iter().map(|(i, _)| *i).zip([true, false, false, false]).collect();
        assert!(q.pick_for_build(&picks));
        assert!(on(&q, "maximum Life") && !on(&q, total));

        // Nothing matters: the check starts as usual.
        let mut q = fresh.clone();
        let picks: Vec<(usize, bool)> = lines.iter().map(|(i, _)| (*i, false)).collect();
        assert!(!q.pick_for_build(&picks));
        assert_eq!(q, fresh);
    }

    #[test]
    fn crafted_line_has_a_normal_version_too() {
        let d = data();
        let text = RING.replace(
            "{ Suffix Modifier \"of Legerdemain\" (Tier: 1) — Caster, Speed }",
            "{ Crafted Suffix Modifier — Caster, Speed }",
        );
        let item = parse_item(&text).unwrap();
        assert!(item.mods.iter().any(|m| m.crafted));
        let mut q = build_query(&item, &d, 0.1);
        let i = q.filters.iter().position(|f| f.group == FilterGroup::Crafted).unwrap();
        assert_eq!(q.filters[i].target, Target::Stat("crafted.stat_2891184298".into()));
        assert_eq!(q.filters[i].normal.as_deref(), Some("explicit.stat_2891184298"));
        assert_eq!(q.filters[i].state(), Some("crafted"));
        q.filters[i].line_type = LineType::Normal;
        let body = q.search_body(ListingStatus::Available);
        assert_eq!(body["query"]["filters"]["misc_filters"]["filters"]["crafted"]["option"], "false");
    }

    #[test]
    fn desecration_only_modifiers_come_from_the_catalog() {
        let item = parse_item(
            "Item Class: Rings
Rarity: Rare
Doom Loop
Gold Ring
--------
Item Level: 81
--------
{ Desecrated Prefix Modifier (Tier: 1) — Life }
+102(100-119) to maximum Life
{ Desecrated Suffix Modifier — Elemental, Fire, Chaos, Resistance }
+15(13-17)% to Fire and Chaos Resistances",
        )
        .unwrap();
        // No affix names: the regex builder's data knows life rolls normally on rings, the hybrid only from
        // desecration.
        assert!(!desecration_only(&item.mods[0], "Rings"));
        assert!(desecration_only(&item.mods[1], "Rings"));
        // A class the data does not have goes by name.
        let mut lord = item.mods[0].clone();
        lord.name = Some("of Kurgal".into());
        assert!(desecration_only(&lord, "Waystones"));
        assert!(!desecration_only(&item.mods[0], "Waystones"));
    }

    #[test]
    fn desecrated_line_can_search_as_normal_unless_exclusive() {
        let d = data();
        let item = parse_item(
            "Item Class: Rings
Rarity: Rare
Doom Loop
Gold Ring
--------
Item Level: 81
--------
{ Desecrated Prefix Modifier \"Virile\" (Tier: 1) — Life }
+102(100-119) to maximum Life
{ Desecrated Suffix Modifier \"of Kurgal\" — Elemental, Cold, Chaos, Resistance }
+15(13-17)% to Cold and Chaos Resistances",
        )
        .unwrap();
        let mut q = build_query(&item, &d, 0.1);
        let life = q.filters.iter().position(|f| f.text.contains("maximum Life")).unwrap();
        let lord = q.filters.iter().position(|f| f.text.contains("Cold and Chaos")).unwrap();
        assert_eq!(q.filters[life].target, Target::Stat("desecrated.stat_3299347043".into()));
        assert_eq!(q.filters[life].normal.as_deref(), Some("explicit.stat_3299347043"));
        assert_eq!(q.filters[life].state(), Some("desecrated"));
        // Kurgal's modifiers only come from desecration: no normal version to search.
        assert_eq!(q.filters[lord].target, Target::Stat("desecrated.stat_77".into()));
        assert_eq!(q.filters[lord].normal, None);

        let misc = |q: &PriceQuery| q.search_body(ListingStatus::Available)["query"]["filters"]["misc_filters"].clone();
        assert_eq!(q.filters[lord].searched_as(), LineType::Only);
        q.filters[life].line_type = LineType::Normal;
        q.filters[lord].enabled = true;
        // The lord's line still asks for a desecrated item.
        assert!(misc(&q).is_null());
        q.filters[lord].enabled = false;
        assert_eq!(misc(&q)["filters"]["desecrated"]["option"], "false");
        // ...unless the player asked for desecrated items.
        q.toggles.iter_mut().find(|t| t.field == "desecrated").unwrap().enabled = true;
        assert_eq!(misc(&q)["filters"]["desecrated"]["option"], "true");
    }

    /// The site's real category list (`POVER_TRADE_DATA`/trade-filters.json) gives what the built-in table gives.
    #[test]
    #[ignore]
    fn categories_real_data() {
        let dir = std::env::var("POVER_TRADE_DATA").expect("POVER_TRADE_DATA");
        let read = |f: &str| std::fs::read_to_string(format!("{dir}/trade-{f}.json")).unwrap();
        let mut d = TradeData::from_json(&read("leagues"), &read("stats"), &read("items"), &read("static")).unwrap();
        d.set_filters(&read("filters")).unwrap();
        let classes = [
            "Bows",
            "Crossbows",
            "Quarterstaves",
            "Staves",
            "Wands",
            "Sceptres",
            "Daggers",
            "Spears",
            "Talismans",
            "One Hand Swords",
            "One Hand Axes",
            "One Hand Maces",
            "Two Hand Swords",
            "Two Hand Axes",
            "Two Hand Maces",
            "Fishing Rods",
            "Helmets",
            "Body Armours",
            "Gloves",
            "Boots",
            "Shields",
            "Bucklers",
            "Foci",
            "Quivers",
            "Amulets",
            "Rings",
            "Belts",
            "Jewels",
            "Life Flasks",
            "Mana Flasks",
            "Charms",
            "Skill Gems",
            "Support Gems",
            "Waystones",
            "Tablet",
            "Relics",
            "Omen",
        ];
        for class in classes {
            assert_eq!(d.category_for(class), category_of(class), "{class}");
        }
    }

    /// The crossbow from a PoE Overlay II comparison, priced with the real trade data (`POVER_TRADE_DATA`).
    #[test]
    #[ignore]
    fn crossbow_real_data() {
        let dir = std::env::var("POVER_TRADE_DATA").expect("POVER_TRADE_DATA");
        let read = |f: &str| std::fs::read_to_string(format!("{dir}/trade-{f}.json")).unwrap();
        let d = TradeData::from_json(&read("leagues"), &read("stats"), &read("items"), &read("static")).unwrap();
        let item = parse_item(CROSSBOW).unwrap();
        assert_eq!(item.forged.as_deref(), Some("Ire of Aldur"));
        assert!(item.mods.iter().any(|m| m.crafted));
        let q = build_query(&item, &d, 0.1);
        for f in &q.filters {
            println!(
                "{:5} {:5} {:10} {:45} value {:?} min {:?} max {:?}",
                f.enabled,
                f.covered_by.unwrap_or(""),
                f.group.label(),
                f.text,
                f.value,
                f.min,
                f.max
            );
        }
        println!("unmatched {:?}", q.unmatched);
        println!("toggles {:?}", q.toggles);
        println!("{}", q.search_body(ListingStatus::Available));
    }

    /// A Breach Tablet's count of Rare Monsters, which the site lists for one ("an additional Rare Monster"), with
    /// the real trade data (`POVER_TRADE_DATA`).
    #[test]
    #[ignore]
    fn breach_tablet_real_data() {
        let dir = std::env::var("POVER_TRADE_DATA").expect("POVER_TRADE_DATA");
        let read = |f: &str| std::fs::read_to_string(format!("{dir}/trade-{f}.json")).unwrap();
        let d = TradeData::from_json(&read("leagues"), &read("stats"), &read("items"), &read("static")).unwrap();
        let text = "Item Class: Tablet\nRarity: Magic\nBreeding Breach Tablet of the Invasion\n--------\n\
            Item Level: 80\n--------\n{ Implicit Modifier }\nAdds an Otherworldy Breach to a Map\n\
            10(10-10) uses remaining\n--------\n\
            { Prefix Modifier \"Breeding\" (Tier: 1) }\n7(5-7)% increased Pack Size in Map\n\
            { Suffix Modifier \"of the Invasion\" (Tier: 1) }\n\
            Unstable Breaches in Map spawn 2(1-2) additional Rare Monsters when Stabilised\n";
        let item = parse_item(text).unwrap();
        let q = build_query(&item, &d, 0.0);
        for f in &q.filters {
            println!("{:5} {:45} {:?} value {:?}", f.enabled, f.text, f.target, f.value);
        }
        let f = q.filters.iter().find(|f| f.text.starts_with("Unstable Breaches")).expect("the line");
        assert_eq!(f.target, Target::Stat("explicit.stat_3762913035".into()));
        assert_eq!(f.value, Some(2.0));
        // Its uses: "# use remaining" on the site.
        let f = q.filters.iter().find(|f| f.text.contains("uses remaining")).expect("the implicit");
        assert_eq!((&f.target, f.value), (&Target::Stat("implicit.stat_2219129443".into()), Some(10.0)));
        assert!(!f.enabled);
        assert!(q.unmatched.is_empty(), "{:?}", q.unmatched);
    }

    /// A corrupted unique's fixed values, which the game shows with the ones they had ("45(50)%"), with the real trade
    /// data (`POVER_TRADE_DATA`).
    #[test]
    #[ignore]
    fn surefooted_sigil_real_data() {
        let dir = std::env::var("POVER_TRADE_DATA").expect("POVER_TRADE_DATA");
        let read = |f: &str| std::fs::read_to_string(format!("{dir}/trade-{f}.json")).unwrap();
        let d = TradeData::from_json(&read("leagues"), &read("stats"), &read("items"), &read("static")).unwrap();
        let text = "Item Class: Amulets\nRarity: Unique\nSurefooted Sigil\nJade Amulet\n--------\n\
            Requires: Level 8\n--------\nItem Level: 80\n--------\nAllocates Chakra of Thought (enchant)\n--------\n\
            { Implicit Modifier — Attribute }\n+12(10-15) to Dexterity\n--------\n\
            { Unique Modifier — Life }\n+69(40-60) to maximum Life\n\
            { Unique Modifier — Attribute }\n+18(10-15) to Dexterity\n\
            { Unique Modifier }\n+1.1(1) metres to Dodge Roll distance\n\
            { Unique Modifier — Evasion }\n45(50)% increased Evasion Rating if you've Dodge Rolled Recently\n\
            { Unique Modifier }\nSkills which leap into the air grant Agility when you land\n--------\nCorrupted";
        let q = build_query(&parse_item(text).unwrap(), &d, 0.0);
        for f in &q.filters {
            println!("{:5} {:45} {:?} value {:?}", f.enabled, f.text, f.target, f.value);
        }
        let of = |t: &str| {
            let f = q.filters.iter().find(|f| f.text.contains(t)).expect(t);
            (f.target.clone(), f.value)
        };
        assert_eq!(of("Dodge Roll distance"), (Target::Stat("explicit.stat_258119672".into()), Some(1.1)));
        assert_eq!(of("increased Evasion"), (Target::Stat("explicit.stat_1040569494".into()), Some(45.0)));
        assert!(q.unmatched.is_empty(), "{:?}", q.unmatched);
    }
}

#[cfg(test)]
mod amount_tests {
    use super::format_amount;

    #[test]
    fn amounts_have_thousands_separators() {
        assert_eq!(format_amount(145356.0), "145,356");
        assert_eq!(format_amount(1088.0), "1,088");
        assert_eq!(format_amount(47.5), "47.5");
        assert_eq!(format_amount(999.0), "999");
        assert_eq!(format_amount(-1234567.0), "-1,234,567");
    }
}
