//! The Build page's workspace, beside the stats: the equipment; the upgrades found on trade for a slot, in the
//! inventory's place; or the item copied in game, in each slot it fits. A click on an upgrade or on a slot shows
//! what it changes in the stats.

use std::collections::HashMap;
use std::path::PathBuf;

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, Context, Div, FontWeight, InteractiveElement, IntoElement, ObjectFit, ParentElement, SharedString,
    Stateful, StatefulInteractiveElement, Styled, StyledImage, div, img, px, rgb, rgba, svg,
};
use pover_core::inventory;
use pover_core::item::ModKind;
use pover_core::pob::{self, SlotCompare, StatChange, Summary, UpgradeFocus};
use pover_core::tr;
use pover_core::trade::{self, ListedItem, SellerStatus};

use crate::images::Picture;
use crate::pob::upgrades::{Upgrade, UpgradePhase, Upgrades};
use crate::theme;
use crate::ui::build::{BuildView, delta, focus_label, num, pob_rarity, small, text};
use crate::ui::icons;
use crate::ui::inventory::{art, item_lines, rarity};
use crate::ui::item::rarity_color;
use crate::ui::main_window::MainWindow;
use crate::ui::widgets::{button, chip, choice, link, primary_button, segmented, tip};
use crate::win32::window::open_external;

type Pics = HashMap<Picture, PathBuf>;

/// An upgrade's overall score, in percent, as its badge shows it ("+1.2%").
fn overall(score: f64) -> String {
    format!("{:+.1}%", score)
}

/// How the upgrades are ranked for each aim, in words: the same weighing as `SlotCompare::score_for`.
fn focus_rule(focus: UpgradeFocus) -> &'static str {
    match focus {
        UpgradeFocus::Balanced => tr!("boss DPS + half the map DPS + a quarter of effective HP"),
        UpgradeFocus::Damage => tr!("boss DPS + half the map DPS"),
        UpgradeFocus::Speed => tr!("the skill's speed"),
        UpgradeFocus::Crit => tr!("crit chance + crit damage bonus"),
        UpgradeFocus::Defence => tr!("effective HP"),
    }
}

/// A tab of the workspace's header.
fn tab(id: &'static str, label: &str, on: bool) -> Stateful<Div> {
    div()
        .id(id)
        .h(px(26.))
        .px(px(10.))
        .flex()
        .items_center()
        .rounded(px(4.))
        .text_size(px(12.))
        .cursor_pointer()
        .when(on, |d| d.bg(rgb(theme::raised())).text_color(rgb(theme::text())).font_weight(FontWeight::SEMIBOLD))
        .when(!on, |d| d.text_color(rgb(theme::muted())).hover(|d| d.text_color(rgb(theme::text()))))
        .child(label.to_string())
}

/// Where the workspace is, beside its tab: "Upgrades for your Gloves ✕".
pub(crate) fn crumb(id: &'static str, label: String) -> Stateful<Div> {
    div()
        .id(id)
        .h(px(26.))
        .px(px(10.))
        .flex()
        .items_center()
        .gap(px(8.))
        .rounded(px(4.))
        .bg(rgba(theme::with_alpha(theme::accent(), 0.12)))
        .text_size(px(12.))
        .text_color(rgb(theme::accent_hi()))
        .cursor_pointer()
        .child(label)
        .child(
            div()
                .text_size(px(11.))
                .text_color(rgb(theme::muted()))
                .hover(|d| d.text_color(rgb(theme::text())))
                .child("✕"),
        )
}

/// An item's picture, or its class's icon, in a `side`-pixel square.
fn picture(file: Option<PathBuf>, icon: Option<&'static str>, color: u32, side: f32) -> AnyElement {
    match (file, icon) {
        (Some(f), _) => img(f).size(px(side)).flex_none().object_fit(ObjectFit::Contain).into_any_element(),
        (None, Some(p)) => svg().path(p).size(px(side * 0.7)).flex_none().text_color(rgb(color)).into_any_element(),
        (None, None) => div().size(px(side)).flex_none().into_any_element(),
    }
}

/// The picture of an item listed: a unique's own, else its base's.
fn listed_art(item: &ListedItem) -> Option<&'static str> {
    (item.rarity == "Unique")
        .then(|| inventory::unique_art(&item.name))
        .flatten()
        .or_else(|| inventory::base_art(&item.base))
}

/// A listed item's line, as the kind of line Path of Building's items have ("fractured", "rune"...).
fn listed_kind(kind: ModKind, origin: Option<&str>) -> &'static str {
    match (kind, origin) {
        (_, Some("fractured")) => "fractured",
        (_, Some("desecrated")) | (ModKind::Desecrated, _) => "desecrated",
        (_, Some("crafted")) => "crafted",
        (ModKind::Rune, _) => "rune",
        (ModKind::Enchant, _) => "enchant",
        (ModKind::Implicit, _) => "implicit",
        _ => "explicit",
    }
}

/// A gain of an upgrade: its change in color, what it is under it.
fn gain(label: &str, change: Option<(String, u32)>) -> Div {
    let (value, color) = change.unwrap_or_else(|| ("0%".into(), theme::faint()));
    div()
        .flex_1()
        .min_w(px(0.))
        .px(px(6.))
        .flex()
        .flex_col()
        .items_center()
        .child(
            div()
                .font_family(theme::FONT_MONO)
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(color))
                .child(value),
        )
        .child(div().text_size(px(10.)).text_color(rgb(theme::faint())).text_center().child(label.to_string()))
}

/// The three gains a card shows: the change looked for first, then the boss DPS and the effective HP (or the map
/// hit).
fn gains(slot: &SlotCompare, focus: UpgradeFocus) -> Div {
    let boss = |k: &str| delta(slot.boss.before.get(k), slot.boss.after.get(k));
    // The boss figure's label is the longest ("Boss damage per use"): its column is wider, so it stays on one
    // line beside "Map DPS" and "Effective HP".
    let mut dps = gain(crate::ui::build::boss_dps_label(), delta(slot.boss.before.dps(), slot.boss.after.dps()));
    dps.style().flex_grow = Some(1.7);
    let ehp = gain(tr!("Effective HP"), boss("TotalEHP"));
    let row = div().flex().py(px(6.)).border_t_1().border_b_1().border_color(rgb(theme::border()));
    match focus {
        UpgradeFocus::Speed => row.child(gain(tr!("Speed"), boss("Speed"))).child(dps).child(ehp),
        UpgradeFocus::Crit => row
            .child(gain(tr!("Crit chance"), boss("CritChance")))
            .child(gain(tr!("Crit damage bonus"), boss("CritMultiplier")))
            .child(dps),
        _ => row.child(dps).child(gain(tr!("Map DPS"), delta(slot.map.before.dps(), slot.map.after.dps()))).child(ehp),
    }
}

