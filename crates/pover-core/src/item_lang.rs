//! Items copied on a Portuguese game client, rewritten in English so the item parser, the waystone reader and the
//! price check read them as usual. A port of Guia do Exilado's `item-lang.ts`.
//!
//! - Fixed labels and values (Item Class, Rarity, Item Level, Corrupted...): the client's own texts, in a table.
//! - Modifiers: the Portuguese text is found in the trade site's Portuguese stat list (br.pathofexile.com), and the
//!   English text with the same id (the ids are the same in both languages) gets the item's numbers.
//! - Class, base, unique and item names: poe2db's Portuguese names (`data/names-pt.json`), and the trade site's item
//!   lists in both languages.
//!
//! Lines that cannot be translated stay as they came: they never stop the item from being read.

use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, OnceLock};

use regex::Regex;
use serde::Deserialize;

use crate::trade_data::has_words;

const NAMES_PT: &str = include_str!("../../../data/names-pt.json");

/// Hangul filler: the game pads some lines with it.
const FILLER: char = '\u{3164}';

/// The first line of an item copied on a Portuguese client.
pub fn is_pt_item(text: &str) -> bool {
    text.lines().any(|l| l.trim_start().starts_with("Classe do Item: "))
}

#[derive(Deserialize)]
struct NamesFile {
    #[serde(default)]
    classes: HashMap<String, String>,
    #[serde(default)]
    bases: HashMap<String, String>,
    #[serde(default)]
    uniques: HashMap<String, String>,
    #[serde(default)]
    items: HashMap<String, String>,
}

/// One of the trade site's lists (`/api/trade2/data/stats`, `items` or `static`).
#[derive(Deserialize, Default)]
struct Groups {
    #[serde(default)]
    result: Vec<Group>,
}

#[derive(Deserialize, Default)]
struct Group {
    #[serde(default)]
    id: String,
    #[serde(default)]
    entries: Vec<Entry>,
}

#[derive(Deserialize, Default, Clone)]
struct Entry {
    id: Option<String>,
    name: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
    text: Option<String>,
}

impl Entry {
    fn label(&self) -> &str {
        self.name.as_deref().or(self.kind.as_deref()).or(self.text.as_deref()).unwrap_or("")
    }
}

/// A Portuguese modifier text and the English text of the same trade id (or one line of each).
struct StatCand {
    pt: String,
    en: String,
    /// One of the site's pseudo mods (sums of several modifiers).
    pseudo: bool,
    pt_re: OnceLock<Option<Regex>>,
    en_re: OnceLock<Option<Regex>>,
}

impl StatCand {
    fn pt_regex(&self) -> Option<&Regex> {
        self.pt_re.get_or_init(|| template_regex(&self.pt)).as_ref()
    }

    fn en_regex(&self) -> Option<&Regex> {
        self.en_re.get_or_init(|| template_regex(&self.en)).as_ref()
    }
}

/// The trade site's modifier texts in both languages, crossed by id.
#[derive(Default)]
struct Stats {
    cands: Vec<StatCand>,
    /// Normalized Portuguese text → candidates.
    by_pt: HashMap<String, Vec<usize>>,
    /// Normalized English text → candidates, the pseudo mods last: they share some texts with real modifiers.
    by_en: HashMap<String, Vec<usize>>,
    /// Trade id → its candidates (the whole text, then its lines).
    by_id: HashMap<String, Vec<usize>>,
}

impl Stats {
    fn from_lists(pt: &Groups, en: &Groups) -> Stats {
        let en_by_id: HashMap<&str, &str> = en
            .result
            .iter()
            .flat_map(|g| &g.entries)
            .filter_map(|e| Some((e.id.as_deref()?, e.text.as_deref()?)))
            .collect();
        let mut stats = Stats::default();
        for e in pt.result.iter().flat_map(|g| &g.entries) {
            let (Some(id), Some(text)) = (e.id.as_deref(), e.text.as_deref()) else {
                continue;
            };
            let Some(en) = en_by_id.get(id) else {
                continue;
            };
            stats.add(id, text, en);
            // A modifier of several lines: the item has them one per line.
            let (pl, el): (Vec<&str>, Vec<&str>) = (text.split('\n').collect(), en.split('\n').collect());
            if pl.len() > 1 && pl.len() == el.len() {
                for (p, e) in pl.iter().zip(&el) {
                    stats.add(id, p, e);
                }
            }
        }
        stats
    }

    fn add(&mut self, id: &str, pt: &str, en: &str) {
        let key = stat_key(pt);
        let found = self
            .by_pt
            .get(&key)
            .and_then(|list| list.iter().copied().find(|&i| self.cands[i].pt == pt && self.cands[i].en == en));
        let i = match found {
            Some(i) => i,
            None => {
                let i = self.cands.len();
                let pseudo = id.starts_with("pseudo.");
                self.cands.push(StatCand {
                    pt: pt.to_string(),
                    en: en.to_string(),
                    pseudo,
                    pt_re: OnceLock::new(),
                    en_re: OnceLock::new(),
                });
                self.by_pt.entry(key).or_default().push(i);
                let list = self.by_en.entry(stat_key(en)).or_default();
                if !list.iter().any(|&j| self.cands[j].pt == pt) {
                    let at = if pseudo {
                        list.len()
                    } else {
                        list.iter().position(|&j| self.cands[j].pseudo).unwrap_or(list.len())
                    };
                    list.insert(at, i);
                }
                i
            }
        };
        let ids = self.by_id.entry(id.to_string()).or_default();
        if !ids.contains(&i) {
            ids.push(i);
        }
    }
}

/// What the translation needs. Without the trade site's lists (`offline`) only the labels and the names are
/// translated, and the modifier lines stay in Portuguese.
#[derive(Default)]
pub struct PtDicts {
    stats: Stats,
    /// Portuguese → English.
    classes: HashMap<String, String>,
    bases: HashMap<String, String>,
    uniques: HashMap<String, String>,
    items: HashMap<String, String>,
    /// Items, gems, uniques and currencies of the trade site's lists, Portuguese → English.
    names: HashMap<String, String>,
    /// The site's exact English name (with apostrophes) by the name without them, in lowercase.
    exact: HashMap<String, String>,
    /// The Portuguese name by the English one without apostrophes, in lowercase.
    en_names: HashMap<String, String>,
}

