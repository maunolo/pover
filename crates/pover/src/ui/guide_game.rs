//! The build guide over the game: the step's card (its hotkey, Alt+B), the notice when a new step starts, and the
//! Settings group that sets them up (with the notice as it looks).

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, ClickEvent, Context, Div, Entity, FontWeight, InteractiveElement, IntoElement, ObjectFit,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, StyledImage, Subscription, Window, div,
    img, px, rgb, rgba,
};
use pover_core::build_guide::{self as bg, Guide, Rarity, Step, StepItem};
use pover_core::config::NoticeAt;
use pover_core::{inventory, tr};

use crate::build_guide::GuideTree;
use crate::guide_game::NoticeKind;
use crate::images::Picture;
use crate::overlay::{self, Slot};
use crate::state::Pover;
use crate::theme;
use crate::ui::build::small;
use crate::ui::build_tree::planned;
use crate::ui::guide::{class_badge, count, level_range, new_tag, step_name, you_badge};
use crate::ui::guide_step::{
    ASCENDANCY, Pics, StepPassives, gem_icon, gem_pictures, note_line, points_text, step_note, worn,
};
use crate::ui::inventory::art;
use crate::ui::main_window::{MainWindow, flip};
use crate::ui::widgets::{OnClick, button, choice, icon_button, section_title, segmented, toggle, toggle_idle};

const CARD_W: f32 = 440.;
/// The compact card's width: narrower, its skills a line each.
const CARD_W_COMPACT: f32 = 400.;
const NOTICE_W: f32 = 470.;
/// The most lines of the author's note on the card.
const CARD_NOTE_LINES: usize = 6;

/// A key as the card writes it ("Q", "Alt+B").
fn key_cap(text: impl Into<SharedString>) -> Div {
    div()
        .flex_none()
        .h(px(17.))
        .px(px(5.))
        .flex()
        .items_center()
        .rounded(px(3.))
        .border_1()
        .border_color(rgb(theme::border_hi()))
        .bg(rgb(theme::panel_hi()))
        .font_family(theme::FONT_MONO)
        .text_size(px(10.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(theme::text()))
        .child(text.into())
}

/// The card's step arrow: a key-like button, big enough to hit over the game.
fn step_arrow(glyph: &'static str) -> Div {
    div()
        .flex_none()
        .h(px(24.))
        .w(px(28.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(4.))
        .border_1()
        .border_color(rgb(theme::border_hi()))
        .bg(rgb(theme::panel_hi()))
        .text_size(px(14.))
        .font_weight(FontWeight::BOLD)
        .text_color(rgb(theme::text()))
        .cursor_pointer()
        .hover(|d| d.border_color(rgb(theme::accent())))
        .child(glyph)
}

/// The new gems a line per skill, its new supports after it ("Lightning Spear + Chain I"), so each support is seen
/// with the skill it goes in; a skill that isn't new is named in words after them ("Chain I → on Lightning Spear").
fn new_gem_lines(step: &Step, gems: &[String], pics: &Pics) -> Div {
    let is_new = |n: &str| gems.iter().any(|g| g == n);
    let mut out = div().flex().flex_col().gap(px(4.));
    let mut placed: Vec<&str> = Vec::new();
    for group in step.skills.iter().filter(|g| g.enabled) {
        let all: Vec<_> = group.gems.iter().filter(|x| x.enabled).collect();
        let fresh: Vec<_> = all.iter().filter(|x| is_new(&x.name) && !placed.contains(&x.name.as_str())).collect();
        if fresh.is_empty() {
            continue;
        }
        let mut line = chips().items_center();
        let skill = all.iter().find(|x| !x.support);
        // Only what's new as a chip: a skill already used is named after its new supports, in words ("Chain I → on
        // Lightning Spear"); a dimmed chip of it in the NEW row read as a new gem, disabled.
        let new_skill = skill.filter(|x| is_new(&x.name));
        if let Some(skill) = new_skill {
            line = line.child(gem_chip(&skill.name, false, false, pics));
        }
        for x in fresh.iter().filter(|x| x.support) {
            line = line.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .when(new_skill.is_some(), |d| d.child(small("+", theme::faint())))
                    .child(gem_chip(&x.name, false, false, pics)),
            );
        }
        if let Some(skill) = skill.filter(|_| new_skill.is_none()) {
            line = line.child(small(tr!("→ on {}", skill.name), theme::muted()));
        }
        placed.extend(fresh.iter().map(|x| x.name.as_str()));
        out = out.child(line);
    }
    let rest: Vec<&String> = gems.iter().filter(|n| !placed.contains(&n.as_str())).collect();
    if !rest.is_empty() {
        let mut row = chips();
        for n in rest {
            row = row.child(gem_chip(n, false, false, pics));
        }
        out = out.child(row);
    }
    out
}

/// What a rare or magic piece is worth looking for, from its mods in a few words ("% physical, added lightning,
/// attack speed"): a rare's name is a random roll that can't be found in game or on trade.
fn key_stats(mods: &[String]) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    for m in mods {
        let l = m.to_lowercase();
        let element = |e: &str| l.contains(e);
        let tag: Option<&'static str> = if l.starts_with("adds ") && l.contains("damage") {
            Some(if element("physical") {
                tr!("added physical")
            } else if element("fire") {
                tr!("added fire")
            } else if element("cold") {
                tr!("added cold")
            } else if element("lightning") {
                tr!("added lightning")
            } else if element("chaos") {
                tr!("added chaos")
            } else {
                tr!("added damage")
            })
        } else if l.contains("increased physical damage") {
            Some(tr!("increased physical damage"))
        } else if l.contains("level of all") {
            Some(tr!("skill levels"))
        } else if l.contains("attack speed") {
            Some(tr!("attack speed"))
        } else if l.contains("cast speed") {
            Some(tr!("cast speed"))
        } else if l.contains("critical") {
            Some(tr!("critical"))
        } else if l.contains("movement speed") {
            Some(tr!("movement speed"))
        } else if l.contains("all elemental resistances") || l.contains("resistance") {
            Some(tr!("resistances"))
        } else if l.contains("maximum life") {
            Some(tr!("life"))
        } else if l.contains("energy shield") {
            Some(tr!("energy shield"))
        } else if l.contains("evasion") {
            Some(tr!("evasion"))
        } else if l.contains("armour") {
            Some(tr!("armour"))
        } else if l.contains("spirit") {
            Some(tr!("spirit"))
        } else if l.contains("maximum mana") {
            Some(tr!("mana"))
        } else if l.contains("to strength")
            || l.contains("to dexterity")
            || l.contains("to intelligence")
            || l.contains("all attributes")
        {
            Some(tr!("attributes"))
        } else if l.contains("rarity of items") {
            Some(tr!("rarity"))
        } else if l.contains("accuracy") {
            Some(tr!("accuracy"))
        } else {
            None
        };
        if let Some(t) = tag
            && !out.contains(&t)
        {
            out.push(t);
        }
        if out.len() == 3 {
            break;
        }
    }
    out
}

