//! Reads the text PoE2 puts in the clipboard when an item is copied.
//! - Ctrl+C: basic text.
//! - Ctrl+Alt+C: advanced text, with `{ Prefix Modifier "Name" (Tier: N) — Tags }` headers and `45(40-49)` ranges.

use std::sync::LazyLock;

use regex::Regex;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModKind {
    Prefix,
    Suffix,
    Implicit,
    Unique,
    Rune,
    Enchant,
    Desecrated,
    Explicit,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ItemMod {
    pub kind: ModKind,
    pub name: Option<String>,
    pub tier: Option<u32>,
    pub tags: Option<String>,
    /// Lines as shown in game: ranges reduced to the rolled value ("45(40-49)%" → "45%").
    pub lines: Vec<String>,
    /// The same lines with their roll ranges, as Ctrl+Alt+C copies them ("45(40-49)%").
    pub ranged: Vec<String>,
    /// Header said "Fractured ..." / "Desecrated ..." (advanced copy only).
    pub fractured: bool,
    pub desecrated: bool,
    /// Added by crafting (shown as "C" in game, "(crafted)" or a "Crafted" header when copied).
    pub crafted: bool,
}

impl ItemMod {
    fn new(kind: ModKind) -> Self {
        Self {
            kind,
            name: None,
            tier: None,
            tags: None,
            lines: Vec::new(),
            ranged: Vec::new(),
            fractured: false,
            desecrated: false,
            crafted: false,
        }
    }

    /// Adds a copied line (tag already stripped).
    fn push_line(&mut self, line: &str) {
        let line = LEGACY_RANGE.replace_all(line, "");
        self.lines.push(RANGE.replace_all(&line, "$1").into_owned());
        self.ranged.push(line.into_owned());
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ParsedItem {
    pub item_class: String,
    pub rarity: String,
    pub name: String,
    pub base: String,
    pub item_level: Option<u32>,
    pub quality: Option<u32>,
    pub level_req: Option<u32>,
    /// The attributes it needs, as the tooltip writes them after the level ("85 Str, 85 Dex"); empty for none.
    pub attr_req: String,
    /// Augment sockets ("Sockets: S S").
    pub sockets: u32,
    pub properties: Vec<(String, String)>,
    pub mods: Vec<ItemMod>,
    /// Corrupted once or twice.
    pub corrupted: bool,
    /// Corrupted again by an Architect's Orb ("Twice Corrupted").
    pub twice_corrupted: bool,
    pub unidentified: bool,
    pub mirrored: bool,
    pub sanctified: bool,
    /// The augment that forged the item ("Forged by the Ire of Aldur" → "Ire of Aldur").
    pub forged: Option<String>,
    /// Copied with Ctrl+Alt+C (modifier headers present).
    pub advanced: bool,
}

impl ParsedItem {
    pub fn property(&self, label: &str) -> Option<&str> {
        self.properties.iter().find(|(l, _)| l == label).map(|(_, v)| v.as_str())
    }

    pub fn is_waystone(&self) -> bool {
        let w = |s: &str| s.to_lowercase().contains("waystone");
        w(&self.item_class) || w(&self.base)
    }

    /// Name used to look the item up: the unique name, or the base.
    pub fn lookup_name(&self) -> &str {
        if (self.rarity == "Unique" && !self.unidentified) || self.base.is_empty() { &self.name } else { &self.base }
    }
}

/// Quick check that a text is an item copied in game.
pub fn looks_like_item(text: &str) -> bool {
    text.lines().any(|l| l.starts_with("Item Class: ")) && text.lines().any(|l| l.starts_with("Rarity: "))
}

static HEADER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)^\{\s*([A-Za-z ]*?)\s*Modifier(?:\s+"([^"]+)")?(?:\s*\((?:Tier|Rank):\s*(\d+)\))?(?:\s*—\s*(.+?))?\s*\}$"#).unwrap()
});
static ENHANCEMENT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^\{\s*(Corruption Enhancement|Enhancement)\s*(?:—\s*(.+?))?\s*\}$").unwrap());
static RANGE: LazyLock<Regex> =
    // A range may have signs: "+23(-40-+40)% to Fire Resistance" (Ventor's Gamble). A value that doesn't roll, changed
    // by a corruption, shows the one it had: "45(50)%".
    LazyLock::new(|| Regex::new(r"([+-]?\d+(?:\.\d+)?)\([+-]?\d+(?:\.\d+)?(?:[-–][+-]?\d+(?:\.\d+)?)?\)").unwrap());
