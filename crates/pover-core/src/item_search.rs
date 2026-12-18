//! Custom stash and vendor searches (Regex → Builder): the player picks item types and, for each, the modifiers to
//! look for. Each type gets its own search, `"s: boo" "ment s|um li"` (boots with movement speed or life), or one
//! search takes them all ([`joined_search`]).
//!
//! The modifier lists come from `data/item-mods.json`. Every modifier gets the shortest piece of its text that no
//! other line of that item type has (other modifiers, implicits, runes, properties, base names), so the search finds
//! nothing else. When no plain piece is unique, the piece is tied to the end (`armour$`) or the start of the line.
//! Search syntax and limits as in [`crate::map_search`].

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};

use serde::Deserialize;

use crate::config::SavedSearch;
use crate::map_search::{SEARCH_LIMIT, at_least_num};

const ITEM_MODS_JSON: &str = include_str!("../../../data/item-mods.json");

/// Shortest plain snippet: fewer letters hit too many words, rare item names among them ("n p", "Dragon Pace").
const MIN_TOKEN: usize = 4;
/// Longest snippet without `^` or `$` taken over one with them.
const MAX_FREE: usize = 30;
const MAX_TOKEN: usize = 28;

/// Modifiers people look for most, in the order they are listed (the rest follow alphabetically).
const TOP: [&str; 40] = [
    "+# to maximum Life",
    "#% increased maximum Life",
    "+# to maximum Mana",
    "#% increased maximum Mana",
    "+# to Spirit",
    "#% increased Spirit",
    "+#% to Fire Resistance",
    "+#% to Cold Resistance",
    "+#% to Lightning Resistance",
    "+#% to all Elemental Resistances",
    "+#% to Chaos Resistance",
    "+# to Strength",
    "+# to Dexterity",
    "+# to Intelligence",
    "+# to all Attributes",
    "#% increased Movement Speed",
    "#% increased Attack Speed",
    "#% increased Cast Speed",
    "#% increased Skill Speed",
    "#% increased Physical Damage",
    "Adds # to # Physical Damage",
    "Adds # to # Fire Damage",
    "Adds # to # Cold Damage",
    "Adds # to # Lightning Damage",
    "#% increased Spell Damage",
    "#% increased Elemental Damage with Attacks",
    "+#% to Critical Hit Chance",
    "#% increased Critical Hit Chance",
    "+#% to Critical Damage Bonus",
    "#% increased Critical Damage Bonus",
    "#% increased Critical Hit Chance for Spells",
    "#% increased Critical Spell Damage Bonus",
    "+# to maximum Energy Shield",
    "#% increased Energy Shield",
    "+# to Armour",
    "#% increased Armour",
    "+# to Evasion Rating",
    "#% increased Evasion Rating",
    "#% increased Rarity of Items found",
    "+# to Level of all Spell Skills",
];

#[derive(Deserialize)]
struct ItemModsFile {
    classes: Vec<String>,
    common: Vec<String>,
    decimals: Vec<String>,
    types: Vec<TypeRaw>,
}

#[derive(Deserialize)]
struct TypeRaw {
    id: String,
    name: String,
    group: String,
    class: String,
    /// Base type text that picks the type instead of the item class ("time-lost").
    base: Option<String>,
    /// Text the type's items must not have (jewels: not the Time-Lost ones).
    not: Option<String>,
    mods: Vec<String>,
    #[serde(default)]
    desecrated: Vec<String>,
    #[serde(default)]
    essence: Vec<String>,
    #[serde(default)]
    other: Vec<String>,
    #[serde(default)]
    upcoming: bool,
}

/// Where a modifier comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ModSource {
    /// Rolls as a prefix or suffix.
    Normal,
    /// Revealed desecrated modifier.
    Desecrated,
    /// Only from an essence.
    Essence,
}

/// Section of the modifier list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ModGroup {
    Life,
    Resistances,
    Attributes,
    Speed,
    Skills,
    Damage,
    Critical,
    Defences,
    Ailments,
    Minions,
    Flasks,
    Other,
}

impl ModGroup {
    /// Title of the section, in Pover's language.
    pub fn label(self) -> &'static str {
        use crate::tr;
        match self {
            Self::Life => tr!("Life, mana and spirit"),
            Self::Resistances => tr!("Resistances"),
            Self::Attributes => tr!("Attributes"),
            Self::Speed => tr!("Speed"),
            Self::Skills => tr!("Skill levels"),
            Self::Damage => tr!("Damage"),
            Self::Critical => tr!("Critical hits"),
            Self::Defences => tr!("Defences"),
            Self::Ailments => tr!("Ailments and stun"),
            Self::Minions => tr!("Minions and allies"),
            Self::Flasks => tr!("Flasks and charms"),
            Self::Other => tr!("Other"),
        }
    }

    /// Section of a modifier, from its words.
    pub fn of(text: &str) -> Self {
        let t = text.to_lowercase();
        let has = |words: &[&str]| words.iter().any(|w| t.contains(w));
        if has(&["to level of"]) {
            Self::Skills
        } else if has(&["minion", "allies", "companion", "totem"]) {
            Self::Minions
        } else if has(&["flask", "charm"]) {
            Self::Flasks
        } else if has(&["penetrat", "break"]) {
            Self::Damage
        } else if has(&["resistance"]) {
            Self::Resistances
        } else if has(&["critical"]) {
            Self::Critical
        } else if has(&["requirement", "rarity"]) {
            Self::Other
        } else if has(&["movement speed", "attack speed", "cast speed", "skill speed", "reload speed", "warcry speed"])
        {
            Self::Speed
        } else if has(&["strength", "dexterity", "intelligence", "attributes"]) {
            Self::Attributes
        } else if has(&["life", "mana", "spirit"]) {
            Self::Life
        } else if has(&["armour", "evasion", "energy shield", "block", "deflection", "runic ward", "threshold"]) {
            Self::Defences
        } else if has(&[
            "bleed",
            "poison",
            "ignite",
            "chill",
            "freeze",
            "shock",
            "ailment",
            "stun",
            "daze",
            "blind",
            "maim",
            "incision",
            "electrocut",
            "pin ",
            "flammab",
            "hinder",
            "wither",
            "exposure",
            "curse",
        ]) {
            Self::Ailments
        } else if has(&["damage", "adds ", "accuracy", "projectile", "arrow", "area of effect"]) {
            Self::Damage
        } else {
            Self::Other
        }
    }
}