/// A gem with its picture: new ones marked, the ones leaving struck through.
fn gem_chip(name: &str, fresh: bool, gone: bool, pics: &Pics) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(5.))
        .pl(px(3.))
        .pr(px(7.))
        .py(px(2.))
        .rounded(px(5.))
        .border_1()
        .border_color(rgba(if fresh {
            theme::with_alpha(theme::good(), 0.5)
        } else {
            theme::with_alpha(theme::border_hi(), 1.)
        }))
        .when(gone, |d| d.border_dashed())
        .bg(rgba(if fresh {
            theme::with_alpha(theme::good(), 0.06)
        } else if gone {
            theme::with_alpha(theme::panel(), 1.)
        } else {
            theme::with_alpha(theme::panel_hi(), 1.)
        }))
        // A gem leaving: a neutral dashed outline and a "−" before its name, in full contrast (it's what the player
        // acts on); red stays for what can't be undone.
        .when(gone, |d| d.child(div().text_size(px(12.)).text_color(rgb(theme::muted())).child("−")))
        .child(gem_icon(name, 16., pics).when(gone, |d| d.opacity(0.75)))
        .child(div().text_size(px(12.)).text_color(rgb(theme::text())).child(name.to_string()))
        .when(fresh, |d| d.child(new_tag()))
}

/// An item of the step with its picture: a unique by its name, else its slot.
/// A slot in the game's words: Path of Building's "Ring 1" is the left ring, "Weapon 1" the main hand.
fn slot_name(slot: &str) -> String {
    match slot {
        "Ring 1" => tr!("Left ring").to_string(),
        "Ring 2" => tr!("Right ring").to_string(),
        "Ring 3" => tr!("Third ring").to_string(),
        s => pover_core::pob::nice_slot_label(s),
    }
}

/// A slot in a word, before an item's name on a chip ("Body: Dread Shroud").
fn slot_word(slot: &str) -> String {
    match slot {
        "Weapon 1" | "Weapon 1 Swap" | "Weapon 1 Set 3" => tr!("Weapon").to_string(),
        "Weapon 2" | "Weapon 2 Swap" | "Weapon 2 Set 3" => tr!("Off hand").to_string(),
        "Body Armour" => tr!("Body").to_string(),
        s if s.starts_with("Flask") => tr!("Flask").to_string(),
        s if s.starts_with("Charm") => tr!("Charm").to_string(),
        s => slot_name(s),
    }
}

fn item_chip(item: &StepItem, pics: &Pics) -> Div {
    let w = worn(item);
    let file = art(&w).and_then(|a| pics.get(&Picture::Art(a.to_string()))).cloned();
    // A unique by its name (in its colour); anything else by its base and what to look for on it, a rare's name being
    // a random roll no one can search for.
    // A rare the source gives no base for keeps its name: better than nothing.
    let unique = !item.name.is_empty()
        && (item.rarity == Rarity::Unique || (item.rarity == Rarity::Rare && item.base.is_empty()));
    let named = unique || !item.base.is_empty();
    let stats = if item.rarity == Rarity::Unique { Vec::new() } else { key_stats(&item.mods) };
    div()
        .flex()
        .items_center()
        .gap(px(5.))
        .pl(px(3.))
        .pr(px(8.))
        .py(px(2.))
        .rounded(px(5.))
        .border_1()
        .border_color(rgb(theme::border_hi()))
        .bg(rgb(theme::panel_hi()))
        .child(
            div().size(px(18.)).flex_none().children(file.map(|f| img(f).size_full().object_fit(ObjectFit::Contain))),
        )
        // Its slot first, muted, so a rare's name says where it goes.
        .when(named, |d| d.child(small(format!("{}:", slot_word(&item.slot)), theme::muted())))
        .child(
            div()
                .text_size(px(12.))
                .text_color(rgb(if unique { crate::ui::inventory::rarity(&w) } else { theme::text() }))
                // Else its base ("Iron Ring"), and the slot only when the source doesn't name one.
                .child(if unique {
                    item.name.clone()
                } else if !item.base.is_empty() {
                    crate::ui::craft::game_name(&item.base)
                } else {
                    // The guide names no item for the slot: any will do.
                    tr!("{}: any item", slot_name(&item.slot))
                }),
        )
        .when(named && !stats.is_empty(), |d| d.child(small(format!("· {}", stats.join(", ")), theme::muted())))
}

/// A row of the card or the notice: its label on the left.
fn labeled(label: &str, body: impl IntoElement) -> Div {
    div()
        .flex()
        .items_start()
        .gap(px(10.))
        .child(div().w(px(label_w())).flex_none().pt(px(4.)).child(section_title(label.to_string())))
        .child(div().flex_1().min_w(px(0.)).child(body))
}

/// The labels' column, wide enough for the longest label in the language shown (a section title runs about 8 px a
/// letter), so a long one doesn't break in two.
fn label_w() -> f32 {
    [tr!("Also"), tr!("Note"), tr!("Passives"), tr!("Gear"), tr!("Next"), tr!("NEW"), tr!("Stop using")]
        .iter()
        .map(|t| t.chars().count() as f32 * 8.)
        .fold(64., f32::max)
}

fn chips() -> Div {
    div().flex().flex_wrap().gap(px(5.))
}

/// The step's main skill: its first skill gem.
fn main_skill(step: &Step) -> Option<&str> {
    step.skills.iter().filter(|g| g.enabled).flat_map(|g| g.skills()).find(|x| x.enabled).map(|x| x.name.as_str())
}

