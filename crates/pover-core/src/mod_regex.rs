//! Searches for item bases, tablets and relics: pick a base or type, a rarity and the modifiers, get the stash
//! search. Same game syntax as the vendor search: quoted terms separated by a space must all match; "a|b" matches
//! either. A port of Guia do Exilado's mod-regex (MIT).
//!
//! Data: `data/regex/*.json`, made by Guia do Exilado's dataParser/import-poe2db-regex.mjs from poe2db, with the
//! English and Portuguese texts. The search tokens are worked out here.

use std::collections::{BTreeMap, HashMap};
use std::sync::{LazyLock, Mutex, OnceLock};

use memchr::memmem;
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::map_search::SEARCH_LIMIT;

/// The game client's language: the search must use the text the client shows.
pub use crate::i18n::Lang;

fn lang_index(lang: Lang) -> usize {
    match lang {
        Lang::En => 0,
        Lang::Pt => 1,
    }
}

/// A text in both languages.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Wording {
    pub en: String,
    pub pt: String,
}

impl Wording {
    pub fn get(&self, lang: Lang) -> &str {
        match lang {
            Lang::En => &self.en,
            Lang::Pt => &self.pt,
        }
    }
}

/// A base, or a tablet or relic type.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct RegexBase {
    pub en: String,
    pub pt: String,
    /// Variant: tablet or relic type, armour attribute.
    #[serde(default)]
    pub sub: String,
}

impl RegexBase {
    pub fn name(&self, lang: Lang) -> &str {
        match lang {
            Lang::En => &self.en,
            Lang::Pt => &self.pt,
        }
    }
}

/// One modifier of the data: one line, or the lines of a hybrid.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct RegexMod {
    /// 1 = prefix, 2 = suffix.
    #[serde(rename = "gen")]
    pub generation: u8,
    pub en: Vec<String>,
    pub pt: Vec<String>,
    /// Highest value among the tiers (0 when unknown).
    #[serde(default)]
    pub max: f64,
    /// Variants it can appear on (empty = any).
    #[serde(default)]
    pub subs: Vec<String>,
    /// Indexes of the lines whose values can have decimals ("5.86%").
    #[serde(default)]
    pub dec: Vec<usize>,
    /// Other wordings of the first line (the singular: "an additional Shrine").
    #[serde(default)]
    pub alt: Vec<Wording>,
}

/// Other lines these items can show, which a token must not hit.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct Extra {
    #[serde(default)]
    pub en: Vec<String>,
    #[serde(default)]
    pub pt: Vec<String>,
}

impl Extra {
    fn get(&self, lang: Lang) -> &[String] {
        match lang {
            Lang::En => &self.en,
            Lang::Pt => &self.pt,
        }
    }
}

/// One data file: the bases of an item class, or the tablet or relic types, and their modifiers.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct RegexModData {
    pub bases: Vec<RegexBase>,
    pub mods: Vec<RegexMod>,
    #[serde(default)]
    pub extra: Extra,
    /// Tablets and relics: piece of the kind word every base token must include, so it does not hit other items.
    #[serde(default)]
    pub word: Option<Wording>,
}

pub const PREFIX: u8 = 1;
pub const SUFFIX: u8 = 2;

/// One stat line the player can pick ("#" marks a number).
#[derive(Debug, Clone, PartialEq)]
pub struct StatLine {
    /// English line: stable key.
    pub key: String,
    pub en: String,
    pub pt: String,
    /// 1 = prefix, 2 = suffix.
    pub generation: u8,
    /// Highest value among the tiers (0 when unknown).
    pub max: f64,
    /// Variants it can appear on (empty = any).
    pub subs: Vec<String>,
    /// The value can have decimals.
    pub dec: bool,
    /// Other wordings of the same stat (the singular: "an additional Abyss").
    pub alt: Vec<Wording>,
}

impl StatLine {
    pub fn text(&self, lang: Lang) -> &str {
        match lang {
            Lang::En => &self.en,
            Lang::Pt => &self.pt,
        }
    }

    /// Can the stat take a minimum value (exactly one number on the line)?
    pub fn has_min(&self) -> bool {
        self.en.matches('#').count() == 1 && self.max >= 2.0
    }
}

/// The game search works line by line, so hybrid modifiers become their individual lines.
pub fn stat_lines(data: &RegexModData) -> Vec<StatLine> {
    let mut out: Vec<StatLine> = Vec::new();
    let mut at: HashMap<&str, usize> = HashMap::new();
    for m in &data.mods {
        for (i, en) in m.en.iter().enumerate() {
            let dec = m.dec.contains(&i);
            let Some(&k) = at.get(en.as_str()) else {
                at.insert(en, out.len());
                out.push(StatLine {
                    key: en.clone(),
                    en: en.clone(),
                    pt: m.pt.get(i).unwrap_or(en).clone(),
                    generation: m.generation,
                    max: if i == 0 { m.max } else { 0.0 },
                    subs: m.subs.clone(),
                    dec,
                    alt: if i == 0 { m.alt.clone() } else { Vec::new() },
                });
                continue;
            };
            let cur = &mut out[k];
            cur.dec |= dec;
            if i == 0 {
                cur.max = cur.max.max(m.max);
            }
            if cur.subs.is_empty() || m.subs.is_empty() {
                cur.subs.clear();
            } else {
                for s in &m.subs {
                    if !cur.subs.contains(s) {
                        cur.subs.push(s.clone());
                    }
                }
            }
        }
    }
    out
}

/// Lines every item shows: a token must not hit them by mistake.
const COMMON_EN: [&str; 12] = [
    "item class: #",
    "rarity: normal",
    "rarity: magic",
    "rarity: rare",
    "item level: #",
    "requires: level #",
    "quality: +#%",
    "corrupted",
    "unidentified",
    "sockets: s",
    "can be used in a map device",
    "take this item to the relic altar",
];
const COMMON_PT: [&str; 10] = [
    "classe do item: #",
    "raridade: normal",
    "raridade: mágico",
    "raridade: raro",
    "nível do item: #",
    "requer: nível #",
    "qualidade: +#%",
    "corrompido",
    "não identificado",
    "encaixes: s",
];

fn common(lang: Lang) -> &'static [&'static str] {
    match lang {
        Lang::En => &COMMON_EN,
        Lang::Pt => &COMMON_PT,
    }
}

fn clean(line: &str) -> String {
    line.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Portuguese: accented letters become "." (the game search is a regex, so the token does not depend on accents).
fn dotted(line: &str, lang: Lang) -> Vec<char> {
    let keep = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || " #%+,:'-".contains(c);
    line.chars().map(|c| if lang == Lang::Pt && !keep(c) { '.' } else { c }).collect()
}

/// The lines a token must not hit, "\n" joined and wrapped.
struct Others {
    text: String,
    /// One byte per character (anything past ASCII becomes 1), where a "." of a piece stands for one character.
    narrow: Vec<u8>,
}

impl Others {
    fn new<'a>(lines: impl IntoIterator<Item = &'a str>) -> Self {
        let mut text = String::from("\n");
        for line in lines {
            text.push_str(line);
            text.push('\n');
        }
        let narrow = text.chars().map(|c| if c.is_ascii() { c as u8 } else { 1 }).collect();
        Self { text, narrow }
    }

    /// Is the piece in the other lines? A "." in it stands for any character.
    fn occurs(&self, piece: &str, before: &str, after: &str) -> bool {
        let pattern = format!("{before}{piece}{after}");
        if !piece.contains('.') {
            return memmem::find(self.text.as_bytes(), pattern.as_bytes()).is_some();
        }
        if pattern.is_ascii() {
            return wild_find(&self.narrow, pattern.as_bytes());
        }
        Regex::new(&format!("{before}{}{after}", escape(piece))).is_ok_and(|r| r.is_match(&self.text))
    }
}

/// Finds `pattern` in `hay`, a "." in it matching any byte but a line break.
fn wild_find(hay: &[u8], pattern: &[u8]) -> bool {
    let fits = |start: usize| {
        hay.get(start..start + pattern.len())
            .is_some_and(|w| w.iter().zip(pattern).all(|(h, p)| if *p == b'.' { *h != b'\n' } else { h == p }))
    };
    // Look for the longest plain run, then check the rest around it.
    let (mut run, mut start) = ((0, 0), 0);
    for i in 0..=pattern.len() {
        if i == pattern.len() || pattern[i] == b'.' {
            if i - start > run.1 - run.0 {
                run = (start, i);
            }
            start = i + 1;
        }
    }
    if run.0 == run.1 {
        return (0..hay.len()).any(fits);
    }
    memmem::find_iter(hay, &pattern[run.0..run.1]).any(|i| i >= run.0 && fits(i - run.0))
}

