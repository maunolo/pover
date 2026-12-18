//! Pover's own text in English or Brazilian Portuguese.
//!
//! The English text is the key: `tr!("Price checks")` gives "Checagens de preço" when the app is in Portuguese.
//! With arguments, `tr!("{} listed", n)` fills the `{}` in order; a translation can reorder them with `{0}`, `{1}`.
//! Arguments go in as they print (`Display`), so numbers are formatted before (`format_number(v)`), never with
//! `{:.1}` inside the text.
//!
//! The Portuguese text lives in `data/i18n/pt-BR/*.json` (English → Portuguese), one file per part of the app. A
//! test checks that every `tr!` text of both crates has its translation, with the same number of `{}`.
//!
//! Game text (item, modifier, area and boss names) is not translated here: it follows the game client's language.

use std::collections::HashMap;
use std::fmt::Display;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU8, Ordering};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    #[default]
    En,
    Pt,
}

impl Lang {
    /// The language's own name, for the picker.
    pub fn name(self) -> &'static str {
        match self {
            Self::En => "English",
            Self::Pt => "Português (Brasil)",
        }
    }
}

/// The Portuguese catalogs, by part of the app.
const PT_BR: &[(&str, &str)] = &[
    ("app", include_str!("../../../data/i18n/pt-BR/app.json")),
    ("campaign", include_str!("../../../data/i18n/pt-BR/campaign.json")),
    ("maps", include_str!("../../../data/i18n/pt-BR/maps.json")),
    ("regex", include_str!("../../../data/i18n/pt-BR/regex.json")),
    ("price", include_str!("../../../data/i18n/pt-BR/price.json")),
    ("core", include_str!("../../../data/i18n/pt-BR/core.json")),
    ("craft", include_str!("../../../data/i18n/pt-BR/craft.json")),
    ("build", include_str!("../../../data/i18n/pt-BR/build.json")),
    ("filter", include_str!("../../../data/i18n/pt-BR/filter.json")),
];

