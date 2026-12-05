//! Debug builds only: `POVER_DEMO=hud,item,waystone,price,price-bulk,regex,macros` shows overlays without the game,
//! so they can be checked by eye (`pin`, `private`, `augs`, `augset` and `q20` change what `price` shows). The
//! overlays then ignore focus and never auto-hide.

use gpui::{App, Entity};
use pover_core::item::parse_item;
use pover_core::trade::{ListedWithin, PricedIn};

use crate::state::{MenuKind, Pover};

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

const DIVINE: &str = "Item Class: Stackable Currency
Rarity: Currency
Divine Orb
--------
Stack Size: 3/20
--------
Randomises the numeric values of the random modifiers on an item
--------
Right click this item then left click a magic, rare or unique item to apply it.";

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
    let page = what.split(',').find_map(|p| p.trim().strip_prefix("page:").map(str::to_string));
    if let (Some(page), Some(main)) = (page, state.read(cx).windows.main) {
        let _ = main.update(cx, |view, _, cx| view.demo_page(&page, cx));
    }
    // "offscreen": the main window renders far off any monitor, without taking focus, so it can be captured
    // (PrintWindow) while someone plays. Overlays are kept off: their placement is clamped onto a monitor.
    let offscreen = what.split(',').any(|p| p.trim() == "offscreen");
    // "tall": a taller main window, to capture a long page whole.
    let tall = what.split(',').any(|p| p.trim() == "tall");
    if offscreen {
        let hwnd = state.read(cx).windows.main_hwnd;
        cx.foreground_executor()
            .spawn(async move {
                if tall {
                    crate::win32::window::place(hwnd, -32000, -32000, 1440, 1700);
                }
                crate::win32::window::move_to(hwnd, -32000, -32000);
                crate::win32::window::show_no_activate(hwnd);
            })
            .detach();
    }
    state.update(cx, |s, cx| {
        s.demo = true;
        s.config.hud.opacity = 1.0;
        // Over our own main window, so the screenshot has a known background.
        s.config.hud.position = Some((560, 420));
        if offscreen {
            s.config.hud.enabled = false;
        }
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
                        // Off-screen: parked where it can be captured, before it is drawn at the cursor.
                        if offscreen && let Some(slot) = &s.windows.item {
                            let (x, y) = crate::overlay::PARK;
                            slot.show(crate::overlay::Placement::At { x, y }, cx);
                        }
                    }
                }
                "price" | "price-bulk" => {
                    // POVER_DEMO_ITEM: a file with an item's copied text, to price that one instead.
                    let custom = std::env::var("POVER_DEMO_ITEM").ok().and_then(|f| std::fs::read_to_string(f).ok());
                    let raw = custom.as_deref().unwrap_or(if part == "price" { BOW } else { DIVINE });
                    if let Some(item) = parse_item(raw) {
                        // "private": as if a private league were set (no search, a link to the trade site).
                        if what.split(',').any(|p| p.trim() == "private") {
                            s.config.trade.private_league = "Demo League (PL12345)".into();
                        }
                        s.open_price_check(item, true, cx);
                        // Off-screen: kept at the parking spot, where it can still be captured.
                        // Set before the next frame, so it never shows at the cursor.
                        let park =
                            crate::overlay::Placement::At { x: crate::overlay::PARK.0, y: crate::overlay::PARK.1 };
                        if offscreen && let Some(p) = &mut s.price {
                            p.placement = park;
                            if let Some(slot) = &s.windows.price {
                                slot.show(park, cx);
                            }
                        }
                        // "pin": once the listings are in, pins the first one's preview and marks the second as
                        // the player's own.
                        if what.split(',').any(|p| p.trim() == "pin") {
                            cx.spawn(async move |this, cx| {
                                cx.background_executor().timer(std::time::Duration::from_secs(6)).await;
                                let _ = this.update(cx, |s, cx| {
                                    if let Some(p) = &mut s.price {
                                        p.expanded = p.listings.first().map(|l| l.id.clone());
                                        if let Some(l) = p.listings.get_mut(1) {
                                            l.own = true;
                                        }
                                    }
                                    cx.notify();
                                });
                            })
                            .detach();
                        }
                        // "augs" opens the first socket's list of augments; "augset" puts an Iron Rune in it.
                        let augs = what.split(',').any(|p| p.trim() == "augs");
                        let augset = what.split(',').any(|p| p.trim() == "augset");
                        if augs || augset {
                            cx.spawn(async move |this, cx| {
                                cx.background_executor().timer(std::time::Duration::from_secs(6)).await;
                                let _ = this.update(cx, |s, cx| {
                                    if augset {
                                        let iron =
                                            pover_core::augment::all().iter().position(|a| a.name == "Iron Rune");
                                        s.price_set_augment(Some(0), iron, cx);
                                    }
                                    if augs {
                                        s.price_augment_list(Some(0), cx);
                                    }
                                });
                            })
                            .detach();
                        }
                        // "q20": once the first search is out, turns on the listing age, the currency and the
                        // 20% quality values (no second search).
                        if what.split(',').any(|p| p.trim() == "q20") {
                            cx.spawn(async move |this, cx| {
                                cx.background_executor().timer(std::time::Duration::from_secs(5)).await;
                                let _ = this.update(cx, |s, cx| {
                                    s.price_edit(cx, |p| {
                                        p.listed = ListedWithin::ThreeDays;
                                        p.priced = PricedIn::ExaltedOrDivine;
                                        let spread = p.spread as f64 / 100.0;
                                        if let Some(q) = &mut p.query {
                                            q.set_quality20(true, spread);
                                        }
                                    })
                                });
                            })
                            .detach();
                        }
                    }
                }
                "regex" if !offscreen => s.open_menu(MenuKind::Regex, cx),
                "macros" if !offscreen => s.open_menu(MenuKind::Macros, cx),
                _ => {}
            }
        }
        cx.notify();
    });
}