/// Escapes what the game search would read as regex (but "." and "#", which [`to_regex`] handles).
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if "+()[]{}*?".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn to_regex(token: &str, dec: bool) -> String {
    escape(token).replace('#', if dec { r"[\d.]+" } else { r"\d+" })
}

/// A token: the piece of the (cleaned) line and where it is anchored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Token {
    pub from: usize,
    pub to: usize,
    pub start: bool,
    pub end: bool,
}

fn slice(line: &[char], from: usize, to: usize) -> String {
    line[from..to].iter().collect()
}

fn render(line: &[char], t: &Token, dec: bool) -> String {
    format!(
        "{}{}{}",
        if t.start { "^" } else { "" },
        to_regex(&slice(line, t.from, t.to), dec),
        if t.end { "$" } else { "" }
    )
}

fn has_two_letters(piece: &str) -> bool {
    piece.as_bytes().windows(2).any(|w| w[0].is_ascii_lowercase() && w[1].is_ascii_lowercase())
}

fn find_chars(line: &[char], must: &[char]) -> Option<usize> {
    if must.is_empty() || must.len() > line.len() {
        return None;
    }
    (0..=line.len() - must.len()).find(|&i| line[i..i + must.len()] == *must)
}

/// Shortest piece of `line` that appears in no other line of `others`. `anchors` allows "^" and "$" (not for
/// names, which share their line with affix names). `must`: a piece the token has to include.
fn shortest_token(line: &[char], others: &Others, min: usize, anchors: bool, must: &str) -> Option<Token> {
    let must: Vec<char> = must.chars().collect();
    let at = find_chars(line, &must);
    let n = line.len();
    let mut best: Option<Token> = None;
    let mut best_cost = usize::MAX;
    let mut len = min.min(n);
    while len <= n && len < best_cost {
        for from in 0..=n - len {
            let to = from + len;
            if at.is_some_and(|at| from > at || to < at + must.len()) {
                continue;
            }
            let piece = slice(line, from, to);
            if !has_two_letters(&piece) || piece.matches('.').count() > 2 {
                continue;
            }
            let mut forms = Vec::with_capacity(3);
            let edge_space = piece.starts_with(' ') || piece.ends_with(' ');
            if !edge_space && !others.occurs(&piece, "", "") {
                forms.push(Token { from, to, start: false, end: false });
            }
            if anchors && to == n && !piece.starts_with(' ') && !others.occurs(&piece, "", "\n") {
                forms.push(Token { from, to, start: false, end: true });
            }
            if anchors && from == 0 && !piece.ends_with(' ') && !others.occurs(&piece, "\n", "") {
                forms.push(Token { from, to, start: true, end: false });
            }
            for f in forms {
                // Anchored forms pay one extra so a plain piece of the same size wins.
                let cost = render(line, &f, false).chars().count() + usize::from(f.start || f.end);
                if cost < best_cost {
                    best = Some(f);
                    best_cost = cost;
                }
            }
        }
        len += 1;
    }
    best.or_else(|| anchors.then_some(Token { from: 0, to: n, start: true, end: true }))
}

/// Position of the number a minimum applies to: the only "#" of the line, or the only "#%" (the Portuguese client
/// sometimes writes "a" as a number, giving the line a second "#").
fn value_slot(line: &[char]) -> Option<usize> {
    let hashes: Vec<usize> = line.iter().enumerate().filter(|(_, c)| **c == '#').map(|(i, _)| i).collect();
    if hashes.len() <= 1 {
        return hashes.first().copied();
    }
    let percents: Vec<usize> = hashes.into_iter().filter(|&i| line.get(i + 1) == Some(&'%')).collect();
    if percents.len() == 1 { Some(percents[0]) } else { None }
}

/// A stat's token, with its (dotted) line.
type Hit = (Vec<char>, Token);

/// Search tokens of one data file in one client language, worked out on first use.
pub struct ModTokens<'a> {
    data: &'a RegexModData,
    lang: Lang,
    lines: Vec<StatLine>,
    extra: Vec<String>,
    names: Vec<String>,
    all: Vec<String>,
    found: Mutex<HashMap<String, Option<Hit>>>,
    bases: Mutex<HashMap<String, String>>,
}

impl<'a> ModTokens<'a> {
    pub fn new(data: &'a RegexModData, lang: Lang) -> Self {
        let lines = stat_lines(data);
        let extra =
            data.extra.get(lang).iter().map(String::as_str).chain(common(lang).iter().copied()).map(clean).collect();
        let names = data.bases.iter().map(|b| clean(b.name(lang))).collect();
        let mut tokens = Self {
            data,
            lang,
            lines,
            extra,
            names,
            all: Vec::new(),
            found: Mutex::new(HashMap::new()),
            bases: Mutex::new(HashMap::new()),
        };
        tokens.all = tokens.lines.iter().flat_map(|l| tokens.forms(l)).collect();
        tokens
    }

    /// The stat lines of the file.
    pub fn lines(&self) -> &[StatLine] {
        &self.lines
    }

    /// Every wording of a stat: the line and, if any, its singular.
    fn forms(&self, l: &StatLine) -> Vec<String> {
        std::iter::once(clean(l.text(self.lang))).chain(l.alt.iter().map(|a| clean(a.get(self.lang)))).collect()
    }

    /// Token of one wording that hits no line of other stats.
    fn find(&self, raw: &str, own: &[String]) -> Option<Hit> {
        if let Some(hit) = self.found.lock().unwrap().get(raw) {
            return hit.clone();
        }
        let line = dotted(raw, self.lang);
        let not_own = |o: &&String| !own.contains(*o);
        let others = Others::new(
            self.all
                .iter()
                .filter(not_own)
                .chain(self.extra.iter().filter(not_own))
                .chain(&self.names)
                .map(String::as_str),
        );
        let min = if self.lang == Lang::Pt { 4 } else { 3 };
        let hit = shortest_token(&line, &others, min, true, "").map(|t| (line, t));
        self.found.lock().unwrap().insert(raw.to_string(), hit.clone());
        hit
    }

    /// Search term of a stat; with a minimum, the number goes before or after the token, as on the item.
    pub fn term(&self, key: &str, min: u32) -> String {
        let Some(l) = self.lines.iter().find(|l| l.key == key) else { return String::new() };
        let own = self.forms(l);
        // A minimum above 1 leaves the singular out: it always means one.
        if min > 1 {
            return self.find(&own[0], &own).map(|(line, t)| with_min(&line, &t, min, l.dec)).unwrap_or_default();
        }
        let mut terms: Vec<String> = Vec::new();
        for raw in &own {
            // One token often covers both wordings.
            let probe = raw.replace('#', "7");
            if terms.iter().any(|t| Regex::new(&format!("(?i){t}")).is_ok_and(|r| r.is_match(&probe))) {
                continue;
            }
            if let Some((line, t)) = self.find(raw, &own) {
                terms.push(render(&line, &t, l.dec));
            }
        }
        terms.join("|")
    }

    /// Search term of a base or a tablet or relic type, by its English name.
    pub fn base(&self, en: &str) -> String {
        if let Some(term) = self.bases.lock().unwrap().get(en) {
            return term.clone();
        }
        let Some(i) = self.data.bases.iter().position(|b| b.en == en) else { return String::new() };
        let name = dotted(&self.names[i], self.lang);
        let others = Others::new(
            self.names
                .iter()
                .enumerate()
                .filter(|(j, _)| *j != i)
                .map(|(_, n)| n)
                .chain(&self.all)
                .chain(&self.extra)
                .map(String::as_str),
        );
        let must = self.data.word.as_ref().map(|w| w.get(self.lang)).unwrap_or_default();
        let term = match shortest_token(&name, &others, 4, false, must) {
            Some(t) => render(&name, &t, false),
            None => to_regex(&slice(&name, 0, name.len()), false),
        };
        self.bases.lock().unwrap().insert(en.to_string(), term.clone());
        term
    }
}

/// The token with a minimum value. `dec`: the value can have decimals, so the digits after the point must not
/// count as a number of their own.
fn with_min(line: &[char], token: &Token, min: u32, dec: bool) -> String {
    let base = render(line, token, dec);
    let Some(hash) = value_slot(line).filter(|_| min > 0) else { return base };
    let num = number_at_least(min);
    let whole = r"(^|[^.\d])";
    if hash >= token.from && hash < token.to {
        let before = to_regex(&slice(line, token.from, hash), dec);
        let lead = if dec && before.is_empty() && !token.start { whole } else { "" };
        let fraction = if dec { r"(\.\d+)?" } else { "" };
        return format!(
            "{}{before}{lead}{num}{fraction}{}{}",
            if token.start { "^" } else { "" },
            to_regex(&slice(line, hash + 1, token.to), dec),
            if token.end { "$" } else { "" }
        );
    }
    if hash < token.from {
        return format!("{}{num}.*{base}", if dec { whole } else { "" });
    }
    if !dec {
        return format!("{base}.*{num}");
    }
    if hash == token.to { format!("{base}{num}") } else { format!(r"{base}.*[^.\d]{num}") }
}

