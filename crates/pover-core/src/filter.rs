//! Loot filters: the `.filter` files the game reads from `Documents\My Games\Path of Exile 2`.
//!
//! A filter is read without losing anything (comments, blank lines, spacing, line endings), so writing it back gives
//! the same text except in the blocks the player changed. NeverSink's filters (the ones FilterBlade makes) tag each
//! block in its header comment (`Show # %H6 $type->currency->splinter $tier->t1 !fragments_splinter1`): blocks with
//! the same `$type` make a tier list, one tier per `$tier`. The player's edits are kept apart as a list of
//! [`Change`]s, by those tags, so they apply again to a newer copy of the same filter.
//!
//! [`Filter::check`] tells what the filter does with an item copied in game: the block that decides, the item's
//! look, and the blocks before it that may match too but hang on something a copied item doesn't tell (its size,
//! its drop level...).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::item::{ModKind, ParsedItem};

/// First line of a filter the game downloaded from the player's account (FilterBlade's "Save & Sync").
const ONLINE_MARK: &str = "#Online Item Filter";

/// The details the game writes above a downloaded filter (`#name:...`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OnlineHeader {
    pub name: String,
    pub realm: String,
    /// The filter's own version (NeverSink's: "0.10.4.2026.251.13").
    pub filter_version: String,
    /// ISO 8601.
    pub last_update: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Filter {
    pub parts: Vec<Part>,
    pub online: Option<OnlineHeader>,
    /// Most lines end with CR LF, so the lines Pover writes do too (each line read keeps its own ending).
    crlf: bool,
    bom: bool,
    /// The text ended with a line break.
    trailing: bool,
}

/// A piece of the filter: a line outside any block (a comment, a blank line), or a block.
#[derive(Debug, Clone, PartialEq)]
pub enum Part {
    Text(String),
    Block(Block),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Visibility {
    Show,
    Hide,
    /// Ruthless filters only: a small label.
    Minimal,
}

impl Visibility {
    fn word(self) -> &'static str {
        match self {
            Visibility::Show => "Show",
            Visibility::Hide => "Hide",
            Visibility::Minimal => "Minimal",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    pub visibility: Visibility,
    /// The header's comment (after `#`), trimmed.
    pub comment: String,
    pub tags: Tags,
    pub lines: Vec<Line>,
    /// The header as read; `None` once changed (written anew).
    header: Option<String>,
}

impl Block {
    /// The header as Pover writes it.
    fn new_header(&self) -> String {
        if self.comment.is_empty() {
            self.visibility.word().to_string()
        } else {
            format!("{} # {}", self.visibility.word(), self.comment)
        }
    }
}

/// NeverSink's tags, from a block's header comment.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tags {
    /// `$type->currency->splinter` → "currency->splinter".
    pub list: Option<String>,
    /// `$tier->t1` → "t1".
    pub tier: Option<String>,
}

impl Tags {
    fn of(comment: &str) -> Tags {
        let mut t = Tags::default();
        for word in comment.split_whitespace() {
            if let Some(rest) = word.strip_prefix("$type->") {
                t.list = Some(rest.to_string());
            } else if let Some(rest) = word.strip_prefix("$tier->") {
                t.tier = Some(rest.to_string());
            }
        }
        t
    }
}

/// A value on a block's line, as written: quoted ("Exalted Orb") or bare (Normal, 255, Red).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    pub text: String,
    pub quoted: bool,
}

impl Token {
    pub fn quoted(text: &str) -> Token {
        Token { text: text.to_string(), quoted: true }
    }

    fn bare(text: &str) -> Token {
        Token { text: text.to_string(), quoted: false }
    }

    fn write(&self) -> String {
        if self.quoted { format!("\"{}\"", self.text) } else { self.text.clone() }
    }
}

const OPERATORS: [&str; 8] = ["==", "!=", "<=", ">=", "<", ">", "=", "!"];

/// A line of a block: a condition, an action, or a comment.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    /// "BaseType", "SetTextColor"...; empty for a comment line.
    pub keyword: String,
    pub op: Option<String>,
    pub values: Vec<Token>,
    /// What follows `#` on the line.
    pub comment: Option<String>,
    /// The line as read; `None` once changed.
    raw: Option<String>,
}

impl Line {
    fn parse(raw: &str) -> Line {
        let mut words: Vec<Token> = Vec::new();
        let mut comment = None;
        let mut chars = raw.trim().char_indices().peekable();
        let text = raw.trim();
        while let Some(&(i, c)) = chars.peek() {
            if c.is_whitespace() {
                chars.next();
            } else if c == '#' {
                comment = Some(text[i + 1..].trim().to_string());
                break;
            } else if c == '"' {
                chars.next();
                let mut s = String::new();
                for (_, c) in chars.by_ref() {
                    if c == '"' {
                        break;
                    }
                    s.push(c);
                }
                words.push(Token { text: s, quoted: true });
            } else {
                let mut s = String::new();
                while let Some(&(_, c)) = chars.peek() {
                    if c.is_whitespace() || c == '"' || c == '#' {
                        break;
                    }
                    s.push(c);
                    chars.next();
                }
                words.push(Token::bare(&s));
            }
        }
        let mut words = words.into_iter();
        let mut keyword = words.next().filter(|w| !w.quoted).map(|w| w.text).unwrap_or_default();
        let mut values: Vec<Token> = words.collect();
        // An operator stuck to the keyword ("ItemLevel>=75") starts the values.
        if let Some(at) = keyword.find(['=', '!', '<', '>']).filter(|&at| at > 0) {
            values.insert(0, Token::bare(&keyword[at..]));
            keyword.truncate(at);
        }
        // The operator: a word of its own (">="), or stuck to the first value (">=75").
        let mut op = None;
        if let Some(first) = values.first().filter(|v| !v.quoted)
            && let Some(o) = OPERATORS.iter().find(|o| first.text.starts_with(**o))
        {
            let rest = first.text[o.len()..].to_string();
            op = Some(o.to_string());
            if rest.is_empty() {
                values.remove(0);
            } else {
                values[0] = Token::bare(&rest);
            }
        }
        Line { keyword, op, values, comment, raw: Some(raw.to_string()) }
    }

    /// A new line, as Pover writes them.
    fn new(keyword: &str, op: Option<&str>, values: Vec<Token>) -> Line {
        Line { keyword: keyword.into(), op: op.map(str::to_string), values, comment: None, raw: None }
    }

    /// The line as read, or written anew and ended with `cr`.
    fn write(&self, cr: &str) -> String {
        if let Some(raw) = &self.raw {
            return raw.clone();
        }
        let mut out = format!("\t{}", self.keyword);
        if let Some(op) = &self.op {
            out.push(' ');
            out.push_str(op);
        }
        for v in &self.values {
            out.push(' ');
            out.push_str(&v.write());
        }
        if let Some(c) = &self.comment {
            out.push_str(" # ");
            out.push_str(c);
        }
        out.push_str(cr);
        out
    }

    fn is_comment(&self) -> bool {
        self.keyword.is_empty()
    }

    fn numbers(&self) -> Vec<f64> {
        self.values.iter().filter_map(|v| v.text.parse().ok()).collect()
    }
}

/// The header of a block, if the line starts one: its visibility and comment.
fn block_header(line: &str) -> Option<(Visibility, String)> {
    let t = line.trim();
    let (word, rest) = t.split_at(t.find(|c: char| c.is_whitespace() || c == '#').unwrap_or(t.len()));
    let vis = match word {
        "Show" => Visibility::Show,
        "Hide" => Visibility::Hide,
        "Minimal" => Visibility::Minimal,
        _ => return None,
    };
    let rest = rest.trim();
    let comment = rest.strip_prefix('#').map(|c| c.trim().to_string()).unwrap_or_default();
    // Anything else after the word is not a header ("Show" in a comment never gets here; "ShowX" is not a word).
    if !rest.is_empty() && !rest.starts_with('#') {
        return None;
    }
    Some((vis, comment))
}