/// Game words inside the Portuguese text, written `{g:waystone}`: they follow the game client, so a player on the
/// English client reads "Waystone" in a Portuguese sentence, as the game shows it. `{g:waystone:pl}` is the plural;
/// `:l` writes the Portuguese word in lower case (English game words keep the game's capitals).
/// (key, English, English plural, Portuguese, Portuguese plural)
pub const GAME_TERMS: &[(&str, &str, &str, &str, &str)] = &[
    ("waystone", "Waystone", "Waystones", "Pedra-guia", "Pedras-guia"),
    ("tablet", "Tablet", "Tablets", "Tábua", "Tábuas"),
    ("relic", "Relic", "Relics", "Relíquia", "Relíquias"),
    ("rune", "Rune", "Runes", "Runa", "Runas"),
    ("soul_core", "Soul Core", "Soul Cores", "Núcleo d'Alma", "Núcleos d'Alma"),
    ("idol", "Idol", "Idols", "Ídolo", "Ídolos"),
    ("essence", "Essence", "Essences", "Essência", "Essências"),
    ("omen", "Omen", "Omens", "Presságio", "Presságios"),
    ("gem", "Gem", "Gems", "Gema", "Gemas"),
    ("charm", "Charm", "Charms", "Patuá", "Patuás"),
    ("flask", "Flask", "Flasks", "Frasco", "Frascos"),
    ("currency", "Currency", "Currencies", "Moeda", "Moedas"),
    ("spirit", "Spirit", "Spirit", "Espírito", "Espírito"),
    ("hideout", "Hideout", "Hideouts", "Esconderijo", "Esconderijos"),
    // The campaign's permanent bonuses, as their item tooltips name them.
    ("cold_res", "Cold Resistance", "Cold Resistance", "Resistência a Frio", "Resistência a Frio"),
    ("fire_res", "Fire Resistance", "Fire Resistance", "Resistência a Fogo", "Resistência a Fogo"),
    ("lightning_res", "Lightning Resistance", "Lightning Resistance", "Resistência a Raios", "Resistência a Raios"),
    ("max_life", "Maximum Life", "Maximum Life", "Vida Máxima", "Vida Máxima"),
    ("max_mana", "Maximum Mana", "Maximum Mana", "Mana Máxima", "Mana Máxima"),
    ("quality", "Quality", "Quality", "Qualidade", "Qualidade"),
    // An item's own defences, as its tooltip names them (Runic Ward is 1.0's: its Portuguese word is a guess).
    ("armour", "Armour", "Armour", "Armadura", "Armadura"),
    ("evasion_rating", "Evasion Rating", "Evasion Rating", "Evasão", "Evasão"),
    ("energy_shield", "Energy Shield", "Energy Shield", "Escudo de Energia", "Escudo de Energia"),
    ("runic_ward", "Runic Ward", "Runic Ward", "Proteção Rúnica", "Proteção Rúnica"),
    ("block_chance", "Block chance", "Block chance", "Chance de Bloqueio", "Chance de Bloqueio"),
    ("item_level", "Item Level", "Item Levels", "Nível do Item", "Níveis do Item"),
    ("unique", "Unique", "Uniques", "Único", "Únicos"),
    ("rare", "Rare", "Rares", "Raro", "Raros"),
    ("magic", "Magic", "Magic", "Mágico", "Mágicos"),
    ("normal", "Normal", "Normal", "Normal", "Normais"),
    ("corrupted", "Corrupted", "Corrupted", "Corrompido", "Corrompidos"),
    ("twice_corrupted", "Twice Corrupted", "Twice Corrupted", "Corrompido Duas Vezes", "Corrompidos Duas Vezes"),
    ("desecrated", "Desecrated", "Desecrated", "Profanado", "Profanados"),
    ("fractured", "Fractured", "Fractured", "Fraturado", "Fraturados"),
    ("unidentified", "Unidentified", "Unidentified", "Não identificado", "Não identificados"),
    ("fragment", "Fragment", "Fragments", "Fragmento", "Fragmentos"),
    ("abyssal_bone", "Abyssal Bone", "Abyssal Bones", "Osso Abissal", "Ossos Abissais"),
    ("uncut_gem", "Uncut Gem", "Uncut Gems", "Gema Bruta", "Gemas Brutas"),
    ("lineage_gem", "Lineage Gem", "Lineage Gems", "Gema de Linhagem", "Gemas de Linhagem"),
    ("expedition", "Expedition", "Expedition", "Expedição", "Expedição"),
    ("delirium", "Delirium", "Delirium", "Delírio", "Delírio"),
    ("breach", "Breach", "Breaches", "Fenda", "Fendas"),
    ("ritual", "Ritual", "Rituals", "Ritual", "Rituais"),
    ("abyss", "Abyss", "Abysses", "Abismo", "Abismos"),
    // Conquerors of Wraeclast's reforging (1.0). The Portuguese client's words aren't published yet: a guess.
    ("forgemark", "Forgemark", "Forgemarks", "Marca de Forja", "Marcas de Forja"),
    ("greater_forgemark", "Greater Forgemark", "Greater Forgemarks", "Marca de Forja Maior", "Marcas de Forja Maiores"),
    (
        "perfect_forgemark",
        "Perfect Forgemark",
        "Perfect Forgemarks",
        "Marca de Forja Perfeita",
        "Marcas de Forja Perfeitas",
    ),
    (
        "upgrading_forgemark",
        "Upgrading Forgemark",
        "Upgrading Forgemarks",
        "Marca de Forja de Aprimoramento",
        "Marcas de Forja de Aprimoramento",
    ),
    ("bloodmark", "Bloodmark", "Bloodmarks", "Marca de Sangue", "Marcas de Sangue"),
    ("bloodforged", "Bloodforged", "Bloodforged", "Forjado em Sangue", "Forjados em Sangue"),
    ("reforging_bench", "Forgemaster's Bench", "Forgemaster's Benches", "Bancada de Reforja", "Bancadas de Reforja"),
    // Where the game picks its loot filter.
    ("filter_option", "Options → Game → Item Filter", "", "Opções → Jogo → Filtro de Itens", ""),
];

static LANG: AtomicU8 = AtomicU8::new(0);
static GAME: AtomicU8 = AtomicU8::new(0);

fn read_catalogs() -> HashMap<String, String> {
    let mut all = HashMap::new();
    for (part, text) in PT_BR {
        match serde_json::from_str::<HashMap<String, String>>(text) {
            Ok(map) => all.extend(map),
            Err(err) => log::error!("data/i18n/pt-BR/{part}.json: {err}"),
        }
    }
    all
}

/// The Portuguese text with its game words in the game client's language.
fn catalog_for(game: Lang) -> HashMap<String, String> {
    read_catalogs().into_iter().map(|(en, pt)| (en, game_words(&pt, game))).collect()
}

static PT_EN_GAME: LazyLock<HashMap<String, String>> = LazyLock::new(|| catalog_for(Lang::En));
static PT_PT_GAME: LazyLock<HashMap<String, String>> = LazyLock::new(|| catalog_for(Lang::Pt));