/// Regex for whole numbers ≥ n, any number of digits: `45` → `(4[5-9]|[5-9]\d|\d{3,})`.
pub fn number_at_least(n: u32) -> String {
    let n = n.min(99_999);
    if n == 0 {
        return r"\d+".into();
    }
    let s = n.to_string();
    let len = s.len();
    // Trailing zeros are any digits: 80 is "[89]\d", not "8[0-9]|9\d" (every character counts against the 250).
    let t = s.trim_end_matches('0');
    let (tl, zeros) = (t.len(), len - t.len());
    let digit = |i: usize| u32::from(t.as_bytes()[i] - b'0');
    let digits = |k: usize| match k {
        0 => String::new(),
        1 => r"\d".into(),
        k => format!(r"\d{{{k}}}"),
    };
    let range = |a: u32| match a {
        9 => "9".to_string(),
        8 => "[89]".to_string(),
        _ => format!("[{a}-9]"),
    };
    let mut parts = vec![format!("{}{}{}", &t[..tl - 1], range(digit(tl - 1)), digits(zeros))];
    for i in (0..tl - 1).rev() {
        let d = digit(i);
        if d < 9 {
            parts.push(format!("{}{}{}", &t[..i], range(d + 1), digits(len - 1 - i)));
        }
    }
    parts.push(format!(r"\d{{{},}}", len + 1));
    format!("({})", parts.join("|"))
}

/// How the picked modifiers combine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModMode {
    /// Any one of them.
    #[default]
    Any,
    /// Every one of them.
    All,
    /// One prefix and one suffix.
    Affix,
}

/// A chosen stat with its minimum (0 = any value).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picked {
    pub key: String,
    pub generation: u8,
    pub min: u32,
}

/// A finished search.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModSearch {
    pub text: String,
    /// Longer than the game's search box takes.
    pub over: bool,
}

impl ModSearch {
    pub fn len(&self) -> usize {
        self.text.chars().count()
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }
}

/// The search: `required` terms must always match, each already an "a|b" group (type, base, rarity, uses...);
/// then the picked stats as the mode says.
/// The extra words of the bases not picked whose name holds a picked base's ("runeforged" for "Runeforged
/// Lizardscale Boots" when "Lizardscale Boots" is picked), lowercase, each once, but no word a picked base has.
/// Only the rune words (Runeforged, Runemastered; "runiforj" for every Portuguese form): other words ("iron",
/// "de") are also in modifier text, so leaving them out would drop items that should match.
fn held_words(all: &[RegexBase], picked: &[&RegexBase], lang: Lang) -> Vec<String> {
    let picked_names: Vec<String> = picked.iter().map(|b| b.name(lang).to_lowercase()).collect();
    let mut words: Vec<String> = Vec::new();
    for other in all.iter().filter(|o| !picked.iter().any(|b| b.en == o.en)) {
        let name = other.name(lang).to_lowercase();
        for own in picked_names.iter().filter(|own| name != **own && name.contains(own.as_str())) {
            for word in name.replacen(own.as_str(), " ", 1).split_whitespace() {
                let word = if word.starts_with("runiforj") { "runiforj" } else { word };
                if !(word.starts_with("rune") || word.starts_with("runi")) {
                    continue;
                }
                let taken = picked_names.iter().any(|p| p.split_whitespace().any(|w| w.starts_with(word)));
                if !taken && !words.iter().any(|w| w == word) {
                    words.push(word.to_string());
                }
            }
        }
    }
    words
}

/// The words to leave out as one term, their shared start written once: `!rune(forged|mastered)` and not
/// `"!runeforged" "!runemastered"` (every character counts against the game's 250).
fn exclude_words(words: &[String]) -> Option<String> {
    match words {
        [] => None,
        [w] => Some(format!("!{w}")),
        [first, rest @ ..] => {
            let mut len = first.len();
            for w in rest {
                len = first.bytes().zip(w.bytes()).take(len).take_while(|(a, b)| a == b).count();
            }
            while !first.is_char_boundary(len) {
                len -= 1;
            }
            let tails: Vec<&str> = words.iter().map(|w| &w[len..]).collect();
            if len >= 2 && tails.iter().all(|t| !t.is_empty()) {
                Some(format!("!{}({})", &first[..len], tails.join("|")))
            } else {
                Some(format!("!{}", words.join("|")))
            }
        }
    }
}

pub fn build_mod_search(required: &[String], picked: &[Picked], mode: ModMode, tokens: &ModTokens) -> ModSearch {
    let mut terms: Vec<String> = required.iter().filter(|t| !t.is_empty()).cloned().collect();
    let of = |side: Option<u8>| -> Vec<String> {
        picked
            .iter()
            .filter(|p| side.is_none_or(|g| p.generation == g))
            .map(|p| tokens.term(&p.key, p.min))
            .filter(|t| !t.is_empty())
            .collect()
    };
    match mode {
        ModMode::All => terms.extend(of(None)),
        ModMode::Affix => {
            terms.push(of(Some(PREFIX)).join("|"));
            terms.push(of(Some(SUFFIX)).join("|"));
        }
        ModMode::Any => terms.push(of(None).join("|")),
    }
    let text = terms.iter().filter(|t| !t.is_empty()).map(|t| format!("\"{t}\"")).collect::<Vec<_>>().join(" ");
    let over = text.chars().count() > SEARCH_LIMIT;
    ModSearch { text, over }
}

// ---------------------------------------------------------------- data files

macro_rules! files {
    ($($id:literal),* $(,)?) => {
        const FILES: &[(&str, &str)] = &[$(($id, include_str!(concat!("../../../data/regex/", $id, ".json")))),*];
    };
}

files!(
    "amulets",
    "belts",
    "body",
    "boots",
    "bows",
    "bucklers",
    "charms",
    "crossbows",
    "daggers",
    "foci",
    "gloves",
    "helmets",
    "jewels",
    "lflasks",
    "maces1",
    "maces2",
    "mflasks",
    "qstaves",
    "quivers",
    "relic",
    "rings",
    "sceptres",
    "shields",
    "spears",
    "staves",
    "swords1",
    "swords2",
    "tablet",
    "talismans",
    "traps",
    "wands",
);

/// One data file, read on first use, with its tokens per language.
pub struct ModFile {
    pub id: &'static str,
    pub data: RegexModData,
    pub lines: Vec<StatLine>,
    tokens: [OnceLock<ModTokens<'static>>; 2],
}

impl ModFile {
    pub fn tokens(&'static self, lang: Lang) -> &'static ModTokens<'static> {
        self.tokens[lang_index(lang)].get_or_init(|| ModTokens::new(&self.data, lang))
    }
}

static PARSED: [OnceLock<Option<ModFile>>; FILES.len()] = [const { OnceLock::new() }; FILES.len()];

/// The data file of an item class, or "tablet" or "relic".
pub fn file(id: &str) -> Option<&'static ModFile> {
    let i = FILES.iter().position(|(f, _)| *f == id)?;
    PARSED[i]
        .get_or_init(|| {
            let (id, text) = FILES[i];
            serde_json::from_str::<RegexModData>(text)
                .inspect_err(|err| log::warn!("regex data {id}: {err}"))
                .ok()
                .map(|data| ModFile { id, lines: stat_lines(&data), data, tokens: [OnceLock::new(), OnceLock::new()] })
        })
        .as_ref()
}

/// Ids of every data file.
pub fn file_ids() -> impl Iterator<Item = &'static str> {
    FILES.iter().map(|(id, _)| *id)
}

/// Highest roll of a modifier line on a Vendor builder item type, from the base data of its class (`None` when that
/// data does not know it: Time-Lost jewels, or no tier value).
pub fn highest_roll(type_id: &str, line: &str) -> Option<f64> {
    let id = match type_id {
        "quarterstaves" => "qstaves",
        "mace1" => "maces1",
        "mace2" => "maces2",
        "sword1" => "swords1",
        "sword2" => "swords2",
        "lifeflasks" => "lflasks",
        "manaflasks" => "mflasks",
        "timelost" => return None,
        other => other,
    };
    file(id)?.lines.iter().find(|l| l.en == line).map(|l| l.max).filter(|m| *m > 0.)
}

