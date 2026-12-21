//! Icons of the item classes, the tablet and relic types and the regex page's tabs (`assets/icons`, from
//! game-icons.net, fetched by `tools/gen_type_icons.py`; the `stat-` ones drawn for Pover). Embedded in the binary; GPUI draws them in one colour.

use std::borrow::Cow;

use gpui::{AssetSource, SharedString};

/// Each icon's name is what it stands for, in English, in lower case with dashes ("body-armours").
macro_rules! icons {
    ($($name:literal),* $(,)?) => {
        const ICONS: &[(&str, &str, &[u8])] = &[$((
            $name,
            concat!("icons/", $name, ".svg"),
            include_bytes!(concat!("../../../../assets/icons/", $name, ".svg")),
        )),*];
    };
}

icons![
    // Item classes.
    "helmets",
    "body-armours",
    "gloves",
    "boots",
    "shields",
    "bucklers",
    "foci",
    "quivers",
    "amulets",
    "rings",
    "belts",
    "bows",
    "crossbows",
    "daggers",
    "one-hand-swords",
    "two-hand-swords",
    "one-hand-axes",
    "two-hand-axes",
    "one-hand-maces",
    "two-hand-maces",
    "quarterstaves",
    "spears",
    "talismans",
    "traps",
    "wands",
    "staves",
    "sceptres",
    "jewels",
    "time-lost-jewels",
    "life-flasks",
    "mana-flasks",
    "charms",
    // Tablet types.
    "abyss-tablet",
    "breach-tablet",
    "delirium-tablet",
    "expedition-tablet",
    "irradiated-tablet",
    "overseer-tablet",
    "ritual-tablet",
    "temple-tablet",
    // Relic types.
    "amphora-relic",
    "coffer-relic",
    "incense-relic",
    "seal-relic",
    "tapestry-relic",
    "urn-relic",
    "vase-relic",
    // What the library's ready-made searches look for (drawn for Pover, not game icons).
    "stat-life",
    "stat-resistances",
    "stat-chaos",
    "stat-damage",
    "stat-attack-speed",
    "stat-cast-speed",
    "stat-skills",
    // Regex page tabs.
    "library",
    "vendor",
    "waystones",
    "tablets",
    "relics",
    "item-bases",
    // The price check's rarity filter (drawn for Pover): a gem in the rarity's colour, an outline for any.
    "rarity",
    "rarity-any",
    // A diagonal stroke drawn over an icon: "not" (the price check's "not corrupted").
    "slash",
];

/// The icon of an item class, tablet or relic type ("Body Armours", "Breach Tablet") or tab ("item-bases"), as
/// the path `gpui::svg()` takes.
pub fn icon(name: &str) -> Option<&'static str> {
    let mut key = name.trim().to_lowercase().replace(' ', "-");
    // The classes 1.0 split Shields into share its icon.
    if matches!(
        key.as_str(),
        "tower-shields" | "crest-shields" | "targes" | "shields-&-targes" | "tower-&-crest-shields,-targes"
    ) {
        key = "shields".into();
    }
    ICONS.iter().find(|(n, _, _)| *n == key).map(|(_, path, _)| *path)
}

/// Serves the embedded icons to GPUI.
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        Ok(ICONS.iter().find(|(_, p, _)| *p == path).map(|(_, _, bytes)| Cow::Borrowed(*bytes)))
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(ICONS.iter().filter(|(_, p, _)| p.starts_with(path)).map(|(_, p, _)| SharedString::from(*p)).collect())
    }
}

#[cfg(test)]
mod tests {
    use pover_core::i18n::Lang;
    use pover_core::item_search::catalog;
    use pover_core::mod_regex::{BASE_CLASSES, ModKind, ModSelection};
    use pover_core::regex_library::entries;

    use super::*;

    #[test]
    fn every_type_has_an_icon() {
        for t in &catalog().types {
            assert!(icon(&t.name).is_some(), "{}", t.name);
        }
        for c in &BASE_CLASSES {
            assert!(icon(c.name(Lang::En)).is_some(), "{}", c.name(Lang::En));
        }
        for c in pover_core::item::SHIELD_CLASSES {
            assert_eq!(icon(c), icon("Shields"), "{c}");
        }
        for kind in [ModKind::Tablet, ModKind::Relic] {
            for b in ModSelection::new(kind, "rings").base_list("", Lang::En) {
                assert!(icon(&b.en).is_some(), "{}", b.en);
            }
        }
        for e in entries() {
            assert!(e.class.is_none_or(|c| icon(c).is_some()), "{}", e.id);
        }
        // Every icon is a plain shape GPUI can tint: no background square left.
        for (name, path, bytes) in ICONS {
            let svg = std::str::from_utf8(bytes).unwrap();
            assert!(svg.starts_with("<svg") && !svg.contains("h512v512H0z"), "{name}");
            assert_eq!(Assets.load(path).unwrap().as_deref(), Some(*bytes));
        }
        assert_eq!(icon("Body Armours"), Some("icons/body-armours.svg"));
    }
}
