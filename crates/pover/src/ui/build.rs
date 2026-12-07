//! Build page: the player's Path of Building build, calculated by their own PoB. The main skill's average hit on
//! maps and its DPS against bosses, the defences, and what an item copied in game would change in each slot it
//! fits.

use gpui::prelude::FluentBuilder;
use gpui::{
    Context, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement,
    Styled, div, px, rgb, rgba,
};
use pover_core::item::ModKind;
use pover_core::pob::{
    self, BossKind, BuildSet, Compare, Selection, SlotCompare, StatChange, Stats, Summary, UpgradeFocus,
};
use pover_core::pob_account;
use pover_core::tr;
use pover_core::trade::{self, SellerStatus};

use crate::pob::account::Characters;
use crate::pob::upgrades::{Upgrade, UpgradePhase, Upgrades};
use crate::theme;
use crate::ui::item::rarity_color;
use crate::ui::main_window::MainWindow;
use crate::ui::widgets::{button, chip, choice, link, panel, primary_button, section_title, toggle};
use crate::win32::window::open_external;

/// Where to get Path of Building.
const POB_SITE: &str = "https://pathofbuilding.community/";

fn small(text: impl Into<SharedString>, color: u32) -> Div {
    div().text_size(px(11.)).text_color(rgb(color)).child(text.into())
}

fn text(text: impl Into<SharedString>, color: u32) -> Div {
    div().text_size(px(12.)).text_color(rgb(color)).child(text.into())
}

fn num(v: Option<f64>) -> String {
    v.map(pob::short_number).unwrap_or_else(|| "—".into())
}

pub(crate) fn boss_label(kind: BossKind) -> &'static str {
    match kind {
        BossKind::Boss => tr!("Map boss"),
        BossKind::Pinnacle => tr!("Pinnacle boss"),
        BossKind::Uber => tr!("Uber boss"),
    }
}

/// "+12.3%" in green, "-4.0%" in red, nothing when it doesn't move.
pub(crate) fn delta(before: Option<f64>, after: Option<f64>) -> Option<(String, u32)> {
    let pc = pob::change(before, after)?;
    if pc.abs() < 0.05 {
        return None;
    }
    Some((format!("{pc:+.1}%"), if pc > 0. { theme::GOOD } else { theme::DANGER }))
}

/// A number and what it is, with its change when comparing.
fn figure(label: impl Into<SharedString>, value: String, change: Option<(String, u32)>, big: bool) -> Div {
    div().flex().flex_col().gap(px(1.)).child(small(label, theme::FAINT)).child(
        div()
            .flex()
            .items_baseline()
            .gap(px(6.))
            .child(
                div()
                    .font_family(theme::FONT_MONO)
                    .text_size(px(if big { 20. } else { 13. }))
                    .font_weight(if big { FontWeight::BOLD } else { FontWeight::NORMAL })
                    .text_color(rgb(theme::TEXT))
                    .child(value),
            )
            .children(
                change.map(|(t, c)| div().font_family(theme::FONT_MONO).text_size(px(12.)).text_color(rgb(c)).child(t)),
            ),
    )
}

/// A context card: "Maps" with the average hit, "Pinnacle boss" with the DPS.
fn context_card(title: &str, note: String, main: Div, other: Div) -> Div {
    div()
        .flex_1()
        .min_w(px(0.))
        .p(px(10.))
        .rounded(px(6.))
        .border_1()
        .border_color(rgb(theme::BORDER))
        .bg(rgb(theme::PANEL_HI))
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(section_title(title.to_string()))
                .child(div().flex_1())
                .child(small(note, theme::FAINT)),
        )
        .child(div().flex().gap(px(18.)).items_start().child(main).child(other))
}

fn resist_color(v: Option<f64>) -> u32 {
    match v {
        Some(v) if v >= 75. => theme::TEXT,
        Some(v) if v >= 0. => theme::WARN,
        Some(_) => theme::DANGER,
        None => theme::FAINT,
    }
}

fn defence(label: &str, value: String, color: u32) -> Div {
    div()
        .min_w(px(78.))
        .flex()
        .flex_col()
        .child(small(label.to_string(), theme::FAINT))
        .child(div().font_family(theme::FONT_MONO).text_size(px(13.)).text_color(rgb(color)).child(value))
}

fn percent(v: Option<f64>) -> String {
    v.map(|v| format!("{}%", v.round() as i64)).unwrap_or_else(|| "—".into())
}

fn defences(s: &Stats) -> Div {
    let plain = |k: &str| num(s.get(k));
    let mut row = div().flex().flex_wrap().gap_x(px(14.)).gap_y(px(6.));
    row = row
        .child(defence(tr!("Life"), plain("Life"), 0xe05d5d))
        .child(defence(tr!("Energy shield"), plain("EnergyShield"), 0x8ea8ff))
        .child(defence(tr!("Mana"), plain("Mana"), 0x5b8def))
        .child(defence(tr!("Spirit"), plain("Spirit"), theme::TEXT))
        .child(defence(tr!("Effective HP"), plain("TotalEHP"), theme::TEXT))
        .child(defence(tr!("Armour"), plain("Armour"), theme::TEXT))
        .child(defence(tr!("Evasion"), plain("Evasion"), theme::TEXT));
    for (label, key) in [
        (tr!("Fire res."), "FireResist"),
        (tr!("Cold res."), "ColdResist"),
        (tr!("Lightning res."), "LightningResist"),
        (tr!("Chaos res."), "ChaosResist"),
    ] {
        row = row.child(defence(label, percent(s.get(key)), resist_color(s.get(key))));
    }
    row.when_some(s.get("EffectiveBlockChance").filter(|v| *v > 0.), |d, v| {
        d.child(defence(tr!("Block"), percent(Some(v)), theme::TEXT))
    })
}

/// What the skill's speed is counted in: attacks, casts, or uses.
pub(crate) fn speed_label(kind: Option<&str>) -> &'static str {
    match kind {
        Some("attack") => tr!("Attacks per second"),
        Some("spell") => tr!("Casts per second"),
        _ => tr!("Uses per second"),
    }
}

