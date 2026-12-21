//! The Build page's Skills tab: a skill group's gems and what each support adds to the main skill, and the
//! supports that could go in a socket, best first by boss DPS. A click on one tries it in the stats, Use keeps it;
//! the gems kept can be undone, saved in the build as a new skill set, or copied as a build code.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, ClickEvent, Context, Div, FontWeight, InteractiveElement, IntoElement, ObjectFit, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, StyledImage, div, img, px, rgb, rgba,
};
use pover_core::inventory;
use pover_core::pob::{Gem, GemEdit, SkillGems, Summary, SupportChoice, SupportChoices};
use pover_core::tr;

use crate::images::Picture;
use crate::pob::skills::Edit;
use crate::theme;
use crate::ui::build::{BuildMenu, dropdown, small, text};
use crate::ui::main_window::MainWindow;
use crate::ui::widgets::{OnClick, chip, link, menu_row, primary_button, section_title, select_box, tip};

/// The most supports a skill gem takes.
const MAX_SUPPORTS: usize = 5;
/// The width of a support's gain columns (boss DPS, map hit).
const SUPPORT_COL: f32 = 58.;
/// The supports listed before "Show all".
const FIRST_CHOICES: usize = 25;

/// A gem's attribute colour.
fn gem_color(color: Option<&str>) -> u32 {
    match color {
        Some("str") => 0xe8775d,
        Some("dex") => 0x7bc96f,
        Some("int") => 0x6fa8ef,
        _ => theme::muted(),
    }
}

fn dot(color: Option<&str>) -> Div {
    div().size(px(8.)).flex_none().rounded_full().bg(rgb(gem_color(color)))
}

/// The gem pictures on disk, by picture.
type Pictures = HashMap<Picture, PathBuf>;

/// The supports a filter keeps, best first.
fn matching<'a>(list: &'a SupportChoices, filter: &'a str) -> impl Iterator<Item = &'a SupportChoice> {
    list.choices.iter().filter(move |c| filter.is_empty() || c.name.to_lowercase().contains(filter))
}

/// How many supports the list shows: the first few, or all of them.
fn rows_shown(all: bool) -> usize {
    if all { usize::MAX } else { FIRST_CHOICES }
}

/// The pictures of these gems (those not on disk yet start downloading).
fn wanted<'a>(names: impl Iterator<Item = &'a str>) -> Vec<Picture> {
    let set: HashSet<Picture> = names.filter_map(inventory::gem_art).map(|a| Picture::Art(a.to_string())).collect();
    set.into_iter().collect()
}

/// A gem's icon, edged in its attribute's colour; its colour's dot while the picture isn't there.
fn gem_icon(name: &str, color: Option<&str>, size: f32, pics: &Pictures) -> Div {
    let file = inventory::gem_art(name).and_then(|a| pics.get(&Picture::Art(a.to_string()))).cloned();
    let frame = div().size(px(size)).flex_none().flex().items_center().justify_center();
    match file {
        Some(f) => frame
            .rounded(px(size * 0.22))
            .border_1()
            .border_color(rgb(gem_color(color)))
            .child(img(f).size_full().rounded(px(size * 0.22)).object_fit(ObjectFit::Cover)),
        None => frame.child(dot(color)),
    }
}

/// "+12.3%" in green, "-4.0%" in red, a dash when it doesn't change.
fn percent(v: Option<f64>) -> (String, u32) {
    match v {
        Some(v) if v.abs() >= 0.05 => (format!("{v:+.1}%"), if v > 0. { theme::good() } else { theme::danger() }),
        // Calculated: no change (a dash is only for no number).
        Some(_) => ("0%".into(), theme::faint()),
        None => ("—".into(), theme::faint()),
    }
}

/// A support PoB calculated and counts no DPS from, on the boss or on maps: it helps in a way PoB doesn't measure.
fn flat(g: &Gem) -> bool {
    let zero = |v: Option<f64>| v.is_some_and(|v| v.abs() < 0.05);
    zero(g.adds_dps) && zero(g.adds_map)
}

/// "1 change", "3 changes" (gems and passives).
pub(crate) fn changes_label(n: usize) -> String {
    if n == 1 { tr!("1 change").to_string() } else { tr!("{} changes", n) }
}