impl PtDicts {
    /// The labels and poe2db's names only: no modifier is translated.
    pub fn offline() -> &'static PtDicts {
        static OFFLINE: LazyLock<PtDicts> = LazyLock::new(|| {
            let mut d = PtDicts::default();
            d.add_names();
            d
        });
        &OFFLINE
    }

    /// From the trade site's stat, item and static lists in Portuguese and in English (their JSON).
    pub fn from_trade(
        pt_stats: &str,
        en_stats: &str,
        pt_items: &str,
        en_items: &str,
        pt_static: &str,
        en_static: &str,
    ) -> Result<PtDicts, String> {
        let read = |what: &str, text: &str| -> Result<Groups, String> {
            serde_json::from_str(text).map_err(|e| format!("trade {what} list: {e}"))
        };
        let mut d = PtDicts::default();
        d.add_names();
        d.stats = Stats::from_lists(&read("stats", pt_stats)?, &read("stats", en_stats)?);
        let mut names = HashMap::new();
        pair_names(&read("items", en_items)?, &read("items", pt_items)?, &mut names);
        pair_names(&read("static", en_static)?, &read("static", pt_static)?, &mut names);
        for (pt, en) in &names {
            d.exact.insert(plain_name(en), en.clone());
            d.en_names.entry(plain_name(en)).or_insert_with(|| pt.clone());
        }
        d.names = names;
        Ok(d)
    }

    fn add_names(&mut self) {
        let file: NamesFile = serde_json::from_str(NAMES_PT).expect("data/names-pt.json is valid");
        for m in [&file.uniques, &file.bases, &file.items] {
            for (en, pt) in m {
                self.en_names.entry(plain_name(en)).or_insert_with(|| pt.clone());
            }
        }
        let rev = |m: HashMap<String, String>| m.into_iter().map(|(en, pt)| (pt, en)).collect();
        self.classes = rev(file.classes);
        self.bases = rev(file.bases);
        self.uniques = rev(file.uniques);
        self.items = rev(file.items);
    }

    /// Whether the modifier lists are in (not `offline`).
    pub fn has_stats(&self) -> bool {
        !self.stats.cands.is_empty()
    }

    /// The English name of a Portuguese item name (unique, base, item or currency).
    fn name(&self, pt: &str) -> Option<String> {
        let en = self
            .uniques
            .get(pt)
            .or_else(|| self.bases.get(pt))
            .or_else(|| self.items.get(pt))
            .or_else(|| self.names.get(pt))?;
        Some(self.exact.get(&plain_name(en)).unwrap_or(en).clone())
    }
}

/// poe2db names have no apostrophe ("Alphas Howl"); the trade site needs the exact name ("Alpha's Howl").
fn plain_name(en: &str) -> String {
    en.to_lowercase().replace(['’', '\''], "")
}

// ---------------------------------------------------------------- modifiers

static RANGE: LazyLock<Regex> =
    // The value before a corruption too: "45(50)%".
    LazyLock::new(|| Regex::new(r"\([+-]?\d+(?:\.\d+)?(?:[-–][+-]?\d+(?:\.\d+)?)?\)").unwrap());
static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[+-]?\d+(?:\.\d+)?").unwrap());
static SPACES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").unwrap());

/// Numbers become "#" (alike for the item and the site) and the case goes: the key both texts are looked up by.
pub fn stat_key(text: &str) -> String {
    let s = text.replace(FILLER, "");
    let s = RANGE.replace_all(&s, "");
    let s = s.replace('#', "0");
    let s = NUMBER.replace_all(&s, "#");
    SPACES.replace_all(&s, " ").trim().to_lowercase()
}

/// A number of the item, with its range when there is one ("45(40-49)").
const NUM: &str = r"([+-]?\d+(?:\.\d+)?(?:\([^)]*\))?)";

/// A pattern that reads a trade site text ("Dano físico aumentado em #%") filled with an item's numbers: one group
/// per "#". The sign before a "#" comes with the item's number, so the text's own is dropped (not the "-" of "#-#").
fn template_regex(template: &str) -> Option<Regex> {
    let t = template.replace(FILLER, "");
    let t = SPACES.replace_all(&t, " ");
    let parts: Vec<&str> = t.trim().split('#').collect();
    let last = parts.len() - 1;
    let src = parts
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let p = if i < last && (i == 0 || p.chars().count() > 1) {
                p.strip_suffix('+').or_else(|| p.strip_suffix('-')).unwrap_or(p)
            } else {
                p
            };
            regex::escape(p).replace(' ', r"\s+")
        })
        .collect::<Vec<_>>()
        .join(NUM);
    Regex::new(&format!("(?i)^{src}$")).ok()
}

static SUFFIX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\s\((implícito|runa|melhoria|profanado|criado|rompido|implicit|rune|enchant|desecrated|crafted|fractured)\)$")
        .unwrap()
});
static COLOURS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s*\((?:[^\d()\s]+)-(?:[^\d()\s]+)\)").unwrap());
static UNSCALABLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+—\s+Valor não escalável$").unwrap());
static REDUCED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\breduzid([oa]s?)\b").unwrap());
static INCREASED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bincreased\b").unwrap());
static PLURAL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b(\p{L}{3,})s\b").unwrap());
static SIGNED_HASH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\+?#").unwrap());

/// The client sometimes writes the tag in Portuguese ("(runa)"), sometimes already in English ("(rune)").
fn suffix_kind(word: &str) -> &'static str {
    match word.to_lowercase().as_str() {
        "implícito" | "implicit" => "implicit",
        "runa" | "rune" => "rune",
        "melhoria" | "enchant" => "enchant",
        "profanado" | "desecrated" => "desecrated",
        "criado" | "crafted" => "crafted",
        _ => "fractured",
    }
}

