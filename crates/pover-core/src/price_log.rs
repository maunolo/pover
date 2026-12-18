//! Price checks done, for the History page: what was priced, what it was worth then, and the search to open
//! again on the trade site. Kept in `pover.db` (see [`crate::db`]).

use crate::trade::{Confidence, format_number};

/// Checks kept; older ones go first.
pub const KEEP: usize = 1000;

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
        match self.div_rate {
            Some(rate) if rate > 0.0 && ex >= rate => format!("{} div", format_number(ex / rate)),
            _ => format!("{} ex", format_number(ex)),
        }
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

    /// "2.5 div – 4 div", when the listings differ.
    pub fn range_label(&self) -> Option<String> {
        match (self.low, self.high) {
            (Some(lo), Some(hi)) if hi > lo => {
                // Every range the same way: at most one decimal, the unit once ("3.5 – 6 div", "2 – 4 ex").
                if let Some(rate) = self.div_rate.filter(|r| *r > 0.0 && lo >= *r) {
                    let short = |v: f64| {
                        let t = format!("{:.1}", v);
                        t.trim_end_matches('0').trim_end_matches('.').to_string()
                    };
                    return Some(format!("{} – {} div", short(lo / rate), short(hi / rate)));
                }
                let (a, b) = (self.money(lo), self.money(hi));
                match (a.rsplit_once(' '), b.rsplit_once(' ')) {
                    (Some((na, ua)), Some((_, ub))) if ua == ub => Some(format!("{na} – {b}")),
                    _ => Some(format!("{a} – {b}")),
                }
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
        assert_eq!(r.range_label().as_deref(), Some("2 – 5 div"));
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
