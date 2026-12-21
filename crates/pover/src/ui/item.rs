//! Item popup beside the cursor after a copy in game: quick links for any item, and a verdict for waystones.

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, ClickEvent, Context, Div, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    Render, SharedString, StatefulInteractiveElement, Styled, Subscription, Window, div, px, rgb, rgba,
};
use pover_core::data::MapModType;
use pover_core::i18n::{self, Lang};
use pover_core::item::{ModKind, ParsedItem, craft_of_exile_url, modifiers_page, poe2db_url, wiki_url};
use pover_core::item_lang::PtDicts;
use pover_core::map::{MAP_PROPS, MapInfo, MapModHit, RiskLevel, UNKNOWN_MOD, Verdict, skulls};
use pover_core::tr;

use crate::overlay::{self, Slot};
use crate::state::Pover;
use crate::theme;
use crate::ui::build::delta;
use crate::ui::main_window::Tab;
use crate::ui::widgets::{chip, tip};
use crate::win32::window::open_external;

pub struct ItemPopup {
    slot: Slot,
    state: Entity<Pover>,
    /// "Show all modifiers" is open (for the item it was opened on).
    expanded: Option<String>,
    _observe: Subscription,
}

impl ItemPopup {
    pub fn new(slot: Slot, state: Entity<Pover>, cx: &mut Context<Self>) -> Self {
        let observe = cx.observe(&state, |_, _, cx| cx.notify());
        Self { slot, state, expanded: None, _observe: observe }
    }
}

pub fn rarity_color(rarity: &str) -> u32 {
    match rarity {
        "Magic" => 0x8ea8ff,
        "Rare" => 0xfbe57a,
        "Unique" => 0xe5803c,
        // The game's colours: currency tan, gems teal.
        "Currency" => 0xc8b98f,
        "Gem" => 0x7cd6c8,
        _ => theme::text(),
    }
}

fn risk_color(risk: RiskLevel) -> u32 {
    match risk {
        RiskLevel::Good => theme::good(),
        RiskLevel::Low => theme::info(),
        RiskLevel::Medium => theme::warn(),
        RiskLevel::High => theme::danger(),
    }
}

/// Craft of Exile takes the whole item in the URL; past ~1900 characters the shell may cut it, so a small local
/// page redirects instead.
fn open_craft_of_exile(raw: &str) {
    let url = craft_of_exile_url(raw);
    if url.len() <= 1900 {
        open_external(&url);
        return;
    }
    let file = std::env::temp_dir().join("pover-craft-of-exile.html");
    let html = format!(
        "<!doctype html><meta charset=utf-8><title>Craft of Exile</title><script>location.replace({});</script>",
        serde_json::to_string(&url).unwrap_or_default()
    );
    match std::fs::write(&file, html) {
        Ok(()) => open_external(&file.to_string_lossy()),
        Err(err) => log::warn!("could not write the Craft of Exile redirect: {err}"),
    }
}

