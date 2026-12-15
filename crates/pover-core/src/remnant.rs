//! Remnant rewards: the "Runeshape Combinations" window lists what a Remnant can give, one line each ("6x
//! Blacksmith's Whetstone"). When the player turns it on, Pover reads that part of the screen on the stash prices
//! key (Windows' own text recognition, in `pover`), and this module finds the rewards in the lines read and where
//! each one sits, so its poe.ninja price can be drawn beside it.
//!
//! The rewards are Guia do Exilado's list (`data/runeshape-rewards.json`, from poe2db): the ones poe.ninja prices,
//! each in the trade site's exchange group (alloys are Verisium). For 1.0, every item poe.ninja prices in Runes,
//! Verisium and Expedition was added (poe2db's page lagged behind).

use std::sync::OnceLock;

use serde::Deserialize;

const REWARDS_JSON: &str = include_str!("../../../data/runeshape-rewards.json");

#[derive(Debug, Clone, Deserialize)]
pub struct Reward {
    /// English name, as poe.ninja lists it.
    pub name: String,
    /// poe.ninja category (the trade site's exchange group): Currency, Runes, Verisium, Expedition, UncutGems.
    pub cat: String,
}

#[derive(Deserialize)]
struct RewardsFile {
    rewards: Vec<Reward>,
}

pub fn rewards() -> &'static [Reward] {
    static REWARDS: OnceLock<Vec<Reward>> = OnceLock::new();
    REWARDS.get_or_init(|| {
        serde_json::from_str::<RewardsFile>(REWARDS_JSON).expect("data/runeshape-rewards.json is valid").rewards
    })
}

/// The poe.ninja categories the rewards come from.
pub fn categories() -> Vec<&'static str> {
    let mut out: Vec<&str> = Vec::new();
    for r in rewards() {
        if !out.contains(&r.cat.as_str()) {
            out.push(&r.cat);
        }
    }
    out
}

/// The part of the game window that is read, as (x, y, width, height) in the window's pixels. The game's
/// interface scales with the window's height, and this window sits at its left.
pub fn area(client_w: i32, client_h: i32) -> (i32, i32, i32, i32) {
    let h = client_h as f64;
    let y = (h * 0.09) as i32;
    let w = ((h * 0.58) as i32).min(client_w);
    let bottom = (h * 0.75) as i32;
    (0, y, w, bottom - y)
}

/// How much to enlarge the picture before reading it: the text recognition misses small letters.
pub fn scale(client_h: i32) -> u32 {
    if client_h < 1300 { 2 } else { 1 }
}

/// A word read, with its box in the picture's pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct ReadWord {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// A line read: its words, left to right.
pub type ReadLine = Vec<ReadWord>;

/// A reward found on a line: how many, its English name, and where the line's text ends and its middle is.
#[derive(Debug, Clone, PartialEq)]
pub struct RewardLine {
    pub qty: u32,
    pub name: String,
    pub right: f32,
    pub mid_y: f32,
    pub height: f32,
}