static LEGACY_RANGE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s*\((?:[^\d()\s]+)-(?:[^\d()\s]+)\)").unwrap());
static SUFFIX_TAG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\s\((implicit|rune|enchant|desecrated|crafted|fractured)\)$").unwrap());
static REQ_LINE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(Level|Str|Dex|Int|Strength|Dexterity|Intelligence): (\d+)").unwrap());
static REQ_LEVEL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"Level (\d+)").unwrap());
static BASIC_MOD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\d|\((implicit|rune|enchant|crafted|desecrated|fractured)\)$").unwrap());

fn header_kind(words: &str) -> ModKind {
    let w = words.to_lowercase();
    if w.contains("prefix") {
        ModKind::Prefix
    } else if w.contains("suffix") {
        ModKind::Suffix
    } else if w.contains("implicit") {
        ModKind::Implicit
    } else if w.contains("unique") {
        ModKind::Unique
    } else if w.contains("rune") {
        ModKind::Rune
    } else if w.contains("enchant") {
        ModKind::Enchant
    } else if w.contains("desecrated") {
        ModKind::Desecrated
    } else {
        ModKind::Explicit
    }
}

/// Strips the "(implicit)"-style tag of a copied line and returns it ("implicit", "crafted"...).
fn clean_suffix(line: &str) -> (String, Option<String>) {
    let Some(m) = SUFFIX_TAG.captures(line) else {
        return (line.to_string(), None);
    };
    (line[..m.get(0).unwrap().start()].to_string(), Some(m[1].to_lowercase()))
}

fn tag_kind(tag: &str) -> ModKind {
    match tag {
        "implicit" => ModKind::Implicit,
        "rune" => ModKind::Rune,
        "enchant" => ModKind::Enchant,
        "desecrated" => ModKind::Desecrated,
        _ => ModKind::Explicit,
    }
}