/// The resistances an item would take under their cap, each with its new value, cap and change ("Lightning",
/// 45, 75, -16). Chaos is left out for Chaos Inoculation (life 1 with energy shield), where it doesn't matter.
fn uncapped(slot: &SlotCompare) -> Vec<(&'static str, i64, i64, i64)> {
    let (was, now) = (&slot.boss.before, &slot.boss.after);
    let ci = now.get("Life").is_some_and(|l| l <= 1.) && now.get("EnergyShield").is_some_and(|e| e > 0.);
    let mut out = Vec::new();
    for (label, key) in [
        (tr!("Fire"), "FireResist"),
        (tr!("Cold"), "ColdResist"),
        (tr!("Lightning"), "LightningResist"),
        (tr!("Chaos"), "ChaosResist"),
    ] {
        if ci && key == "ChaosResist" {
            continue;
        }
        let (Some(w), Some(v)) = (was.get(key), now.get(key)) else { continue };
        let cap = now.get(&format!("{key}Max")).unwrap_or(75.).round() as i64;
        let (w, v) = (w.round() as i64, v.round() as i64);
        if v < cap && v < w {
            out.push((label, v, cap, v - w));
        }
    }
    out
}

/// Under a card's gains, in red: each resistance it would take under its cap ("Lightning 45/75 (−16)").
fn uncapped_line(list: &[(&'static str, i64, i64, i64)]) -> Option<Div> {
    (!list.is_empty()).then(|| {
        let said: Vec<String> =
            list.iter().map(|(l, v, cap, d)| format!("{l} {v}/{cap} ({})", format!("{d}").replace('-', "−"))).collect();
        div()
            .px(px(8.))
            .pt(px(5.))
            .text_size(px(11.))
            .text_color(rgb(theme::danger()))
            .child(tr!("Under the cap: {}", said.join(" · ")))
    })
}

/// A weapon's DPS on its card, as the game's tooltip puts it first: the total, then its physical and elemental parts.
/// All whole numbers, and the parts add up to the total ("297 = 96 physical + 201 elemental").
fn dps_line((total, physical, elemental): (f64, f64, f64)) -> Div {
    let n = |v: f64| trade::format_number(v.round());
    let whole = total.round();
    let phys = physical.round();
    // The parts are the whole: the elemental part is what's left once rounded, so the sum reads right.
    let ele = if physical > 0. && elemental > 0. && (physical + elemental - total).abs() < 0.5 {
        whole - phys
    } else {
        elemental.round()
    };
    let mut parts = Vec::new();
    if physical > 0. {
        parts.push(tr!("{} physical", n(phys)).to_string());
    }
    if elemental > 0. {
        parts.push(tr!("{} elemental", n(ele)).to_string());
    }
    let parts = if parts.len() > 1 { vec![format!("= {}", parts.join(" + "))] } else { parts };
    div()
        .flex()
        .items_baseline()
        .gap(px(6.))
        .px(px(10.))
        .pt(px(4.))
        .child(small(tr!("DPS"), theme::faint()))
        .child(
            div()
                .font_family(theme::FONT_MONO)
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(theme::text()))
                .child(n(whole)),
        )
        .when(!parts.is_empty(), |d| d.child(small(parts.join(" "), theme::muted())))
}

/// A card of the upgrades: the item's picture, name and base, a badge, what it changes, its mods, and a foot.
struct Card {
    picture: AnyElement,
    name: String,
    name_color: u32,
    base: Option<String>,
    /// Its verdict ("WORSE OVERALL · -7.5%"), its colour, and what the number is made of (on hover).
    badge: Option<(String, u32, Option<String>)>,
    middle: Option<Div>,
    /// A weapon's DPS: all of it, physical, elemental.
    dps: Option<(f64, f64, f64)>,
    /// Its lines, their kinds ("implicit", "rune"...) and whether Path of Building leaves them out.
    lines: Vec<(String, String, bool)>,
    foot: Option<Div>,
}

impl Card {
    fn build(self, id: impl Into<gpui::ElementId>, picked: bool, mine: bool) -> Stateful<Div> {
        let lines = div().flex().flex_col().gap(px(1.)).px(px(10.)).py(px(6.)).children(item_lines(
            self.lines.iter().map(|(t, k, u)| (t.as_str(), k.as_str(), *u)),
            11.5,
            false,
        ));
        div()
            .id(id.into())
            .min_w(px(0.))
            .rounded(px(6.))
            .border_1()
            .border_color(rgb(if picked { theme::accent() } else { theme::border_hi() }))
            .when(picked, |d| d.bg(rgba(theme::with_alpha(theme::accent(), 0.06))))
            .when(!picked, |d| d.bg(rgb(if mine { theme::side() } else { theme::panel_hi() })))
            .flex()
            .flex_col()
            .when(!mine, |d| {
                d.cursor_pointer().hover(|d| d.border_color(rgb(if picked { theme::accent() } else { theme::muted() })))
            })
            .child(
                div().flex().items_center().gap(px(8.)).px(px(8.)).py(px(6.)).child(self.picture).child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .flex()
                        .flex_col()
                        // The verdict on its own line under the name and base: beside the name it cut long
                        // rare names mid-word ("Onslaught Kno"). A name still too long ends in "…", whole on
                        // hover.
                        .child(
                            div()
                                .id("name")
                                .truncate()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(self.name_color))
                                .tooltip(tip(vec![self.name.clone().into()]))
                                .child(self.name),
                        )
                        .children(self.base.map(|b| div().truncate().child(small(b, theme::muted()))))
                        .children(self.badge.map(|(t, c, why)| {
                            div()
                                .id("verdict")
                                .pt(px(3.))
                                .flex()
                                .child(chip(t, c))
                                .when_some(why, |d, why| d.tooltip(tip(vec![why.into()])))
                        })),
                ),
            )
            .children(self.middle)
            .children(self.dps.map(dps_line))
            .child(div().flex_1().child(lines))
            .children(self.foot.map(|f| f.px(px(8.)).py(px(6.)).border_t_1().border_color(rgb(theme::border()))))
    }
}