/// Lowercase letters and digits only: apostrophes, spaces and stray marks don't count.
fn plain(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// "6x", "1×", "lx" (a one read as an L): the number of a quantity word.
fn quantity(word: &str) -> Option<u32> {
    let w = word.trim();
    let digits = w.strip_suffix(['x', 'X', '×'])?;
    if digits.is_empty() {
        return None;
    }
    let fixed: String = digits
        .chars()
        .map(|c| match c {
            'l' | 'I' | '|' | 'i' => '1',
            'O' | 'o' => '0',
            other => other,
        })
        .collect();
    fixed.parse().ok().filter(|n| (1..=999).contains(n))
}

fn edit_distance(a: &[char], b: &[char]) -> usize {
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        cur[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            cur[j + 1] = (prev[j + 1] + 1).min(cur[j] + 1).min(prev[j] + usize::from(ca != cb));
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// The name a text is, allowing a few misread letters; None when two names fit as well.
fn best_name<'a>(text: &str, names: &'a [(Vec<char>, String)]) -> Option<(usize, &'a str)> {
    let t: Vec<char> = plain(text).chars().collect();
    if t.len() < 3 {
        return None;
    }
    let mut best: Option<(usize, &str)> = None;
    let mut tie = false;
    for (shown, en) in names {
        // Cheap skip: lengths too far apart can't be close.
        if shown.len().abs_diff(t.len()) > t.len() / 5 + 1 {
            continue;
        }
        let d = edit_distance(&t, shown);
        match best {
            Some((b, name)) if d == b && name != en => tie = true,
            Some((b, _)) if d >= b => {}
            _ => {
                best = Some((d, en));
                tie = false;
            }
        }
    }
    let (d, name) = best?;
    let allowed = (t.len() / 6).max(1);
    (d <= allowed && !tie).then_some((d, name))
}

/// The rewards on the lines read. `names` are (the name as the game client writes it, the English name).
pub fn find(lines: &[ReadLine], names: &[(String, String)]) -> Vec<RewardLine> {
    let names: Vec<(Vec<char>, String)> =
        names.iter().map(|(shown, en)| (plain(shown).chars().collect(), en.clone())).collect();
    let mut out = Vec::new();
    for line in lines {
        // A word that is the quantity and the name glued ("6xWhetstone") is two words.
        let mut words: Vec<(String, &ReadWord)> = Vec::new();
        for w in line {
            let split = w
                .text
                .char_indices()
                .find(|&(i, c)| i > 0 && matches!(c, 'x' | 'X' | '×'))
                .map(|(i, c)| i + c.len_utf8())
                .filter(|&end| end < w.text.len() && quantity(&w.text[..end]).is_some());
            match split {
                Some(end) => {
                    words.push((w.text[..end].to_string(), w));
                    words.push((w.text[end..].to_string(), w));
                }
                None => words.push((w.text.clone(), w)),
            }
        }
        // The name starts after the quantity; without one, the longest end of the line that is a name.
        let found = match words.iter().rposition(|(t, _)| quantity(t).is_some()) {
            Some(q) if q + 1 < words.len() => {
                let text: Vec<&str> = words[q + 1..].iter().map(|(t, _)| t.as_str()).collect();
                best_name(&text.join(" "), &names).map(|(_, name)| (quantity(&words[q].0).unwrap_or(1), q + 1, name))
            }
            _ => (0..words.len())
                .filter_map(|start| {
                    let text: Vec<&str> = words[start..].iter().map(|(t, _)| t.as_str()).collect();
                    best_name(&text.join(" "), &names).map(|(d, name)| (d, start, name))
                })
                .min_by_key(|(d, start, _)| (*d, *start))
                .map(|(_, start, name)| (1, start, name)),
        };
        let Some((qty, start, name)) = found else { continue };
        let boxes: Vec<&ReadWord> = words[start.saturating_sub(1)..].iter().map(|(_, w)| *w).collect();
        let right = boxes.iter().map(|w| w.x + w.w).fold(f32::MIN, f32::max);
        let top = boxes.iter().map(|w| w.y).fold(f32::MAX, f32::min);
        let bottom = boxes.iter().map(|w| w.y + w.h).fold(f32::MIN, f32::max);
        out.push(RewardLine { qty, name: name.to_string(), right, mid_y: (top + bottom) / 2.0, height: bottom - top });
    }
    out
}

/// An English name in the game client's language.
pub type Translate<'a> = &'a dyn Fn(&str) -> Option<String>;

/// The names to look for: English, or the Portuguese client's (`pt` gives a name in Portuguese).
pub fn names_for(pt: Option<Translate>) -> Vec<(String, String)> {
    rewards()
        .iter()
        .map(|r| {
            let shown = pt.and_then(|f| f(&r.name)).unwrap_or_else(|| r.name.clone());
            (shown, r.name.clone())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(words: &[(&str, f32)]) -> ReadLine {
        words.iter().map(|(t, x)| ReadWord { text: t.to_string(), x: *x, y: 100.0, w: 40.0, h: 20.0 }).collect()
    }

    fn english() -> Vec<(String, String)> {
        names_for(None)
    }

    #[test]
    fn the_list_loads() {
        assert!(rewards().len() > 150);
        assert!(rewards().iter().any(|r| r.name == "Blacksmith's Whetstone" && r.cat == "Currency"));
        assert!(rewards().iter().any(|r| r.name == "Mystic Alloy" && r.cat == "Verisium"));
        let cats = categories();
        for c in ["Currency", "Runes", "Expedition", "UncutGems", "Verisium"] {
            assert!(cats.contains(&c), "{c}");
        }
    }

    #[test]
    fn rewards_with_their_quantity() {
        let lines = vec![
            line(&[("6x", 600.0), ("Blacksmith's", 640.0), ("Whetstone", 700.0)]),
            line(&[("1x", 600.0), ("Greater", 640.0), ("Orb", 680.0), ("of", 700.0), ("Augmentation", 720.0)]),
            line(&[("2x", 600.0), ("Runic", 640.0), ("Alloy", 680.0)]),
        ];
        let got = find(&lines, &english());
        let names: Vec<(u32, &str)> = got.iter().map(|r| (r.qty, r.name.as_str())).collect();
        assert_eq!(names, vec![(6, "Blacksmith's Whetstone"), (1, "Greater Orb of Augmentation"), (2, "Runic Alloy")]);
        // Where the text ends, and its middle.
        assert_eq!(got[0].right, 740.0);
        assert_eq!(got[0].mid_y, 110.0);
    }

    #[test]
    fn the_items_of_1_0() {
        let lines = vec![
            line(&[("3x", 600.0), ("Revered", 640.0), ("Starlit", 700.0), ("Ore", 760.0)]),
            line(&[("1x", 600.0), ("Liquid", 640.0), ("Verisium", 700.0)]),
            line(&[("5x", 600.0), ("Verisium", 640.0)]),
            line(&[("1x", 600.0), ("Exceptional", 640.0), ("Verisium", 700.0)]),
            line(&[
                ("1x", 600.0),
                ("Olroth's", 640.0),
                ("Crest", 700.0),
                ("of", 740.0),
                ("the", 760.0),
                ("Sun", 780.0),
            ]),
            line(&[("2x", 600.0), ("Perfect", 640.0), ("Body", 700.0), ("Rune", 740.0)]),
            line(&[("1x", 600.0), ("Rune", 640.0), ("of", 680.0), ("Liberation", 700.0)]),
            // Without a quantity word, the longest name wins: not "Verisium".
            line(&[("@@", 60.0), ("Liquid", 640.0), ("Verisium", 700.0)]),
        ];
        let got: Vec<(u32, String)> = find(&lines, &english()).into_iter().map(|r| (r.qty, r.name)).collect();
        let want = [
            (3, "Revered Starlit Ore"),
            (1, "Liquid Verisium"),
            (5, "Verisium"),
            (1, "Exceptional Verisium"),
            (1, "Olroth's Crest of the Sun"),
            (2, "Perfect Body Rune"),
            (1, "Rune of Liberation"),
            (1, "Liquid Verisium"),
        ];
        assert_eq!(got, want.map(|(q, n)| (q, n.to_string())));
        assert!(!rewards().iter().any(|r| r.name == "Rune of Acrobatics"), "renamed in 1.0");
    }

    #[test]
    fn misread_letters_and_marks_left_of_the_text() {
        let lines = vec![
            // The runeshapes on the left read as stray marks; a one read as an L; a letter missed.
            line(&[("#", 60.0), ("%Y", 110.0), ("lx", 600.0), ("Orb", 640.0), ("of", 660.0), ("Alchemv", 680.0)]),
            // The quantity glued to the name; a curly apostrophe.
            line(&[("4xArcanist’s", 600.0), ("Etcher", 700.0)]),
            // Without a quantity word: the end of the line that is a name.
            line(&[("@@", 60.0), ("Swift", 640.0), ("Alloy", 680.0)]),
        ];
        let got: Vec<(u32, String)> = find(&lines, &english()).into_iter().map(|r| (r.qty, r.name)).collect();
        assert_eq!(got, vec![(1, "Orb of Alchemy".into()), (4, "Arcanist's Etcher".into()), (1, "Swift Alloy".into())]);
    }

    #[test]
    fn other_text_is_left_out() {
        let lines = vec![
            line(&[("Runeshape", 200.0), ("Combinations", 300.0)]),
            line(&[("GAME", 800.0), ("PAUSED", 900.0)]),
            line(&[("3x", 600.0), ("Something", 640.0), ("Unknown", 700.0)]),
        ];
        assert!(find(&lines, &english()).is_empty());
    }

    #[test]
    fn names_differing_by_a_digit_need_the_digit() {
        let lines = vec![
            line(&[("1x", 600.0), ("Thaumaturgic", 640.0), ("Flux", 700.0), ("(Level", 720.0), ("12)", 760.0)]),
            line(&[("1x", 600.0), ("Thaumaturgic", 640.0), ("Flux", 700.0), ("(Level", 720.0), ("1?)", 760.0)]),
        ];
        let got: Vec<String> = find(&lines, &english()).into_iter().map(|r| r.name).collect();
        assert_eq!(got, vec!["Thaumaturgic Flux (Level 12)".to_string()]);
    }

    #[test]
    fn portuguese_names() {
        let pt = |en: &str| (en == "Orb of Alchemy").then(|| "Orbe de Alquimia".to_string());
        let names = names_for(Some(&pt));
        let lines = vec![line(&[("1x", 600.0), ("Orbe", 640.0), ("de", 680.0), ("Alquimia", 700.0)])];
        let got = find(&lines, &names);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].name, "Orb of Alchemy");
    }

    #[test]
    fn the_area_follows_the_height() {
        assert_eq!(area(1920, 1080), (0, 97, 626, 713));
        assert_eq!(area(3440, 1440), (0, 129, 835, 951));
        // A narrow window keeps the area inside it.
        assert_eq!(area(500, 1080).2, 500);
        assert_eq!(scale(1080), 2);
        assert_eq!(scale(2160), 1);
    }
}