#[derive(Debug, Clone)]
pub struct ItemMod {
    /// As in game, numbers as "#": "+# to maximum Life".
    pub text: String,
    pub source: ModSource,
    pub group: ModGroup,
    /// Its numbers can have decimals ("Leech 7.5% ...").
    pub decimal: bool,
}

impl ItemMod {
    /// One whole number (and no fixed one, as in "within 2m"): a minimum value can be searched.
    pub fn numeric(&self) -> bool {
        !self.decimal && self.text.matches('#').count() == 1 && !self.text.contains(|c: char| c.is_ascii_digit())
    }
}

#[derive(Debug)]
pub struct ItemType {
    pub id: String,
    pub name: String,
    /// "Armour", "Weapons"...
    pub group: String,
    /// As on the "Item Class:" line.
    pub class: String,
    /// Search terms that pick this type, without quotes: `s: boo`, or `s: je` and `!time-lost`.
    pub terms: Vec<String>,
    /// Groups first, then the most searched, then alphabetical.
    pub mods: Vec<ItemMod>,
    /// Announced for the next league and not on the trade site yet: its modifiers come from the game files
    /// and may change at launch.
    pub upcoming: bool,
    /// Every line an item of this type can show, simplified ([`simplify`]); the modifiers come first.
    lines: Vec<String>,
    tokens: OnceLock<Vec<String>>,
    min_shapes: OnceLock<Vec<Option<MinShape>>>,
}

#[derive(Debug)]
pub struct ItemCatalog {
    pub types: Vec<ItemType>,
    /// Type groups in display order.
    pub groups: Vec<String>,
}

/// The bundled catalog (parsed on first use; each type's snippets on its first search).
pub fn catalog() -> &'static ItemCatalog {
    static CATALOG: OnceLock<ItemCatalog> = OnceLock::new();
    CATALOG.get_or_init(|| ItemCatalog::parse(ITEM_MODS_JSON))
}

/// Lower case, every number as "#" (the "#" of the data stays), single spaces.
pub fn simplify(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut in_num = false;
    for c in line.to_lowercase().chars() {
        if c.is_ascii_digit() || c == '#' || (in_num && c == '.') {
            if !in_num {
                out.push('#');
            }
            in_num = true;
        } else {
            in_num = false;
            if !(c.is_whitespace() && (out.is_empty() || out.ends_with(' '))) {
                out.push(if c.is_whitespace() { ' ' } else { c });
            }
        }
    }
    out.trim_end().to_string()
}

impl ItemCatalog {
    fn parse(json: &str) -> Self {
        let file: ItemModsFile = serde_json::from_str(json).expect("data/item-mods.json");
        let classes: Vec<String> = file.classes.iter().map(|c| c.to_lowercase()).collect();
        let common: Vec<String> = file.common.iter().map(|l| simplify(l)).collect();
        let decimals: &HashSet<&str> = &file.decimals.iter().map(String::as_str).collect();
        let mut groups: Vec<String> = Vec::new();
        // The weapons split and ordered as the base builder has them (one-handed, two-handed): the two builders
        // read alike.
        let base_class = |name: &str| crate::mod_regex::BASE_CLASSES.iter().position(|c| c.en == name);
        let mut file_types = file.types;
        for t in &mut file_types {
            if t.group == "Weapons"
                && let Some(i) = base_class(&t.name)
            {
                t.group = crate::mod_regex::BASE_CLASSES[i].group.to_string();
            }
        }
        // Groups in the base builder's order; the weapons in its order too, the other types as the file lists them.
        let group_at = |g: &str| crate::mod_regex::CLASS_GROUPS.iter().position(|x| *x == g).unwrap_or(usize::MAX);
        file_types.sort_by_key(|t| {
            let weapon = matches!(t.group.as_str(), "One-handed" | "Two-handed");
            (group_at(&t.group), if weapon { base_class(&t.name).unwrap_or(usize::MAX) } else { 0 })
        });
        let types = file_types
            .into_iter()
            .map(|t| {
                if !groups.contains(&t.group) {
                    groups.push(t.group.clone());
                }
                let mut mods: Vec<ItemMod> = [
                    (ModSource::Normal, &t.mods),
                    (ModSource::Desecrated, &t.desecrated),
                    (ModSource::Essence, &t.essence),
                ]
                .into_iter()
                .flat_map(|(source, list)| {
                    list.iter().map(move |text| ItemMod {
                        text: text.clone(),
                        source,
                        group: ModGroup::of(text),
                        decimal: decimals.contains(text.as_str()),
                    })
                })
                .collect();
                let top = |text: &str| TOP.iter().position(|x| *x == text).unwrap_or(TOP.len());
                mods.sort_by_cached_key(|m| (m.group, top(&m.text), m.source, m.text.to_lowercase()));
                // One entry per line as the game shows it ("Cold damage" and "Cold Damage" are the same line).
                let mut shown = HashSet::new();
                mods.retain(|m| shown.insert(simplify(&m.text)));

                let terms = match (&t.base, &t.not) {
                    (Some(base), _) => vec![base.to_lowercase()],
                    (None, not) => {
                        // 1.0 split Shields into Tower Shields, Crest Shields and Targes: the search takes them all
                        // and the old class.
                        let class = if t.class == "Shields" {
                            SHIELDS_SNIPPET.to_string()
                        } else {
                            class_snippet(&t.class.to_lowercase(), &classes, &common)
                        };
                        let mut v = vec![class];
                        v.extend(not.iter().map(|n| format!("!{}", n.to_lowercase())));
                        v
                    }
                };
                let mut lines: Vec<String> = mods.iter().map(|m| simplify(&m.text)).collect();
                let mut seen: HashSet<String> = lines.iter().cloned().collect();
                let extra = t.other.iter().map(|l| simplify(l)).chain(common.iter().cloned());
                let class_line = format!("item class: {}", t.class.to_lowercase());
                for l in extra.chain(std::iter::once(class_line)) {
                    if seen.insert(l.clone()) {
                        lines.push(l);
                    }
                }
                ItemType {
                    id: t.id,
                    name: t.name,
                    group: t.group,
                    class: t.class,
                    terms,
                    mods,
                    upcoming: t.upcoming,
                    lines,
                    tokens: OnceLock::new(),
                    min_shapes: OnceLock::new(),
                }
            })
            .collect();
        Self { types, groups }
    }