impl MainWindow {
    /// The workspace: its tab and where it is, then the equipment, the upgrades of a slot, or the item compared.
    pub(crate) fn pob_workspace(
        &mut self,
        summary: &Summary,
        cell: f32,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let view = self.pages.pob_view;
        let back = cx.listener(|this, _, _, cx| {
            this.pages.pob_view = BuildView::Equipment;
            this.pages.pob_preview = None;
            cx.notify();
        });
        let mut head = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .px(px(10.))
            .py(px(7.))
            .border_b_1()
            .border_color(rgb(theme::border()))
            .child(tab("pob-tab-equipment", tr!("Equipment"), view == BuildView::Equipment).on_click(back))
            .child(tab("pob-tab-tree", tr!("Passive tree"), view == BuildView::Tree).on_click(cx.listener(
                |this, _, _, cx| {
                    this.pages.pob_view = BuildView::Tree;
                    this.pages.pob_preview = None;
                    cx.notify();
                },
            )))
            .child(tab("pob-tab-skills", tr!("Skills"), view == BuildView::Skills).on_click(cx.listener(
                |this, _, _, cx| {
                    this.pages.pob_view = BuildView::Skills;
                    this.pages.pob_preview = None;
                    cx.notify();
                },
            )));
        let body = match view {
            BuildView::Equipment => {
                head = head
                    .child(div().flex_1())
                    .child(small(tr!("Click an item for its mods and upgrades"), theme::faint()));
                if summary.worn.is_empty() {
                    div().child(text(tr!("Your build wears nothing."), theme::muted()))
                } else {
                    div().flex().justify_center().child(self.pob_inventory(summary, cell, cx))
                }
            }
            BuildView::Upgrades => {
                let (controls, body) = self.pob_upgrades_view(summary, width, cx);
                head = head.children(controls);
                body
            }
            BuildView::Hand => {
                let (controls, body) = self.pob_hand_view(summary, width - 26., cx);
                head = head.children(controls);
                body
            }
            BuildView::Skills => {
                let (controls, body) = self.pob_skills_view(summary, width - 26., cx);
                head = head.children(controls);
                body
            }
            BuildView::Tree => {
                let (controls, body) = self.pob_tree_view(summary, width - 2., height, cx);
                head = head.child(div().flex_1()).children(controls);
                // Edge to edge: no room around the tree.
                return div()
                    .flex_1()
                    .min_w(px(0.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(rgb(theme::border()))
                    .bg(rgb(theme::panel()))
                    .flex()
                    .flex_col()
                    .child(head)
                    .child(body);
            }
            BuildView::Compare => {
                let close = cx.listener(|this, _, _, cx| {
                    this.pages.pob_view = BuildView::Equipment;
                    this.pages.pob_preview = None;
                    cx.notify();
                });
                let what =
                    if self.state.read(cx).pob.compare_crafted { tr!("Crafted item") } else { tr!("Copied item") };
                head = head.child(crumb("pob-crumb-compare", what.to_string()).on_click(close));
                self.pob_compare_view(width, cx)
            }
        };
        div()
            .flex_1()
            .min_w(px(0.))
            .rounded(px(6.))
            .border_1()
            .border_color(rgb(theme::border()))
            .bg(rgb(theme::panel()))
            .flex()
            .flex_col()
            .child(head)
            .child(body.p(px(12.)))
    }

    /// The upgrades of the slot picked: the header's controls (what to look for, the top price, the search), and
    /// what was found, as cards with what each would change, the item worn first.
    fn pob_upgrades_view(&mut self, summary: &Summary, width: f32, cx: &mut Context<Self>) -> (Vec<AnyElement>, Div) {
        let initial = self.state.read(cx).config.pob.upgrade_max.map(trade::format_number).unwrap_or_default();
        let max_input = self.input(
            "pob:upgrade-max",
            tr!("Any"),
            &initial,
            Box::new(|s, t| {
                s.config.pob.upgrade_max = t.trim().replace(',', ".").parse().ok().filter(|v: &f64| *v > 0.)
            }),
            cx,
        );
        let s = self.state.read(cx);
        let capped = s.config.pob.upgrade_max.is_some();
        let u = &s.pob.upgrades;
        let Some(slot) = u.slot.clone() else {
            return (Vec::new(), div().child(text(tr!("Click an item, then Find upgrades."), theme::muted())));
        };
        let label = summary.gear.iter().find(|g| g.slot == slot).map_or(slot.clone(), |g| g.label.clone());
        let worn = summary.worn.iter().find(|w| w.slot == slot).cloned();
        let wanted: Vec<Picture> = worn
            .iter()
            .filter_map(art)
            .chain(u.listings.iter().filter_map(|x| listed_art(&x.listing.item)))
            .map(|a| Picture::Art(a.to_string()))
            .collect();
        let divine = s.config.pob.upgrade_divine;
        let focus = u.focus;
        let busy = matches!(u.phase, UpgradePhase::Weighing | UpgradePhase::Searching | UpgradePhase::Comparing);
        let searched = u.search.is_some();
        let speed_kind = summary.speed_kind.clone();
        let status = upgrade_status(u);
        let found = u.search.as_ref().map(|r| r.total);
        let page = s.pob_upgrade_page();
        let problem = match &u.phase {
            UpgradePhase::Failed(e) => Some(text(e.clone(), theme::warn())),
            UpgradePhase::Private => Some(text(
                tr!("The trade site searches a private league only for its members: open the search there, signed in."),
                theme::muted(),
            )),
            _ => None,
        };
        let mods = u.weights.as_ref().filter(|w| w.slot == slot && u.count > 0).map(|w| {
            let g = w.groups(u.count);
            let group = |label: String, mods: &[&pob::ModWeight]| {
                div().flex().flex_col().gap(px(3.)).child(small(label, theme::faint())).child(
                    div().flex().flex_wrap().gap(px(4.)).children(
                        mods.iter()
                            .map(|m| chip(format!("{} ≥ {}", m.text, trade::format_number(m.value)), theme::muted())),
                    ),
                )
            };
            let mut out = div().flex().flex_col().gap(px(6.));
            if g.offence_count > 0 {
                let label = match focus {
                    UpgradeFocus::Speed => tr!("Speed: {} or more of", g.offence_count),
                    UpgradeFocus::Crit => tr!("Crit: {} or more of", g.offence_count),
                    _ => tr!("Damage: {} or more of", g.offence_count),
                };
                out = out.child(group(label, &g.offence));
            }
            if g.defence_count > 0 {
                out = out.child(group(tr!("Defence: {} or more of", g.defence_count), &g.defence));
            }
            out
        });
        let ranked: Vec<Upgrade> = u.ranked().into_iter().cloned().collect();
        let more = u.more_to_fetch() && !u.fetching;
        let none_better = u.none_better();
        let none_yet = u.none_better_yet();
        let pics = self.state.update(cx, |s, cx| s.small_pictures(&wanted, cx));
        let preview = self.pages.pob_preview.clone();
        let show_mods = self.pages.pob_up_mods;

        // The header: back to the equipment, what to look for, the top price, the search.
        let close = cx.listener(|this, _, _, cx| {
            this.pages.pob_view = BuildView::Equipment;
            this.pages.pob_preview = None;
            this.pob_close_menu(cx);
        });
        let st = self.state.clone();
        let currency = |id: &'static str, on: bool| -> crate::ui::widgets::OnClick {
            let st = st.clone();
            Box::new(move |_, _, cx| {
                if !on {
                    st.update(cx, |s, cx| {
                        s.config.pob.upgrade_divine = id == "div";
                        s.config_changed(cx);
                    })
                }
            })
        };
        // What to look for: the same chips as the item's card, a click searching again with the new aim.
        let mut look = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(4.))
            .child(div().pr(px(2.)).text_size(px(11.)).text_color(rgb(theme::faint())).child(tr!("Look for")));
        for f in UpgradeFocus::ALL {
            look = look.child(choice(
                ("pob-up-focus", f as usize),
                focus_label(f, speed_kind.as_deref()),
                focus == f,
                cx.listener(move |this, _, _, cx| {
                    if this.state.read(cx).pob.upgrades.focus == f {
                        return;
                    }
                    this.pages.pob_preview = None;
                    this.state.update(cx, |s, cx| {
                        s.pob_upgrade_focus(f, cx);
                        s.pob_upgrade_search(cx);
                    });
                }),
            ));
        }
        let controls: Vec<AnyElement> = vec![
            crumb("pob-crumb-upgrades", tr!("Upgrades for your {}", label)).on_click(close).into_any_element(),
            div().flex_1().into_any_element(),
            // The top price, kept on one line.
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(small(tr!("up to"), theme::faint()))
                .child(div().w(px(76.)).child(max_input))
                .child(segmented(
                    "pob-up-currency",
                    vec![
                        (SharedString::from("Exalted"), !divine, currency("ex", !divine)),
                        (SharedString::from("Divine"), divine, currency("div", divine)),
                    ],
                ))
                .into_any_element(),
        ];
        // The search starts the row under the tabs, in every state, so it never moves.
        let search = primary_button(
            "pob-up-search",
            if searched { tr!("Search again") } else { tr!("Search") },
            cx.listener(move |this, _, _, cx| {
                if busy {
                    return;
                }
                this.pages.pob_preview = None;
                this.state.update(cx, |s, cx| s.pob_upgrade_search(cx));
            }),
        );

        // What was found, how it is ranked, and where to see the search: one row, its sentence wrapping in the middle
        // and the search's two links kept together at its end.
        let has_mods = mods.is_some();
        let aim = focus_label(focus, speed_kind.as_deref()).to_lowercase();
        let rule = focus_rule(focus);
        let said = found.map(|n| {
            if ranked.is_empty() {
                tr!("{} found on trade", n).to_string()
            } else {
                tr!("{} found on trade · best first for {}", n, aim).to_string()
            }
        });
        let info = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(div().flex_none().child(search))
            .children(status.map(|c| div().flex_none().child(c)))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .children(said.map(|t| small(t, theme::faint()).min_w(px(0.))))
                    // How the ranking weighs the changes, a hover away.
                    .when(!ranked.is_empty(), |d| {
                        d.child(
                            div()
                                .id("pob-up-rule")
                                .flex_none()
                                .px(px(5.))
                                .rounded(px(8.))
                                .border_1()
                                .border_color(rgb(theme::border_hi()))
                                .text_size(px(10.))
                                .text_color(rgb(theme::muted()))
                                .child("?")
                                .tooltip(tip(vec![
                                    tr!("How the cards are ranked").into(),
                                    tr!("By {}: the % on each card. Click a card to try it in the stats.", rule).into(),
                                ])),
                        )
                    })
                    .when(!searched && !busy, |d| {
                        d.child(
                            small(
                                tr!("Path of Building weighs every mod this slot can roll for your build, and the trade site finds items with several of the best."),
                                theme::faint(),
                            )
                            .min_w(px(0.)),
                        )
                    }),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .when(has_mods, |d| {
                        d.child(link(
                            "pob-up-mods",
                            if show_mods { tr!("Hide the mods searched") } else { tr!("Mods searched") },
                            cx.listener(|this, _, _, cx| {
                                this.pages.pob_up_mods = !this.pages.pob_up_mods;
                                cx.notify();
                            }),
                        ))
                    })
                    .children(page.map(|url| link("pob-up-site", tr!("Open on the trade site"), move |_, _, _| open_external(&url)))),
            );