/// The English text of a Portuguese modifier with the same numbers, if the line is known.
fn mod_line(text: &str, d: &PtDicts) -> Option<String> {
    let text = text.trim();
    for c in d.stats.by_pt.get(&stat_key(text))?.iter().map(|&i| &d.stats.cands[i]) {
        let Some(m) = c.pt_regex().and_then(|re| re.captures(text)) else {
            continue;
        };
        // "-7% de dano" may be "7% less Damage": with "-#" in the Portuguese text the number goes in unsigned.
        let inverted = c.pt.contains("-#");
        // "+12% de vida de monstro" is "12% more Monster Life": a "+" the English text has no room for goes.
        let plus: Vec<bool> = c.pt.match_indices('#').map(|(at, _)| c.pt[..at].ends_with('+')).collect();
        let mut values: Vec<String> = (1..m.len()).filter_map(|i| m.get(i)).map(|n| n.as_str().to_string()).collect();
        let wanted = c.en.matches('#').count();
        // "Área contém 1 caixa-forte adicional": a number fixed in the Portuguese text is a "#" in the English one.
        if values.len() < wanted {
            let fixed: Vec<String> = NUMBER.find_iter(text).map(|n| n.as_str().to_string()).collect();
            if fixed.len() == wanted {
                values = fixed;
            }
        }
        let mut i = 0;
        let filled = SIGNED_HASH.replace_all(&c.en, |h: &regex::Captures| {
            i += 1;
            let Some(v) = values.get(i - 1) else {
                return "#".to_string();
            };
            if inverted {
                v.trim_start_matches('-').to_string()
            } else if !h[0].starts_with('+') && plus.get(i - 1).copied().unwrap_or(false) {
                v.trim_start_matches('+').to_string()
            } else {
                v.clone()
            }
        });
        return Some(filled.into_owned());
    }
    None
}

/// A modifier line: the English text of the same id, with the item's numbers, and its tag.
fn translate_mod_line(line: &str, d: &PtDicts) -> String {
    let clean = line.replace(FILLER, "");
    let clean = clean.trim();
    let (mut body, mut suffix) = (clean.to_string(), String::new());
    if let Some(m) = SUFFIX.captures(clean) {
        body = clean[..m.get(0).unwrap().start()].to_string();
        suffix = format!(" ({})", suffix_kind(&m[1]));
    }
    // "Legado de Prata(Ametista-Topázio)": the colours are not part of the modifier's text.
    body = COLOURS.replace(&body, "").into_owned();
    let mut unscalable = "";
    if let Some(m) = UNSCALABLE.find(&body) {
        body.truncate(m.start());
        unscalable = " — Unscalable Value";
    }
    let filled = mod_line(&body, d)
        // "Tem 2 espaços de patuá" on the item, "Tem # espaço de patuá" on the site: the words in the singular.
        .or_else(|| mod_line(&PLURAL.replace_all(&body, "$1"), d))
        // "Alcance de projétil reduzido em 50%": the site only has the "aumentado" text ("reduced" is the same id).
        .or_else(|| {
            let increased = REDUCED.is_match(&body).then(|| mod_line(&REDUCED.replace(&body, "aumentad$1"), d))??;
            Some(INCREASED.replace(&increased, "reduced").into_owned())
        });
    match filled {
        Some(en) => format!("{en}{unscalable}{suffix}"),
        None => line.to_string(),
    }
}

// ---------------------------------------------------------------- back to Portuguese

static EN_REDUCED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\breduced\b").unwrap());
static AUMENTADO: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\baumentad([oa]s?)\b").unwrap());
static PT_HASH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"([+-]?)#").unwrap());

impl PtDicts {
    /// A modifier line (English, as Pover reads it) the way the Portuguese client writes it: by its trade id when
    /// known, else by its text. A line with no Portuguese text comes back as it is.
    pub fn pt_stat(&self, text: &str, trade_id: Option<&str>) -> String {
        let clean = text.replace(FILLER, "");
        let clean = SPACES.replace_all(&clean, " ");
        let clean = clean.trim();
        let by_id = trade_id.and_then(|id| self.stats.by_id.get(id)).into_iter().flatten();
        let by_text = self.stats.by_en.get(&stat_key(clean)).into_iter().flatten();
        for &i in by_id.chain(by_text) {
            if let Some(done) = fill_pt(&self.stats.cands[i], clean) {
                return done;
            }
        }
        // "50% reduced Projectile Range": the site only has its "increased" text.
        if EN_REDUCED.is_match(clean) {
            let increased = EN_REDUCED.replace(clean, "increased").into_owned();
            let pt = self.pt_stat(&increased, trade_id);
            if pt != increased {
                return AUMENTADO.replace(&pt, "reduzid$1").into_owned();
            }
        }
        text.to_string()
    }

    /// An item, base or currency name as the Portuguese client writes it.
    pub fn pt_name(&self, en: &str) -> Option<&str> {
        self.en_names.get(&plain_name(en)).map(String::as_str)
    }

    /// An item class as the Portuguese client writes it ("Bows" → "Arcos").
    pub fn pt_class(&self, en: &str) -> Option<&str> {
        self.classes.iter().find(|(_, e)| *e == en).map(|(pt, _)| pt.as_str())
    }
}

/// The Portuguese text of a candidate with the numbers of `text` (its English text filled in), if it is that text.
fn fill_pt(c: &StatCand, text: &str) -> Option<String> {
    let m = c.en_regex()?.captures(text)?;
    let values: Vec<&str> = (1..m.len()).filter_map(|i| m.get(i)).map(|v| v.as_str()).collect();
    if c.pt.matches('#').count() != values.len() {
        return None;
    }
    let mut i = 0;
    let done = PT_HASH.replace_all(&c.pt, |h: &regex::Captures| {
        let v = values[i];
        i += 1;
        if v.starts_with(['+', '-']) { v.to_string() } else { format!("{}{v}", &h[1]) }
    });
    // The site writes some texts in the singular ("Tem # espaço de patuá"); with more than one, the game doesn't.
    let many = values.len() == 1
        && NUMBER.find(values[0]).and_then(|n| n.as_str().parse::<f64>().ok()).is_some_and(|n| n.abs() > 1.0);
    Some(if many { done.replace("espaço de patuá", "espaços de patuá") } else { done.into_owned() })
}

/// Labels of Pover's own lines that items don't have as "Key: value" lines, English → Portuguese.
const EXTRA_LABELS: &[(&str, &str)] = &[
    // The client's own "Sockets" line.
    ("Augment Sockets", "Encaixes"),
    ("Total DPS", "DPS Total"),
    ("Elemental DPS", "DPS Elemental"),
    ("Physical DPS", "DPS Físico"),
    ("Block", "Chance de Bloqueio"),
    ("Pack Size", "Tamanho de Grupos de Monstros"),
    ("Gold Found", "Ouro Encontrado"),
    ("Evasion Rating", "Evasão"),
    ("Requires", "Requer"),
];

/// A property label as the Portuguese client writes it ("Armour" → "Armadura").
pub fn pt_label(en: &str) -> Option<&'static str> {
    LABELS
        .iter()
        .find(|(_, e)| *e == en)
        .map(|(p, _)| *p)
        .or_else(|| EXTRA_LABELS.iter().find(|(e, _)| *e == en).map(|(_, p)| *p))
}