fn tile(
    id: &'static str,
    glyph: &'static str,
    label: &'static str,
    enabled: bool,
    on_click: impl Fn() + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .h(px(30.))
        .px(px(8.))
        .flex()
        .items_center()
        .gap(px(6.))
        .rounded(px(4.))
        .border_1()
        .border_color(rgb(theme::border()))
        .bg(rgb(theme::panel()))
        .text_size(px(12.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(if enabled { theme::text() } else { theme::faint() }))
        .child(div().font_family(theme::FONT_SYMBOL).text_color(rgb(theme::muted())).child(glyph))
        .child(div().flex_1().child(label))
        // Opens a website, as the price window's links say.
        .child(
            div()
                .font_family(theme::FONT_SYMBOL)
                .font_weight(FontWeight::NORMAL)
                .text_size(px(11.))
                .text_color(rgb(theme::faint()))
                .child("↗"),
        )
        .when(enabled, |d| {
            d.cursor_pointer()
                .hover(|s| s.border_color(rgb(theme::accent_dim())).bg(rgb(theme::panel_hi())))
                .on_click(move |_, _, _| on_click())
        })
}

/// Prices the item on the trade site (same as the price check hotkey).
fn price_tile(state: &Entity<Pover>, hotkey: &str) -> impl IntoElement {
    let state = state.clone();
    div()
        .id("t-price")
        .h(px(30.))
        .px(px(10.))
        .flex()
        .items_center()
        .gap(px(8.))
        .rounded(px(4.))
        .border_1()
        .border_color(rgb(theme::accent_dim()))
        .bg(rgba(theme::with_alpha(theme::accent(), 0.10)))
        .text_size(px(12.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(theme::accent_hi()))
        .cursor_pointer()
        .hover(|s| s.border_color(rgb(theme::accent())).bg(rgba(theme::with_alpha(theme::accent(), 0.18))))
        // Scales: what it's worth (the other rows' pictures are symbols too).
        .child(div().font_family(theme::FONT_SYMBOL).text_size(px(14.)).text_color(rgb(theme::accent())).child("⚖"))
        .child(div().flex_1().child(tr!("Price check")))
        .when(!hotkey.is_empty(), |d| {
            d.child(
                div()
                    .font_family(theme::FONT_MONO)
                    .text_size(px(10.))
                    .font_weight(FontWeight::NORMAL)
                    .text_color(rgb(theme::faint()))
                    .child(SharedString::from(hotkey.to_string())),
            )
        })
        .on_click(move |_, _, cx| state.update(cx, |s, cx| s.price_from_item(cx)))
}

/// Opens the item on the Crafting page of the main window.
fn craft_tile(state: &Entity<Pover>) -> impl IntoElement {
    let state = state.clone();
    div()
        .id("t-craft")
        .h(px(30.))
        .px(px(10.))
        .flex()
        .items_center()
        .gap(px(8.))
        .rounded(px(4.))
        .border_1()
        .border_color(rgb(theme::border()))
        .bg(rgb(theme::panel()))
        .text_size(px(12.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(theme::text()))
        .cursor_pointer()
        .hover(|s| s.border_color(rgb(theme::accent_dim())).bg(rgb(theme::panel_hi())))
        .child(div().font_family(theme::FONT_SYMBOL).text_color(rgb(theme::muted())).child("⚒"))
        .child(div().flex_1().child(tr!("Simulate crafting")))
        // Where it goes: Pover's Crafting page, with this item on it.
        .child(div().text_size(px(10.5)).text_color(rgb(theme::muted())).child(tr!("opens the Crafting page")))
        .on_click(move |_, _, cx| {
            let (item, main) = {
                let s = state.read(cx);
                (s.item.as_ref().map(|c| c.item.clone()), s.windows.main)
            };
            if let (Some(item), Some(main)) = (item, main) {
                let _ = main.update(cx, |w, _, cx| w.craft_load(&item, cx));
                state.update(cx, |s, cx| s.show_main(true, cx));
            }
        })
}

/// What the copied item would change in the player's Path of Building build, in the slot where it helps most.
/// A click opens the comparison on the Build page.
fn build_tile(state: &Entity<Pover>, s: &Pover, raw: &str) -> Option<impl IntoElement> {
    let (for_raw, result) = s.pob.popup.as_ref()?;
    if for_raw != raw {
        return None;
    }
    let boss = s.pob.summary.as_ref().map(|x| x.boss_kind).unwrap_or_default();
    let faint = |t: String| div().text_size(px(11.)).text_color(rgb(theme::faint())).child(t);
    let change = |label: String, before: Option<f64>, after: Option<f64>| {
        let (text, color) = delta(before, after).unwrap_or(("=".into(), theme::faint()));
        div()
            .flex()
            .flex_col()
            .child(div().text_size(px(10.)).text_color(rgb(theme::faint())).child(label))
            .child(div().font_family(theme::FONT_MONO).text_size(px(12.)).text_color(rgb(color)).child(text))
    };
    let body = match result {
        None => faint(tr!("Path of Building is calculating…").to_string()),
        Some(Err(e)) => faint(e.clone()),
        Some(Ok(c)) => match c.best_slot() {
            None => faint(tr!("Your build can't use this item.").to_string()),
            Some(b) => div()
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(faint(match &b.current {
                    Some(cur) => tr!("{} · replacing {}", b.label, cur),
                    None => tr!("{} · empty", b.label),
                }))
                .child(
                    div()
                        .flex()
                        .gap(px(12.))
                        .child(change(tr!("Map DPS").into(), b.map.before.dps(), b.map.after.dps()))
                        .child(change(
                            crate::ui::build::boss_kind_dps_label(boss),
                            b.boss.before.dps(),
                            b.boss.after.dps(),
                        ))
                        .child(change(
                            tr!("Effective HP").into(),
                            b.boss.before.get("TotalEHP"),
                            b.boss.after.get("TotalEHP"),
                        )),
                ),
        },
    };
    let state = state.clone();
    Some(
        div()
            .id("t-build")
            .px(px(10.))
            .py(px(6.))
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded(px(4.))
            .border_1()
            .border_color(rgb(theme::border()))
            .bg(rgb(theme::panel()))
            .cursor_pointer()
            .hover(|s| s.border_color(rgb(theme::accent_dim())).bg(rgb(theme::panel_hi())))
            .child(div().text_color(rgb(theme::muted())).text_size(px(12.)).child("⚔"))
            .child(div().flex_1().min_w(px(0.)).child(body))
            .on_click(move |_, _, cx| {
                let main = state.read(cx).windows.main;
                if let Some(main) = main {
                    let _ = main.update(cx, |w, _, cx| {
                        w.tab = Tab::Build;
                        w.pages.pob_view = crate::ui::build::BuildView::Compare;
                        w.pages.pob_preview = None;
                        cx.notify();
                    });
                }
                state.update(cx, |s, cx| {
                    s.pob_popup_to_page();
                    s.show_main(true, cx);
                });
            }),
    )
}

/// No build picked: a line that says what one would add here, and opens the Build page.
fn build_hint(state: &Entity<Pover>) -> impl IntoElement {
    let state = state.clone();
    div()
        .id("t-build-hint")
        .flex()
        .items_center()
        .gap(px(6.))
        .px(px(2.))
        .text_size(px(11.))
        .text_color(rgb(theme::accent()))
        .cursor_pointer()
        .hover(|d| d.underline())
        .child(div().flex_none().font_family(theme::FONT_SYMBOL).child("⚔"))
        // One short link: the popup's answers stay its largest text.
        .child(div().flex_1().min_w(px(0.)).truncate().child(tr!("Pick a build to compare this item →")))
        .on_click(move |_, _, cx| {
            let main = state.read(cx).windows.main;
            if let Some(main) = main {
                let _ = main.update(cx, |w, _, cx| {
                    w.tab = Tab::Build;
                    cx.notify();
                });
            }
            state.update(cx, |s, cx| s.show_main(true, cx));
        })
}

/// The item can go to the crafting simulator: a normal, magic or rare item of a kind with a modifier pool.
fn craftable(item: &ParsedItem) -> bool {
    matches!(item.rarity.as_str(), "Normal" | "Magic" | "Rare")
        && !item.corrupted
        && pover_core::craft::data().kinds.iter().any(|k| pover_core::item::covers_class(&k.cls, &item.item_class))
}

/// A waystone property's tile. `ok`: a farm criterion of the player's, met (★) or not (☆).
fn stat_box(value: String, label: String, ok: Option<bool>) -> Div {
    let color = match ok {
        Some(true) => theme::good(),
        Some(false) => theme::muted(),
        None => theme::text(),
    };
    let mark = match ok {
        Some(true) => Some(("★", theme::gold())),
        Some(false) => Some(("☆", theme::faint())),
        None => None,
    };
    div()
        .flex_1()
        .min_w(px(0.))
        .overflow_hidden()
        .px(px(8.))
        .py(px(5.))
        .rounded(px(4.))
        .bg(rgb(theme::panel_hi()))
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .child(
                    div()
                        .font_family(theme::FONT_MONO)
                        .text_size(px(14.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(color))
                        .child(value),
                )
                .children(mark.map(|(m, c)| {
                    div().font_family(theme::FONT_SYMBOL).text_size(px(11.)).text_color(rgb(c)).child(m)
                })),
        )
        // At most two lines (a long Portuguese label made one tile taller than the others); the whole label on hover.
        // The game's longest one has a short form that fits ("Chance de obtenção de Pedra-guia" was cut mid-word).
        .child(
            div()
                .id(SharedString::from(format!("stat-{label}")))
                .text_size(px(10.))
                .line_height(px(12.))
                .h(px(24.))
                .overflow_hidden()
                .line_clamp(2)
                .text_ellipsis()
                .text_color(rgb(theme::faint()))
                .tooltip(tip(vec![label.clone().into()]))
                .child(short_label(&label)),
        )
}

/// A waystone property in the words of the waystone's tooltip.
/// A tile's label in at most two lines of a 90 px tile: "Chance de obtenção de Pedra-guia" → "Chance de Pedra-guia".
fn short_label(label: &str) -> String {
    if label.chars().count() > 26 { label.replace(" de obtenção de ", " de ") } else { label.to_string() }
}

fn prop_label(prop: &str) -> &str {
    let label = MAP_PROPS.iter().find(|(id, _)| *id == prop).map_or(prop, |(_, l)| l);
    // The waystone's own words: as the game client writes them, beside its modifiers in that language.
    if pover_core::i18n::game_lang() == pover_core::i18n::Lang::Pt {
        let en = match label {
            "Pack Size" => "Monster Pack Size",
            "Monster Rarity" => "Rare Monsters",
            l => l,
        };
        if let Some(pt) = pover_core::item_lang::pt_label(en) {
            return pt;
        }
    }
    match label {
        "Item Rarity" => tr!("Item Rarity"),
        "Item Quantity" => tr!("Item Quantity"),
        "Monster Pack Size" | "Pack Size" => tr!("Monster Pack Size"),
        // The waystone's tooltip line: "Rare Monsters: +30%" (more rare monsters, not their rarity).
        "Monster Rarity" | "Rare Monsters" => tr!("Rare Monsters"),
        "Waystone Drop Chance" => tr!("Waystone Drop Chance"),
        "Monster Effectiveness" => tr!("Monster Effectiveness"),
        other => other,
    }
}

/// A modifier's text, in the game client's language when known (the line as the game writes it).
fn hit_text(s: &Pover, hit: &MapModHit) -> String {
    if hit.id.starts_with("p-") || hit.id == UNKNOWN_MOD {
        return hit.label.clone();
    }
    s.data.map_mods.iter().find(|d| d.id == hit.id).and_then(|d| d.game_text()).unwrap_or_else(|| hit.label.clone())
}

/// A modifier's line as the game prints it: the item's numbers put in the template's `#` slots ("#% increased Gold
/// found in this Area" with "20%" → "20% increased Gold found in this Area"). When the numbers don't fit the slots
/// (a modifier found twice, "10% + 20%"), the template with its numbers after it.
fn fill_value(label: &str, value: &str) -> String {
    if value.is_empty() {
        return label.to_string();
    }
    let slots = label.matches('#').count();
    let parts: Vec<&str> = if value.contains(" + ") { Vec::new() } else { value.split('/').collect() };
    if slots == 0 || parts.len() != slots {
        return format!("{label} ({value})");
    }
    let mut out = String::new();
    let mut rest = label;
    for part in parts {
        let i = rest.find('#').unwrap_or(rest.len());
        let (before, after) = rest.split_at(i);
        out.push_str(before);
        let mut v = part;
        // The template's own sign and % stay; the number's are dropped ("+#%" with "+20%" → "+20%").
        if before.ends_with(['+', '-']) {
            v = v.trim_start_matches(['+', '-']);
        }
        let after = &after[1.min(after.len())..];
        if after.starts_with('%') {
            v = v.trim_end_matches('%');
        }
        out.push_str(v);
        rest = after;
    }
    out.push_str(rest);
    out
}

fn mod_line(s: &Pover, hit: &MapModHit, color: u32) -> Div {
    let n = skulls(hit.rank);
    let label = hit_text(s, hit);
    let text = fill_value(&label, &hit.value);
    // Its danger as the Maps page rates it: one skull and the number (1–3) in a small chip, readable over the game,
    // in a column of its own so every line's text starts in one place.
    div()
        .flex()
        .gap(px(6.))
        .text_size(px(12.))
        .line_height(px(16.))
        .child(div().w(px(34.)).flex_none().flex().items_center().when(n > 0, |d| {
            d.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .px(px(4.))
                    .h(px(16.))
                    .rounded(px(3.))
                    .bg(rgba(theme::with_alpha(theme::danger(), 0.18)))
                    .text_color(rgb(theme::danger()))
                    .font_weight(FontWeight::BOLD)
                    .child(div().font_family(theme::FONT_SYMBOL).text_size(px(11.)).child("☠"))
                    .child(div().font_family(theme::FONT_MONO).text_size(px(11.)).child(n.to_string())),
            )
        }))
        .child(div().flex_1().min_w(px(0.)).text_color(rgb(color)).child(text))
}

/// A profile the verdict used: "☠ Default". With other profiles to go to, a click switches to the next one.
fn profile_pill(
    id: &'static str,
    symbol: &'static str,
    color: u32,
    kind: &str,
    name: &str,
    others: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(4.))
        .min_w(px(0.))
        .px(px(6.))
        .h(px(20.))
        .rounded(px(3.))
        .border_1()
        .border_color(rgb(theme::border()))
        .text_size(px(11.))
        .child(div().font_family(theme::FONT_SYMBOL).text_color(rgb(color)).child(symbol))
        .child(div().flex_none().text_color(rgb(theme::muted())).child(format!("{kind}:")))
        .child(div().min_w(px(0.)).overflow_hidden().text_color(rgb(theme::text())).child(name.to_string()))
        // A button (raised): ⇄ switches to the next profile; with only one, › goes to the Maps page to make more (↗ is
        // for websites, as the link tiles under it).
        .cursor_pointer()
        .bg(rgb(theme::panel_hi()))
        .border_color(rgb(theme::border_hi()))
        .hover(|s| s.border_color(rgb(theme::accent_dim())))
        .child(div().font_family(theme::FONT_SYMBOL).text_color(rgb(theme::muted())).child(if others {
            "⇄"
        } else {
            "›"
        }))
        // What a click does, on hover: no help line under the pills on every waystone.
        .tooltip(tip(vec![if others {
            tr!("Next profile").into()
        } else {
            tr!("Make more profiles on the Maps page").into()
        }]))
        .on_click(on_click)
}

/// What to do with the waystone, in a word or two: its risk weighed against the farm criteria it meets.
fn advice(v: &Verdict) -> &'static str {
    match (v.risk, v.farm_hits > 0) {
        (RiskLevel::High, false) => tr!("skip it"),
        (RiskLevel::High, true) | (RiskLevel::Medium, _) => tr!("run with care"),
        (_, true) => tr!("worth running"),
        (_, false) => tr!("safe to run"),
    }
}