        // The cards: the item worn, then the best upgrades first.
        let cols = if width >= 860. {
            3
        } else if width >= 540. {
            2
        } else {
            1
        };
        let mut grid = div().grid().grid_cols(cols).gap(px(10.));
        if let Some(w) = &worn {
            let file = art(w).and_then(|a| pics.get(&Picture::Art(a.to_string()))).cloned();
            let icon = inventory::base_class(w.base.as_deref().unwrap_or(""))
                .or_else(|| inventory::slot_class(&w.slot))
                .and_then(icons::icon);
            let name = w.name.clone().unwrap_or_default();
            // "not counted", said once under the lines that have it.
            let uncounted = w.lines.iter().any(|l| l.unsupported);
            let card = Card {
                picture: picture(file, icon, rarity(w), 36.),
                base: w.base.clone().filter(|b| *b != name),
                name,
                name_color: rarity(w),
                badge: Some((tr!("You wear").to_uppercase(), theme::muted(), None)),
                middle: None,
                lines: w.lines.iter().map(|l| (l.text.clone(), l.kind.clone(), l.unsupported)).collect(),
                dps: w.dps.map(|d| (d.total, d.physical, d.elemental)),
                foot: uncounted.then(|| {
                    div().child(small(
                        tr!("Not counted: Path of Building doesn't calculate these lines yet, so the stats and the upgrades compared leave them out."),
                        theme::faint(),
                    ))
                }),
            };
            // Alone before a search: two columns wide, so its lines fit on one line each.
            let alone = ranked.is_empty() && cols >= 2;
            grid = grid.child(card.build("pob-up-mine", false, true).when(alone, |d| d.col_span(2)));
            // Before the first search, the third column says what will fill it.
            if alone && cols == 3 && !searched && !busy {
                let what = focus_label(focus, speed_kind.as_deref()).to_lowercase();
                grid = grid.child(
                    div()
                        .p(px(12.))
                        .rounded(px(6.))
                        .border_1()
                        .border_dashed()
                        .border_color(rgb(theme::border_hi()))
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(
                            div()
                                .text_size(px(13.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(theme::muted()))
                                .child(tr!("Results appear here")),
                        )
                        .child(small(
                            tr!("Items on trade that beat this one, best for {} first.", what),
                            theme::faint(),
                        ))
                        .child(small(
                            tr!("Each shows what it changes: boss DPS, map DPS and effective HP."),
                            theme::faint(),
                        ))
                        .child(small(tr!("Click one to try it in the stats on the left."), theme::faint())),
                );
            }
        }
        for (i, up) in ranked.iter().enumerate() {
            grid = grid.child(self.upgrade_card(
                i,
                up,
                focus,
                &pics,
                preview.as_deref() == Some(up.listing.id.as_str()),
                cx,
            ));
        }

        let body = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(look)
            .child(info)
            .when(show_mods, |d| d.children(mods))
            .children(problem)
            // Over the cards, where it's read first: every card says WORSE, and this says what to do about it.
            .when(none_better || none_yet, |d| {
                let say = if none_yet {
                    tr!("None of those compared so far beats what you wear: the rest are being compared.")
                } else if capped {
                    // "Raise the top price" only when there is one.
                    tr!(
                        "None of these beats what you wear overall (gains and losses together): raise the top price, or search again later."
                    )
                } else {
                    tr!(
                        "None of these beats what you wear overall (gains and losses together): look for something else, or search again later."
                    )
                };
                d.child(
                    div()
                        .px(px(10.))
                        .py(px(7.))
                        .rounded(px(6.))
                        .border_1()
                        .border_color(rgb(theme::border_hi()))
                        .bg(rgb(theme::panel_hi()))
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(10.))
                        .child(div().flex_1().min_w(px(200.)).child(text(say, theme::muted()))),
                )
            })
            .child(grid)
            .when(more, |d| {
                d.child(link(
                    "pob-up-more",
                    tr!("Show {} more", trade::FETCH_PAGE),
                    cx.listener(|this, _, _, cx| this.state.update(cx, |s, cx| s.pob_upgrade_fetch(cx))),
                ))
            });
        (controls, body)
    }

    /// An upgrade found: what it would change, its mods, its price and how to buy it. A click tries it in the stats.
    fn upgrade_card(
        &self,
        i: usize,
        up: &Upgrade,
        focus: UpgradeFocus,
        pics: &Pics,
        picked: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let l = &up.listing;
        let color = rarity_color(&l.item.rarity);
        let file = listed_art(&l.item).and_then(|a| pics.get(&Picture::Art(a.to_string()))).cloned();
        let icon = inventory::base_class(&l.item.base).and_then(icons::icon);
        // A resistance it would take under its cap, said on the card (the stats say it only while it's tried).
        let under = match &up.compare {
            Some(Ok(c)) => c.slots.first().map(uncapped).unwrap_or_default(),
            _ => Vec::new(),
        };
        let middle = match &up.compare {
            None => Some(div().px(px(8.)).py(px(6.)).child(small(tr!("Comparing…"), theme::faint()))),
            Some(Err(e)) => Some(div().px(px(8.)).py(px(6.)).child(small(e.clone(), theme::warn()))),
            Some(Ok(c)) => match c.slots.first() {
                None => Some(
                    div().px(px(8.)).py(px(6.)).child(small(tr!("Your build can't use this item."), theme::warn())),
                ),
                Some(s) => Some(div().flex().flex_col().child(gains(s, focus)).children(uncapped_line(&under))),
            },
        };
        let price = l
            .price
            .as_ref()
            .map(|p| (trade::format_number(p.amount), trade::currency_short(&p.currency).to_string()))
            .unwrap_or_else(|| (tr!("no price").to_string(), String::new()));
        let whisper = l.whisper.clone().filter(|_| !l.instant && l.status != SellerStatus::Offline);
        // The price in the currency picked for the top price too ("2 chaos ≈ 0.2 ex"): the cards compare at a glance.
        let s = self.state.read(cx);
        let target = if s.config.pob.upgrade_divine { "divine" } else { "exalted" };
        let converted = l.price.as_ref().filter(|p| p.currency != target).and_then(|p| {
            let v = p.amount * s.market.divine_value(&p.currency)? / s.market.divine_value(target)?;
            let v = if v >= 10. {
                v.round()
            } else if v >= 1. {
                (v * 10.).round() / 10.
            } else {
                (v * 100.).round() / 100.
            };
            Some(format!("≈ {} {}", trade::format_number(v), trade::currency_short(target)))
        });
        // An instant buyout is bought on the trade site: its search a click away, where a whisper would be.
        let site = l.instant.then(|| s.pob_upgrade_page()).flatten();
        let foot = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(
                div()
                    .font_family(theme::FONT_MONO)
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(theme::gold()))
                    .child(price.0),
            )
            .child(small(price.1, theme::faint()))
            .children(converted.map(|c| small(c, theme::muted())))
            .child(div().flex_1())
            // How it's bought, said beside its button: an instant buyout on the trade site, or a whisper to the seller.
            .when(l.instant, |d| d.child(small(tr!("Instant buyout"), theme::muted())))
            // The trade site's word for it ("In person", beside "Instant buyout"): "Whisper" read twice with its button.
            .when(whisper.is_some(), |d| d.child(small(tr!("In person"), theme::muted())))
            .children(site.map(|url| {
                button(("pob-up-buy", i), tr!("Buy on trade"), move |_, _, cx| {
                    open_external(&url);
                    cx.stop_propagation();
                })
            }))
            .when(!l.instant && l.status == SellerStatus::Offline, |d| {
                d.child(small(tr!("Seller offline"), theme::faint()))
            })
            .children(whisper.map(|w| {
                button(("pob-up-whisper", i), tr!("Copy whisper"), move |_, _, cx| {
                    crate::win32::clipboard::write_text(&w);
                    cx.stop_propagation();
                })
            }));
        let card = Card {
            picture: picture(file, icon, color, 36.),
            name: l.item.name.clone(),
            name_color: color,
            base: Some(l.item.base.clone()).filter(|b| *b != l.item.name),
            // Better or worse overall, said the same way, with the overall score the ranking uses (the rule is in the
            // "?" above the cards): a card losing effective HP can still be better, and says by how much. The cards
            // come best first, so the order is the rank.
            // On hover: what the percentage adds up, in the weighing "Look for" picked.
            badge: up.score(focus).map(|s| {
                let why = Some(tr!("Overall: {}, as \"Look for\" weighs them.", focus_rule(focus)));
                match s {
                    // One that takes a resistance under its cap keeps its place, but is never called better: "mixed",
                    // in amber, with the resistance in red under its gains.
                    s if s > 0.0 && !under.is_empty() => {
                        (format!("{} · {}", tr!("mixed").to_uppercase(), overall(s)), theme::warn(), why)
                    }
                    s if s > 0.0 => {
                        (format!("{} · {}", tr!("better overall").to_uppercase(), overall(s)), theme::accent(), why)
                    }
                    // "Worse overall": its gains and losses together, as the weighing picked counts them.
                    s => (format!("{} · {}", tr!("worse overall").to_uppercase(), overall(s)), theme::faint(), why),
                }
            }),
            middle,
            lines: l
                .item
                .lines
                .iter()
                .map(|x| (x.text.clone(), listed_kind(x.kind, x.origin).to_string(), false))
                .collect(),
            dps: l.item.dps,
            foot: Some(foot),
        };
        let id = l.id.clone();
        card.build(("pob-up", i), picked, false).on_click(cx.listener(move |this, _, _, cx| {
            this.pages.pob_preview = if this.pages.pob_preview.as_deref() == Some(id.as_str()) {
                Some(String::new())
            } else {
                Some(id.clone())
            };
            cx.notify();
        }))
    }

    /// The item copied in game: its name, then each slot it fits with what it would change there, the slot tried
    /// in the stats lit (the best one until another is clicked).
    fn pob_compare_view(&mut self, width: f32, cx: &mut Context<Self>) -> Div {
        let s = self.state.read(cx);
        let comparing = s.pob.comparing;
        let result = s.pob.compare.clone();
        let open = self.pages.pob_changes.clone();
        let picked = self.pages.pob_preview.clone();
        let body = div().flex().flex_col().gap(px(10.));
        let c = match result {
            None if comparing => return body.child(text(tr!("Calculating…"), theme::warn())),
            None => {
                return body.child(text(
                    tr!("Hover an item in game and press Ctrl+C, then Compare copied item: Path of Building puts it in each slot it fits."),
                    theme::muted(),
                ));
            }
            Some(Err(e)) => return body.child(text(e, theme::warn())),
            Some(Ok(c)) => c,
        };
        let color = rarity_color(pob_rarity(c.rarity.as_deref().unwrap_or("")));
        let name = c.name.clone().unwrap_or_default();
        let head = div()
            .flex()
            .items_baseline()
            .gap(px(8.))
            .child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(color)).child(name))
            .children(c.base.clone().filter(|b| Some(b) != c.name.as_ref()).map(|b| small(b, theme::muted())))
            .when(comparing, |d| d.child(chip(tr!("Calculating…"), theme::warn())));
        if c.slots.is_empty() {
            return body.child(head).child(text(tr!("Your build can't use this item."), theme::warn()));
        }
        let best = c.best_slot().map(|s| s.slot.clone());
        let shown = match picked.as_deref() {
            Some("") => None,
            Some(p) if c.slots.iter().any(|s| s.slot == p) => Some(p.to_string()),
            _ => best.clone(),
        };
        let cols = if width >= 700. && c.slots.len() > 1 { 2 } else { 1 };
        let mut grid = div().grid().grid_cols(cols).gap(px(10.));
        for (i, slot) in c.slots.iter().enumerate() {
            let is_best = best.as_deref() == Some(slot.slot.as_str()) && c.slots.len() > 1;
            let lit = shown.as_deref() == Some(slot.slot.as_str());
            let all = open.as_deref() == Some(slot.slot.as_str());
            grid = grid.child(slot_card(i, slot, is_best, lit, all, cx));
        }
        // Under the cards: the copied item's own modifiers, as the upgrade cards show a listing's. What changes is
        // above; what makes it change is here.
        let copied = self.state.read(cx).pob.compare_item.clone().and_then(|t| pover_core::item::parse_item(&t));
        let mods = copied.filter(|p| !p.mods.is_empty()).map(|p| {
            let lines: Vec<(String, &'static str)> = p
                .mods
                .iter()
                .flat_map(|m| {
                    let origin = if m.fractured {
                        Some("fractured")
                    } else if m.desecrated {
                        Some("desecrated")
                    } else if m.crafted {
                        Some("crafted")
                    } else {
                        None
                    };
                    let kind = listed_kind(m.kind, origin);
                    m.lines.iter().map(move |l| (l.clone(), kind))
                })
                .collect();
            div()
                .px(px(12.))
                .py(px(10.))
                .rounded(px(6.))
                .border_1()
                .border_color(rgb(theme::border()))
                .bg(rgb(theme::panel()))
                .child(crate::ui::widgets::section_title(tr!("The copied item's modifiers")))
                .children(item_lines(lines.iter().map(|(t, k)| (t.as_str(), *k, false)), 12., false))
        });
        // The slot tried, its changes open beside the modifiers, grouped; the other slots keep their link.
        let listed = shown.as_deref().and_then(|p| c.slots.iter().find(|s| s.slot == p)).and_then(changes_panel);
        let under = match (mods, listed) {
            (Some(m), Some(l)) if width >= 700. => Some(
                div().flex().items_start().gap(px(10.)).child(m.flex_1().min_w(px(0.))).child(l.flex_1().min_w(px(0.))),
            ),
            (m, l) => Some(div().flex().flex_col().gap(px(10.)).children(m).children(l)),
        };
        body.child(head).child(grid).children(under)
    }
}