// ---------------------------------------------------------------- what the player picks

/// Which builder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModKind {
    #[default]
    Base,
    Tablet,
    Relic,
}

impl ModKind {
    pub const ALL: [ModKind; 3] = [ModKind::Base, ModKind::Tablet, ModKind::Relic];

    /// Name of the builder, in Pover's language.
    pub fn label(self) -> &'static str {
        match self {
            ModKind::Base => crate::tr!("Item bases"),
            ModKind::Tablet => crate::tr!("Tablets"),
            ModKind::Relic => crate::tr!("Relics"),
        }
    }

    /// Rarities to pick from (relics have none).
    pub fn rarities(self) -> &'static [Choice] {
        match self {
            ModKind::Relic => &[],
            _ => &RARITIES,
        }
    }
}

/// A fixed option with its search pattern in each client language.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Choice {
    pub id: &'static str,
    /// Group of the picker.
    pub group: &'static str,
    pub en: &'static str,
    pub pt: &'static str,
    pub pattern: &'static str,
    pub pt_pattern: &'static str,
}

impl Choice {
    pub fn name(&self, lang: Lang) -> &'static str {
        match lang {
            Lang::En => self.en,
            Lang::Pt => self.pt,
        }
    }

    pub fn pattern(&self, lang: Lang) -> &'static str {
        match lang {
            Lang::En => self.pattern,
            Lang::Pt => self.pt_pattern,
        }
    }
}

const fn c(
    id: &'static str,
    group: &'static str,
    en: &'static str,
    pt: &'static str,
    pattern: &'static str,
    pt_pattern: &'static str,
) -> Choice {
    Choice { id, group, en, pt, pattern, pt_pattern }
}

const RARITIES: [Choice; 3] = [
    c("rare", "Rarity", "Rare", "Raro", "y: r", "de: r"),
    c("magic", "Rarity", "Magic", "Mágico", "y: m", "de: m"),
    c("normal", "Rarity", "Normal", "Normal", "y: n", "de: n"),
];

/// Item classes of the base builder: the vendor ones plus those only found as drops. The pattern "s: xx" matches
/// "Item Class: Xx...".
pub const BASE_CLASSES: [Choice; 29] = [
    c("helmets", "Armour", "Helmets", "Elmos", "s: he", "m: el"),
    c("body", "Armour", "Body Armours", "Peitorais", "s: bod", "m: pei"),
    c("gloves", "Armour", "Gloves", "Luvas", "s: gl", "m: lu"),
    c("boots", "Armour", "Boots", "Botas", "s: boo", "m: bo"),
    // 1.0 split Shields into Tower Shields, Crest Shields and Targes: the pattern matches all of them and the old
    // class.
    c(
        "shields",
        "Off-hand",
        "Tower & Crest Shields, Targes",
        "Escudos (torre e brasão) e Tarjas",
        "s: (sh|tow|cre|targ)",
        "m: (esc|tarj)",
    ),
    c("bucklers", "Off-hand", "Bucklers", "Broquéis", "s: bu", "m: br"),
    c("foci", "Off-hand", "Foci", "Focos", "s: fo", "m: fo"),
    c("quivers", "Off-hand", "Quivers", "Aljavas", "s: qui", "m: al"),
    c("wands", "One-handed", "Wands", "Varinhas", "s: wa", "m: va"),
    c("sceptres", "One-handed", "Sceptres", "Cetros", "s: sc", "m: ce"),
    c("swords1", "One-handed", "One Hand Swords", "Espadas de Uma Mão", "s: one hand sw", "m: espadas de u"),
    c("maces1", "One-handed", "One Hand Maces", "Maças de Uma Mão", "s: one hand m", "m: ma.as de u"),
    c("spears", "One-handed", "Spears", "Lanças", "s: spe", "m: la"),
    c("daggers", "One-handed", "Daggers", "Adagas", "s: da", "m: ad"),
    c("bows", "Two-handed", "Bows", "Arcos", "s: bow", "m: arc"),
    c("crossbows", "Two-handed", "Crossbows", "Bestas", "s: cro", "m: be"),
    c("staves", "Two-handed", "Staves", "Cajados", "s: st", "m: ca"),
    c("qstaves", "Two-handed", "Quarterstaves", "Bastões", "s: qua", "m: ba"),
    c("swords2", "Two-handed", "Two Hand Swords", "Espadas de Duas Mãos", "s: two hand sw", "m: espadas de d"),
    c("maces2", "Two-handed", "Two Hand Maces", "Maças de Duas Mãos", "s: two hand m", "m: ma.as de d"),
    c("talismans", "Two-handed", "Talismans", "Talismãs", "s: tal", "m: tal"),
    c("traps", "Two-handed", "Traps", "Armadilhas", "s: tra", "m: arm"),
    c("amulets", "Jewellery", "Amulets", "Amuletos", "s: am", "m: am"),
    c("rings", "Jewellery", "Rings", "Anéis", "s: ri", "m: an"),
    c("belts", "Jewellery", "Belts", "Cintos", "s: be", "m: ci"),
    c("jewels", "Jewels & flasks", "Jewels", "Joias", "s: je", "m: jo"),
    c("lflasks", "Jewels & flasks", "Life Flasks", "Frascos de Vida", "s: life f", "m: frascos de v"),
    c("mflasks", "Jewels & flasks", "Mana Flasks", "Frascos de Mana", "s: mana f", "m: frascos de m"),
    c("charms", "Jewels & flasks", "Charms", "Patuás", "s: char", "m: patu"),
];

/// Groups of [`BASE_CLASSES`], in order.
pub const CLASS_GROUPS: [&str; 6] = ["Armour", "Off-hand", "One-handed", "Two-handed", "Jewellery", "Jewels & flasks"];

/// Armour attributes that split the bases of a class.
pub const ATTRS: [&str; 6] = ["str", "dex", "int", "str_dex", "str_int", "dex_int"];

/// Label of an armour attribute, in Pover's language.
pub fn attr_label(attr: &str) -> &'static str {
    match attr {
        "str" => crate::tr!("Strength"),
        "dex" => crate::tr!("Dexterity"),
        "int" => crate::tr!("Intelligence"),
        "str_dex" => crate::tr!("Str/Dex"),
        "str_int" => crate::tr!("Str/Int"),
        "dex_int" => crate::tr!("Dex/Int"),
        _ => "",
    }
}

pub fn base_class(id: &str) -> Option<&'static Choice> {
    BASE_CLASSES.iter().find(|c| c.id == id)
}

/// Short label of a tablet or relic type (the full name is long and repeated).
pub fn type_name(b: &RegexBase, lang: Lang) -> String {
    static WORDS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^Relíquia: |^Tábua (de |do |da )?| (Tablet|Relic)$").unwrap());
    let short = WORDS.replace_all(b.name(lang), "");
    let mut chars = short.chars();
    chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// What the player has chosen in one builder; kept with a saved search to open it again. Same fields as Guia do
/// Exilado's selection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ModSelection {
    pub kind: ModKind,
    /// Item class of the base builder.
    pub cls: String,
    /// Chosen tablet or relic types, or item bases (English names).
    pub bases: Vec<String>,
    /// Armour attribute filter of the base list ("" = all).
    pub attr: String,
    pub rarity: Vec<String>,
    /// Chosen stat lines and the minimum of each (0 = any value).
    pub mods: BTreeMap<String, u32>,
    pub mode: ModMode,
    /// Minimum uses remaining (tablets) or item level (bases); 0 = off.
    pub min_uses: u32,
    pub min_item_level: u32,
}

impl Default for ModSelection {
    fn default() -> Self {
        Self::new(ModKind::Base, "rings")
    }
}

impl ModSelection {
    pub fn new(kind: ModKind, cls: &str) -> Self {
        Self {
            kind,
            cls: cls.into(),
            bases: Vec::new(),
            attr: String::new(),
            rarity: Vec::new(),
            mods: BTreeMap::new(),
            mode: ModMode::Any,
            min_uses: 0,
            min_item_level: 0,
        }
    }

    /// Id of the data file.
    pub fn file_id(&self) -> &str {
        match self.kind {
            ModKind::Base => &self.cls,
            ModKind::Tablet => "tablet",
            ModKind::Relic => "relic",
        }
    }