/// A small square button, faint and inert when it can't be used.
fn step(id: impl Into<gpui::ElementId>, glyph: &'static str, on: Option<OnClick>) -> AnyElement {
    let b = div()
        .id(id.into())
        .size(px(20.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(4.))
        .border_1()
        .border_color(rgb(theme::border()))
        .text_size(px(12.))
        .child(glyph);
    match on {
        Some(f) => b
            .bg(rgb(theme::panel_hi()))
            .text_color(rgb(theme::text()))
            .cursor_pointer()
            .hover(|d| d.bg(rgb(theme::raised())))
            .on_click(move |e, w, cx| f(e, w, cx))
            .into_any_element(),
        None => b.text_color(rgb(theme::faint())).into_any_element(),
    }
}

/// "Level [−] 20 [+]".
fn stepper(
    label: &str,
    value: String,
    minus: Option<OnClick>,
    plus: Option<OnClick>,
    id: (&'static str, usize),
) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(5.))
        .child(small(label.to_string(), theme::faint()))
        .child(step((id.0, id.1 * 2), "−", minus))
        .child(
            div().min_w(px(30.)).flex().justify_center().font_family(theme::FONT_MONO).text_size(px(12.)).child(value),
        )
        .child(step((id.0, id.1 * 2 + 1), "+", plus))
}

impl MainWindow {
    /// The Skills tab: the header's controls (whose gems) and its body.
    pub(crate) fn pob_skills_view(
        &mut self,
        summary: &Summary,
        width: f32,
        cx: &mut Context<Self>,
    ) -> (Vec<AnyElement>, Div) {
        let menu = (self.pages.pob_menu == Some(BuildMenu::Gems)).then(|| self.pob_gems_menu(summary, cx));
        let filter_input = self.search_input("pob-supports", tr!("Filter supports…"), cx);
        let filter = self.query("pob-supports", cx).to_lowercase();
        let k = &self.state.read(cx).pob.skills;
        let shown = k.group.or(summary.main_group);
        let title = summary.groups.iter().find(|g| Some(g.index) == shown).map(|g| g.label.clone()).unwrap_or_default();
        let busy = k.loading;
        let gems = k.gems.clone();
        let socket = k.socket;
        let choices = k.choices.clone();
        let ranking = k.ranking;
        let trying = k.trying.clone();
        let tried = k.tried.as_ref().map(|t| t.as_ref().map(|_| ()).map_err(Clone::clone));

        let gem_box = select_box(
            "pob-gems-box",
            title,
            None,
            menu.is_some(),
            cx.listener(|this, _, _, cx| this.pob_toggle_menu(BuildMenu::Gems, cx)),
        );
        let controls = vec![
            div().flex_1().into_any_element(),
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .when(busy, |d| d.child(chip(tr!("Calculating…"), theme::warn())))
                .child(small(tr!("Gems of"), theme::faint()))
                .child(div().w(px(220.)).child(dropdown(gem_box, menu)))
                .into_any_element(),
        ];

        let gems = match gems {
            None => return (controls, div().child(text(tr!("Calculating…"), theme::warn()))),
            Some(Err(e)) => return (controls, div().child(text(e, theme::danger()))),
            Some(Ok(g)) => g,
        };
        // Pictures for the gems, and for the supports the list shows (not the hundreds behind "Show all").
        let all = self.pages.pob_skill_all || !filter.is_empty();
        let names = gems.gems.iter().map(|g| g.name.as_str());
        let listed = choices.iter().flatten().flat_map(|l| matching(l, &filter).take(rows_shown(all)));
        let wanted = wanted(names.chain(listed.map(|c| c.name.as_str())));
        let pics = self.state.update(cx, |s, cx| s.small_pictures(&wanted, cx));
        let left = self.pob_gem_list(&gems, socket, &pics, cx);
        let right = match socket {
            None => self.pob_skills_start(summary, &gems, shown, cx),
            Some((group, gem)) => {
                let current = gems.gems.iter().find(|g| g.index == gem).map(|g| g.name.clone());
                let skill = gems.skills().next().map(|g| g.name.clone()).unwrap_or_default();
                self.pob_choice_list(
                    ChoiceView {
                        group,
                        gem,
                        current,
                        skill,
                        choices,
                        ranking,
                        trying,
                        tried,
                        filter,
                        filter_input: filter_input.into_any_element(),
                        pics: &pics,
                    },
                    cx,
                )
            }
        };
        let body = if width >= 760. {
            div()
                .flex()
                .items_start()
                .gap(px(12.))
                // Wide enough for a support's name beside its two gain columns ("Dominus' Grasp", a Lineage tag).
                .child(div().w(px(370.)).flex_none().child(left))
                .child(div().flex_1().min_w(px(0.)).child(right))
        } else {
            div().flex().flex_col().gap(px(12.)).child(left).child(right)
        };
        (controls, body)
    }