pub fn parse_item(raw: &str) -> Option<ParsedItem> {
    let text = raw.replace('\r', "");
    let text = text.trim();
    if !text.lines().any(|l| l.starts_with("Item Class: ")) {
        return None;
    }
    let mut sections: Vec<Vec<&str>> = vec![Vec::new()];
    for line in text.lines() {
        let l = line.trim();
        if l == "--------" {
            sections.push(Vec::new());
        } else {
            sections.last_mut().unwrap().push(l);
        }
    }
    sections.retain(|s| !s.is_empty());

    let head = sections.first().cloned().unwrap_or_default();
    let get = |k: &str| {
        let prefix = format!("{k}: ");
        head.iter().find_map(|l| l.strip_prefix(prefix.as_str())).unwrap_or("").to_string()
    };
    let names: Vec<&str> =
        head.iter().copied().filter(|l| !l.starts_with("Item Class: ") && !l.starts_with("Rarity: ")).collect();
    let mut item = ParsedItem {
        item_class: get("Item Class"),
        rarity: get("Rarity"),
        name: names.first().copied().unwrap_or("").to_string(),
        base: names.get(1).copied().unwrap_or("").to_string(),
        ..Default::default()
    };

    let mut after_item_level = false;
    for sec in sections.iter().skip(1) {
        // "Forged by the Ire of Aldur": a note above the augment lines, not a modifier.
        let mut sec = sec.clone();
        sec.retain(|l| match l.strip_prefix("Forged by ") {
            Some(by) => {
                item.forged = Some(by.trim_start_matches("the ").to_string());
                false
            }
            None => true,
        });
        let sec = &sec;
        if sec.is_empty() {
            continue;
        }
        let first = sec[0];
        if sec.len() == 1 {
            let flag = match first {
                "Corrupted" => Some(&mut item.corrupted),
                "Twice Corrupted" => {
                    item.twice_corrupted = true;
                    Some(&mut item.corrupted)
                }
                "Unidentified" => Some(&mut item.unidentified),
                "Mirrored" => Some(&mut item.mirrored),
                "Sanctified" => Some(&mut item.sanctified),
                _ => None,
            };
            if let Some(f) = flag {
                *f = true;
                continue;
            }
        }
        if let Some(lv) = first.strip_prefix("Item Level: ") {
            item.item_level = lv.trim().parse().ok();
            after_item_level = true;
            continue;
        }
        if let Some(rest) = first.strip_prefix("Requires: ") {
            // PoE2 single line: "Requires: Level 55, 30 Str, 20 Int"
            item.level_req = REQ_LEVEL.captures(rest).and_then(|c| c[1].parse().ok());
            item.attr_req = rest
                .split(", ")
                .filter(|p| !p.trim().starts_with("Level "))
                .map(str::trim)
                .collect::<Vec<_>>()
                .join(", ");
            continue;
        }
        if first == "Requirements:" || first.starts_with("Requires ") {
            for l in &sec[1..] {
                if let Some(m) = REQ_LINE.captures(l) {
                    if &m[1] == "Level" {
                        item.level_req = m[2].parse().ok();
                    } else {
                        if !item.attr_req.is_empty() {
                            item.attr_req.push_str(", ");
                        }
                        item.attr_req.push_str(&format!("{} {}", &m[2], &m[1][..3]));
                    }
                }
            }
            continue;
        }
        if let Some(rest) = first.strip_prefix("Sockets: ") {
            item.sockets = rest.split_whitespace().count() as u32;
            continue;
        }
        if first.starts_with("Note: ") {
            continue;
        }

        // Advanced modifier section (Ctrl+Alt+C).
        if sec.iter().any(|l| l.starts_with('{')) {
            item.advanced = true;
            let mut cur: Option<usize> = None;
            for l in sec {
                if let Some(m) = ENHANCEMENT.captures(l) {
                    item.mods
                        .push(ItemMod { tags: m.get(2).map(|t| t.as_str().into()), ..ItemMod::new(ModKind::Enchant) });
                    cur = Some(item.mods.len() - 1);
                    continue;
                }
                if let Some(h) = HEADER.captures(l) {
                    let words = h.get(1).map_or("", |m| m.as_str()).to_lowercase();
                    item.mods.push(ItemMod {
                        name: h.get(2).map(|m| m.as_str().into()),
                        tier: h.get(3).and_then(|m| m.as_str().parse().ok()),
                        tags: h.get(4).map(|m| m.as_str().into()),
                        fractured: words.contains("fractured"),
                        desecrated: words.contains("desecrated"),
                        crafted: words.contains("crafted"),
                        ..ItemMod::new(header_kind(&words))
                    });
                    cur = Some(item.mods.len() - 1);
                    continue;
                }
                if l.starts_with('{') && l.ends_with('}') {
                    // Header format we do not know: keeps its text out of the previous modifier.
                    item.mods.push(ItemMod::new(ModKind::Explicit));
                    cur = Some(item.mods.len() - 1);
                    continue;
                }
                if l.starts_with('(') && l.ends_with(')') {
                    continue; // explanatory game text
                }
                let idx = *cur.get_or_insert_with(|| {
                    item.mods.push(ItemMod::new(ModKind::Explicit));
                    item.mods.len() - 1
                });
                let (clean, tag) = clean_suffix(l.trim_end_matches(" — Unscalable Value"));
                let m = &mut item.mods[idx];
                match tag.as_deref() {
                    Some("crafted") => m.crafted = true,
                    Some("fractured") => m.fractured = true,
                    Some("desecrated") => m.desecrated = true,
                    _ => {}
                }
                m.push_line(&clean);
            }
            continue;
        }

        // Properties (before Item Level): "Armour: 120 (augmented)".
        if !after_item_level {
            for l in sec {
                let Some((label, value)) = l.split_once(':') else {
                    continue;
                };
                let value = value.trim().replace(" (augmented)", "").replace(" (unmet)", "");
                if value.is_empty() {
                    continue;
                }
                if label == "Quality" {
                    item.quality = value.chars().filter(char::is_ascii_digit).collect::<String>().parse().ok();
                } else {
                    item.properties.push((label.to_string(), value));
                }
            }
            continue;
        }

        // Basic Ctrl+C: modifier lines without headers.
        if sec.iter().all(|l| BASIC_MOD.is_match(l)) {
            for l in sec {
                let (clean, tag) = clean_suffix(l);
                let default = if item.rarity == "Unique" { ModKind::Unique } else { ModKind::Explicit };
                let kind = tag.as_deref().map_or(default, tag_kind);
                let mut m = ItemMod {
                    crafted: tag.as_deref() == Some("crafted"),
                    fractured: tag.as_deref() == Some("fractured"),
                    desecrated: tag.as_deref() == Some("desecrated"),
                    ..ItemMod::new(kind)
                };
                m.push_line(&clean);
                item.mods.push(m);
            }
        }
    }

    // One name line (a normal or magic item, or one unidentified): the base is in it, after the words for quality
    // and a magic item's affix names.
    if item.base.is_empty() && matches!(item.rarity.as_str(), "Normal" | "Magic" | "Rare" | "Unique") {
        let base = if item.rarity == "Magic" { magic_base(&item) } else { item.name.clone() };
        item.base = without_name_prefixes(&base).to_string();
    }
    Some(item)
}