/// The passives a step takes: the points and notables (from Path of Building's drawing, when it's there), else how
/// many passives it adds.
fn passives_line(g: &Guide, i: usize, p: Option<&StepPassives>) -> Option<Div> {
    let step = &g.steps[i];
    step.tree.as_ref()?;
    // Spaced apart, no dots between the passives: a wrapped line never ends or starts with one.
    let line = div().flex().flex_wrap().items_center().gap_x(px(10.)).gap_y(px(2.)).text_size(px(12.));
    match p {
        Some(p) if p.points == 0 && p.ascendancy == 0 => None,
        Some(p) => {
            let mut d =
                line.child(div().font_weight(FontWeight::BOLD).text_color(rgb(theme::gold())).child(points_text(p)));
            for (_, name, asc) in &p.picks {
                d = d.child(
                    div()
                        .whitespace_nowrap()
                        .text_color(rgb(if *asc { ASCENDANCY } else { planned() }))
                        .child(name.clone()),
                );
            }
            Some(d)
        }
        None => {
            let n = bg::changes(i.checked_sub(1).map(|p| &g.steps[p]), step).new_nodes.len();
            (n > 0).then(|| {
                line.child(div().font_weight(FontWeight::BOLD).text_color(rgb(theme::gold())).child(count(
                    n,
                    tr!("+1 passive"),
                    tr!("+{} passives", n),
                )))
            })
        }
    }
}

/// The pictures a step's card or notice shows: its gems (and the steps around it), its items.
fn wanted(g: &Guide, i: usize) -> Vec<Picture> {
    let mut out = gem_pictures(&g.steps, i);
    out.extend(g.steps[i].items.iter().filter_map(|it| art(&worn(it))).map(|a| Picture::Art(a.to_string())));
    out
}

/// The step's passives in the same words everywhere: "+6 points · +2 ascendancy" once Path of Building has drawn the
/// tree, else "+8 passives"; `None` when it takes none.
pub(crate) fn passive_text(s: &Pover, g: &Guide, i: usize) -> Option<String> {
    match passives(s, g, i) {
        Some(p) if p.points + p.ascendancy == 0 => None,
        Some(p) => Some(points_text(&p)),
        None => {
            let n = bg::changes(i.checked_sub(1).map(|p| &g.steps[p]), &g.steps[i]).new_nodes.len();
            (n > 0).then(|| count(n, tr!("+1 passive"), tr!("+{} passives", n)))
        }
    }
}

/// The step's passives, when Path of Building has drawn its tree.
pub(crate) fn passives(s: &Pover, g: &Guide, i: usize) -> Option<StepPassives> {
    let version = &g.steps.get(i)?.tree.as_ref()?.version;
    match s.guides.trees.get(version) {
        Some(GuideTree::Ready(drawing)) => crate::ui::guide_step::step_passives(drawing, g, i).map(|(_, p)| p),
        _ => None,
    }
}

/// A step's title, the same on the card and the notice: "Step 3 · Act 3 · level 33–35" (the guide's own level band,
/// never read as the game's act).
fn step_title(g: &Guide, i: usize) -> String {
    match g.steps[i].start() {
        Some(_) => format!("{} · {}", step_name(g, i), tr!("level {}", level_range(&g.steps, i))),
        None => step_name(g, i),
    }
}

/// The line under it: "Lightning Spear Amazon · 6 steps".
fn step_sub(g: &Guide, _i: usize) -> Div {
    small(
        format!("{} · {}", g.name, count(g.steps.len(), tr!("1 step"), tr!("{} steps", g.steps.len()))),
        theme::faint(),
    )
}

/// The items a step changes (all of them for the first step).
fn new_items(g: &Guide, i: usize) -> Vec<&StepItem> {
    let step = &g.steps[i];
    match i.checked_sub(1) {
        Some(p) => {
            let slots = bg::changes(Some(&g.steps[p]), step).items;
            step.items.iter().filter(|it| slots.contains(&it.slot)).collect()
        }
        None => step.items.iter().collect(),
    }
}