    pub fn get(&self, id: &str) -> Option<&ItemType> {
        self.types.iter().find(|t| t.id == id)
    }
}

/// `s: ` and the shortest start of the class name (two letters or more) that no other class starts with and no
/// other "Name: value" line of an item has: `s: boo` for "Item Class: Boots".
/// "Item Class: Shields", "Tower Shields", "Crest Shields" or "Targes".
const SHIELDS_SNIPPET: &str = "s: (sh|tow|cre|tar)";

fn class_snippet(class: &str, classes: &[String], common: &[String]) -> String {
    for k in (2..=class.len()).filter(|k| class.is_char_boundary(*k)) {
        let p = &class[..k];
        if p.ends_with(' ') {
            continue;
        }
        let cand = format!("s: {p}");
        if classes.iter().any(|o| o != class && o.starts_with(p)) || common.iter().any(|l| l.contains(&cand)) {
            continue;
        }
        return cand;
    }
    format!("s: {class}")
}

fn plain_char(c: char) -> bool {
    c.is_ascii_lowercase() || matches!(c, ' ' | '\'' | ',' | '-')
}

/// A simplified line as a regex: "#" becomes a number.
fn line_regex(line: &str, decimal: bool) -> String {
    let mut out = String::new();
    for c in line.chars() {
        match c {
            '#' => out.push_str(if decimal { r"[\d.]+" } else { r"\d+" }),
            '\\' | '.' | '+' | '*' | '?' | '(' | ')' | '|' | '[' | ']' | '{' | '}' | '^' | '$' => {
                out.push('\\');
                out.push(c);
            }
            _ => out.push(c),
        }
    }
    out
}

/// The line without the signs of its numbers: "+#% to chaos resistance" and "-#% to chaos resistance" are the
/// same stat, and a snippet may find both.
fn unsigned(line: &str) -> String {
    line.replace("+#", "#").replace("-#", "#")
}

/// Lines a snippet of `me` must not match.
fn others_of<'a>(lines: &'a [String], me: &str) -> Vec<&'a str> {
    let key = unsigned(me);
    lines.iter().map(String::as_str).filter(|l| unsigned(l) != key).collect()
}

/// A piece of a line: where it is, its simplified text and its regex.
struct Piece {
    start: usize,
    end: usize,
    text: String,
    regex: String,
}

/// Pieces of a line, `min..=max` characters, that end with a letter. Plain ones hold only letters, spaces,
/// apostrophes, commas and dashes and start with a letter; with `cross` they may also hold numbers and start with
/// one ("# to strength", searched as `\d+ to strength`).
fn pieces(line: &str, min: usize, max: usize, cross: bool, decimal: bool) -> Vec<Piece> {
    let chars: Vec<(usize, char)> = line.char_indices().collect();
    let mut out = Vec::new();
    for s in (0..chars.len()).filter(|s| chars[*s].1.is_ascii_lowercase() || (cross && chars[*s].1 == '#')) {
        let mut text = String::new();
        for (n, (at, c)) in chars[s..].iter().enumerate().take(max) {
            if !cross && !plain_char(*c) {
                break;
            }
            text.push(*c);
            if n + 1 >= min && c.is_ascii_lowercase() {
                let regex = line_regex(&text, decimal);
                out.push(Piece { start: chars[s].0, end: at + c.len_utf8(), text: text.clone(), regex });
            }
        }
    }
    out
}

/// Two pieces in order that together match no other line, shortest: (anywhere `ld.*ion`, tied to the end
/// `otab.*bonus$`).
fn pair_tokens(me: &str, others: &[&str], decimal: bool) -> [Option<String>; 2] {
    let all = pieces(me, 3, 24, true, decimal);
    let mut best: [Option<String>; 2] = [None, None];
    for a in all.iter().filter(|p| p.text.len() <= 10) {
        // Where the second piece may start in each other line that has the first.
        let rest: Vec<(&str, usize)> =
            others.iter().filter_map(|o| o.find(a.text.as_str()).map(|p| (*o, p + a.text.len()))).collect();
        for b in all.iter().filter(|p| p.start >= a.end) {
            for (slot, anchored) in [(0, false), (1, true)] {
                let len = a.regex.len() + 2 + b.regex.len() + usize::from(anchored);
                if (anchored && b.end != me.len()) || best[slot].as_ref().is_some_and(|t| t.len() <= len) {
                    continue;
                }
                let bt = b.text.as_str();
                let hit = rest.iter().any(|(o, from)| {
                    if anchored { o.ends_with(bt) && o.len() - bt.len() >= *from } else { o[*from..].contains(bt) }
                });
                if !hit {
                    best[slot] = Some(format!("{}.*{}{}", a.regex, b.regex, if anchored { "$" } else { "" }));
                }
            }
        }
    }
    best
}

