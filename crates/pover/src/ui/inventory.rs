//! The Build page's inventory: the build's items where the game's inventory panel draws them, the jewels below.
//! Each item shows its picture (poe2db's art) or its class's icon, and its mods on hover. A click opens its card
//! over the inventory: its mods, and Find upgrades when Pover can search one for it.

use std::collections::HashMap;
use std::path::PathBuf;

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, AppContext, Context, Div, FontWeight, InteractiveElement, IntoElement, ObjectFit, ParentElement,
    Render, Stateful, StatefulInteractiveElement, Styled, StyledImage, Window, anchored, deferred, div, img, px, rgb,
    rgba, svg,
};
use pover_core::inventory::{self, HEIGHT, Layout, Place, WIDTH};
use pover_core::pob::{Selection, Summary, UpgradeFocus, WornItem};
use pover_core::{i18n, tr};

use crate::images::Picture;
use crate::theme;
use crate::ui::build::{BuildView, focus_label};
use crate::ui::icons;
use crate::ui::item::rarity_color;
use crate::ui::main_window::MainWindow;
use crate::ui::widgets::{button, choice, icon_button, primary_button, tip};

/// The smallest and largest cell of the game's inventory grid, in pixels: as big as the workspace lets it be.
pub const MIN_CELL: f32 = 34.;
pub const MAX_CELL: f32 = 60.;
/// Inside a slot.
const SLOT_BG: u32 = 0x0b0c0f;

type Pics = HashMap<Picture, PathBuf>;

/// The pictures of the items worn.
pub fn wanted(summary: &Summary) -> Vec<Picture> {
    summary.worn.iter().filter_map(art).map(|a| Picture::Art(a.to_string())).collect()
}

pub(crate) fn art(item: &WornItem) -> Option<&'static str> {
    let unique = matches!(item.rarity.as_deref(), Some("UNIQUE" | "RELIC"));
    unique
        .then(|| inventory::unique_art(item.name.as_deref()?))
        .flatten()
        .or_else(|| inventory::base_art(item.base.as_deref()?))
        // A magic item's base is inside its name ("Rawhide Belt of the Whelping").
        .or_else(|| {
            (item.rarity.as_deref() == Some("MAGIC")).then(|| inventory::base_art_in(item.name.as_deref()?)).flatten()
        })
}

/// The colour of PoB's rarity, as the item popup draws it.
pub(crate) fn rarity(item: &WornItem) -> u32 {
    rarity_color(match item.rarity.as_deref() {
        Some("UNIQUE" | "RELIC") => "Unique",
        Some("RARE") => "Rare",
        Some("MAGIC") => "Magic",
        _ => "Normal",
    })
}

pub(crate) fn line_color(kind: &str) -> u32 {
    match kind {
        "enchant" | "rune" => 0x9fb8e8,
        "fractured" => 0xc9a66b,
        "desecrated" => 0xd88a6a,
        "crafted" => 0xb8c6ff,
        _ => 0x8ea8ff,
    }
}

/// The block of the tooltip a line is in: enchantments and runes, then implicits, then the others.
fn block(kind: &str) -> u8 {
    match kind {
        "enchant" | "rune" => 0,
        "implicit" => 1,
        _ => 2,
    }
}

/// What a line is, said beside it when its colour means something ("implicit", "fractured"...): the colour is
/// never the only sign.
fn line_tag(kind: &str) -> Option<String> {
    Some(match kind {
        "implicit" => tr!("implicit").to_string(),
        "enchant" => tr!("enchant").to_string(),
        "rune" => i18n::game_word("rune").to_lowercase(),
        "fractured" => i18n::game_word("fractured").to_lowercase(),
        "desecrated" => i18n::game_word("desecrated").to_lowercase(),
        "crafted" => tr!("crafted").to_string(),
        _ => return None,
    })
}

/// An item's lines as the game's tooltip has them, left-aligned: enchantments and runes, implicits and the others
/// apart with a rule; each line in its colour, with what it is beside it when the colour means something. A line
/// Path of Building doesn't calculate (`unsupported`) is grey and says so. `first`: a rule above the first block too.
pub(crate) fn item_lines<'a>(
    lines: impl IntoIterator<Item = (&'a str, &'a str, bool)>,
    size: f32,
    first: bool,
) -> Vec<Div> {
    item_lines_tiered(lines, size, first, |_| None)
}