/// The step's card: its skills (the new gems marked, the ones to take out), the author's note, the passives and
/// gear it adds, and the next step; `compact` leaves out the supports, the note and the next step's details.
#[allow(clippy::too_many_arguments)]
fn step_card(
    g: &Guide,
    i: usize,
    level: Option<u32>,
    compact: bool,
    pics: &Pics,
    p: Option<&StepPassives>,
    next_passives: Option<String>,
    state: &Entity<Pover>,
) -> Div {
    let steps = &g.steps;
    let step = &steps[i];
    let before = i.checked_sub(1).map(|p| &steps[p]);
    let ch = bg::changes(before, step);
    let new: Vec<&str> = if before.is_some() { ch.new_gems.iter().map(String::as_str).collect() } else { Vec::new() };
    let is_new = |n: &str| new.contains(&n);
    let start = step.start();
    let end = bg::step_end(steps, i);
    let inside = matches!((level, start), (Some(l), Some(s)) if l >= s && end.is_none_or(|e| l <= e));
    let fill = match (level, start) {
        (Some(l), Some(s)) if l >= s => {
            let e = end.unwrap_or(s).max(s);
            ((l - s + 1) as f32 / (e - s + 1) as f32).clamp(0., 1.)
        }
        _ => 0.,
    };
    let close = state.clone();
    let header = div()
        .flex()
        .items_center()
        .gap(px(10.))
        .px(px(14.))
        .pt(px(if compact { 8. } else { 11. }))
        .pb(px(if compact { 6. } else { 10. }))
        .child(class_badge(g, if compact { 24. } else { 30. }))
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(div().text_size(px(15.)).font_weight(FontWeight::BOLD).truncate().child(step_title(g, i)))
                .when(!compact, |d| d.child(step_sub(g, i).truncate())),
        )
        .child(icon_button("card-close", "✕", move |_, _, cx| {
            close.update(cx, |s, cx| {
                s.guide_card_close();
                cx.notify();
            })
        }));
    // The character within the step's levels (said once in the title): the bar, and YOU at its end (or the level,
    // outside them).
    let bar = div()
        .flex()
        .items_center()
        .gap(px(8.))
        .px(px(14.))
        .pb(px(6.))
        .child(
            div()
                .flex_1()
                .h(px(3.))
                .rounded(px(2.))
                .bg(rgb(theme::raised()))
                .child(div().h_full().rounded(px(2.)).w(gpui::relative(fill)).bg(rgb(theme::accent()))),
        )
        .children(level.map(|l| {
            if inside { you_badge(l) } else { small(tr!("you: {}", l), theme::muted()).font_family(theme::FONT_MONO) }
        }));

    // The skills: each a line, its supports under it. Compact: a line each, its new supports on it (what the card
    // is glanced at for), the others left out.
    let mut skills = div().flex().flex_col().gap(px(if compact { 4. } else { 8. }));
    for group in step.skills.iter().filter(|g| g.enabled) {
        let gems: Vec<_> = group.gems.iter().filter(|x| x.enabled).collect();
        if gems.is_empty() {
            continue;
        }
        let supports: Vec<_> = gems.iter().filter(|x| x.support).collect();
        let only_supports = supports.len() == gems.len();
        let all = supports.len();
        let supports: Vec<_> =
            if compact { supports.into_iter().filter(|x| is_new(&x.name)).collect() } else { supports };
        // Compact: the supports left out are counted, so the line doesn't read as the skill dropping them.
        let hidden = all - supports.len();
        // Said one way on every row, as supports: "+1 support" after the new ones named, "2 supports" alone.
        let left_out = (compact && hidden > 0).then(|| {
            if !supports.is_empty() {
                if hidden == 1 { tr!("+1 support").to_string() } else { tr!("+{} supports", hidden).to_string() }
            } else if hidden == 1 {
                tr!("1 support").to_string()
            } else {
                tr!("{} supports", hidden).to_string()
            }
        });
        let mut block = div().flex().flex_col().gap(px(5.));
        for (k, gem) in gems.iter().filter(|x| !x.support).enumerate() {
            let size = if compact { 18. } else { 22. };
            let inline = compact && k == 0;
            block = block.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(gem_icon(&gem.name, size, pics))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                // The skill's name stays whole on the compact line; its supports give way instead.
                                div()
                                    .when(inline, |d| d.flex_none())
                                    .when(!inline, |d| d.flex_shrink().min_w(px(40.)).truncate())
                                    .text_size(px(if compact { 12.5 } else { 13. }))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(gem.name.clone()),
                            )
                            .when(is_new(&gem.name), |d| d.child(new_tag()))
                            // Compact: the new supports on the skill's line, "+ Chain I", each with the same NEW tag
                            // as a new skill: one marker for a new gem.
                            .when(inline, |d| {
                                d.children(supports.iter().map(|x| {
                                    div()
                                        .flex_shrink()
                                        .min_w(px(0.))
                                        .flex()
                                        .items_center()
                                        .gap(px(4.))
                                        .text_size(px(11.5))
                                        .text_color(rgb(theme::muted()))
                                        .child(div().min_w(px(0.)).truncate().child(format!("+ {}", x.name)))
                                        .child(div().flex_none().child(new_tag()))
                                }))
                                .children(left_out.clone().map(|t| {
                                    div().flex_none().text_size(px(11.)).text_color(rgb(theme::faint())).child(t)
                                }))
                            }),
                    )
                    .when(gem.level > 0, |d| {
                        d.child(small(tr!("lv {}", gem.level), theme::faint()).font_family(theme::FONT_MONO))
                    }),
            );
        }
        if !supports.is_empty() && (!compact || only_supports) {
            let mut row = chips().pl(px(if only_supports { 0. } else { 30. }));
            for gem in supports {
                row = row.child(gem_chip(&gem.name, is_new(&gem.name), false, pics));
            }
            block = block.child(row);
        }
        if compact && only_supports && !gems.iter().any(|x| is_new(&x.name)) {
            continue;
        }
        skills = skills.child(block);
    }
    let section =
        || div().px(px(14.)).py(px(if compact { 6. } else { 9. })).border_t_1().border_color(rgb(theme::border()));
    let mut card = div()
        .group("guide-card")
        .w(px(if compact { CARD_W_COMPACT } else { CARD_W }))
        .rounded(px(8.))
        .border_1()
        .border_color(rgb(theme::border_hi()))
        .bg(rgba(theme::with_alpha(theme::bg(), 0.97)))
        .font_family(theme::FONT_UI)
        .text_color(rgb(theme::text()))
        .overflow_hidden()
        .flex()
        .flex_col()
        .child(header)
        .child(bar);
    if step.skills.iter().any(|g| g.enabled && g.gems.iter().any(|x| x.enabled)) {
        // Named as on the Guide page; "lv 11" beside a gem reads as its level, as in Path of Building.
        let title = div().flex().items_center().gap(px(8.)).child(section_title(tr!("Skill gems")));
        card =
            card.child(section().flex().flex_col().gap(px(if compact { 5. } else { 7. })).child(title).child(skills));
    }
    if before.is_some() && !ch.gone_gems.is_empty() {
        let mut row = chips();
        for n in &ch.gone_gems {
            row = row.child(gem_chip(n, false, true, pics));
        }
        card = card.child(section().child(labeled(tr!("Stop using"), row)));
    }
    let note = step_note(g, i);
    if !compact && !note.is_empty() {
        let mut lines = div().flex().flex_col();
        let gems = crate::ui::guide_step::gem_names(g);
        for (k, line) in note.iter().take(CARD_NOTE_LINES).enumerate() {
            lines = lines.child(note_line(("card-note", k), line, &gems));
        }
        if note.len() > CARD_NOTE_LINES {
            lines = lines.child(small(tr!("More on Pover's Guide page."), theme::faint()));
        }
        card = card.child(
            section().child(
                div()
                    .px(px(10.))
                    .py(px(7.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(rgba(theme::with_alpha(ASCENDANCY, 0.35)))
                    .bg(rgba(theme::with_alpha(ASCENDANCY, 0.06)))
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .child(section_title(tr!("Author's note")).text_color(rgb(ASCENDANCY)))
                    .child(lines),
            ),
        );
    }
    if let Some(line) = passives_line(g, i, p) {
        card = card.child(section().child(labeled(tr!("Passives"), line)));
    }
    // The pieces the guide names: a slot it leaves to any item has nothing to look for.
    let items: Vec<_> = new_items(g, i).into_iter().filter(|it| !it.name.is_empty() || !it.base.is_empty()).collect();
    if !items.is_empty() {
        let mut row = chips();
        for it in items {
            row = row.child(item_chip(it, pics));
        }
        card = card.child(section().child(labeled(tr!("Gear"), row)));
    } else if !compact {
        // Said too when there is none: the card covers gems, passives and gear, as the Guide page does.
        card = card.child(section().child(labeled(
            tr!("Gear"),
            div().pt(px(3.)).child(small(tr!("No new gear at this step"), theme::faint())),
        )));
    }
    // The next step: what comes and when, its gems; compact leaves out the counts.
    if let Some(next) = steps.get(i + 1) {
        let nch = bg::changes(Some(step), next);
        let to_go = match (level, next.start()) {
            (Some(l), Some(s)) if s > l => {
                Some(count((s - l) as usize, tr!("1 level away"), tr!("{} levels away", s - l)))
            }
            _ => None,
        };
        // Spaced apart, no dots: a wrapped line never ends with one.
        let mut what = div().flex().flex_wrap().items_center().gap_x(px(10.)).gap_y(px(3.)).text_size(px(12.));
        // A single gem past the third is named, not "+1 more": it fits where the count would be.
        let shown = if nch.new_gems.len() == 4 { 4 } else { 3 };
        for name in nch.new_gems.iter().take(shown) {
            what = what.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .whitespace_nowrap()
                    .child(gem_icon(name, 16., pics))
                    .child(name.clone()),
            );
        }
        if nch.new_gems.len() > shown {
            what = what.child(small(tr!("+{} more", nch.new_gems.len() - shown), theme::faint()));
        }
        // The counts on a line of their own, under the gems (never one alone on a wrapped line).
        let mut counts = Vec::new();
        if let Some(text) = next_passives {
            counts.push(text);
        }
        if !nch.items.is_empty() {
            let n = nch.items.len();
            counts.push(count(n, tr!("1 new item"), tr!("{} new items", n)));
        }
        let counts = (!counts.is_empty()).then(|| small(counts.join(" · "), theme::muted()));
        let title = match next.start() {
            Some(l) => tr!("{} at level {}", step_name(g, i + 1), l),
            None => step_name(g, i + 1),
        };
        card = card.child(
            section()
                .flex()
                .flex_col()
                .gap(px(5.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(section_title(tr!("Next")))
                        .child(div().flex_1().text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).child(title))
                        .children(to_go.map(|t| small(t, theme::faint()))),
                )
                // Compact keeps the gems it brings (what to get ready), without the counts.
                .when(!nch.new_gems.is_empty(), |d| d.child(what))
                .children(counts.filter(|_| !compact || nch.new_gems.is_empty())),
        );
    }
    let (prev, next) = (state.clone(), state.clone());
    // The step arrows to click; Q and E only while the pointer is on the card (the game's keys otherwise), so their
    // hint shows only then.
    let footer = div()
        .flex()
        .items_center()
        .gap(px(6.))
        .px(px(14.))
        .py(px(if compact { 5. } else { 8. }))
        .border_t_1()
        .border_color(rgb(theme::border()))
        .bg(rgb(theme::panel()))
        .child(
            step_arrow("‹")
                .id("card-prev")
                .tooltip(crate::ui::widgets::tip(vec![tr!("Previous step").into()]))
                .on_click(move |_, _, cx| prev.update(cx, |s, cx| s.guide_card_move(-1, cx))),
        )
        .child(
            step_arrow("›")
                .id("card-next")
                .tooltip(crate::ui::widgets::tip(vec![tr!("Next step").into()]))
                .on_click(move |_, _, cx| next.update(cx, |s, cx| s.guide_card_move(1, cx))),
        )
        .child(small(tr!("step"), theme::muted()))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .opacity(0.)
                .group_hover("guide-card", |s| s.opacity(1.))
                .child(small(tr!("or"), theme::faint()))
                .child(key_cap("Q"))
                .child(small("/", theme::faint()))
                .child(key_cap("E")),
        )
        .child(div().flex_1())
        .child(key_cap("Esc"))
        .child(small(tr!("closes"), theme::muted()));
    card.child(footer)
}