/// The main skill's speed and crits, and the movement speed.
fn offence(s: &Stats, speed_kind: Option<&str>) -> Div {
    const GOLD: u32 = 0xe0b25d;
    let crit = s.get("PreEffectiveCritChance").or(s.get("CritChance")).filter(|v| *v > 0.);
    // Lucky crits and the like: the chance that counts.
    let effective = s.get("CritChance").filter(|e| crit.is_some_and(|c| (e - c).abs() >= 0.05));
    div()
        .flex()
        .flex_wrap()
        .gap_x(px(14.))
        .gap_y(px(6.))
        .when_some(s.get("Speed").filter(|v| *v > 0.), |d, v| {
            d.child(defence(speed_label(speed_kind), format!("{v:.2}"), theme::TEXT))
        })
        .when_some(crit, |d, v| d.child(defence(tr!("Crit chance"), format!("{v:.1}%"), GOLD)))
        .when_some(effective, |d, v| d.child(defence(tr!("Effective crit"), format!("{v:.1}%"), GOLD)))
        .when_some(s.get("CritMultiplier").filter(|_| crit.is_some()), |d, v| {
            d.child(defence(tr!("Crit damage bonus"), format!("{:+}%", ((v - 1.) * 100.).round() as i64), GOLD))
        })
        .when_some(s.get("EffectiveMovementSpeedMod"), |d, v| {
            d.child(defence(tr!("Movement speed"), format!("{:+}%", ((v - 1.) * 100.).round() as i64), theme::TEXT))
        })
}

/// How to connect Path of Building, in three steps (each ticked once done when `ticks`): on the Build page until a
/// build is calculated, and in the price check while no build is set.
pub(crate) fn pob_steps(s: &crate::state::Pover, ticks: bool) -> Div {
    let done = [s.pob.install.is_some(), !s.pob.builds.is_empty(), s.pob.summary.is_some()];
    let steps = [
        tr!("Install Path of Building (PoE2) from pathofbuilding.community and open it once."),
        tr!("In it, make your build or import your character (Import/Export tab), and save it."),
        tr!("On Pover's Build page, pick that build: the most recent one is picked for you."),
    ];
    let mut list = div().flex().flex_col().gap(px(3.));
    for (i, step) in steps.into_iter().enumerate() {
        let ok = ticks && done[i];
        list = list.child(
            div()
                .flex()
                .items_start()
                .gap(px(6.))
                .child(
                    div()
                        .w(px(16.))
                        .flex_none()
                        .text_size(px(12.))
                        .text_color(rgb(if ok { theme::GOOD } else { theme::ACCENT }))
                        .child(if ok { "✓".to_string() } else { format!("{}.", i + 1) }),
                )
                .child(
                    div()
                        .flex_1()
                        .text_size(px(12.))
                        .text_color(rgb(if ok { theme::MUTED } else { theme::TEXT }))
                        .child(step),
                ),
        );
    }
    list.child(div().pt(px(2.)).text_size(px(12.)).text_color(rgb(theme::FAINT)).child(tr!(
        "Then price checks start with the lines your build uses, and an item copied with Ctrl+C shows what it would change. Path of Building runs hidden only while Pover needs it and stops when unused; without it, everything else works the same."
    )))
}

fn set_title(sets: &[BuildSet]) -> Option<&str> {
    sets.iter().find(|s| s.active).map(|s| s.title.as_str())
}

impl MainWindow {
    pub(crate) fn build_page(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let page = div().id("build-page").size_full().overflow_y_scroll().p(px(10.)).flex().flex_col().gap(px(8.));
        let s = self.state.read(cx);
        let p = &s.pob;
        let busy = p.busy;
        let version = p.install.as_ref().map(|i| i.version.clone());
        let header = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(div().text_size(px(15.)).font_weight(FontWeight::BOLD).child(tr!("Build")))
            .children(version.map(|v| chip(format!("Path of Building {v}"), theme::MUTED)))
            .when(busy, |d| d.child(chip(tr!("Calculating…"), theme::WARN)));
        let page = page.child(header);
        if p.install.is_none() {
            return page.child(self.pob_setup(cx)).into_any_element();
        }
        let page = page.child(self.pob_builds(cx));
        let s = self.state.read(cx);
        let page = page.children(s.pob.error.clone().map(|e| text(e, theme::DANGER)));
        let Some(summary) = s.pob.summary.clone() else {
            if !s.pob.busy && s.pob.build_name.is_none() {
                let steps = pob_steps(s, true);
                return page
                    .child(text(tr!("Pick one of your builds above, or load a build code."), theme::MUTED))
                    .child(panel().child(section_title(tr!("How to connect Path of Building"))).child(steps))
                    .into_any_element();
            }
            return page.into_any_element();
        };
        page.child(self.pob_numbers(&summary))
            .child(self.pob_compare_panel(cx))
            .child(self.pob_upgrades_panel(&summary, cx))
            .into_any_element()
    }

