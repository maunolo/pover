//! Waystone search for the stash and vendor search box, built from the risk and farm profiles
//! (idea from poe2.re; port of Guia do Exilado's builder).
//!
//! Game search syntax: quoted terms separated by a space must all match; "a|b" is either; "!a|b" is neither.
//! At most 250 characters. Each modifier gets the shortest piece of its English text that appears in no other
//! modifier and in none of the lines every waystone has.

use std::collections::HashMap;

use crate::config::MapInfoConfig;
use crate::data::MapModDef;
use crate::map::{MAP_PROPS, UNKNOWN_MOD, interest, is_current_mod, rank};
use crate::map_profiles::rank_of_skulls;

pub const SEARCH_LIMIT: usize = 250;

/// Text on (almost) every waystone, which a token must not hit by mistake.
const COMMON: [&str; 22] = [
    "waystone tier",
    "waystone drop chance",
    "item quantity",
    "item rarity",
    "monster pack size",
    "monster rarity",
    "monster effectiveness",
    "revives available",
    "item level",
    "corrupted",
    "unidentified",
    "waystone",
    "can be used in a map device",
    "allowing you to enter a map",
    // Extra lines of the current modifiers.
    "# more waystones found in area",
    "# more rarity of items found in this area",
    "# more pack size",
    "# more magic and rare monsters",
    "rare monsters have # more chance of monster modifiers",
    "monsters have # more effectiveness",
    "# increased rare monsters",
    "# increased waystones found in area",
];

/// Start of the search for each property, before the number.
const PROP_PREFIX: [(&str, &str); 6] = [
    ("p-rarity", r"em rarity: \+?"),
    ("p-quantity", r"tity: \+?"),
    ("p-pack", r"ck size: \+?"),
    ("p-monsterRarity", r"er rarity: \+?"),
    ("p-waystones", r"op chance: \+?"),
    ("p-effectiveness", r"ness: \+?"),
];

