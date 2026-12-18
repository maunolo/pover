//! The Build page's hand editor: an item the build wears changed as on the Crafting page (its modifiers with their
//! tiers and values, fractured or desecrated, its rarity, quality, sockets and runes). Each change is an item change
//! the build is calculated with: the stats show what it does, the changes bar undoes it, Save in build keeps it.
//! A unique keeps its modifiers: only its quality, sockets and runes change.

use std::collections::BTreeSet;

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, Context, Div, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, px, rgb, rgba,
};
use pover_core::build_item::{self, BuildItem};
use pover_core::craft::{self, CraftItem, PREFIX, Rng, SUFFIX};
use pover_core::i18n;
use pover_core::item_lang::PtDicts;
use pover_core::pob::{ItemEdit, Summary, WornItem};
use pover_core::tr;

use crate::pob::items::Edit;
use crate::theme;
use crate::ui::build::{BuildView, small, text};
use crate::ui::craft::{self as craft_ui, HandState, Host};
use crate::ui::inventory::line_color;
use crate::ui::item::rarity_color;
use crate::ui::main_window::MainWindow;
use crate::ui::widgets::{chip, panel, section_title, tip};

/// The pool's filter field.
const MOD_KEY: &str = "pob-mods";

/// The item changes an item read follows: how many there are, and the last.
type Follows = (usize, Option<Edit>);

/// The item open in the hand editor.
pub(crate) struct BuildHand {
    /// Its slot (PoB's name).
    pub slot: Option<String>,
    /// The item as read from the build, or as changed here since, with the item changes it follows; `None` when
    /// Pover can't read it. Read again when the item changes are others (one undone, the changes reset, another
    /// build).
    item: Option<(Follows, Option<BuildItem>)>,
    /// A number every change to the item changes: an editor open on another version is closed.
    version: u64,
    pub hand: HandState,
    rng: Rng,
    /// Debug demo ("build-hand-edit"): once the item is read, a modifier is taken off and another's editor opens.
    #[cfg(debug_assertions)]
    pub demo_edit: bool,
}

impl Default for BuildHand {
    fn default() -> Self {
        Self {
            slot: None,
            item: None,
            version: 0,
            hand: HandState::default(),
            rng: Rng::from_time(),
            #[cfg(debug_assertions)]
            demo_edit: false,
        }
    }
}

impl BuildHand {
    /// The item changed by hand, and its version.
    pub(crate) fn current(&self) -> Option<(&CraftItem, u64)> {
        match &self.item {
            Some((_, Some(b))) => Some((&b.craft, self.version)),
            _ => None,
        }
    }

    fn build_item(&self) -> Option<&BuildItem> {
        self.item.as_ref().and_then(|(_, b)| b.as_ref())
    }
}

/// Whether the hand editor can open on an item: Pover knows its base's modifiers.
pub(crate) fn can_change(item: &WornItem) -> bool {
    BuildItem::can_read(item)
}

impl MainWindow {
    /// Opens the hand editor on the item in `slot`.
    pub(crate) fn pob_hand_open(&mut self, slot: String, cx: &mut Context<Self>) {
        self.pages.pob_item = None;
        self.pages.pob_view = BuildView::Hand;
        self.pages.pob_preview = None;
        let h = &mut self.pages.pob_hand;
        if h.slot.as_deref() != Some(slot.as_str()) {
            h.slot = Some(slot);
            h.item = None;
            h.hand = HandState::default();
        }
        h.version += 1;
        cx.notify();
    }

    /// The item changes now.
    fn pob_follows(&self, cx: &Context<Self>) -> Follows {
        let edits = &self.state.read(cx).pob.items.edits;
        (edits.len(), edits.last().cloned())
    }

    /// Reads the item open from the build when the item changes aren't the ones it follows, once Path of Building
    /// has calculated them.
    fn pob_hand_refresh(&mut self, cx: &mut Context<Self>) {
        let follows = self.pob_follows(cx);
        let h = &self.pages.pob_hand;
        if h.item.as_ref().is_some_and(|(f, _)| *f == follows) {
            return;
        }
        let s = self.state.read(cx);
        if s.pob.busy {
            return;
        }
        let Some(slot) = h.slot.as_deref() else { return };
        let worn = s.pob.summary.as_ref().and_then(|sum| sum.worn.iter().find(|w| w.slot == slot));
        let item = worn.and_then(BuildItem::read);
        let h = &mut self.pages.pob_hand;
        h.item = Some((follows, item));
        h.version += 1;
    }