    /// No PoB found: where to get it, or which folder it's in.
    fn pob_setup(&mut self, cx: &mut Context<Self>) -> Div {
        let input = self.search_input("pob-dir", tr!("Path of Building's folder"), cx);
        let s = self.state.read(cx);
        let error = s.pob.install_error.clone();
        let steps = pob_steps(s, true);
        panel()
            .child(section_title(tr!("Path of Building")))
            .child(text(
                tr!(
                    "Pover calculates your build with your own Path of Building (PoE2): the hit damage of your main skill on maps, its DPS against bosses, and what an item would change. Install it, or tell Pover where it is."
                ),
                theme::MUTED,
            ))
            .children(error.map(|e| text(e, theme::WARN)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(div().flex_1().child(input))
                    .child(primary_button(
                        "pob-dir-use",
                        tr!("Use this folder"),
                        cx.listener(|this, _, _, cx| {
                            let dir = this.query("pob-dir", cx);
                            this.state.update(cx, |s, cx| s.pob_set_dir(&dir, cx));
                        }),
                    ))
                    .child(button(
                        "pob-dir-find",
                        tr!("Look again"),
                        cx.listener(|this, _, _, cx| {
                            this.set_query("pob-dir", "", cx);
                            this.state.update(cx, |s, cx| s.pob_set_dir("", cx));
                        }),
                    )),
            )
            .child(link("pob-site", tr!("Get Path of Building (PoE2)"), |_, _, _| open_external(POB_SITE)))
            .child(div().pt(px(6.)).text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(tr!("How to connect it")))
            .child(steps)
    }

    /// The build loaded, with a button to pick another.
    fn pob_current(&mut self, cx: &mut Context<Self>) -> Div {
        let s = self.state.read(cx);
        let name = s.pob.build_name.clone().unwrap_or_default();
        let file = s.config.pob.build.as_ref().and_then(|p| s.pob.builds.iter().find(|b| &b.path == p));
        let who = match &s.pob.summary {
            Some(x) => [x.ascendancy.clone().or(x.class.clone()), x.level.map(|l| tr!("level {}", l))],
            None => [
                file.and_then(|b| b.ascendancy.clone().or(b.class.clone())),
                file.and_then(|b| b.level).map(|l| tr!("level {}", l)),
            ],
        }
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
        let from_file = s.config.pob.build.is_some();
        let linked = s.pob.character_hash.is_some();
        let updating = s.pob.characters.importing.is_some();
        let status = character_status(&s.pob.characters);
        panel().child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(div().text_size(px(14.)).font_weight(FontWeight::BOLD).child(name))
                .child(text(who, theme::MUTED))
                .child(div().flex_1())
                .when(linked, |d| {
                    d.child(primary_button(
                        "pob-update-character",
                        if updating { tr!("Importing…") } else { tr!("Update from character") },
                        cx.listener(|this, _, _, cx| this.state.update(cx, |s, cx| s.pob_update_character(cx))),
                    ))
                })
                .when(from_file, |d| {
                    d.child(button(
                        "pob-reload",
                        tr!("Reload"),
                        cx.listener(|this, _, _, cx| {
                            this.state.update(cx, |s, cx| {
                                if let Some(path) = s.config.pob.build.clone() {
                                    s.pob_load_file(path, cx);
                                }
                            })
                        }),
                    ))
                })
                .child(button(
                    "pob-change",
                    tr!("Change build"),
                    cx.listener(|this, _, _, cx| {
                        this.pages.pob_pick_open = true;
                        this.state.update(cx, |s, _| s.pob_list_builds());
                        cx.notify();
                    }),
                )),
        )
        .children(status)
        .when(from_file, |d| {
            d.child(small(
                if linked {
                    tr!(
                        "Update from character imports your character's latest gear, skills and passive tree from pathofexile.com, as Path of Building's import does, and saves the build for Path of Building too. Pover also loads the build again whenever Path of Building saves it."
                    )
                } else {
                    tr!(
                        "Pover loads this build again whenever Path of Building saves it. To keep it up to date with a character, import the character (Change build › Your characters)."
                    )
                },
                theme::FAINT,
            ))
        })
    }