/// Puts the game words in place of their `{g:...}` markers.
fn game_words(text: &str, game: Lang) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("{g:") {
        out.push_str(&rest[..at]);
        let Some(end) = rest[at..].find('}') else { break };
        let mut parts = rest[at + 3..at + end].split(':');
        let key = parts.next().unwrap_or_default();
        let forms: Vec<&str> = parts.collect();
        match GAME_TERMS.iter().find(|t| t.0 == key) {
            Some(&(_, en, en_pl, pt, pt_pl)) => {
                let plural = forms.contains(&"pl");
                let word = match (game, plural) {
                    (Lang::En, false) => en.to_string(),
                    (Lang::En, true) => en_pl.to_string(),
                    (Lang::Pt, false) => pt.to_string(),
                    (Lang::Pt, true) => pt_pl.to_string(),
                };
                out.push_str(&if game == Lang::Pt && forms.contains(&"l") { word.to_lowercase() } else { word });
            }
            None => out.push_str(&rest[at..at + end + 1]),
        }
        rest = &rest[at + end + 1..];
    }
    out.push_str(rest);
    out
}

/// A text with `{g:...}` game words (data written in Portuguese, such as the campaign bonuses), with the words in
/// the game client's language.
pub fn game_text(text: &str) -> String {
    if text.contains("{g:") { game_words(text, game_lang()) } else { text.to_string() }
}

/// A game word of [`GAME_TERMS`] ("item_level", "essence"...) in the game client's language.
pub fn game_word(key: &str) -> String {
    term(key, false)
}

/// The plural of a game word of [`GAME_TERMS`].
pub fn game_word_plural(key: &str) -> String {
    term(key, true)
}

fn term(key: &str, plural: bool) -> String {
    let Some(&(_, en, en_pl, pt, pt_pl)) = GAME_TERMS.iter().find(|t| t.0 == key) else { return key.to_string() };
    match (game_lang(), plural) {
        (Lang::En, false) => en,
        (Lang::En, true) => en_pl,
        (Lang::Pt, false) => pt,
        (Lang::Pt, true) => pt_pl,
    }
    .to_string()
}

/// Pover's language. The windows draw again with it at their next render.
pub fn set_lang(lang: Lang) {
    LANG.store(lang as u8, Ordering::Relaxed);
}

/// A number Pover wrote ("0.88", "12.5%") with the app language's decimal mark: a comma in Portuguese.
pub fn decimal(text: &str) -> String {
    if lang() == Lang::Pt { text.replace('.', ",") } else { text.to_string() }
}

pub fn lang() -> Lang {
    if LANG.load(Ordering::Relaxed) == Lang::Pt as u8 { Lang::Pt } else { Lang::En }
}

/// The game client's language: the game words of Pover's Portuguese text follow it.
pub fn set_game_lang(lang: Lang) {
    GAME.store(lang as u8, Ordering::Relaxed);
}

pub fn game_lang() -> Lang {
    if GAME.load(Ordering::Relaxed) == Lang::Pt as u8 { Lang::Pt } else { Lang::En }
}

/// The text in Pover's language (the English text when it has no translation).
pub fn text(en: &'static str) -> &'static str {
    match (lang(), game_lang()) {
        (Lang::En, _) => en,
        (Lang::Pt, Lang::En) => PT_EN_GAME.get(en).map_or(en, String::as_str),
        (Lang::Pt, Lang::Pt) => PT_PT_GAME.get(en).map_or(en, String::as_str),
    }
}

/// The text in Pover's language with its `{}` (or `{0}`, `{1}`...) filled.
pub fn format(en: &'static str, args: &[&dyn Display]) -> String {
    fill(text(en), args)
}

fn fill(template: &str, args: &[&dyn Display]) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut next = 0;
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open].replace("}}", "}"));
        let after = &rest[open + 1..];
        // "{{" is a brace.
        if let Some(tail) = after.strip_prefix('{') {
            out.push('{');
            rest = tail;
            continue;
        }
        let Some(close) = after.find('}') else {
            out.push_str(&rest[open..]);
            return out;
        };
        let inner = &after[..close];
        let index = if inner.is_empty() {
            next += 1;
            Some(next - 1)
        } else {
            inner.parse::<usize>().ok()
        };
        match index.and_then(|i| args.get(i)) {
            Some(arg) => out.push_str(&arg.to_string()),
            None => out.push_str(&rest[open..open + close + 2]),
        }
        rest = &after[close + 1..];
    }
    out.push_str(&rest.replace("}}", "}"));
    out
}