fn waystone(
    s: &Pover,
    info: &MapInfo,
    rarity: &str,
    v: &Verdict,
    expanded: bool,
    profiles: impl IntoElement,
    toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    let title = match info.tier {
        // A Portuguese client: its own base line ("Pedra-guia (Nível 15)"), beside its own tiles and modifiers.
        Some(t) if pover_core::i18n::game_lang() == pover_core::i18n::Lang::Pt => {
            format!("{} (Nível {t})", pover_core::i18n::game_word("waystone"))
        }
        // As the game names it: "Waystone (Tier 15)".
        Some(t) => tr!("Waystone (Tier {})", t),
        None => info.name.clone(),
    };
    // Tier 1 is area level 65, one more per tier (Tier 16: 80); then how many modifiers it has: its own lines only
    // (a starred property is a tile, not a modifier), the same count in every client language.
    let own: Vec<&MapModHit> = info.mods.iter().filter(|m| m.kind != MapModType::Props).collect();
    let n = own.len() + info.unknown.len();
    let count = if n == 1 { tr!("1 map modifier").to_string() } else { tr!("{} map modifiers", n) };
    // Neutral modifiers (no skull, no star): not in the verdict's lists, but in "show more" so every line is there.
    let neutral: Vec<&MapModHit> = own.iter().copied().filter(|m| m.rank == 0 && m.interest == 0).collect();
    let area = Some(match info.tier.filter(|t| (1..=16).contains(t)) {
        Some(t) => format!("{} · {count}", tr!("Area level {}", 64 + t)),
        None => count,
    });
    // Its rarity in words too (magic waystones can still be made rare, rares desecrated), the title in its colour.
    let rarity_word = match rarity {
        // In the line's own language: an English line keeps "Rare" whatever the client (no "Raro · Area level").
        "Magic" | "Rare" | "Unique" | "Normal" if pover_core::i18n::lang() == pover_core::i18n::Lang::En => {
            Some(rarity.to_string())
        }
        "Magic" | "Rare" | "Unique" | "Normal" => Some(pover_core::i18n::game_word(&rarity.to_lowercase())),
        _ => None,
    };
    let area = area.map(|a| match rarity_word {
        Some(r) => format!("{r} · {a}"),
        None => a,
    });
    // The verdict first, on a row of its own: the risk, then what to do with it, weighed against the farm. Then the
    // waystone, its tier and area level on one line.
    let mut card = div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .px(px(6.))
                        .h(px(18.))
                        .flex()
                        .items_center()
                        .rounded(px(3.))
                        .bg(rgb(risk_color(v.risk)))
                        .text_color(rgb(theme::bg()))
                        .text_size(px(11.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(format!("{} · {}", v.risk.title(), advice(v))),
                )
                .child(div().flex_1())
                // The item's state, as the game writes it (red text): not a chip like the verdict's.
                .when(info.corrupted, |d| {
                    d.child(div().text_color(rgb(theme::danger())).text_size(px(11.)).child(tr!("Corrupted")))
                }),
        )
        .child(
            // The title, then its rarity, area level and count on a line of their own: the same two lines in every
            // client language, so the verdict below never moves.
            div()
                .flex()
                .flex_col()
                .gap(px(1.))
                .child(
                    div()
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(rarity_color(rarity)))
                        .child(title),
                )
                .children(area.map(|a| div().text_size(px(11.)).text_color(rgb(theme::muted())).child(a))),
        );
    card = card.child(profiles);
    let tiles: Vec<&str> = info.summary.iter().take(3).map(|st| st.prop.as_str()).collect();
    if !info.summary.is_empty() {
        // What a tile's mark means, on hover: a tile without one isn't a farm criterion of the profile. Kept out of
        // the card, which is read in a second.
        let marked = info.summary.iter().take(3).any(|st| st.ok.is_some());
        card = card.child(
            div()
                .id("ws-tiles")
                .flex()
                .gap(px(4.))
                .children(
                    info.summary
                        .iter()
                        .take(3)
                        .map(|st| stat_box(st.value.clone(), prop_label(&st.prop).to_string(), st.ok)),
                )
                .when(marked, |d| {
                    d.tooltip(crate::ui::widgets::tip(vec![
                        tr!("★ met · ☆ not met · no mark: not in your farm profile").into(),
                    ]))
                }),
        );
    }
    // What it's run for first, right under the tiles that carry it; then what to watch out for.
    if v.farm_hits > 0 || !v.wanted.is_empty() {
        // A property already on a tile (with its ★) isn't listed again.
        let on_tile = |h: &&MapModHit| {
            MAP_PROPS.iter().any(|(id, prop)| *id == h.id && tiles.contains(prop))
                || (h.id == "p-pack" && tiles.contains(&"Pack Size"))
        };
        let listed: Vec<&MapModHit> = v.wanted.iter().filter(|h| !on_tile(h)).collect();
        let all_on_tiles = listed.is_empty() && !v.wanted.is_empty();
        card = card
            .child(div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(theme::gold())).child(
                if all_on_tiles {
                    // The tiles above carry the criteria: how many of them are met.
                    let rated: Vec<bool> = info.summary.iter().take(3).filter_map(|st| st.ok).collect();
                    let met = rated.iter().filter(|ok| **ok).count();
                    if rated.len() > met {
                        tr!("★ {} of {} farm criteria met", met, rated.len())
                    } else {
                        tr!("★ {} farm criteria met (marked above)", v.farm_hits)
                    }
                } else {
                    tr!("★ {} farm criteria met", v.farm_hits)
                },
            ))
            .children(listed.into_iter().map(|h| mod_line(s, h, theme::gold())));
    }
    if !v.key.is_empty() {
        card = card
            .child(
                div()
                    .id("ws-danger")
                    .flex()
                    .gap(px(4.))
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(theme::danger()))
                    .child(div().font_family(theme::FONT_SYMBOL).child("☠"))
                    .child(if v.key.len() == 1 {
                        tr!("1 dangerous modifier").to_string()
                    } else {
                        tr!("{} dangerous modifiers", v.key.len())
                    })
                    // What the number in the chip means, on hover (as the ★ legend of the tiles).
                    .tooltip(crate::ui::widgets::tip(vec![tr!("☠ 1–3: how much your risk profile fears it").into()])),
            )
            .children(v.key.iter().map(|h| mod_line(s, h, theme::text())));
    }
    let more = v.rest.len() + neutral.len() + info.unknown.len();
    // Two lines or fewer: shown as they are, a button to show them would take as much room.
    let inline = more <= 2;
    if more > 0 {
        if expanded || inline {
            // Each kind under its own heading: a neutral line under "1 dangerous modifier" read as a second danger.
            let heading = |text: String| {
                div()
                    .pt(px(2.))
                    .text_size(px(11.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(theme::muted()))
                    .child(text)
            };
            if !v.rest.is_empty() || !neutral.is_empty() {
                card = card
                    .child(heading(tr!("Other modifiers").to_string()))
                    .children(v.rest.iter().map(|h| mod_line(s, h, theme::muted())))
                    .children(neutral.iter().map(|h| mod_line(s, h, theme::muted())));
            }
            if !info.unknown.is_empty() {
                card = card.child(heading(tr!("Not rated · rate it on the Maps page").to_string())).children(
                    info.unknown.iter().map(|l| {
                        div()
                            .flex()
                            .gap(px(6.))
                            .text_size(px(12.))
                            .line_height(px(16.))
                            .child(
                                div()
                                    .w(px(34.))
                                    .flex_none()
                                    .font_family(theme::FONT_MONO)
                                    .text_size(px(11.))
                                    .text_color(rgb(theme::warn()))
                                    .child("?"),
                            )
                            .child(div().flex_1().min_w(px(0.)).text_color(rgb(theme::muted())).child(l.clone()))
                    }),
                );
            }
        }
    }
    if more > 0 && !inline {
        card = card.child(
            div()
                .id("ws-more")
                .h(px(24.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(4.))
                .border_1()
                .border_color(rgb(theme::border()))
                .bg(rgb(theme::panel()))
                .text_size(px(11.))
                .text_color(rgb(theme::muted()))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(theme::panel_hi())).text_color(rgb(theme::text())))
                .child(if expanded {
                    tr!("Hide modifiers ⌃").to_string()
                } else {
                    // Whether the folded lines hold any danger, so the fold needn't be opened to know.
                    let risky = v.rest.iter().filter(|h| h.rank > 0).count();
                    match (more, risky) {
                        (1, 0) => tr!("Show 1 more modifier (no danger) ⌄").to_string(),
                        (1, _) => tr!("Show 1 more modifier (low danger) ⌄").to_string(),
                        (n, 0) => tr!("Show {} more modifiers (no danger) ⌄", n),
                        (n, r) => tr!("Show {} more modifiers ({} low danger) ⌄", n, r),
                    }
                })
                .on_click(toggle),
        );
    }
    card
}