/// Snippet of `lines[own]` that matches no other line: a plain piece (one word before several); else a piece
/// across a number (`\d+ to strength`) or two pieces (`ld.*ion`); else, tied to the end of the line, a piece
/// (`armour$`) or two (`otab.*bonus$`); else the start of the line (`^\+\d+% t`); else the whole line.
fn token_for(lines: &[String], own: usize, decimal: bool) -> String {
    let me = lines[own].as_str();
    let others = others_of(lines, me);
    let hay = others.join("\n");

    let mut plain: Vec<Piece> = pieces(me, MIN_TOKEN, MAX_TOKEN, false, decimal);
    plain.sort_by_key(|p| (p.text.len(), p.text.contains(' '), p.start));
    if let Some(p) = plain.into_iter().find(|p| !hay.contains(p.text.as_str())) {
        return p.text;
    }

    let cross = pieces(me, MIN_TOKEN, me.len(), true, decimal);
    let [pair, pair_end] = pair_tokens(me, &others, decimal);
    let shortest = |c: Vec<Option<String>>| c.into_iter().flatten().min_by_key(String::len);
    let free = shortest(vec![
        cross.iter().filter(|p| !hay.contains(p.text.as_str())).map(|p| p.regex.clone()).min_by_key(String::len),
        pair,
    ])
    .filter(|t| t.len() <= MAX_FREE);
    let end = || {
        shortest(vec![
            cross
                .iter()
                .filter(|p| p.end == me.len() && !others.iter().any(|o| o.ends_with(p.text.as_str())))
                .map(|p| format!("{}$", p.regex))
                .min_by_key(String::len),
            pair_end,
        ])
    };
    let start = || {
        me.char_indices().map(|(i, c)| (i + c.len_utf8(), c)).find_map(|(k, c)| {
            let p = &me[..k];
            (c.is_ascii_lowercase() && !others.iter().any(|o| o.starts_with(p)))
                .then(|| format!("^{}", line_regex(p, decimal)))
        })
    };
    free.or_else(end).or_else(start).unwrap_or_else(|| format!("^{}$", line_regex(me, decimal)))
}

/// The regex around the number of a minimum-value snippet: `\+` before it, ` to maximum l` after it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct MinShape {
    before: String,
    after: String,
}

/// Shortest text around the only number of `lines[own]` that no other line has around a number: the sign (a
/// negative value is never "at least" anything) and words after it, words before it when needed, tied to the start
/// or end of the line when needed.
fn min_shape(lines: &[String], own: usize) -> Option<MinShape> {
    let me = lines[own].as_str();
    let at = me.find('#')?;
    let (head, tail) = (&me[..at], &me[at + 1..]);
    let others: Vec<&str> = lines.iter().map(String::as_str).filter(|l| *l != me).collect();
    let signed = head.ends_with(['+', '-']);
    // Candidates: (regex length, before, after, tied to the start, tied to the end).
    let mut cands: Vec<(usize, &str, &str, bool, bool)> = Vec::new();
    for b in (0..=at).filter(|b| head.is_char_boundary(*b) && (!signed || *b < at)) {
        for k in (1..=tail.len()).filter(|k| tail.is_char_boundary(*k)) {
            let (before, after) = (&head[b..], &tail[..k]);
            let full = k == tail.len();
            if !after.ends_with(|c: char| c.is_ascii_lowercase()) && !full {
                continue;
            }
            for (start, end) in [(false, false), (false, true), (true, false), (true, true)] {
                if (start && b != 0) || (end && !full) {
                    continue;
                }
                let len =
                    line_regex(before, false).len() + line_regex(after, false).len() + start as usize + end as usize;
                cands.push((len, before, after, start, end));
            }
        }
    }
    cands.sort_by_key(|c| c.0);
    cands.into_iter().find_map(|(_, before, after, start, end)| {
        let piece = format!("{before}#{after}");
        let hit = others.iter().any(|o| match (start, end) {
            (false, false) => o.contains(&piece),
            (false, true) => o.ends_with(&piece),
            (true, false) => o.starts_with(&piece),
            (true, true) => *o == piece,
        });
        (!hit).then(|| MinShape {
            before: format!("{}{}", if start { "^" } else { "" }, line_regex(before, false)),
            after: format!("{}{}", line_regex(after, false), if end { "$" } else { "" }),
        })
    })
}

impl ItemType {
    fn tokens(&self) -> &[String] {
        self.tokens
            .get_or_init(|| self.mods.iter().enumerate().map(|(i, m)| token_for(&self.lines, i, m.decimal)).collect())
    }

    /// Search snippet of the modifier at `i` (computed for the whole type on first use).
    pub fn token(&self, i: usize) -> Option<&str> {
        self.tokens().get(i).map(String::as_str)
    }

    pub fn index_of(&self, text: &str) -> Option<usize> {
        self.mods.iter().position(|m| m.text == text)
    }

    /// Snippet for the modifier at `i` with a value of at least `min` (1–999): the number with its sign and as few
    /// words around it as make it unique, `\+([89]\d|\d{3}) to maximum l`. `None` when the modifier has no single
    /// whole number.
    pub fn min_token(&self, i: usize, min: u32) -> Option<String> {
        let shapes = self.min_shapes.get_or_init(|| {
            (0..self.mods.len()).map(|i| self.mods[i].numeric().then(|| min_shape(&self.lines, i)).flatten()).collect()
        });
        let shape = shapes.get(i)?.as_ref()?;
        Some(format!("{}{}{}", shape.before, at_least_num(min), shape.after))
    }

    /// Snippets of the picked modifiers (with their minimums), and the picks this type cannot search.
    fn pick_tokens(&self, picks: &[ModPick]) -> (Vec<String>, Vec<String>) {
        let mut parts: Vec<String> = Vec::new();
        let mut missing = Vec::new();
        for p in picks {
            let Some(i) = self.index_of(&p.text) else {
                missing.push(p.text.clone());
                continue;
            };
            let tok = p.min.filter(|n| *n > 0).and_then(|n| self.min_token(i, n));
            let Some(tok) = tok.or_else(|| self.token(i).map(str::to_string)) else {
                missing.push(p.text.clone());
                continue;
            };
            if !parts.contains(&tok) {
                parts.push(tok);
            }
        }
        (parts, missing)
    }