/// A property line as the Portuguese client writes it ("Armour: 147" → "Armadura: 147").
pub fn pt_property(text: &str) -> String {
    let Some((label, value)) = text.split_once(':') else {
        return text.to_string();
    };
    let Some(pt) = pt_label(label.trim()) else {
        return text.to_string();
    };
    if label.trim() == "Requires" {
        return format!("{pt}:{}", pt_requirements(value));
    }
    // A weapon's DPS with its hits ("Physical DPS: 80 · hit 43-80"): the hits in the label's language too.
    format!("{pt}:{}", value.replace("· hit ", "· acerto "))
}

/// Requirements as the Portuguese client writes them ("Level 55, 30 Dex" → "Nível 55, 30 Des").
pub fn pt_requirements(text: &str) -> String {
    let text = text.replace("Level", "Nível");
    EN_ATTR
        .replace_all(&text, |c: &regex::Captures| match &c[1] {
            "Str" => "For",
            "Dex" => "Des",
            _ => "Int",
        })
        .into_owned()
}

static EN_ATTR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b(Str|Dex|Int)\b").unwrap());

// ---------------------------------------------------------------- headers and properties

/// "Key: value" labels, Portuguese → English.
const LABELS: &[(&str, &str)] = &[
    ("Classe do Item", "Item Class"),
    ("Raridade", "Rarity"),
    ("Nível do Item", "Item Level"),
    ("Nível da Pedra-guia", "Waystone Tier"),
    ("Tamanho da Pilha", "Stack Size"),
    ("Encaixes", "Sockets"),
    ("Qualidade", "Quality"),
    ("Dano Físico", "Physical Damage"),
    ("Dano Elemental", "Elemental Damage"),
    ("Dano Elétrico", "Lightning Damage"),
    ("Dano de Frio", "Cold Damage"),
    ("Dano de Fogo", "Fire Damage"),
    ("Dano de Caos", "Chaos Damage"),
    ("Chance de Golpe Crítico", "Critical Hit Chance"),
    ("Ataques por Segundo", "Attacks per Second"),
    ("Armadura", "Armour"),
    ("Evasão", "Evasion"),
    ("Escudo de Energia", "Energy Shield"),
    ("Chance de Bloqueio", "Block chance"),
    ("Espaços de Patuás", "Charm Slots"),
    ("Salvaguarda Rúnica", "Runic Ward"),
    ("Espírito", "Spirit"),
    ("Tempo de Recarregamento", "Reload Time"),
    ("Concede Habilidade", "Grants Skill"),
    ("Nota", "Note"),
    ("Nível", "Level"),
    ("Renascimentos Disponíveis", "Revives Available"),
    ("Tamanho de Grupos de Monstros", "Monster Pack Size"),
    ("Monstros Mágicos", "Magic Monsters"),
    ("Monstros Raros", "Rare Monsters"),
    ("Chance de obtenção de Pedra-guia", "Waystone Drop Chance"),
    ("Raridade de Itens", "Item Rarity"),
    ("Raridade de Monstros", "Monster Rarity"),
    ("Efetividade do Monstro", "Monster Effectiveness"),
];

fn label(pt: &str) -> Option<&'static str> {
    LABELS.iter().find(|(p, _)| *p == pt).map(|(_, en)| *en)
}

fn rarity(pt: &str) -> Option<&'static str> {
    Some(match pt {
        "Normal" => "Normal",
        "Mágico" => "Magic",
        "Raro" => "Rare",
        "Único" => "Unique",
        "Gema" => "Gem",
        "Moeda" => "Currency",
        _ => return None,
    })
}

fn flag(line: &str) -> Option<&'static str> {
    Some(match line {
        "Corrompido" => "Corrupted",
        "Corrompido Duas Vezes" => "Twice Corrupted",
        "Espelhado" => "Mirrored",
        "Não identificado" | "Não Identificado" | "Sem Identificação" => "Unidentified",
        "Santificado" => "Sanctified",
        _ => return None,
    })
}

fn attribute(pt: &str) -> Option<&'static str> {
    Some(match pt {
        "For" => "Str",
        "Des" => "Dex",
        "Int" => "Int",
        "Força" => "Strength",
        "Destreza" => "Dexterity",
        "Inteligência" => "Intelligence",
        _ => return None,
    })
}

static ENHANCEMENT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^\{\s*Melhoria(\s+de\s+Corrup[çc][ãa]o)?\s*(?:—\s*(.+?))?\s*\}$").unwrap());
static HEADER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)^\{\s*(.*?)\s*(?:"([^"]+)")?\s*(?:\((?:Nível|Nivel|Categoria|Tier|Rank)\s*:\s*(\d+)\))?\s*(?:—\s*(.+?))?\s*\}$"#,
    )
    .unwrap()
});

/// The modifier header of an advanced copy: `{ Modificador de Prefixo "Nome" (Nível: 1) — Tags }` → English.
fn translate_header(line: &str) -> String {
    // "{ Melhoria de Corrupção — Vida }" and "{ Melhoria }": no "Modificador" in them.
    if let Some(m) = ENHANCEMENT.captures(line) {
        let kind = if m.get(1).is_some() { "Corruption Enhancement" } else { "Enhancement" };
        return match m.get(2) {
            Some(tags) => format!("{{ {kind} — {} }}", tags.as_str()),
            None => format!("{{ {kind} }}"),
        };
    }
    let Some(m) = HEADER.captures(line) else {
        return line.to_string();
    };
    let words = m[1].to_lowercase();
    let has = |any: &[&str]| any.iter().any(|w| words.contains(w));
    let origin = if has(&["profan"]) {
        "Desecrated "
    } else if has(&["rompid", "fratur"]) {
        "Fractured "
    } else if has(&["criou", "criado", "mestre"]) {
        "Crafted "
    } else if has(&["essência", "essencia"]) {
        "Essence "
    } else if has(&["corromp"]) {
        "Corrupted "
    } else {
        ""
    };
    let kind = if has(&["prefixo"]) {
        "Prefix Modifier"
    } else if has(&["sufixo"]) {
        "Suffix Modifier"
    } else if has(&["implícito", "implicito"]) {
        "Implicit Modifier"
    } else if has(&["único", "unico"]) {
        "Unique Modifier"
    } else if has(&["runa"]) {
        "Rune Modifier"
    } else if has(&["melhoria"]) {
        "Enchant Modifier"
    } else {
        "Modifier"
    };
    let mut out = format!("{{ {origin}{kind}");
    if let Some(name) = m.get(2) {
        out.push_str(&format!(" \"{}\"", name.as_str()));
    }
    if let Some(tier) = m.get(3) {
        out.push_str(&format!(" (Tier: {})", tier.as_str()));
    }
    if let Some(tags) = m.get(4) {
        out.push_str(&format!(" — {}", tags.as_str()));
    }
    out.push_str(" }");
    out
}