/// The card's hotkey with no guide imported yet.
fn empty_card(state: &Entity<Pover>) -> Div {
    let close = state.clone();
    div()
        .w(px(320.))
        .rounded(px(8.))
        .border_1()
        .border_color(rgb(theme::border_hi()))
        .bg(rgba(theme::with_alpha(theme::bg(), 0.97)))
        .font_family(theme::FONT_UI)
        .text_color(rgb(theme::text()))
        .p(px(14.))
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(
            div()
                .flex()
                .items_center()
                .child(div().flex_1().text_size(px(14.)).font_weight(FontWeight::BOLD).child(tr!("Build guide")))
                .child(icon_button("card-close", "✕", move |_, _, cx| {
                    close.update(cx, |s, cx| {
                        s.guide_card_close();
                        cx.notify();
                    })
                })),
        )
        .child(small(tr!("Import a build guide on Pover's Guide page: the step you're on shows here."), theme::muted()))
}

/// The notice of a new step: what it adds (new gems, the ones to drop, passives, gear, the note's first line), or
/// for an area of the next step's level, what that step brings. `left` is the share of its time left.
#[allow(clippy::too_many_arguments)]
pub(crate) fn notice_view(
    g: &Guide,
    i: usize,
    kind: NoticeKind,
    level: Option<u32>,
    pics: &Pics,
    p: Option<&StepPassives>,
    key: &str,
    left: Option<f32>,
) -> Div {
    let steps = &g.steps;
    let step = &steps[i];
    let before = i.checked_sub(1).map(|p| &steps[p]);
    let ch = bg::changes(before, step);
    let start = step.start();
    let color = match kind {
        NoticeKind::Level => theme::accent(),
        NoticeKind::Area { .. } => theme::gold(),
    };
    let icon = ch.new_gems.first().map(String::as_str).or_else(|| main_skill(step));
    // The card's title and the line under it ("Act 4 · level 36–47", "Step 4 of 6 · the build"); the area notice
    // says why it shows on that line.
    let title = step_title(g, i);
    let (kicker, sub) = match kind {
        NoticeKind::Level => (
            match start {
                Some(l) => tr!("New build step · level {}", l),
                None => tr!("New build step").to_string(),
            },
            step_sub(g, i),
        ),
        NoticeKind::Area { area_level } => (
            // Short, read mid-fight: the area's level, then the step ahead.
            tr!("Area level {} · next build step ahead", area_level),
            match (start, level) {
                (Some(s), Some(l)) => {
                    small(format!("{} · {}", g.name, tr!("step starts at {}, you're {}", s, l)), theme::faint())
                }
                _ => step_sub(g, i),
            },
        ),
    };
    let header = div()
        .flex()
        .items_center()
        .gap(px(10.))
        .child(match icon {
            Some(name) => gem_icon(name, 36., pics),
            None => class_badge(g, 36.),
        })
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .flex()
                .flex_col()
                .gap(px(1.))
                .child(
                    div()
                        .font_family(theme::FONT_MONO)
                        .text_size(px(10.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(color))
                        .child(SharedString::from(kicker.to_uppercase())),
                )
                .child(div().text_size(px(15.)).font_weight(FontWeight::BOLD).truncate().child(title))
                .child(sub.truncate()),
        );
    let mut rows = div().flex().flex_col().gap(px(6.));
    let gems: Vec<String> = if before.is_some() {
        ch.new_gems.clone()
    } else {
        let mut seen = std::collections::HashSet::new();
        step.gem_names().into_iter().filter(|n| seen.insert(*n)).map(String::from).collect()
    };
    match kind {
        NoticeKind::Level => {
            if !gems.is_empty() {
                rows = rows.child(labeled(tr!("NEW"), new_gem_lines(step, &gems, pics)));
            }
            if before.is_some() && !ch.gone_gems.is_empty() {
                let mut row = chips();
                for n in &ch.gone_gems {
                    row = row.child(gem_chip(n, false, true, pics));
                }
                rows = rows.child(labeled(tr!("Stop using"), row));
            }
        }
        NoticeKind::Area { .. } => {
            if !gems.is_empty() {
                let row = new_gem_lines(step, &gems, pics);
                let label = start.map(|s| tr!("New at {}", s)).unwrap_or_else(|| tr!("NEW").to_string());
                rows = rows.child(labeled(&label, row));
            }
            // The whole change, as the level notice has it: the gems that go too.
            if before.is_some() && !ch.gone_gems.is_empty() {
                let mut row = chips();
                for n in &ch.gone_gems {
                    row = row.child(gem_chip(n, false, true, pics));
                }
                rows = rows.child(labeled(tr!("Stop using"), row));
            }
        }
    }
    // The gems are what to act on now; the rest of the step in one line, whole on the card (the key below).
    let mut also = Vec::new();
    match p {
        Some(p) if p.points + p.ascendancy > 0 => also.push(points_text(p)),
        Some(_) => {}
        None => {
            let n = ch.new_nodes.len();
            if n > 0 {
                also.push(count(n, tr!("+1 passive"), tr!("+{} passives", n)));
            }
        }
    }
    if kind == NoticeKind::Level {
        let n = new_items(g, i).len();
        if n > 0 {
            // Worded as the Guide page and the step card count it.
            also.push(count(n, tr!("1 new item"), tr!("{} new items", n)));
        }
    }
    if !also.is_empty() {
        rows = rows.child(labeled(
            tr!("Also"),
            div().pt(px(3.)).text_size(px(12.)).text_color(rgb(theme::muted())).child(also.join(" · ")),
        ));
    }
    // The author's note's first line itself (a heading skipped), ending in "…" when there's more: "the author's
    // note" only said there was one, a key press away.
    if kind == NoticeKind::Level {
        let lines = step_note(g, i);
        let mut said = lines.iter().filter(|l| !l.is_blank() && !l.heading);
        if let Some(first) = said.next() {
            let more = said.next().is_some();
            let text = first.text().trim().trim_start_matches(['-', '•', '*']).trim().to_string();
            rows = rows.child(labeled(
                tr!("Note"),
                div()
                    .pt(px(3.))
                    .min_w(px(0.))
                    .line_clamp(2)
                    .text_size(px(12.))
                    .text_color(rgb(theme::text()))
                    .child(if more { format!("{text} …") } else { text }),
            ));
        }
    }
    let key = (!key.is_empty()).then(|| key.to_string());
    let footer = div()
        .flex()
        .items_center()
        .gap(px(6.))
        .px(px(12.))
        .py(px(6.))
        .border_t_1()
        .border_color(rgb(theme::border()))
        .text_size(px(11.))
        // The same footer on both: the card's key on the left, Esc on the right.
        .when_some(key.clone(), |d, k| d.child(key_cap(k)).child(small(tr!("shows the whole step"), theme::muted())))
        .child(div().flex_1())
        .when(matches!(kind, NoticeKind::Area { .. }), |d| {
            d.child(small(tr!("Shown once per step"), theme::faint())).child(small("·", theme::faint()))
        })
        .child(key_cap("Esc"))
        .child(small(tr!("closes"), theme::muted()));
    div()
        .w(px(NOTICE_W))
        .rounded(px(8.))
        .border_1()
        .border_color(rgba(theme::with_alpha(color, 0.7)))
        .bg(rgba(theme::with_alpha(theme::bg(), 0.97)))
        .font_family(theme::FONT_UI)
        .text_color(rgb(theme::text()))
        .overflow_hidden()
        .flex()
        .flex_col()
        .child(div().px(px(12.)).pt(px(11.)).pb(px(9.)).child(header))
        .child(div().px(px(12.)).pb(px(10.)).child(rows))
        .child(footer)
        // The time left before it closes on its own: thin and dim, so it never reads as a level bar.
        .child(div().h(px(2.)).children(
            left.map(|f| div().h_full().w(gpui::relative(f.clamp(0., 1.))).bg(rgba(theme::with_alpha(color, 0.45)))),
        ))
}