/// Pover's text in the chosen language: `tr!("Search")` (a `&'static str`), `tr!("{} listed", n)` (a `String`).
#[macro_export]
macro_rules! tr {
    ($en:literal) => {
        $crate::i18n::text($en)
    };
    ($en:literal, $($arg:expr),+ $(,)?) => {
        $crate::i18n::format($en, &[$(&$arg as &dyn ::std::fmt::Display),+])
    };
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn fills_in_order_or_by_number() {
        assert_eq!(fill("{} listed", &[&12]), "12 listed");
        assert_eq!(fill("{} of {}", &[&"a", &"b"]), "a of b");
        assert_eq!(fill("{1} de {0}", &[&"a", &"b"]), "b de a");
        assert_eq!(fill("{{literal}} {}", &[&1]), "{literal} 1");
        assert_eq!(fill("missing {}", &[]), "missing {}");
    }

    /// Placeholders of a text: how many `{}`, or the highest `{n}` + 1.
    fn slots(text: &str) -> usize {
        let plain = text.matches("{}").count();
        let numbered = regex::Regex::new(r"\{(\d+)\}").unwrap();
        let top = numbered.captures_iter(text).filter_map(|c| c[1].parse::<usize>().ok()).max();
        plain.max(top.map_or(0, |t| t + 1))
    }

    /// Every `tr!` text in both crates, with the file it is in.
    fn used_texts() -> Vec<(String, String)> {
        let call = regex::Regex::new(r#"\btr!\(\s*"((?:[^"\\]|\\.)*)""#).unwrap();
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut out = Vec::new();
        let mut dirs = vec![root.join("pover-core/src"), root.join("pover/src")];
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(&dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    dirs.push(path);
                } else if path.extension().is_some_and(|e| e == "rs") && !path.ends_with("i18n.rs") {
                    let source = std::fs::read_to_string(&path).unwrap();
                    for c in call.captures_iter(&source) {
                        let text = c[1].replace("\\\"", "\"").replace("\\n", "\n").replace("\\\\", "\\");
                        out.push((text, path.display().to_string()));
                    }
                }
            }
        }
        out
    }

    #[test]
    fn game_words_follow_the_client() {
        let pt = "Copie uma {g:waystone}; {g:waystone:pl:l} e {g:tablet:pl} ({g:nothing})";
        assert_eq!(game_words(pt, Lang::En), "Copie uma Waystone; Waystones e Tablets ({g:nothing})");
        assert_eq!(game_words(pt, Lang::Pt), "Copie uma Pedra-guia; pedras-guia e Tábuas ({g:nothing})");
    }

    #[test]
    fn every_game_word_is_known() {
        let marker = regex::Regex::new(r"\{g:([a-z_]+)[^}]*\}").unwrap();
        let mut unknown = Vec::new();
        for (en, pt) in read_catalogs() {
            for c in marker.captures_iter(&pt) {
                if !GAME_TERMS.iter().any(|t| t.0 == &c[1]) {
                    unknown.push(format!("{en:?}: {}", &c[0]));
                }
            }
        }
        assert!(unknown.is_empty(), "unknown game words:\n{}", unknown.join("\n"));
    }

    #[test]
    fn every_text_has_its_translation() {
        let pt_catalog = read_catalogs();
        let mut missing = Vec::new();
        for (en, file) in used_texts() {
            match pt_catalog.get(&en) {
                None => missing.push(format!("{file}: {en:?}")),
                Some(pt) if slots(pt) != slots(&en) => missing.push(format!("{file}: {en:?} → {pt:?} (placeholders)")),
                Some(_) => {}
            }
        }
        missing.sort();
        missing.dedup();
        assert!(
            missing.is_empty(),
            "{} texts without a Portuguese translation:\n{}",
            missing.len(),
            missing.join("\n")
        );
    }

    #[test]
    fn catalogs_agree_with_each_other() {
        let mut seen: HashMap<String, (String, &str)> = HashMap::new();
        let mut clashes = Vec::new();
        for (part, text) in PT_BR {
            let map: HashMap<String, String> = serde_json::from_str(text).unwrap_or_else(|e| panic!("{part}: {e}"));
            for (en, pt) in map {
                if let Some((other, other_part)) = seen.get(&en)
                    && *other != pt
                {
                    clashes.push(format!("{en:?}: {other_part} {other:?} / {part} {pt:?}"));
                }
                seen.insert(en, (pt, part));
            }
        }
        assert!(clashes.is_empty(), "the same text translated twice:\n{}", clashes.join("\n"));
    }
}