/// Words the game puts before the base type in a name line that shows only the base (a normal item, or one
/// unidentified): "Superior" for quality, "Exceptional" for a normal item with more quality than usual (over 20%)
/// or an extra augment socket. The trade site knows the base alone. ("Runeforged" and "Runemastered" are part of
/// base types the site lists. "Exceptional Verisium" is a currency: currency names stay whole.)
const NAME_PREFIXES: [&str; 2] = ["Superior ", "Exceptional "];

/// The base type in a name line that shows only the base: "Exceptional Masked Greathelm" → "Masked Greathelm".
pub fn without_name_prefixes(name: &str) -> &str {
    let mut rest = name;
    while let Some(r) = NAME_PREFIXES.iter().find_map(|p| rest.strip_prefix(p)) {
        rest = r;
    }
    rest
}

/// A magic item has a single name line ("Prefix Base of Suffix"): strip the affix names.
fn magic_base(item: &ParsedItem) -> String {
    let mut base = item.name.clone();
    for m in &item.mods {
        let Some(name) = &m.name else { continue };
        if m.kind == ModKind::Prefix
            && let Some(rest) = base.strip_prefix(&format!("{name} "))
        {
            base = rest.to_string();
        }
        if m.kind == ModKind::Suffix
            && let Some(rest) = base.strip_suffix(&format!(" {name}"))
        {
            base = rest.to_string();
        }
    }
    base.trim().to_string()
}

/// The item classes 1.0 split Shields into. They are all still Shields (as are Bucklers, a class of their own).
pub const SHIELD_CLASSES: [&str; 3] = ["Tower Shields", "Crest Shields", "Targes"];

/// Whether data that names an item class (`data_class`) covers an item of this class: the same class, or
/// "Shields" from data made before 1.0 for one of the classes Shields were split into.
pub fn covers_class(data_class: &str, item_class: &str) -> bool {
    data_class == item_class || (data_class == "Shields" && SHIELD_CLASSES.contains(&item_class))
}

static TABLET: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[A-Za-z]+ Tablet\b").unwrap());
static RELIC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[A-Za-z]+ Relic\b").unwrap());
static JEWEL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(Time-Lost )?\b(Ruby|Emerald|Sapphire|Diamond)\b").unwrap());

/// poe2db page that lists the modifiers for this item: "Body_Armours_dex", "Bows", "Overseer Tablet"...
pub fn modifiers_page(item: &ParsedItem) -> String {
    let cls = item.item_class.trim();
    if cls.is_empty() {
        return String::new();
    }
    let source = if item.base.is_empty() { &item.name } else { &item.base };
    let pattern = match cls {
        "Tablet" | "Tablets" => Some(&*TABLET),
        "Relic" | "Relics" => Some(&*RELIC),
        "Jewel" | "Jewels" => Some(&*JEWEL),
        _ => None,
    };
    if let Some(m) = pattern.and_then(|re| re.find(source)) {
        return m.as_str().to_string();
    }
    if !matches!(cls, "Body Armours" | "Helmets" | "Gloves" | "Boots" | "Shields") {
        return cls.to_string();
    }
    let has = |p: &str| item.properties.iter().any(|(l, _)| l.starts_with(p));
    let attrs: Vec<&str> = [("Armour", "str"), ("Evasion", "dex"), ("Energy Shield", "int")]
        .into_iter()
        .filter(|(p, _)| has(p))
        .map(|(_, a)| a)
        .collect();
    if attrs.is_empty() { cls.to_string() } else { format!("{cls}_{}", attrs.join("_")) }
}

/// Percent-encodes everything but unreserved URL characters.
pub fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

pub fn wiki_url(page: &str) -> String {
    format!("https://www.poe2wiki.net/index.php?search={}", encode(page))
}

pub fn poe2db_url(page: &str) -> String {
    format!("https://poe2db.tw/us/{}", encode(&page.replace(' ', "_")))
}

