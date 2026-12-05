//! Pover's own text in English or Brazilian Portuguese.
//!
//! The English text is the key: `tr!("Price checks")` gives "Consultas de preço" when the app is in Portuguese.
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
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
];

static LANG: AtomicU8 = AtomicU8::new(0);

static PT: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    let mut all = HashMap::new();
    for (part, text) in PT_BR {
        match serde_json::from_str::<HashMap<String, String>>(text) {
            Ok(map) => all.extend(map),
            Err(err) => log::error!("data/i18n/pt-BR/{part}.json: {err}"),
        }
    }
    all
});

/// Pover's language. The windows draw again with it at their next render.
pub fn set_lang(lang: Lang) {
    LANG.store(lang as u8, Ordering::Relaxed);
}

pub fn lang() -> Lang {
    if LANG.load(Ordering::Relaxed) == Lang::Pt as u8 { Lang::Pt } else { Lang::En }
}

/// The text in Pover's language (the English text when it has no translation).
pub fn text(en: &'static str) -> &'static str {
    match lang() {
        Lang::En => en,
        Lang::Pt => PT.get(en).map_or(en, String::as_str),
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
    fn every_text_has_its_translation() {
        let mut missing = Vec::new();
        for (en, file) in used_texts() {
            match PT.get(&en) {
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