    /// The account's characters (with PoB's sign-in), each imported into its own build.
    fn pob_characters_view(&mut self, cx: &mut Context<Self>) -> Div {
        let s = self.state.read(cx);
        let c = &s.pob.characters;
        let list = c.list.clone();
        let listing = c.listing;
        let importing = c.importing.clone();
        let status = character_status(c);
        let linked = s.pob.character_hash.clone();
        let mut rows = div().flex().flex_col().gap(px(2.));
        for (i, ch) in list.iter().flatten().enumerate() {
            let what = [
                Some(ch.class.clone()).filter(|c| !c.is_empty()),
                ch.level.map(|l| tr!("level {}", l)),
                ch.league.clone(),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
            let this_build = linked.as_deref() == Some(pob_account::character_hash(&ch.name).as_str());
            let busy_here = importing.as_deref() == Some(ch.name.as_str());
            let name = ch.name.clone();
            rows = rows.child(
                div()
                    .id(("pob-character", i))
                    .h(px(26.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .rounded(px(3.))
                    .cursor_pointer()
                    .border_1()
                    .border_color(rgb(theme::BORDER))
                    .hover(|d| d.bg(rgb(theme::PANEL_HI)))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .text_size(px(12.))
                            .text_color(rgb(theme::TEXT))
                            .truncate()
                            .child(ch.name.clone()),
                    )
                    .when(this_build, |d| d.child(chip(tr!("this build"), theme::ACCENT)))
                    .child(small(what, theme::MUTED))
                    .child(small(if busy_here { tr!("Importing…") } else { tr!("Import") }, theme::ACCENT_HI))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let name = name.clone();
                        this.state.update(cx, |s, cx| s.pob_import_character(name, cx));
                    })),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .pt(px(6.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(section_title(tr!("Your characters")))
                    .child(div().flex_1())
                    .child(button(
                        "pob-characters",
                        if listing {
                            tr!("Listing…")
                        } else if list.is_some() {
                            tr!("List again")
                        } else {
                            tr!("List my characters")
                        },
                        cx.listener(move |this, _, _, cx| {
                            this.state.update(cx, |s, cx| s.pob_characters(true, cx));
                        }),
                    )),
            )
            .child(small(
                tr!(
                    "Imports a character from pathofexile.com into its own build, as Path of Building's import does (with Path of Building's sign-in), and saves it in Path of Building's builds."
                ),
                theme::FAINT,
            ))
            .child(rows)
            .children(status)
    }

    /// The player's builds, and a box for a build code.
    fn pob_builds(&mut self, cx: &mut Context<Self>) -> Div {
        if self.state.read(cx).pob.build_name.is_some() && !self.pages.pob_pick_open {
            return self.pob_current(cx);
        }
        let filter_input = self.search_input("pob-builds", tr!("Filter builds…"), cx);
        let code_input = self.search_input("pob-code", tr!("Paste a build code (Import/Export Build › Generate)"), cx);
        let filter = self.query("pob-builds", cx).to_lowercase();
        let characters = self.pob_characters_view(cx);
        let s = self.state.read(cx);
        let current = s.config.pob.build.clone();
        let builds = s.pob.builds.clone();
        let busy = s.pob.busy;
        let loaded = s.pob.build_name.is_some();
        let mut list = div().flex().flex_col().gap(px(2.));
        let shown: Vec<_> = builds
            .iter()
            .enumerate()
            .filter(|(_, b)| {
                filter.is_empty()
                    || b.name.to_lowercase().contains(&filter)
                    || b.folder.to_lowercase().contains(&filter)
            })
            .take(40)
            .collect();
        for (i, b) in &shown {
            let on = current.as_ref() == Some(&b.path);
            let what = [b.ascendancy.clone().or(b.class.clone()), b.level.map(|l| tr!("level {}", l))]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" · ");
            let path = b.path.clone();
            list = list.child(
                div()
                    .id(("pob-build", *i))
                    .h(px(26.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .rounded(px(3.))
                    .cursor_pointer()
                    .border_1()
                    .border_color(rgb(if on { theme::ACCENT } else { theme::BORDER }))
                    .when(on, |d| d.bg(rgba(theme::with_alpha(theme::ACCENT, 0.10))))
                    .hover(|d| d.bg(rgb(theme::PANEL_HI)))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .text_size(px(12.))
                            .text_color(rgb(if on { theme::ACCENT_HI } else { theme::TEXT }))
                            .truncate()
                            .child(b.name.clone()),
                    )
                    .when(!b.folder.is_empty(), |d| d.child(small(b.folder.clone(), theme::FAINT)))
                    .child(small(what, theme::MUTED))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let path = path.clone();
                        this.pages.pob_pick_open = false;
                        this.state.update(cx, |s, cx| s.pob_load_file(path, cx));
                    })),
            );
        }
        let dir = s.pob.builds_dir.as_ref().map(|d| d.display().to_string()).unwrap_or_default();
        panel()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(section_title(tr!("Your builds")))
                    .child(div().flex_1())
                    .when(loaded, |d| {
                        d.child(button(
                            "pob-pick-close",
                            tr!("Close"),
                            cx.listener(|this, _, _, cx| {
                                this.pages.pob_pick_open = false;
                                cx.notify();
                            }),
                        ))
                    })
                    .child(button(
                        "pob-rescan",
                        tr!("Look again"),
                        cx.listener(|this, _, _, cx| this.state.update(cx, |s, cx| s.pob_find(cx))),
                    )),
            )
            .when(builds.is_empty(), |d| {
                d.child(text(tr!("No build saved by Path of Building in {}", dir), theme::MUTED))
            })
            .when(builds.len() > 8, |d| d.child(filter_input))
            .child(list)
            .child(div().flex().items_center().gap(px(6.)).child(div().flex_1().child(code_input)).child(button(
                "pob-code-load",
                tr!("Load code"),
                cx.listener(move |this, _, _, cx| {
                    if busy {
                        return;
                    }
                    let code = this.query("pob-code", cx);
                    if code.trim().is_empty() {
                        return;
                    }
                    this.set_query("pob-code", "", cx);
                    this.pages.pob_pick_open = false;
                    this.state.update(cx, |s, cx| s.pob_load_code(&code, cx));
                }),
            )))
            .child(characters)
    }

    /// The build's numbers, and what to calculate them for.
    fn pob_numbers(&self, summary: &Summary) -> Div {
        let st = self.state.clone();
        let pick = move |sel: Selection| {
            let st = st.clone();
            move |_: &gpui::ClickEvent, _: &mut gpui::Window, cx: &mut gpui::App| {
                let sel = sel.clone();
                st.update(cx, |s, cx| s.pob_select(sel, cx));
            }
        };
        // The main skill: every group with an active skill, in PoB's order, the one picked lit. Then the skills of
        // that group when it has more than one (a support can add one).
        let mut skills = div().flex().flex_wrap().items_center().gap(px(4.));
        let groups: Vec<_> = summary.groups.iter().filter(|g| g.enabled).collect();
        if groups.is_empty() {
            skills = skills.child(
                div()
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(theme::ACCENT_HI))
                    .child(summary.main_skill.clone().unwrap_or_else(|| "—".into())),
            );
        }
        for g in groups {
            skills = skills.child(choice(
                ("pob-group", g.index as usize),
                g.label.clone(),
                summary.main_group == Some(g.index),
                pick(Selection { group: Some(g.index), ..Default::default() }),
            ));
        }
        let sub = summary.groups.iter().find(|g| summary.main_group == Some(g.index)).filter(|g| g.skills.len() > 1);
        let sub = sub.map(|g| {
            let mut row = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(4.))
                .child(small(tr!("Skills in this group"), theme::FAINT).pr(px(2.)));
            for (i, name) in g.skills.iter().enumerate() {
                let n = i as u32 + 1;
                row = row.child(choice(
                    ("pob-skill", i),
                    name.clone(),
                    g.active == n,
                    pick(Selection { group: Some(g.index), skill: Some(n), ..Default::default() }),
                ));
            }
            row
        });

        // Loadouts when the build has them; else its trees, item sets and skill sets when there is more than one.
        let mut sets = div().flex().flex_col().gap(px(4.));
        let set_row = |label: &str, chips: Vec<gpui::Stateful<Div>>| {
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(div().w(px(70.)).flex_none().child(small(label.to_string(), theme::FAINT)))
                .child(div().flex_1().flex().flex_wrap().gap(px(4.)).children(chips))
        };
        if summary.loadouts.len() > 1 {
            // A loadout is named after its tree, or links its sets with a tag in braces ("Mapping {1}").
            let active = set_title(&summary.specs).unwrap_or_default().to_string();
            let is_active = |l: &str| match (l.find('{'), l.rfind('}')) {
                (Some(a), Some(b)) if a < b => active.contains(&l[a..=b]),
                _ => l == active,
            };
            let chips = summary
                .loadouts
                .iter()
                .enumerate()
                .map(|(i, l)| {
                    choice(
                        ("pob-loadout", i),
                        l.clone(),
                        is_active(l),
                        pick(Selection { loadout: Some(l.clone()), ..Default::default() }),
                    )
                })
                .collect();
            sets = sets.child(set_row(tr!("Loadout"), chips));
        } else {
            type Make = fn(u32) -> Selection;
            let rows: [(&'static str, &str, &Vec<BuildSet>, Make); 3] = [
                ("pob-spec", tr!("Tree"), &summary.specs, |id| Selection { spec: Some(id), ..Default::default() }),
                ("pob-items", tr!("Items"), &summary.item_sets, |id| Selection {
                    item_set: Some(id),
                    ..Default::default()
                }),
                ("pob-skillset", tr!("Skills"), &summary.skill_sets, |id| Selection {
                    skill_set: Some(id),
                    ..Default::default()
                }),
            ];
            for (id, label, list, make) in rows {
                if list.len() < 2 {
                    continue;
                }
                let chips = list
                    .iter()
                    .map(|set| choice((id, set.id as usize), set.title.clone(), set.active, pick(make(set.id))))
                    .collect();
                sets = sets.child(set_row(label, chips));
            }
        }
        // Builds that swap weapons: which set the numbers are for.
        if summary.weapon_sets {
            let on = summary.weapon_set.unwrap_or(1);
            let chips = [(1u8, "I"), (2, "II")]
                .into_iter()
                .map(|(n, label)| {
                    choice(
                        ("pob-weapon-set", n as usize),
                        label,
                        on == n,
                        pick(Selection { weapon_set: Some(n), ..Default::default() }),
                    )
                })
                .collect();
            sets = sets.child(set_row(tr!("Weapon set"), chips));
        }
        let bosses = BossKind::ALL.iter().map(|&k| {
            choice(
                ("pob-boss", k as usize),
                boss_label(k),
                summary.boss_kind == k,
                pick(Selection { boss: Some(k), ..Default::default() }),
            )
        });

        let map = context_card(
            tr!("Maps"),
            tr!("normal monsters").to_string(),
            figure(tr!("Average hit"), num(summary.map.hit()), None, true),
            figure(tr!("DPS"), num(summary.map.dps()), None, false),
        );
        let boss = context_card(
            boss_label(summary.boss_kind),
            String::new(),
            figure(tr!("DPS"), num(summary.boss.dps()), None, true),
            figure(tr!("Average hit"), num(summary.boss.hit()), None, false),
        );
        panel()
            .child(section_title(tr!("Main skill")))
            .child(skills)
            .children(sub)
            .child(sets)
            .child(div().flex().items_center().gap(px(4.)).child(small(tr!("Bosses:"), theme::FAINT)).children(bosses))
            .child(div().flex().gap(px(8.)).child(map).child(boss))
            .child(offence(&summary.boss, summary.speed_kind.as_deref()))
            .child(defences(&summary.boss))
            .child(small(
                tr!("Calculated by Path of Building with your build's own configuration; only the enemy changes."),
                theme::FAINT,
            ))
    }

    /// Compares the item copied in game with the build, in each slot it fits.
    fn pob_compare_panel(&mut self, cx: &mut Context<Self>) -> Div {
        let s = self.state.read(cx);
        let comparing = s.pob.comparing;
        let result = s.pob.compare.clone();
        let boss_kind = s.pob.summary.as_ref().map(|x| x.boss_kind).unwrap_or_default();
        let popup = !s.config.pob.no_popup;
        let open = self.pages.pob_changes.clone();
        let mut out = panel()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(section_title(tr!("Compare an item")))
                    .child(div().flex_1())
                    .when(comparing, |d| d.child(chip(tr!("Calculating…"), theme::WARN)))
                    .child(primary_button(
                        "pob-compare",
                        tr!("Compare copied item"),
                        cx.listener(|this, _, _, cx| this.state.update(cx, |s, cx| s.pob_compare_clipboard(cx))),
                    )),
            )
            .child(text(
                tr!("Hover an item in game and press Ctrl+C, then compare: Path of Building puts it in each slot it fits."),
                theme::MUTED,
            ))
            .child(toggle(
                "pob-popup",
                tr!("Also show it in the item popup, for every piece of equipment copied in game"),
                popup,
                cx.listener(|this, _, _, cx| {
                    this.state.update(cx, |s, cx| {
                        s.config.pob.no_popup = !s.config.pob.no_popup;
                        s.config_changed(cx);
                    })
                }),
            ));
        match result {
            None => {}
            Some(Err(e)) => out = out.child(text(e, theme::WARN)),
            Some(Ok(c)) => out = out.child(compare_view(&c, boss_kind, open, cx)),
        }
        out
    }
}

