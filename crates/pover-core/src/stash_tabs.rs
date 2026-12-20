//! Prices over the special stash tabs: where each slot of a tab sits on the game window, and how its poe.ninja
//! price is written. Nothing is read from the screen: the slots of these tabs never move, so their places come from
//! a table (`data/stash-tabs.json`, 1440p units) scaled to the game window's height.
//!
//! Port of Guia do Exilado's `stash-layout.ts`, itself a port of Exile-UI's `Init_stash()` (both MIT): a slot with
//! no x or y continues the row (the previous x plus one box and the gap, or the previous y), and a tab inside a stash
//! folder sits 47 reference pixels lower.

use serde::Deserialize;

const JSON: &str = include_str!("../../../data/stash-tabs.json");

/// The tabs, in the stash's order: (id, English label).
pub const TABS: [(&str, &str); 12] = [
    ("currency1", "Currency"),
    ("fragments", "Fragments"),
    ("essences", "Essences"),
    ("runes1", "Runes"),
    ("runes2", "Runes II"),
    ("soulcores", "Soul Cores"),
    ("idols", "Idols"),
    ("delirium", "Delirium"),
    ("ritual", "Ritual"),
    ("breach", "Breach"),
    ("expedition", "Expedition"),
    ("abyss", "Abyss"),
];

/// A tab's label in Pover's language.
pub fn tab_label(id: &str) -> &'static str {
    match id {
        "currency1" => crate::tr!("Currency"),
        "fragments" => crate::tr!("Fragments"),
        "essences" => crate::tr!("Essences"),
        "runes1" => crate::tr!("Runes"),
        "runes2" => crate::tr!("Runes (2nd page)"),
        "soulcores" => crate::tr!("Soul Cores"),
        "idols" => crate::tr!("Idols"),
        "delirium" => crate::tr!("Delirium"),
        "ritual" => crate::tr!("Ritual"),
        "breach" => crate::tr!("Breach"),
        "expedition" => crate::tr!("Expedition"),
        "abyss" => crate::tr!("Abyss"),
        _ => "?",
    }
}

#[derive(Debug, Clone, Deserialize)]
struct SlotDef {
    x: Option<f64>,
    y: Option<f64>,
    name: String,
    #[serde(rename = "ninjaId")]
    ninja_id: String,
}

#[derive(Debug, Clone, Deserialize)]
struct ButtonDef {
    x: Option<f64>,
    y: Option<f64>,
    tab: String,
}

/// One tab of the table.
#[derive(Debug, Clone, Deserialize)]
pub struct TabDef {
    /// Box size = client height / box (rounded down).
    #[serde(rename = "box")]
    boxes: f64,
    /// Gap between boxes = client height * gap[0] / gap[1] (rounded).
    gap: [f64; 2],
    /// poe.ninja categories the tab's items are priced from.
    pub types: Vec<String>,
    #[serde(default)]
    buttons: Vec<ButtonDef>,
    slots: Vec<SlotDef>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct StashTabs {
    #[serde(rename = "ref")]
    reference: f64,
    folder: f64,
    #[serde(rename = "buttonBox")]
    button_box: f64,
    tabs: std::collections::HashMap<String, TabDef>,
}

/// A slot on the game window, in physical pixels from the window's inside top left corner.
#[derive(Debug, Clone, PartialEq)]
pub struct PlacedSlot {
    /// English name, lowercase (the table's spelling).
    pub name: String,
    /// The trade site's exchange id, which poe.ninja prices.
    pub ninja_id: String,
    pub x: i32,
    pub y: i32,
    pub size: i32,
}

/// The game's own sub-tab button (the rune tab's runes, soul cores and idols).
#[derive(Debug, Clone, PartialEq)]
pub struct PlacedButton {
    pub tab: String,
    pub x: i32,
    pub y: i32,
    pub size: i32,
}

/// Where a tab is drawn.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Options {
    /// The tab sits inside a stash folder (the game moves it down).
    pub in_folder: bool,
    /// The player's fine adjustment, in physical pixels.
    pub offset_x: i32,
    pub offset_y: i32,
}