    /// The term that picks the type (`s: boo`, `time-lost`).
    fn positive(&self) -> &str {
        self.terms.iter().find(|t| !t.starts_with('!')).map(String::as_str).unwrap_or_default()
    }

    /// Text the type's items never have (`time-lost` for the other jewels).
    fn negatives(&self) -> impl Iterator<Item = &str> {
        self.terms.iter().filter_map(|t| t.strip_prefix('!'))
    }

    /// The search for these modifiers: one term with all of them ("a|b": any one) or one term each (all of them).
    pub fn search(&self, picks: &[ModPick], all: bool) -> TypeSearch {
        let (parts, missing) = self.pick_tokens(picks);
        let mut terms: Vec<String> = self.terms.iter().map(|t| format!("\"{t}\"")).collect();
        if all {
            terms.extend(parts.iter().map(|p| format!("\"{p}\"")));
        } else if !parts.is_empty() {
            terms.push(format!("\"{}\"", parts.join("|")));
        }
        TypeSearch { text: terms.join(" "), mods: parts.len(), missing }
    }
}

/// Picked modifiers and their minimums, sorted.
type PickKey<'a> = Vec<(&'a str, u32)>;

/// Item types with the same picks, searched with the same snippets.
struct JoinGroup<'a> {
    types: Vec<&'a ItemType>,
    tokens: Vec<String>,
}

/// One search for several item types, each with its own modifiers, to paste once in the stash or vendor search.
///
/// The first term takes every type (`"s: boo|s: ri"`). Types with the same picks share snippets that no line of any
/// of them has by mistake. Each such group then gets a term with its snippets and the terms of the other types
/// (`"ment s|um li|s: ri"`): items of the other types pass it, items of the group need one of its modifiers (with
/// `all`, a term per modifier). An item has one class, so this finds what the separate searches find together.
/// Time-Lost jewels are the exception: no term takes only the other jewels, so with Jewels in the search too, a
/// Time-Lost jewel also shows with one of the Jewels modifiers (with any, when Jewels have no picks).
pub fn joined_search(parts: &[(&ItemType, Vec<ModPick>)], all: bool) -> TypeSearch {
    let mut missing = Vec::new();
    // Types by their picks (modifier and minimum, in any order).
    let mut keyed: Vec<(PickKey, Vec<&ItemType>, &[ModPick])> = Vec::new();
    for (t, picks) in parts {
        let mut key: PickKey = picks.iter().map(|p| (p.text.as_str(), p.min.unwrap_or(0))).collect();
        key.sort_unstable();
        key.dedup();
        match keyed.iter_mut().find(|g| g.0 == key) {
            Some(g) => g.1.push(*t),
            None => keyed.push((key, vec![*t], picks)),
        }
    }
    let groups: Vec<JoinGroup> = keyed
        .into_iter()
        .map(|(_, types, picks)| {
            let (tokens, miss) = match types.as_slice() {
                [one] => one.pick_tokens(picks),
                _ => group_tokens(&types, picks),
            };
            missing.extend(miss);
            JoinGroup { types, tokens }
        })
        .collect();

    let types: Vec<&ItemType> = parts.iter().map(|(t, _)| *t).collect();
    let mut head: Vec<&str> = Vec::new();
    for t in &types {
        push_new(&mut head, t.positive());
    }
    let mut terms = vec![format!("\"{}\"", head.join("|"))];
    // "Not Time-Lost" for Jewels, unless Time-Lost jewels are picked too.
    for q in types.iter().flat_map(|t| t.negatives()) {
        let term = format!("\"!{q}\"");
        if !types.iter().any(|j| j.positive() == q) && !terms.contains(&term) {
            terms.push(term);
        }
    }
    for (gi, g) in groups.iter().enumerate() {
        if g.tokens.is_empty() {
            continue;
        }
        // What lets the other types' items through: their own term, when it never takes an item of this group.
        let mut pass: Vec<&str> = Vec::new();
        let mut open = false;
        for h in groups.iter().enumerate().filter(|(hi, _)| *hi != gi).map(|(_, h)| h) {
            for j in &h.types {
                let p = j.positive();
                if g.types.iter().all(|i| i.class != j.class || i.negatives().any(|q| q == p)) {
                    push_new(&mut pass, p);
                } else if h.tokens.is_empty() {
                    // Any item of that type goes, and no term tells its items apart.
                    open = true;
                } else {
                    // Its items get through with one of its own modifiers.
                    for tok in &h.tokens {
                        push_new(&mut pass, tok);
                    }
                }
            }
        }
        if open {
            continue;
        }
        let sets: Vec<Vec<&str>> = if all {
            g.tokens.iter().map(|t| vec![t.as_str()]).collect()
        } else {
            vec![g.tokens.iter().map(String::as_str).collect()]
        };
        for mut set in sets {
            for p in &pass {
                push_new(&mut set, p);
            }
            terms.push(format!("\"{}\"", set.join("|")));
        }
    }
    TypeSearch { text: terms.join(" "), mods: groups.iter().map(|g| g.tokens.len()).sum(), missing }
}

fn push_new<'a>(list: &mut Vec<&'a str>, s: &'a str) {
    if !list.contains(&s) {
        list.push(s);
    }
}

/// Snippets found while joining searches, by types, modifier and minimum.
static JOINED: OnceLock<Mutex<HashMap<String, Option<String>>>> = OnceLock::new();