impl MainWindow {
    /// Upgrades on trade for a slot: the mods searched, then each item listed with what it would change.
    fn pob_upgrades_panel(&mut self, summary: &Summary, cx: &mut Context<Self>) -> Div {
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
        // The item shown: the one clicked last in the inventory, else the slot searched.
        let searched = self.state.read(cx).pob.upgrades.slot.clone();
        let shown_slot = self.pages.pob_item.clone().or(searched);
        let inventory = self.pob_inventory(summary, shown_slot.as_deref(), cx);
        let s = self.state.read(cx);
        let u = &s.pob.upgrades;
        let divine = s.config.pob.upgrade_divine;
        let shown = shown_slot.as_deref().and_then(|slot| summary.worn.iter().find(|w| w.slot == slot));
        // The slot searched, when it is the item shown.
        let picked = shown
            .and_then(|w| summary.gear.iter().find(|g| g.slot == w.slot))
            .filter(|g| u.slot.as_deref() == Some(g.slot.as_str()));
        let st = self.state.clone();
        let busy = matches!(u.phase, UpgradePhase::Weighing | UpgradePhase::Searching | UpgradePhase::Comparing);
        let currency = |id: &'static str, label: &'static str, on: bool| {
            let st = st.clone();
            choice(id, label, on, move |_, _, cx| {
                st.update(cx, |s, cx| {
                    s.config.pob.upgrade_divine = id == "pob-up-div";
                    s.config_changed(cx);
                })
            })
        };
        let search_row = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(small(tr!("Max price"), theme::FAINT))
            .child(div().w(px(70.)).child(max_input))
            .child(currency("pob-up-ex", "Exalted", !divine))
            .child(currency("pob-up-div", "Divine", divine))
            .child(div().flex_1())
            .when_some(picked, |d, _| {
                d.child(primary_button(
                    "pob-up-search",
                    if u.search.is_some() { tr!("Search again") } else { tr!("Search") },
                    cx.listener(move |this, _, _, cx| {
                        if busy {
                            return;
                        }
                        this.pages.pob_upgrade_open = None;
                        this.state.update(cx, |s, cx| s.pob_upgrade_search(cx));
                    }),
                ))
            });

        // What an upgrade of this slot should improve: kept for the slot (the first weapon set's for its speed, the
        // second's for its damage).
        let focus = u.focus;
        let speed_kind = summary.speed_kind.clone();
        let mut focus_row =
            div().flex().flex_wrap().items_center().gap(px(4.)).child(small(tr!("Look for"), theme::FAINT).pr(px(2.)));
        for f in UpgradeFocus::ALL {
            let st = st.clone();
            focus_row = focus_row.child(choice(
                ("pob-up-focus", f as usize),
                focus_label(f, speed_kind.as_deref()),
                focus == f,
                move |_, _, cx| {
                    if !busy {
                        st.update(cx, |s, cx| s.pob_upgrade_focus(f, cx));
                    }
                },
            ));
        }

        // Beside the inventory: the item shown, then the search for its slot (or why there is none).
        let side = div().flex_1().min_w(px(280.)).flex().flex_col().gap(px(8.));
        let side = match shown {
            Some(w) => side
                .child(
                    div()
                        .p(px(10.))
                        .rounded(px(4.))
                        .border_1()
                        .border_color(rgb(theme::BORDER))
                        .bg(rgb(theme::PANEL_HI))
                        .child(crate::ui::inventory::item_card(w)),
                )
                .children(picked.map(|_| focus_row))
                .child(if picked.is_some() {
                    search_row
                } else {
                    small(
                        tr!("Pover searches upgrades for the equipment in use and for jewels that aren't unique."),
                        theme::FAINT,
                    )
                }),
            None => side.child(text(tr!("Click an item to see its mods and search upgrades for it."), theme::MUTED)),
        };

        let mut out = panel()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(section_title(tr!("Equipment and upgrades")))
                    .child(div().flex_1())
                    .children(upgrade_status(u)),
            )
            .child(text(
                tr!(
                    "Click an item to search the trade site for upgrades: Path of Building weighs every mod the slot can roll for your build, the trade site finds items with several of the mods that help the most, and Path of Building compares each with what you wear."
                ),
                theme::MUTED,
            ));
        if summary.worn.is_empty() {
            return out.child(text(tr!("Your build wears nothing."), theme::MUTED));
        }
        out = out.child(div().flex().flex_wrap().items_start().gap(px(16.)).child(inventory).child(side));
        if picked.is_none() {
            return out;
        }
        match &u.phase {
            UpgradePhase::Failed(e) => out = out.child(text(e.clone(), theme::WARN)),
            UpgradePhase::Private => out = out.child(text(
                tr!("The trade site searches a private league only for its members: open the search there, signed in."),
                theme::MUTED,
            )),
            _ => {}
        }
        if let Some(w) = u.weights.as_ref().filter(|w| u.slot.as_deref() == Some(w.slot.as_str()) && u.count > 0) {
            let g = w.groups(u.count);
            let group = |label: String, mods: &[&pob::ModWeight]| {
                div().flex().flex_col().gap(px(3.)).child(small(label, theme::FAINT)).child(
                    div().flex().flex_wrap().gap(px(4.)).children(
                        mods.iter()
                            .map(|m| chip(format!("{} ≥ {}", m.text, trade::format_number(m.value)), theme::MUTED)),
                    ),
                )
            };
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
        }
        let page = s.pob_upgrade_page();
        let found = u.search.as_ref().map(|r| r.total);
        if found.is_some() || page.is_some() {
            out = out.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .children(found.map(|n| small(tr!("{} found on trade", n), theme::MUTED)))
                    .child(div().flex_1())
                    .children(page.map(|url| {
                        link("pob-up-site", tr!("Open on the trade site"), move |_, _, _| open_external(&url))
                    })),
            );
        }
        let boss_kind = summary.boss_kind;
        let open = self.pages.pob_upgrade_open.clone();
        let changes = self.pages.pob_changes.clone();
        let ranked: Vec<Upgrade> = u.ranked().into_iter().cloned().collect();
        let more = u.more_to_fetch() && !u.fetching;
        let none_better = u.none_better();
        let mut list = div().flex().flex_col().gap(px(2.));
        for (i, up) in ranked.iter().enumerate() {
            let shown = open.as_deref() == Some(up.listing.id.as_str());
            list = list.child(upgrade_row(i, up, focus, shown, cx));
            if shown {
                list = list.child(upgrade_detail(i, up, boss_kind, changes.clone(), cx));
            }
        }
        out = out.child(list);
        if none_better {
            out = out.child(text(
                tr!("None of these beats what you wear: raise the top price, or search again later."),
                theme::MUTED,
            ));
        }
        if more {
            out = out.child(link(
                "pob-up-more",
                tr!("Show {} more", trade::FETCH_PAGE),
                cx.listener(|this, _, _, cx| this.state.update(cx, |s, cx| s.pob_upgrade_fetch(cx))),
            ));
        }
        out
    }
}

