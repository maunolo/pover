//! Debug builds only: `POVER_DEMO=hud,item,waystone,regex,macros` shows overlays without the game, so they
//! can be checked by eye. The overlays then ignore focus and never auto-hide.

use gpui::{App, Entity};
use pover_core::item::parse_item;

use crate::state::{MenuKind, Pover};
use crate::ui::main_window::Tab;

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
{ Prefix Modifier \"Tempered\" (Tier: 2) }
Adds 12(10-15) to 22(20-25) Physical Damage
{ Suffix Modifier \"of the Hunt\" }
+15% to Critical Hit Chance";

const WAYSTONE: &str = "Item Class: Waystones
Rarity: Rare
Grim Haven
Waystone (Tier 15)
--------
Waystone Tier: 15
Item Rarity: +45%
Monster Rarity: +30%
Waystone Drop Chance: +120%
--------
Item Level: 79
--------
{ Prefix Modifier \"Cursed\" (Tier: 1) }
Players are periodically Cursed with Temporal Chains
{ Suffix Modifier \"of Mystery\" }
Totally new thing nobody knows
--------
Corrupted";

pub fn run(state: &Entity<Pover>, what: &str, cx: &mut App) {
    let tab = what.split(',').find_map(|p| match p.trim() {
        "page:regex" => Some(Tab::Regex),
        "page:macros" => Some(Tab::Macros),
        "page:settings" => Some(Tab::Settings),
        _ => None,
    });
    if let (Some(tab), Some(main)) = (tab, state.read(cx).windows.main) {
        let _ = main.update(cx, |view, _, cx| view.set_tab(tab, cx));
    }
    state.update(cx, |s, cx| {
        s.demo = true;
        s.config.hud.opacity = 1.0;
        // Over our own main window, so the screenshot has a known background.
        s.config.hud.position = Some((560, 420));
        for part in what.split(',').map(str::trim) {
            match part {
                "hud" => {
                    s.game.area_id = Some("g1_2".into());
                    s.game.area_level = Some(2);
                    s.game.char_level = Some(4);
                    s.game.on_login = false;
                }
                "item" | "waystone" => {
                    let raw = if part == "item" { BOW } else { WAYSTONE };
                    if let Some(item) = parse_item(raw) {
                        s.show_item(item, raw.to_string(), cx);
                    }
                }
                "regex" => s.open_menu(MenuKind::Regex, cx),
                "macros" => s.open_menu(MenuKind::Macros, cx),
                _ => {}
            }
        }
        cx.notify();
    });
}
