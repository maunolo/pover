//! The Build page's inventory: the build's items where the game's inventory panel draws them, the jewels below.
//! Each item shows its base's picture (poe2db's art) or its class's icon, and its mods on hover. A click picks it:
//! its mods show beside the inventory, with the upgrade search when Pover can search one for it.

use std::collections::HashMap;
use std::path::PathBuf;

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, AppContext, Context, Div, FontWeight, InteractiveElement, IntoElement, ObjectFit, ParentElement,
    Render, Stateful, StatefulInteractiveElement, Styled, StyledImage, Window, div, img, px, rgb, rgba, svg,
};
use pover_core::inventory::{self, HEIGHT, Place, WIDTH};
use pover_core::pob::{Selection, Summary, WornItem};
use pover_core::tr;

use crate::images::Picture;
use crate::theme;
use crate::ui::icons;
use crate::ui::item::rarity_color;
use crate::ui::main_window::MainWindow;
use crate::ui::widgets::choice;

/// One cell of the game's inventory grid, in pixels.
const CELL: f32 = 40.;
/// Inside a slot.
const SLOT_BG: u32 = 0x0b0c0f;

type Pics = HashMap<Picture, PathBuf>;

/// The pictures of the items worn.
pub fn wanted(summary: &Summary) -> Vec<Picture> {
    summary.worn.iter().filter_map(art).map(|a| Picture::Art(a.to_string())).collect()
}

fn art(item: &WornItem) -> Option<&'static str> {
    let unique = matches!(item.rarity.as_deref(), Some("UNIQUE" | "RELIC"));
    unique
        .then(|| inventory::unique_art(item.name.as_deref()?))
        .flatten()
        .or_else(|| inventory::base_art(item.base.as_deref()?))
}

/// The colour of PoB's rarity, as the item popup draws it.
fn rarity(item: &WornItem) -> u32 {
    rarity_color(match item.rarity.as_deref() {
        Some("UNIQUE" | "RELIC") => "Unique",
        Some("RARE") => "Rare",
        Some("MAGIC") => "Magic",
        _ => "Normal",
    })
}

fn line_color(kind: &str) -> u32 {
    match kind {
        "enchant" | "rune" => 0x9fb8e8,
        "fractured" => 0xc9a66b,
        "desecrated" => 0xd88a6a,
        "crafted" => 0xb8c6ff,
        "unsupported" => theme::FAINT,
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

/// An item's name, base and mods, laid out as the game's tooltip.
pub fn item_card(item: &WornItem) -> Div {
    let color = rarity(item);
    let name = item.name.clone().unwrap_or_default();
    let base = item.base.clone().filter(|b| *b != name);
    let mut out = div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(color)).child(name))
        .children(base.map(|b| div().text_size(px(12.)).text_color(rgb(color)).child(b)));
    let mut last = None;
    for line in &item.lines {
        let b = block(&line.kind);
        if last != Some(b) {
            out = out.child(div().h(px(1.)).my(px(3.)).bg(rgb(theme::BORDER_HI)));
            last = Some(b);
        }
        out = out.child(div().text_size(px(12.)).text_color(rgb(line_color(&line.kind))).child(line.text.clone()));
    }
    if !item.active {
        out = out.child(div().pt(px(4.)).text_size(px(11.)).text_color(rgb(theme::FAINT)).child(tr!("Not in use")));
    }
    out
}

/// An item's tooltip.
struct ItemTip(WornItem);

impl Render for ItemTip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .max_w(px(380.))
            .px(px(10.))
            .py(px(7.))
            .rounded(px(4.))
            .border_1()
            .border_color(rgb(theme::BORDER_HI))
            .bg(rgb(theme::RAISED))
            .font_family(theme::FONT_UI)
            .child(item_card(&self.0))
    }
}

/// A slot of `w` × `h` pixels: its item's picture or its class's icon (faint when empty), lit when picked.
fn slot_box(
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
        (None, None, Some(p)) => {
            svg().path(p).size(px(side * 0.5)).text_color(rgb(theme::BORDER_HI)).into_any_element()
        }
        // An item with neither: the slot's name (PoB's "Arm 2"). An empty weapon slot shows nothing.
        (None, Some(_), None) => {
            div().text_size(px(10.)).text_color(rgb(theme::FAINT)).child(slot.to_string()).into_any_element()
        }
        (None, None, None) => div().into_any_element(),
    };
    let border = match item {
        _ if on => rgba(theme::with_alpha(theme::ACCENT, 1.0)),
        Some(i) => rgba(theme::with_alpha(rarity(i), 0.45)),
        None => rgba(theme::with_alpha(theme::BORDER_HI, 1.0)),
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
        .when(on, |d| d.border_2().bg(rgba(theme::with_alpha(theme::ACCENT, 0.12))))
        .when(!on, |d| d.bg(rgb(SLOT_BG)))
        .border_color(border)
        .when(item.is_some_and(|i| !i.active), |d| d.opacity(0.5))
        .when(item.is_some(), |d| d.cursor_pointer().hover(|d| d.border_color(rgb(theme::BORDER_HI))))
        .child(inner)
}