/// Where the search is at.
fn upgrade_status(u: &Upgrades) -> Option<Div> {
    if u.waiting {
        return Some(chip(tr!("Calculating…"), theme::WARN));
    }
    Some(match &u.phase {
        UpgradePhase::Weighing => chip(tr!("Weighing the mods…"), theme::WARN),
        UpgradePhase::Searching => chip(tr!("Searching…"), theme::WARN),
        UpgradePhase::Comparing => {
            let done = u.listings.len() - u.pending();
            chip(tr!("Comparing {} of {}…", done, u.listings.len()), theme::WARN)
        }
        UpgradePhase::Done if u.listings.is_empty() => chip(tr!("Nothing found"), theme::MUTED),
        _ => return None,
    })
}

/// The change of a stat in the slot, as "+12.3%" in color.
fn upgrade_delta(label: impl Into<SharedString>, change: Option<(String, u32)>) -> Div {
    let (value, color) = change.unwrap_or_else(|| ("0%".into(), theme::FAINT));
    div()
        .w(px(92.))
        .flex_none()
        .flex()
        .flex_col()
        .child(small(label, theme::FAINT))
        .child(div().font_family(theme::FONT_MONO).text_size(px(12.)).text_color(rgb(color)).child(value))
}

/// What an upgrade should improve, as the chips name it.
fn focus_label(f: UpgradeFocus, speed_kind: Option<&str>) -> &'static str {
    match f {
        UpgradeFocus::Balanced => tr!("Damage and defence"),
        UpgradeFocus::Damage => tr!("Damage"),
        UpgradeFocus::Speed => match speed_kind {
            Some("attack") => tr!("Attack speed"),
            Some("spell") => tr!("Cast speed"),
            _ => tr!("Speed"),
        },
        UpgradeFocus::Crit => tr!("Crit"),
        UpgradeFocus::Defence => tr!("Defence"),
    }
}