impl StashTabs {
    /// The table built into Pover.
    pub fn get() -> &'static StashTabs {
        static TABLE: std::sync::OnceLock<StashTabs> = std::sync::OnceLock::new();
        TABLE.get_or_init(|| serde_json::from_str(JSON).expect("data/stash-tabs.json"))
    }

    pub fn tab(&self, id: &str) -> Option<&TabDef> {
        self.tabs.get(id)
    }

    /// A saved tab that no longer exists falls back to the first one.
    pub fn valid_tab<'a>(&self, id: &'a str) -> &'a str {
        if self.tabs.contains_key(id) { id } else { TABS[0].0 }
    }

    /// Every slot and sub-tab button of a tab on a game window `client_h` physical pixels high. When a name shows
    /// up twice, the last one wins (Exile-UI keeps them by name).
    pub fn layout(&self, tab: &TabDef, client_h: i32, opts: Options) -> (Vec<PlacedSlot>, Vec<PlacedButton>) {
        let h = client_h.max(1) as f64;
        let size = (h / tab.boxes).floor() as i32;
        let gap = (h * tab.gap[0] / tab.gap[1]).round() as i32;
        let folder = if opts.in_folder { self.folder } else { 0.0 };
        let button = (h / self.button_box).round() as i32;
        let reference = self.reference;
        // Exile-UI formats x's ratio to 10 decimals before multiplying.
        let scale_x = |x: f64| ((((x / reference) * 1e10).round() / 1e10) * h).floor() as i32;
        let scale_y = |y: f64| ((y + folder) / reference * h).floor() as i32;
        // A value of 0 continues the row too (Exile-UI tests it as a boolean).
        let step = |x: Option<f64>, y: Option<f64>, prev: (i32, i32)| {
            (
                x.filter(|v| *v != 0.0).map(scale_x).unwrap_or(prev.0 + size + gap),
                y.filter(|v| *v != 0.0).map(scale_y).unwrap_or(prev.1),
            )
        };
        // The buttons and the slots are walked in one list: the cursor is shared.
        let mut cursor = (0, 0);
        let mut buttons = Vec::new();
        for b in &tab.buttons {
            cursor = step(b.x, b.y, cursor);
            buttons.push(PlacedButton {
                tab: b.tab.clone(),
                x: cursor.0 + opts.offset_x,
                y: cursor.1 + opts.offset_y,
                size: button,
            });
        }
        let mut slots: Vec<PlacedSlot> = Vec::new();
        for s in &tab.slots {
            cursor = step(s.x, s.y, cursor);
            slots.retain(|p| p.name != s.name);
            slots.push(PlacedSlot {
                name: s.name.clone(),
                ninja_id: s.ninja_id.clone(),
                x: cursor.0 + opts.offset_x,
                y: cursor.1 + opts.offset_y,
                size,
            });
        }
        (slots, buttons)
    }
}

/// How wide the stash's part of the game window is (Exile-UI: height * 37 / 60), plus a box.
pub fn stash_width(client_h: i32) -> i32 {
    client_h * 37 / 60 + client_h / 16
}

/// A price as a tag writes it: from 1 divine up in divine orbs, below in exalted orbs (`exalted` per divine), so no tag reads "0.83 div" beside exalted ones;
/// two significant figures under 10 ("0.96", "4.0"), whole from 10, "1.1k" from 1,000, "<0.1" under 0.1.
pub fn price_tag(divine: f64, exalted: Option<f64>) -> (String, &'static str) {
    let ex = exalted.filter(|r| *r > 0.0 && r.is_finite()).map(|r| divine * r);
    let (v, unit) = match ex {
        Some(v) if divine < 1.0 => (v, "ex"),
        _ => (divine, "div"),
    };
    // One rule for every size, two significant figures: "0.96", "0.40" under 1 (rounded down, never a "1.00" that
    // the tag's dim look, under 1 ex, would contradict), "2.7", "4.0" up to 10, whole from 10 ("10", "52"), "k" from
    // 1,000 ("1.1k"), "<0.1" below 0.1. A tab no longer mixes "0.9", "0.96" and "4" side by side.
    let text = if v >= 999.5 {
        format!("{}k", crate::trade::format_number(((v / 1000.0) * 10.0).round() / 10.0))
    } else if v >= 9.95 {
        format!("{:.0}", v.round())
    } else if v >= 1.0 {
        format!("{v:.1}")
    } else if v >= 0.1 {
        // The tiny nudge keeps 0.96 (stored as 0.95999…) from flooring to 0.95.
        format!("{:.2}", ((v * 100.0) + 1e-6).floor() / 100.0)
    } else if v > 0.0 {
        // A cheap item never reads "0", nor a long "0.015".
        "<0.1".to_string()
    } else {
        "0".to_string()
    };
    (text, unit)
}