impl MainWindow {
    /// An item clicked in the inventory: its mods show, and the upgrade search is for its slot when Pover can
    /// search one. A weapon of the other set switches to that set: the build is calculated with it.
    fn pob_pick_item(&mut self, slot: String, upgradable: bool, other_set: Option<u8>, cx: &mut Context<Self>) {
        self.pages.pob_item = Some(slot.clone());
        if let Some(n) = other_set {
            self.state.update(cx, |s, cx| s.pob_select(Selection { weapon_set: Some(n), ..Default::default() }, cx));
        }
        if upgradable || other_set.is_some() {
            self.pages.pob_upgrade_open = None;
            self.state.update(cx, |s, cx| s.pob_upgrade_slot(slot, cx));
        }
        cx.notify();
    }

    /// The build's inventory as the game draws it, then its jewels and the items with no place in it.
    pub(crate) fn pob_inventory(&mut self, summary: &Summary, picked: Option<&str>, cx: &mut Context<Self>) -> Div {
        let wanted = wanted(summary);
        let pics = self.state.update(cx, |s, cx| s.pictures(&wanted, cx));
        // With the second weapon set in use, its weapons take the big slots.
        let second = summary.weapon_set.map_or_else(
            || summary.worn.iter().any(|w| w.active && w.slot.starts_with("Weapon") && w.slot.ends_with(" Swap")),
            |n| n == 2,
        );
        let worn: HashMap<&str, &WornItem> = summary.worn.iter().map(|w| (w.slot.as_str(), w)).collect();
        let mut boxes: Vec<(String, Place)> = inventory::always(second).map(|(s, p)| (s.to_string(), p)).collect();
        for w in &summary.worn {
            if let Some(p) = inventory::place(&w.slot, second)
                && !boxes.iter().any(|(s, _)| *s == w.slot)
            {
                boxes.push((w.slot.clone(), p));
            }
        }

        let item =
            |id: (&'static str, usize), slot: &str, w: f32, h: f32, this: &mut Context<Self>| {
                let found = worn.get(slot).copied();
                let b = slot_box(id, slot, w, h, found, &pics, picked == Some(slot));
                match found {
                    Some(i) => {
                        let tip = i.clone();
                        let slot = slot.to_string();
                        let upgradable = summary.gear.iter().any(|g| g.slot == slot);
                        let other_set = (!i.active && slot.starts_with("Weapon"))
                            .then_some(if slot.ends_with(" Swap") { 2 } else { 1 });
                        b.tooltip(move |_, cx| cx.new(|_| ItemTip(tip.clone())).into()).on_click(this.listener(
                            move |this, _, _, cx| this.pob_pick_item(slot.clone(), upgradable, other_set, cx),
                        ))
                    }
                    None => b,
                }
            };

        let mut doll = div().relative().flex_none().w(px(WIDTH * CELL)).h(px(HEIGHT * CELL));
        for (i, (slot, p)) in boxes.iter().enumerate() {
            let b = item(("pob-inv", i), slot, p.w * CELL, p.h * CELL, cx);
            doll = doll.child(b.absolute().left(px(p.x * CELL)).top(px(p.y * CELL)));
        }
        // The weapon sets, as the game's I and II above the weapons.
        if summary.weapon_sets {
            let mut tabs = div().absolute().left(px(CELL)).top(px(0.)).flex().gap(px(4.));
            for (n, label) in [(1u8, "I"), (2, "II")] {
                let st = self.state.clone();
                tabs = tabs.child(choice(("pob-inv-set", n as usize), label, (n == 2) == second, move |_, _, cx| {
                    st.update(cx, |s, cx| s.pob_select(Selection { weapon_set: Some(n), ..Default::default() }, cx))
                }));
            }
            doll = doll.child(tabs);
        }

        // Below: the jewels (in the tree, or in an item's other sockets), then what the game's panel has no place for.
        let unplaced = summary.worn.iter().filter(|w| inventory::place(&w.slot, second).is_none());
        let (jewels, other): (Vec<&WornItem>, Vec<&WornItem>) = unplaced.partition(|w| inventory::is_jewel(&w.slot));
        let row =
            |label: &str, id: &'static str, items: &[&WornItem], cx: &mut Context<Self>| {
                let mut r =
                    div().flex().flex_wrap().items_center().gap(px(4.)).child(
                        div().w(px(54.)).text_size(px(11.)).text_color(rgb(theme::FAINT)).child(label.to_string()),
                    );
                for (i, w) in items.iter().enumerate() {
                    r = r.child(item((id, i), &w.slot, CELL, CELL, cx));
                }
                r
            };
        let jewel_row = (!jewels.is_empty()).then(|| row(tr!("Jewels"), "pob-inv-jewel", &jewels, cx));
        let other_row = (!other.is_empty()).then(|| row(tr!("Also worn"), "pob-inv-other", &other, cx));
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(8.))
            .p(px(10.))
            .rounded(px(6.))
            .bg(rgb(theme::SIDE))
            .child(doll)
            .children(jewel_row)
            .children(other_row)
    }
}