    pub fn file(&self) -> Option<&'static ModFile> {
        file(self.file_id())
    }

    /// Something chosen.
    pub fn has_selection(&self) -> bool {
        !self.bases.is_empty()
            || !self.rarity.is_empty()
            || !self.mods.is_empty()
            || self.min_uses > 0
            || self.min_item_level > 0
            || !self.attr.is_empty()
    }

    /// Armour classes split their bases by attribute: the ones used, in order, with their labels.
    pub fn attrs(&self) -> Vec<(&'static str, &'static str)> {
        let Some(f) = self.file().filter(|_| self.kind == ModKind::Base) else { return Vec::new() };
        ATTRS.into_iter().filter(|a| f.data.bases.iter().any(|b| b.sub == *a)).map(|a| (a, attr_label(a))).collect()
    }

    /// The bases or types the list shows: of the attribute, and with `query` in the name.
    pub fn base_list(&self, query: &str, lang: Lang) -> Vec<&'static RegexBase> {
        let q = query.trim().to_lowercase();
        let Some(f) = self.file() else { return Vec::new() };
        f.data
            .bases
            .iter()
            .filter(|b| self.attr.is_empty() || b.sub == self.attr)
            .filter(|b| q.is_empty() || b.name(lang).to_lowercase().contains(&q))
            .collect()
    }

    /// The chosen bases or types, in file order.
    pub fn chosen_bases(&self) -> Vec<&'static RegexBase> {
        let Some(f) = self.file() else { return Vec::new() };
        f.data.bases.iter().filter(|b| self.bases.contains(&b.en)).collect()
    }

    /// Only the stats the chosen types, bases or attribute can have.
    pub fn possible(&self) -> Vec<&'static StatLine> {
        let Some(f) = self.file() else { return Vec::new() };
        let mut subs: Vec<&str> =
            self.chosen_bases().into_iter().map(|b| b.sub.as_str()).filter(|s| !s.is_empty()).collect();
        if subs.is_empty() && !self.attr.is_empty() {
            subs.push(&self.attr);
        }
        f.lines
            .iter()
            .filter(|l| subs.is_empty() || l.subs.is_empty() || l.subs.iter().any(|s| subs.contains(&s.as_str())))
            .collect()
    }

    /// Prefixes then suffixes that match `query`, sorted by name.
    pub fn groups(&self, query: &str, lang: Lang) -> Vec<(u8, Vec<&'static StatLine>)> {
        let q = query.trim().to_lowercase();
        let mut list: Vec<&StatLine> = self
            .possible()
            .into_iter()
            .filter(|l| q.is_empty() || l.en.to_lowercase().contains(&q) || l.pt.to_lowercase().contains(&q))
            .collect();
        list.sort_by_cached_key(|l| l.text(lang).to_lowercase());
        [PREFIX, SUFFIX]
            .into_iter()
            .map(|g| (g, list.iter().filter(|l| l.generation == g).copied().collect::<Vec<_>>()))
            .filter(|(_, l)| !l.is_empty())
            .collect()
    }

    /// The picked stats the chosen bases can have, in file order.
    pub fn picked(&self) -> Vec<&'static StatLine> {
        self.possible().into_iter().filter(|l| self.mods.contains_key(&l.key)).collect()
    }

    /// "One prefix and one suffix" with only one side picked: no search, the player must pick the other side.
    pub fn need_both(&self) -> bool {
        let picked = self.picked();
        self.mode == ModMode::Affix
            && !picked.is_empty()
            && !(picked.iter().any(|l| l.generation == PREFIX) && picked.iter().any(|l| l.generation == SUFFIX))
    }

    pub fn toggle_base(&mut self, en: &str) {
        toggle(&mut self.bases, en);
    }

    pub fn toggle_rarity(&mut self, id: &str) {
        toggle(&mut self.rarity, id);
    }

    pub fn set_attr(&mut self, attr: &str) {
        self.attr = attr.into();
        self.bases.clear();
    }

    pub fn toggle_mod(&mut self, key: &str) {
        if self.mods.remove(key).is_none() {
            self.mods.insert(key.into(), 0);
        }
    }

    /// Every modifier of the group is checked.
    pub fn group_on(&self, list: &[&StatLine]) -> bool {
        !list.is_empty() && list.iter().all(|l| self.mods.contains_key(&l.key))
    }

    /// "All" / "None" for a prefix or suffix group (keeps the minimums already typed).
    pub fn toggle_group(&mut self, list: &[&StatLine]) {
        if self.group_on(list) {
            for l in list {
                self.mods.remove(&l.key);
            }
        } else {
            for l in list {
                self.mods.entry(l.key.clone()).or_insert(0);
            }
        }
    }

    /// The search for the game.
    pub fn search(&self, lang: Lang) -> ModSearch {
        let Some(f) = self.file() else { return ModSearch::default() };
        let tokens = f.tokens(lang);
        let mut required: Vec<String> = Vec::new();
        let bases = self.chosen_bases();
        if !bases.is_empty() {
            required.push(bases.iter().map(|b| tokens.base(&b.en)).collect::<Vec<_>>().join("|"));
            // A base whose name holds a picked one ("Runeforged Lizardscale Boots") would light up too: its extra
            // word is left out ("!runeforged"), unless a picked base has that word.
            required.extend(exclude_words(&held_words(&f.data.bases, &bases, lang)));
        }
        // A base token is only unique inside its class ("gold" is also in other items), so the class always goes
        // along.
        if self.kind == ModKind::Base
            && let Some(cls) = base_class(&self.cls)
        {
            required.push(cls.pattern(lang).into());
        }
        let rarities = self.kind.rarities().iter().filter(|r| self.rarity.iter().any(|x| x == r.id));
        required.push(rarities.map(|r| r.pattern(lang)).collect::<Vec<_>>().join("|"));
        if self.kind == ModKind::Tablet && self.min_uses > 0 {
            let n = number_at_least(self.min_uses);
            required.push(if lang == Lang::Pt { format!("restam {n} util") } else { format!("{n} uses rem") });
        }
        if self.kind == ModKind::Base && self.min_item_level > 0 {
            let head = if lang == Lang::Pt { "do item: " } else { "m level: " };
            required.push(format!("{head}{}", number_at_least(self.min_item_level)));
        }
        let picked: Vec<Picked> = self
            .picked()
            .iter()
            .map(|l| Picked { key: l.key.clone(), generation: l.generation, min: self.mods[&l.key] })
            .collect();
        // "One of each" needs both sides: with only one, the search would be a plain "any of these".
        if self.need_both() {
            return ModSearch::default();
        }
        // A class alone (nothing chosen) is not worth a search.
        let something = !picked.is_empty()
            || !bases.is_empty()
            || !self.rarity.is_empty()
            || self.min_uses > 0
            || self.min_item_level > 0;
        if !something {
            return ModSearch::default();
        }
        build_mod_search(&required, &picked, self.mode, tokens)
    }

    /// Each piece of the search beside what it stands for: a picked base or type, then each picked modifier (with
    /// its minimum), so a short piece like "ze i" can be checked.
    pub fn pieces(&self, lang: Lang) -> Vec<(String, String)> {
        let Some(f) = self.file() else { return Vec::new() };
        let tokens = f.tokens(lang);
        let bases = self.chosen_bases().into_iter().map(|b| {
            let what = if self.kind == ModKind::Base { b.name(lang).to_string() } else { type_name(b, lang) };
            (tokens.base(&b.en), what)
        });
        let mods =
            self.picked().into_iter().map(|l| (tokens.term(&l.key, self.mods[&l.key]), l.text(lang).to_string()));
        bases.chain(mods).filter(|(t, _)| !t.is_empty()).collect()
    }

    /// Name for a saved search: the bases or types, then the first modifier in a few words.
    pub fn suggested_name(&self, lang: Lang) -> String {
        let mut head: Vec<String> = self
            .chosen_bases()
            .iter()
            .map(|b| if self.kind == ModKind::Base { b.name(lang).to_string() } else { type_name(b, lang) })
            .collect();
        if head.is_empty()
            && self.kind == ModKind::Base
            && let Some(cls) = base_class(&self.cls)
        {
            head.push(cls.name(lang).into());
        }
        // Two bases of one kind share their last word: "Lizardscale + Serpentscale Boots".
        if self.kind == ModKind::Base
            && let [a, b] = head.as_slice()
            && let (Some((a_head, a_last)), Some((b_head, b_last))) = (a.rsplit_once(' '), b.rsplit_once(' '))
            && a_last == b_last
        {
            head = vec![format!("{a_head} + {b_head} {a_last}")];
        }
        let mods: Vec<String> = self.picked().iter().map(|l| short_mod(l.text(lang))).collect();
        // Short enough for the name field: two type names (one long base name), and the first modifier.
        let keep = if self.kind == ModKind::Base { 1 } else { 2 };
        let short = |l: &[String], keep: usize, sep: &str| {
            if l.len() > keep {
                format!("{} {}", l[..keep].join(sep), crate::tr!("+ {} more", l.len() - keep))
            } else {
                l.join(sep)
            }
        };
        let name = [short(&head, keep, ", "), short(&mods, 1, " + ")]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" — ");
        // Long names end on a whole word, with an ellipsis.
        let name = if name.chars().count() > 60 {
            let cut: String = name.chars().take(59).collect();
            let cut =
                cut.rsplit_once(' ').map_or(cut.as_str(), |(head, _)| head).trim_end_matches([' ', ',', '—', '+']);
            format!("{cut}…")
        } else {
            name
        };
        if name.is_empty() { self.kind.label().into() } else { name }
    }
}