/// A modifier line's tier on the card. A hybrid modifier's lines ("+73 to Evasion Rating" and "+25 to maximum
/// Energy Shield") are one modifier: the tier is on its first line, and a bar at the left joins them.
#[derive(Clone)]
enum LineTier {
    One(String),
    First(String),
    Rest,
}

/// [`item_lines`], each line with its modifier's tier beside it ("T2") when `tier` knows it.
fn item_lines_tiered<'a>(
    lines: impl IntoIterator<Item = (&'a str, &'a str, bool)>,
    size: f32,
    first: bool,
    tier: impl Fn(&str) -> Option<LineTier>,
) -> Vec<Div> {
    let mut out = Vec::new();
    let mut last = None;
    for (text, kind, unsupported) in lines {
        let b = block(kind);
        if last != Some(b) {
            if last.is_some() || first {
                out.push(div().h(px(1.)).mt(px(4.)).mb(px(2.)).bg(rgb(theme::border_hi())));
            }
            last = Some(b);
        }
        let t = tier(text);
        let hybrid = matches!(t, Some(LineTier::First(_) | LineTier::Rest));
        let badge = match t {
            Some(LineTier::One(s) | LineTier::First(s)) => Some(s),
            _ => None,
        };
        out.push(
            div()
                .pt(px(2.))
                .when(hybrid, |d| d.border_l_2().border_color(rgb(theme::border_hi())).pl(px(5.)))
                .flex()
                // Tags and tiers beside the line's first line, also when a long line wraps (a baseline would put
                // them beside its last line).
                .items_start()
                .gap(px(6.))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .text_size(px(size))
                        .text_color(rgb(if unsupported { theme::faint() } else { line_color(kind) }))
                        // A skill it names as the Skills tab writes it ("Engulf in Darkness").
                        .child(pover_core::inventory::gem_names_cased(text).into_owned()),
                )
                .children(
                    match (line_tag(kind), unsupported) {
                        (Some(t), true) => Some(tr!("{} · not counted", t)),
                        (None, true) => Some(tr!("not counted").to_string()),
                        (t, false) => t,
                    }
                    .map(|t| {
                        div()
                            .flex_none()
                            .pt(px((size - 9.5) * 0.75))
                            .text_size(px(9.5))
                            .text_color(rgb(theme::faint()))
                            .child(t)
                    }),
                )
                .children(badge.map(|t| {
                    div()
                        .flex_none()
                        .mt(px((size - 9.5) * 0.4))
                        .px(px(3.))
                        .rounded(px(2.))
                        .bg(rgb(theme::panel_hi()))
                        .font_family(theme::FONT_MONO)
                        .text_size(px(9.5))
                        .text_color(rgb(theme::muted()))
                        .child(t)
                })),
        );
    }
    out
}

/// An item's name, base and mods, laid out as the game's tooltip.
///
/// Block layout, not a flex column: a column measures a line's height before its width is known, so a long mod
/// that wraps (in a tooltip) would run into the next line.
/// The item card's width: wide enough that a long modifier ("Leech 8.52% of Physical Attack Damage as Life") keeps
/// to one line.
const CARD_W: f32 = 340.;
/// How far the card keeps from the window's edges: clear of the title bar and the status bar.
const CARD_MARGIN: f32 = 34.;
/// Where a card that would run past the window's top lands instead: below the page's tab bar (Equipment · Passive
/// tree · Skills and its hint), not over it.
const CARD_TOP: f32 = 138.;

fn card_margins() -> gpui::Edges<gpui::Pixels> {
    gpui::Edges { top: px(CARD_TOP), right: px(CARD_MARGIN), bottom: px(CARD_MARGIN), left: px(CARD_MARGIN) }
}

pub fn item_card(item: &WornItem) -> Div {
    card_of(item, false)
}