fn upgrade_row(
    i: usize,
    up: &Upgrade,
    focus: UpgradeFocus,
    shown: bool,
    cx: &mut Context<MainWindow>,
) -> gpui::Stateful<Div> {
    let l = &up.listing;
    let price = l
        .price
        .as_ref()
        .map(|p| format!("{} {}", trade::format_number(p.amount), trade::currency_short(&p.currency)))
        .unwrap_or_else(|| tr!("no price").into());
    let name_color = rarity_color(&l.item.rarity);
    let id = l.id.clone();
    let mut row = div()
        .id(("pob-up", i))
        .px(px(6.))
        .py(px(4.))
        .flex()
        .items_center()
        .gap(px(8.))
        .rounded(px(3.))
        .cursor_pointer()
        .border_1()
        .border_color(rgb(if shown { theme::ACCENT } else { theme::BORDER }))
        .when(shown, |d| d.bg(rgba(theme::with_alpha(theme::ACCENT, 0.10))))
        .hover(|d| d.bg(rgb(theme::PANEL_HI)))
        .child(
            div()
                .w(px(70.))
                .flex_none()
                .font_family(theme::FONT_MONO)
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(theme::GOLD))
                .child(price),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .flex()
                .flex_col()
                .child(div().truncate().text_size(px(12.)).text_color(rgb(name_color)).child(l.item.name.clone()))
                .child(div().truncate().child(small(l.item.base.clone(), theme::MUTED))),
        );
    row = match &up.compare {
        None => row.child(small(tr!("Comparing…"), theme::FAINT)),
        Some(Err(e)) => row.child(div().max_w(px(200.)).truncate().child(small(e.clone(), theme::WARN))),
        Some(Ok(c)) => match c.slots.first() {
            None => row.child(small(tr!("Your build can't use this item."), theme::WARN)),
            Some(s) => {
                let boss = |k: &str| delta(s.boss.before.get(k), s.boss.after.get(k));
                let dps = upgrade_delta(tr!("Boss DPS"), delta(s.boss.before.dps(), s.boss.after.dps()));
                let ehp = upgrade_delta(tr!("Effective HP"), boss("TotalEHP"));
                // The change looked for first, then the boss DPS and the effective HP.
                match focus {
                    UpgradeFocus::Speed => row.child(upgrade_delta(tr!("Speed"), boss("Speed"))).child(dps).child(ehp),
                    UpgradeFocus::Crit => row
                        .child(upgrade_delta(tr!("Crit chance"), boss("CritChance")))
                        .child(upgrade_delta(tr!("Crit damage bonus"), boss("CritMultiplier")))
                        .child(dps),
                    _ => row
                        .child(upgrade_delta(tr!("Map hit"), delta(s.map.before.hit(), s.map.after.hit())))
                        .child(dps)
                        .child(ehp),
                }
            }
        },
    };
    row.on_click(cx.listener(move |this, _, _, cx| {
        this.pages.pob_upgrade_open =
            if this.pages.pob_upgrade_open.as_deref() == Some(id.as_str()) { None } else { Some(id.clone()) };
        cx.notify();
    }))
}

/// An upgrade opened: the item's mods, what it changes, and how to buy it.
fn upgrade_detail(
    i: usize,
    up: &Upgrade,
    boss: BossKind,
    changes: Option<String>,
    cx: &mut Context<MainWindow>,
) -> Div {
    let l = &up.listing;
    let mut lines = div().flex().flex_col().gap(px(1.));
    for line in &l.item.lines {
        let color = match line.kind {
            ModKind::Implicit | ModKind::Enchant | ModKind::Rune => theme::MUTED,
            _ => theme::TEXT,
        };
        lines = lines.child(div().text_size(px(12.)).text_color(rgb(color)).child(line.text.clone()));
    }
    let mut out =
        div().ml(px(12.)).p(px(8.)).rounded(px(4.)).bg(rgb(theme::PANEL_HI)).flex().flex_col().gap(px(8.)).child(lines);
    if let Some(Ok(c)) = &up.compare
        && let Some(slot) = c.slots.first()
    {
        // Its own key for "all changes", apart from the compared item's.
        let key = format!("up:{}", l.id);
        let mut slot = slot.clone();
        slot.slot = key.clone();
        out = out.child(slot_view(1000 + i, &slot, boss, false, changes.as_deref() == Some(key.as_str()), cx));
    }
    let buy = if l.instant {
        Some(small(tr!("Instant buyout: buy it on the trade site."), theme::MUTED))
    } else {
        l.whisper.clone().filter(|_| l.status != SellerStatus::Offline).map(|w| {
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(button(("pob-up-whisper", i), tr!("Copy whisper"), move |_, _, _| {
                    crate::win32::clipboard::write_text(&w);
                }))
                .child(small(tr!("then paste it in the game's chat"), theme::FAINT))
        })
    };
    out.children(buy)
}

impl MainWindow {
    /// Debug demo: "build" loads the most recent build, "build-compare" also compares a ring with it,
    /// "build-missing" points Pover at a folder without PoB, "build-upgrades" picks the first ring for upgrades
    /// ("build-upgrades-weapon" the first weapon) and "build-upgrades-search" also searches them on trade (one real
    /// search). "build-characters" shows made-up
    /// characters; "build-update-character" updates the build from its character (pathofexile.com, with PoB's
    /// sign-in, and saves the build: point POVER_DEMO_BUILD at a copy).
    #[cfg(debug_assertions)]
    pub(crate) fn build_demo(&mut self, page: &str, cx: &mut Context<Self>) {
        self.state.update(cx, |s, cx| {
            if page == "build-missing" {
                s.config.pob.dir = Some(std::env::temp_dir());
            }
            s.pob_open(cx);
            // POVER_DEMO_BUILD=<file> loads that build instead of the most recent one.
            if let Some(file) = std::env::var_os("POVER_DEMO_BUILD") {
                s.pob_load_file(file.into(), cx);
            } else if s.pob.summary.is_none()
                && !s.pob.busy
                && let Some(b) = s.pob.builds.first()
            {
                s.pob_load_file(b.path.clone(), cx);
            }
            if page == "build-compare" {
                s.pob_compare_text(DEMO_RING.to_string(), cx);
            }
            if page == "build-update-character" {
                s.pob_update_character(cx);
            }
            if page == "build-characters" {
                // Made-up characters: the list as pathofexile.com gives it, with PoB's class names.
                s.pob.characters.list = Some(
                    [
                        ("Demo_Mapper", "Infernalist", 92, "Standard"),
                        ("Demo_Second", "Gemling Legionnaire", 71, "Rise of the Abyssal"),
                        ("Demo_Fresh", "Monk", 12, "Rise of the Abyssal"),
                    ]
                    .into_iter()
                    .map(|(name, class, level, league)| pover_core::pob_account::Character {
                        name: name.into(),
                        class: class.into(),
                        level: Some(level),
                        league: Some(league.into()),
                    })
                    .collect(),
                );
                s.pob.characters.saved = Some(("Demo_Mapper".into(), true));
            }
            if page.starts_with("build-upgrades") {
                let slot = if page == "build-upgrades-weapon" { "Weapon 1" } else { "Ring 1" };
                s.pob_upgrade_slot(slot.into(), cx);
                if page == "build-upgrades-search" {
                    s.pob_upgrade_search(cx);
                }
                if page == "build-upgrades-open" {
                    s.pob_upgrade_demo(DEMO_LISTING, cx);
                }
            }
        });
        if page == "build-upgrades-open" {
            self.pages.pob_upgrade_open = Some("demo".into());
        }
        if page == "build-characters" {
            self.pages.pob_pick_open = true;
        }
    }
}

