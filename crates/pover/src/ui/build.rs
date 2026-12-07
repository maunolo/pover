//! Build page: the player's Path of Building build, calculated by their own PoB. The main skill's average hit on
//! maps and its DPS against bosses, the defences, and what an item copied in game would change in each slot it
//! fits.

use gpui::prelude::FluentBuilder;
use gpui::{
    Context, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement,
    Styled, div, px, rgb, rgba,
};
use pover_core::pob::{self, BossKind, BuildSet, Compare, Selection, SlotCompare, StatChange, Stats, Summary};
use pover_core::tr;

use crate::theme;
use crate::ui::item::rarity_color;
use crate::ui::main_window::MainWindow;
use crate::ui::widgets::{button, choice, chip, link, panel, primary_button, section_title, toggle};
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
    div()
        .flex()
        .flex_col()
        .gap(px(1.))
        .child(small(label, theme::FAINT))
        .child(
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
                .children(change.map(|(t, c)| {
                    div().font_family(theme::FONT_MONO).text_size(px(12.)).text_color(rgb(c)).child(t)
                })),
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
    .when_some(s.get("EffectiveMovementSpeedMod"), |d, v| {
        d.child(defence(tr!("Movement"), format!("{:+}%", ((v - 1.) * 100.).round() as i64), theme::TEXT))
    })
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
                return page
                    .child(text(tr!("Pick one of your builds above, or load a build code."), theme::MUTED))
                    .into_any_element();
            }
            return page.into_any_element();
        };
        page.child(self.pob_numbers(&summary, cx)).child(self.pob_compare_panel(cx)).into_any_element()
    }

    /// No PoB found: where to get it, or which folder it's in.
    fn pob_setup(&mut self, cx: &mut Context<Self>) -> Div {
        let input = self.search_input("pob-dir", tr!("Path of Building's folder"), cx);
        let s = self.state.read(cx);
        let error = s.pob.install_error.clone();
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
    }

    /// The build loaded, with a button to pick another.
    fn pob_current(&mut self, cx: &mut Context<Self>) -> Div {
        let s = self.state.read(cx);
        let name = s.pob.build_name.clone().unwrap_or_default();
        let file = s.config.pob.build.as_ref().and_then(|p| s.pob.builds.iter().find(|b| &b.path == p));
        let who = match &s.pob.summary {
            Some(x) => [x.ascendancy.clone().or(x.class.clone()), x.level.map(|l| tr!("level {}", l))],
            None => [file.and_then(|b| b.ascendancy.clone().or(b.class.clone())), file.and_then(|b| b.level).map(|l| tr!("level {}", l))],
        }
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
        let from_file = s.config.pob.build.is_some();
        panel().child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(div().text_size(px(14.)).font_weight(FontWeight::BOLD).child(name))
                .child(text(who, theme::MUTED))
                .child(div().flex_1())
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
    }

    /// The player's builds, and a box for a build code.
    fn pob_builds(&mut self, cx: &mut Context<Self>) -> Div {
        if self.state.read(cx).pob.build_name.is_some() && !self.pages.pob_pick_open {
            return self.pob_current(cx);
        }
        let filter_input = self.search_input("pob-builds", tr!("Filter builds…"), cx);
        let code_input = self.search_input("pob-code", tr!("Paste a build code (Import/Export Build › Generate)"), cx);
        let filter = self.query("pob-builds", cx).to_lowercase();
        let s = self.state.read(cx);
        let current = s.config.pob.build.clone();
        let builds = s.pob.builds.clone();
        let busy = s.pob.busy;
        let loaded = s.pob.build_name.is_some();
        let mut list = div().flex().flex_col().gap(px(2.));
        let shown: Vec<_> = builds
            .iter()
            .enumerate()
            .filter(|(_, b)| filter.is_empty() || b.name.to_lowercase().contains(&filter) || b.folder.to_lowercase().contains(&filter))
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
                        this.pages.pob_skills_open = false;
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
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(div().flex_1().child(code_input))
                    .child(button(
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
                            this.pages.pob_skills_open = false;
                            this.state.update(cx, |s, cx| s.pob_load_code(&code, cx));
                        }),
                    )),
            )
    }

    /// The build's numbers, and what to calculate them for.
    fn pob_numbers(&mut self, summary: &Summary, cx: &mut Context<Self>) -> Div {
        let st = self.state.clone();
        let pick = move |sel: Selection| {
            let st = st.clone();
            move |_: &gpui::ClickEvent, _: &mut gpui::Window, cx: &mut gpui::App| {
                let sel = sel.clone();
                st.update(cx, |s, cx| s.pob_select(sel, cx));
            }
        };
        // The main skill; "Change" lists every group with an active skill. Then the skills of the group picked.
        let skills_open = self.pages.pob_skills_open;
        let main = summary.main_skill.clone().unwrap_or_else(|| "—".into());
        let mut skills = div().flex().flex_wrap().items_center().gap(px(4.));
        if skills_open {
            for g in summary.groups.iter().filter(|g| g.enabled) {
                let on = summary.main_group == Some(g.index);
                let st = self.state.clone();
                let sel = Selection { group: Some(g.index), ..Default::default() };
                skills = skills.child(choice(
                    ("pob-group", g.index as usize),
                    g.label.clone(),
                    on,
                    cx.listener(move |this, _, _, cx| {
                        this.pages.pob_skills_open = false;
                        let sel = sel.clone();
                        st.update(cx, |s, cx| s.pob_select(sel, cx));
                    }),
                ));
            }
        } else {
            skills = skills.child(
                div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(theme::ACCENT_HI)).child(main),
            );
        }
        skills = skills.child(link(
            "pob-skills-open",
            if skills_open { tr!("Close") } else { tr!("Change") },
            cx.listener(|this, _, _, cx| {
                this.pages.pob_skills_open = !this.pages.pob_skills_open;
                cx.notify();
            }),
        ));
        let sub = summary.groups.iter().find(|g| summary.main_group == Some(g.index)).filter(|g| g.skills.len() > 1);
        let sub = sub.map(|g| {
            let mut row = div().flex().flex_wrap().gap(px(4.));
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
                ("pob-items", tr!("Items"), &summary.item_sets, |id| Selection { item_set: Some(id), ..Default::default() }),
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
    /// Debug demo: "build" loads the most recent build, "build-compare" also compares a ring with it,
    /// "build-missing" points Pover at a folder without PoB.
    #[cfg(debug_assertions)]
    pub(crate) fn build_demo(&mut self, page: &str, cx: &mut Context<Self>) {
        self.state.update(cx, |s, cx| {
            if page == "build-missing" {
                s.config.pob.dir = Some(std::env::temp_dir());
            }
            s.pob_open(cx);
            if s.pob.summary.is_none()
                && !s.pob.busy
                && let Some(b) = s.pob.builds.first()
            {
                s.pob_load_file(b.path.clone(), cx);
            }
            if page == "build-compare" {
                s.pob_compare_text(DEMO_RING.to_string(), cx);
            }
        });
    }
}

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
                .child(figure(tr!("Life"), num(b.after.get("Life")), delta(b.before.get("Life"), b.after.get("Life")), false))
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
            d.child(
                link(
                    ("pob-changes", index),
                    if shown { tr!("Hide the changes").to_string() } else { tr!("All {} changes", count) },
                    cx.listener(move |this, _, _, cx| {
                        let k = key.clone();
                        this.pages.pob_changes = if this.pages.pob_changes.as_deref() == Some(k.as_str()) { None } else { Some(k) };
                        cx.notify();
                    }),
                ),
            )
        })
        .when(shown, |d| {
            d.child(div().flex().flex_col().gap(px(1.)).children(changes.into_iter().map(|ch| {
                let color = if ch.better { theme::GOOD } else { theme::DANGER };
                div()
                    .flex()
                    .gap(px(6.))
                    .text_size(px(12.))
                    .child(div().w(px(96.)).flex_none().font_family(theme::FONT_MONO).text_color(rgb(color)).child(ch.diff))
                    .child(div().text_color(rgb(theme::TEXT)).child(ch.label))
                    .children(ch.percent.map(|p| small(format!("({p:+.1}%)"), theme::FAINT)))
            })))
        })
}