/// What a block does to an item's label, as far as Pover shows it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Style {
    pub text: Option<[u8; 4]>,
    pub border: Option<[u8; 4]>,
    pub background: Option<[u8; 4]>,
    pub font_size: Option<u32>,
    /// `PlayAlertSound` id and volume ("None" to turn it off).
    pub sound: Option<(String, u32)>,
    /// `MinimapIcon` size, colour and shape (size -1 turns it off).
    pub icon: Option<(i32, String, String)>,
    /// `PlayEffect` colour, and whether it only shows on the drop ("Temp").
    pub effect: Option<(String, bool)>,
}

impl Style {
    fn of(block: &Block) -> Style {
        let mut s = Style::default();
        for l in &block.lines {
            s.read(l);
        }
        s
    }

    fn read(&mut self, l: &Line) {
        let colour = |l: &Line| {
            let n = l.numbers();
            (n.len() >= 3).then(|| {
                let c = |i: usize, d: f64| n.get(i).copied().unwrap_or(d).clamp(0.0, 255.0) as u8;
                [c(0, 0.0), c(1, 0.0), c(2, 0.0), c(3, 255.0)]
            })
        };
        match l.keyword.as_str() {
            "SetTextColor" => self.text = colour(l).or(self.text),
            "SetBorderColor" => self.border = colour(l).or(self.border),
            "SetBackgroundColor" => self.background = colour(l).or(self.background),
            "SetFontSize" => self.font_size = l.numbers().first().map(|n| *n as u32).or(self.font_size),
            "PlayAlertSound" | "PlayAlertSoundPositional" => {
                if let Some(id) = l.values.first().filter(|v| v.text != "None") {
                    let volume = l.values.get(1).and_then(|v| v.text.parse().ok()).unwrap_or(50);
                    self.sound = Some((id.text.clone(), volume));
                }
            }
            "MinimapIcon" => {
                let v = &l.values;
                if let Some(size) = v.first().and_then(|s| s.text.parse().ok()) {
                    let word = |i: usize| v.get(i).map(|t| t.text.clone()).unwrap_or_default();
                    self.icon = Some((size, word(1), word(2)));
                }
            }
            "PlayEffect" => {
                if let Some(c) = l.values.first() {
                    self.effect = Some((c.text.clone(), l.values.iter().any(|v| v.text == "Temp")));
                }
            }
            _ => {}
        }
    }

    /// The lines that write this style (only what it sets), by keyword: `None` takes the keyword's line away (a
    /// sound "None", an icon of size -1, a beam "None").
    fn lines(&self) -> Vec<(&'static str, Option<Line>)> {
        let colour =
            |kw: &str, c: [u8; 4]| Line::new(kw, None, c.iter().map(|n| Token::bare(&n.to_string())).collect());
        let mut out = Vec::new();
        if let Some(c) = self.text {
            out.push(("SetTextColor", Some(colour("SetTextColor", c))));
        }
        if let Some(c) = self.border {
            out.push(("SetBorderColor", Some(colour("SetBorderColor", c))));
        }
        if let Some(c) = self.background {
            out.push(("SetBackgroundColor", Some(colour("SetBackgroundColor", c))));
        }
        if let Some(n) = self.font_size {
            out.push(("SetFontSize", Some(Line::new("SetFontSize", None, vec![Token::bare(&n.to_string())]))));
        }
        if let Some((id, volume)) = &self.sound {
            let line = (id != "None")
                .then(|| Line::new("PlayAlertSound", None, vec![Token::bare(id), Token::bare(&volume.to_string())]));
            out.push(("PlayAlertSound", line));
        }
        if let Some((size, colour, shape)) = &self.icon {
            let line = (*size >= 0).then(|| {
                Line::new(
                    "MinimapIcon",
                    None,
                    vec![Token::bare(&size.to_string()), Token::bare(colour), Token::bare(shape)],
                )
            });
            out.push(("MinimapIcon", line));
        }
        if let Some((colour, temp)) = &self.effect {
            let line = (colour != "None").then(|| {
                let mut values = vec![Token::bare(colour)];
                if *temp {
                    values.push(Token::bare("Temp"));
                }
                Line::new("PlayEffect", None, values)
            });
            out.push(("PlayEffect", line));
        }
        out
    }

    /// The whole look of another tier: what it doesn't have (a sound, an icon, a beam) is taken away.
    pub fn whole(other: &Style) -> Style {
        Style {
            sound: other.sound.clone().or_else(|| Some(("None".into(), 0))),
            icon: other.icon.clone().or_else(|| Some((-1, String::new(), String::new()))),
            effect: other.effect.clone().or_else(|| Some(("None".into(), false))),
            ..other.clone()
        }
    }

    /// A sound that plays (not "None").
    pub fn plays(&self) -> bool {
        self.sound.as_ref().is_some_and(|(id, _)| id != "None")
    }

    /// The minimap icon shown, if any: size, colour, shape.
    pub fn shown_icon(&self) -> Option<&(i32, String, String)> {
        self.icon.as_ref().filter(|(size, _, _)| *size >= 0)
    }

    /// The beam shown, if any.
    pub fn shown_effect(&self) -> Option<&(String, bool)> {
        self.effect.as_ref().filter(|(colour, _)| colour != "None")
    }

    /// This style with what `later` sets on top (a later block the item also matches).
    fn and(&self, later: &Style) -> Style {
        Style {
            text: later.text.or(self.text),
            border: later.border.or(self.border),
            background: later.background.or(self.background),
            font_size: later.font_size.or(self.font_size),
            sound: later.sound.clone().or_else(|| self.sound.clone()),
            icon: later.icon.clone().or_else(|| self.icon.clone()),
            effect: later.effect.clone().or_else(|| self.effect.clone()),
        }
    }
}

/// Keywords that change how a matched item looks or sounds (or how matching goes on): not conditions.
const ACTIONS: [&str; 16] = [
    "SetTextColor",
    "SetBorderColor",
    "SetBackgroundColor",
    "SetFontSize",
    "PlayAlertSound",
    "PlayAlertSoundPositional",
    "CustomAlertSound",
    "CustomAlertSoundOptional",
    "DisableDropSound",
    "EnableDropSound",
    "DisableDropSoundIfAlertSound",
    "EnableDropSoundIfAlertSound",
    "MinimapIcon",
    "PlayEffect",
    "Continue",
    "AlwaysShow",
];

/// A tier list: the blocks NeverSink tags with the same `$type` that pick items by base.
#[derive(Debug, Clone, PartialEq)]
pub struct TierList {
    /// The `$type` ("currency->splinter").
    pub list: String,
    pub tiers: Vec<Tier>,
}

/// A tier of a list. NeverSink splits some tiers into blocks with tags of their own ("t3_a2", "t3_other": the same
/// bases, by area level); tiers that pick the same bases are one.
#[derive(Debug, Clone, PartialEq)]
pub struct Tier {
    /// The first `$tier` ("t1"): what a [`Change`] names.
    pub name: String,
    /// Every `$tier` of it.
    pub names: Vec<String>,
    /// The tier's blocks, as indexes into [`Filter::parts`].
    pub blocks: Vec<usize>,
    /// The bases its blocks pick (their `BaseType` values), in order.
    pub bases: Vec<String>,
    /// Its first block's.
    pub visibility: Visibility,
    /// Its first block's.
    pub style: Style,
}

/// One of the player's edits, by NeverSink's tags, so it applies again to a newer copy of the filter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Change {
    /// A base moves from a tier of its list to another (from every other tier, when it is no longer in `from`).
    Move { list: String, base: String, from: String, to: String },
    /// A tier is shown or hidden.
    Show { list: String, tier: String, show: bool },
    /// A tier's look: what the style sets replaces the tier's own lines.
    Style { list: String, tier: String, style: Style },
}