    /// Beside the gems before a support is clicked: where to look first (the support adding the least, in words: the
    /// table on the left is the list), and the build's other skills, a click from their gems.
    fn pob_skills_start(
        &mut self,
        summary: &Summary,
        gems: &SkillGems,
        shown: Option<u32>,
        cx: &mut Context<Self>,
    ) -> Div {
        let row = |id: (&'static str, usize)| {
            div()
                .id(id)
                .h(px(30.))
                .px(px(10.))
                .flex()
                .items_center()
                .gap(px(7.))
                .rounded(px(5.))
                .border_1()
                .border_color(rgb(theme::border()))
                .bg(rgb(theme::panel_hi()))
                .cursor_pointer()
                .hover(|d| d.border_color(rgb(theme::muted())))
        };
        // The supports are the table on the left, with what each adds: one click there opens what could replace it
        // (no second list of them here). Where to look first, in words: the one adding the least.
        let mut out = div().flex().flex_col().gap(px(14.));
        let mut supports: Vec<&Gem> = gems.supports().filter(|g| g.enabled && !flat(g)).collect();
        supports.sort_by(|a, b| a.adds_dps.unwrap_or(f64::MAX).total_cmp(&b.adds_dps.unwrap_or(f64::MAX)));
        if gems.editable && gems.supports().any(|g| g.enabled) {
            // The supports with a dash first: they add no damage Path of Building can count, so they're the first
            // to look at; then the one adding the least.
            let dashed: Vec<String> =
                gems.supports().filter(|g| g.enabled && flat(g)).map(|g| g.name.clone()).collect();
            let least = supports.first();
            // What the numbers say, not advice to swap: a support Path of Building can't measure (Chain, Ricochet: clear,
            // not boss damage) may still be the build's core. Then the weakest one it measures.
            let first = match (dashed.is_empty(), least) {
                (false, Some(g)) => Some(
                    // No parentheses: a wrapped line never starts with a lone ")".
                    tr!(
                        "Not measured: {} (Path of Building can't put a number on them: judge them yourself). Weakest measured: {}, {}.",
                        dashed.join(", "),
                        g.name,
                        percent(g.adds_dps).0
                    )
                    .to_string(),
                ),
                (false, None) => Some(
                    tr!(
                        "Not measured: {} (Path of Building can't put a number on them: judge them yourself).",
                        dashed.join(", ")
                    )
                    .to_string(),
                ),
                (true, Some(g)) => Some(
                    tr!("Weakest support: {}, {} boss DPS.", g.name, percent(g.adds_dps).0)
                        .to_string(),
                ),
                (true, None) => None,
            };
            out = out.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .px(px(10.))
                    .py(px(8.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(rgb(theme::accent_dim()))
                    .bg(rgba(theme::with_alpha(theme::accent(), 0.06)))
                    .child(text(
                        tr!("Click a support to rank what could replace it, best first for boss damage."),
                        theme::text(),
                    ))
                    .children(first.map(|t| small(t, theme::muted()))),
            );
        }
        // The build's other skills: their gems a click away (the menu above does the same).
        let main = summary.main_group;
        // Each skill once (a granted copy beside the one with supports), and not the one shown.
        let shown_label = summary.groups.iter().find(|g| Some(g.index) == shown).map(|g| g.label.as_str());
        let others: Vec<_> = summary
            .listed_groups()
            .into_iter()
            .filter(|g| Some(g.index) != shown && Some(g.label.as_str()) != shown_label)
            .collect();
        if !others.is_empty() {
            let any_buff = others.iter().any(|g| g.buff);
            let mut list = div().flex().flex_col().gap(px(2.)).child(section_title(tr!("Other skills of the build")));
            for g in others {
                let index = g.index;
                let note = if Some(index) == main {
                    tr!("main skill").to_string()
                } else if g.supports > 0 {
                    crate::ui::build::supports(g.supports)
                } else {
                    String::new()
                };
                list = list.child(
                    row(("pob-start-group", index as usize))
                        .when(g.buff, |d| d.opacity(0.7))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .truncate()
                                .text_size(px(12.))
                                .text_color(rgb(theme::text()))
                                .child(g.label.clone()),
                        )
                        .child(small(note, theme::faint()))
                        .when(g.buff, |d| d.tooltip(tip(vec![tr!("A buff, aura or banner: it deals no damage of its own, so it has no DPS. Click to see its gems.").into()])))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let pick = (Some(index) != main).then_some(index);
                            this.state.update(cx, |s, cx| s.pob_skill_group(pick, cx));
                        })),
                );
            }
            if any_buff {
                list = list.child(div().pt(px(4.)).text_size(px(11.)).text_color(rgb(theme::faint())).child(tr!(
                    "Dimmed: buffs, auras and banners, no damage of their own. Still a click to see their gems."
                )));
            }
            out = out.child(list);
        }
        out
    }

    /// The group's skill gems (level and quality), then its supports with what each adds, and room for one more.
    fn pob_gem_list(
        &mut self,
        gems: &SkillGems,
        socket: Option<(u32, u32)>,
        pics: &Pictures,
        cx: &mut Context<Self>,
    ) -> Div {
        let group = gems.group;
        let edit = |this: &mut Self, e: GemEdit, label: String, cx: &mut Context<Self>| {
            this.state.update(cx, |s, cx| s.pob_skill_edit(Edit { edit: e, label }, cx));
        };
        let mut out = div().flex().flex_col().gap(px(6.));
        for g in gems.skills() {
            let (index, name, level, quality) = (g.index, g.name.clone(), g.level.unwrap_or(1), g.quality);
            let top_level = g.max_level.unwrap_or(20) + 1;
            let top_quality = quality.max(20);
            let set = |kind: fn(u32, u32, u32) -> GemEdit, value: u32, label: String| -> OnClick {
                let make = cx.listener(move |this, _: &ClickEvent, _, cx| {
                    edit(this, kind(group, index, value), label.clone(), cx)
                });
                Box::new(make)
            };
            let level_edit = |group, gem, value| GemEdit::Level { group, gem, value };
            let quality_edit = |group, gem, value| GemEdit::Quality { group, gem, value };
            let can = gems.editable && g.granted.is_none();
            let lv = |v: u32| tr!("{} at level {}", name, v);
            let qu = |v: u32| tr!("{} at {}% quality", name, v);
            out = out.child(
                div()
                    .px(px(10.))
                    .py(px(8.))
                    .rounded(px(6.))
                    .bg(rgb(theme::panel_hi()))
                    .border_1()
                    .border_color(rgb(theme::border()))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(gem_icon(&g.name, g.color.as_deref(), 30., pics))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .truncate()
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(gem_color(g.color.as_deref())))
                                    .child(name.clone()),
                            )
                            .when_some(g.granted.as_deref(), |d, by| {
                                let from = if by == "passive" { tr!("from a passive") } else { tr!("from an item") };
                                d.child(chip(from, theme::faint()))
                            })
                            .when(!g.enabled, |d| d.child(chip(tr!("off"), theme::faint()))),
                    )
                    .when(can, |d| {
                        d.child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap(px(12.))
                                .child(stepper(
                                    tr!("Level"),
                                    level.to_string(),
                                    (level > 1).then(|| set(level_edit, level - 1, lv(level - 1))),
                                    (level < top_level).then(|| set(level_edit, level + 1, lv(level + 1))),
                                    ("pob-gem-level", index as usize),
                                ))
                                .child(stepper(
                                    tr!("Quality"),
                                    format!("{quality}%"),
                                    (quality > 0).then(|| set(quality_edit, quality - 1, qu(quality - 1))),
                                    (quality < top_quality).then(|| set(quality_edit, quality + 1, qu(quality + 1))),
                                    ("pob-gem-quality", index as usize),
                                )),
                        )
                    }),
            );
        }

        out = out.child(
            div()
                .pt(px(4.))
                .flex()
                .items_center()
                // The rows' gaps and right padding: the headers sit over their columns.
                .gap(px(7.))
                .pr(px(4.))
                .child(div().flex_1().child(small(tr!("Supports"), theme::faint())))
                // What each adds, under the same columns as the rows: the boss DPS and the map DPS (a support that
                // only helps clearing reads 0% on the boss, its gain shows on maps).
                .child(div().w(px(SUPPORT_COL)).flex().justify_end().child(small(tr!("Boss DPS"), theme::faint())))
                .child(div().w(px(SUPPORT_COL)).flex().justify_end().child(small(tr!("Map DPS"), theme::faint())))
                .when(gems.editable, |d| d.child(div().w(px(22.)).flex_none())),
        );
        let count = gems.supports().count();
        for g in gems.supports() {
            let on = socket == Some((group, g.index));
            out = out.child(self.pob_support_row(group, g, on, gems.editable, pics, cx));
        }
        // Supports PoB counts no DPS from (a dash in both columns): said once, under them, when they are most of them.
        let flat_count = gems.supports().filter(|g| flat(g)).count();
        if count > 0 && flat_count == count {
            out = out.child(small(
                tr!("None of these supports changes this skill's boss or map DPS in Path of Building: they help in other ways (area, chaining, projectiles, speed of use)."),
                theme::faint(),
            ));
        } else if flat_count * 2 > count && !gems.editable {
            // Editable: the hint on the right already names the supports with a dash and what it means.
            out = out.child(small(
                tr!("No dmg: Path of Building counts no boss or map DPS from it ({} of these supports). They can still help in ways it doesn't measure (area, chaining, projectiles): hover one for more.", flat_count),
                theme::faint(),
            ));
        }
        if !gems.editable {
            let why = if gems.no_supports {
                tr!("This skill takes no supports.")
            } else {
                tr!("Path of Building makes this skill from an item: update Path of Building to change its supports.")
            };
            out = out.child(text(why, theme::faint()));
        } else if count < MAX_SUPPORTS {
            let next = gems.gems.len() as u32 + 1;
            let on = socket == Some((group, next));
            out = out.child(
                div()
                    .id("pob-add-support")
                    .h(px(30.))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .rounded(px(5.))
                    .border_1()
                    .border_color(rgb(if on { theme::accent() } else { theme::border_hi() }))
                    .when(on, |d| d.bg(rgba(theme::with_alpha(theme::accent(), 0.08))))
                    .text_size(px(12.))
                    .text_color(rgb(if on { theme::accent_hi() } else { theme::muted() }))
                    .cursor_pointer()
                    .hover(|d| d.text_color(rgb(theme::text())))
                    .child(tr!("+ Add a support"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.pages.pob_skill_all = false;
                        this.state.update(cx, |s, cx| s.pob_skill_socket(group, next, cx));
                    })),
            );
        }
        out
    }

    /// A support: its colour and name, what it adds, and a button to take it out. A click looks for what could go
    /// in its place.
    fn pob_support_row(
        &mut self,
        group: u32,
        g: &Gem,
        on: bool,
        editable: bool,
        pics: &Pictures,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let index = g.index;
        let name = g.name.clone();
        let none = flat(g);
        // No damage Path of Building can count: said once in words across both columns (a lone dash read like the −
        // buttons above it, the same words twice like a failed calculation); the row's hover says why.
        let (adds, color) = if none { (String::new(), theme::faint()) } else { percent(g.adds_dps) };
        let (adds_map, map_color) = if none { (String::new(), theme::faint()) } else { percent(g.adds_map) };
        let why = if none {
            vec![
                SharedString::from(tr!("Path of Building counts no boss or map DPS from {}.", g.name)),
                tr!("It can still help in a way the DPS doesn't show: area, chaining, more projectiles, speed of use, or a condition Path of Building can't tell.").into(),
            ]
        } else {
            vec![SharedString::from(tr!("Without it: boss DPS {}, map DPS {}", invert(g.adds_dps), invert(g.adds_map)))]
        };
        let remove = cx.listener(move |this, _: &ClickEvent, _, cx| {
            cx.stop_propagation();
            let label = tr!("{} taken out", name);
            this.state
                .update(cx, |s, cx| s.pob_skill_edit(Edit { edit: GemEdit::Remove { group, gem: index }, label }, cx));
        });
        div()
            .id(("pob-support", index as usize))
            .h(px(30.))
            .pl(px(10.))
            .pr(px(4.))
            .flex()
            .items_center()
            .gap(px(7.))
            .rounded(px(5.))
            .border_1()
            .border_color(rgb(if on { theme::accent() } else { theme::border() }))
            .bg(if on { rgba(theme::with_alpha(theme::accent(), 0.08)) } else { rgb(theme::panel_hi()) })
            .when(!g.enabled, |d| d.opacity(0.5))
            .when(editable, |d| {
                // Hover tints the row; only the support picked carries an outline.
                d.cursor_pointer().hover(|d| if on { d } else { d.bg(rgb(theme::raised())) }).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.pages.pob_skill_all = false;
                        this.state.update(cx, |s, cx| s.pob_skill_socket(group, index, cx));
                    },
                ))
            })
            .tooltip(tip(why))
            .child(gem_icon(&g.name, g.color.as_deref(), 22., pics))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .truncate()
                    .text_size(px(12.))
                    .text_color(rgb(theme::text()))
                    .child(g.name.clone()),
            )
            .when(g.lineage, |d| d.child(chip(tr!("Lineage"), theme::gold())))
            .when(!g.enabled, |d| d.child(chip(tr!("off"), theme::faint())))
            .when(none, |d| {
                d.child(
                    div()
                        .w(px(SUPPORT_COL * 2. + 7.))
                        .flex_none()
                        .flex()
                        .justify_center()
                        .text_size(px(11.))
                        .text_color(rgb(theme::faint()))
                        .child(tr!("not measured")),
                )
            })
            .when(!none, |d| {
                d.child(
                    div()
                        .w(px(SUPPORT_COL))
                        .flex_none()
                        .flex()
                        .justify_end()
                        .font_family(theme::FONT_MONO)
                        .text_size(px(12.))
                        .text_color(rgb(color))
                        .child(adds),
                )
                .child(
                    div()
                        .w(px(SUPPORT_COL))
                        .flex_none()
                        .flex()
                        .justify_end()
                        .font_family(theme::FONT_MONO)
                        .text_size(px(12.))
                        .text_color(rgb(map_color))
                        .child(adds_map),
                )
            })
            .when(editable, |d| {
                d.child(
                    div()
                        .id(("pob-support-out", index as usize))
                        .size(px(22.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(4.))
                        .text_size(px(11.))
                        .text_color(rgb(theme::faint()))
                        .cursor_pointer()
                        .hover(|d| d.bg(rgb(theme::raised())).text_color(rgb(theme::text())))
                        .child("✕")
                        .tooltip(tip(vec![tr!("Take it out").into()]))
                        .on_click(remove),
                )
            })
            .into_any_element()
    }

    /// The supports that could go in a socket, best first, with the one tried lit and a button to keep it.
    fn pob_choice_list(&mut self, v: ChoiceView, cx: &mut Context<Self>) -> Div {
        let ChoiceView { group, gem, current, skill, choices, ranking, trying, tried, filter, filter_input, pics } = v;
        let title = match &current {
            Some(c) => tr!("In place of {}", c),
            None => tr!("A new support for {}", skill),
        };
        let head = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .truncate()
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .child(div().w(px(170.)).child(filter_input));
        let mut out = div().flex().flex_col().gap(px(6.)).child(head);
        let list = match choices {
            None if ranking => return out.child(text(tr!("Path of Building is trying every support…"), theme::warn())),
            None => return out,
            Some(Err(e)) => return out.child(text(e, theme::danger())),
            Some(Ok(c)) => c,
        };
        out = out.child(small(
            tr!("Boss DPS with each, compared with now · click one to try it in the stats"),
            theme::faint(),
        ));
        let shown: Vec<&SupportChoice> = matching(&list, &filter).collect();
        let all = self.pages.pob_skill_all || !filter.is_empty();
        let total = shown.len();
        let mut rows = div().flex().flex_col().gap(px(2.));
        for c in shown.iter().take(rows_shown(all)) {
            let edit = Edit {
                edit: GemEdit::Support { group, gem, id: c.id.clone() },
                label: match &current {
                    Some(old) => tr!("{} in place of {}", c.name, old),
                    None => tr!("{} added to {}", c.name, skill),
                },
            };
            let lit = trying.as_ref() == Some(&edit);
            rows = rows.child(self.pob_choice_row(c, edit, lit, tried.clone().filter(|_| lit), pics, cx));
        }
        if shown.is_empty() {
            rows = rows.child(text(tr!("No support fits this skill."), theme::muted()));
        }
        out = out.child(rows);
        if !all && total > FIRST_CHOICES {
            out = out.child(link(
                "pob-supports-all",
                tr!("Show all {}", total),
                cx.listener(|this, _, _, cx| {
                    this.pages.pob_skill_all = true;
                    cx.notify();
                }),
            ));
        }
        out
    }

    fn pob_choice_row(
        &mut self,
        c: &SupportChoice,
        edit: Edit,
        lit: bool,
        tried: Option<Result<(), String>>,
        pics: &Pictures,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (change, color) = percent(c.change);
        let key = c.id.clone();
        let try_it = {
            let edit = edit.clone();
            cx.listener(move |this, _: &ClickEvent, _, cx| {
                let edit = edit.clone();
                this.state.update(cx, |s, cx| s.pob_skill_try(edit, cx));
            })
        };
        let keep = cx.listener(move |this, _: &ClickEvent, _, cx| {
            cx.stop_propagation();
            let edit = edit.clone();
            this.state.update(cx, |s, cx| s.pob_skill_edit(edit, cx));
        });
        div()
            .id(SharedString::from(format!("pob-choice-{key}")))
            .min_h(px(30.))
            .px(px(10.))
            .py(px(3.))
            .flex()
            .items_center()
            .gap(px(7.))
            .rounded(px(5.))
            .border_1()
            .border_color(rgb(if lit { theme::accent() } else { theme::border() }))
            .bg(if lit { rgba(theme::with_alpha(theme::accent(), 0.08)) } else { rgb(theme::panel_hi()) })
            .cursor_pointer()
            .hover(|d| d.border_color(rgb(if lit { theme::accent() } else { theme::muted() })))
            .on_click(try_it)
            .child(gem_icon(&c.name, c.color.as_deref(), 22., pics))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(div().truncate().text_size(px(12.)).text_color(rgb(theme::text())).child(c.name.clone()))
                    .when(c.lineage, |d| d.child(chip(tr!("Lineage"), theme::gold())))
                    .children(
                        c.elsewhere
                            .clone()
                            .map(|other| div().truncate().child(small(tr!("also in {}", other), theme::faint()))),
                    ),
            )
            .when(lit, |d| match &tried {
                None => d.child(small(tr!("Calculating…"), theme::warn())),
                Some(Err(e)) => d.child(small(e.clone(), theme::danger())),
                Some(Ok(())) => d.child(primary_button(("pob-choice-keep", 0usize), tr!("Use"), keep)),
            })
            .child(
                div()
                    .w(px(56.))
                    .flex_none()
                    .flex()
                    .justify_end()
                    .font_family(theme::FONT_MONO)
                    .text_size(px(12.))
                    .text_color(rgb(color))
                    .child(change),
            )
            .into_any_element()
    }

    /// The groups whose gems the Skills tab can show.
    fn pob_gems_menu(&mut self, summary: &Summary, cx: &mut Context<Self>) -> Div {
        let shown = self.state.read(cx).pob.skills.group.or(summary.main_group);
        let main = summary.main_group;
        let mut list = div().flex().flex_col().gap(px(1.));
        for g in summary.listed_groups() {
            let index = g.index;
            let note = (Some(index) == main).then(|| SharedString::from(tr!("main skill")));
            list = list.child(
                menu_row(
                    ("pob-gems-group", index as usize),
                    g.label.clone(),
                    note,
                    shown == Some(index),
                    cx.listener(move |this, _, _, cx| {
                        this.pob_close_menu(cx);
                        let pick = (Some(index) != main).then_some(index);
                        this.state.update(cx, |s, cx| s.pob_skill_group(pick, cx));
                    }),
                )
                .when(g.buff && shown != Some(index), |d| d.opacity(0.55)),
            );
        }
        self.pob_menu_box(300., cx).child(div().id("pob-gems-menu").max_h(px(440.)).overflow_y_scroll().child(list))
    }
}

/// What the list of supports for a socket shows.
struct ChoiceView<'a> {
    group: u32,
    gem: u32,
    /// The gem in the socket; none for a new one.
    current: Option<String>,
    /// The group's skill.
    skill: String,
    choices: Option<Result<SupportChoices, String>>,
    ranking: bool,
    trying: Option<Edit>,
    tried: Option<Result<(), String>>,
    filter: String,
    filter_input: AnyElement,
    pics: &'a Pictures,
}

/// What the main skill loses without a support that adds `adds` percent: "-23.1%".
fn invert(adds: Option<f64>) -> String {
    match adds {
        Some(a) if a.abs() >= 0.05 => format!("{:+.1}%", (1. / (1. + a / 100.) - 1.) * 100.),
        _ => "—".into(),
    }
}
