//! poe.ninja economy for PoE2: price tables per category (in divine orbs, with the 7-day change), one item's
//! daily history, and the league list. Ids are the trade site's exchange ids ("exalted", "lesser-desert-rune").

use serde::Deserialize;

use crate::item::encode;

pub const SITE: &str = "https://poe.ninja";

/// Categories with prices: (API type, label).
pub const CATEGORIES: [(&str, &str); 14] = [
    ("Currency", "Currency"),
    ("Fragments", "Fragments"),
    ("Runes", "Runes"),
    ("SoulCores", "Soul Cores"),
    ("Idols", "Idols"),
    ("Essences", "Essences"),
    ("Ritual", "Omens"),
    ("Abyss", "Abyssal Bones"),
    ("UncutGems", "Uncut Gems"),
    ("LineageSupportGems", "Lineage Gems"),
    ("Expedition", "Expedition"),
    ("Delirium", "Delirium"),
    ("Breach", "Breach"),
    ("Verisium", "Verisium"),
];

/// The category of lineage support gems: a price check takes their price from it, not from the trade site.
pub const LINEAGE_GEMS: &str = "LineageSupportGems";

/// A category's name in Pover's language ("Ritual" → "Omens").
pub fn category_label(kind: &str) -> &str {
    match kind {
        "Currency" => crate::tr!("Currency"),
        "Fragments" => crate::tr!("Fragments"),
        "Runes" => crate::tr!("Runes"),
        "SoulCores" => crate::tr!("Soul Cores"),
        "Idols" => crate::tr!("Idols"),
        "Essences" => crate::tr!("Essences"),
        "Ritual" => crate::tr!("Omens"),
        "Abyss" => crate::tr!("Abyssal Bones"),
        "UncutGems" => crate::tr!("Uncut Gems"),
        "LineageSupportGems" => crate::tr!("Lineage Gems"),
        "Expedition" => crate::tr!("Expedition"),
        "Delirium" => crate::tr!("Delirium"),
        "Breach" => crate::tr!("Breach"),
        _ => CATEGORIES.iter().find(|(k, _)| *k == kind).map_or(kind, |(_, l)| l),
    }
}

/// poe.ninja names its categories like the trade site's exchange groups, so a group the list above does not have
/// (a new league's) is tried too. These are not: the trade site's "Vaal" group is poe.ninja's soul cores and idols.
pub fn try_group(group: &str) -> bool {
    !CATEGORIES.iter().any(|(k, _)| *k == group) && !matches!(group, "Vaal" | "Misc")
}

#[derive(Debug, Clone, PartialEq)]
pub struct NinjaItem {
    pub id: String,
    pub name: String,
    /// API type of its category ("Runes").
    pub category: String,
    pub details_id: String,
    pub image: Option<String>,
    /// Value in divine orbs.
    pub divine: f64,
    /// Traded volume, in divine orbs.
    pub volume: f64,
    /// Change over 7 days, in percent.
    pub change: Option<f64>,
    /// Daily change against 7 days ago, in percent.
    pub spark: Vec<f64>,
}

/// Exchange rates of the base currencies, per divine orb.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rates {
    pub exalted: f64,
    pub chaos: f64,
}

#[derive(Deserialize)]
struct RawOverview {
    core: RawCore,
    #[serde(default)]
    lines: Vec<RawLine>,
    #[serde(default)]
    items: Vec<RawItem>,
}