/// Whether a condition holds for an item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fit {
    Yes,
    No,
    /// It hangs on something a copied item doesn't tell.
    Unknown,
}

/// What the filter does with an item.
#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    /// The block that decides (the last one matched), as an index into [`Filter::parts`]; `None` when no block
    /// matches (the game then shows the item as it is).
    pub block: Option<usize>,
    pub visibility: Visibility,
    pub style: Style,
    /// Every block matched, in order (more than one with `Continue`).
    pub matched: Vec<usize>,
    /// Blocks before the deciding one that may match too, with the conditions Pover can't tell.
    pub unsure: Vec<(usize, Vec<String>)>,
}

impl Filter {
    pub fn parse(text: &str) -> Filter {
        let bom = text.starts_with('\u{feff}');
        let body = text.trim_start_matches('\u{feff}');
        let trailing = body.ends_with('\n');
        let mut pieces: Vec<&str> = body.split('\n').collect();
        if trailing {
            pieces.pop();
        }
        let crlf = pieces.iter().filter(|p| p.ends_with('\r')).count() * 2 > pieces.len();
        let mut parts = Vec::new();
        let mut current: Option<Block> = None;
        // Each line keeps its CR, if it has one: a filter the game downloaded mixes both endings.
        for raw in pieces {
            let line = raw.strip_suffix('\r').unwrap_or(raw);
            if let Some((visibility, comment)) = block_header(line) {
                if let Some(b) = current.take() {
                    parts.push(Part::Block(b));
                }
                let tags = Tags::of(&comment);
                current = Some(Block { visibility, comment, tags, lines: Vec::new(), header: Some(raw.to_string()) });
                continue;
            }
            // A blank line ends a block; any other line belongs to the block it follows.
            if line.trim().is_empty() {
                if let Some(b) = current.take() {
                    parts.push(Part::Block(b));
                }
                parts.push(Part::Text(raw.to_string()));
                continue;
            }
            match current.as_mut() {
                Some(b) => b.lines.push(Line::parse(raw)),
                None => parts.push(Part::Text(raw.to_string())),
            }
        }
        if let Some(b) = current.take() {
            parts.push(Part::Block(b));
        }
        let online = online_header(body);
        Filter { parts, online, crlf, bom, trailing }
    }

    /// The filter as text, the same as read but for what changed.
    pub fn to_text(&self) -> String {
        let cr = self.cr();
        let mut lines: Vec<String> = Vec::new();
        for p in &self.parts {
            match p {
                Part::Text(t) => lines.push(t.clone()),
                Part::Block(b) => {
                    lines.push(b.header.clone().unwrap_or_else(|| format!("{}{cr}", b.new_header())));
                    lines.extend(b.lines.iter().map(|l| l.write(cr)));
                }
            }
        }
        let mut out = String::new();
        if self.bom {
            out.push('\u{feff}');
        }
        out.push_str(&lines.join("\n"));
        if self.trailing {
            out.push('\n');
        }
        out
    }

    /// What ends the lines Pover writes, before the LF.
    fn cr(&self) -> &'static str {
        if self.crlf { "\r" } else { "" }
    }

    pub fn blocks(&self) -> impl Iterator<Item = (usize, &Block)> {
        self.parts.iter().enumerate().filter_map(|(i, p)| match p {
            Part::Block(b) => Some((i, b)),
            Part::Text(_) => None,
        })
    }

    pub fn block(&self, index: usize) -> Option<&Block> {
        match self.parts.get(index) {
            Some(Part::Block(b)) => Some(b),
            _ => None,
        }
    }

    fn block_mut(&mut self, index: usize) -> Option<&mut Block> {
        match self.parts.get_mut(index) {
            Some(Part::Block(b)) => Some(b),
            _ => None,
        }
    }

    /// The tier lists: NeverSink's `$type`s with at least two tiers that pick items by base, in the filter's order.
    pub fn tier_lists(&self) -> Vec<TierList> {
        let mut names: Vec<&str> = Vec::new();
        for (_, b) in self.blocks() {
            if let (Some(list), Some(_)) = (&b.tags.list, &b.tags.tier)
                && !names.contains(&list.as_str())
            {
                names.push(list);
            }
        }
        names
            .into_iter()
            .map(|list| TierList { list: list.to_string(), tiers: self.tiers(list) })
            .filter(|l| l.tiers.iter().filter(|t| !t.bases.is_empty()).count() >= 2)
            .collect()
    }

    /// A list's tiers, in the filter's order.
    fn tiers(&self, list: &str) -> Vec<Tier> {
        let mut tiers: Vec<Tier> = Vec::new();
        for (i, b) in self.blocks() {
            let Some(tier) = b.tags.tier.as_ref().filter(|_| b.tags.list.as_deref() == Some(list)) else { continue };
            let t = match tiers.iter().position(|t| &t.name == tier) {
                Some(t) => t,
                None => {
                    tiers.push(Tier {
                        name: tier.clone(),
                        names: vec![tier.clone()],
                        blocks: Vec::new(),
                        bases: Vec::new(),
                        visibility: b.visibility,
                        style: Style::of(b),
                    });
                    tiers.len() - 1
                }
            };
            let t = &mut tiers[t];
            t.blocks.push(i);
            for base in b.lines.iter().filter(|l| l.keyword == "BaseType").flat_map(|l| &l.values) {
                if !t.bases.contains(&base.text) {
                    t.bases.push(base.text.clone());
                }
            }
        }
        fn set(t: &Tier) -> std::collections::BTreeSet<&str> {
            t.bases.iter().map(String::as_str).collect()
        }
        let mut merged: Vec<Tier> = Vec::new();
        for t in tiers {
            match merged.iter_mut().find(|m| !t.bases.is_empty() && set(m) == set(&t)) {
                Some(m) => {
                    m.names.extend(t.names);
                    m.blocks.extend(t.blocks);
                }
                None => merged.push(t),
            }
        }
        merged
    }

    /// The tier a `$tier` belongs to.
    fn tier(&self, list: &str, name: &str) -> Option<Tier> {
        self.tiers(list).into_iter().find(|t| t.names.iter().any(|n| n == name))
    }

    /// Applies the player's edits in order. Returns the ones that no longer fit the filter (a tier gone in a
    /// newer copy), with why.
    pub fn apply(&mut self, changes: &[Change]) -> Vec<(Change, &'static str)> {
        changes.iter().filter_map(|c| self.apply_one(c).err().map(|why| (c.clone(), why))).collect()
    }

    fn apply_one(&mut self, change: &Change) -> Result<(), &'static str> {
        let gone = crate::tr!("That tier is no longer in the filter.");
        match change {
            Change::Move { list, base, from, to } => {
                let tiers = self.tiers(list);
                let Some(into) = tiers.iter().find(|t| t.names.contains(to) && !t.bases.is_empty()) else {
                    return Err(gone);
                };
                let has = |t: &&Tier| t.bases.contains(base) && t.name != into.name;
                let out: Vec<usize> = match tiers.iter().find(|t| t.names.contains(from)).filter(has) {
                    Some(t) => t.blocks.clone(),
                    None => tiers.iter().filter(has).flat_map(|t| t.blocks.clone()).collect(),
                };
                let edits = into.blocks.iter().map(|&i| (i, true)).chain(out.into_iter().map(|i| (i, false)));
                for (i, add) in edits.collect::<Vec<_>>() {
                    let Some(b) = self.block_mut(i) else { continue };
                    for l in b.lines.iter_mut().filter(|l| l.keyword == "BaseType") {
                        let had = l.values.iter().any(|v| v.text == *base);
                        if add && !had {
                            l.values.push(Token::quoted(base));
                            l.raw = None;
                        } else if !add && had {
                            l.values.retain(|v| v.text != *base);
                            l.raw = None;
                        }
                    }
                }
                self.drop_empty();
                Ok(())
            }
            Change::Show { list, tier, show } => {
                let vis = if *show { Visibility::Show } else { Visibility::Hide };
                for i in self.tier(list, tier).ok_or(gone)?.blocks {
                    let Some(b) = self.block_mut(i) else { continue };
                    if b.visibility != vis && b.visibility != Visibility::Minimal {
                        b.visibility = vis;
                        b.header = None;
                    }
                }
                Ok(())
            }
            Change::Style { list, tier, style } => {
                for i in self.tier(list, tier).ok_or(gone)?.blocks {
                    let Some(b) = self.block_mut(i) else { continue };
                    for (keyword, new) in style.lines() {
                        let same = |l: &Line| {
                            l.keyword == keyword
                                || (keyword == "PlayAlertSound" && l.keyword == "PlayAlertSoundPositional")
                        };
                        match (b.lines.iter().position(same), new) {
                            (Some(at), Some(new)) => b.lines[at] = new,
                            (None, Some(new)) => {
                                // Before a closing Continue, so it stays last.
                                let at = b.lines.iter().position(|l| l.keyword == "Continue").unwrap_or(b.lines.len());
                                b.lines.insert(at, new);
                            }
                            (_, None) => b.lines.retain(|l| !same(l)),
                        }
                    }
                }
                Ok(())
            }
        }
    }

    /// A block whose bases all moved away would pick every item: it is commented out instead.
    fn drop_empty(&mut self) {
        let cr = self.cr();
        let mut out = Vec::with_capacity(self.parts.len());
        for p in std::mem::take(&mut self.parts) {
            match p {
                Part::Block(b) if b.lines.iter().any(|l| l.keyword == "BaseType" && l.values.is_empty()) => {
                    out.push(Part::Text(format!("# Pover: no base left # {}{cr}", b.new_header())));
                    out.extend(b.lines.iter().map(|l| Part::Text(format!("# {}{cr}", l.write("").trim()))));
                }
                p => out.push(p),
            }
        }
        self.parts = out;
    }

    /// What the filter does with an item, in an area of this level (unknown outside the game).
    pub fn check(&self, item: &ParsedItem, area_level: Option<u32>) -> Outcome {
        let mut out = Outcome {
            block: None,
            visibility: Visibility::Show,
            style: Style::default(),
            matched: Vec::new(),
            unsure: Vec::new(),
        };
        for (i, b) in self.blocks() {
            let mut unknown = Vec::new();
            let mut fits = true;
            for l in b.lines.iter().filter(|l| !l.is_comment() && !ACTIONS.contains(&l.keyword.as_str())) {
                match condition(l, item, area_level) {
                    Fit::Yes => {}
                    Fit::No => {
                        fits = false;
                        break;
                    }
                    Fit::Unknown => unknown.push(l.keyword.clone()),
                }
            }
            if !fits {
                continue;
            }
            if !unknown.is_empty() {
                out.unsure.push((i, unknown));
                continue;
            }
            out.matched.push(i);
            out.block = Some(i);
            out.visibility = b.visibility;
            out.style = out.style.and(&Style::of(b));
            if !b.lines.iter().any(|l| l.keyword == "Continue") {
                break;
            }
        }
        out
    }
}