fn links(item: &ParsedItem, raw: &str) -> Div {
    let page = item.lookup_name().to_string();
    let mods = modifiers_page(item);
    let raw = raw.to_string();
    let corrupted = item.corrupted;
    let (p1, p2) = (page.clone(), page);
    let wiki = tile("t-wiki", "▤", "Wiki", !p1.is_empty(), move || open_external(&wiki_url(&p1)));
    let db = tile("t-db", "◫", "PoE2DB", !p2.is_empty(), move || open_external(&poe2db_url(&p2)));
    let modifiers = tile("t-mods", "≡", tr!("Modifiers"), !mods.is_empty(), {
        let mods = mods.clone();
        move || open_external(&poe2db_url(&mods))
    });
    let cell = |t: AnyElement| div().flex_1().min_w(px(0.)).child(t);
    // A corrupted item can't be crafted any more: no Craft of Exile, and the three others on one row (a lone
    // "Modifiers" on a second row made the popup taller and lopsided).
    if corrupted {
        return div()
            .flex()
            .gap(px(4.))
            .child(cell(wiki.into_any_element()))
            .child(cell(db.into_any_element()))
            .child(cell(modifiers.into_any_element()));
    }
    let coe = tile("t-coe", "◈", "Craft of Exile", true, move || open_craft_of_exile(&raw));
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(div().flex().gap(px(4.)).child(cell(wiki.into_any_element())).child(cell(db.into_any_element())))
        .child(div().flex().gap(px(4.)).child(cell(modifiers.into_any_element())).child(cell(coe.into_any_element())))
}