/// The value of a price in exalted orbs, for the player's minimum (in divine orbs when the rate is unknown).
pub fn passes_min(divine: f64, exalted: Option<f64>, min: f64) -> bool {
    if min <= 0.0 {
        return divine > 0.0;
    }
    let v = exalted.filter(|r| *r > 0.0).map(|r| divine * r).unwrap_or(divine);
    v >= min
}

/// The ids of the most valuable slots (ties keep the stash order).
pub fn best_ids(values: &[(String, f64)], count: usize) -> Vec<String> {
    let mut sorted: Vec<(usize, &(String, f64))> = values.iter().enumerate().filter(|(_, v)| v.1 > 0.0).collect();
    sorted.sort_by(|a, b| b.1.1.total_cmp(&a.1.1).then(a.0.cmp(&b.0)));
    sorted.into_iter().take(count).map(|(_, v)| v.0.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slot(tab: &str, h: i32, name: &str, opts: Options) -> (i32, i32, i32) {
        let t = StashTabs::get();
        let (slots, _) = t.layout(t.tab(tab).unwrap(), h, opts);
        let s = slots.iter().find(|s| s.name == name).unwrap();
        (s.x, s.y, s.size)
    }

    // The values Guia do Exilado checks against Exile-UI's formulas (scripts/test-stash-layout.mjs).
    #[test]
    fn places_slots_like_exile_ui() {
        let o = Options::default();
        assert_eq!(slot("currency1", 1440, "orb of transmutation", o), (49, 204, 72));
        assert_eq!(slot("currency1", 1440, "greater orb of transmutation", o), (130, 204, 72));
        assert_eq!(slot("currency1", 1440, "perfect orb of transmutation", o), (211, 204, 72));
        assert_eq!(slot("currency1", 1440, "orb of alchemy", o), (319, 204, 72));
        assert_eq!(slot("currency1", 1080, "orb of transmutation", o), (36, 153, 54));
        assert_eq!(slot("currency1", 1080, "greater orb of transmutation", o), (97, 153, 54));
        assert_eq!(slot("currency1", 1080, "orb of alchemy", o), (239, 153, 54));
        assert_eq!(slot("currency1", 1080, "orb of augmentation", o), (36, 220, 54));
        assert_eq!(slot("currency1", 2160, "orb of transmutation", o), (73, 306, 108));
        assert_eq!(slot("currency1", 2160, "greater orb of transmutation", o), (195, 306, 108));
        let folder = Options { in_folder: true, ..o };
        assert_eq!(slot("currency1", 1080, "orb of transmutation", folder), (36, 188, 54));
        assert_eq!(slot("currency1", 1440, "orb of alchemy", folder), (319, 251, 72));
        assert_eq!(slot("essences", 1080, "lesser essence of the body", o), (47, 147, 45));
        assert_eq!(slot("essences", 1080, "essence of the body", o), (101, 147, 45));
        let moved = Options { offset_x: 3, offset_y: -2, ..o };
        assert_eq!(slot("currency1", 1080, "greater orb of transmutation", moved), (100, 151, 54));

        let t = StashTabs::get();
        let (_, buttons) = t.layout(t.tab("runes1").unwrap(), 1080, o);
        let b: Vec<_> = buttons.iter().map(|b| (b.tab.as_str(), b.x, b.y, b.size)).collect();
        assert_eq!(
            b,
            [("runes1", 182, 132, 54), ("runes2", 244, 132, 54), ("soulcores", 306, 132, 54), ("idols", 368, 132, 54)]
        );
    }

    #[test]
    fn every_tab_fits_the_stash() {
        let t = StashTabs::get();
        for (id, _) in TABS {
            let tab = t.tab(id).unwrap_or_else(|| panic!("{id} missing"));
            assert!(!tab.types.is_empty(), "{id}");
            for h in [1080, 1440, 2160] {
                let (slots, _) = t.layout(tab, h, Options::default());
                assert!(!slots.is_empty(), "{id}");
                for s in &slots {
                    assert!(
                        s.x >= 0 && s.y >= 0 && s.x + s.size <= stash_width(h) + s.size && s.y + s.size <= h,
                        "{id} {h}p {}",
                        s.name
                    );
                    assert!(s.ninja_id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'));
                }
            }
            assert_ne!(tab_label(id), "?");
        }
        assert_eq!(t.valid_tab("gone"), "currency1");
        assert_eq!(t.valid_tab("essences"), "essences");
    }

    #[test]
    fn writes_prices() {
        let ex = Some(400.0);
        assert_eq!(price_tag(2.345, ex), ("2.3".into(), "div"));
        assert_eq!(price_tag(2.0, ex), ("2.0".into(), "div"));
        assert_eq!(price_tag(1088.2, ex), ("1.1k".into(), "div"));
        assert_eq!(price_tag(0.1, ex), ("40".into(), "ex"));
        assert_eq!(price_tag(0.8, ex), ("320".into(), "ex"));
        assert_eq!(price_tag(1.0, ex), ("1.0".into(), "div"));
        assert_eq!(price_tag(0.183, None), ("0.18".into(), "div"));
        assert_eq!(price_tag(0.5, ex), ("200".into(), "ex"));
        assert_eq!(price_tag(0.03, ex), ("12".into(), "ex"));
        assert_eq!(price_tag(0.00001, ex), ("<0.1".into(), "ex"));
        assert_eq!(price_tag(0.5, None), ("0.50".into(), "div"));
        assert_eq!(price_tag(12345.0, ex), ("12.3k".into(), "div"));
        // No decimals from 10: "10", "52", as wide as the next tag.
        assert_eq!(price_tag(10.3, ex), ("10".into(), "div"));
        assert_eq!(price_tag(51.8, ex), ("52".into(), "div"));
        assert_eq!(price_tag(9.96, ex), ("10".into(), "div"));
        assert_eq!(price_tag(9.9, ex), ("9.9".into(), "div"));
        // Under 1 ex: two decimals (rounded down, never "1.00" in the dim look of the cheap tags); 1 to 10: one.
        assert_eq!(price_tag(0.96 / 400.0, ex), ("0.96".into(), "ex"));
        assert_eq!(price_tag(0.9999 / 400.0, ex), ("0.99".into(), "ex"));
        assert_eq!(price_tag(0.4 / 400.0, ex), ("0.40".into(), "ex"));
        assert_eq!(price_tag(0.9 / 400.0, ex), ("0.90".into(), "ex"));
        assert_eq!(price_tag(4.0 / 400.0, ex), ("4.0".into(), "ex"));
        assert_eq!(price_tag(0.12 / 400.0, ex), ("0.12".into(), "ex"));
        assert_eq!(price_tag(0.09 / 400.0, ex), ("<0.1".into(), "ex"));
        assert!(passes_min(0.01, ex, 4.0));
        assert!(!passes_min(0.001, ex, 4.0));
        assert!(!passes_min(0.0, ex, 0.0));
        let best = best_ids(&[("a".into(), 1.0), ("b".into(), 3.0), ("c".into(), 0.0), ("d".into(), 3.0)], 2);
        assert_eq!(best, ["b", "d"]);
    }
}