/// Craft of Exile with the item imported. Items the character cannot use carry a warning that breaks the import.
pub fn craft_of_exile_url(raw: &str) -> String {
    static CANNOT_USE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"-{8}\nYou cannot use this item[^\n]*\n?").unwrap());
    let clean = raw.replace("\r\n", "\n");
    let clean = CANNOT_USE.replace_all(&clean, "");
    let base = "https://www.craftofexile.com/?game=poe2";
    if !looks_like_item(&clean) || clean.len() > 20_000 {
        base.to_string()
    } else {
        format!("{base}&eimport={}", encode(clean.trim()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOW: &str = "Item Class: Bows
Rarity: Rare
Grim Bane
Expert Shortbow
--------
Physical Damage: 40-80
Critical Hit Chance: 5.00%
--------
Requires: Level 55, 30 Dex
--------
Item Level: 70
--------
{ Prefix Modifier \"Tempered\" (Tier: 2) — Damage, Physical, Attack }
45(40-49)% increased Physical Damage
{ Suffix Modifier \"of Skill\" (Tier: 4) — Attack, Speed }
12(11-13)% increased Attack Speed
--------
Corrupted";

    #[test]
    fn parses_advanced_copy() {
        let it = parse_item(BOW).unwrap();
        assert_eq!(it.item_class, "Bows");
        assert_eq!(it.rarity, "Rare");
        assert_eq!(it.name, "Grim Bane");
        assert_eq!(it.base, "Expert Shortbow");
        assert_eq!(it.item_level, Some(70));
        assert_eq!((it.level_req, it.attr_req.as_str()), (Some(55), "30 Dex"));
        assert!(it.advanced && it.corrupted);
        assert_eq!(it.mods.len(), 2);
        assert_eq!(it.mods[0].kind, ModKind::Prefix);
        assert_eq!(it.mods[0].tier, Some(2));
        assert_eq!(it.mods[0].lines, vec!["45% increased Physical Damage"]);
        assert_eq!(it.mods[0].ranged, vec!["45(40-49)% increased Physical Damage"]);
        assert_eq!(it.property("Physical Damage"), Some("40-80"));
        assert_eq!(modifiers_page(&it), "Bows");
        assert_eq!(it.lookup_name(), "Expert Shortbow");
    }

    #[test]
    fn parses_basic_copy_and_defence_pages() {
        let text = "Item Class: Body Armours\nRarity: Magic\nSturdy Leather Vest of the Fox\n--------\nEvasion Rating: 120 (augmented)\n--------\nItem Level: 30\n--------\n+15 to Dexterity\n12% increased Evasion Rating";
        let it = parse_item(text).unwrap();
        assert_eq!(it.mods.len(), 2);
        assert!(!it.advanced);
        assert_eq!(it.property("Evasion Rating"), Some("120"));
        assert_eq!(modifiers_page(&it), "Body Armours_dex");
    }

    #[test]
    fn the_base_without_the_words_for_quality() {
        let helm = parse_item(
            "Item Class: Helmets\nRarity: Normal\nExceptional Masked Greathelm\n--------\nQuality: +25% (augmented)\n\
             Armour: 210 (augmented)\n--------\nRequires: Level 65, 86 Str\n--------\nSockets: S S S\n--------\n\
             Item Level: 81",
        )
        .unwrap();
        assert_eq!((helm.name.as_str(), helm.base.as_str()), ("Exceptional Masked Greathelm", "Masked Greathelm"));
        assert_eq!(helm.lookup_name(), "Masked Greathelm");
        let belt =
            parse_item("Item Class: Belts\nRarity: Normal\nSuperior Heavy Belt\n--------\nQuality: +12% (augmented)")
                .unwrap();
        assert_eq!(belt.base, "Heavy Belt");
        let plain = parse_item("Item Class: Belts\nRarity: Normal\nHeavy Belt\n--------\nItem Level: 40").unwrap();
        assert_eq!(plain.base, "Heavy Belt");
        // Unidentified: the one name line is the base, a unique's too.
        let unid = parse_item(
            "Item Class: Rings\nRarity: Unique\nSuperior Gold Ring\n--------\nQuality: +5%\n--------\nUnidentified",
        )
        .unwrap();
        assert_eq!((unid.base.as_str(), unid.lookup_name()), ("Gold Ring", "Gold Ring"));
        let magic = parse_item(
            "Item Class: Rings\nRarity: Magic\nShining Gold Ring of the Fox\n--------\nItem Level: 50\n--------\n\
             { Prefix Modifier \"Shining\" }\n+10 to Accuracy Rating\n{ Suffix Modifier \"of the Fox\" }\n+8 to Dexterity",
        )
        .unwrap();
        assert_eq!(magic.base, "Gold Ring");
        // A currency's name stays whole.
        let verisium = parse_item(
            "Item Class: Stackable Currency\nRarity: Currency\nExceptional Verisium\n--------\nStack Size: 1/10",
        )
        .unwrap();
        assert_eq!((verisium.base.as_str(), verisium.lookup_name()), ("", "Exceptional Verisium"));
    }

    #[test]
    fn rejects_non_items_and_builds_urls() {
        assert!(parse_item("hello").is_none());
        assert!(looks_like_item(BOW));
        assert_eq!(poe2db_url("Expert Shortbow"), "https://poe2db.tw/us/Expert_Shortbow");
        assert!(craft_of_exile_url(BOW).starts_with("https://www.craftofexile.com/?game=poe2&eimport=Item%20Class"));
    }
}