    /// A change by hand to the item open: the build is calculated with it. Refused while Path of Building
    /// calculates the change before.
    pub(crate) fn pob_hand_edit(
        &mut self,
        change: impl FnOnce(&CraftItem, &mut Rng) -> Result<CraftItem, &'static str>,
        cx: &mut Context<Self>,
    ) -> Result<(), &'static str> {
        if self.state.read(cx).pob.busy {
            return Err(tr!("Path of Building is calculating…"));
        }
        let h = &mut self.pages.pob_hand;
        let Some(item) = h.build_item().cloned() else { return Err(tr!("Pover can't change this item by hand.")) };
        let new = change(&item.craft, &mut h.rng)?;
        let edit = item.edit(&new);
        if edit == (ItemEdit { slot: item.slot.clone(), ..Default::default() }) {
            return Ok(());
        }
        let pt = if craft_ui::pt_game() { self.state.read(cx).market.pt.clone() } else { None };
        let lines = |l: &[String]| craft_ui::game_lines(l, pt.as_deref());
        let game = build_item::GameWords { lines: &lines, name: &craft_ui::game_name };
        let label = tr!("{}: {}", craft_ui::game_name(&item.name), build_item::change_label(&item.craft, &new, &game));
        let mut next = item;
        next.craft = new;
        self.pob_hand_send(Edit { edit, label }, next, cx)
    }

    /// Takes off a line of the item open that Pover's modifier list doesn't have.
    fn pob_hand_remove_other(&mut self, at: usize, cx: &mut Context<Self>) {
        if self.state.read(cx).pob.busy {
            self.toast(tr!("Path of Building is calculating…"), theme::warn(), cx);
            return;
        }
        let Some(item) = self.pages.pob_hand.build_item().cloned() else { return };
        let Some(line) = item.others.get(at) else { return };
        let pt = if craft_ui::pt_game() { self.state.read(cx).market.pt.clone() } else { None };
        let text = craft_ui::game_lines(std::slice::from_ref(&line.text), pt.as_deref()).join(" / ");
        let label = tr!("{}: {}", craft_ui::game_name(&item.name), tr!("{} removed", text));
        let edit = item.without_other(at);
        let mut next = item;
        next.others.remove(at);
        if let Err(why) = self.pob_hand_send(Edit { edit, label }, next, cx) {
            self.toast(why, theme::warn(), cx);
        }
        self.pages.pob_hand.hand.editing = None;
        cx.notify();
    }

    /// Sends an item change; the editor shows the item as changed while Path of Building calculates it.
    fn pob_hand_send(&mut self, edit: Edit, next: BuildItem, cx: &mut Context<Self>) -> Result<(), &'static str> {
        let before = self.pob_follows(cx);
        self.state.update(cx, |s, cx| s.pob_item_edit(edit, cx));
        let follows = self.pob_follows(cx);
        if follows == before {
            return Err(tr!("Path of Building is calculating…"));
        }
        let h = &mut self.pages.pob_hand;
        h.item = Some((follows, Some(next)));
        h.version += 1;
        Ok(())
    }

    /// The hand editor: the header's controls, and the item with its pool beside it (below it when narrow).
    pub(crate) fn pob_hand_view(
        &mut self,
        summary: &Summary,
        width: f32,
        cx: &mut Context<Self>,
    ) -> (Vec<AnyElement>, Div) {
        self.pob_hand_refresh(cx);
        #[cfg(debug_assertions)]
        if self.pages.pob_hand.demo_edit && self.pages.pob_hand.build_item().is_some() && !self.state.read(cx).pob.busy
        {
            self.pages.pob_hand.demo_edit = false;
            self.hand_remove(Host::Build, 2, cx);
            self.hand_toggle_editor(Host::Build, 0, cx);
        }
        let busy = self.state.read(cx).pob.busy;
        let mut controls: Vec<AnyElement> = Vec::new();
        let slot = self.pages.pob_hand.slot.clone().unwrap_or_default();
        let worn = summary.worn.iter().find(|w| w.slot == slot).cloned();
        let name = self.pages.pob_hand.build_item().map(|b| b.name.clone()).or_else(|| worn.as_ref()?.name.clone());
        controls.push(crate::ui::build_work::crumb("pob-crumb-hand", name.unwrap_or(slot.clone())).into_any_element());
        controls.push(div().flex_1().into_any_element());
        if busy {
            controls.push(chip(tr!("Calculating…"), theme::warn()).into_any_element());
        }
        let body = div().flex().flex_col().gap(px(10.));
        let Some(worn) = worn else {
            return (controls, body.child(text(tr!("Nothing is in this slot now."), theme::muted())));
        };
        let Some(item) = self.pages.pob_hand.build_item().cloned() else {
            let note = if self.pages.pob_hand.item.is_none() {
                tr!("Calculating…")
            } else {
                tr!("Pover can't change this item by hand.")
            };
            return (controls, body.child(text(note, theme::muted())));
        };
        let pt = if crate::ui::craft::pt_game() { self.state.read(cx).market.pt.clone() } else { None };
        let pt = pt.as_deref();
        let card = self.pob_hand_card(&item, &worn, pt, cx);
        let wide = width >= 780.;
        if item.unique {
            return (controls, body.child(div().max_w(px(460.)).child(card)));
        }
        let pool = self.pob_hand_pool(&item.craft, pt, cx);
        let layout = if wide {
            div()
                .flex()
                .items_start()
                .gap(px(10.))
                .child(div().w(px(400.)).flex_none().child(card))
                .child(div().flex_1().min_w(px(0.)).child(pool))
        } else {
            div().flex().flex_col().gap(px(10.)).child(card).child(pool)
        };
        (controls, body.child(layout))
    }

    /// The item: its name, rarity, quality and sockets, what its base, runes and enchantments give, its modifiers
    /// (a click opens one's editor, ✕ takes it off) and the lines Pover's modifier list doesn't have.
    fn pob_hand_card(
        &mut self,
        item: &BuildItem,
        worn: &WornItem,
        pt: Option<&PtDicts>,
        cx: &mut Context<Self>,
    ) -> Div {
        let it = &item.craft;
        let color = if item.unique { rarity_color("Unique") } else { rarity_color(it.rarity.name()) };
        let editing = self.hand_editing(Host::Build);
        let mut card = panel()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(px(15.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(color))
                                    .child(item.name.clone()),
                            )
                            .when(item.name != it.base, |d| d.child(small(craft_ui::game_name(&it.base), color))),
                    )
                    .when(it.corrupted, |d| d.child(chip(i18n::game_word("corrupted"), craft_ui::CORRUPTED))),
            )
            .when(!item.unique, |d| {
                d.child(small(
                    // Worded as the item card beside the Build page's other items ("Item level 82").
                    tr!(
                        "Item level {} · Prefixes {}/{} · Suffixes {}/{}",
                        it.ilvl,
                        it.count(PREFIX),
                        it.max(PREFIX),
                        it.count(SUFFIX),
                        it.max(SUFFIX)
                    ),
                    theme::faint(),
                ))
            });
        // How to edit, at the top: under a long item, a hint at its foot ended up cut by the window's edge.
        let hint = if item.unique {
            tr!(
                "A unique keeps its modifiers: change its quality, sockets and runes. Each change is calculated in the build; the changes bar undoes it."
            )
        } else {
            tr!(
                "Click a modifier to change it, ✕ removes it. Each change is calculated in the build; the changes bar undoes it."
            )
        };
        card = card.child(small(hint, theme::faint()));
        card = card.child(self.hand_props(Host::Build, it, !item.unique, pt, cx));
        if let Some(d) = craft_ui::craft_defences(it) {
            card = card.child(d);
        }
        // What the base, the enchantments and the runes give, as Path of Building has them.
        for (kinds, label) in [
            (&["implicit"][..], tr!("Implicit").to_string()),
            (&["enchant"][..], tr!("Enchant").to_string()),
            (&["rune"][..], i18n::game_word_plural("rune")),
        ] {
            let lines: Vec<&str> = worn
                .lines
                .iter()
                .filter(|l| !l.explicit && kinds.contains(&l.kind.as_str()))
                .map(|l| l.text.as_str())
                .collect();
            if lines.is_empty() {
                continue;
            }
            card = card.child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(6.))
                    .child(small(label, theme::faint()).w(px(48.)).flex_none())
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(12.))
                            .text_color(rgb(line_color(kinds[0])))
                            .children(lines.into_iter().map(str::to_string)),
                    ),
            );
        }
        if it.mods.is_empty() && item.others.is_empty() {
            card = card.child(small(tr!("No modifiers yet: add one with + in the pool."), theme::muted()).py(px(4.)));
        }
        let order: Vec<usize> = (0..it.mods.len())
            .filter(|&i| it.mods[i].affix == PREFIX)
            .chain((0..it.mods.len()).filter(|&i| it.mods[i].affix == SUFFIX))
            .collect();
        let none = BTreeSet::new();
        for i in order {
            card = card.child(self.hand_mod_row(Host::Build, it, i, &none, pt, cx));
            if editing == Some(i) {
                card = card.children(self.hand_mod_editor(Host::Build, it, i, pt, cx));
            }
        }
        // The lines no modifier of the list reads: a unique's own, or others Pover doesn't know.
        for (i, l) in item.others.iter().enumerate() {
            let kind = if l.fractured {
                "fractured"
            } else if l.desecrated {
                "desecrated"
            } else if l.crafted {
                "crafted"
            } else {
                "explicit"
            };
            let row = div()
                .flex()
                .items_start()
                .gap(px(6.))
                .px(px(2.))
                .child(div().w(px(16.)).flex_none())
                .child(div().w(px(26.)).flex_none().child(chip("·", theme::faint())))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .flex()
                        .flex_col()
                        .child(div().text_size(px(12.)).text_color(rgb(line_color(kind))).child(l.text.clone()))
                        .when(!item.unique, |d| d.child(small(tr!("Not in the modifier list"), theme::faint()))),
                );
            card = card.child(if item.unique {
                row
            } else {
                row.child(
                    craft_ui::step_button(
                        ElementId::Name(format!("pob-hand-other:{i}").into()),
                        "✕",
                        true,
                        Box::new(cx.listener(move |this, _, _, cx| this.pob_hand_remove_other(i, cx))),
                    )
                    .tooltip(tip(vec![tr!("Remove this modifier").into()])),
                )
            });
        }
        card
    }

    /// The modifiers the item can have, by group with their tiers: + on a tier puts it on the item.
    fn pob_hand_pool(&mut self, item: &CraftItem, pt: Option<&PtDicts>, cx: &mut Context<Self>) -> Div {
        let filter = self.search_input(MOD_KEY, tr!("Filter modifiers…"), cx);
        let query = self.query(MOD_KEY, cx).trim().to_lowercase();
        let open = self.pages.pob_hand.hand.open.clone();
        let kind = item.kind();
        let mods = &craft::data().mods;
        let fams: std::collections::HashSet<&str> =
            item.mods.iter().filter_map(|m| m.def()).flat_map(|d| d.fam.iter().map(String::as_str)).collect();
        let shown = |g: usize| {
            query.is_empty()
                || kind.groups[g].tiers.iter().any(|&(id, _)| {
                    craft_ui::game_ranged(&mods[id].text, pt).join(" ").to_lowercase().contains(&query)
                        || mods[id].name.to_lowercase().contains(&query)
                })
        };
        let of = |affix: u8, desecrated: bool, blood: bool| -> Vec<usize> {
            (0..kind.groups.len())
                .filter(|&g| {
                    let group = &kind.groups[g];
                    group.affix == affix && group.desecrated == desecrated && group.blood == blood && shown(g)
                })
                .collect()
        };
        let mut sections: Vec<(String, Vec<usize>, Option<u32>)> = vec![
            (tr!("Prefixes").into(), of(PREFIX, false, false), None),
            (tr!("Suffixes").into(), of(SUFFIX, false, false), None),
        ];
        if kind.bone().is_some() {
            let lords = [of(PREFIX, true, false), of(SUFFIX, true, false)].concat();
            sections.push((tr!("Desecrated modifiers").into(), lords, Some(craft_ui::DESECRATED)));
        }
        if !kind.bloodmarks.is_empty() {
            let blood = [of(PREFIX, false, true), of(SUFFIX, false, true)].concat();
            sections.push((tr!("{} modifiers", i18n::game_word_plural("bloodforged")), blood, Some(craft_ui::MARK)));
        }
        let mut list = div().flex().flex_col().gap(px(1.));
        for (title, groups, special) in sections {
            if groups.is_empty() {
                continue;
            }
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .pt(px(6.))
                    .child(section_title(title))
                    .child(small(groups.len().to_string(), theme::faint())),
            );
            for g in groups {
                let group = &kind.groups[g];
                let rollable: Vec<usize> =
                    group.tiers.iter().map(|&(id, _)| id).filter(|&id| mods[id].lvl <= item.ilvl).collect();
                let best = rollable.first().copied().unwrap_or(group.tiers[group.tiers.len() - 1].0);
                let on_item = mods[best].fam.iter().any(|f| fams.contains(f.as_str()));
                let is_open = open.contains(&g);
                let text = split_lines(craft_ui::game_ranged(&mods[best].text, pt));
                let span = match kind.tier(best) {
                    Some((t, of)) if t == of => format!("T{t}"),
                    Some((t, of)) => format!("T{t}–T{of}"),
                    None => String::new(),
                };
                list = list.child(
                    div()
                        .id(ElementId::Name(format!("pob-hand-g:{g}").into()))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .min_h(px(22.))
                        .px(px(4.))
                        .rounded(px(3.))
                        .cursor_pointer()
                        .hover(|d| d.bg(rgba(theme::with_alpha(theme::panel_hi(), 0.8))))
                        .child(small(if is_open { "▾" } else { "▸" }, theme::faint()).w(px(10.)).flex_none())
                        .when(special.is_some(), |d| {
                            d.child(small(craft_ui::affix_tag(group.affix), theme::faint()).w(px(10.)).flex_none())
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .text_size(px(12.))
                                .text_color(rgb(if on_item {
                                    theme::faint()
                                } else {
                                    special.unwrap_or(theme::text())
                                }))
                                .flex()
                                .flex_wrap()
                                .gap_x(px(4.))
                                .children(text),
                        )
                        .when(on_item, |d| d.child(chip(tr!("on item"), theme::muted())))
                        .child(small(span, theme::faint()).flex_none())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let open = &mut this.pages.pob_hand.hand.open;
                            if !open.remove(&g) {
                                open.insert(g);
                            }
                            cx.notify();
                        })),
                );
                if is_open {
                    for (t, &(id, _)) in group.tiers.iter().enumerate() {
                        let d = &mods[id];
                        let can = d.lvl <= item.ilvl;
                        list = list.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .pl(px(16.))
                                .min_h(px(20.))
                                .text_size(px(11.))
                                .text_color(rgb(if can { theme::muted() } else { theme::faint() }))
                                .child(
                                    div()
                                        .w(px(24.))
                                        .flex_none()
                                        .text_color(rgb(craft_ui::tier_color(t as u8 + 1)))
                                        .child(format!("T{}", t + 1)),
                                )
                                .child(div().w(px(46.)).flex_none().child(tr!("lvl {}", d.lvl)))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.))
                                        .text_color(rgb(if can { theme::text() } else { theme::faint() }))
                                        .child(craft_ui::game_ranged(&d.text, pt).join(" / ")),
                                )
                                .child(craft_ui::add_button(Host::Build, id, cx)),
                        );
                    }
                }
            }
        }
        // The crafted modifiers essences, alloys and Liquid Emotions add.
        let crafted: Vec<(usize, Vec<&str>)> = item
            .crafted_pool()
            .into_iter()
            .filter(|(id, names)| {
                query.is_empty()
                    || craft_ui::game_ranged(&mods[*id].text, pt).join(" ").to_lowercase().contains(&query)
                    || names.iter().any(|n| craft_ui::game_name(n).to_lowercase().contains(&query))
            })
            .collect();
        if !crafted.is_empty() {
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .pt(px(6.))
                    .child(section_title(tr!("Crafted modifiers")))
                    .child(small(crafted.len().to_string(), theme::faint()))
                    .child(small(tr!("from essences, alloys and Liquid Emotions"), theme::faint())),
            );
            for (id, names) in crafted {
                let d = &mods[id];
                let on_item = d.fam.iter().any(|f| fams.contains(f.as_str()));
                let from = names.first().map(|n| craft_ui::game_name(n)).unwrap_or_default();
                list = list.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .min_h(px(22.))
                        .px(px(4.))
                        .child(small(craft_ui::affix_tag(d.affix), theme::faint()).w(px(10.)).flex_none())
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .text_size(px(12.))
                                .text_color(rgb(if on_item { theme::faint() } else { craft_ui::ESSENCE }))
                                .flex()
                                .flex_wrap()
                                .gap_x(px(4.))
                                .children(split_lines(craft_ui::game_ranged(&d.text, pt))),
                        )
                        .when(on_item, |r| r.child(chip(tr!("on item"), theme::muted())))
                        .child(small(from, theme::faint()).max_w(px(140.)).truncate().flex_none())
                        .child(craft_ui::add_button(Host::Build, id, cx)),
                );
            }
        }
        let add_row = self.hand_add_as_row(Host::Build, item, cx);
        panel()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(section_title(tr!("Modifier pool")))
                    .child(small(craft_ui::game_name(&item.base), theme::faint()))
                    .child(div().flex_1())
                    .child(div().w(px(200.)).child(filter)),
            )
            .child(small(tr!("Open a group for its tiers."), theme::faint()))
            .child(add_row)
            .child(list)
    }
}

/// A hybrid modifier's lines, " / " between them, as pieces a row wraps between: the line break falls at the "/",
/// never inside a stat ("+(33–39) to maximum" over "Mana").
fn split_lines(lines: Vec<String>) -> Vec<Div> {
    let n = lines.len();
    lines
        .into_iter()
        .enumerate()
        .map(|(i, l)| div().min_w(px(0.)).child(if i + 1 < n { format!("{l} /") } else { l }))
        .collect()
}