/// The step's card over the game.
pub struct GuideCard {
    slot: Slot,
    state: Entity<Pover>,
    _observe: Subscription,
}

impl GuideCard {
    pub fn new(slot: Slot, state: Entity<Pover>, cx: &mut Context<Self>) -> Self {
        let observe = cx.observe(&state, |_, _, cx| cx.notify());
        Self { slot, state, _observe: observe }
    }
}

impl Render for GuideCard {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = self.state.read(cx);
        let Some(card) = s.guides.card.clone() else {
            return overlay::fit(&self.slot, div().size(px(1.)));
        };
        let Some(g) = s.guides.list.iter().find(|g| g.id == card.guide && !g.steps.is_empty()).cloned() else {
            return overlay::fit(&self.slot, empty_card(&self.state));
        };
        let i = card.step.min(g.steps.len() - 1);
        let pics = self.state.update(cx, |s, cx| s.small_pictures(&wanted(&g, i), cx));
        let s = self.state.read(cx);
        let p = passives(s, &g, i);
        let next_passives = if i + 1 < g.steps.len() { passive_text(s, &g, i + 1) } else { None };
        let content = step_card(
            &g,
            i,
            s.game.char_level,
            s.config.build_guide.compact,
            &pics,
            p.as_ref(),
            next_passives,
            &self.state,
        );
        overlay::fit(&self.slot, content)
    }
}