static PROPERTY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^([^:{]+?):\s*(.*)$").unwrap());
static AUGMENTED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\(aumentado\)").unwrap());
static UNMET: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\(n[ãa]o atendido\)").unwrap());

/// "Armadura: 147 (aumentado)" → "Armour: 147 (augmented)".
fn translate_property(line: &str, d: &PtDicts) -> Option<String> {
    let m = PROPERTY.captures(line)?;
    let label = label(m[1].trim())?;
    let value = AUGMENTED.replace_all(&m[2], "(augmented)");
    let mut value = UNMET.replace_all(&value, "(unmet)").into_owned();
    if label == "Rarity" {
        value = rarity(value.trim()).map(String::from).unwrap_or(value);
    }
    if label == "Item Class" {
        value = d.classes.get(value.trim()).cloned().unwrap_or(value);
    }
    Some(format!("{label}: {value}"))
}

/// The English base in a Portuguese name line with words around the base (a magic item's affix names, the words for
/// quality): the longest known base found as whole words in it ("Anel" must not match inside "Anelado").
fn base_in_name(line: &str, d: &PtDicts) -> Option<String> {
    let mut best = "";
    for pt in d.bases.keys() {
        if pt.len() > best.len() && has_words(line, pt) {
            best = pt;
        }
    }
    d.bases.get(best).cloned()
}

static REQ_BLOCK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(Nível|For|Des|Int|Força|Destreza|Inteligência):\s*(\d+)(.*)$").unwrap());
static REQ_EN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(Level|Str|Dex|Int|Strength|Dexterity|Intelligence): ").unwrap());
static REQ_ATTR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b(For|Des|Int)\b").unwrap());
static USES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^Resta(?:m)? (\d+) utiliza[çc](?:ão|ões)$").unwrap());

/// The text of an item copied on a Portuguese client, in the English client's words. Any other text comes back
/// as it is.
pub fn translate(raw: &str, d: &PtDicts) -> String {
    if !is_pt_item(raw) {
        return raw.to_string();
    }
    let text = raw.replace('\r', "");
    let mut out: Vec<String> = Vec::new();
    let mut section = 0;
    let mut item_rarity = String::new();
    let lines: Vec<&str> = text.split('\n').collect();
    for (i, &raw_line) in lines.iter().enumerate() {
        let line = raw_line.trim();
        if line == "--------" {
            section += 1;
            out.push(line.to_string());
            continue;
        }
        if line.is_empty() {
            out.push(raw_line.to_string());
            continue;
        }
        // The header: class, rarity and the names (a unique's or rare's name and base; one line for the others).
        if section == 0 {
            if let Some(p) = translate_property(line, d) {
                if let Some(r) = p.strip_prefix("Rarity: ") {
                    item_rarity = r.to_string();
                }
                out.push(p);
                continue;
            }
            let known = d.name(line);
            // The base line (the header's last) may have words around the base: a magic item's affix names, in
            // Portuguese order, or the words for quality ("Elmo Mascarado Excepcional", "Anel de Ouro Superior").
            // It becomes the English base, or the search by base would find nothing.
            let base_line = lines.get(i + 1).is_none_or(|next| next.trim() == "--------");
            if known.is_none()
                && base_line
                && matches!(item_rarity.as_str(), "Normal" | "Magic" | "Rare" | "Unique")
                && let Some(base) = base_in_name(line, d)
            {
                out.push(base);
                continue;
            }
            // A rare's own name is in no list: it stays.
            out.push(known.unwrap_or_else(|| line.to_string()));
            continue;
        }
        if let Some(f) = flag(line) {
            out.push(f.to_string());
            continue;
        }
        if line.starts_with('{') {
            out.push(translate_header(line));
            continue;
        }
        if line == "Requisitos:" {
            out.push("Requirements:".into());
            continue;
        }
        // "Requer: Nível 55, 30 For, 20 Int" (one line in PoE 2).
        if let Some(rest) = line.strip_prefix("Requer: ") {
            let rest = rest.replace("Nível", "Level");
            let rest = REQ_ATTR.replace_all(&rest, |c: &regex::Captures| attribute(&c[1]).unwrap_or("").to_string());
            out.push(format!("Requires: {rest}"));
            continue;
        }
        // Inside a requirements block: "Nível: 55", "For: 30"...
        if let Some(m) = REQ_BLOCK.captures(line)
            && out.last().is_some_and(|l| l == "Requirements:" || REQ_EN.is_match(l))
        {
            let key = if &m[1] == "Nível" { "Level" } else { attribute(&m[1]).unwrap_or("") };
            out.push(format!("{key}: {}{}", &m[2], &m[3]));
            continue;
        }
        if let Some(p) = translate_property(line, d) {
            out.push(p);
            continue;
        }
        // A tablet's "Restam 8 utilizações" (a pseudo mod on the site, in no modifier list).
        if let Some(m) = USES.captures(line) {
            out.push(format!("{} {} remaining", &m[1], if &m[1] == "1" { "use" } else { "uses" }));
            continue;
        }
        out.push(translate_mod_line(line, d));
    }
    out.join("\n")
}

// ---------------------------------------------------------------- names of the trade lists

/// Pairs the names of the trade site's lists (English and Portuguese), group by group. Entries with an id (the
/// static list) pair by it; the others come in the same order in both languages, give or take a few, and are
/// aligned by their letters (many are alike: Zenith / Zênite).
fn pair_names(en: &Groups, pt: &Groups, out: &mut HashMap<String, String>) {
    for (i, g) in en.result.iter().enumerate() {
        let Some(p) = pt.result.get(i).filter(|p| p.id == g.id) else {
            continue;
        };
        let with_ids = |list: &[Entry]| !list.is_empty() && list.iter().all(|e| e.id.is_some());
        if with_ids(&g.entries) && with_ids(&p.entries) {
            let by_id: HashMap<&str, &Entry> = p.entries.iter().map(|e| (e.id.as_deref().unwrap(), e)).collect();
            for e in &g.entries {
                if let Some(pe) = by_id.get(e.id.as_deref().unwrap()) {
                    add_pair(e, pe, out);
                }
            }
        } else {
            align(&g.entries, &p.entries, out);
        }
    }
}

fn add_pair(en: &Entry, pt: &Entry, out: &mut HashMap<String, String>) {
    for (a, b) in [(&en.name, &pt.name), (&en.kind, &pt.kind), (&en.text, &pt.text)] {
        if let (Some(a), Some(b)) = (a, b) {
            out.entry(b.clone()).or_insert_with(|| a.clone());
        }
    }
}

/// Letters without accents, in lowercase, padded: "  orbe divino ".
fn trigrams(s: &str) -> HashSet<[u8; 3]> {
    let mut t: Vec<u8> = b"  ".to_vec();
    for c in s.to_lowercase().chars() {
        let c = match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            c => c,
        };
        if c.is_ascii_lowercase() || c.is_ascii_digit() || c == ' ' {
            t.push(c as u8);
        }
    }
    t.push(b' ');
    t.windows(3).map(|w| [w[0], w[1], w[2]]).collect()
}