fn online_header(body: &str) -> Option<OnlineHeader> {
    let mut lines = body.lines();
    if lines.next()?.trim() != ONLINE_MARK {
        return None;
    }
    let mut h = OnlineHeader::default();
    for l in lines {
        let Some((key, value)) = l.strip_prefix('#').and_then(|r| r.split_once(':')) else { break };
        if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphanumeric()) {
            break;
        }
        let value = value.trim().to_string();
        match key {
            "name" => h.name = value,
            "realm" => h.realm = value,
            "filterVersion" => h.filter_version = value,
            "lastUpdate" => h.last_update = value,
            _ => {}
        }
    }
    Some(h)
}

const RARITIES: [&str; 4] = ["Normal", "Magic", "Rare", "Unique"];

fn rarity_rank(r: &str) -> usize {
    // Currency, gems and the like count as Normal.
    RARITIES.iter().position(|x| x.eq_ignore_ascii_case(r)).unwrap_or(0)
}

/// A number condition: `ItemLevel >= 75`, `Quality 20` (several values: any of them).
fn number(op: Option<&str>, have: f64, wanted: &[f64]) -> Fit {
    let hit = |w: f64| match op.unwrap_or("=") {
        "==" | "=" => have == w,
        "!=" | "!" => have != w,
        "<=" => have <= w,
        ">=" => have >= w,
        "<" => have < w,
        ">" => have > w,
        _ => false,
    };
    let negated = matches!(op, Some("!=" | "!"));
    let yes = if negated { wanted.iter().all(|w| hit(*w)) } else { wanted.iter().any(|w| hit(*w)) };
    if wanted.is_empty() {
        Fit::Unknown
    } else if yes {
        Fit::Yes
    } else {
        Fit::No
    }
}

/// A name condition: `Class "Rings"` (contains), `BaseType == "Gold Ring"` (exactly); `!`/`!=` turn them round.
fn names(op: Option<&str>, have: &str, wanted: &[Token]) -> Fit {
    let have = have.to_lowercase();
    let exact = matches!(op, Some("==" | "!="));
    let any = wanted.iter().any(|w| {
        let w = w.text.to_lowercase();
        if exact { have == w } else { have.contains(&w) }
    });
    let negated = matches!(op, Some("!=" | "!"));
    if any != negated { Fit::Yes } else { Fit::No }
}

fn yes_no(b: bool, wanted: &[Token]) -> Fit {
    let want = wanted.first().is_none_or(|v| v.text.eq_ignore_ascii_case("true"));
    if b == want { Fit::Yes } else { Fit::No }
}

fn first_number(text: &str) -> Option<f64> {
    let digits: String = text
        .trim()
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == ',' || *c == '.')
        .filter(|c| *c != ',')
        .collect();
    digits.parse().ok()
}

/// The base type a filter sees: the base, or the name of an item without one (currency, gems).
/// The base a filter's `BaseType` sees on an item: its base, or its name when it has no other (currency, gems).
pub fn base_type(item: &ParsedItem) -> &str {
    if item.base.is_empty() { &item.name } else { &item.base }
}

fn condition(l: &Line, item: &ParsedItem, area_level: Option<u32>) -> Fit {
    let op = l.op.as_deref();
    let num = |have: Option<f64>| have.map_or(Fit::Unknown, |h| number(op, h, &l.numbers()));
    match l.keyword.as_str() {
        "Class" => names(op, &item.item_class, &l.values),
        "BaseType" => names(op, base_type(item), &l.values),
        "Rarity" => {
            let have = rarity_rank(&item.rarity) as f64;
            let wanted: Vec<f64> = l.values.iter().map(|v| rarity_rank(&v.text) as f64).collect();
            number(op, have, &wanted)
        }
        "ItemLevel" => num(item.item_level.map(f64::from)),
        "AreaLevel" => num(area_level.map(f64::from)),
        "Quality" => num(Some(f64::from(item.quality.unwrap_or(0)))),
        "Sockets" => num(Some(f64::from(item.sockets))),
        "StackSize" => num(Some(item.property("Stack Size").and_then(first_number).unwrap_or(1.0))),
        "WaystoneTier" => num(item.property("Waystone Tier").and_then(first_number)),
        "GemLevel" => num(item.property("Level").and_then(first_number)),
        "Corrupted" => yes_no(item.corrupted, &l.values),
        "Mirrored" => yes_no(item.mirrored, &l.values),
        "Identified" => yes_no(!item.unidentified, &l.values),
        "AnyEnchantment" => yes_no(item.mods.iter().any(|m| m.kind == ModKind::Enchant), &l.values),
        "HasImplicitMod" => yes_no(item.mods.iter().any(|m| m.kind == ModKind::Implicit), &l.values),
        // Only a corrupted item can be corrupted twice, or have a Vaal unique's modifier.
        "TwiceCorrupted" | "HasVaalUniqueMod" | "IsVaalUnique" if !item.corrupted => yes_no(false, &l.values),
        "FracturedItem" if item.advanced => yes_no(item.mods.iter().any(|m| m.fractured), &l.values),
        "HasExplicitMod" if item.advanced => {
            // `HasExplicitMod >= 2 "Hale" "Fecund"`: how many of the item's modifiers have one of those names.
            let (count_at, names_from) = match l.values.first() {
                Some(v) if !v.quoted && v.text.parse::<f64>().is_ok() => (v.text.parse::<f64>().ok(), 1),
                _ => (None, 0),
            };
            let wanted: Vec<&str> = l.values[names_from..].iter().map(|v| v.text.as_str()).collect();
            let have = item
                .mods
                .iter()
                .filter(|m| matches!(m.kind, ModKind::Prefix | ModKind::Suffix))
                .filter(|m| m.name.as_deref().is_some_and(|n| wanted.contains(&n)))
                .count() as f64;
            match count_at {
                Some(n) => number(op.or(Some(">=")), have, &[n]),
                None => number(Some(">="), have, &[1.0]),
            }
        }
        // Its size, drop level, base defences, unidentified tier... are not in a copied item.
        _ => Fit::Unknown,
    }
}