/// The notice of a new step over the game.
pub struct GuideNotice {
    slot: Slot,
    state: Entity<Pover>,
    _observe: Subscription,
}

impl GuideNotice {
    pub fn new(slot: Slot, state: Entity<Pover>, cx: &mut Context<Self>) -> Self {
        let observe = cx.observe(&state, |_, _, cx| cx.notify());
        Self { slot, state, _observe: observe }
    }
}

impl Render for GuideNotice {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = self.state.read(cx);
        let Some(n) = s.guides.notice.clone() else {
            return overlay::fit(&self.slot, div().size(px(1.)));
        };
        let Some(g) = s.guides.list.iter().find(|g| g.id == n.guide && n.step < g.steps.len()).cloned() else {
            return overlay::fit(&self.slot, div().size(px(1.)));
        };
        let pics = self.state.update(cx, |s, cx| s.small_pictures(&wanted(&g, n.step), cx));
        let s = self.state.read(cx);
        let p = passives(s, &g, n.step);
        let secs = s.config.build_guide.notice_secs;
        // Its time running out, along its bottom edge.
        let left = (secs > 0).then(|| 1. - n.shown.elapsed().as_secs_f32() / secs as f32);
        if left.is_some() {
            window.request_animation_frame();
        }
        let view =
            notice_view(&g, n.step, n.kind, s.game.char_level, &pics, p.as_ref(), &s.config.hotkeys.build_step, left);
        let state = self.state.clone();
        let content = div().id("notice").child(view).on_click(move |_, _, cx| {
            state.update(cx, |s, cx| {
                s.guide_notice_close();
                cx.notify();
            })
        });
        overlay::fit(&self.slot, content)
    }
}

/// The line of the build's step on the Campaign HUD: its main skill, the step, where the next one starts. A click
/// opens the step's card.
pub(crate) fn hud_line(s: &Pover, pics: &Pics, k: f32, state: &Entity<Pover>) -> Option<AnyElement> {
    if !s.config.build_guide.hud_line {
        return None;
    }
    let g = s.guide_followed()?;
    let i = s.guide_step_now()?;
    let step = g.steps.get(i)?;
    // What comes next and when ("next step at level 33 (2 levels) · 4 new gems"); the step's own name only at the
    // last. A count, never names: the names cut off mid-word on the narrow HUD, and the card (a click) lists them.
    let next = bg::next_step(&g.steps, i).map(|n| {
        let gems = bg::changes(Some(step), &g.steps[n]).new_gems.len();
        let what = match gems {
            0 => String::new(),
            n => count(n, tr!("1 new gem"), tr!("{} new gems", n)),
        };
        (g.steps[n].start(), what)
    });
    let sz = |v: f32| px(v * k);
    let state = state.clone();
    // When, in the step's level and in levels from the character's ("next step at level 33 (2 levels)").
    let lead = match &next {
        Some((Some(l), _)) => match s.game.char_level.filter(|c| c < l) {
            Some(c) => {
                tr!("next step at level {} ({})", l, count((l - c) as usize, tr!("1 level"), tr!("{} levels", l - c)))
            }
            None => tr!("next step at level {}", l),
        },
        Some((None, _)) => tr!("next: {}", bg::short_title(&g.steps[bg::next_step(&g.steps, i)?].title)),
        None => bg::short_title(&step.title),
    };
    let what = next.map(|(_, w)| w).filter(|w| !w.is_empty());
    Some(
        div()
            .id("hud-build")
            .mt(sz(2.))
            .pt(sz(5.))
            .border_t_1()
            .border_color(rgb(theme::border()))
            .flex()
            .items_center()
            .gap(sz(6.))
            .text_size(sz(12.))
            .cursor_pointer()
            .children(main_skill(step).map(|n| gem_icon(n, 16. * k, pics)))
            .child(div().flex_none().text_color(rgb(theme::muted())).child(tr!("Build:")))
            .child(div().flex_none().font_weight(FontWeight::SEMIBOLD).text_color(rgb(theme::accent())).child(lead))
            .children(what.map(|w| {
                crate::ui::widgets::one_line(div().flex_1().min_w(px(0.)))
                    .text_color(rgb(theme::muted()))
                    .child(format!("· {w}"))
            }))
            .hover(|d| d.bg(rgb(theme::panel_hi())))
            .on_click(move |_, _, cx| state.update(cx, |s, cx| s.guide_card_toggle(cx)))
            .into_any_element(),
    )
}

/// The pictures [`hud_line`] wants.
pub(crate) fn hud_pictures(s: &Pover) -> Vec<Picture> {
    let skill = s.guide_followed().zip(s.guide_step_now()).and_then(|(g, i)| main_skill(g.steps.get(i)?));
    skill.and_then(inventory::gem_art).map(|a| vec![Picture::Art(a.to_string())]).unwrap_or_default()
}

/// A setting's line in the group: its label (and a word under it), its control.
fn setting(label: &str, sub: Option<&str>, control: impl IntoElement) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(10.))
        .py(px(3.))
        .child(
            div()
                .w(px(190.))
                .flex_none()
                .flex()
                .flex_col()
                .child(div().text_size(px(13.)).child(label.to_string()))
                .children(sub.map(|t| small(t.to_string(), theme::faint()))),
        )
        .child(div().flex_1().min_w(px(0.)).flex().items_center().child(control))
}

fn set_secs(state: &Entity<Pover>, secs: u32) -> OnClick {
    let state = state.clone();
    Box::new(move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
        state.update(cx, |s, cx| {
            s.config.build_guide.notice_secs = secs;
            s.config_changed(cx);
        })
    })
}

fn set_bool(state: &Entity<Pover>, field: fn(&mut pover_core::config::Config) -> &mut bool, on: bool) -> OnClick {
    let state = state.clone();
    Box::new(move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
        state.update(cx, |s, cx| {
            *field(&mut s.config) = on;
            s.config_changed(cx);
        })
    })
}

