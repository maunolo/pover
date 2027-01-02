//! Debug builds only: `POVER_DEMO=hud,item,waystone,waystone-pt,price,price-bulk,price-pt,regex,macros` shows overlays without the game,
//! so they can be checked by eye (`pin`, `private`, `augs`, `augset` and `q20` change what `price` shows). The
//! overlays then ignore focus and never auto-hide.

use gpui::{App, Entity};
use pover_core::item::{ParsedItem, parse_item};
use pover_core::price_log::PriceRecord;
use pover_core::trade::{Confidence, ListedWithin, PricedIn};

use crate::state::{MenuKind, Pover};

/// Opens the price check; off-screen, kept at the parking spot, where it can still be captured (set before the
/// next frame, so it never shows at the cursor).
fn open_price_demo(s: &mut Pover, item: ParsedItem, offscreen: bool, pobhelp: bool, cx: &mut gpui::Context<Pover>) {
    s.open_price_check(item, true, cx);
    let park = crate::overlay::Placement::At { x: crate::overlay::PARK.0, y: crate::overlay::PARK.1 };
    if let Some(p) = &mut s.price {
        p.pob_help = pobhelp;
        if offscreen {
            p.placement = park;
            if let Some(slot) = &s.windows.price {
                slot.show(park, cx);
            }
        }
    }
}