#[derive(Deserialize)]
struct RawCore {
    #[serde(default)]
    items: Vec<RawItem>,
    #[serde(default)]
    rates: std::collections::HashMap<String, f64>,
    #[serde(default)]
    primary: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawItem {
    id: String,
    name: String,
    #[serde(default)]
    image: Option<String>,
    #[serde(default)]
    details_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawLine {
    id: String,
    #[serde(default)]
    primary_value: f64,
    #[serde(default)]
    volume_primary_value: f64,
    #[serde(default)]
    sparkline: Option<RawSpark>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawSpark {
    #[serde(default)]
    total_change: Option<f64>,
    #[serde(default)]
    data: Vec<Option<f64>>,
}

pub struct Overview {
    pub items: Vec<NinjaItem>,
    pub rates: Option<Rates>,
}

/// Reads a price table. Its values are in the league's primary currency: divine orbs in a settled league, exalted
/// orbs at a league start (poe.ninja's `core.primary`, its `core.rates` the other currencies per one of it). They
/// are turned into divine orbs here.
pub fn parse_overview(text: &str, category: &str) -> Result<Overview, String> {
    let raw: RawOverview = serde_json::from_str(text).map_err(|e| format!("poe.ninja: {e}"))?;
    let primary = raw.core.primary.as_str();
    // Units of a currency for one of the primary.
    let per_primary = |id: &str| if id == primary { Some(1.0) } else { raw.core.rates.get(id).copied() };
    // Divine orbs for one of the primary: from the rates, else from the divine orb's own line.
    let divine_rate = if primary.is_empty() || primary == "divine" {
        1.0
    } else {
        per_primary("divine")
            .or_else(|| raw.lines.iter().find(|l| l.id == "divine").map(|l| 1.0 / l.primary_value))
            .filter(|r| r.is_finite() && *r > 0.0)
            .ok_or_else(|| format!("poe.ninja: prices in {primary}, without the divine orb's rate"))?
    };
    let rates = per_primary("exalted")
        .filter(|ex| *ex > 0.0)
        .map(|ex| Rates { exalted: ex / divine_rate, chaos: per_primary("chaos").map_or(0.0, |c| c / divine_rate) });
    let find = |id: &str| raw.items.iter().chain(&raw.core.items).find(|i| i.id == id);
    let mut items: Vec<NinjaItem> = raw
        .lines
        .iter()
        .filter_map(|l| {
            let meta = find(&l.id)?;
            let spark = l.sparkline.as_ref();
            Some(NinjaItem {
                id: l.id.clone(),
                name: meta.name.clone(),
                category: category.to_string(),
                details_id: meta.details_id.clone(),
                image: meta.image.clone(),
                divine: l.primary_value * divine_rate,
                volume: l.volume_primary_value * divine_rate,
                change: spark.and_then(|s| s.total_change),
                spark: spark.map(|s| s.data.iter().flatten().copied().collect()).unwrap_or_default(),
            })
        })
        .collect();
    // The primary currency has no line of its own.
    if category == "Currency"
        && !items.iter().any(|i| i.id == raw.core.primary)
        && let Some(meta) = find(&raw.core.primary)
    {
        items.push(NinjaItem {
            id: meta.id.clone(),
            name: meta.name.clone(),
            category: category.to_string(),
            details_id: meta.details_id.clone(),
            image: meta.image.clone(),
            divine: divine_rate,
            volume: 0.0,
            change: None,
            spark: Vec::new(),
        });
    }
    items.sort_by(|a, b| b.divine.total_cmp(&a.divine));
    Ok(Overview { items, rates })
}

/// poe.ninja's estimate for a tablet type at a rarity, whatever its modifiers (it has no prices by modifier).
#[derive(Debug, Clone, PartialEq)]
pub struct TabletPrice {
    /// "Abyss Tablet".
    pub base: String,
    /// "normal", "magic" or "rare".
    pub rarity: String,
    /// Value in divine orbs.
    pub divine: f64,
}

/// Fewer listings than this make no price (seven white Overseer tablets were "worth" a divine orb).
const MIN_TABLET_LISTINGS: u64 = 50;

#[derive(Deserialize)]
struct RawTablets {
    core: RawCore,
    #[serde(default)]
    lines: Vec<RawTablet>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawTablet {
    #[serde(default)]
    base_type: String,
    #[serde(default)]
    variant: Option<String>,
    #[serde(default)]
    primary_value: f64,
    #[serde(default)]
    listing_count: u64,
}

pub fn tablets_api(league: &str) -> String {
    format!("{SITE}/poe2/api/economy/stash/current/item/overview?league={}&type=PrecursorTablets", encode(league))
}

/// Reads the tablet prices and the rates they came with.
pub fn parse_tablets(text: &str) -> Result<(Vec<TabletPrice>, Option<Rates>), String> {
    let raw: RawTablets = serde_json::from_str(text).map_err(|e| format!("poe.ninja: {e}"))?;
    let core = &raw.core;
    let per_primary = |id: &str| if id == core.primary { Some(1.0) } else { core.rates.get(id).copied() };
    let divine_rate = if core.primary.is_empty() { Some(1.0) } else { per_primary("divine") }
        .filter(|r| r.is_finite() && *r > 0.0)
        .ok_or_else(|| format!("poe.ninja: prices in {}, without the divine orb's rate", core.primary))?;
    let rates = per_primary("exalted")
        .filter(|ex| *ex > 0.0)
        .map(|ex| Rates { exalted: ex / divine_rate, chaos: per_primary("chaos").map_or(0.0, |c| c / divine_rate) });
    let prices = raw
        .lines
        .into_iter()
        .filter(|l| l.listing_count >= MIN_TABLET_LISTINGS && l.primary_value > 0.0)
        .filter_map(|l| {
            Some(TabletPrice {
                base: l.base_type,
                rarity: l.variant?.to_lowercase(),
                divine: l.primary_value * divine_rate,
            })
        })
        .collect();
    Ok((prices, rates))
}

/// Daily rate of one item against another currency.
#[derive(Debug, Clone, PartialEq)]
pub struct History {
    /// What the rate is in ("divine", or "exalted" for the divine orb itself).
    pub against: String,
    /// (day "2026-12-04", rate), oldest first.
    pub points: Vec<(String, f64)>,
}

#[derive(Deserialize)]
struct RawDetails {
    #[serde(default)]
    pairs: Vec<RawPair>,
}

#[derive(Deserialize)]
struct RawPair {
    id: String,
    #[serde(default)]
    history: Vec<RawPoint>,
}

#[derive(Deserialize)]
struct RawPoint {
    timestamp: String,
    rate: f64,
}

/// The history against the divine orb (or the exalted orb for the divine orb itself).
pub fn parse_details(text: &str) -> Result<History, String> {
    let raw: RawDetails = serde_json::from_str(text).map_err(|e| format!("poe.ninja: {e}"))?;
    let pair = raw
        .pairs
        .iter()
        .find(|p| p.id == "divine")
        .or_else(|| raw.pairs.iter().find(|p| p.id == "exalted"))
        .or_else(|| raw.pairs.first())
        .ok_or(crate::tr!("poe.ninja has no history for this item"))?;
    let mut points: Vec<(String, f64)> =
        pair.history.iter().map(|p| (p.timestamp.chars().take(10).collect(), p.rate)).collect();
    points.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(History { against: pair.id.clone(), points })
}

/// A league poe.ninja knows: trade name and URL slug.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct NinjaLeague {
    pub name: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub indexed: bool,
    #[serde(default)]
    pub hardcore: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawIndex {
    #[serde(default)]
    economy_leagues: Vec<NinjaLeague>,
}

pub fn parse_leagues(text: &str) -> Result<Vec<NinjaLeague>, String> {
    let raw: RawIndex = serde_json::from_str(text).map_err(|e| format!("poe.ninja: {e}"))?;
    Ok(raw.economy_leagues)
}

pub fn leagues_api() -> String {
    format!("{SITE}/poe2/api/data/index-state")
}

pub fn overview_api(league: &str, category: &str) -> String {
    format!("{SITE}/poe2/api/economy/exchange/current/overview?league={}&type={category}", encode(league))
}

pub fn details_api(league: &str, category: &str, details_id: &str) -> String {
    format!(
        "{SITE}/poe2/api/economy/exchange/current/details?league={}&type={category}&id={}",
        encode(league),
        encode(details_id)
    )
}

/// The item's page on poe.ninja ("Lineage Gems" → "lineage-support-gems").
pub fn item_page(league_slug: &str, category: &str, details_id: &str) -> String {
    let mut slug = String::new();
    for (i, c) in category.chars().enumerate() {
        if c.is_uppercase() && i > 0 {
            slug.push('-');
        }
        slug.push(c.to_ascii_lowercase());
    }
    format!("{SITE}/poe2/economy/{league_slug}/{slug}/{details_id}")
}

/// Converts between two items through their divine values.
pub fn convert(amount: f64, from_divine: f64, to_divine: f64) -> Option<f64> {
    (from_divine > 0.0 && to_divine > 0.0).then(|| amount * from_divine / to_divine)
}

/// Value in the clearest unit: divine orbs from 1 up, exalted orbs below.
pub fn value_label(divine: f64, rates: Option<Rates>) -> String {
    let (amount, currency) = value_parts(divine, rates);
    format!("{amount} {}", crate::trade::currency_short(currency))
}

/// The amount of [`value_label`] and its currency's trade site id, to show with the currency's picture.
pub fn value_parts(divine: f64, rates: Option<Rates>) -> (String, &'static str) {
    use crate::trade::format_amount;
    match rates {
        Some(r) if divine < 1.0 && r.exalted > 0.0 => (format_amount(divine * r.exalted), "exalted"),
        _ => (format_amount(divine), "divine"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OVERVIEW: &str = r#"{"core":{"items":[{"id":"divine","name":"Divine Orb","image":"/d.png","category":"Currency","detailsId":"divine-orb"},
        {"id":"exalted","name":"Exalted Orb","category":"Currency","detailsId":"exalted-orb"}],
        "rates":{"exalted":538.3,"chaos":7.97},"primary":"divine","secondary":"chaos"},
        "lines":[{"id":"exalted","primaryValue":0.001858,"volumePrimaryValue":60.5,"sparkline":{"totalChange":-2.24,"data":[-1.09,null,3.79]}},
        {"id":"alch","primaryValue":0.00297,"volumePrimaryValue":1.0}],
        "items":[{"id":"alch","name":"Orb of Alchemy","category":"Currency","detailsId":"orb-of-alchemy"},
        {"id":"exalted","name":"Exalted Orb","category":"Currency","detailsId":"exalted-orb"}]}"#;

    #[test]
    fn overview_and_rates() {
        let o = parse_overview(OVERVIEW, "Currency").unwrap();
        assert_eq!(o.rates, Some(Rates { exalted: 538.3, chaos: 7.97 }));
        let ids: Vec<&str> = o.items.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, vec!["divine", "alch", "exalted"]);
        let ex = &o.items[2];
        assert_eq!((ex.change, ex.spark.len(), ex.details_id.as_str()), (Some(-2.24), 2, "exalted-orb"));
        assert_eq!(value_label(0.001858, o.rates), "1 ex");
        assert_eq!(value_label(2.5, o.rates), "2.5 div");
        assert_eq!(convert(10.0, 1.0, 0.001858).map(|v| v.round()), Some(5382.0));
    }

    #[test]
    fn tablet_prices() {
        let text = r#"{"core":{"items":[],"rates":{"exalted":349.7,"chaos":21.6},"primary":"divine"},"lines":[
            {"baseType":"Overseer Tablet","variant":"Normal","primaryValue":1.0,"listingCount":7},
            {"baseType":"Abyss Tablet","variant":"Rare","primaryValue":0.5555,"listingCount":10000}]}"#;
        let (prices, rates) = parse_tablets(text).unwrap();
        // Too few listings for the white Overseer.
        let abyss = TabletPrice { base: "Abyss Tablet".into(), rarity: "rare".into(), divine: 0.5555 };
        assert_eq!(prices, [abyss]);
        assert_eq!(rates.map(|r| r.exalted), Some(349.7));
        let ex = text
            .replace(r#""exalted":349.7,"chaos":21.6"#, r#""divine":0.02"#)
            .replace(r#":"divine"}"#, r#":"exalted"}"#);
        let (prices, rates) = parse_tablets(&ex).unwrap();
        assert!((prices[0].divine - 0.01111).abs() < 1e-9);
        assert_eq!(rates.map(|r| r.exalted.round()), Some(50.0));
        assert!(tablets_api("A B").ends_with("league=A%20B&type=PrecursorTablets"));
    }

    /// At a league start poe.ninja prices in exalted orbs (1.0's first day: 1 divine = 54 exalted).
    #[test]
    fn prices_in_exalted_orbs_at_a_league_start() {
        let text = r#"{"core":{"items":[{"id":"exalted","name":"Exalted Orb","detailsId":"exalted-orb"},
            {"id":"divine","name":"Divine Orb","detailsId":"divine-orb"},{"id":"chaos","name":"Chaos Orb","detailsId":"chaos-orb"}],
            "rates":{"divine":0.01848,"chaos":0.3792},"primary":"exalted","secondary":"divine"},
            "lines":[{"id":"hinekoras-lock","primaryValue":2003,"volumePrimaryValue":1335},
            {"id":"divine","primaryValue":54.13,"volumePrimaryValue":227517},{"id":"chaos","primaryValue":2.64}],
            "items":[{"id":"hinekoras-lock","name":"Hinekora's Lock","detailsId":"hinekoras-lock"}]}"#;
        let o = parse_overview(text, "Currency").unwrap();
        let get = |id: &str| o.items.iter().find(|i| i.id == id).map(|i| i.divine).unwrap();
        let r = o.rates.unwrap();
        assert_eq!((r.exalted.round(), r.chaos.round()), (54.0, 21.0));
        // Each value is turned into divine orbs; the exalted orb, the primary, gets its own entry.
        assert!((get("hinekoras-lock") - 37.0).abs() < 0.1, "{}", get("hinekoras-lock"));
        assert!((get("divine") - 1.0).abs() < 0.01 && (get("exalted") - 0.01848).abs() < 1e-9);
        assert_eq!(value_label(get("hinekoras-lock"), o.rates), "37 div");
        assert_eq!(value_label(get("chaos"), o.rates), "2.64 ex");
        // Without the divine orb's rate the values can't be read.
        let none = text
            .replace(r#""divine":0.01848,"#, "")
            .replace(r#"{"id":"divine","primaryValue":54.13,"volumePrimaryValue":227517},"#, "");
        assert!(parse_overview(&none, "Currency").is_err());
    }

    #[test]
    fn details_and_urls() {
        let h = parse_details(
            r#"{"item":{"id":"exalted"},"pairs":[{"id":"divine","rate":0.0018,"history":[
            {"timestamp":"2026-12-04T00:00:00Z","rate":0.0018},{"timestamp":"2026-12-03T00:00:00Z","rate":0.002}]}]}"#,
        )
        .unwrap();
        assert_eq!(h.against, "divine");
        assert_eq!(h.points, vec![("2026-12-03".to_string(), 0.002), ("2026-12-04".to_string(), 0.0018)]);
        assert!(parse_details(r#"{"pairs":[]}"#).is_err());
        let leagues = parse_leagues(
            r#"{"economyLeagues":[{"name":"Runes of Aldur","url":"runesofaldur","indexed":true,"hardcore":false}]}"#,
        )
        .unwrap();
        assert_eq!(leagues[0].url, "runesofaldur");
        assert_eq!(
            overview_api("Runes of Aldur", "Runes"),
            "https://poe.ninja/poe2/api/economy/exchange/current/overview?league=Runes%20of%20Aldur&type=Runes"
        );
        assert_eq!(
            item_page("runesofaldur", "LineageSupportGems", "x"),
            "https://poe.ninja/poe2/economy/runesofaldur/lineage-support-gems/x"
        );
        assert_eq!(category_label("Ritual"), "Omens");
    }
}