fn similarity(a: &HashSet<[u8; 3]>, b: &HashSet<[u8; 3]>) -> f64 {
    let common = a.intersection(b).count();
    let all = a.len() + b.len() - common;
    if all == 0 { 0.0 } else { common as f64 / all as f64 }
}

/// Needleman-Wunsch in a narrow band: the two lists in the same order, a few entries more or fewer on either side.
fn align(en: &[Entry], pt: &[Entry], out: &mut HashMap<String, String>) {
    const BAND: usize = 12;
    const GAP: f64 = -0.4;
    const NEG: f64 = -1e9;
    let (n, m) = (en.len(), pt.len());
    if n.abs_diff(m) > BAND {
        return;
    }
    let et: Vec<_> = en.iter().map(|e| trigrams(e.label())).collect();
    let pt3: Vec<_> = pt.iter().map(|e| trigrams(e.label())).collect();
    let width = 2 * BAND + 1;
    // Cell (i, j) lives at i * width + (j + BAND - i), for j within BAND of i.
    let cell = |i: usize, j: usize| (j + BAND >= i && j <= i + BAND).then(|| i * width + j + BAND - i);
    let mut score = vec![NEG; (n + 1) * width];
    // 0: none, 1: both, 2: an English entry alone, 3: a Portuguese entry alone.
    let mut step = vec![0u8; (n + 1) * width];
    score[cell(0, 0).unwrap()] = 0.0;
    for i in 0..=n {
        for j in i.saturating_sub(BAND)..=m.min(i + BAND) {
            if i == 0 && j == 0 {
                continue;
            }
            let at = |i: usize, j: usize| cell(i, j).map_or(NEG, |c| score[c]);
            let (mut best, mut mv) = (NEG, 0u8);
            if i > 0 && j > 0 {
                let v = at(i - 1, j - 1) + similarity(&et[i - 1], &pt3[j - 1]) - 0.1;
                if v > best {
                    (best, mv) = (v, 1);
                }
            }
            if i > 0 && at(i - 1, j) + GAP > best {
                (best, mv) = (at(i - 1, j) + GAP, 2);
            }
            if j > 0 && at(i, j - 1) + GAP > best {
                (best, mv) = (at(i, j - 1) + GAP, 3);
            }
            let c = cell(i, j).unwrap();
            score[c] = best;
            step[c] = mv;
        }
    }
    let (mut i, mut j) = (n, m);
    while i > 0 || j > 0 {
        match cell(i, j).map(|c| step[c]) {
            Some(1) => {
                add_pair(&en[i - 1], &pt[j - 1], out);
                i -= 1;
                j -= 1;
            }
            Some(2) => i -= 1,
            Some(3) => j -= 1,
            _ => break,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item::parse_item;

    const PT_STATS: &str = r##"{"result":[{"id":"explicit","entries":[
        {"id":"explicit.stat_1","text":"Adiciona de # a # de dano físico"},
        {"id":"explicit.stat_2","text":"Dano físico aumentado em #%"},
        {"id":"explicit.stat_3","text":"# de vida máxima"},
        {"id":"explicit.stat_4","text":"Tem # espaço de patuá"},
        {"id":"explicit.stat_5","text":"Alcance de projétil aumentado em #%"},
        {"id":"explicit.stat_6","text":"Jogadores são periodicamente amaldiçoados com Grilhões Temporais"},
        {"id":"explicit.stat_7","text":"Ouro encontrado nesta área aumentado em #%"}
    ]}]}"##;
    const EN_STATS: &str = r##"{"result":[{"id":"explicit","entries":[
        {"id":"explicit.stat_1","text":"Adds # to # Physical Damage"},
        {"id":"explicit.stat_2","text":"#% increased Physical Damage"},
        {"id":"explicit.stat_3","text":"# to maximum Life"},
        {"id":"explicit.stat_4","text":"Has # Charm Slot"},
        {"id":"explicit.stat_5","text":"#% increased Projectile Range"},
        {"id":"explicit.stat_6","text":"Players are periodically Cursed with Temporal Chains"},
        {"id":"explicit.stat_7","text":"#% increased Gold found in this Area"}
    ]}]}"##;
    const PT_ITEMS: &str = r#"{"result":[{"id":"accessory","entries":[
        {"type":"Anel de Ouro"},
        {"name":"Laço da Ruína","type":"Anel de Ouro","flags":{"unique":true}}
    ]}]}"#;
    const EN_ITEMS: &str = r#"{"result":[{"id":"accessory","entries":[
        {"type":"Gold Ring"},
        {"name":"Doom Loop","type":"Gold Ring","flags":{"unique":true}}
    ]}]}"#;
    const PT_STATIC: &str = r#"{"result":[{"id":"Currency","entries":[{"id":"divine","text":"Orbe Divino"}]}]}"#;
    const EN_STATIC: &str = r#"{"result":[{"id":"Currency","entries":[{"id":"divine","text":"Divine Orb"}]}]}"#;

    fn dicts() -> PtDicts {
        PtDicts::from_trade(PT_STATS, EN_STATS, PT_ITEMS, EN_ITEMS, PT_STATIC, EN_STATIC).unwrap()
    }

    const BOW: &str = "Classe do Item: Arcos