/// A listing of the demo ring, as the trade site's fetch answers it (made up).
#[cfg(debug_assertions)]
const DEMO_LISTING: &str = r#"{"result":[{"id":"demo","listing":{"indexed":"2026-12-01T10:00:00Z",
"price":{"type":"~price","amount":3,"currency":"divine"},"whisper":"@Demo Hi, I would like to buy your Demo Loop",
"account":{"name":"Demo","online":{"league":"Standard"},"lastCharacterName":"Demo"}},
"item":{"rarity":"Rare","name":"Demo Loop","typeLine":"Ruby Ring","baseType":"Ruby Ring","ilvl":80,
"requirements":[{"name":"Level","values":[["50",0]]}],
"implicitMods":["+25% to [Fire|Fire] Resistance"],
"explicitMods":["+80 to maximum [Life|Life]","+40% to [Cold|Cold] Resistance","+35% to [Lightning|Lightning] Resistance",
"Adds 10 to 20 [Physical|Physical] Damage to Attacks","+30% to [Critical|Critical] Damage Bonus"]}}]}"#;

#[cfg(debug_assertions)]
const DEMO_RING: &str = "Item Class: Rings
Rarity: Rare
Demo Loop
Ruby Ring
--------
Requires: Level 50
--------
Item Level: 80
--------
+25% to Fire Resistance (implicit)
--------
+80 to maximum Life
+40% to Cold Resistance
+35% to Lightning Resistance
Adds 10 to 20 Physical Damage to Attacks
+30% to Critical Damage Bonus
";

/// Where an import of the account's characters is at.
fn character_status(c: &Characters) -> Vec<Div> {
    let mut out = Vec::new();
    if let Some(name) = &c.importing {
        out.push(text(
            if name.is_empty() {
                tr!("Importing your character from pathofexile.com…").to_string()
            } else {
                tr!("Importing {} from pathofexile.com…", name)
            },
            theme::WARN,
        ));
    }
    if let Some(e) = &c.error {
        out.push(text(e.clone(), theme::DANGER));
    }
    if let Some((file, pob_open)) = &c.saved {
        out.push(text(tr!("Imported and saved in Path of Building's builds as {}", file), theme::GOOD));
        if *pob_open {
            out.push(text(
                tr!(
                    "Path of Building is open: open the build again there before saving it, or it saves its old copy over the import"
                ),
                theme::WARN,
            ));
        }
    }
    out
}

fn pob_rarity(rarity: &str) -> &'static str {
    match rarity {
        "MAGIC" => "Magic",
        "RARE" => "Rare",
        "UNIQUE" | "RELIC" => "Unique",
        _ => "Normal",
    }
}

fn compare_view(c: &Compare, boss: BossKind, open: Option<String>, cx: &mut Context<MainWindow>) -> Div {
    let name = c.name.clone().unwrap_or_default();
    let color = rarity_color(pob_rarity(c.rarity.as_deref().unwrap_or("")));
    let mut out = div().flex().flex_col().gap(px(6.)).child(
        div()
            .flex()
            .items_baseline()
            .gap(px(8.))
            .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(color)).child(name))
            .children(c.base.clone().filter(|b| Some(b) != c.name.as_ref()).map(|b| small(b, theme::MUTED))),
    );
    if c.slots.is_empty() {
        return out.child(text(tr!("Your build can't use this item."), theme::WARN));
    }
    let best = c.best_slot().map(|s| s.slot.clone());
    for (i, slot) in c.slots.iter().enumerate() {
        let shown = open.as_deref() == Some(slot.slot.as_str());
        let best = best.as_deref() == Some(slot.slot.as_str()) && c.slots.len() > 1;
        out = out.child(slot_view(i, slot, boss, best, shown, cx));
    }
    out
}

fn slot_view(
    index: usize,
    slot: &SlotCompare,
    boss: BossKind,
    best: bool,
    shown: bool,
    cx: &mut Context<MainWindow>,
) -> Div {
    let (m, b) = (&slot.map, &slot.boss);
    let title = match &slot.current {
        Some(cur) => tr!("{} · replacing {}", slot.label, cur),
        None => tr!("{} · empty", slot.label),
    };
    let key = slot.slot.clone();
    let changes: Vec<StatChange> = slot.boss_changes.clone();
    let count = changes.len();
    div()
        .p(px(8.))
        .rounded(px(5.))
        .border_1()
        .border_color(rgb(if best { theme::ACCENT_DIM } else { theme::BORDER }))
        .bg(rgb(theme::PANEL_HI))
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(div().flex_1().min_w(px(0.)).truncate().text_size(px(12.)).child(title))
                .when(best, |d| d.child(chip(tr!("Best slot"), theme::ACCENT))),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_x(px(18.))
                .gap_y(px(6.))
                .child(figure(tr!("Map hit"), num(m.after.hit()), delta(m.before.hit(), m.after.hit()), false))
                .child(figure(
                    tr!("{} DPS", boss_label(boss)),
                    num(b.after.dps()),
                    delta(b.before.dps(), b.after.dps()),
                    false,
                ))
                .child(figure(
                    tr!("Life"),
                    num(b.after.get("Life")),
                    delta(b.before.get("Life"), b.after.get("Life")),
                    false,
                ))
                .child(figure(
                    tr!("Energy shield"),
                    num(b.after.get("EnergyShield")),
                    delta(b.before.get("EnergyShield"), b.after.get("EnergyShield")),
                    false,
                ))
                .child(figure(
                    tr!("Effective HP"),
                    num(b.after.get("TotalEHP")),
                    delta(b.before.get("TotalEHP"), b.after.get("TotalEHP")),
                    false,
                )),
        )
        .when(count > 0, |d| {
            d.child(link(
                ("pob-changes", index),
                if shown { tr!("Hide the changes").to_string() } else { tr!("All {} changes", count) },
                cx.listener(move |this, _, _, cx| {
                    let k = key.clone();
                    this.pages.pob_changes =
                        if this.pages.pob_changes.as_deref() == Some(k.as_str()) { None } else { Some(k) };
                    cx.notify();
                }),
            ))
        })
        .when(shown, |d| {
            d.child(div().flex().flex_col().gap(px(1.)).children(changes.into_iter().map(|ch| {
                let color = if ch.better { theme::GOOD } else { theme::DANGER };
                div()
                    .flex()
                    .gap(px(6.))
                    .text_size(px(12.))
                    .child(
                        div()
                            .w(px(96.))
                            .flex_none()
                            .font_family(theme::FONT_MONO)
                            .text_color(rgb(color))
                            .child(ch.diff),
                    )
                    .child(div().text_color(rgb(theme::TEXT)).child(ch.label))
                    .children(ch.percent.map(|p| small(format!("({p:+.1}%)"), theme::FAINT)))
            })))
        })
}