/// A ready-made tablet search: a type and the modifiers farming guides ask for on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TabletPreset {
    pub id: &'static str,
    /// The tablet type (English name); `None`: any type.
    pub base: Option<&'static str>,
    pub mode: ModMode,
    /// Modifiers with the minimum the guide asks for (0 = any value).
    pub mods: &'static [(&'static str, u32)],
}

/// Only from guides written for 1.0 (December 2026): Maxroll's tablet farming (every type below but "more Abysses")
/// and Delirium boss rush, games.gg's Irradiated tablet farm, vtomes' tier list, GuidesFactory's Delirium splinter
/// farm and aoeah's Abyss modifier priority. Overseer has none: no 1.0 guide names modifiers for it.
pub const TABLET_PRESETS: [TabletPreset; 10] = [
    TabletPreset {
        id: "irradiated",
        base: Some("Irradiated Tablet"),
        mode: ModMode::All,
        mods: &[
            ("#% increased Quantity of Waystones found in Map", 0),
            ("Monsters have #% increased Effectiveness", 0),
        ],
    },
    TabletPreset {
        id: "abyss",
        base: Some("Abyss Tablet"),
        mode: ModMode::Any,
        mods: &[
            ("#% increased chance for Abyssal monsters in Map to have Abyssal Modifiers", 0),
            ("Map contains # additional Abysses", 0),
            ("Map has #% chance to contain four additional Abysses", 0),
        ],
    },
    TabletPreset {
        id: "abyss-depths",
        base: Some("Abyss Tablet"),
        mode: ModMode::Any,
        mods: &[
            ("Abysses in Map have #% increased chance to lead to an Abyssal Depths", 0),
            ("Abyssal Monsters have #% increased Effectiveness for each closed Pit, up to #%", 0),
        ],
    },
    TabletPreset {
        id: "breach",
        base: Some("Breach Tablet"),
        mode: ModMode::Any,
        mods: &[("Unstable Breaches in Map spawn # additional Rare Monsters when Stabilised", 0)],
    },
    // The guide takes "increased Mirror Shards" in place of the Unique Bosses too.
    TabletPreset {
        id: "delirium-bosses",
        base: Some("Delirium Tablet"),
        mode: ModMode::All,
        mods: &[
            ("Delirium Encounters in Map are #% more likely to spawn Unique Bosses", 20),
            ("#% increased Stack size of Simulacrum Splinters found in Map", 20),
        ],
    },
    TabletPreset {
        id: "delirium-mirrors",
        base: Some("Delirium Tablet"),
        mode: ModMode::All,
        mods: &[
            ("Delirium Fog in Map spawns #% increased Fracturing Mirrors", 0),
            ("#% increased Stack size of Simulacrum Splinters found in Map", 0),
        ],
    },
    TabletPreset {
        id: "ritual",
        base: Some("Ritual Tablet"),
        mode: ModMode::Any,
        mods: &[("Ritual Altars in Map allow rerolling Favours # additional times", 0)],
    },
    TabletPreset {
        id: "expedition",
        base: Some("Expedition Tablet"),
        mode: ModMode::Any,
        mods: &[("Expeditions have +#% Surpassing chance to contain an additional Verisium Remnant", 0)],
    },
    TabletPreset {
        id: "temple",
        base: Some("Temple Tablet"),
        mode: ModMode::Any,
        mods: &[("#% chance to gain an additional Crystal from Vaal Beacons in Map", 0)],
    },
    TabletPreset {
        id: "any",
        base: None,
        mode: ModMode::Any,
        mods: &[("Map has # additional random Modifiers", 0), ("Map is inhabited by # additional Rogue Exiles", 0)],
    },
];

impl TabletPreset {
    /// Name of its button, in Pover's language.
    pub fn label(&self) -> &'static str {
        match self.id {
            "irradiated" => crate::tr!("Irradiated: Waystones and Effectiveness"),
            "abyss" => crate::tr!("Abyss: more Abysses"),
            "abyss-depths" => crate::tr!("Abyss: Depths and Pits"),
            "breach" => crate::tr!("Breach: extra Rares"),
            "delirium-bosses" => crate::tr!("Delirium: bosses and Splinters"),
            "delirium-mirrors" => crate::tr!("Delirium: mirrors and Splinters"),
            "ritual" => crate::tr!("Ritual: Favour rerolls"),
            "expedition" => crate::tr!("Expedition: extra Remnants"),
            "temple" => crate::tr!("Temple: extra Crystals"),
            _ => crate::tr!("Any type: extra modifier or Exile"),
        }
    }

    /// Its type and modifiers put in the builder; the rarity and the uses left already picked stay.
    pub fn apply(&self, old: &ModSelection) -> ModSelection {
        ModSelection {
            bases: self.base.iter().map(|b| b.to_string()).collect(),
            mods: self.mods.iter().map(|(k, min)| (k.to_string(), *min)).collect(),
            mode: self.mode,
            rarity: old.rarity.clone(),
            min_uses: old.min_uses,
            ..ModSelection::new(ModKind::Tablet, &old.cls)
        }
    }

    /// The builder holds this preset (minimums, rarity and uses left aside).
    pub fn is_on(&self, sel: &ModSelection) -> bool {
        sel.mode == self.mode
            && sel.bases.iter().map(String::as_str).eq(self.base)
            && sel.mods.len() == self.mods.len()
            && self.mods.iter().all(|(k, _)| sel.mods.contains_key(*k))
    }
}

fn toggle(list: &mut Vec<String>, id: &str) {
    match list.iter().position(|x| x == id) {
        Some(i) => {
            list.remove(i);
        }
        None => list.push(id.into()),
    }
}