/// The game's filter folder: `Documents\My Games\Path of Exile 2`.
pub fn game_folder(documents: &Path) -> PathBuf {
    documents.join("My Games").join("Path of Exile 2")
}

/// A filter the game can use: a file of the player's, or one the game downloaded from the account.
#[derive(Debug, Clone, PartialEq)]
pub struct FilterFile {
    pub path: PathBuf,
    /// As the game lists it: the file's name without `.filter`, or a downloaded filter's own name.
    pub name: String,
    /// Downloaded from the account (FilterBlade's "Save & Sync"); its id is the file's name.
    pub online: bool,
    pub modified: Option<std::time::SystemTime>,
}

/// The filters in the game's folder, then the ones downloaded from the account (`OnlineFilters`), newest first in
/// each.
pub fn list(folder: &Path) -> Vec<FilterFile> {
    let read = |dir: &Path, online: bool| -> Vec<FilterFile> {
        let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
        let mut files: Vec<FilterFile> = entries
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
            .filter_map(|e| {
                let path = e.path();
                let name = if online {
                    // The name is in the header: read only the first lines.
                    let text = std::fs::read(&path).ok()?;
                    let head = String::from_utf8_lossy(&text[..text.len().min(2048)]).into_owned();
                    online_header(&head)?.name
                } else {
                    let file = path.file_name()?.to_string_lossy().into_owned();
                    file.strip_suffix(".filter")?.to_string()
                };
                Some(FilterFile { path, name, online, modified: e.metadata().ok().and_then(|m| m.modified().ok()) })
            })
            .collect();
        files.sort_by_key(|f| std::cmp::Reverse(f.modified));
        files
    };
    let mut all = read(folder, false);
    all.extend(read(&folder.join("OnlineFilters"), true));
    all
}

/// The filter the game uses, as its settings file names it (`[UI] item_filter=`): a file's name without
/// `.filter`, or a downloaded filter's id. Only read, never written: the game owns that file.
pub fn active(folder: &Path) -> Option<String> {
    let text = std::fs::read_to_string(folder.join("poe2_production_Config.ini")).ok()?;
    let mut in_ui = false;
    for l in text.lines() {
        let l = l.trim();
        if l.starts_with('[') {
            in_ui = l.eq_ignore_ascii_case("[UI]");
        } else if in_ui && let Some(v) = l.strip_prefix("item_filter=") {
            let v = v.trim();
            return (!v.is_empty()).then(|| v.trim_end_matches(".filter").to_string());
        }
    }
    None
}

/// Whether the game's filter setting names this file.
pub fn is_active(file: &FilterFile, active: &str) -> bool {
    let stem = file.path.file_name().map(|f| f.to_string_lossy().trim_end_matches(".filter").to_string());
    stem.as_deref() == Some(active)
}

/// A name the game's folder accepts as a file name.
pub fn file_name(name: &str) -> String {
    let clean: String =
        name.chars().map(|c| if r#"<>:"/\|?*"#.contains(c) || c.is_control() { ' ' } else { c }).collect();
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    format!("{}.filter", if clean.is_empty() { "Filter" } else { clean.trim_end_matches('.') })
}

/// The first line of every filter Pover writes: Pover writes over a file only when it starts with this.
pub const MADE_BY: &str = "# Made with Pover";

/// The name Pover saves a filter under in the game's folder.
pub fn saved_name(name: &str) -> String {
    file_name(&format!("Pover - {name}"))
}

/// Whether Pover wrote this file.
pub fn made_by_pover(path: &Path) -> bool {
    let Ok(bytes) = std::fs::read(path) else { return false };
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(256)]).into_owned();
    head.trim_start_matches('\u{feff}').starts_with(MADE_BY)
}

impl Filter {
    /// The text Pover saves: [`MADE_BY`] and `about` on the first line, then the filter.
    pub fn to_file(&self, about: &str) -> String {
        let text = self.to_text();
        let body = text.strip_prefix('\u{feff}').unwrap_or(&text);
        let bom = if self.bom { "\u{feff}" } else { "" };
        format!("{bom}{MADE_BY} {about}{}\n{body}", self.cr())
    }
}

/// Why a filter couldn't be saved.
#[derive(Debug)]
pub enum SaveError {
    /// A file of that name is in the folder, and Pover didn't write it.
    NotOurs,
    Io(std::io::Error),
}

/// How many copies of a file Pover wrote over are kept.
const BACKUPS: usize = 5;

/// Writes `text` into the game's folder as `file`. A file Pover wrote before is first copied into `backups` (named
/// with `stamp`, the newest [`BACKUPS`] kept); a file Pover didn't write is never touched.
pub fn save(text: &str, folder: &Path, file: &str, backups: &Path, stamp: &str) -> Result<PathBuf, SaveError> {
    let path = folder.join(file);
    if path.exists() {
        if !made_by_pover(&path) {
            return Err(SaveError::NotOurs);
        }
        let stem = file.trim_end_matches(".filter");
        std::fs::create_dir_all(backups).map_err(SaveError::Io)?;
        std::fs::copy(&path, backups.join(format!("{stem} {stamp}.filter"))).map_err(SaveError::Io)?;
        let mut old: Vec<PathBuf> = std::fs::read_dir(backups)
            .map(|d| d.flatten().map(|e| e.path()).collect::<Vec<_>>())
            .unwrap_or_default()
            .into_iter()
            .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(&format!("{stem} "))))
            .collect();
        old.sort();
        for p in old.iter().take(old.len().saturating_sub(BACKUPS)) {
            let _ = std::fs::remove_file(p);
        }
    }
    std::fs::create_dir_all(folder).map_err(SaveError::Io)?;
    // Written whole beside it, then put in its place: the game never reads half a file.
    let tmp = folder.join(format!("{file}.pover-tmp"));
    std::fs::write(&tmp, text).map_err(SaveError::Io)?;
    std::fs::rename(&tmp, &path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        SaveError::Io(e)
    })?;
    Ok(path)
}

/// Keeps a copy of a filter the player imports (`store`), so the edits go on even when the game's copy changes.
pub fn import(from: &Path, store: &Path) -> std::io::Result<Filter> {
    let bytes = std::fs::read(from)?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    std::fs::create_dir_all(store.parent().unwrap_or(Path::new(".")))?;
    std::fs::write(store, &text)?;
    Ok(Filter::parse(&text))
}

