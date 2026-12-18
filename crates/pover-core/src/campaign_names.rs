//! The campaign's names (areas, bosses, quests, people) as the Portuguese game client writes them, from
//! `data/campaign-names-pt.json` (built by `tools/gen_campaign_names_pt.py`). With a Portuguese client the guide
//! names places and bosses as the game shows them; the guide's own text stays in Pover's language.

use std::collections::HashMap;
use std::sync::LazyLock;

use serde::Deserialize;

const NAMES_PT: &str = include_str!("../../../data/campaign-names-pt.json");

#[derive(Deserialize)]
struct NamesFile {
    areas: HashMap<String, String>,
    names: HashMap<String, String>,
}

struct Names {
    /// Area id → Portuguese name.
    areas: HashMap<String, String>,
    /// English name → Portuguese, longest first (so "Blackjaw, the Remnant" goes before "Blackjaw").
    names: Vec<(String, String)>,
}

/// Game words of the guide's text, not names: they change only in Portuguese text ("Activate the waypoint" stays).
const WORDS: [&str; 6] = ["waypoint", "Waypoint", "checkpoint", "Checkpoint", "Waypoints", "Checkpoints"];

static NAMES: LazyLock<Names> = LazyLock::new(|| {
    let file: NamesFile = serde_json::from_str(NAMES_PT).expect("data/campaign-names-pt.json is valid");
    let areas_en: HashMap<String, String> = crate::data::area_names().into_iter().collect();
    let mut names: HashMap<String, String> = file.names;
    // An area's English name gives its Portuguese one too, in text ("Travel to The Red Vale").
    for (id, pt) in &file.areas {
        if let Some(en) = areas_en.get(id) {
            names.entry(en.clone()).or_insert_with(|| pt.clone());
        }
    }
    let mut names: Vec<(String, String)> = names.into_iter().filter(|(en, pt)| en != pt).collect();
    names.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then_with(|| a.0.cmp(&b.0)));
    Names { areas: file.areas, names }
});

/// An area's name in the Portuguese client.
pub fn area(id: &str) -> Option<&'static str> {
    NAMES.areas.get(id).map(String::as_str)
}

/// `text` with the campaign's English names in the Portuguese client's words. In Portuguese text (`pt_text`) the
/// game words go too, and a name's article joins the words before it as Portuguese does ("de" + "O Vale" → "do
/// Vale"); in English text the names go in as the game writes them.
pub fn in_text(text: &str, pt_text: bool) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        let word_start = text[..at].chars().next_back().is_none_or(|c| !c.is_alphanumeric());
        let found = word_start
            .then(|| {
                NAMES.names.iter().find(|(en, _)| {
                    rest.starts_with(en.as_str())
                        && rest[en.len()..].chars().next().is_none_or(|c| !c.is_alphanumeric())
                        && (pt_text || !WORDS.contains(&en.as_str()))
                })
            })
            .flatten();
        match found {
            Some((en, pt)) => {
                if pt_text {
                    join_article(&mut out, pt);
                } else {
                    // A proper name in an English sentence: without its Portuguese article, which would read as a
                    // stray capital mid-sentence ("to O Vale Vermelho" → "to Vale Vermelho").
                    drop_the(&mut out, pt);
                    out.push_str(without_article(pt));
                }
                at += en.len();
            }
            None => {
                let c = rest.chars().next().unwrap_or_default();
                out.push(c);
                at += c.len_utf8();
            }
        }
    }
    out
}

/// In English text, the English "the" before a Portuguese name that has its own article ("A Tumba da Consorte") goes,
/// as the article does: "enter the Tomb of the Consort" → "enter Tumba da Consorte", not "the A Tumba".
fn drop_the(out: &mut String, name: &str) {
    if !name.split_once(' ').is_some_and(|(a, _)| matches!(a, "O" | "A" | "Os" | "As")) {
        return;
    }
    let before = out.trim_end_matches(' ');
    let Some(start) = before.strip_suffix("the").or_else(|| before.strip_suffix("The")).map(str::len) else {
        return;
    };
    if out[..start].chars().next_back().is_none_or(|c| !c.is_alphanumeric()) {
        out.truncate(start);
    }
}