/// A modifier in a few words for a name: "#% increased Rarity of Items found in Map" -> "Rarity of Items".
fn short_mod(text: &str) -> String {
    const SKIP: [&str; 16] = [
        "to",
        "increased",
        "reduced",
        "more",
        "less",
        "additional",
        "de",
        "a",
        "à",
        "ao",
        "às",
        "aos",
        "aumento",
        "aumentado",
        "mais",
        "menos",
    ];
    let words: Vec<&str> = text
        .split_whitespace()
        .skip_while(|w| !w.chars().any(char::is_alphabetic) || SKIP.contains(&w.to_lowercase().as_str()))
        .take(3)
        .collect();
    let words = match words.last() {
        // Don't end on a joining word ("Rarity of").
        Some(w) if words.len() > 1 && w.chars().count() <= 3 && w.chars().all(char::is_lowercase) => {
            &words[..words.len() - 1]
        }
        _ => &words[..],
    };
    if words.is_empty() { text.to_string() } else { words.join(" ") }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LANGS: [Lang; 2] = [Lang::En, Lang::Pt];

    #[test]
    fn vendor_types_find_their_highest_roll() {
        // Every Vendor type but Time-Lost jewels has base data, so most of its modifiers get an "up to".
        let catalog = crate::item_search::catalog();
        for t in &catalog.types {
            let known = t.mods.iter().filter(|m| highest_roll(&t.id, &m.text).is_some()).count();
            if t.id == "timelost" {
                assert_eq!(known, 0);
            } else {
                assert!(known > 0, "{}: no highest roll", t.id);
            }
        }
        assert!(highest_roll("boots", "#% increased Movement Speed").is_some_and(|m| m >= 25.));
    }

    /// Does the term, read like the game does (any case), find the text?
    fn matches(term: &str, text: &str) -> bool {
        thread_local! {
            static SEEN: std::cell::RefCell<HashMap<String, Regex>> = Default::default();
        }
        SEEN.with_borrow_mut(|seen| {
            seen.entry(term.to_string())
                .or_insert_with(|| {
                    Regex::new(&format!("(?i){term}")).unwrap_or_else(|e| panic!("bad term {term}: {e}"))
                })
                .is_match(text)
        })
    }

    /// A stat line as on an item.
    fn filled(line: &str, n: &str) -> String {
        line.replace('#', n)
    }

    #[test]
    fn numbers_at_least() {
        assert_eq!(number_at_least(45), r"(4[5-9]|[5-9]\d|\d{3,})");
        assert_eq!(number_at_least(0), r"\d+");
        assert_eq!(number_at_least(1), r"([1-9]|\d{2,})");
        assert_eq!(number_at_least(9), r"(9|\d{2,})");
        assert_eq!(number_at_least(10), r"([1-9]\d|\d{3,})");
        assert_eq!(number_at_least(75), r"(7[5-9]|[89]\d|\d{3,})");
        assert_eq!(number_at_least(80), r"([89]\d|\d{3,})");
        assert_eq!(number_at_least(99), r"(99|\d{3,})");
        assert_eq!(number_at_least(100), r"([1-9]\d{2}|\d{4,})");
        assert_eq!(number_at_least(250_000), number_at_least(99_999));
        for n in [1, 7, 10, 45, 75, 80, 99, 100, 109, 180, 250, 300, 800, 999, 1000, 1200, 4321] {
            let re = Regex::new(&format!("^{}$", number_at_least(n))).unwrap();
            for v in (0..2000).chain([9999, 10_000, 123_456]) {
                assert_eq!(re.is_match(&v.to_string()), v >= n, "{v} against ≥ {n}");
            }
        }
    }

    #[test]
    fn every_file_reads() {
        for id in file_ids() {
            let f = file(id).unwrap_or_else(|| panic!("{id} does not read"));
            assert!(!f.data.bases.is_empty() && !f.lines.is_empty(), "{id}");
        }
        for c in BASE_CLASSES {
            assert!(file(c.id).is_some(), "no data for {}", c.id);
        }
        assert!(file("nope").is_none());
    }

    #[test]
    fn hybrids_become_their_lines() {
        let f = file("body").unwrap();
        let armour: Vec<&StatLine> = f.lines.iter().filter(|l| l.key == "#% increased Armour").collect();
        assert_eq!(armour.len(), 1, "one line however many hybrids carry it");
        let life = f.lines.iter().find(|l| l.key == "+# to maximum Life").unwrap();
        assert!(life.has_min());
        // The tablet singular is kept as another wording.
        let t = file("tablet").unwrap();
        let shrines = t.lines.iter().find(|l| l.key == "Map contains # additional Shrines").unwrap();
        assert_eq!(shrines.alt[0].en, "Map contains an additional Shrine");
    }

    /// Each stat's term finds its own line and no line of another stat, in every file and both languages.
    #[test]
    fn terms_hit_only_their_own_stat() {
        for id in file_ids() {
            let f = file(id).unwrap();
            for lang in LANGS {
                let tokens = f.tokens(lang);
                let wordings = |l: &StatLine| -> Vec<String> {
                    std::iter::once(l.text(lang).to_string()).chain(l.alt.iter().map(|a| a.get(lang).into())).collect()
                };
                for l in &f.lines {
                    let term = tokens.term(&l.key, 0);
                    assert!(!term.is_empty(), "{id} {lang:?}: no term for {}", l.key);
                    for w in wordings(l) {
                        for n in ["7", "12", "150"] {
                            let text = filled(&w, n);
                            assert!(matches(&term, &text), "{id} {lang:?}: {term} misses {text}");
                        }
                    }
                    // Nor the other lines these items show: the implicit, the affix names of a magic item.
                    // (Some lists repeat a stat's own line there.)
                    let own: Vec<String> = wordings(l).iter().map(|w| clean(w)).collect();
                    for text in f.data.extra.get(lang).iter().filter(|t| !own.contains(&clean(t))) {
                        let text = filled(text, "7");
                        assert!(!matches(&term, &text), "{id} {lang:?}: {term} ({}) also hits {text}", l.key);
                    }
                    for other in f.lines.iter().filter(|o| o.key != l.key) {
                        for w in wordings(other) {
                            let text = filled(&w, "7");
                            assert!(!matches(&term, &text), "{id} {lang:?}: {term} ({}) also hits {text}", l.key);
                        }
                    }
                }
            }
        }
    }

    /// Each base token finds its own name and no other base of the file, but those whose name holds it
    /// ("Rusted Cuirass" is inside "Runeforged Rusted Cuirass"), which no piece of the name can tell apart.
    #[test]
    fn base_tokens_hit_only_their_base() {
        for id in file_ids() {
            let f = file(id).unwrap();
            for lang in LANGS {
                let tokens = f.tokens(lang);
                for b in &f.data.bases {
                    let term = tokens.base(&b.en);
                    assert!(matches(&term, b.name(lang)), "{id} {lang:?}: {term} misses {}", b.name(lang));
                    let own = b.name(lang).to_lowercase();
                    for o in f.data.bases.iter().filter(|o| o.en != b.en) {
                        let name = o.name(lang);
                        if name.to_lowercase().contains(&own) {
                            continue;
                        }
                        assert!(!matches(&term, name), "{id} {lang:?}: {term} ({}) also hits {name}", b.en);
                    }
                }
            }
        }
    }

    /// Picking "Lizardscale Boots" leaves its Runeforged and Runemastered bases out; a picked one stays in.
    #[test]
    fn held_bases_are_left_out() {
        let f = file("boots").unwrap();
        let find = |en: &str| f.data.bases.iter().find(|b| b.en == en).unwrap();
        let plain = find("Lizardscale Boots");
        assert_eq!(held_words(&f.data.bases, &[plain], Lang::En), ["runeforged", "runemastered"]);
        let words = held_words(&f.data.bases, &[plain], Lang::En);
        assert_eq!(exclude_words(&words).as_deref(), Some("!rune(forged|mastered)"));
        assert_eq!(exclude_words(&words[..1]).as_deref(), Some("!runeforged"));
        assert_eq!(held_words(&f.data.bases, &[plain], Lang::Pt), ["runiforj", "runimor"]);
        let rune = find("Runeforged Lizardscale Boots");
        assert_eq!(held_words(&f.data.bases, &[plain, rune], Lang::En), ["runemastered"]);
    }

    #[test]
    fn tablet_and_relic_tokens_keep_the_kind_word() {
        for (id, en, pt) in [("tablet", "tab", "bua"), ("relic", "rel", "quia")] {
            let f = file(id).unwrap();
            for b in &f.data.bases {
                assert!(f.tokens(Lang::En).base(&b.en).contains(en), "{}", b.en);
                assert!(f.tokens(Lang::Pt).base(&b.en).contains(pt), "{}", b.pt);
            }
        }
    }

    /// With a minimum, the term finds values at or above it and not below.
    #[test]
    fn minimums_split_the_values() {
        for id in file_ids() {
            let f = file(id).unwrap();
            for lang in LANGS {
                let tokens = f.tokens(lang);
                for l in f.lines.iter().filter(|l| l.has_min()) {
                    let line = l.text(lang);
                    // The Portuguese line can have a second number; then the minimum goes on the "#%".
                    let Some(at) = value_slot(&line.chars().collect::<Vec<_>>()) else { continue };
                    let fill = |v: &str| {
                        let mut chars: Vec<char> = line.chars().collect();
                        chars.splice(at..=at, v.chars());
                        chars.into_iter().collect::<String>().replace('#', "1")
                    };
                    for min in [2, 10, 45] {
                        let term = tokens.term(&l.key, min);
                        let at = |v: u32| matches(&term, &fill(&v.to_string()));
                        assert!(at(min) && at(min + 1) && at(min * 10), "{id} {lang:?}: {term} misses ≥ {min}");
                        assert!(!at(min - 1) && !at(1), "{id} {lang:?}: {term} takes < {min}");
                        if l.dec {
                            assert!(matches(&term, &fill(&format!("{min}.5"))), "{id} {lang:?}: {term}");
                            assert!(!matches(&term, &fill(&format!("1.{min}"))), "{id} {lang:?}: {term} takes 1.{min}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn affix_mode_with_one_side_has_no_search() {
        let mut sel = ModSelection::new(ModKind::Base, "boots");
        sel.mode = ModMode::Affix;
        sel.toggle_mod("+# to maximum Life");
        sel.toggle_mod("#% increased Movement Speed");
        let life = file("boots").unwrap().lines.iter().find(|l| l.key == "+# to maximum Life").unwrap();
        assert_eq!(life.generation, PREFIX);
        let speed = file("boots").unwrap().lines.iter().find(|l| l.key == "#% increased Movement Speed").unwrap();
        assert_eq!(speed.generation, PREFIX, "both prefixes");
        assert!(sel.need_both());
        assert_eq!(sel.search(Lang::En), ModSearch::default());
        // A suffix makes it whole: one term per side.
        sel.toggle_mod("+#% to Fire Resistance");
        assert!(!sel.need_both());
        let s = sel.search(Lang::En);
        assert_eq!(s.text.matches('"').count(), 6, "class, prefixes, suffixes: {}", s.text);
    }

    #[test]
    fn class_patterns_find_only_their_class() {
        let lines = |cls: &str| format!("Item Class: {cls}");
        let finds = |id: &str, cls: &str| {
            let re = regex::RegexBuilder::new(base_class(id).unwrap().pattern(Lang::En)).case_insensitive(true).build();
            re.unwrap().is_match(&lines(cls))
        };
        for cls in ["Shields", "Tower Shields", "Crest Shields", "Targes"] {
            assert!(finds("shields", cls), "{cls}");
            assert!(!finds("crossbows", cls) && !finds("talismans", cls), "{cls}");
        }
        assert!(finds("crossbows", "Crossbows") && finds("talismans", "Talismans"));
        assert!(!finds("shields", "Bucklers") && !finds("shields", "Crossbows") && !finds("shields", "Talismans"));
    }

    #[test]
    fn two_bases_share_their_kind_in_the_name() {
        let mut sel = ModSelection::new(ModKind::Base, "boots");
        sel.toggle_base("Lizardscale Boots");
        sel.toggle_base("Serpentscale Boots");
        sel.toggle_mod("+#% to Fire Resistance");
        sel.toggle_mod("+#% to Cold Resistance");
        let name = sel.suggested_name(Lang::En);
        assert!(name.starts_with("Lizardscale + Serpentscale Boots — "), "{name}");
        assert!(!name.ends_with('…'), "{name}");
    }

    #[test]
    fn builds_the_search() {
        let mut sel = ModSelection::new(ModKind::Base, "rings");
        // A class alone is not worth a search.
        assert!(sel.search(Lang::En).is_empty());
        sel.toggle_rarity("rare");
        assert_eq!(sel.search(Lang::En).text, r#""s: ri" "y: r""#);
        sel.toggle_base("Gold Ring");
        sel.min_item_level = 75;
        let s = sel.search(Lang::En);
        let ring = file("rings").unwrap().tokens(Lang::En).base("Gold Ring");
        assert_eq!(s.text, format!(r#""{ring}" "s: ri" "y: r" "m level: {}""#, number_at_least(75)));
        assert_eq!(number_at_least(75), r"(7[5-9]|[89]\d|\d{3,})");
        sel.toggle_mod("+# to maximum Life");
        sel.mods.insert("+# to maximum Life".into(), 60);
        sel.toggle_mod("+#% to Fire Resistance");
        let any = sel.search(Lang::En);
        assert_eq!(any.text.matches('"').count(), 10);
        assert!(any.text.ends_with('"') && any.text.contains('|'));
        sel.mode = ModMode::All;
        assert_eq!(sel.search(Lang::En).text.matches('"').count(), 12);
        // Portuguese client: its own patterns.
        let pt = sel.search(Lang::Pt).text;
        assert!(pt.contains(r#""m: an""#) && pt.contains(r#""de: r""#) && pt.contains("do item: "), "{pt}");
        assert_eq!(sel.suggested_name(Lang::En), "Gold Ring — Fire Resistance + 1 more");
        assert_eq!(short_mod("#% increased Rarity of Items found in Map"), "Rarity of Items");
        assert_eq!(short_mod("+# to maximum Life"), "maximum Life");
    }

    #[test]
    fn tablets_and_relics() {
        let mut sel = ModSelection::new(ModKind::Tablet, "rings");
        sel.min_uses = 5;
        let s = sel.search(Lang::En);
        assert_eq!(s.text, r#""([5-9]|\d{2,}) uses rem""#);
        assert!(matches(r"([5-9]|\d{2,}) uses rem", "12 uses remaining"));
        assert_eq!(sel.search(Lang::Pt).text, r#""restam ([5-9]|\d{2,}) util""#);
        sel.toggle_base("Breach Tablet");
        assert_eq!(sel.suggested_name(Lang::En), "Breach");
        let t = &file("tablet").unwrap().data.bases;
        assert_eq!(type_name(&t[0], Lang::En), "Abyss");
        assert_eq!(type_name(&t[0], Lang::Pt), "Abismo");
        let relic = ModSelection::new(ModKind::Relic, "rings");
        assert!(ModKind::Relic.rarities().is_empty());
        assert_eq!(type_name(&file("relic").unwrap().data.bases[0], Lang::Pt), "Ânfora");
        assert_eq!(relic.suggested_name(Lang::En), "Relics");
    }

    #[test]
    fn tablet_presets_find_their_tablets() {
        let mut old = ModSelection::new(ModKind::Tablet, "rings");
        old.toggle_rarity("rare");
        old.min_uses = 5;
        old.toggle_mod("#% increased Pack Size in Map");
        for p in TABLET_PRESETS {
            let sel = p.apply(&old);
            // Every modifier exists and can be on the type.
            assert_eq!(sel.picked().len(), p.mods.len(), "{}", p.id);
            assert_eq!(sel.chosen_bases().len(), usize::from(p.base.is_some()), "{}", p.id);
            assert_eq!((sel.rarity.as_slice(), sel.min_uses), (["rare".to_string()].as_slice(), 5), "{}", p.id);
            assert!(!p.label().is_empty());
            for lang in LANGS {
                let s = sel.search(lang);
                assert!(!s.is_empty() && !s.over, "{} {lang:?}: {}", p.id, s.text);
            }
            let on: Vec<&str> = TABLET_PRESETS.iter().filter(|x| x.is_on(&sel)).map(|x| x.id).collect();
            assert_eq!(on, [p.id]);
        }
        assert!(TABLET_PRESETS.iter().all(|p| !p.is_on(&old)));
        // The boss rush takes 20% and up of both.
        let bosses = TABLET_PRESETS.iter().find(|p| p.id == "delirium-bosses").unwrap();
        for (key, min) in bosses.mods {
            let term = file("tablet").unwrap().tokens(Lang::En).term(key, *min);
            assert!(matches(&term, &filled(key, "20")) && !matches(&term, &filled(key, "19")), "{term}");
        }
        // "Challenger's" (Effectiveness) holds "all": the piece for Favour rerolls must not be that.
        let ritual = TABLET_PRESETS.iter().find(|p| p.id == "ritual").unwrap();
        let term = file("tablet").unwrap().tokens(Lang::En).term(ritual.mods[0].0, 0);
        assert!(!matches(&term, "Challenger's Ritual Tablet"), "{term}");
        // One reroll is worded apart.
        assert!(matches(&term, "Ritual Altars in Map allow rerolling Favours an additional time"), "{term}");
        assert!(matches(&term, "Ritual Altars in Map allow rerolling Favours 3 additional times"), "{term}");
    }

    #[test]
    fn picks_filter_by_type_and_attribute() {
        let mut sel = ModSelection::new(ModKind::Relic, "rings");
        let every = sel.possible().len();
        sel.toggle_base("Coffer Relic");
        assert!(sel.possible().len() < every);
        assert!(sel.possible().iter().all(|l| l.subs.is_empty() || l.subs.iter().any(|s| s == "coffer")));
        let mut helm = ModSelection::new(ModKind::Base, "helmets");
        assert_eq!(helm.attrs().len(), 6);
        helm.set_attr("int");
        assert!(helm.base_list("", Lang::En).iter().all(|b| b.sub == "int"));
        assert!(!helm.possible().iter().any(|l| l.key == "+# to Strength"));
        let groups = helm.groups("", Lang::En);
        assert_eq!(groups.iter().map(|g| g.0).collect::<Vec<_>>(), [PREFIX, SUFFIX]);
        let prefixes = groups[0].1.clone();
        helm.toggle_group(&prefixes);
        assert!(helm.group_on(&prefixes));
        helm.toggle_group(&prefixes);
        assert!(helm.mods.is_empty());
        assert!(ModSelection::new(ModKind::Base, "rings").attrs().is_empty());
    }

    #[test]
    fn selection_reads_guia_fields() {
        let text = r##"{"kind":"tablet","cls":"rings","bases":["Abyss Tablet"],"attr":"","rarity":["rare"],
            "mods":{"#% increased Pack Size in Map":3},"mode":"affix","minUses":2,"minItemLevel":0}"##;
        let sel: ModSelection = serde_json::from_str(text).unwrap();
        assert_eq!((sel.kind, sel.mode, sel.min_uses), (ModKind::Tablet, ModMode::Affix, 2));
        assert_eq!(sel.mods["#% increased Pack Size in Map"], 3);
        let back: ModSelection = serde_json::from_str(&serde_json::to_string(&sel).unwrap()).unwrap();
        assert_eq!(back, sel);
    }
}