/// Adds an edit to the list, folded into an earlier one when it changes the same thing (a base moved twice is one
/// move; a tier shown, then hidden, is one change).
pub fn add_change(changes: &mut Vec<Change>, change: Change) {
    match change {
        Change::Move { list, base, from, to } => {
            let earlier = changes.iter().rposition(
                |c| matches!(c, Change::Move { list: l, base: b, to: t, .. } if *l == list && *b == base && *t == from),
            );
            let from = match earlier {
                Some(at) => match changes.remove(at) {
                    Change::Move { from, .. } => from,
                    _ => from,
                },
                None => from,
            };
            if from != to {
                changes.push(Change::Move { list, base, from, to });
            }
        }
        Change::Show { list, tier, show } => {
            changes.retain(|c| !matches!(c, Change::Show { list: l, tier: t, .. } if *l == list && *t == tier));
            changes.push(Change::Show { list, tier, show });
        }
        Change::Style { list, tier, style } => {
            let mut style = style;
            if let Some(at) = changes
                .iter()
                .rposition(|c| matches!(c, Change::Style { list: l, tier: t, .. } if *l == list && *t == tier))
                && let Change::Style { style: old, .. } = changes.remove(at)
            {
                style = old.and(&style);
            }
            changes.push(Change::Style { list, tier, style });
        }
    }
}

/// A tier list's name to show: "currency->splinter" → "Currency › Splinters".
pub fn list_label(list: &str) -> String {
    list.split("->").map(word_label).collect::<Vec<_>>().join(" › ")
}

/// A tier's name to show: "t1" → "T1", "exhide" → "Hidden tier".
pub fn tier_label(tier: &Tier) -> String {
    tier.names.iter().map(|n| word_label(n)).collect::<Vec<_>>().join(" + ")
}

/// NeverSink's tags that read as names in English ("exhide" is its hidden tier, "restex" what no other tier
/// takes).
fn known_word(word: &str) -> Option<&'static str> {
    Some(match word {
        "exoticbases" => crate::tr!("Exotic bases"),
        "rr" => crate::tr!("Rares"),
        "rare" => crate::tr!("Rares"),
        "rareeg" => crate::tr!("Rares (endgame)"),
        "amuringeg" => crate::tr!("Amulets & rings (endgame)"),
        "amuring" => crate::tr!("Amulets & rings"),
        "beltseg" => crate::tr!("Belts (endgame)"),
        "belts" => crate::tr!("Belts"),
        "endgame" => crate::tr!("Endgame"),
        "normalcraft" => crate::tr!("Crafting bases"),
        "jewellery" => crate::tr!("Jewellery"),
        "charms" => crate::tr!("Charms"),
        "flasks" => crate::tr!("Flasks"),
        "hidelayer" => crate::tr!("Hidden"),
        "exhide" => crate::tr!("Hidden tier"),
        "restex" => crate::tr!("The rest"),
        "lowstrictnessshowlayer" => crate::tr!("Shown at low strictness"),
        "conditionalhide" => crate::tr!("Hidden by condition"),
        "conditionalhiders" => crate::tr!("Hidden by condition"),
        "hiders" => crate::tr!("Hidden by condition"),
        "decorators" => crate::tr!("Looks"),
        "decorator" => crate::tr!("Looks"),
        "salvagable" => crate::tr!("Salvage"),
        "questlikeexception" => crate::tr!("Quest-like"),
        "maplike" => crate::tr!("Map-like"),
        "miscmapitemsextra" => crate::tr!("Map items"),
        "anyremaining" => crate::tr!("Everything else"),
        "leveling" => crate::tr!("Levelling"),
        "normalmagic" => crate::tr!("Normal & magic"),
        "normalmagicremarkable" => crate::tr!("Normal & magic"),
        "progressivehide" => crate::tr!("Hidden as you level"),
        "firstlevels" => crate::tr!("First areas"),
        "uncut" => crate::tr!("Uncut"),
        "splinter" => crate::tr!("Splinters"),
        "emotions" => crate::tr!("Emotions"),
        "omen" => crate::tr!("Omens"),
        "essence" => crate::tr!("Essences"),
        "currency" => crate::tr!("Currency"),
        "waystones" => crate::tr!("Waystones"),
        "waystone" => crate::tr!("Waystones"),
        "fragments" => crate::tr!("Fragments"),
        "relics" => crate::tr!("Relics"),
        "jewels" => crate::tr!("Jewels"),
        "catalysts" => crate::tr!("Catalysts"),
        "gems" => crate::tr!("Gems"),
        "generic" => crate::tr!("General"),
        "general" => crate::tr!("General"),
        "special" => crate::tr!("Special"),
        "others" => crate::tr!("Others"),
        "remaining" => crate::tr!("Others"),
        "any" => crate::tr!("Any"),
        "armours" => crate::tr!("Armours"),
        "weapons" => crate::tr!("Weapons"),
        "uniques" => crate::tr!("Uniques"),
        "gold" => crate::tr!("Gold"),
        "artifact" => crate::tr!("Artifacts"),
        "artifactlike" => crate::tr!("Artifact-like"),
        "chancing" => crate::tr!("Chancing bases"),
        "exotic" => crate::tr!("Exotic"),
        "sockets" => crate::tr!("Sockets"),
        "universal" => crate::tr!("Any item"),
        "life" => crate::tr!("Life"),
        "mana" => crate::tr!("Mana"),
        "supplieslow" => crate::tr!("Low supplies"),
        "supplylow" => crate::tr!("Low supplies"),
        "supplymagic" => crate::tr!("Magic supplies"),
        "magic" => crate::tr!("Magic"),
        "extra" => crate::tr!("Extra"),
        _ => return None,
    })
}