/// "O Vale Vermelho" → "Vale Vermelho"; a name without an article stays.
fn without_article(name: &str) -> &str {
    name.split_once(' ').filter(|(a, _)| matches!(*a, "O" | "A" | "Os" | "As")).map_or(name, |(_, rest)| rest)
}

/// Puts a Portuguese name after `out`, its article ("O Vale Vermelho") joined to the word before it: "de" → "do",
/// "em" → "no", "a" (the same article) → dropped, else lowercase mid-sentence ("até o Vale Vermelho").
fn join_article(out: &mut String, name: &str) {
    let Some((article, rest)) = name.split_once(' ').filter(|(a, _)| matches!(*a, "O" | "A" | "Os" | "As")) else {
        out.push_str(name);
        return;
    };
    let before = out.trim_end_matches(' ');
    let start = before.is_empty() || before.ends_with(['.', ':', '!', '?', '(', '\n', '—', '·']);
    if start {
        out.push_str(name);
        return;
    }
    let low = article.to_lowercase();
    let prev = before.rsplit(|c: char| !c.is_alphanumeric()).next().unwrap_or_default().to_string();
    let before_len = before.len();
    // "a" + "a" → "à", "a" + "o" → "ao": the preposition joined to the article.
    let to = match low.as_str() {
        "a" => "à".to_string(),
        "as" => "às".to_string(),
        other => format!("a{other}"),
    };
    let joined = match prev.to_lowercase().as_str() {
        "de" | "do" | "da" | "dos" | "das" => Some(format!("d{low}")),
        "em" | "no" | "na" | "nos" | "nas" => Some(format!("n{low}")),
        "por" | "pelo" | "pela" | "pelos" | "pelas" => Some(format!("pel{low}")),
        "ao" | "à" | "aos" | "às" => Some(to),
        p if p == low => Some(low.clone()),
        // "a" before a masculine name is the preposition ("volte a O Encapuzado" → "volte ao Encapuzado").
        "a" => Some(to),
        // An article of the other gender or number: the name's own.
        "o" | "os" | "as" => Some(low.clone()),
        _ => None,
    };
    match joined {
        Some(word) => {
            let keep = before_len - prev.len();
            out.truncate(keep);
            // The word's own capital stays ("De" → "Do").
            let word = if prev.chars().next().is_some_and(char::is_uppercase) {
                let mut c = word.chars();
                c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or(word)
            } else {
                word
            };
            out.push_str(&word);
            out.push(' ');
            out.push_str(rest);
        }
        None => {
            out.push_str(&low);
            out.push(' ');
            out.push_str(rest);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_go_in_with_their_articles_joined() {
        assert_eq!(area("g1_5"), Some("O Vale Vermelho"));
        assert_eq!(
            in_text("Ative o waypoint e siga o rio até The Red Vale", true),
            "Ative o ponto de rota e siga o rio até o Vale Vermelho"
        );
        assert_eq!(in_text("Anote a entrada de The Grim Tangle", true), "Anote a entrada do Emaranhado Cruel");
        assert_eq!(in_text("The Red Vale", true), "O Vale Vermelho");
        assert_eq!(in_text("entre no Tomb of the Consort", true), "entre na Tumba da Consorte");
        assert_eq!(in_text("volte a The Red Vale", true), "volte ao Vale Vermelho");
        // English text: the names only, the game words stay.
        assert_eq!(
            in_text("Activate the waypoint and follow the river to The Red Vale", false),
            "Activate the waypoint and follow the river to Vale Vermelho"
        );
        // The English "the" and the Portuguese article both go: a bare proper name; "the" inside a word stays.
        assert_eq!(in_text("enter the Tomb of the Consort", false), "enter Tumba da Consorte");
        assert_eq!(in_text("Breathe Tomb of the Consort", false), "Breathe Tumba da Consorte");
        // Not inside another word.
        assert_eq!(in_text("Kethian", true), "Kethian");
    }
}