Raridade: Raro
Ruína Sombria
Arco Recurvo
--------
Qualidade: +20% (aumentado)
Dano Físico: 40-80 (aumentado)
--------
Requer: Nível 55, 30 Des
--------
Nível do Item: 70
--------
{ Modificador de Prefixo \"Temperado\" (Nível: 2) — Dano, Físico, Ataque }
Adiciona de 12(10-15) a 22(20-25) de dano físico
{ Modificador de Prefixo \"Cruel\" (Nível: 1) }
Dano físico aumentado em 160(155-169)%
{ Modificador de Sufixo \"da Raposa\" }
Alcance de projétil reduzido em 10%
Linha que ninguém conhece
--------
Corrompido";

    #[test]
    fn a_portuguese_item_reads_as_english() {
        let en = translate(BOW, &dicts());
        assert!(en.starts_with("Item Class: Bows\nRarity: Rare\nRuína Sombria\n"), "{en}");
        assert!(en.contains("Quality: +20% (augmented)"));
        assert!(en.contains("Physical Damage: 40-80 (augmented)"));
        assert!(en.contains("Requires: Level 55, 30 Dex"));
        assert!(en.contains("Item Level: 70"));
        assert!(en.contains("{ Prefix Modifier \"Temperado\" (Tier: 2) — Dano, Físico, Ataque }"));
        assert!(en.contains("\nAdds 12(10-15) to 22(20-25) Physical Damage\n"));
        assert!(en.contains("\n160(155-169)% increased Physical Damage\n"));
        assert!(en.contains("{ Suffix Modifier \"da Raposa\" }"));
        assert!(en.contains("\n10% reduced Projectile Range\n"), "{en}");
        assert!(en.contains("\nLinha que ninguém conhece\n"));
        assert!(en.ends_with("\nCorrupted"));
        let item = parse_item(&en).unwrap();
        assert_eq!((item.item_class.as_str(), item.rarity.as_str()), ("Bows", "Rare"));
        assert_eq!(item.item_level, Some(70));
        assert!(item.corrupted);
    }

    #[test]
    fn names_and_plural_lines() {
        let d = dicts();
        let ring = "Classe do Item: Anéis\nRaridade: Único\nLaço da Ruína\nAnel de Ouro\n--------\n+45(40-50) de vida máxima\nTem 2 espaços de patuá";
        let en = translate(ring, &d);
        assert!(en.starts_with("Item Class: Rings\nRarity: Unique\nDoom Loop\nGold Ring\n"), "{en}");
        assert!(en.contains("+45(40-50) to maximum Life"), "{en}");
        assert!(en.contains("Has 2 Charm Slot"), "{en}");
        let orb = "Classe do Item: Moedas Empilháveis\nRaridade: Moeda\nOrbe Divino\n--------\nTamanho da Pilha: 3/20";
        assert!(translate(orb, &d).starts_with("Item Class: Stackable Currency\nRarity: Currency\nDivine Orb\n"));
        // A magic item: its base.
        let magic =
            "Classe do Item: Anéis\nRaridade: Mágico\nAnel de Ouro Brilhante da Raposa\n--------\nNível do Item: 50";
        assert!(translate(magic, &d).contains("\nGold Ring\n"));
        // The words for quality come after the base; an unidentified rare's one name line is its base.
        let exceptional =
            "Classe do Item: Anéis\nRaridade: Normal\nAnel de Ouro Excepcional\n--------\nNível do Item: 80";
        assert!(translate(exceptional, &d).contains("\nGold Ring\n"));
        let unid = "Classe do Item: Anéis\nRaridade: Raro\nAnel de Ouro Superior\n--------\nNão Identificado";
        assert!(translate(unid, &d).contains("\nGold Ring\n"), "{}", translate(unid, &d));
        // A rare's own name stays.
        let rare = "Classe do Item: Anéis\nRaridade: Raro\nAnel Sombrio\nAnel de Ouro\n--------\nNível do Item: 80";
        assert!(translate(rare, &d).contains("\nAnel Sombrio\nGold Ring\n"));
    }

    #[test]
    fn back_to_portuguese() {
        let d = dicts();
        assert_eq!(
            d.pt_stat("Adds 12(10-15) to 22 Physical Damage", Some("explicit.stat_1")),
            "Adiciona de 12(10-15) a 22 de dano físico"
        );
        assert_eq!(d.pt_stat("160% increased Physical Damage", None), "Dano físico aumentado em 160%");
        assert_eq!(d.pt_stat("+45 to maximum Life", None), "+45 de vida máxima");
        assert_eq!(d.pt_stat("Has 2 Charm Slot", None), "Tem 2 espaços de patuá");
        assert_eq!(d.pt_stat("10% reduced Projectile Range", None), "Alcance de projétil reduzido em 10%");
        assert_eq!(d.pt_stat("Something new", None), "Something new");
        assert_eq!(d.pt_name("Doom Loop"), Some("Laço da Ruína"));
        assert_eq!(d.pt_name("Gold Ring"), Some("Anel de Ouro"));
        assert_eq!(pt_property("Armour: 147 (augmented)"), "Armadura: 147 (augmented)");
        assert_eq!(pt_property("Physical DPS: 120"), "DPS Físico: 120");
        assert_eq!(pt_property("Physical DPS: 80 · hit 43-80"), "DPS Físico: 80 · acerto 43-80");
        assert_eq!(pt_property("Whatever: 1"), "Whatever: 1");
        assert_eq!(pt_property("Requires: Level 55, 30 Dex, 12 Int"), "Requer: Nível 55, 30 Des, 12 Int");
    }

    #[test]
    fn english_text_stays() {
        let en = "Item Class: Rings\nRarity: Rare\nX\nGold Ring";
        assert_eq!(translate(en, &dicts()), en);
        assert!(!is_pt_item(en));
    }

    #[test]
    fn offline_only_labels_and_names() {
        let d = PtDicts::offline();
        assert!(!d.has_stats());
        let way = "Classe do Item: Pedras-guia\nRaridade: Raro\nRefúgio Sombrio\nPedra-guia (Nível 15)\n--------\nNível da Pedra-guia: 15\n--------\nNível do Item: 79\n--------\nOuro encontrado nesta área aumentado em 20%";
        let en = translate(way, d);
        assert!(en.starts_with("Item Class: Waystones\nRarity: Rare\nRefúgio Sombrio\nWaystone (Tier 15)\n"), "{en}");
        assert!(en.contains("Waystone Tier: 15"));
        assert!(en.ends_with("Ouro encontrado nesta área aumentado em 20%"));
    }

    #[test]
    fn keys_and_templates() {
        assert_eq!(stat_key("+45(40-50) de vida máxima"), "# de vida máxima");
        assert_eq!(stat_key("# de vida máxima"), "# de vida máxima");
        // A fixed value a corruption changed, with the one it had.
        assert_eq!(stat_key("+69(60) de vida máxima"), "# de vida máxima");
        let re = template_regex("Adiciona de # a # de dano físico").unwrap();
        let m = re.captures("Adiciona de 12(10-15) a 22 de dano  físico").unwrap();
        assert_eq!((&m[1], &m[2]), ("12(10-15)", "22"));
        // "#-#" keeps its dash.
        assert!(template_regex("#-# de dano").unwrap().is_match("10-20 de dano"));
    }

    #[test]
    fn headers() {
        assert_eq!(translate_header("{ Melhoria de Corrupção — Vida }"), "{ Corruption Enhancement — Vida }");
        assert_eq!(translate_header("{ Modificador Único }"), "{ Unique Modifier }");
        assert_eq!(
            translate_header("{ Modificador de Sufixo Profanado \"do Abismo\" (Nível: 3) }"),
            "{ Desecrated Suffix Modifier \"do Abismo\" (Tier: 3) }"
        );
    }

    /// Against the real lists: `POVER_TRADE_DIR` holds trade-{stats,items,static}.json and their trade-br-*.json.
    /// `cargo test -p pover-core real_lists -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn real_lists() {
        let dir = std::path::PathBuf::from(std::env::var("POVER_TRADE_DIR").expect("POVER_TRADE_DIR"));
        let read = |f: &str| std::fs::read_to_string(dir.join(f)).unwrap();
        let t = std::time::Instant::now();
        let d = PtDicts::from_trade(
            &read("trade-br-stats.json"),
            &read("trade-stats.json"),
            &read("trade-br-items.json"),
            &read("trade-items.json"),
            &read("trade-br-static.json"),
            &read("trade-static.json"),
        )
        .unwrap();
        println!("built in {:?}: {} stat texts, {} names", t.elapsed(), d.stats.cands.len(), d.names.len());
        // Every explicit modifier, with numbers in it, comes back as its English text.
        let groups = |f: &str| serde_json::from_str::<Groups>(&read(f)).unwrap();
        let (pt, en) = (groups("trade-br-stats.json"), groups("trade-stats.json"));
        let en_by_id: HashMap<_, _> =
            en.result.iter().flat_map(|g| &g.entries).map(|e| (e.id.clone(), e.text.clone())).collect();
        let (mut ok, mut bad) = (0, Vec::new());
        for e in pt.result.iter().filter(|g| g.id == "explicit").flat_map(|g| &g.entries) {
            let (Some(text), Some(Some(en))) = (&e.text, en_by_id.get(&e.id)) else { continue };
            if text.contains('\n') {
                continue;
            }
            let line = text.replace('#', "12");
            let want = en.replace("+#", "12").replace('#', "12");
            let got = translate_mod_line(&line, &d);
            // Several ids can share a Portuguese text: any of their English texts will do.
            let same =
                d.stats.by_pt.get(&stat_key(text)).is_some_and(|c| {
                    c.iter().any(|&i| d.stats.cands[i].en.replace("+#", "12").replace('#', "12") == got)
                });
            // The trade site's texts disagree on "+" signs between languages; the stat match ignores them.
            if got.replace('+', "") == want.replace('+', "") || same {
                ok += 1;
            } else {
                bad.push(format!("{line}  →  {got}  (want {want})"));
            }
        }
        println!("modifiers: {ok} right, {} wrong", bad.len());
        // What the price check does with the English lines: find their trade stat.
        let td = crate::trade_data::TradeData::from_json(
            &read("trade-leagues.json"),
            &read("trade-stats.json"),
            &read("trade-items.json"),
            &read("trade-static.json"),
        )
        .unwrap();
        let (mut found, mut lost) = (0, Vec::new());
        for e in pt.result.iter().filter(|g| g.id == "explicit").flat_map(|g| &g.entries) {
            let Some(text) = e.text.as_ref().filter(|t| !t.contains('\n') && t.contains('#')) else { continue };
            let en = translate_mod_line(&text.replace('#', "12"), &d);
            if td.match_text(&en, &["explicit"], crate::trade_data::Local::Never).is_some() {
                found += 1;
            } else {
                lost.push(en);
            }
        }
        println!("trade stats found for {found} lines, not for {}", lost.len());
        for l in lost.iter().take(10) {
            println!("  {l}");
        }
        // And back: the English line in Portuguese again.
        let (mut back_ok, mut back_bad) = (0, Vec::new());
        for e in pt.result.iter().filter(|g| g.id == "explicit").flat_map(|g| &g.entries) {
            let Some(text) = e.text.as_ref().filter(|t| !t.contains('\n')) else { continue };
            let line = text.replace('#', "12");
            let en = translate_mod_line(&line, &d);
            let back = d.pt_stat(&en, e.id.as_deref());
            let norm = |s: &str| s.replace([FILLER, '+'], "").trim().to_string();
            if norm(&back) == norm(&line) {
                back_ok += 1;
            } else {
                back_bad.push(format!("{line}  →  {en}  →  {back}"));
            }
        }
        println!("back to Portuguese: {back_ok} right, {} wrong", back_bad.len());
        for b in back_bad.iter().take(10) {
            println!("  {b}");
        }
        for b in bad.iter().take(25) {
            println!("  {b}");
        }
        // The aligned names against poe2db's.
        let (mut agree, mut differ) = (0, Vec::new());
        for (pt, en) in &d.bases {
            if let Some(trade) = d.names.get(pt) {
                if trade == en { agree += 1 } else { differ.push(format!("{pt}: {trade} / {en}")) }
            }
        }
        println!("bases: {agree} agree, {} differ", differ.len());
        for x in differ.iter().take(15) {
            println!("  {x}");
        }
        assert!(bad.len() * 50 < ok, "too many modifiers wrong");
    }

    #[test]
    fn lists_out_of_step_still_pair() {
        let e = |s: &str| Entry { kind: Some(s.into()), ..Default::default() };
        let en = ["Zenith Ring", "Gold Ring", "Iron Ring", "Ruby Ring", "Emerald Ring"].map(e);
        let pt = ["Anel do Zênite", "Anel de Ouro", "Anel de Rubi", "Anel de Esmeralda"].map(e);
        let mut out = HashMap::new();
        align(&en, &pt, &mut out);
        assert_eq!(out.get("Anel do Zênite").map(String::as_str), Some("Zenith Ring"));
        assert_eq!(out.get("Anel de Esmeralda").map(String::as_str), Some("Emerald Ring"));
    }
}