fn word_label(word: &str) -> String {
    if let Some(known) = known_word(word) {
        return known.to_string();
    }
    // "jewelleryeg": NeverSink's endgame version of a list.
    if let Some(known) = word.strip_suffix("eg").and_then(known_word) {
        return crate::tr!("{} (endgame)", known);
    }
    // "t1_top" → "T1 Top".
    if word.contains('_') {
        return word.split('_').filter(|p| !p.is_empty()).map(word_label).collect::<Vec<_>>().join(" ");
    }
    if word.len() <= 3 {
        return word.to_uppercase();
    }
    let mut c = word.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item::parse_item;

    const SAMPLE: &str = "#Online Item Filter\r
#name:my strict\r
#version:4.5.5\r
#realm:poe2\r
#filterVersion:0.10.4\r
#lastUpdate:2026-09-08T18:27:17Z\r
#=====\r
# [[0100]] Currency\r
\r
Show # %H6 $type->currency $tier->t1 !c1\r
\tClass == \"Stackable Currency\"\r
\tBaseType == \"Divine Orb\" \"Mirror of Kalandra\"\r
\tSetFontSize 45\r
\tSetTextColor 255 0 0 255\r
\tPlayAlertSound 1 300\r
\tMinimapIcon 0 Red Star\r
\r
Show # $type->currency $tier->t2\r
\tClass == \"Stackable Currency\"\r
\tBaseType == \"Exalted Orb\" \"Chaos Orb\"   # comment kept\r
\tSetFontSize 40\r
\r
Hide # $type->currency $tier->t3\r
\tClass == \"Stackable Currency\"\r
\tBaseType == \"Orb of Transmutation\"\r
\r
Show # $type->rings $tier->any\r
\tRarity <= Rare\r
\tClass \"Rings\"\r
\tItemLevel>=75\r
\tSetBorderColor 0 0 255\r
\tContinue\r
\r
Show # $type->rings $tier->small\r
\tWidth 1\r
\tClass \"Rings\"\r
\tSetFontSize 30\r
\r
Show\r
\tRarity Rare\r
\tAreaLevel >= 65\r
";

    #[test]
    fn reads_and_writes_the_same_text() {
        let f = Filter::parse(SAMPLE);
        assert_eq!(f.to_text(), SAMPLE);
        let h = f.online.as_ref().unwrap();
        assert_eq!((h.name.as_str(), h.realm.as_str(), h.filter_version.as_str()), ("my strict", "poe2", "0.10.4"));
        let lf = SAMPLE.replace("\r\n", "\n");
        assert_eq!(Filter::parse(&lf).to_text(), lf);
        let bom = format!("\u{feff}{lf}");
        assert_eq!(Filter::parse(&bom).to_text(), bom);
        let no_end = lf.trim_end();
        assert_eq!(Filter::parse(no_end).to_text(), no_end);
    }

    #[test]
    fn reads_lines_and_tags() {
        let f = Filter::parse(SAMPLE);
        let (_, b) = f.blocks().next().unwrap();
        assert_eq!(b.tags, Tags { list: Some("currency".into()), tier: Some("t1".into()) });
        assert_eq!(b.lines[1].keyword, "BaseType");
        assert_eq!(b.lines[1].op.as_deref(), Some("=="));
        assert_eq!(b.lines[1].values, [Token::quoted("Divine Orb"), Token::quoted("Mirror of Kalandra")]);
        let (_, rings) = f.blocks().nth(3).unwrap();
        assert_eq!((rings.lines[2].op.as_deref(), rings.lines[2].values[0].text.as_str()), (Some(">="), "75"));
        let (_, t2) = f.blocks().nth(1).unwrap();
        assert_eq!(t2.lines[1].comment.as_deref(), Some("comment kept"));
        assert_eq!(block_header("Show # a"), Some((Visibility::Show, "a".into())));
        assert_eq!(block_header("Shows"), None);
        assert_eq!(block_header("# Show"), None);
    }

    #[test]
    fn tier_lists_group_by_tags() {
        let f = Filter::parse(SAMPLE);
        let lists = f.tier_lists();
        assert_eq!(lists.len(), 1, "rings pick by class, not by base");
        let cur = &lists[0];
        assert_eq!(cur.list, "currency");
        let names: Vec<&str> = cur.tiers.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["t1", "t2", "t3"]);
        assert_eq!(cur.tiers[0].bases, ["Divine Orb", "Mirror of Kalandra"]);
        assert_eq!(cur.tiers[0].style.font_size, Some(45));
        assert_eq!(cur.tiers[0].style.text, Some([255, 0, 0, 255]));
        assert_eq!(cur.tiers[0].style.icon, Some((0, "Red".into(), "Star".into())));
        assert_eq!(cur.tiers[2].visibility, Visibility::Hide);
    }

    #[test]
    fn changes_apply_by_tags_and_keep_the_rest() {
        let mut f = Filter::parse(SAMPLE);
        let failed = f.apply(&[
            Change::Move { list: "currency".into(), base: "Chaos Orb".into(), from: "t2".into(), to: "t1".into() },
            Change::Show { list: "currency".into(), tier: "t3".into(), show: true },
            Change::Style {
                list: "currency".into(),
                tier: "t2".into(),
                style: Style { font_size: Some(42), background: Some([1, 2, 3, 255]), ..Style::default() },
            },
            Change::Move { list: "currency".into(), base: "Chaos Orb".into(), from: "t1".into(), to: "t9".into() },
        ]);
        assert_eq!(failed.len(), 1, "t9 doesn't exist");
        let text = f.to_text();
        assert!(text.contains("\tBaseType == \"Divine Orb\" \"Mirror of Kalandra\" \"Chaos Orb\"\r\n"), "{text}");
        assert!(text.contains("\tBaseType == \"Exalted Orb\" # comment kept\r\n"));
        assert!(text.contains("Show # $type->currency $tier->t3\r\n"));
        assert!(text.contains("\tSetFontSize 42\r\n\tSetBackgroundColor 1 2 3 255\r\n"));
        // Untouched blocks stay as read.
        assert!(text.contains("\tItemLevel>=75\r\n"));
        let again = Filter::parse(&text);
        assert_eq!(again.tier_lists()[0].tiers[0].bases, ["Divine Orb", "Mirror of Kalandra", "Chaos Orb"]);
    }

    #[test]
    fn a_tier_left_with_no_base_is_commented_out() {
        let mut f = Filter::parse(SAMPLE);
        let to_t2 = Change::Move {
            list: "currency".into(),
            base: "Orb of Transmutation".into(),
            from: "t3".into(),
            to: "t2".into(),
        };
        f.apply(&[to_t2]);
        let text = f.to_text();
        assert!(text.contains("# Pover: no base left # Hide # $type->currency $tier->t3"));
        assert!(text.contains("# BaseType ==\r\n"), "{text}");
        let lists = Filter::parse(&text).tier_lists();
        assert_eq!(lists[0].tiers.len(), 2);
    }

    const SPLIT: &str = "Show # $type->uniques $tier->t1
	BaseType == \"Gold Ring\"

Show # $type->uniques $tier->t2_a2
	AreaLevel < 65
	BaseType == \"Iron Ring\" \"Ruby Ring\"

Show # $type->uniques $tier->t2_other
	BaseType == \"Ruby Ring\" \"Iron Ring\"

Show # $type->uniques $tier->multi
	BaseType == \"Iron Ring\"

Show # $type->uniques $tier->rest
	Rarity Unique
";

    #[test]
    fn tiers_that_pick_the_same_bases_are_one() {
        let f = Filter::parse(SPLIT);
        let lists = f.tier_lists();
        let tiers = &lists[0].tiers;
        let names: Vec<&[String]> = tiers.iter().map(|t| t.names.as_slice()).collect();
        assert_eq!(
            names,
            [&["t1".to_string()][..], &["t2_a2".into(), "t2_other".into()], &["multi".into()], &["rest".into()]]
        );
        assert_eq!(tiers[1].blocks.len(), 2);

        // A move out of t2 goes into t1 and out of both of t2's blocks, but stays in the tier it wasn't moved from.
        let mut f = Filter::parse(SPLIT);
        let iron = |from: &str| Change::Move {
            list: "uniques".into(),
            base: "Iron Ring".into(),
            from: from.into(),
            to: "t1".into(),
        };
        assert!(f.apply(&[iron("t2_other")]).is_empty());
        let text = f.to_text();
        assert!(text.contains("\tBaseType == \"Gold Ring\" \"Iron Ring\"\n"));
        assert_eq!(text.matches("\tBaseType == \"Ruby Ring\"\n").count(), 2, "{text}");
        assert!(text.contains("multi\n\tBaseType == \"Iron Ring\"\n"));

        // A tier the base is no longer in (a newer copy re-tiered it): it leaves every other tier.
        let mut f = Filter::parse(SPLIT);
        f.apply(&[iron("gone")]);
        let lists = f.tier_lists();
        let has_iron: Vec<&str> = lists[0]
            .tiers
            .iter()
            .filter(|t| t.bases.iter().any(|b| b == "Iron Ring"))
            .map(|t| t.name.as_str())
            .collect();
        assert_eq!(has_iron, ["t1"]);

        // A look taken whole: what the other tier lacks goes away.
        let mut f = Filter::parse(SAMPLE);
        let t3 = Style::default();
        f.apply(&[Change::Style { list: "currency".into(), tier: "t1".into(), style: Style::whole(&t3) }]);
        let t1 = &f.tier_lists()[0].tiers[0].style;
        assert!(!t1.plays() && t1.shown_icon().is_none() && t1.font_size == Some(45), "{t1:?}");

        // Show and look go to every block of the tier.
        let mut f = Filter::parse(SPLIT);
        f.apply(&[Change::Show { list: "uniques".into(), tier: "t2_other".into(), show: false }]);
        assert_eq!(f.to_text().matches("Hide # $type->uniques $tier->t2_").count(), 2);
    }

    const DIVINE: &str = "Item Class: Stackable Currency
Rarity: Currency
Divine Orb
--------
Stack Size: 3/20
";

    const RING: &str = "Item Class: Rings