const BOW: &str = "Item Class: Bows
Rarity: Rare
Grim Bane
Snakewood Shortbow
--------
Quality: +12% (augmented)
Physical Damage: 43-80 (augmented)
Critical Hit Chance: 5.00%
Attacks per Second: 1.30 (augmented)
--------
Requires: Level 65, 121 Dex
--------
Sockets: S S 
--------
Item Level: 79
--------
{ Prefix Modifier \"Tempered\" (Tier: 3) }
Adds 12(10-15) to 22(20-25) Physical Damage
{ Prefix Modifier \"Cruel\" (Tier: 4) }
62(60-79)% increased Physical Damage
{ Suffix Modifier \"of the Panther\" (Tier: 4) }
+23(21-24) to Dexterity
{ Suffix Modifier \"of Skill\" (Tier: 4) }
8(8-10)% increased Attack Speed";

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
{ Suffix Modifier \"of Gold\" }
20% increased Gold found in this Area
{ Suffix Modifier \"of Mystery\" }
Totally new thing nobody knows
--------
Corrupted";

/// The bow and a waystone as a Portuguese client copies them.
const BOW_PT: &str = "Classe do Item: Arcos
Raridade: Raro
Ruína Sombria
Arco Curto de Madeira de Cobra
--------
Qualidade: +12% (aumentado)
Dano Físico: 43-80 (aumentado)
Chance de Golpe Crítico: 5.00%
Ataques por Segundo: 1.30 (aumentado)
--------
Requer: Nível 65, 121 Des
--------
Encaixes: S S 
--------
Nível do Item: 79
--------
{ Modificador de Prefixo \"Temperado\" (Nível: 3) }
Adiciona de 12(10-15) a 22(20-25) de dano físico
{ Modificador de Prefixo \"Cruel\" (Nível: 4) }
Dano físico aumentado em 62(60-79)%
{ Modificador de Sufixo \"da Pantera\" (Nível: 4) }
+23(21-24) à Destreza
{ Modificador de Sufixo \"da Habilidade\" (Nível: 4) }
Velocidade de ataque aumentada em 8(8-10)%";

const WAYSTONE_PT: &str = "Classe do Item: Pedras-guia
Raridade: Raro
Refúgio Sombrio
Pedra-guia (Nível 15)
--------
Nível da Pedra-guia: 15
Raridade de Itens: +45%
Raridade de Monstros: +30%
Chance de obtenção de Pedra-guia: +120%
--------
Nível do Item: 79
--------
{ Modificador de Prefixo \"Amaldiçoado\" (Nível: 1) }
Jogadores são periodicamente amaldiçoados com Grilhões Temporais
{ Modificador de Sufixo \"do Ouro\" }
Ouro encontrado nesta área aumentado em 20%
{ Modificador de Sufixo \"do Mistério\" }
Coisa totalmente nova que ninguém conhece
--------
Corrompido";

/// "history": a few price checks of the last days, for the Price checks page. The currency check takes its price
/// from the poe.ninja table the Economy page shows (the bench's recorded one), so the two pages agree.
fn sample_checks(s: &mut Pover) {
    // The Economy page's own rate (its "1 Divine Orb = … ex"), so the two pages agree.
    let ex_per_div = s
        .market
        .rates
        .map(|r| r.exalted)
        .filter(|v| *v > 0.0)
        .or_else(|| s.market.divine_value("exalted").filter(|v| *v > 0.0).map(|v| 1.0 / v));
    let perfect = s.market.divine_by_name("Perfect Exalted Orb").zip(ex_per_div).map(|(d, r)| d * r);
    let now = crate::state::now_ms();
    let hour = 3_600_000;
    let check =
        |name: &str, base: &str, rarity: &str, class: &str, ago: u64, value: Option<(f64, f64, f64)>| PriceRecord {
            at: now - ago,
            name: name.into(),
            base: base.into(),
            rarity: rarity.into(),
            item_class: class.into(),
            item_level: (rarity != "Currency").then_some(81),
            league: "Conquerors of Wraeclast".into(),
            value: value.map(|v| v.0),
            low: value.map(|v| v.1),
            high: value.map(|v| v.2),
            div_rate: ex_per_div.or(Some(260.0)),
            listed: if value.is_some() { 37 } else { 0 },
            // As a real check rates it: from the listings and the range.
            confidence: value.map(|v| pover_core::trade::confidence(10, v.2 / v.1)),
            url: "https://www.pathofexile.com/trade2/search/poe2/Standard".into(),
            lines: vec![
                "+3 to Level of all Projectile Skills (3+)".into(),
                "+42% to Critical Damage Bonus (38+)".into(),
                "Item Level: 81 (81+)".into(),
            ],
            // The settings this check ran with, as a check records them.
            searched: vec![
                pover_core::tr!("Any base of {}", class),
                pover_core::tr!("Rarity: any but unique").into(),
                pover_core::tr!("Listings: {}", pover_core::tr!("Instant buyout")),
                pover_core::tr!("Listed: {}", pover_core::tr!("Any time")),
                pover_core::tr!("Priced in: {}", pover_core::tr!("Any currency")),
                pover_core::tr!("Filters start {}% under the item's rolls", 10),
            ],
            ..Default::default()
        };
    let mut list = vec![
        check("Andvarius", "Gold Ring", "Unique", "Rings", 4 * 24 * hour, Some((780.0, 520.0, 1300.0))),
        check("Storm Coil", "Snakewood Shortbow", "Rare", "Bows", 26 * hour, None),
        // Yesterday's price: a little under today's.
        check("Perfect Exalted Orb", "", "Currency", "Stackable Currency", 25 * hour, {
            let v = perfect.unwrap_or(120.0) * 0.97;
            Some((v, v * 0.95, v * 1.06))
        }),
        // The bow of the price check scenarios, at the price their recorded listings give.
        check("Grim Bane", "Snakewood Shortbow", "Rare", "Bows", 2 * hour, Some((1.0, 1.0, 2.0))),
        check("Behemoth Bite", "Vicious Talisman", "Rare", "Talismans", hour / 2, Some((3.0, 2.0, 4.0))),
    ];
    list[2].bulk = true;
    list[2].lines = vec!["Paid in exalted".into()];
    list[2].searched = vec![pover_core::tr!("Listings: {}", pover_core::tr!("Instant buyout"))];
    list[2].stack = Some(12);
    list[4].confidence = Some(Confidence::Medium);
    list[4].listed = 6;
    // Each check with its own lines, as its item has them: a unique is searched by its name (no lines, no base or
    // rarity filter); the rares by the lines their base can roll.
    list[0].lines = Vec::new();
    list[0].searched = vec![
        pover_core::tr!("Listings: {}", pover_core::tr!("Instant buyout")),
        pover_core::tr!("Listed: {}", pover_core::tr!("Any time")),
        pover_core::tr!("Priced in: {}", pover_core::tr!("Any currency")),
    ];
    list[3].lines = vec![
        "62% increased Physical Damage (55+)".into(),
        "+23 to Dexterity (20+)".into(),
        "Item Level: 81 (81+)".into(),
    ];
    list[4].lines = vec![
        "91% increased Physical Damage (81+)".into(),
        "+2.1% to Critical Hit Chance (1.8+)".into(),
        "Item Level: 81 (81+)".into(),
    ];
    let mut private = check("Gloom Veil", "Deerstalker Hood", "Rare", "Helmets", hour / 6, None);
    private.lines = vec![
        "+87 to maximum Life (78+)".into(),
        "+38% to Cold Resistance (34+)".into(),
        "+31% to Lightning Resistance (27+)".into(),
    ];
    private.private = true;
    private.league = "Demo League (PL12345)".into();
    list.push(private);
    s.demo = true;
    for r in list {
        s.save_price_record(r);
    }
}

pub fn run(state: &Entity<Pover>, what: &str, cx: &mut App) {
    if what.split(',').any(|p| p.trim() == "history" || p.trim().starts_with("page:history")) {
        // After poe.ninja's currency table (recorded) is in, or failed.
        state.update(cx, |s, cx| s.ensure_ninja("Currency", cx));
        let open = what.split(',').any(|p| p.trim() == "page:history-open");
        let state = state.clone();
        cx.spawn(async move |cx| {
            // The league's table: at start the league is Standard until the league list is in (Standard's
            // prices are another economy), so it's asked again once the league is known, then waited for.
            for _ in 0..200 {
                let ready = state
                    .update(cx, |s, cx| {
                        s.ensure_ninja("Currency", cx);
                        s.public_league() != "Standard"
                            && s.market.tables_league == s.public_league()
                            && !s.market.tables_loading.contains("Currency")
                    })
                    .unwrap_or(true);
                if ready {
                    break;
                }
                cx.background_executor().timer(std::time::Duration::from_millis(50)).await;
            }
            let _ = state.update(cx, |s, cx| {
                sample_checks(s);
                cx.notify();
            });
            // "history-open": the bow's check opened, its lines searched shown (the checks come in after the page
            // is set up, so it's opened here).
            if open {
                let found = state
                    .read_with(cx, |s, _| {
                        s.price_log.iter().find(|r| r.name == "Grim Bane").map(|r| r.id).zip(s.windows.main)
                    })
                    .ok()
                    .flatten();
                if let Some((id, main)) = found {
                    let _ = main.update(cx, |w, _, cx| {
                        w.pages.history_open.insert(id);
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }
    let page = what.split(',').find_map(|p| p.trim().strip_prefix("page:").map(str::to_string));
    // The campaign page on its first step: the character in The Riverbank, whatever the game log last said.
    if page.as_deref() == Some("campaign") {
        let state = state.clone();
        cx.spawn(async move |cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(2500)).await;
            let _ = state.update(cx, |s, cx| {
                s.game.area_id = Some("g1_1".into());
                s.game.area_level = Some(1);
                s.game.char_level = Some(1);
                s.game.on_login = false;
                cx.notify();
            });
        })
        .detach();
    }
    if let (Some(page), Some(main)) = (page, state.read(cx).windows.main) {
        let _ = main.update(cx, |view, _, cx| view.demo_page(&page, cx));
    }
    // "offscreen": the main window renders far off any monitor, without taking focus, so it can be captured
    // (PrintWindow) while someone plays. Overlays are kept off: their placement is clamped onto a monitor.
    let offscreen = what.split(',').any(|p| p.trim() == "offscreen");
    // "tall": a taller main window, to capture a long page whole; "size:1100x720" a window of that size.
    let tall = what.split(',').any(|p| p.trim() == "tall");
    let size = what.split(',').find_map(|p| {
        let (w, h) = p.trim().strip_prefix("size:")?.split_once('x')?;
        Some((w.parse::<i32>().ok()?, h.parse::<i32>().ok()?))
    });
    if offscreen {
        let hwnd = state.read(cx).windows.main_hwnd;
        cx.foreground_executor()
            .spawn(async move {
                if let Some((w, h)) = size {
                    crate::win32::window::place(hwnd, -32000, -32000, w, h);
                } else if tall {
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
            // "theme:<preset>" and "accent:<hex>": the interface in that palette.
            if let Some(id) = part.strip_prefix("theme:") {
                let accent = s.config.appearance.accent.as_deref().and_then(crate::theme::parse_hex);
                s.set_theme(id, accent, cx);
                continue;
            }
            if let Some(hex) = part.strip_prefix("accent:") {
                let preset = s.config.appearance.theme.clone();
                s.set_theme(&preset, crate::theme::parse_hex(hex), cx);
                continue;
            }
            match part {
                // Pover in Portuguese.
                "pt" => {
                    s.config.language.app = pover_core::i18n::Lang::Pt;
                    pover_core::i18n::set_lang(pover_core::i18n::Lang::Pt);
                    s.data = pover_core::data::GameData::get(pover_core::i18n::Lang::Pt);
                }
                // A Portuguese game client (game words, the builders' searches).
                "game-pt" => {
                    s.config.language.game = pover_core::i18n::Lang::Pt;
                    pover_core::i18n::set_game_lang(pover_core::i18n::Lang::Pt);
                    s.data = pover_core::data::GameData::get(s.config.language.app);
                    s.ensure_pt_dicts(cx);
                }
                "hud" => {
                    if offscreen {
                        s.config.hud.enabled = true;
                        s.config.hud.hide_outside_campaign = false;
                        s.config.hud.position = Some(crate::overlay::PARK);
                    }
                    s.game.area_id = Some("g1_2".into());
                    s.game.area_level = Some(2);
                    s.game.char_level = Some(4);
                    s.game.on_login = false;
                }
                // Opens, closes and opens again the HUD's window off every monitor, and logs whether it went where
                // it was placed each time (it once stayed parked: the popup of a key press never showed).
                "overlay-reopen" if offscreen => overlay_reopen(cx),
                "item" | "waystone" | "waystone-pt" => {
                    // POVER_DEMO_ITEM: a file with another item's copied text for "item".
                    let custom = std::env::var("POVER_DEMO_ITEM").ok().and_then(|f| std::fs::read_to_string(f).ok());
                    let raw = match part {
                        "item" => custom.as_deref().unwrap_or(BOW),
                        "waystone" => WAYSTONE,
                        _ => WAYSTONE_PT,
                    };
                    let raw = &s.demo_pt_text(raw);
                    if let Some(item) = parse_item(raw) {
                        s.show_item(item, raw.to_string(), cx);
                        // Off-screen: parked where it can be captured, before it is drawn at the cursor.
                        if offscreen && let Some(slot) = &s.windows.item {
                            let (x, y) = crate::overlay::PARK;
                            slot.show(crate::overlay::Placement::At { x, y }, cx);
                        }
                    }
                }
                "price" | "price-bulk" | "price-pt" => {
                    // POVER_DEMO_ITEM: a file with an item's copied text, to price that one instead (it may be one
                    // copied on a Portuguese client).
                    let custom = std::env::var("POVER_DEMO_ITEM").ok().and_then(|f| std::fs::read_to_string(f).ok());
                    let raw = custom.as_deref().unwrap_or(match part {
                        "price" => BOW,
                        "price-bulk" => DIVINE,
                        _ => BOW_PT,
                    });
                    let raw = &s.demo_pt_text(raw);
                    if let Some(item) = parse_item(raw) {
                        // "private": as if a private league were set (no search, a link to the trade site).
                        if what.split(',').any(|p| p.trim() == "private") {
                            s.config.trade.private_league = "Demo League (PL12345)".into();
                        }
                        // "pobhelp" opens the steps to connect Path of Building; "pobwait" waits for the build on
                        // the Build page to be calculated first (with page:build), so the check starts with its
                        // lines.
                        let pobhelp = what.split(',').any(|p| p.trim() == "pobhelp");
                        if what.split(',').any(|p| p.trim() == "pobwait") {
                            cx.spawn(async move |this, cx| {
                                for _ in 0..120 {
                                    cx.background_executor().timer(std::time::Duration::from_millis(500)).await;
                                    let ready = this.read_with(cx, |s, _| s.pob.summary.is_some() && !s.pob.busy);
                                    if ready.unwrap_or(true) {
                                        break;
                                    }
                                }
                                let _ = this.update(cx, |s, cx| open_price_demo(s, item, offscreen, pobhelp, cx));
                            })
                            .detach();
                        } else {
                            open_price_demo(s, item, offscreen, pobhelp, cx);
                        }
                        // "pin": once the listings are in, pins the first one beside the window and marks the
                        // second as the player's own; "hover": as if the mouse were on the first.
                        let pin = what.split(',').any(|p| p.trim() == "pin");
                        if pin || what.split(',').any(|p| p.trim() == "hover") {
                            cx.spawn(async move |this, cx| {
                                cx.background_executor().timer(std::time::Duration::from_secs(6)).await;
                                let _ = this.update(cx, |s, cx| {
                                    if let Some(p) = &mut s.price {
                                        let first = p.listings.first().map(|l| l.id.clone());
                                        if pin {
                                            p.expanded = first;
                                            if let Some(l) = p.listings.get_mut(1) {
                                                l.own = true;
                                            }
                                        } else {
                                            p.hovered = first;
                                        }
                                    }
                                    s.price_listing_shown(cx);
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
                        // "filters": once the first search is out, the toolbar's icons set (the bow's base, rare only,
                        // not corrupted) and the seller chip changed, without a second search.
                        if what.split(',').any(|p| p.trim() == "filters") {
                            cx.spawn(async move |this, cx| {
                                cx.background_executor().timer(std::time::Duration::from_secs(5)).await;
                                let _ = this.update(cx, |s, cx| {
                                    s.price_edit(cx, |p| {
                                        p.status = pover_core::trade::ListingStatus::Available;
                                        if let Some(q) = &mut p.query {
                                            q.switch_base(None);
                                            q.rarity = Some("rare");
                                            q.corrupted = Some(false);
                                        }
                                    })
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
                // Stash prices over a 1080p game window, parked off the screen (the tags and the strip are captured
                // as their own windows). "stash-essences" shows the essence tab.
                "stash" | "stash-essences" if offscreen => {
                    if part == "stash-essences" {
                        s.config.stash.tab = "essences".into();
                    }
                    let (x, y) = crate::overlay::PARK;
                    s.stash_open(crate::win32::window::Rect { x, y, w: 1920, h: 1080 }, None, cx);
                }
                // The Remnant window's prices, read from POVER_DEMO_IMAGE (a screenshot of the game, PNG) instead
                // of the screen.
                "remnant" if offscreen => {
                    if let Ok(file) = std::env::var("POVER_DEMO_IMAGE") {
                        s.stash_demo_remnant(file, cx);
                    }
                }
                // The build guide in game (the made-up build of the Guide page): its step's card, the notices of a
                // new step (its level, an area of its level) and the HUD's line, for a character at level 31.
                "build-card" | "build-card-compact" | "build-notice" | "build-notice-area" | "build-hud" => {
                    if s.guides.list.is_empty() {
                        s.guide_demo(crate::ui::guide::DEMO_BUILD, cx);
                    }
                    s.guides.park = offscreen;
                    if part == "build-card-compact" {
                        s.config.build_guide.compact = true;
                    }
                    let part = part.to_string();
                    // After the game log's own level is in.
                    cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(std::time::Duration::from_millis(2500)).await;
                        let _ = this.update(cx, |s, cx| {
                            use crate::guide_game::{NoticeKind, StepCard};
                            s.game.char_level = Some(31);
                            if part == "build-hud" {
                                let (x, y) = crate::overlay::PARK;
                                s.config.hud.enabled = true;
                                s.config.hud.hide_outside_campaign = false;
                                s.config.hud.position = Some((x, y));
                            }
                            // The campaign where the character is, so the main window behind agrees with the
                            // overlays: Spires of Deshar (Act 2, area level 30), or Chimeral Wetlands (Act 3, 36)
                            // for the notice of an area of the next step's level.
                            let (area, level) = if part == "build-notice-area" { ("g3_5", 36) } else { ("g2_9_2", 30) };
                            s.game.area_id = Some(area.into());
                            s.game.area_level = Some(level);
                            let now = crate::state::now_ms();
                            s.guide.on_area(s.data, &s.config.guide, area, true, now);
                            s.game.on_login = false;
                            let Some(g) = s.guide_followed().cloned() else { return };
                            for v in g.steps.iter().filter_map(|st| st.tree.as_ref()).map(|t| t.version.clone()) {
                                s.guide_tree_want(&v, cx);
                            }
                            match part.as_str() {
                                // The card of the step the character is on, as the HUD's line opens it.
                                "build-card" | "build-card-compact" => {
                                    let step = s.guide_step_now().unwrap_or(0);
                                    s.guides.card = Some(StepCard { guide: g.id.clone(), step })
                                }
                                // The notice of the next step, on reaching its level.
                                "build-notice" => {
                                    let next = s
                                        .guide_step_now()
                                        .and_then(|i| pover_core::build_guide::next_step(&g.steps, i));
                                    if let Some(n) = next {
                                        s.game.char_level = g.steps[n].start().or(s.game.char_level);
                                        s.guide_notice(g.id.clone(), n, NoticeKind::Level);
                                    }
                                }
                                "build-notice-area" => {
                                    s.game.char_level = Some(33);
                                    s.guide_notice(g.id.clone(), 3, NoticeKind::Area { area_level: 36 });
                                }
                                _ => {}
                            }
                            cx.notify();
                        });
                    })
                    .detach();
                }
                "regex" | "macros" => {
                    s.open_menu(if part == "regex" { MenuKind::Regex } else { MenuKind::Macros }, cx);
                    // Off screen: parked where it can be captured, in the same frame it opens at the cursor.
                    if offscreen && let Some(slot) = &s.windows.menu {
                        let (x, y) = crate::overlay::PARK;
                        slot.show(crate::overlay::Placement::At { x, y }, cx);
                    }
                }
                _ => {}
            }
        }
        cx.notify();
    });
}

/// See "overlay-reopen". Needs "hud" before it.
fn overlay_reopen(cx: &mut gpui::Context<Pover>) {
    const SPOT: (i32, i32) = (-30000, -30000);
    cx.spawn(async move |this, cx| {
        for round in 1..=3 {
            let _ = this.update(cx, |s, cx| {
                s.config.hud.position = Some(SPOT);
                s.hud_hidden = false;
                cx.notify();
            });
            cx.background_executor().timer(std::time::Duration::from_millis(1500)).await;
            let check = |s: &mut Pover, what: &str| {
                let slot = s.windows.hud.clone();
                let at = slot.as_ref().and_then(|h| h.rect()).map(|r| (r.x, r.y));
                let kept = s.config.hud.position;
                let ok = at == Some(SPOT) && kept == Some(SPOT);
                let verdict = if ok { "OK" } else { "WRONG" };
                log::info!("overlay-reopen {round} {what}: {verdict} (window at {at:?}, saved {kept:?})");
                slot
            };
            let slot = this.update(cx, |s, _| check(s, "opened")).ok().flatten();
            // Taken off the screen by something else, as minimizing does: back to its spot, and not saved there.
            if let Some(slot) = &slot {
                crate::win32::window::move_to(slot.hwnd(), crate::overlay::PARK.0, crate::overlay::PARK.1);
            }
            cx.background_executor().timer(std::time::Duration::from_millis(700)).await;
            let _ = this.update(cx, |s, _| {
                check(s, "moved away");
                s.hud_hidden = true;
            });
            cx.background_executor().timer(std::time::Duration::from_millis(500)).await;
            if let Some(slot) = slot {
                let _ = cx.update(|cx| slot.close_if_hidden_for(std::time::Duration::ZERO, cx));
            }
            cx.background_executor().timer(std::time::Duration::from_millis(500)).await;
        }
    })
    .detach();
}