/// An item's key numbers, as the hand editor reads it: item level and quality, then its defences with all that adds
/// to them; and each modifier line's tier ("T2"), by its text.
fn key_numbers(item: &WornItem) -> (Vec<String>, Vec<String>, HashMap<String, LineTier>) {
    let mut facts = Vec::new();
    if let Some(l) = item.item_level.filter(|l| *l > 0) {
        facts.push(tr!("Item level {}", l).to_string());
    }
    if let Some(q) = item.quality.filter(|q| *q > 0) {
        facts.push(format!("{} +{q}%", i18n::game_word("quality")));
    }
    let mut defences = Vec::new();
    let mut tiers = HashMap::new();
    if let Some(b) = pover_core::build_item::BuildItem::read(item) {
        for d in b.craft.defences() {
            let v = d.value.round() as i64;
            let unit = if d.defence == pover_core::craft::Defence::Block { "%" } else { "" };
            defences.push(format!("{} {v}{unit}", i18n::game_word(d.defence.word())));
        }
        if !b.unique {
            for m in &b.craft.mods {
                let Some((t, _)) = m.def.and_then(|id| b.craft.kind().tier(id)) else { continue };
                let lines = b.craft.lines_of(m);
                let hybrid = lines.len() > 1;
                for (i, line) in lines.into_iter().enumerate() {
                    let mark = match (hybrid, i) {
                        (false, _) => LineTier::One(format!("T{t}")),
                        (true, 0) => LineTier::First(format!("T{t}")),
                        _ => LineTier::Rest,
                    };
                    tiers.insert(line, mark);
                }
            }
        }
    }
    (facts, defences, tiers)
}

/// A row of facts ("Item level 82 · Quality +20%"), each kept whole: a line wraps between them, never inside one.
fn fact_row(facts: &[String]) -> Div {
    let last = facts.len().saturating_sub(1);
    div().pt(px(3.)).flex().flex_wrap().font_family(theme::FONT_MONO).text_size(px(11.)).children(
        facts.iter().enumerate().map(|(i, f)| {
            div()
                .whitespace_nowrap()
                .text_color(rgb(theme::muted()))
                .child(if i < last { format!("{f} · ") } else { f.clone() })
        }),
    )
}

/// The card of an item: its name, base and lines; `full`, also its key numbers and its modifiers' tiers.
fn card_of(item: &WornItem, full: bool) -> Div {
    let color = rarity(item);
    let name = item.name.clone().unwrap_or_default();
    let base = item.base.clone().filter(|b| *b != name);
    let (facts, defences, tiers) = if full { key_numbers(item) } else { Default::default() };
    let mut out = div()
        .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(color)).child(name))
        .children(base.map(|b| div().pt(px(2.)).text_size(px(12.)).text_color(rgb(color)).child(b)))
        .when(!facts.is_empty(), |d| d.child(fact_row(&facts)))
        // The defences on a line of their own: what the item gives, apart from what it is.
        .when(!defences.is_empty(), |d| d.child(fact_row(&defences)));
    out = out.children(item_lines_tiered(
        item.lines.iter().map(|l| (l.text.as_str(), l.kind.as_str(), l.unsupported)),
        12.,
        true,
        |text| tiers.get(text).cloned(),
    ));
    if !item.active {
        out = out.child(div().pt(px(4.)).text_size(px(11.)).text_color(rgb(theme::faint())).child(tr!("Not in use")));
    }
    out
}

/// An item's tooltip.
pub(crate) struct ItemTip(pub(crate) WornItem);

impl Render for ItemTip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .max_w(px(380.))
            .px(px(10.))
            .py(px(7.))
            .rounded(px(4.))
            .border_1()
            .border_color(rgb(theme::border_hi()))
            .bg(rgb(theme::raised()))
            .font_family(theme::FONT_UI)
            .child(item_card(&self.0))
    }
}