Rarity: Rare
Gale Loop
Gold Ring
--------
Item Level: 80
--------
+12% to Fire Resistance
";

    #[test]
    fn checks_what_happens_to_an_item() {
        let f = Filter::parse(SAMPLE);
        let divine = parse_item(DIVINE).unwrap();
        let out = f.check(&divine, None);
        let (first, _) = f.blocks().next().unwrap();
        assert_eq!((out.block, out.visibility), (Some(first), Visibility::Show));
        assert_eq!(out.style.font_size, Some(45));
        assert!(out.unsure.is_empty());

        // Continue: the first rings block adds its border, the small-rings block hangs on the width, and the last
        // block hangs on the area level.
        let ring = parse_item(RING).unwrap();
        let out = f.check(&ring, None);
        assert_eq!(out.matched.len(), 1);
        assert_eq!(out.style.border, Some([0, 0, 255, 255]));
        assert_eq!(out.unsure.iter().map(|(_, k)| k.clone()).collect::<Vec<_>>(), [vec!["Width"], vec!["AreaLevel"]]);
        // In an area of level 70 the last block matches.
        let out = f.check(&ring, Some(70));
        assert_eq!(out.matched.len(), 2);
        assert_eq!(out.style.border, Some([0, 0, 255, 255]), "kept from the Continue block");
    }

    #[test]
    fn conditions() {
        let ring = parse_item(RING).unwrap();
        let line = |s: &str| Line::parse(s);
        assert_eq!(condition(&line("Rarity <= Rare"), &ring, None), Fit::Yes);
        assert_eq!(condition(&line("Rarity Magic Normal"), &ring, None), Fit::No);
        assert_eq!(condition(&line("ItemLevel < 80"), &ring, None), Fit::No);
        assert_eq!(condition(&line("BaseType \"Ring\""), &ring, None), Fit::Yes);
        assert_eq!(condition(&line("BaseType == \"Ring\""), &ring, None), Fit::No);
        assert_eq!(condition(&line("BaseType != \"Gold Ring\""), &ring, None), Fit::No);
        assert_eq!(condition(&line("Class ! \"Amulets\""), &ring, None), Fit::Yes);
        assert_eq!(condition(&line("Corrupted False"), &ring, None), Fit::Yes);
        assert_eq!(condition(&line("Identified True"), &ring, None), Fit::Yes);
        assert_eq!(condition(&line("HasExplicitMod \"Hale\""), &ring, None), Fit::Unknown, "a plain copy");
        assert_eq!(condition(&line("DropLevel >= 50"), &ring, None), Fit::Unknown);
        assert_eq!(condition(&line("TwiceCorrupted True"), &ring, None), Fit::No);
        let divine = parse_item(DIVINE).unwrap();
        assert_eq!(condition(&line("StackSize >= 3"), &divine, None), Fit::Yes);
        assert_eq!(condition(&line("Rarity Normal"), &divine, None), Fit::Yes, "currency counts as normal");
    }

    #[test]
    fn active_filter_and_file_names() {
        let dir = std::env::temp_dir().join(format!("pover-filter-test-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("OnlineFilters")).unwrap();
        std::fs::write(dir.join("poe2_production_Config.ini"), "[DISPLAY]\nitem_filter=no\n[UI]\nitem_filter=abc123\n")
            .unwrap();
        std::fs::write(dir.join("Mine.filter"), "Show\n").unwrap();
        std::fs::write(dir.join("OnlineFilters").join("abc123"), SAMPLE).unwrap();
        assert_eq!(active(&dir).as_deref(), Some("abc123"));
        let files = list(&dir);
        assert_eq!(files.len(), 2);
        assert_eq!((files[0].name.as_str(), files[0].online), ("Mine", false));
        assert_eq!((files[1].name.as_str(), files[1].online), ("my strict", true));
        assert!(is_active(&files[1], "abc123") && !is_active(&files[0], "abc123"));
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(file_name("Pover - a/b: c?"), "Pover - a b c.filter");
    }

    #[test]
    fn saves_only_over_its_own_files() {
        let dir = std::env::temp_dir().join(format!("pover-filter-save-{}", std::process::id()));
        let backups = dir.join("backups");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("Mine.filter"), "Show\n").unwrap();
        let f = Filter::parse(SAMPLE);
        let text = f.to_file("from my strict");
        assert!(text.starts_with("# Made with Pover from my strict\r\n#Online Item Filter\r\n"));
        assert!(matches!(save(&text, &dir, "Mine.filter", &backups, "1"), Err(SaveError::NotOurs)));
        assert_eq!(std::fs::read_to_string(dir.join("Mine.filter")).unwrap(), "Show\n");
        let name = saved_name("my strict");
        assert_eq!(name, "Pover - my strict.filter");
        for stamp in ["1", "2", "3", "4", "5", "6", "7"] {
            save(&text, &dir, &name, &backups, stamp).unwrap();
        }
        assert!(made_by_pover(&dir.join(&name)));
        assert_eq!(std::fs::read_dir(&backups).unwrap().count(), BACKUPS, "the first save had nothing to back up");
        assert!(
            !backups.join("Pover - my strict 1.filter").exists() && backups.join("Pover - my strict 6.filter").exists()
        );
        assert!(std::fs::read_dir(&dir).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().ends_with("tmp")));

        let store = dir.join("store").join("source.filter");
        let again = import(&dir.join("Mine.filter"), &store).unwrap();
        assert_eq!((again.to_text(), std::fs::read_to_string(&store).unwrap()), ("Show\n".into(), "Show\n".into()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn changes_fold_together() {
        let mv = |from: &str, to: &str| Change::Move {
            list: "currency".into(),
            base: "Chaos Orb".into(),
            from: from.into(),
            to: to.into(),
        };
        let mut c = Vec::new();
        add_change(&mut c, mv("t2", "t1"));
        add_change(&mut c, mv("t1", "t3"));
        assert_eq!(c, [mv("t2", "t3")]);
        add_change(&mut c, mv("t3", "t2"));
        assert!(c.is_empty(), "back where it was");
        let show = |show| Change::Show { list: "currency".into(), tier: "t3".into(), show };
        add_change(&mut c, show(true));
        add_change(&mut c, show(false));
        assert_eq!(c, [show(false)]);
        let look = |style| Change::Style { list: "currency".into(), tier: "t3".into(), style };
        add_change(&mut c, look(Style { font_size: Some(40), ..Style::default() }));
        add_change(&mut c, look(Style { text: Some([1, 2, 3, 255]), ..Style::default() }));
        assert_eq!(c[1], look(Style { font_size: Some(40), text: Some([1, 2, 3, 255]), ..Style::default() }));
        assert_eq!(list_label("currency->splinter"), "Currency › Splinters");
        assert_eq!(list_label("rr->jewelleryeg"), "Rares › Jewellery (endgame)");
        assert_eq!(list_label("rr->somethingnew"), "Rares › Somethingnew");
    }

    /// A real filter (`POVER_FILTER`, a path) reads and writes back the same, and has tier lists.
    #[test]
    #[ignore]
    fn real_filter_round_trips() {
        let path = std::env::var("POVER_FILTER").expect("POVER_FILTER");
        let text = std::fs::read_to_string(path).unwrap();
        let f = Filter::parse(&text);
        let back = f.to_text();
        if let Some((n, (a, b))) = text.split('\n').zip(back.split('\n')).enumerate().find(|(_, (a, b))| a != b) {
            panic!("line {}: {a:?} became {b:?}", n + 1);
        }
        assert_eq!(back.len(), text.len());
        let lists = f.tier_lists();
        assert!(lists.len() > 10, "{} lists", lists.len());
        for l in &lists {
            println!(
                "{}: {}",
                l.list,
                l.tiers.iter().map(|t| format!("{} ({})", t.name, t.bases.len())).collect::<Vec<_>>().join(", ")
            );
        }
    }
}