impl MainWindow {
    /// Settings: the build guide in game. Which build, when its notice comes, how long it stays and where, the card's
    /// key and look, the HUD's line, and a notice to try; the notice as it looks beside them.
    pub(crate) fn settings_build_guide(&mut self, cx: &mut Context<Self>) -> Div {
        let st = self.state.clone();
        let preview = {
            let s = self.state.read(cx);
            s.guide_followed().cloned().map(|g| {
                // The character's step, else one that adds something.
                let i = s.guide_step_now().filter(|&i| i > 0).unwrap_or(1.min(g.steps.len().saturating_sub(1)));
                (g, i)
            })
        };
        let preview = preview.map(|(g, i)| {
            let pics = self.state.update(cx, |s, cx| s.small_pictures(&wanted(&g, i), cx));
            let s = self.state.read(cx);
            let p = passives(s, &g, i);
            notice_view(
                &g,
                i,
                NoticeKind::Level,
                s.game.char_level,
                &pics,
                p.as_ref(),
                &s.config.hotkeys.build_step,
                Some(0.6),
            )
        });
        let s = self.state.read(cx);
        let c = s.config.build_guide.clone();
        // The HUD's line and "under the HUD" need the Campaign HUD: dimmed, with a way to turn it on, while it's off.
        let hud_on = s.config.hud.enabled;
        let key = s.config.hotkeys.build_step.trim().to_string();
        let followed = s.guide_followed().map(|g| g.id.clone()).unwrap_or_default();
        let mut builds = div().flex().flex_wrap().gap(px(4.));
        for (k, g) in s.guides.list.iter().enumerate() {
            let id = g.id.clone();
            let st = st.clone();
            builds = builds.child(choice(("bg-follow", k), g.name.clone(), g.id == followed, move |_, _, cx| {
                st.update(cx, |s, cx| s.guide_follow(&id, cx))
            }));
        }
        if s.guides.list.is_empty() {
            builds = builds.child(crate::ui::widgets::link(
                "bg-import",
                tr!("Import a build on the Guide page →"),
                cx.listener(|this, _, _, cx| {
                    this.tab = crate::ui::main_window::Tab::Guide;
                    cx.notify();
                }),
            ));
        }
        let try_it = st.clone();
        let left = div()
            .flex_1()
            .min_w(px(0.))
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(setting(tr!("Follow this build"), Some(tr!("its steps, notices and card")), builds))
            .child(setting(
                tr!("Notices"),
                None,
                toggle(
                    "bg-notices",
                    tr!("Show a notice when a new step starts"),
                    c.notices,
                    flip(&st, |c| &mut c.build_guide.notices),
                ),
            ))
            .child(setting(
                tr!("A step starts when"),
                None,
                div()
                    .flex()
                    .flex_wrap()
                    .gap_x(px(14.))
                    .child(toggle(
                        "bg-level",
                        tr!("my level reaches it"),
                        c.on_level,
                        flip(&st, |c| &mut c.build_guide.on_level),
                    ))
                    .child(toggle(
                        "bg-area",
                        tr!("I enter an area of its level"),
                        c.on_area,
                        flip(&st, |c| &mut c.build_guide.on_area),
                    )),
            ))
            .child(setting(
                tr!("The notice stays"),
                None,
                segmented(
                    "bg-secs",
                    [5, 8, 12, 0]
                        .into_iter()
                        .map(|n| {
                            let label: SharedString =
                                if n == 0 { tr!("Until Esc").into() } else { format!("{n} s").into() };
                            (label, c.notice_secs == n, set_secs(&st, n))
                        })
                        .collect(),
                ),
            ))
            .child(setting(
                tr!("Where"),
                None,
                segmented(
                    "bg-where",
                    vec![
                        (tr!("Top centre").into(), c.notice_at == NoticeAt::TopCentre, {
                            let st = st.clone();
                            Box::new(move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                                st.update(cx, |s, cx| {
                                    s.config.build_guide.notice_at = NoticeAt::TopCentre;
                                    s.config_changed(cx);
                                })
                            }) as OnClick
                        }),
                        (tr!("Under the Campaign HUD").into(), c.notice_at == NoticeAt::UnderHud, {
                            let st = st.clone();
                            Box::new(move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                                st.update(cx, |s, cx| {
                                    s.config.build_guide.notice_at = NoticeAt::UnderHud;
                                    s.config_changed(cx);
                                })
                            }) as OnClick
                        }),
                    ],
                ),
            ))
            .child(setting(
                tr!("Show the current step"),
                Some(tr!("its key is set in Hotkeys")),
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(if key.is_empty() { small(tr!("Not set"), theme::faint()) } else { key_cap(key.clone()) })
                    .child(small(tr!("Q and E change the step while the pointer is on it"), theme::faint())),
            ))
            .child(setting(
                tr!("The step card shows"),
                Some(tr!("Compact shows only the new supports, without the note")),
                segmented(
                    "bg-card",
                    vec![
                        (tr!("Expanded").into(), !c.compact, set_bool(&st, |c| &mut c.build_guide.compact, false)),
                        (tr!("Compact").into(), c.compact, set_bool(&st, |c| &mut c.build_guide.compact, true)),
                    ],
                ),
            ))
            .child(setting(
                tr!("Campaign HUD"),
                None,
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(10.))
                    .child(toggle_idle(
                        "bg-hud",
                        tr!("Show the build's step on the HUD"),
                        c.hud_line,
                        !hud_on,
                        flip(&st, |c| &mut c.build_guide.hud_line),
                    ))
                    .when(!hud_on, |d| {
                        let on = st.clone();
                        // The switch keeps its setting while the HUD is off: said in words, so "on" can't read as
                        // "showing now".
                        let why = if c.hud_line {
                            tr!("Kept on: it shows once the Campaign HUD is on")
                        } else {
                            tr!("The Campaign HUD is off")
                        };
                        d.child(small(why, theme::warn())).child(crate::ui::widgets::link(
                            "bg-hud-on",
                            tr!("Turn it on"),
                            move |_, _, cx| {
                                on.update(cx, |s, cx| {
                                    s.config.hud.enabled = true;
                                    s.config_changed(cx);
                                })
                            },
                        ))
                    }),
            ))
            .child(setting(
                tr!("Try it"),
                None,
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(button("bg-try", tr!("Show the notice in 5 s"), move |_, _, cx| {
                        try_it.update(cx, |s, _| s.guide_notice_try())
                    }))
                    .child(small(tr!("switch to the game to see it"), theme::faint())),
            ));
        crate::ui::widgets::panel().child(section_title(tr!("Build guide"))).child(
            div()
                .flex()
                .items_start()
                .gap(px(14.))
                .child(left)
                .children(preview.map(|p| div().flex_none().pt(px(4.)).child(p))),
        )
    }
}
