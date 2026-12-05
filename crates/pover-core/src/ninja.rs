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

pub fn parse_overview(text: &str, category: &str) -> Result<Overview, String> {
    let raw: RawOverview = serde_json::from_str(text).map_err(|e| format!("poe.ninja: {e}"))?;
    let rates = match (raw.core.rates.get("exalted"), raw.core.rates.get("chaos")) {
        (Some(ex), chaos) if raw.core.primary == "divine" => {
            Some(Rates { exalted: *ex, chaos: chaos.copied().unwrap_or(0.0) })
        }
        _ => None,
    };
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
                divine: l.primary_value,
                volume: l.volume_primary_value,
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
            divine: 1.0,
            volume: 0.0,
            change: None,
            spark: Vec::new(),
        });
    }
    items.sort_by(|a, b| b.divine.total_cmp(&a.divine));
    Ok(Overview { items, rates })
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
    use crate::trade::format_number;
    match rates {
        Some(r) if divine < 1.0 && r.exalted > 0.0 => format!("{} ex", format_number(divine * r.exalted)),
        _ => format!("{} div", format_number(divine)),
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