fn plain(pattern: &str) -> String {
    pattern.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Pieces of a line between numbers: a token never crosses a "#".
fn segments(line: &str) -> Vec<&str> {
    line.split('#').map(str::trim).filter(|s| !s.is_empty()).collect()
}

fn token_shape_ok(tok: &str) -> bool {
    let b = tok.as_bytes();
    b.len() >= 2
        && b[0].is_ascii_lowercase()
        && b[b.len() - 1].is_ascii_lowercase()
        && b.iter().all(|c| c.is_ascii_lowercase() || *c == b'\'' || *c == b' ')
}

/// Search snippet of each modifier (id → text). Modifiers with no unique snippet are left out.
pub fn mod_tokens(defs: &[MapModDef]) -> HashMap<String, String> {
    let texts: Vec<(&str, Vec<String>)> =
        defs.iter().map(|d| (d.id.as_str(), d.patterns.iter().flatten().map(|l| plain(l)).collect())).collect();
    let mut out = HashMap::new();
    for (id, lines) in &texts {
        let Some(first) = lines.first() else { continue };
        let banned: Vec<String> = texts
            .iter()
            .filter(|(other, _)| other != id)
            .flat_map(|(_, l)| l.iter().cloned())
            .chain(COMMON.iter().map(|c| c.to_string()))
            .map(|b| b.replace('#', " "))
            .collect();
        let ok = |tok: &str| {
            token_shape_ok(tok)
                // In every wording of the modifier ("increased" and "additional" variants).
                && lines.iter().all(|l| segments(l).iter().any(|s| s.contains(tok)))
                && !banned.iter().any(|b| b.contains(tok))
        };
        let segs: Vec<Vec<char>> = segments(first).iter().map(|s| s.chars().collect()).collect();
        // A piece of a word ("enf") first; crossing a space ("re ch") only when nothing else works.
        let pick = |allow_space: bool| -> Option<String> {
            for len in 3..=24 {
                for seg in &segs {
                    for i in 0..seg.len().saturating_sub(len - 1) {
                        let tok: String = seg[i..i + len].iter().collect();
                        if !allow_space && tok.contains(' ') {
                            continue;
                        }
                        if ok(&tok) {
                            return Some(tok);
                        }
                    }
                }
            }
            None
        };
        if let Some(tok) = pick(false).or_else(|| pick(true)) {
            out.insert(id.to_string(), tok);
        }
    }
    out
}

/// Regex for "a number ≥ n" (1–999): `45` → `(4[5-9]|[5-9]\d|\d{3})`. As short as it can be: every character
/// counts against the game's 250 (`80` → `([89]\d|\d{3})`, `100` → `[1-9]\d\d`).
pub fn at_least_num(n: u32) -> String {
    // A digit from `a` to 9: "9", "[89]", "[5-9]".
    let from = |a: u32| match a {
        9 => "9".to_string(),
        8 => "[89]".to_string(),
        _ => format!("[{a}-9]"),
    };
    let n = n.clamp(1, 999);
    let mut parts: Vec<String> = Vec::new();
    if n < 100 {
        let (t, u) = (n / 10, n % 10);
        if t == 0 {
            parts.push(from(u));
            parts.push(r"[1-9]\d".into());
        } else if u == 0 {
            parts.push(format!(r"{}\d", from(t)));
        } else {
            parts.push(format!("{t}{}", from(u)));
            if t < 9 {
                parts.push(format!(r"{}\d", from(t + 1)));
            }
        }
        parts.push(r"\d{3}".into());
    } else if n < 200 {
        let r = n - 100;
        let (t, u) = (r / 10, r % 10);
        if r == 0 {
            parts.push(r"[1-9]\d\d".into());
        } else {
            if u == 0 {
                parts.push(format!(r"1{}\d", from(t)));
            } else {
                parts.push(format!("1{t}{}", from(u)));
                if t < 9 {
                    parts.push(format!(r"1{}\d", from(t + 1)));
                }
            }
            parts.push(r"[2-9]\d\d".into());
        }
    } else {
        let (h, t, u) = (n / 100, n / 10 % 10, n % 10);
        if t == 0 && u == 0 {
            parts.push(format!(r"{}\d\d", from(h)));
        } else {
            if u == 0 {
                parts.push(format!(r"{h}{}\d", from(t)));
            } else {
                parts.push(format!("{h}{t}{}", from(u)));
                if t < 9 {
                    parts.push(format!(r"{h}{}\d", from(t + 1)));
                }
            }
            if h < 9 {
                parts.push(format!(r"{}\d\d", from(h + 1)));
            }
        }
        parts.push(r"\d{4}".into());
    }
    if parts.len() == 1 { parts.remove(0) } else { format!("({})", parts.join("|")) }
}

/// Search snippet of a property with its minimum. Without one, any value above zero: its first digit isn't 0,
/// which is all a search needs (and far shorter than a number pattern).
pub fn prop_token(cfg: &MapInfoConfig, id: &str) -> Option<String> {
    let (_, prefix) = PROP_PREFIX.iter().find(|(p, _)| *p == id)?;
    let min = cfg.mins.get(id.trim_start_matches("p-")).copied().unwrap_or(0);
    if min <= 1 {
        return Some(format!("{prefix}[1-9]"));
    }
    Some(format!("{prefix}{}%", at_least_num(min)))
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct MapSearch {
    /// Ready to paste in game.
    pub text: String,
    pub avoid_used: Vec<String>,
    pub want_used: Vec<String>,
    /// Each piece of the search and the modifier (or property) it stands for, in the search's order.
    pub pieces: Vec<(String, String)>,
    /// Modifiers with no unique snippet (cannot be searched).
    pub no_token: Vec<String>,
    /// Modifiers that did not fit in the 250 characters.
    pub cut: Vec<String>,
}

/// Modifiers the search avoids: current ones with enough skulls, worst first.
pub fn avoid_ids(cfg: &MapInfoConfig, defs: &[MapModDef]) -> Vec<String> {
    let min = rank_of_skulls(cfg.search.avoid_skulls.max(1));
    let mut ids: Vec<&MapModDef> =
        defs.iter().filter(|d| d.id != UNKNOWN_MOD && is_current_mod(&d.id) && rank(cfg, &d.id) >= min).collect();
    ids.sort_by_key(|d| std::cmp::Reverse(rank(cfg, &d.id)));
    ids.into_iter().map(|d| d.id.clone()).collect()
}

/// Modifiers and properties the search looks for, most stars first (properties first on a tie).
pub fn want_ids(cfg: &MapInfoConfig, defs: &[MapModDef]) -> Vec<String> {
    let min = cfg.search.min_stars.max(1);
    let mut ids: Vec<String> = MAP_PROPS
        .iter()
        .map(|(id, _)| id.to_string())
        .chain(defs.iter().filter(|d| d.id != UNKNOWN_MOD && is_current_mod(&d.id)).map(|d| d.id.clone()))
        .filter(|id| interest(cfg, id) >= min)
        .collect();
    ids.sort_by_key(|id| std::cmp::Reverse(interest(cfg, id)));
    ids
}

/// The search for the active profiles and the search options.
pub fn build(cfg: &MapInfoConfig, defs: &[MapModDef], tokens: &HashMap<String, String>) -> MapSearch {
    let o = &cfg.search;
    let token = |id: &str| if id.starts_with("p-") { prop_token(cfg, id) } else { tokens.get(id).cloned() };
    let mut res = MapSearch::default();
    let mut terms: Vec<String> = Vec::new();
    let total = |terms: &[String], extra: &[String]| {
        terms.iter().chain(extra).filter(|t| !t.is_empty()).map(String::as_str).collect::<Vec<_>>().join(" ").len()
    };

    // Avoid: one term, "!a|b|c".
    if o.avoid {
        let mut parts: Vec<String> = Vec::new();
        for id in avoid_ids(cfg, defs) {
            let Some(tok) = token(&id) else {
                res.no_token.push(id);
                continue;
            };
            let mut cand = parts.clone();
            cand.push(tok.clone());
            if total(&terms, &[format!("\"!{}\"", cand.join("|"))]) > SEARCH_LIMIT {
                res.cut.push(id);
                continue;
            }
            parts.push(tok.clone());
            res.pieces.push((id.clone(), tok));
            res.avoid_used.push(id);
        }
        if !parts.is_empty() {
            terms.push(format!("\"!{}\"", parts.join("|")));
        }
    }

    // Find: "a|b" (at least one) or "a" "b" (all).
    if o.find {
        let shape = |parts: &[String]| -> Vec<String> {
            if o.all {
                parts.iter().map(|p| format!("\"{p}\"")).collect()
            } else if parts.is_empty() {
                Vec::new()
            } else {
                vec![format!("\"{}\"", parts.join("|"))]
            }
        };
        let mut parts: Vec<String> = Vec::new();
        for id in want_ids(cfg, defs) {
            let Some(tok) = token(&id) else {
                res.no_token.push(id);
                continue;
            };
            let mut cand = parts.clone();
            cand.push(tok.clone());
            if total(&terms, &shape(&cand)) > SEARCH_LIMIT {
                res.cut.push(id);
                continue;
            }
            parts.push(tok.clone());
            res.pieces.push((id.clone(), tok));
            res.want_used.push(id);
        }
        terms.extend(shape(&parts));
    }

    res.text = terms.join(" ");
    res
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::GameData;
    use crate::map_profiles::{set_skulls, set_stars};

    #[test]
    fn numbers_at_least() {
        let cases = [
            (1, r"([1-9]|[1-9]\d|\d{3})"),
            (9, r"(9|[1-9]\d|\d{3})"),
            (45, r"(4[5-9]|[5-9]\d|\d{3})"),
            (50, r"([5-9]\d|\d{3})"),
            (80, r"([89]\d|\d{3})"),
            (82, r"(8[2-9]|9\d|\d{3})"),
            (90, r"(9\d|\d{3})"),
            (99, r"(99|\d{3})"),
            (100, r"[1-9]\d\d"),
            (120, r"(1[2-9]\d|[2-9]\d\d)"),
            (199, r"(199|[2-9]\d\d)"),
            (200, r"([2-9]\d\d|\d{4})"),
            (380, r"(3[89]\d|[4-9]\d\d|\d{4})"),
            (385, r"(38[5-9]|39\d|[4-9]\d\d|\d{4})"),
            (999, r"(999|\d{4})"),
        ];
        for (n, want) in cases {
            assert_eq!(at_least_num(n), want, "n = {n}");
            let re = regex::Regex::new(&format!("^{}$", at_least_num(n))).unwrap();
            // Below 200 the regex stops at three digits.
            for v in 1..if n < 200 { 1000 } else { 1200u32 } {
                assert_eq!(re.is_match(&v.to_string()), v >= n, "{v} vs {n}");
            }
        }
    }

    #[test]
    fn tokens_match_the_reference() {
        let d = GameData::load();
        let t = d.map_tokens();
        // Every snippet Guia do Exilado computes for the same data ("" = none).
        let reference: [(&str, &str); 66] = [
            ("000", ""),
            ("001", "d q"),
            ("002", "d rari"),
            ("003", "gol"),
            ("004", "exp"),
            ("005", "d pa"),
            ("006", "num"),
            ("007", "f che"),
            ("008", "c m"),
            ("010", "c c"),
            ("011", "are c"),
            ("012", "c p"),
            ("013", ""),
            ("014", "shr"),
            ("015", "str"),
            ("016", "sse"),
            ("017", "ead"),
            ("018", "bea"),
            ("019", "ezo"),
            ("020", "far"),
            ("021", "vaa"),
            ("022", "iro"),
            ("023", "lag"),
            ("024", "ans"),
            ("025", "bra"),
            ("026", "a f"),
            ("027", "col"),
            ("028", "lig"),
            ("029", "sed mo"),
            ("030", "att"),
            ("031", ""),
            ("032", "r l"),
            ("033", "r el"),
            ("034", "ure"),
            ("035", "eva"),
            ("036", "m e"),
            ("037", "poi"),
            ("038", "inf"),
            ("039", "thr"),
            ("040", "bre"),
            ("041", "acc"),
            ("042", "hao"),
            ("043", "bui"),
            ("044", "app"),
            ("045", "pro"),
            ("046", "a o"),
            ("047", "enf"),
            ("048", "emp"),
            ("049", "wea"),
            ("050", "ign"),
            ("051", "chi"),
            ("052", "hoc"),
            ("053", "pen"),
            ("054", "m p"),
            ("055", "fla"),
            ("056", "s r"),
            ("057", "coo"),
            ("058", "tak"),
            ("059", "ses"),
            ("060", "tea"),
            ("201", "del"),
            ("202", ""),
            ("203", "pre"),
            ("204", "sim"),
            ("205", "o h"),
            ("206", "niq"),
        ];
        for (id, tok) in reference {
            assert_eq!(t.get(id).map(String::as_str).unwrap_or(""), tok, "{id}");
        }
    }

    #[test]
    fn default_search() {
        let d = GameData::load();
        let cfg = MapInfoConfig::default();
        let s = build(&cfg, &d.map_mods, d.map_tokens());
        assert_eq!(s.text, r#""!emp" "tity: \+?[1-9]|em rarity: \+?[1-9]|er rarity: \+?[1-9]""#);
        assert_eq!(s.text.len(), 63);
    }

    #[test]
    fn long_searches_are_cut_and_all_mode_quotes_each() {
        let d = GameData::load();
        let mut cfg = MapInfoConfig::default();
        cfg.search.avoid_skulls = 1;
        for def in d.map_mods.iter().filter(|m| is_current_mod(&m.id)) {
            set_skulls(&mut cfg, &def.id, 1);
        }
        let s = build(&cfg, &d.map_mods, d.map_tokens());
        assert!(s.text.len() <= SEARCH_LIMIT);
        assert!(s.no_token.contains(&"031".to_string()));
        cfg.ranks.clear();
        cfg.interest.clear();
        set_stars(&mut cfg, "026", 2);
        set_stars(&mut cfg, "027", 1);
        cfg.search.all = true;
        cfg.search.avoid = false;
        let s = build(&cfg, &d.map_mods, d.map_tokens());
        assert_eq!(s.text, r#""a f" "col""#);
        cfg.search.min_stars = 2;
        assert_eq!(build(&cfg, &d.map_mods, d.map_tokens()).text, r#""a f""#);
    }
}