/// A slot of `w` × `h` pixels: its item's picture or its class's icon (faint when empty), lit when picked.
pub(crate) fn slot_box(
    id: (&'static str, usize),
    slot: &str,
    w: f32,
    h: f32,
    item: Option<&WornItem>,
    pics: &Pics,
    on: bool,
) -> Stateful<Div> {
    let class = item.and_then(|i| inventory::base_class(i.base.as_deref()?)).or_else(|| inventory::slot_class(slot));
    let icon = class.and_then(icons::icon);
    let file = item.and_then(art).and_then(|a| pics.get(&Picture::Art(a.to_string()))).cloned();
    let side = w.min(h);
    let inner: AnyElement = match (file, item, icon) {
        (Some(f), _, _) => img(f).size_full().object_fit(ObjectFit::Contain).into_any_element(),
        (None, Some(i), Some(p)) => svg().path(p).size(px(side * 0.6)).text_color(rgb(rarity(i))).into_any_element(),
        // An empty slot: its outline, dim (a filled one, the boots, would otherwise read as an item), and "empty"
        // under it when there's room: never taken for a picture that didn't load.
        (None, None, Some(p)) => {
            let outline =
                svg().path(p).size(px(side * 0.5)).text_color(rgba(theme::with_alpha(theme::border_hi(), 0.6)));
            if side >= 40. {
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(3.))
                    .child(outline)
                    .child(div().text_size(px(9.5)).text_color(rgb(theme::faint())).child(tr!("empty")))
                    .into_any_element()
            } else {
                outline.into_any_element()
            }
        }
        // An item with neither: the slot's name (PoB's "Arm 2"). An empty weapon slot shows nothing.
        (None, Some(_), None) => {
            div().text_size(px(10.)).text_color(rgb(theme::faint())).child(slot.to_string()).into_any_element()
        }
        (None, None, None) => div().into_any_element(),
    };
    let border = match item {
        // The slot picked: a plain light ring, so the accent never reads as one of the legend's colours.
        _ if on => rgba(theme::with_alpha(theme::text(), 0.9)),
        Some(i) => rgba(theme::with_alpha(rarity(i), 0.75)),
        None => rgba(theme::with_alpha(theme::border_hi(), 1.0)),
    };
    div()
        .id(id)
        .w(px(w))
        .h(px(h))
        .p(px(3.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(3.))
        .border_1()
        .when(on, |d| d.border_2().bg(rgba(theme::with_alpha(theme::text(), 0.08))))
        .when(!on, |d| d.bg(rgb(SLOT_BG)))
        .border_color(border)
        .when(item.is_some_and(|i| !i.active), |d| d.opacity(0.5))
        .when(item.is_some(), |d| d.cursor_pointer().hover(|d| d.border_color(rgb(theme::border_hi()))))
        .child(inner)
}

impl MainWindow {
    /// An item clicked in the inventory: its card opens. A weapon of the other set switches to that set: the
    /// build is calculated with it.
    fn pob_pick_item(&mut self, slot: String, other_set: Option<u8>, cx: &mut Context<Self>) {
        self.pages.pob_item = Some(slot);
        if let Some(n) = other_set {
            self.state.update(cx, |s, cx| s.pob_select(Selection { weapon_set: Some(n), ..Default::default() }, cx));
        }
        cx.notify();
    }

    /// Find upgrades for a slot: the results take the inventory's place. A slot already searched shows what was
    /// found; another is searched on trade.
    pub(crate) fn pob_find_upgrades(&mut self, slot: String, cx: &mut Context<Self>) {
        self.pages.pob_item = None;
        self.pages.pob_view = BuildView::Upgrades;
        self.pages.pob_preview = None;
        self.state.update(cx, |s, cx| {
            let u = &s.pob.upgrades;
            let found = u.slot.as_deref() == Some(slot.as_str())
                && (u.search.is_some() || u.waiting || u.phase != crate::pob::upgrades::UpgradePhase::Idle);
            if !found {
                s.pob_upgrade_slot(slot, cx);
                s.pob_upgrade_search(cx);
            }
        });
        cx.notify();
    }

    /// The card of the item clicked: its mods, and Find upgrades with what the upgrade should improve.
    fn pob_item_card(&mut self, summary: &Summary, item: &WornItem, cx: &mut Context<Self>) -> Div {
        let upgradable = summary.gear.iter().any(|g| g.slot == item.slot);
        let focus = self.state.read(cx).config.pob.upgrade_focus.get(&item.slot).copied().unwrap_or_default();
        let speed_kind = summary.speed_kind.clone();
        let mut card = div()
            .w(px(CARD_W))
            .p(px(10.))
            .rounded(px(6.))
            .border_1()
            .border_color(rgb(theme::border_hi()))
            .bg(rgb(theme::raised()))
            .shadow_lg()
            .flex()
            .flex_col()
            .gap(px(8.))
            .occlude()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.pages.pob_item = None;
                cx.notify();
            }))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(6.))
                    .child(div().flex_1().min_w(px(0.)).child(card_of(item, true)))
                    .child(icon_button(
                        "pob-item-close",
                        "✕",
                        cx.listener(|this, _, _, cx| {
                            this.pages.pob_item = None;
                            cx.notify();
                        }),
                    )),
            );
        if crate::ui::build_hand::can_change(item) {
            let slot = item.slot.clone();
            card = card.child(
                div().flex().child(
                    button(
                        "pob-hand-open",
                        tr!("Change by hand"),
                        cx.listener(move |this, _, _, cx| this.pob_hand_open(slot.clone(), cx)),
                    )
                    .tooltip(tip(vec![
                        tr!("Change its modifiers, tiers and values, quality, sockets and runes as on the Crafting page.").into(),
                        tr!("The build is calculated with each change; Save in build keeps them.").into(),
                    ])),
                ),
            );
        }
        if upgradable {
            let mut look = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(4.))
                .child(div().pr(px(2.)).text_size(px(11.)).text_color(rgb(theme::faint())).child(tr!("Look for")));
            for f in UpgradeFocus::ALL {
                let slot = item.slot.clone();
                look = look.child(choice(
                    ("pob-card-focus", f as usize),
                    focus_label(f, speed_kind.as_deref()),
                    focus == f,
                    cx.listener(move |this, _, _, cx| {
                        let slot = slot.clone();
                        this.state.update(cx, |s, cx| {
                            s.pob_upgrade_slot(slot, cx);
                            s.pob_upgrade_focus(f, cx);
                        });
                    }),
                ));
            }
            let slot = item.slot.clone();
            card = card.child(look).child(div().flex().child(primary_button(
                "pob-find-upgrades",
                tr!("Find upgrades"),
                cx.listener(move |this, _, _, cx| this.pob_find_upgrades(slot.clone(), cx)),
            )));
        }
        card
    }

    /// The build's inventory as the game draws it, `cell` pixels to a cell of its grid, then its jewels and the
    /// items with no place in it. The item clicked has its card open over it.
    pub(crate) fn pob_inventory(&mut self, summary: &Summary, cell: f32, cx: &mut Context<Self>) -> Div {
        let wanted = wanted(summary);
        let pics = self.state.update(cx, |s, cx| s.pictures(&wanted, cx));
        let picked = self.pages.pob_item.clone();
        // The weapon set in use takes the big slots.
        let weapon_set = summary.weapon_set.unwrap_or_else(|| {
            summary.worn.iter().filter(|w| w.active).find_map(|w| inventory::weapon_set_of(&w.slot)).unwrap_or(1)
        });
        // Up to six charm slots since 1.0: Charm 4–6 make a second row.
        let two_charm_rows = summary.worn.iter().any(|w| matches!(w.slot.as_str(), "Charm 4" | "Charm 5" | "Charm 6"));
        let layout = Layout { weapon_set, two_charm_rows };
        let worn: HashMap<&str, &WornItem> = summary.worn.iter().map(|w| (w.slot.as_str(), w)).collect();
        let mut boxes: Vec<(String, Place)> = inventory::always(layout).map(|(s, p)| (s.to_string(), p)).collect();
        for w in &summary.worn {
            if let Some(p) = inventory::place(&w.slot, layout)
                && !boxes.iter().any(|(s, _)| *s == w.slot)
            {
                boxes.push((w.slot.clone(), p));
            }
        }

        let item = |id: (&'static str, usize), slot: &str, w: f32, h: f32, this: &mut Context<Self>| {
            let found = worn.get(slot).copied();
            let on = picked.as_deref() == Some(slot);
            let b = slot_box(id, slot, w, h, found, &pics, on);
            match found {
                Some(i) => {
                    let tip = i.clone();
                    let slot = slot.to_string();
                    let other_set = (!i.active).then(|| inventory::weapon_set_of(&slot)).flatten();
                    b.when(!on, |b| b.tooltip(move |_, cx| cx.new(|_| ItemTip(tip.clone())).into()))
                        .on_click(this.listener(move |this, _, _, cx| this.pob_pick_item(slot.clone(), other_set, cx)))
                }
                None => b,
            }
        };

        let mut doll = div().relative().flex_none().w(px(WIDTH * cell)).h(px(HEIGHT * cell));
        let mut anchor = None;
        for (i, (slot, p)) in boxes.iter().enumerate() {
            let b = item(("pob-inv", i), slot, p.w * cell, p.h * cell, cx);
            doll = doll.child(b.absolute().left(px(p.x * cell)).top(px(p.y * cell)));
            // The other weapon set's small slots say which set they are, as the game's I / II tabs do.
            if let Some(n) = inventory::weapon_set_of(slot).filter(|n| *n != weapon_set) {
                doll = doll.child(
                    div()
                        .absolute()
                        .left(px(p.x * cell + 2.))
                        .top(px(p.y * cell + 2.))
                        .px(px(3.))
                        .rounded(px(2.))
                        .bg(rgba(theme::with_alpha(theme::bg(), 0.85)))
                        .border_1()
                        .border_color(rgb(theme::border_hi()))
                        .font_family(theme::FONT_MONO)
                        .text_size(px(9.))
                        .text_color(rgb(theme::muted()))
                        .child(match n {
                            1 => "I",
                            2 => "II",
                            _ => "III",
                        }),
                );
            }
            if picked.as_deref() == Some(slot.as_str()) {
                // A slot in the lower half opens its card upward from the inventory's bottom edge: the card stays
                // over the Equipment panel, never past its bottom and over the jewel row, and a tall card never
                // climbs over the tab bar above (as one opening up from the gloves would).
                let low = p.y + p.h / 2. > HEIGHT / 2.;
                anchor = Some(((p.x + p.w) * cell + 8., if low { HEIGHT * cell } else { p.y * cell }, low));
            }
        }

        // Below: the jewels (in the tree, or in an item's other sockets), then what the game's panel has no place for.
        let unplaced = summary.worn.iter().filter(|w| inventory::place(&w.slot, layout).is_none());
        let (jewels, other): (Vec<&WornItem>, Vec<&WornItem>) = unplaced.partition(|w| inventory::is_jewel(&w.slot));
        let jewel_cell = (cell * 0.8).max(MIN_CELL);
        let row = |label: &str, id: &'static str, items: &[&WornItem], cx: &mut Context<Self>| {
            let mut r =
                div().flex().flex_wrap().justify_center().items_center().gap(px(5.)).child(
                    div().pr(px(4.)).text_size(px(11.)).text_color(rgb(theme::faint())).child(label.to_string()),
                );
            for (i, w) in items.iter().enumerate() {
                r = r.child(item((id, i), &w.slot, jewel_cell, jewel_cell, cx));
            }
            r
        };
        let jewel_row = (!jewels.is_empty()).then(|| row(tr!("Jewels"), "pob-inv-jewel", &jewels, cx));
        let other_row = (!other.is_empty()).then(|| row(tr!("Also worn"), "pob-inv-other", &other, cx));

        // The card of the item clicked, beside it (on its other side when the window has no room).
        let open = picked.as_deref().and_then(|slot| worn.get(slot).copied()).cloned();
        let card = open.map(|w| self.pob_item_card(summary, &w, cx));
        match (card, anchor) {
            (Some(card), Some((x, y, low))) => {
                let corner = if low { gpui::Corner::BottomLeft } else { gpui::Corner::TopLeft };
                doll = doll.child(div().absolute().left(px(x)).top(px(y)).child(
                    deferred(anchored().anchor(corner).snap_to_window_with_margin(card_margins()).child(card))
                        .with_priority(1),
                ));
            }
            (Some(card), None) => {
                // A jewel or an item below the inventory: its card opens above the rows.
                doll = doll.child(div().absolute().left(px(WIDTH * cell / 2. - CARD_W / 2.)).bottom(px(0.)).child(
                    deferred(anchored().snap_to_window_with_margin(card_margins()).child(card)).with_priority(1),
                ));
            }
            _ => {}
        }
        div()
            .flex_none()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(10.))
            .child(doll)
            .children(jewel_row)
            .children(other_row)
    }
}
