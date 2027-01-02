//! Price checks done, for the History page: what was priced, what it was worth then, and the search to open
//! again on the trade site. Kept in `pover.db` (see [`crate::db`]).

use crate::trade::{Confidence, format_number};

/// Checks kept; older ones go first.
pub const KEEP: usize = 1000;

/// An amount of exalted orbs as it is shown: in divine orbs from one up (`div_rate`: exalted orbs per divine orb),
/// else in exalted, with the currency's trade site id.
pub fn money_parts(ex: f64, div_rate: Option<f64>) -> (String, &'static str) {
    match div_rate {
        Some(rate) if rate > 0.0 && ex >= rate => (format_number(ex / rate), "divine"),
        _ => (format_number(ex), "exalted"),
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct PriceRecord {
    /// Row id, 0 until saved.
    pub id: i64,
    /// When it was checked (ms since the Unix epoch).
    pub at: u64,
    /// Unique or rare name, or the base of a magic or normal item.
    pub name: String,
    pub base: String,
    pub rarity: String,
    pub item_class: String,
    pub item_level: Option<u32>,
    pub league: String,
    /// Estimate and its range, in exalted orbs.
    pub value: Option<f64>,
    pub low: Option<f64>,
    pub high: Option<f64>,
    /// Exalted orbs per divine orb at the time.
    pub div_rate: Option<f64>,
    /// Listings the search found.
    pub listed: u32,
    pub confidence: Option<Confidence>,
    /// Priced on the currency exchange.
    pub bulk: bool,
    /// Private league: no estimate, only the search on the site.
    pub private: bool,
    /// The search on the trade site.
    pub url: String,
    /// Lines searched ("+45 to maximum Life", "Item Level: 81"...).
    pub lines: Vec<String>,
    /// The search's settings, in words, as they were for this check ("Any base of Bows", "Instant buyout",
    /// "Listed: last 3 days"...). Empty for checks saved before 0.7.1.
    pub searched: Vec<String>,
    /// How many the copied stack held (a bulk check prices one), when more than one.
    pub stack: Option<u32>,
}

impl PriceRecord {
    /// An amount of exalted orbs in divine orbs when it is worth one or more ("3.2 div"), else in exalted.
    pub fn money(&self, ex: f64) -> String {
        let (amount, currency) = money_parts(ex, self.div_rate);
        format!("{amount} {}", crate::trade::currency_short(currency))
    }

    /// Whether the record is of the same item: its value then is worth showing while it is priced again.
    pub fn same_item(&self, other: &PriceRecord) -> bool {
        let key = |r: &PriceRecord| (r.name.clone(), r.base.clone(), r.rarity.clone(), r.league.clone());
        // A rare is the one item of its name and level; magic and normal items share theirs with many.
        let named = matches!(self.rarity.as_str(), "Unique") || self.item_level == other.item_level;
        matches!(self.rarity.as_str(), "Rare" | "Unique") && key(self) == key(other) && named
    }

    /// "≈ 3.2 div", or what stood in for a price.
    pub fn value_label(&self) -> String {
        match self.value {
            Some(v) => format!("≈ {}", self.money(v)),
            None if self.private => crate::tr!("private league").into(),
            None if self.listed == 0 => crate::tr!("nothing listed").into(),
            None => crate::tr!("no price").into(),
        }
    }

    /// "2.5–4 div", when the listings differ; the unit once when both ends share it, each end with its own when
    /// they don't ("120 ex – 1.5 div").
    pub fn range_label(&self) -> Option<String> {
        match (self.low, self.high) {
            (Some(lo), Some(hi)) if hi > lo => {
                let (lo, hi) = (self.money(lo), self.money(hi));
                Some(match (lo.split_once(' '), hi.split_once(' ')) {
                    (Some((a, u1)), Some((b, u2))) if u1 == u2 => format!("{a}–{b} {u1}"),
                    _ => format!("{lo} – {hi}"),
                })
            }
            _ => None,
        }
    }

    /// What the whole stack was worth, when a bulk check's stack held more than one.
    pub fn stack_total(&self) -> Option<String> {
        let (n, v) = (self.stack.filter(|n| *n > 1)?, self.value?);
        Some(self.money(v * n as f64))
    }

    /// The name, with the base after a rare or unique one.
    pub fn title(&self) -> String {
        if self.base.is_empty() || self.base == self.name {
            self.name.clone()
        } else {
            format!("{}, {}", self.name, self.base)
        }
    }

    /// Words a filter looks for: name, base, class, rarity, league and lines.
    pub fn matches(&self, query: &str) -> bool {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return true;
        }
        let fields = [&self.name, &self.base, &self.item_class, &self.rarity, &self.league];
        q.split_whitespace().all(|word| {
            fields.iter().any(|f| f.to_lowercase().contains(word))
                || self.lines.iter().any(|l| l.to_lowercase().contains(word))
        })
    }
}

/// Stored name of a confidence.
pub fn confidence_key(c: Confidence) -> &'static str {
    match c {
        Confidence::Low => "low",
        Confidence::Medium => "medium",
        Confidence::High => "high",
    }
}

pub fn confidence_of(key: &str) -> Option<Confidence> {
    match key {
        "low" => Some(Confidence::Low),
        "medium" => Some(Confidence::Medium),
        "high" => Some(Confidence::High),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels() {
        let mut r = PriceRecord {
            name: "Doom Loop".into(),
            base: "Gold Ring".into(),
            value: Some(780.0),
            low: Some(520.0),
            high: Some(1300.0),
            div_rate: Some(260.0),
            listed: 12,
            ..Default::default()
        };
        assert_eq!(r.value_label(), "≈ 3 div");
        assert_eq!(r.range_label().as_deref(), Some("2–5 div"));
        assert_eq!(r.title(), "Doom Loop, Gold Ring");
        r.value = Some(45.0);
        assert_eq!(r.value_label(), "≈ 45 ex");
        r.value = None;
        assert_eq!(r.value_label(), "no price");
        r.listed = 0;
        assert_eq!(r.value_label(), "nothing listed");
        r.private = true;
        assert_eq!(r.value_label(), "private league");
    }

    #[test]
    fn filter_words() {
        let r = PriceRecord {
            name: "Grim Bane".into(),
            base: "Expert Shortbow".into(),
            item_class: "Bows".into(),
            lines: vec!["+3 to Level of all Projectile Skills".into()],
            ..Default::default()
        };
        assert!(r.matches(""));
        assert!(r.matches("grim bows"));
        assert!(r.matches("projectile"));
        assert!(!r.matches("grim ring"));
    }
}