/// Snippets of the picks of several types, unique among the lines of all of them.
fn group_tokens(types: &[&ItemType], picks: &[ModPick]) -> (Vec<String>, Vec<String>) {
    let ids = types.iter().map(|t| t.id.as_str()).collect::<Vec<_>>().join(",");
    let cache = JOINED.get_or_init(Default::default);
    let mut lines: Option<Vec<String>> = None;
    let (mut parts, mut missing) = (Vec::new(), Vec::new());
    for p in picks {
        let min = p.min.unwrap_or(0);
        let key = format!("{ids}\n{}\n{min}", p.text);
        let known = cache.lock().ok().and_then(|c| c.get(&key).cloned());
        let tok = known.unwrap_or_else(|| {
            let lines = lines.get_or_insert_with(|| {
                let mut seen = HashSet::new();
                types.iter().flat_map(|t| t.lines.iter()).filter(|l| seen.insert(l.as_str())).cloned().collect()
            });
            let tok = joined_token(types, lines, &p.text, min);
            if let Ok(mut c) = cache.lock() {
                c.insert(key, tok.clone());
            }
            tok
        });
        match tok {
            Some(t) if !parts.contains(&t) => parts.push(t),
            Some(_) => {}
            None => missing.push(p.text.clone()),
        }
    }
    (parts, missing)
}

/// Snippet of a modifier every one of `types` can roll, among `lines` (all of their lines).
fn joined_token(types: &[&ItemType], lines: &[String], text: &str, min: u32) -> Option<String> {
    let mods: Vec<&ItemMod> = types.iter().map(|t| t.index_of(text).map(|i| &t.mods[i])).collect::<Option<_>>()?;
    let m = mods.first()?;
    let me = simplify(text);
    let own = lines.iter().position(|l| *l == me)?;
    if min > 0
        && m.numeric()
        && let Some(shape) = min_shape(lines, own)
    {
        return Some(format!("{}{}{}", shape.before, at_least_num(min), shape.after));
    }
    Some(token_for(lines, own, m.decimal))
}

/// A picked modifier, with an optional minimum value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModPick {
    pub text: String,
    pub min: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeSearch {
    /// Ready to paste in game.
    pub text: String,
    /// Modifiers in it.
    pub mods: usize,
    /// Picked modifiers this type cannot search.
    pub missing: Vec<String>,
}