/// Where a change PoB lists belongs: 0 offence, 1 defence, 2 resistances.
fn change_group(label: &str) -> usize {
    let l = label.to_lowercase();
    if l.contains("resist") || l.contains(" res.") {
        2
    } else if [
        "life",
        "energy shield",
        "mana",
        "armour",
        "evasion",
        "ehp",
        "effective hp",
        "block",
        "spirit",
        "max hit",
        "ward",
        "regen",
        "recovery",
        "leech",
        "suppress",
        "damage taken",
        "hit pool",
        "stun",
        "ailment",
        "deflect",
        "evade",
    ]
    .iter()
    .any(|w| l.contains(w))
    {
        1
    } else {
        0
    }
}

/// PoB's stat names in the words the stats column uses: the game's 1.0 terms, in sentence case.
fn change_label(label: &str) -> String {
    let renamed = match label {
        "Crit Multiplier" | "Critical Multiplier" => return tr!("Crit damage bonus").to_string(),
        "Effective Hit Pool" => return tr!("Effective HP").to_string(),
        "Evasion rating" | "Evasion Rating" => return tr!("Evasion").to_string(),
        "Total Energy Shield" | "Energy Shield" => return tr!("Energy shield").to_string(),
        l => l.replace("Res. Over Max", "res. over cap"),
    };
    // Sentence case, but acronyms (DPS, HP, ES) and words after a slash stay as they are.
    renamed
        .split(' ')
        .enumerate()
        .map(|(i, w)| {
            if i == 0 || w.chars().filter(|c| c.is_alphabetic()).all(|c| c.is_uppercase()) {
                w.to_string()
            } else {
                w.split('/')
                    .map(|p| {
                        let mut c = p.chars();
                        match c.next() {
                            Some(f) if c.clone().all(|c| !c.is_uppercase()) => f.to_lowercase().chain(c).collect(),
                            _ => p.to_string(),
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("/")
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// PoB's change in the stats column's number style: no thousands commas, "21.0K" from ten thousand up. `None` when
/// the change rounds to nothing.
fn change_diff(diff: &str) -> Option<String> {
    let t = diff.trim();
    let pct = t.ends_with('%');
    let num: String = t.trim_end_matches('%').chars().filter(|c| *c != ',' && *c != '+').collect();
    let Ok(v) = num.parse::<f64>() else {
        return Some(t.to_string());
    };
    if v.abs() < 0.5 {
        return None;
    }
    let sign = if v < 0. { "-" } else { "+" };
    let a = v.abs();
    let body = if a >= 10_000. {
        format!("{:.1}K", a / 1000.)
    } else if a >= 100. || a.fract() == 0. {
        format!("{}", a.round() as i64)
    } else {
        format!("{a:.1}")
    };
    Some(format!("{sign}{body}{}", if pct { "%" } else { "" }))
}

/// The changes PoB lists for a slot, in the stats column's words and numbers (crit damage bonus in points, as
/// worked out there), without the ones that round to nothing or can't matter (life leech on a Chaos Inoculation
/// build).
fn nice_changes(slot: &SlotCompare) -> Vec<StatChange> {
    let crit_pts = slot
        .boss
        .after
        .get("CritMultiplier")
        .zip(slot.boss.before.get("CritMultiplier"))
        // From the whole percentages the stats column shows ("+170%" to "+212%": "+42.0 pts").
        .map(|(a, b)| ((a - 1.) * 100.).round() - ((b - 1.) * 100.).round());
    // Chaos Inoculation (1 Life, energy shield): life leech and life gained on hit do nothing for it.
    let before = &slot.boss.before;
    let ci = before.get("Life").is_some_and(|l| l <= 1.) && before.get("EnergyShield").is_some_and(|e| e > 0.);
    let list = slot
        .boss_changes
        .iter()
        .filter(|ch| {
            let l = ch.label.to_lowercase();
            !(ci && l.contains("life") && (l.contains("leech") || l.contains("gain")))
        })
        .filter_map(|ch| {
            let crit = matches!(ch.label.as_str(), "Crit Multiplier" | "Critical Multiplier");
            let diff = match (crit, crit_pts) {
                (true, Some(p)) if p.abs() >= 0.05 => Some(format!("{p:+.1} pts")),
                (true, Some(_)) => None,
                _ => change_diff(&ch.diff),
            }?;
            Some(StatChange { label: change_label(&ch.label), diff, percent: ch.percent, better: ch.better })
        })
        .collect::<Vec<_>>();
    // PoB's "Combined total damage" equals "Average damage" (or the DPS) when the skill has one part: the same
    // change twice under two names. Kept only when it says something the others don't.
    let tenth = |p: Option<f64>| p.map(|p| (p * 10.).round() as i64);
    let same = |a: &StatChange, b: &StatChange| a.diff == b.diff && tenth(a.percent) == tenth(b.percent);
    let dup: Vec<bool> = list
        .iter()
        .map(|c| {
            c.label.to_lowercase().starts_with("combined") && list.iter().any(|o| !std::ptr::eq(o, c) && same(o, c))
        })
        .collect();
    list.into_iter().zip(dup).filter(|(_, d)| !d).map(|(c, _)| c).collect()
}

/// A change PoB lists: the difference coloured, the stat, the change in percent.
fn change_row(ch: StatChange) -> Div {
    let color = if ch.better { theme::good() } else { theme::danger() };
    div()
        .flex()
        .gap(px(6.))
        .text_size(px(12.))
        .child(div().w(px(90.)).flex_none().font_family(theme::FONT_MONO).text_color(rgb(color)).child(ch.diff))
        .child(div().flex_1().min_w(px(0.)).text_color(rgb(theme::text())).child(ch.label))
        .children(ch.percent.map(|p| small(format!("({p:+.1}%)"), theme::faint())))
}

/// Every change in the slot tried, grouped as the stats column is: offence, defence, resistances.
fn changes_panel(slot: &SlotCompare) -> Option<Div> {
    let changes = nice_changes(slot);
    if changes.is_empty() {
        return None;
    }
    let mut groups: [Vec<StatChange>; 3] = Default::default();
    for ch in changes {
        groups[change_group(&ch.label)].push(ch);
    }
    let names = [tr!("Offence"), tr!("Defence"), tr!("Resistances")];
    Some(
        div()
            .px(px(12.))
            .py(px(10.))
            .rounded(px(6.))
            .border_1()
            .border_color(rgb(theme::border()))
            .bg(rgb(theme::panel()))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(crate::ui::widgets::section_title(tr!("What changes in {}", slot.label)))
            .children(groups.into_iter().zip(names).filter(|(g, _)| !g.is_empty()).map(|(g, name)| {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .child(small(name.to_string(), theme::muted()).font_weight(FontWeight::SEMIBOLD).pb(px(2.)))
                    .children(g.into_iter().map(change_row))
            })),
    )
}

/// Where the upgrade search is at.
fn upgrade_status(u: &Upgrades) -> Option<Div> {
    if u.waiting {
        return Some(chip(tr!("Calculating…"), theme::warn()));
    }
    Some(match &u.phase {
        UpgradePhase::Weighing => chip(tr!("Weighing the mods…"), theme::warn()),
        UpgradePhase::Searching => chip(tr!("Searching…"), theme::warn()),
        UpgradePhase::Comparing => {
            let done = u.listings.len() - u.pending();
            chip(tr!("Comparing with what you wear: {} of {} done", done, u.listings.len()), theme::warn())
        }
        UpgradePhase::Done if u.listings.is_empty() => chip(tr!("Nothing found"), theme::muted()),
        _ => return None,
    })
}

/// A slot the item compared fits: what it replaces, what it changes there, and every change PoB lists on demand.
#[allow(clippy::too_many_arguments)]
fn slot_card(
    index: usize,
    slot: &SlotCompare,
    best: bool,
    lit: bool,
    all: bool,
    cx: &mut Context<MainWindow>,
) -> Stateful<Div> {
    let (m, b) = (&slot.map, &slot.boss);
    let title = match &slot.current {
        Some(cur) => tr!("{} · replacing {}", slot.label, cur),
        None => tr!("{} · empty", slot.label),
    };
    let key = slot.slot.clone();
    let pick = slot.slot.clone();
    let (put_slot, put_label) = (slot.slot.clone(), slot.label.clone());
    let put_on = cx.listener(move |this, _, _, cx| {
        cx.stop_propagation();
        let (slot, label) = (put_slot.clone(), put_label.clone());
        this.pages.pob_view = BuildView::Equipment;
        this.pages.pob_preview = None;
        this.pages.pob_changes = None;
        this.state.update(cx, |s, cx| {
            let name = s.pob.compare.as_ref().and_then(|c| c.as_ref().ok()).and_then(|c| c.name.clone());
            let name = crate::ui::craft::game_name(&name.unwrap_or_default());
            let label = tr!("{} put on in {}", name, label);
            s.pob_put_on(slot, label, cx);
        });
    });
    let changes: Vec<StatChange> = nice_changes(slot);
    let count = changes.len();
    let figure = |label: String, now: Option<f64>, was: Option<f64>| {
        let (t, c) = delta(was, now).unwrap_or_else(|| ("0%".into(), theme::faint()));
        div().flex().flex_col().child(small(label, theme::faint())).child(
            div()
                .flex()
                .items_baseline()
                .gap(px(5.))
                .child(
                    div()
                        .font_family(theme::FONT_MONO)
                        .text_size(px(13.))
                        .text_color(rgb(theme::text()))
                        .child(num(now)),
                )
                .child(div().font_family(theme::FONT_MONO).text_size(px(11.)).text_color(rgb(c)).child(t)),
        )
    };
    div()
        .id(("pob-slot", index))
        .p(px(10.))
        .rounded(px(6.))
        .border_1()
        .border_color(rgb(if lit { theme::accent() } else { theme::border_hi() }))
        .bg(if lit {
            rgba(theme::with_alpha(theme::accent(), 0.06))
        } else {
            rgba(theme::with_alpha(theme::panel_hi(), 1.0))
        })
        .cursor_pointer()
        .hover(|d| d.border_color(rgb(if lit { theme::accent() } else { theme::muted() })))
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(div().flex_1().min_w(px(0.)).truncate().text_size(px(12.)).child(title))
                .when(best, |d| d.child(chip(tr!("Best slot"), theme::accent())))
                .child(button(("pob-put-on", index), tr!("Put on"), put_on).tooltip(tip(vec![
                    tr!("Puts the item in this slot, as a change you can undo.").into(),
                    tr!("Click it then in Equipment to change it by hand; Save in build keeps it.").into(),
                ]))),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_x(px(16.))
                .gap_y(px(6.))
                // Named and ordered as on the upgrade cards: Boss DPS, Map DPS, Effective HP.
                .child(figure(crate::ui::build::boss_dps_label().to_string(), b.after.dps(), b.before.dps()))
                .child(figure(tr!("Map DPS").to_string(), m.after.dps(), m.before.dps()))
                .child(figure(tr!("Effective HP").to_string(), b.after.get("TotalEHP"), b.before.get("TotalEHP"))),
        )
        .when(count > 0 && !lit, |d| {
            d.child(link(
                ("pob-changes", index),
                if all { tr!("Hide the changes").to_string() } else { tr!("All {} changes", count) },
                cx.listener(move |this, _, _, cx| {
                    let k = key.clone();
                    this.pages.pob_changes =
                        if this.pages.pob_changes.as_deref() == Some(k.as_str()) { None } else { Some(k) };
                    cx.notify();
                }),
            ))
        })
        .when(all && !lit, |d| {
            d.child(div().flex().flex_col().gap(px(1.)).children(changes.into_iter().map(change_row)))
        })
        .on_click(cx.listener(move |this, _, _, cx| {
            this.pages.pob_preview = Some(pick.clone());
            cx.notify();
        }))
}