impl Render for ItemPopup {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let toggle = cx.listener(|this: &mut Self, _: &ClickEvent, _, cx| {
            let raw = this.state.read(cx).item.as_ref().map(|c| c.raw.clone());
            this.expanded = if this.expanded == raw { None } else { raw };
            cx.notify();
        });
        let s = self.state.read(cx);
        let Some(card) = &s.item else {
            return overlay::fit(&self.slot, div().size(px(1.)));
        };
        let item = &card.item;
        let expanded = self.expanded.as_deref() == Some(card.raw.as_str());
        // A Portuguese client: the names as it writes them.
        let game = (i18n::game_lang() == Lang::Pt).then(|| s.market.pt.as_deref().unwrap_or(PtDicts::offline()));
        let named = |en: &str| game.and_then(|d| d.pt_name(en)).unwrap_or(en).to_string();

        let name_color = rarity_color(&item.rarity);
        let mut sub: Vec<String> = Vec::new();
        if !item.item_class.is_empty() {
            sub.push(game.and_then(|d| d.pt_class(&item.item_class)).unwrap_or(&item.item_class).to_string());
        }
        if let Some(l) = item.item_level {
            sub.push(tr!("Item level {}", l));
        }
        if let Some(q) = item.quality {
            sub.push(tr!("Quality {}%", q));
        }
        // What the item rolled, so it needn't be opened to remember: a weapon's DPS and its first modifiers.
        let mut rolled: Vec<Div> = Vec::new();
        if let Some((p, e, c)) = pover_core::trade::weapon_dps(item).filter(|(p, e, c)| p + e + c > 0.0) {
            let mut parts = Vec::new();
            for (v, label) in [(p, "pDPS"), (e, "eDPS"), (c, "cDPS")] {
                if v > 0.0 {
                    // As the price check writes it (cut to the tenth): "79.9 pDPS" in both windows.
                    parts.push(format!("{} {label}", pover_core::trade::format_number(v)));
                }
            }
            if parts.len() > 1 {
                parts.insert(
                    0,
                    format!("{} DPS", pover_core::trade::format_number(pover_core::trade::floor_tenth(p + e + c))),
                );
            }
            // What a buyer weighs next: the speed and the critical chance, as the tooltip writes them.
            if let Some(aps) = item.property("Attacks per Second") {
                parts.push(tr!("{} APS", aps.split_whitespace().next().unwrap_or(aps)));
            }
            if let Some(crit) = item.property("Critical Hit Chance") {
                parts.push(tr!("{} crit", crit.split_whitespace().next().unwrap_or(crit)));
            }
            rolled.push(div().text_size(px(11.5)).text_color(rgb(theme::gold())).child(parts.join(" · ")));
        } else {
            // Armour pieces: their defences, as the tooltip writes them.
            let defences: Vec<String> = [
                ("Armour", tr!("Armour")),
                ("Evasion Rating", tr!("Evasion")),
                ("Energy Shield", tr!("Energy Shield")),
                ("Block chance", tr!("Block")),
            ]
            .into_iter()
            .filter_map(|(prop, label)| {
                item.property(prop).map(|v| format!("{} {label}", v.split_whitespace().next().unwrap_or(v)))
            })
            .collect();
            if !defences.is_empty() {
                rolled.push(div().text_size(px(11.5)).text_color(rgb(theme::gold())).child(defences.join(" · ")));
            }
        }
        // What it needs to wear, and the room left for modifiers (a copy with tiers says which are which).
        // Two fixed lines: the requirement, then the room left (a line that wrapped by itself left a "·" at its end).
        let requires = item.level_req.filter(|l| *l > 0).map(|lv| {
            if item.attr_req.is_empty() {
                tr!("Requires Level {}", lv)
            } else {
                tr!("Requires Level {}, {}", lv, item.attr_req)
            }
        });
        if let Some(r) = requires {
            rolled.push(div().text_size(px(11.)).text_color(rgb(theme::muted())).child(r));
        }
        let mut needs: Vec<String> = Vec::new();
        let cap = match item.rarity.as_str() {
            "Rare" => Some(3usize),
            "Magic" => Some(1),
            _ => None,
        };
        if let Some(cap) = cap.filter(|_| item.advanced && !item.unidentified && !item.corrupted) {
            let count = |k: ModKind| item.mods.iter().filter(|m| m.kind == k).count();
            let (p, sfx) = (cap.saturating_sub(count(ModKind::Prefix)), cap.saturating_sub(count(ModKind::Suffix)));
            if p > 0 {
                needs.push(if p == 1 { tr!("1 open prefix").to_string() } else { tr!("{} open prefixes", p) });
            }
            if sfx > 0 {
                needs.push(if sfx == 1 { tr!("1 open suffix").to_string() } else { tr!("{} open suffixes", sfx) });
            }
        }
        // Its augment sockets, and how many are empty: they weigh on its value and its crafting.
        if item.sockets > 0 {
            let filled = (item.mods.iter().filter(|m| m.kind == ModKind::Rune).count() as u32).min(item.sockets);
            let empty = item.sockets - filled;
            needs.push(match (item.sockets, empty) {
                (1, 1) => tr!("1 empty socket").to_string(),
                (n, e) if e == n => tr!("{} empty sockets", n),
                (n, 0) => tr!("{} sockets, all filled", n),
                (n, e) => tr!("{} sockets, {} empty", n, e),
            });
        }
        if !needs.is_empty() {
            // Each part whole: one too long for the line goes to the next, never cut in two ("2 / empty sockets"),
            // and the "·" starts the part after it, so no line ends in one.
            rolled.push(
                div().flex().flex_wrap().text_size(px(11.)).text_color(rgb(theme::muted())).children(
                    needs
                        .into_iter()
                        .enumerate()
                        .map(|(i, n)| div().whitespace_nowrap().child(if i > 0 { format!("\u{a0}· {n}") } else { n })),
                ),
            );
        }
        if matches!(item.rarity.as_str(), "Magic" | "Rare") && !item.unidentified {
            // Each modifier's first line with its tier as the Price check writes it ("P3", "S4"), when the copy
            // has it (Ctrl+Alt+C).
            let lines: Vec<(Option<String>, &String)> = item
                .mods
                .iter()
                .filter(|m| {
                    matches!(m.kind, ModKind::Prefix | ModKind::Suffix | ModKind::Explicit | ModKind::Desecrated)
                })
                .flat_map(|m| {
                    let tier = m.tier.map(|t| match m.kind {
                        ModKind::Prefix => format!("P{t}"),
                        ModKind::Suffix => format!("S{t}"),
                        _ => format!("T{t}"),
                    });
                    m.lines.iter().enumerate().map(move |(n, l)| (tier.clone().filter(|_| n == 0), l))
                })
                .collect();
            let tiers = lines.iter().any(|(t, _)| t.is_some());
            // Three lines; a fourth is shown rather than counted ("+1 more" would take its room).
            let shown = if lines.len() == 4 { 4 } else { 3 };
            for (tier, line) in lines.iter().take(shown) {
                let text = game.map_or_else(|| line.to_string(), |d| d.pt_stat(line, None));
                rolled.push(
                    div()
                        .flex()
                        .gap(px(5.))
                        .text_size(px(11.5))
                        .when(tiers, |d| {
                            d.child(
                                div()
                                    .w(px(22.))
                                    .flex_none()
                                    .font_family(theme::FONT_MONO)
                                    .text_size(px(10.5))
                                    // A step brighter than other grey text: it sits over the game.
                                    .text_color(rgb(theme::mix(theme::muted(), theme::text(), 0.4)))
                                    .children(tier.clone()),
                            )
                        })
                        .child(div().flex_1().min_w(px(0.)).text_color(rgb(0x8ea8ff)).child(text)),
                );
            }
            if lines.len() > shown {
                rolled.push(
                    div()
                        .text_size(px(10.5))
                        .text_color(rgb(theme::muted()))
                        .child(tr!("+{} more modifiers (see Price check)", lines.len() - shown)),
                );
            }
        }
        let header = div()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(px(6.))
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(name_color))
                            .child(SharedString::from(named(&item.name))),
                    )
                    .when(!item.base.is_empty() && item.base != item.name, |d| {
                        d.child(
                            div()
                                .text_size(px(12.))
                                .text_color(rgb(theme::muted()))
                                .child(SharedString::from(named(&item.base))),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .gap(px(6.))
                    .text_size(px(11.))
                    .text_color(rgb(theme::faint()))
                    .child(sub.join(" · "))
                    .when(item.unidentified, |d| d.child(chip(tr!("Unidentified"), theme::warn())))
                    .when(item.corrupted && !item.is_waystone(), |d| d.child(chip(tr!("Corrupted"), theme::danger())))
                    .when(item.mirrored, |d| d.child(chip(tr!("Mirrored"), theme::info()))),
            )
            .when(!rolled.is_empty(), |d| {
                d.child(
                    div()
                        .mt(px(6.))
                        .pt(px(5.))
                        .border_t_1()
                        .border_color(rgb(theme::border()))
                        .flex()
                        .flex_col()
                        .gap(px(1.))
                        .children(rolled),
                )
            });

        let content = div()
            .w(px(320.))
            .p(px(10.))
            .rounded(px(6.))
            .border_1()
            .border_color(rgb(theme::border_hi()))
            .bg(rgba(theme::with_alpha(theme::bg(), 0.96)))
            .font_family(theme::FONT_UI)
            .text_color(rgb(theme::text()))
            .flex()
            .flex_col()
            .gap(px(8.))
            .map(|d| match &card.map {
                Some((info, v)) => {
                    use pover_core::map_profiles::{self as profiles, Farm, Risk};
                    let m = &s.config.map_info;
                    let (risks, farms) = (profiles::names::<Risk>(m).len(), profiles::names::<Farm>(m).len());
                    let (st1, st2) = (self.state.clone(), self.state.clone());
                    // One profile of a kind: its pill opens the Maps page, where profiles are made.
                    let open_maps = |state: &Entity<Pover>, cx: &mut App| {
                        if let Some(main) = state.read(cx).windows.main {
                            let _ = main.update(cx, |w, _, cx| {
                                w.tab = Tab::Maps;
                                cx.notify();
                            });
                        }
                        state.update(cx, |s, cx| s.show_main(true, cx));
                    };
                    let row = div()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .child(profile_pill(
                            "ws-risk",
                            "☠",
                            theme::danger(),
                            tr!("Risk"),
                            &m.profile,
                            risks > 1,
                            move |_, _, cx| {
                                if risks > 1 {
                                    st1.update(cx, |s, cx| s.next_map_profile(true, cx))
                                } else {
                                    open_maps(&st1, cx)
                                }
                            },
                        ))
                        .child(profile_pill(
                            "ws-farm",
                            "★",
                            theme::gold(),
                            tr!("Farm"),
                            &m.farm_profile,
                            farms > 1,
                            move |_, _, cx| {
                                if farms > 1 {
                                    st2.update(cx, |s, cx| s.next_map_profile(false, cx))
                                } else {
                                    open_maps(&st2, cx)
                                }
                            },
                        ));
                    d.child(waystone(s, info, &card.item.rarity, v, expanded, row, toggle))
                }
                None => d.child(header),
            })
            .when(s.config.trade.enabled, |d| d.child(price_tile(&self.state, &s.config.hotkeys.price_check)))
            .when(craftable(item), |d| d.child(craft_tile(&self.state)))
            .children(build_tile(&self.state, s, &card.raw))
            // Gear and no build picked: where the build comparison comes from.
            .when(
                card.map.is_none()
                    && !s.config.pob.no_popup
                    && s.config.pob.build.is_none()
                    && pover_core::pob::is_equipment(&item.item_class),
                |d| d.child(build_hint(&self.state)),
            )
            .child(links(item, &card.raw));
        overlay::fit(&self.slot, content)
    }
}