impl TypeSearch {
    pub fn len(&self) -> usize {
        self.text.chars().count()
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Longer than the game's search box takes.
    pub fn too_long(&self) -> bool {
        self.len() > SEARCH_LIMIT
    }

    /// The search with more terms at the end ([`level_terms`]).
    pub fn with_terms(mut self, terms: &[String]) -> Self {
        for t in terms {
            if !self.text.is_empty() {
                self.text.push(' ');
            }
            self.text.push_str(t);
        }
        self
    }
}

/// Terms on the level of every searched item: an item level of at least `min_item`
/// (`"m level: (8[2-9]|9\d|\d{3})"`), and no level requirement above `max_required`
/// (`"!s: level (6[6-9]|[7-9]\d|\d{3})"`: items that need more are left out, items without one stay).
pub fn level_terms(min_item: Option<u32>, max_required: Option<u32>) -> Vec<String> {
    let mut terms = Vec::new();
    if let Some(n) = min_item.filter(|n| *n > 1) {
        terms.push(format!("\"m level: {}\"", at_least_num(n)));
    }
    if let Some(n) = max_required.filter(|n| (1..100).contains(n)) {
        terms.push(format!("\"!s: level {}\"", at_least_num(n + 1)));
    }
    terms
}

/// A saved search holding one search per type (category "Builder", starred).
pub fn saved_search(name: &str, variants: Vec<String>) -> SavedSearch {
    SavedSearch {
        name: if name.trim().is_empty() { "Custom search".into() } else { name.trim().to_string() },
        category: "Builder".into(),
        variants,
        fav: true,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use regex::{Regex, RegexBuilder};

    fn rx(pattern: &str) -> Regex {
        RegexBuilder::new(pattern).case_insensitive(true).build().unwrap_or_else(|e| panic!("{pattern}: {e}"))
    }

    /// A line as the game shows it, every "#" set to `n`.
    fn sample(line: &str, n: &str) -> String {
        line.replace('#', n)
    }

    fn quoted(text: &str) -> Vec<&str> {
        text.split('"').skip(1).step_by(2).collect()
    }

    #[test]
    fn catalog_loads() {
        let c = catalog();
        assert_eq!(c.groups, ["Armour", "Off-hand", "One-handed", "Two-handed", "Jewellery", "Jewels & flasks"]);
        assert!(c.types.len() >= 30);
        let mut ids = HashSet::new();
        for t in &c.types {
            assert!(ids.insert(&t.id), "duplicate type {}", t.id);
            assert!(t.mods.len() >= 8, "{} has {} modifiers", t.id, t.mods.len());
        }
        let boots = c.get("boots").unwrap();
        assert_eq!(boots.terms, ["s: boo"]);
        assert_eq!(boots.mods[0].text, "+# to maximum Life");
        assert!(boots.mods.iter().any(|m| m.text == "#% increased Movement Speed" && m.group == ModGroup::Speed));
        assert_eq!(c.get("jewels").unwrap().terms, ["s: je", "!time-lost"]);
        assert_eq!(c.get("timelost").unwrap().terms, ["time-lost"]);
        let traps = c.get("traps").unwrap();
        // Released in 1.0: no longer marked as coming.
        assert!(!traps.upcoming && traps.group == "Two-handed" && !boots.upcoming);
        assert_eq!(c.get("wands").unwrap().group, "One-handed");
        assert!(traps.mods.iter().any(|m| m.text == "+# to Level of all Trap Skills"));
        assert_eq!(ModGroup::of("+#% to Fire Resistance"), ModGroup::Resistances);
        assert_eq!(ModGroup::of("Allies in your Presence have #% increased Attack Speed"), ModGroup::Minions);
        assert_eq!(ModGroup::of("Leech #% of Physical Attack Damage as Life"), ModGroup::Life);
        assert_eq!(simplify("+12.5%  to Fire  Resistance "), "+#% to fire resistance");
    }

    #[test]
    fn type_terms_pick_only_their_class() {
        let file: ItemModsFile = serde_json::from_str(ITEM_MODS_JSON).unwrap();
        for t in &catalog().types {
            let own = rx(&t.terms[0]);
            if t.terms[0].starts_with("s: ") {
                assert!(own.is_match(&format!("Item Class: {}", t.class)), "{}", t.id);
            }
            // Shields also pick the classes 1.0 split them into.
            let own_class =
                |c: &str| c == t.class || (t.class == "Shields" && crate::item::SHIELD_CLASSES.contains(&c));
            for other in file.classes.iter().filter(|c| !own_class(c)) {
                assert!(!own.is_match(&format!("Item Class: {other}")), "{} picks {other}", t.id);
            }
            for line in &file.common {
                assert!(!own.is_match(&sample(line, "12")), "{} picks {line:?}", t.id);
            }
        }
    }

    #[test]
    fn snippets_match_their_modifier_only() {
        for t in &catalog().types {
            let lines: Vec<String> = t.lines.iter().map(|l| sample(l, "12")).collect();
            for (i, m) in t.mods.iter().enumerate() {
                let tok = t.token(i).unwrap();
                assert!(tok.len() <= 80, "{}: {tok}", m.text);
                let re = rx(tok);
                let own = sample(&m.text, if m.decimal { "1.5" } else { "12" });
                assert!(re.is_match(&own), "{}: {tok:?} misses {own:?}", t.id);
                for (j, line) in lines.iter().enumerate() {
                    if unsigned(&t.lines[j]) != unsigned(&t.lines[i]) {
                        assert!(!re.is_match(line), "{}: {tok:?} of {:?} also matches {line:?}", t.id, m.text);
                    }
                }
            }
        }
    }

    #[test]
    fn minimum_values() {
        let boots = catalog().get("boots").unwrap();
        let life = boots.index_of("+# to maximum Life").unwrap();
        let tok = boots.min_token(life, 80).unwrap();
        assert_eq!(tok, r"\+([89]\d|\d{3}) to maximum l");
        let re = rx(&tok);
        assert!(re.is_match("+80 to maximum Life") && re.is_match("+125 to maximum Life"));
        assert!(!re.is_match("+79 to maximum Life") && !re.is_match("+8 to maximum Life"));

        // Every whole-number modifier of every type: right values only, never another line.
        let (mut numeric, mut without) = (0, Vec::new());
        for t in &catalog().types {
            for (i, m) in t.mods.iter().enumerate() {
                numeric += usize::from(m.numeric());
                let Some(tok) = t.min_token(i, 45) else {
                    if m.numeric() {
                        without.push(format!("{}: {}", t.id, m.text));
                    }
                    continue;
                };
                let re = rx(&tok);
                for (n, want) in [("45", true), ("120", true), ("44", false), ("5", false)] {
                    assert_eq!(re.is_match(&sample(&m.text, n)), want, "{}: {tok:?} with {n}", m.text);
                }
                for (j, line) in t.lines.iter().enumerate() {
                    if j != i {
                        for n in ["45", "120"] {
                            assert!(!re.is_match(&sample(line, n)), "{}: {tok:?} matches {line:?}", t.id);
                        }
                    }
                }
            }
        }
        assert!(numeric > 1000 && without.is_empty(), "{without:#?}");
        for (t, text) in [
            ("rings", "+#% to Chaos Resistance"),
            ("body", "#% increased Armour"),
            ("bows", "#% increased Physical Damage"),
        ] {
            let t = catalog().get(t).unwrap();
            assert!(t.min_token(t.index_of(text).unwrap(), 10).is_some(), "{text}");
        }
    }

    #[test]
    fn searches_compile_and_fit() {
        let c = catalog();
        let boots = c.get("boots").unwrap();
        let pick = |text: &str, min: Option<u32>| ModPick { text: text.into(), min };
        let picks = [
            pick("#% increased Movement Speed", Some(25)),
            pick("+# to maximum Life", None),
            pick("+#% to Fire Resistance", None),
            pick("+#% to Cold Resistance", None),
            pick("+#% to Lightning Resistance", None),
            pick("+#% to Chaos Resistance", None),
            pick("Adds # to # Physical Damage", None),
        ];
        let any = boots.search(&picks, false);
        assert_eq!(any.missing, ["Adds # to # Physical Damage"]);
        assert_eq!(any.mods, 6);
        assert!(any.text.starts_with(r#""s: boo" "(2[5-9]|[3-9]\d|\d{3})% increased m"#), "{}", any.text);
        assert!(!any.too_long() && any.len() < 120, "{}", any.text);
        let all = boots.search(&picks[..2], true);
        assert_eq!(quoted(&all.text).len(), 3);
        assert_eq!(boots.search(&[], false).text, r#""s: boo""#);

        // Every type with its ten first modifiers: valid regexes, and the counts the UI shows.
        for t in &c.types {
            let picks: Vec<ModPick> = t.mods.iter().take(10).map(|m| pick(&m.text, None)).collect();
            for all in [false, true] {
                let s = t.search(&picks, all);
                assert!(s.missing.is_empty() && s.mods == picks.len(), "{}", t.id);
                assert_eq!(s.len(), s.text.len());
                for part in quoted(&s.text) {
                    rx(part.trim_start_matches('!'));
                }
            }
        }
        let saved = saved_search("  ", vec!["a".into(), "b".into()]);
        assert_eq!((saved.name.as_str(), saved.category.as_str(), saved.fav), ("Custom search", "Builder", true));
    }

    #[test]
    fn item_and_required_levels() {
        assert!(level_terms(None, None).is_empty());
        assert!(level_terms(Some(1), Some(100)).is_empty());
        let terms = level_terms(Some(82), Some(65));
        assert_eq!(terms, [r#""m level: (8[2-9]|9\d|\d{3})""#, r#""!s: level (6[6-9]|[7-9]\d|\d{3})""#]);
        let search = TypeSearch { text: r#""s: boo""#.into(), mods: 0, missing: vec![] }.with_terms(&terms);
        let item = |ilvl: &str, req: Option<&str>| -> Vec<String> {
            let mut lines = vec!["Item Class: Boots".to_string(), format!("Item Level: {ilvl}")];
            lines.extend(req.map(|r| format!("Requires: Level {r}, 30 Dex")));
            lines.push("Grants Skill: Level 70 Skill".into());
            lines
        };
        for (ilvl, req, want) in [
            ("82", Some("65"), true),
            ("100", None, true),
            ("82", Some("6"), true),
            ("81", Some("65"), false),
            ("8", Some("5"), false),
            ("82", Some("66"), false),
            ("90", Some("120"), false),
        ] {
            assert_eq!(finds(&search.text, &item(ilvl, req)), want, "{ilvl} {req:?}: {}", search.text);
        }
    }

    /// Whether an item (its lines as the game shows them) passes a search: every term matches a line, a "!" term
    /// none.
    fn finds(search: &str, item: &[String]) -> bool {
        quoted(search).iter().all(|term| match term.strip_prefix('!') {
            Some(not) => !item.iter().any(|l| rx(not).is_match(l)),
            None => item.iter().any(|l| rx(term).is_match(l)),
        })
    }

    /// Items of every type: no modifier, each candidate modifier alone (high and low value), each pair (high).
    fn sample_items(candidates: &[&str]) -> Vec<(&'static str, Vec<String>)> {
        let mut items = Vec::new();
        for t in &catalog().types {
            let base = match t.id.as_str() {
                "timelost" => "Time-Lost Diamond",
                "jewels" => "Ruby",
                _ => "Expert Item",
            };
            let head = vec![format!("Item Class: {}", t.class), base.to_string()];
            let own: Vec<&str> = candidates.iter().copied().filter(|c| t.index_of(c).is_some()).collect();
            items.push((t.id.as_str(), head.clone()));
            for (i, a) in own.iter().enumerate() {
                for n in ["30", "12"] {
                    items.push((t.id.as_str(), [head.clone(), vec![sample(a, n)]].concat()));
                }
                for b in &own[i + 1..] {
                    items.push((t.id.as_str(), [head.clone(), vec![sample(a, "30"), sample(b, "30")]].concat()));
                }
            }
        }
        items
    }

    #[test]
    fn joined_search_finds_what_the_separate_ones_find() {
        let c = catalog();
        let pick = |text: &str, min: Option<u32>| ModPick { text: text.into(), min };
        let [boots, rings, gloves, helmets, jewels, timelost] =
            ["boots", "rings", "gloves", "helmets", "jewels", "timelost"].map(|id| c.get(id).unwrap());
        let (life, fire) = (pick("+# to maximum Life", None), pick("+#% to Fire Resistance", None));
        let cases: Vec<Vec<(&ItemType, Vec<ModPick>)>> = vec![
            // Different picks.
            vec![
                (boots, vec![pick("#% increased Movement Speed", Some(25)), life.clone()]),
                (rings, vec![pick("#% increased Rarity of Items found", None), life.clone()]),
            ],
            // The same picks: one term for the types, one for the modifiers.
            vec![
                (helmets, vec![life.clone(), fire.clone()]),
                (gloves, vec![life.clone(), fire.clone()]),
                (boots, vec![life.clone(), fire.clone()]),
            ],
            // A type without picks, and two that share theirs.
            vec![(gloves, vec![]), (boots, vec![fire.clone()]), (rings, vec![fire.clone()])],
            // Jewels: the other ones, then with Time-Lost ones (no modifier in common).
            vec![(jewels, vec![pick(&jewels.mods[3].text, None)]), (rings, vec![life.clone()])],
            vec![
                (jewels, vec![pick(&jewels.mods[3].text, None)]),
                (timelost, vec![pick(&timelost.mods[5].text, None)]),
                (boots, vec![life.clone()]),
            ],
            vec![(jewels, vec![]), (timelost, vec![pick(&timelost.mods[5].text, None)])],
        ];
        for (n, parts) in cases.iter().enumerate() {
            let candidates: Vec<&str> = parts.iter().flat_map(|(_, p)| p.iter().map(|p| p.text.as_str())).collect();
            let items = sample_items(&candidates);
            for all in [false, true] {
                let joined = joined_search(parts, all);
                let separate: Vec<String> = parts.iter().map(|(t, p)| t.search(p, all).text).collect();
                for part in quoted(&joined.text) {
                    rx(part.trim_start_matches('!'));
                }
                for (id, item) in &items {
                    let want = separate.iter().any(|s| finds(s, item));
                    let got = finds(&joined.text, item);
                    // Time-Lost jewels with other picks on Jewels: may show with a Jewels modifier.
                    let loose = n >= 4 && *id == "timelost";
                    assert!(got == want || (loose && got), "case {n}, all {all}: {joined:?} on {item:?}, want {want}");
                }
            }
        }
        let same = joined_search(&cases[1], false);
        assert_eq!(quoted(&same.text).len(), 2, "{}", same.text);
        assert!(same.text.starts_with(r#""s: he|s: gl|s: boo" "#), "{}", same.text);
        assert!(joined_search(&cases[3], false).text.contains(r#""!time-lost""#));
        assert!(!joined_search(&cases[4], false).text.contains('!'));
    }
}

/// Prints every snippet, to look over after a data update:
/// `cargo test -p pover-core print_snippets -- --ignored --nocapture`.
#[cfg(test)]
mod print {
    #[test]
    #[ignore]
    fn print_snippets() {
        for t in &super::catalog().types {
            println!("== {} {:?}", t.id, t.terms);
            for (i, m) in t.mods.iter().enumerate() {
                println!("  {:<28} {:?} {}", t.token(i).unwrap(), m.group, m.text);
            }
        }
    }
}