#[cfg(test)]
mod tests {
    use super::fill_value;

    #[test]
    fn a_waystone_line_gets_its_numbers_in_place() {
        assert_eq!(fill_value("#% increased Gold found in this Area", "20%"), "20% increased Gold found in this Area");
        assert_eq!(
            fill_value("Ouro encontrado nesta área aumentado em #%", "20%"),
            "Ouro encontrado nesta área aumentado em 20%"
        );
        assert_eq!(fill_value("+#% to Monster Elemental Resistances", "+30%"), "+30% to Monster Elemental Resistances");
        assert_eq!(
            fill_value("Monsters deal #% of Damage as Extra Fire", "25%"),
            "Monsters deal 25% of Damage as Extra Fire"
        );
        assert_eq!(fill_value("Adds # to # Fire Damage", "10/20"), "Adds 10 to 20 Fire Damage");
        // No number, or numbers that don't fit the slots.
        assert_eq!(
            fill_value("Players are Cursed with Temporal Chains", ""),
            "Players are Cursed with Temporal Chains"
        );
        assert_eq!(fill_value("#% more Monster Life", "10% + 20%"), "#% more Monster Life (10% + 20%)");
        assert_eq!(fill_value("Item Rarity", "+30%"), "Item Rarity (+30%)");
    }
}
