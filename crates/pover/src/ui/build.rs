//! Build page: the player's Path of Building build, calculated by their own PoB. A toolbar picks the build, the
//! main skill, the weapon set and the boss; the stats stay on the left; the workspace beside them shows the
//! equipment, the upgrades found on trade for a slot, the item copied in game, the passive tree or the skills' gems.
//! What is tried there shows in the stats as a change; gem and passive changes kept have a bar to undo them, copy
//! the build as a code, or save them in the build's file as a new passive tree and skill set (the build's own stay
//! as they are).

use std::time::{Duration, Instant, SystemTime};

use gpui::prelude::FluentBuilder;
use gpui::{
    Context, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString, Stateful,
    StatefulInteractiveElement, Styled, Window, anchored, deferred, div, px, rgb,
};
use pover_core::pob::{self, BeforeAfter, BossKind, BuildSet, Selection, Summary, UpgradeFocus};
use pover_core::pob_account;
use pover_core::tr;

use crate::pob::account::Characters;
use crate::theme;
use crate::ui::build_stats::{self, Preview, stats_column};
use crate::ui::inventory::{MAX_CELL, MIN_CELL};
use crate::ui::main_window::MainWindow;
use crate::ui::widgets::{
    Segment, button, chip, choice, disabled_button, link, menu_panel, menu_row, panel, primary_button, section_title,
    segmented, select_box, tip, toggle,
};
use crate::win32::window::open_external;

/// Where to get Path of Building.
const POB_SITE: &str = "https://pathofbuilding.community/";

/// A menu of the Build page's toolbar (or of its workspace).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BuildMenu {
    /// The builds, the build code, the characters, this build's sets.
    Build,
    /// The main skill.
    Skill,
    /// The group whose gems the Skills tab shows.
    Gems,
}

/// What the workspace beside the stats shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum BuildView {
    #[default]
    Equipment,
    /// The upgrades found on trade for a slot, in place of the inventory.
    Upgrades,
    /// The item copied in game, in each slot it fits.
    Compare,
    /// A skill group's gems, and the supports that could go in a socket.
    Skills,
    /// The passive tree, to plan or refund passives.
    Tree,
    /// An item worn, changed by hand as on the Crafting page.
    Hand,
}

pub(crate) fn small(text: impl Into<SharedString>, color: u32) -> Div {
    div().text_size(px(11.)).text_color(rgb(color)).child(text.into())
}

pub(crate) fn text(text: impl Into<SharedString>, color: u32) -> Div {
    div().text_size(px(12.)).text_color(rgb(color)).child(text.into())
}

pub(crate) fn num(v: Option<f64>) -> String {
    v.map(pob::short_number).unwrap_or_else(|| "—".into())
}

/// The boss number's name. A skill that hits once per use has a DPS too: one use's damage times uses per second.
pub(crate) fn boss_dps_label() -> &'static str {
    tr!("Boss DPS")
}

/// "Pinnacle boss DPS".
pub(crate) fn boss_kind_dps_label(kind: BossKind) -> String {
    tr!("{} DPS", boss_label(kind))
}

pub(crate) fn boss_label(kind: BossKind) -> &'static str {
    match kind {
        BossKind::Boss => tr!("Map boss"),
        BossKind::Pinnacle => tr!("Pinnacle boss"),
        BossKind::Uber => tr!("Uber boss"),
    }
}

/// The boss kinds in the toolbar's switch, short.
fn boss_short(kind: BossKind) -> &'static str {
    match kind {
        BossKind::Boss => tr!("Map"),
        BossKind::Pinnacle => tr!("Pinnacle"),
        BossKind::Uber => tr!("Uber"),
    }
}

/// "+12.3%" in green, "-4.0%" in red, nothing when it doesn't move.
pub(crate) fn delta(before: Option<f64>, after: Option<f64>) -> Option<(String, u32)> {
    let pc = pob::change(before, after)?;
    if pc.abs() < 0.05 {
        return None;
    }
    Some((format!("{pc:+.1}%"), if pc > 0. { theme::good() } else { theme::danger() }))
}

/// What the skill's speed is counted in: attacks, casts, or uses.
pub(crate) fn speed_label(kind: Option<&str>) -> &'static str {
    match kind {
        Some("attack") => tr!("Attacks per second"),
        Some("spell") => tr!("Casts per second"),
        _ => tr!("Uses per second"),
    }
}

/// What an upgrade should improve, as its menu names it.
pub(crate) fn focus_label(f: UpgradeFocus, speed_kind: Option<&str>) -> &'static str {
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

/// "1 support", "5 supports".
pub(crate) fn supports(n: u32) -> String {
    if n == 1 { tr!("1 support").to_string() } else { tr!("{} supports", n) }
}

/// When a file was saved: its time today, else its day.
pub(crate) fn saved_at(t: SystemTime) -> String {
    let ms = |t: SystemTime| t.duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_millis() as u64).ok();
    let (Some(then), Some(now)) = (ms(t), ms(SystemTime::now())) else { return String::new() };
    match (crate::win32::shell::local_time(then), crate::win32::shell::local_time(now)) {
        (Some((y, mo, d, h, mi)), Some((ny, nmo, nd, _, _))) if (y, mo, d) == (ny, nmo, nd) => {
            format!("{h:02}:{mi:02}")
        }
        (Some((_, mo, d, _, _)), _) => format!("{d:02}/{mo:02}"),
        _ => String::new(),
    }
}

/// How to connect Path of Building, in three steps (each ticked once done when `ticks`): on the Build page until a
/// build is calculated, and in the price check while no build is set.
pub(crate) fn pob_steps(s: &crate::state::Pover, ticks: bool) -> Div {
    // A later step counts as done only once the ones before it are.
    let installed = s.pob.install.is_some();
    let saved = installed && !s.pob.builds.is_empty();
    let done = [installed, saved, saved && s.pob.summary.is_some()];
    let steps = [
        tr!("Install Path of Building (PoE2) from pathofbuilding.community and open it once."),
        tr!("In it, make your build or import your character (Import/Export tab), and save it."),
        tr!("On Pover's Build page, pick that build: the most recent one is picked for you."),
    ];
    let mut list = div().flex().flex_col().gap(px(3.));
    for (i, step) in steps.into_iter().enumerate() {
        // Steps keep their number; one already done says so at its end.
        let ok = ticks && done[i];
        // Not installed yet: where to get it, right after the step that says so.
        let get = ticks && i == 0 && !installed;
        list = list.child(
            div()
                .flex()
                .when(get, |d| d.items_center())
                .when(!get, |d| d.items_start())
                .gap(px(6.))
                .child(
                    div()
                        .w(px(16.))
                        .flex_none()
                        .text_size(px(12.))
                        .text_color(rgb(if ok { theme::faint() } else { theme::accent() }))
                        .child(format!("{}.", i + 1)),
                )
                .child(
                    div()
                        .when(!get, |d| d.flex_1())
                        .text_size(px(12.))
                        .text_color(rgb(if ok { theme::muted() } else { theme::text() }))
                        .child(step),
                )
                .when(ok, |d| {
                    d.child(div().flex_none().text_size(px(11.)).text_color(rgb(theme::good())).child(tr!("✓ done")))
                })
                .when(get, |d| {
                    // The first thing to do: the page's main action.
                    d.child(primary_button("pob-site", tr!("Get Path of Building (PoE2)"), |_, _, _| {
                        open_external(POB_SITE)
                    }))
                }),
        );
    }
    list.child(div().pt(px(2.)).text_size(px(12.)).text_color(rgb(theme::faint())).child(tr!(
        "Then price checks start with the lines your build uses, and an item copied with Ctrl+C shows what it would change. Path of Building runs hidden only while Pover needs it and stops when unused; without it, everything else works the same."
    )))
}

fn set_title(sets: &[BuildSet]) -> Option<&str> {
    sets.iter().find(|s| s.active).map(|s| s.title.as_str())
}

/// A select box with its menu under it, drawn over the page while open.
pub(crate) fn dropdown(trigger: Stateful<Div>, menu: Option<Div>) -> Div {
    // The menu hangs from a line under the box: an anchored element sits where its parent starts.
    div().flex().flex_col().child(trigger).children(menu.map(|m| {
        div().h(px(0.)).child(
            deferred(anchored().snap_to_window_with_margin(px(8.)).child(div().pt(px(4.)).child(m))).with_priority(2),
        )
    }))
}

/// A thin line between the parts of a menu.
fn separator() -> Div {
    div().h(px(1.)).my(px(4.)).bg(rgb(theme::border()))
}

impl MainWindow {
    pub(crate) fn build_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = div()
            .id("build-page")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.pages.pob_scroll)
            .p(px(10.))
            .flex()
            .flex_col()
            .gap(px(8.));
        let s = self.state.read(cx);
        if s.pob.install.is_none() {
            let title = div().text_size(px(15.)).font_weight(FontWeight::BOLD).child(tr!("Build"));
            // A card of a readable width, not a bar across the whole page.
            return page.child(title).child(self.pob_setup(cx).max_w(px(900.))).into_any_element();
        }
        // The Skills tab's gems, and the Passive tree tab's tree, are asked for while they show.
        let skills = self.pages.pob_view == BuildView::Skills;
        if s.pob.skills.open != skills {
            self.state.update(cx, |s, cx| s.pob_skills_open(skills, cx));
        }
        let tree = self.pages.pob_view == BuildView::Tree;
        if self.state.read(cx).pob.tree.open != tree {
            self.state.update(cx, |s, cx| s.pob_tree_open(tree, cx));
        }
        let toolbar = self.pob_toolbar(cx);
        let changes = self.pob_changes_bar(cx);
        let s = self.state.read(cx);
        let page = page
            .child(toolbar)
            .children(s.pob.error.clone().map(|e| text(e, theme::danger())))
            .children(character_status(&s.pob.characters));
        let Some(summary) = s.pob.summary.clone() else {
            if s.pob.busy {
                return page.child(text(tr!("Calculating…"), theme::warn())).into_any_element();
            }
            let steps = pob_steps(s, true);
            let none = s.pob.builds.is_empty();
            let list = self.pob_build_list(cx);
            return page
                .child(panel().max_w(px(560.)).child(list))
                .when(none, |d| {
                    d.child(
                        panel()
                            .max_w(px(560.))
                            .child(section_title(tr!("How to connect Path of Building")))
                            .child(steps),
                    )
                })
                .into_any_element();
        };

        // The inventory as big as the workspace lets it be, the whole page on screen when it can be.
        let size = window.viewport_size();
        let side = crate::ui::main_window::SIDEBAR_W;
        let work = (f32::from(size.width) - side - 20. - build_stats::WIDTH - 10.).max(320.);
        let tall = f32::from(size.height) - 36. - 24. - 20. - 48. - 8. - 46. - 24. - 70.;
        let cell = ((work - 26.) / pover_core::inventory::WIDTH)
            .min(tall / pover_core::inventory::HEIGHT)
            .clamp(MIN_CELL, MAX_CELL);
        // The passive tree takes the height left: the window less its title and status bars, the page's padding, the
        // toolbar, the changes bar and the workspace's tabs.
        let below = if changes.is_some() { 54. } else { 0. };
        let tree_height = (f32::from(size.height) - 36. - 24. - 20. - 50. - 8. - 44. - below - 4.).max(360.);
        let workspace = self.pob_workspace(&summary, cell, work, tree_height, cx);
        let preview = self.pob_preview(&summary, cx);
        let clear = cx.listener(|this, _, _, cx| {
            if this.pages.pob_view == BuildView::Compare {
                this.pages.pob_view = BuildView::Equipment;
            }
            this.pages.pob_preview = Some(String::new());
            this.state.update(cx, |s, _| s.pob_skill_untry());
            cx.notify();
        });
        let stats = stats_column(&summary, preview.as_ref(), clear);
        // A guide's step opened here: which one, and the way back.
        let strip = self.guide_build_strip(cx);
        // A fade over the window's bottom edge, as on the Regex page: the page scrolls, and a modifier row cut there
        // (the hand editor, the upgrades) reads as more below, not as the item's end. The padding under the last
        // row keeps it clear of the fade once scrolled to the end.
        // Not on the passive tree: it is sized to the window and has its own canvas edge.
        let fade = self.pages.pob_view != BuildView::Tree;
        let page = page
            .when(fade, |d| d.pb(px(30.)))
            .children(strip)
            .children(changes)
            .child(div().flex().items_start().gap(px(10.)).child(stats).child(workspace));
        div()
            .relative()
            .size_full()
            .child(page)
            .when(fade, |d| {
                d.child(div().absolute().left_0().right_0().bottom_0().h(px(28.)).bg(gpui::linear_gradient(
                    180.,
                    gpui::linear_color_stop(gpui::rgba(theme::with_alpha(theme::bg(), 0.0)), 0.),
                    gpui::linear_color_stop(rgb(theme::bg()), 1.),
                )))
            })
            .into_any_element()
    }

    /// What the stats show as a change: the upgrade picked, the slot picked of the item compared (its best slot
    /// until another is picked), or the gem change tried; else the gem and passive changes kept, against the build's
    /// own.
    fn pob_preview(&self, summary: &Summary, cx: &Context<Self>) -> Option<Preview> {
        self.pob_tried(summary, cx).or_else(|| {
            let own = summary.original.as_ref()?;
            Some(Preview {
                kind: String::new(),
                title: String::new(),
                title_color: theme::text(),
                map: BeforeAfter { before: own.map.clone(), after: summary.map.clone() },
                boss: BeforeAfter { before: own.boss.clone(), after: summary.boss.clone() },
            })
        })
    }

    fn pob_tried(&self, summary: &Summary, cx: &Context<Self>) -> Option<Preview> {
        let s = self.state.read(cx);
        let picked = self.pages.pob_preview.as_deref();
        match self.pages.pob_view {
            // The passive under the mouse shows its change in its card.
            BuildView::Equipment | BuildView::Tree | BuildView::Hand => None,
            BuildView::Skills => {
                let edit = s.pob.skills.trying.as_ref()?;
                let tried = s.pob.skills.tried.as_ref()?.as_ref().ok()?;
                Some(Preview {
                    kind: tr!("Trying in {}", tried.label),
                    title: edit.label.clone(),
                    title_color: theme::text(),
                    map: tried.map.clone(),
                    boss: tried.boss.clone(),
                })
            }
            BuildView::Upgrades => {
                let id = picked?;
                let up = s.pob.upgrades.listings.iter().find(|u| u.listing.id == id)?;
                let slot = up.compare.as_ref()?.as_ref().ok()?.slots.first()?;
                let label = summary.gear.iter().find(|g| g.slot == slot.slot).map_or(&slot.label, |g| &g.label);
                Some(Preview {
                    kind: tr!("Trying in {}", label),
                    title: up.listing.item.name.clone(),
                    title_color: crate::ui::item::rarity_color(&up.listing.item.rarity),
                    map: slot.map.clone(),
                    boss: slot.boss.clone(),
                })
            }
            BuildView::Compare => {
                let c = s.pob.compare.as_ref()?.as_ref().ok()?;
                let slot = match picked {
                    Some("") => return None,
                    Some(p) => c.slots.iter().find(|x| x.slot == p).or(c.best_slot())?,
                    None => c.best_slot()?,
                };
                let kind = if s.pob.compare_crafted {
                    tr!("Crafted item in {}", slot.label)
                } else {
                    tr!("Copied item in {}", slot.label)
                };
                Some(Preview {
                    kind,
                    title: c.name.clone().unwrap_or_default(),
                    title_color: crate::ui::item::rarity_color(pob_rarity(c.rarity.as_deref().unwrap_or(""))),
                    map: slot.map.clone(),
                    boss: slot.boss.clone(),
                })
            }
        }
    }

    /// The gem, passive and item changes kept: how many and the last, with buttons to undo them, to save them in the
    /// build, and to copy the build as a code.
    fn pob_changes_bar(&mut self, cx: &mut Context<Self>) -> Option<gpui::Stateful<Div>> {
        let s = self.state.read(cx);
        let (count, last) = s.pob_changes();
        if count == 0 {
            self.pages.pob_save_confirm = false;
            // Changing an item by hand: where the changes will show, said before the first one.
            return (self.pages.pob_view == BuildView::Hand).then(|| {
                div()
                    .id("pob-changes")
                    .px(px(10.))
                    .py(px(6.))
                    .rounded(px(6.))
                    .border_1()
                    .border_dashed()
                    .border_color(rgb(theme::border_hi()))
                    .child(small(
                        tr!("No changes yet: click a modifier to change it, or + on a tier in the pool. Each change shows here."),
                        theme::faint(),
                    ))
            });
        }
        let last = last.unwrap_or_default();
        let busy = s.pob.busy || self.pages.pob_saving;
        // What the last change did to the boss DPS, the map DPS and the effective HP, once calculated.
        let effect =
            s.pob.change_before.as_ref().zip(s.pob.summary.as_ref()).filter(|_| !busy).map(|((boss, map), now)| {
                let moves: Vec<(String, (String, u32))> = [
                    (boss_dps_label().to_string(), delta(boss.dps(), now.boss.dps())),
                    (tr!("Map DPS").to_string(), delta(map.dps(), now.map.dps())),
                    (tr!("Effective HP").to_string(), delta(boss.get("TotalEHP"), now.boss.get("TotalEHP"))),
                ]
                .into_iter()
                .filter_map(|(label, d)| Some((label, d?)))
                .collect();
                if moves.is_empty() {
                    div().child(small(tr!("no change to boss DPS, map DPS or effective HP"), theme::faint()))
                } else {
                    div().flex().items_center().gap(px(8.)).children(moves.into_iter().map(|(label, (t, c))| {
                        div()
                            .flex()
                            .items_center()
                            .gap(px(3.))
                            .child(small(label, theme::faint()))
                            .child(div().font_family(theme::FONT_MONO).text_size(px(11.)).text_color(rgb(c)).child(t))
                    }))
                }
            });
        let file = s.pob_save_target().is_some();
        let confirm = self.pages.pob_save_confirm;
        let copy = cx.listener(|this, _, _, cx| {
            // As saving: only once PoB has every change.
            if this.state.read(cx).pob.busy {
                return;
            }
            let Some(client) = this.state.read(cx).pob_client() else { return };
            let state = this.state.clone();
            cx.spawn(async move |this, cx| {
                let code = crate::pob::skills::export_code(client).await;
                let _ = this.update(cx, |this, cx| match code {
                    Ok(code) => {
                        state.update(cx, |s, _| s.copy_text(code));
                        this.toast(tr!("Build code copied: import it in Path of Building"), theme::good(), cx);
                    }
                    Err(e) => this.toast(e, theme::danger(), cx),
                });
            })
            .detach();
        });
        let save = cx.listener(|this, _, _, cx| this.pob_save_changes(false, cx));
        let save_anyway = cx.listener(|this, _, _, cx| this.pob_save_changes(true, cx));
        let cancel = cx.listener(|this, _, _, cx| {
            this.pages.pob_save_confirm = false;
            cx.notify();
        });
        let bar = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(theme::accent_hi()))
                    .child(crate::ui::build_skills::changes_label(count)),
            )
            // The last change, whole on hover when it's longer than its room (the text itself is cut, with "…").
            .child(
                div()
                    .id("pob-changes-last")
                    .min_w(px(0.))
                    .max_w(px(420.))
                    .truncate()
                    .text_size(px(11.))
                    .text_color(rgb(theme::muted()))
                    .tooltip(tip(vec![last.clone().into()]))
                    .child(last),
            )
            .when(busy, |d| d.child(chip(tr!("Calculating…"), theme::warn())))
            .children(effect)
            .child(div().flex_1())
            .child(button(
                "pob-changes-undo",
                tr!("Undo"),
                cx.listener(|this, _, _, cx| this.state.update(cx, |s, cx| s.pob_undo(cx))),
            ))
            .child(button(
                "pob-changes-reset",
                tr!("Reset"),
                cx.listener(|this, _, _, cx| this.state.update(cx, |s, cx| s.pob_reset_changes(cx))),
            ))
            .child(button("pob-changes-code", tr!("Copy build code"), copy))
            .when(file, |d| {
                d.child(
                    div()
                        .id("pob-changes-save-tip")
                        .tooltip(tip(vec![
                            tr!("Writes your changes over the build's own items, passive tree and skills in the build file.").into(),
                            tr!("Pover keeps a copy of the file first (the last 5, in its build-backups folder).").into(),
                        ]))
                        .child(primary_button("pob-changes-save", tr!("Save in build"), save)),
                )
            });
        let warning = confirm.then(|| {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .pt(px(6.))
                .border_t_1()
                .border_color(rgb(theme::border()))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(200.))
                        .child(small(
                            tr!("Path of Building is open. If it has this build open, open the build again there after saving: saving it in Path of Building first would undo what Pover saves."),
                            theme::warn(),
                        )),
                )
                .child(button("pob-changes-cancel", tr!("Cancel"), cancel))
                .child(primary_button("pob-changes-save-anyway", tr!("Save anyway"), save_anyway))
        });
        Some(
            div()
                .id("pob-changes")
                .flex()
                .flex_col()
                .gap(px(6.))
                .px(px(10.))
                .py(px(6.))
                .rounded(px(6.))
                .border_1()
                .border_color(rgb(theme::accent_dim()))
                .bg(gpui::rgba(theme::with_alpha(theme::accent(), 0.07)))
                .child(bar)
                .children(warning),
        )
    }

    /// Saves the changes in the build's file, over its own items, tree and skills, after a warning when Path of
    /// Building may have the build open (unless `anyway`).
    fn pob_save_changes(&mut self, anyway: bool, cx: &mut Context<Self>) {
        let s = self.state.read(cx);
        let (Some(client), Some((path, loaded))) = (s.pob_client(), s.pob_save_target()) else { return };
        if s.pob.busy || self.pages.pob_saving {
            return;
        }
        let name = s.pob.build_name.clone().unwrap_or_default();
        if !anyway && crate::win32::window::pob_may_have_open(&name) {
            self.pages.pob_save_confirm = true;
            cx.notify();
            return;
        }
        self.pages.pob_save_confirm = false;
        self.pages.pob_saving = true;
        let backups = crate::app::config_dir().join("build-backups");
        let state = self.state.clone();
        cx.spawn(async move |this, cx| {
            let saved = crate::pob::changes::save_build(client, path.clone(), loaded, backups).await;
            let _ = this.update(cx, |this, cx| {
                this.pages.pob_saving = false;
                match saved {
                    Ok(_) => {
                        state.update(cx, |s, cx| s.pob_saved_build(path, cx));
                        this.toast(tr!("Saved in your build"), theme::good(), cx);
                    }
                    Err(e) => this.toast(e, theme::danger(), cx),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Opens a menu, or closes it (a click on its box right after a click outside closed it stays closed).
    pub(crate) fn pob_toggle_menu(&mut self, menu: BuildMenu, cx: &mut Context<Self>) {
        let just_closed =
            self.pages.pob_menu_closed.is_some_and(|(m, t)| m == menu && t.elapsed() < Duration::from_millis(300));
        self.pages.pob_menu = if self.pages.pob_menu == Some(menu) || just_closed { None } else { Some(menu) };
        self.pages.pob_menu_closed = None;
        self.pages.pob_skill_scroll_due = self.pages.pob_menu == Some(BuildMenu::Skill);
        cx.notify();
    }

    pub(crate) fn pob_close_menu(&mut self, cx: &mut Context<Self>) {
        if let Some(m) = self.pages.pob_menu.take() {
            self.pages.pob_menu_closed = Some((m, Instant::now()));
        }
        cx.notify();
    }

    /// A menu's box, closed by a click outside it.
    pub(crate) fn pob_menu_box(&self, width: f32, cx: &mut Context<Self>) -> Div {
        // A deep shadow: the menu reads as over the page, not cut into the stats behind it.
        menu_panel()
            .w(px(width))
            .shadow(vec![gpui::BoxShadow {
                color: gpui::hsla(0., 0., 0., 0.55),
                offset: gpui::point(px(0.), px(10.)),
                blur_radius: px(28.),
                spread_radius: px(2.),
            }])
            .occlude()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| this.pob_close_menu(cx)))
    }

    /// No PoB found: where to get it, or which folder it's in.
    fn pob_setup(&mut self, cx: &mut Context<Self>) -> Div {
        let input = self.search_input("pob-dir", tr!("Path of Building (PoE2) folder"), cx);
        // The folder set in the settings, in the box once (to fix by hand); the box exists by now.
        if !self.pages.pob_dir_filled {
            self.pages.pob_dir_filled = true;
            if let Some(dir) = self.state.read(cx).config.pob.dir.clone() {
                self.set_query("pob-dir", &dir.display().to_string(), cx);
            }
        }
        let typed = self.query("pob-dir", cx);
        let s = self.state.read(cx);
        // The folder in the box is the one just found wanting: "Use this folder" waits for another one.
        // An empty box has no folder to use either.
        let empty = typed.trim().is_empty();
        let rejected = empty
            || s.pob.install_error.is_some()
                && s.config.pob.dir.as_ref().is_some_and(|d| d.display().to_string().trim() == typed.trim());
        // The folder the error is about, or none given: then Pover looked in the usual places.
        // A warning only about a folder picked: on a first start, Pover looking in the usual folders is a plain note.
        let error = match (s.pob.install_error.clone(), s.config.pob.dir.as_ref()) {
            (Some(e), Some(dir)) => Some((format!("{e}: {}", dir.display()), theme::warn())),
            (Some(_), None) => Some((
                tr!("Pover looked in Path of Building's usual folders and didn't find it. Installed somewhere else? Pick its folder:")
                    .to_string(),
                theme::muted(),
            )),
            (None, _) => None,
        };
        let steps = pob_steps(s, true);
        panel()
            .child(section_title(tr!("Path of Building")))
            .child(text(
                tr!(
                    "Pover calculates your build with your own Path of Building (PoE2): the hit damage of your main skill on maps, its DPS against bosses, and what an item would change. Install it, or tell Pover where it is."
                ),
                theme::muted(),
            ))
            .child(div().pt(px(6.)).text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(tr!("How to connect it")))
            .child(steps)
            .child(
                div().pt(px(8.)).text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(tr!("Already installed?")),
            )
            .children(error.map(|(e, c)| text(e, c)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(div().flex_1().child(input))
                    // While the box holds the folder just found wanting, a plain greyed button (readable, not a
                    // faded accent one): it waits for another folder.
                    .child(button(
                        "pob-dir-browse",
                        tr!("Browse…"),
                        cx.listener(|this, _, _, cx| {
                            let typed = this.query("pob-dir", cx);
                            let start = Some(std::path::PathBuf::from(typed.trim())).filter(|p| p.is_dir()).or_else(|| {
                                std::env::var_os("APPDATA").map(std::path::PathBuf::from)
                            });
                            let picked = crate::win32::shell::pick_folder(tr!("Path of Building's folder"), start);
                            cx.spawn(async move |this, cx| {
                                if let Ok(Some(dir)) = picked.await {
                                    let _ = this.update(cx, |this, cx| {
                                        let dir = dir.display().to_string();
                                        this.set_query("pob-dir", &dir, cx);
                                        this.state.update(cx, |s, cx| s.pob_set_dir(&dir, cx));
                                    });
                                }
                            })
                            .detach();
                        }),
                    ))
                    .child(if rejected {
                        disabled_button(
                            "pob-dir-use-off",
                            tr!("Use this folder"),
                            if empty {
                                tr!("Type or pick (Browse…) the folder Path of Building (PoE2) is installed in.").into()
                            } else {
                                tr!("Path of Building (PoE2) isn't in this folder: pick the folder it is installed in (Browse…), or type another.")
                                    .into()
                            },
                        )
                        .into_any_element()
                    } else {
                        primary_button(
                            "pob-dir-use",
                            tr!("Use this folder"),
                            cx.listener(|this, _, _, cx| {
                                let dir = this.query("pob-dir", cx);
                                this.state.update(cx, |s, cx| s.pob_set_dir(&dir, cx));
                            }),
                        )
                        .into_any_element()
                    })
                    .child(button(
                        "pob-dir-find",
                        tr!("Find it automatically"),
                        cx.listener(|this, _, _, cx| {
                            this.set_query("pob-dir", "", cx);
                            this.state.update(cx, |s, cx| s.pob_set_dir("", cx));
                        }),
                    )),
            )
    }

    /// The toolbar: the build, the main skill, the weapon set and the boss; the item copied in game, and the
    /// character's latest gear.
    fn pob_toolbar(&mut self, cx: &mut Context<Self>) -> Div {
        let open = self.pages.pob_menu;
        let build_menu = (open == Some(BuildMenu::Build)).then(|| self.pob_build_menu(cx));
        let skill_menu = (open == Some(BuildMenu::Skill)).then(|| self.pob_skill_menu(cx));
        let s = self.state.read(cx);
        let p = &s.pob;
        let summary = p.summary.as_ref();
        let file = s.config.pob.build.as_ref().and_then(|path| p.builds.iter().find(|b| &b.path == path));
        let who = match summary {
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
        let name = p.build_name.clone().unwrap_or_else(|| tr!("Pick a build").to_string());
        let build_box = select_box(
            "pob-build-box",
            name,
            Some(who).filter(|w| !w.is_empty()).map(SharedString::from),
            open == Some(BuildMenu::Build),
            cx.listener(|this, _, _, cx| {
                this.state.update(cx, |s, _| s.pob_list_builds());
                this.pob_toggle_menu(BuildMenu::Build, cx);
            }),
        )
        .w_full();
        // The two select boxes share what room the toolbar has before the rest wraps: a fifth of the room left
        // each, the spacer before the buttons the rest (a max width on growing boxes loses the gaps between them).
        let grow = |d: Div| d.flex_basis(px(160.)).flex_grow().min_w(px(160.));
        let mut bar = div().flex().flex_wrap().items_center().gap(px(8.)).child(grow(dropdown(build_box, build_menu)));

        if let Some(x) = summary {
            // The main skill: its group's label when it says more, and its supports.
            let group = x.groups.iter().find(|g| x.main_group == Some(g.index));
            let skill = x.main_skill.clone().or(group.map(|g| g.label.clone())).unwrap_or_else(|| "—".into());
            let sub = group
                .map(|g| {
                    let mut parts = Vec::new();
                    if g.label != skill && !g.label.is_empty() {
                        parts.push(g.label.clone());
                    }
                    if g.supports > 0 {
                        parts.push(supports(g.supports));
                    }
                    if g.unknown > 0 {
                        parts.push(if g.unknown == 1 {
                            tr!("1 gem Path of Building doesn't know").to_string()
                        } else {
                            tr!("{} gems Path of Building doesn't know", g.unknown)
                        });
                    }
                    parts.join(" · ")
                })
                .filter(|t| !t.is_empty());
            let skill_box = select_box(
                "pob-skill-box",
                skill,
                sub.map(SharedString::from),
                open == Some(BuildMenu::Skill),
                cx.listener(|this, _, _, cx| this.pob_toggle_menu(BuildMenu::Skill, cx)),
            )
            .w_full();
            bar = bar.child(grow(dropdown(skill_box, skill_menu)));

            let st = self.state.clone();
            let pick = move |sel: Selection| -> crate::ui::widgets::OnClick {
                let st = st.clone();
                Box::new(move |_, _, cx| {
                    let sel = sel.clone();
                    st.update(cx, |s, cx| s.pob_select(sel, cx));
                })
            };
            // Set III only when the build has it (the Master at Arms' Manifold Master grants it).
            if x.weapon_sets > 1 {
                let on = x.weapon_set.unwrap_or(1);
                let sets: Vec<Segment> = [(1u8, "I"), (2, "II"), (3, "III")]
                    .into_iter()
                    .take(x.weapon_sets.into())
                    .map(|(n, label)| {
                        (
                            SharedString::from(label),
                            on == n,
                            pick(Selection { weapon_set: Some(n), ..Default::default() }),
                        )
                    })
                    .collect();
                bar = bar.child(small(tr!("Weapon set"), theme::faint())).child(segmented("pob-weapon-set", sets));
            }
            let bosses: Vec<Segment> = BossKind::ALL
                .iter()
                .map(|&k| {
                    (
                        SharedString::from(boss_short(k)),
                        x.boss_kind == k,
                        pick(Selection { boss: Some(k), ..Default::default() }),
                    )
                })
                .collect();
            bar = bar.child(small(tr!("Boss"), theme::faint())).child(segmented("pob-boss", bosses));
        }

        // With changes kept, their bar says it (once is enough: here it would wrap the bar on narrow windows).
        let busy = (p.busy && s.pob_changes().0 == 0) || p.comparing;
        let linked = p.character_hash.is_some() && summary.is_some();
        let updating = p.characters.importing.is_some();
        // Syncing loads the character's build: the changes not saved in it are gone, so a second click does it.
        let changes = s.pob_changes().0;
        let armed = changes > 0 && self.armed("pob-sync");
        let sync_label =
            if armed { tr!("Sync and drop {} changes", changes) } else { tr!("Sync with character").into() };
        let mut sync_tip: Vec<SharedString> = vec![
            tr!("Sync with character").into(),
            tr!("Imports your character's latest gear, skills and passive tree from pathofexile.com, and saves the build for Path of Building too.").into(),
        ];
        if changes > 0 {
            sync_tip.push(tr!("The changes not saved in the build are dropped: click twice.").into());
        }
        let right = div().ml_auto().flex().items_center().gap(px(8.));
        let right = right
            .when(busy || updating, |d| {
                d.child(chip(if updating { tr!("Importing…") } else { tr!("Calculating…") }, theme::warn()))
            })
            .when(summary.is_some(), |d| {
                d.child(button(
                    "pob-compare",
                    tr!("Compare copied item"),
                    cx.listener(|this, _, _, cx| {
                        this.pages.pob_view = BuildView::Compare;
                        this.pages.pob_preview = None;
                        this.pages.pob_changes = None;
                        this.state.update(cx, |s, cx| s.pob_compare_clipboard(cx));
                    }),
                ))
            })
            .when(linked, |d| {
                d.child(
                    button(
                        "pob-update-character",
                        sync_label,
                        cx.listener(|this, _, _, cx| {
                            let changes = this.state.read(cx).pob_changes().0;
                            if changes > 0 && !this.confirmed("pob-sync", cx) {
                                return;
                            }
                            this.pages.confirm = None;
                            this.state.update(cx, |s, cx| s.pob_update_character(cx));
                        }),
                    )
                    .when(armed, |b| b.text_color(rgb(theme::warn())))
                    .tooltip(tip(sync_tip)),
                )
            });
        let mut spacer = div().flex_basis(px(0.));
        spacer.style().flex_grow = Some(3.);
        bar.child(spacer).child(right)
    }

    /// The build menu: the player's builds and a build code, their characters, then this build's sets and how it
    /// is read.
    fn pob_build_menu(&mut self, cx: &mut Context<Self>) -> Div {
        let list = self.pob_build_list(cx);
        let s = self.state.read(cx);
        let summary = s.pob.summary.clone();
        let from_file = s.config.pob.build.is_some();
        let popup = !s.config.pob.no_popup;
        let version = s.pob.install.as_ref().map(|i| i.version.clone());
        // Opening the characters (below the builds) or their list arriving scrolls down to them.
        let c = &s.pob.characters;
        let shown =
            self.pages.pob_characters.then(|| (c.listing, c.list.as_ref().map_or(0, Vec::len), c.error.is_some()));
        if shown != self.pages.pob_menu_scrolled {
            if shown.is_some() {
                self.pages.pob_menu_scroll.scroll_to_bottom();
            }
            self.pages.pob_menu_scrolled = shown;
        }
        let mut menu = self.pob_menu_box(400., cx).child(
            div()
                .id("pob-build-menu")
                .max_h(px(560.))
                .overflow_y_scroll()
                .track_scroll(&self.pages.pob_menu_scroll)
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(list),
        );
        if let Some(x) = &summary {
            let sets = build_sets(x, &self.state);
            if let Some(sets) = sets {
                menu = menu.child(separator()).child(section_title(tr!("This build"))).child(sets);
            }
        }
        menu.child(separator())
            .when(from_file && summary.is_some(), |d| {
                d.child(menu_row(
                    "pob-reload",
                    tr!("Reload from Path of Building"),
                    None,
                    false,
                    cx.listener(|this, _, _, cx| {
                        this.pob_close_menu(cx);
                        this.state.update(cx, |s, cx| {
                            if let Some(path) = s.config.pob.build.clone() {
                                s.pob_load_file(path, cx);
                            }
                        })
                    }),
                ))
            })
            .child(div().px(px(8.)).child(toggle(
                "pob-popup",
                tr!("Show what an item changes in the item popup"),
                popup,
                cx.listener(|this, _, _, cx| {
                    this.state.update(cx, |s, cx| {
                        s.config.pob.no_popup = !s.config.pob.no_popup;
                        s.config_changed(cx);
                    })
                }),
            )))
            .children(
                version
                    .map(|v| div().px(px(8.)).pt(px(2.)).child(small(format!("Path of Building {v}"), theme::faint()))),
            )
    }

    /// The player's builds (with a filter when there are many), a box for a build code, and their characters.
    fn pob_build_list(&mut self, cx: &mut Context<Self>) -> Div {
        let filter_input = self.search_input("pob-builds", tr!("Filter builds…"), cx);
        let code_input = self.search_input("pob-code", tr!("Paste a build code"), cx);
        let filter = self.query("pob-builds", cx).to_lowercase();
        let characters = self.pages.pob_characters.then(|| self.pob_characters_view(cx));
        let s = self.state.read(cx);
        let current = s.config.pob.build.clone();
        let builds = s.pob.builds.clone();
        let busy = s.pob.busy;
        let dir = s.pob.builds_dir.as_ref().map(|d| d.display().to_string()).unwrap_or_default();
        let mut list = div().flex().flex_col().gap(px(1.));
        let shown = builds
            .iter()
            .enumerate()
            .filter(|(_, b)| {
                filter.is_empty()
                    || b.name.to_lowercase().contains(&filter)
                    || b.folder.to_lowercase().contains(&filter)
            })
            .take(40)
            .collect::<Vec<_>>();
        // Whole rows only (27 px each): a half-cut name is easily misread. Fewer while the characters are open, so
        // the menu's header stays in view.
        let rows = if characters.is_some() { 4 } else { 9 };
        let more = shown.len().saturating_sub(rows);
        for (i, b) in shown {
            let on = current.as_ref() == Some(&b.path);
            let what = [
                b.ascendancy.clone().or(b.class.clone()),
                b.level.map(|l| tr!("level {}", l)),
                Some(saved_at(b.modified)).filter(|t| !t.is_empty()),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
            let label = if b.folder.is_empty() { b.name.clone() } else { format!("{} / {}", b.folder, b.name) };
            let path = b.path.clone();
            list = list.child(menu_row(
                ("pob-build", i),
                label,
                Some(what.into()),
                on,
                cx.listener(move |this, _, _, cx| {
                    let path = path.clone();
                    this.pob_close_menu(cx);
                    this.pages.pob_view = BuildView::Equipment;
                    this.pages.pob_item = None;
                    this.state.update(cx, |s, cx| s.pob_load_file(path, cx));
                }),
            ));
        }
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .px(px(4.))
                    .child(section_title(tr!("Your builds")))
                    .child(div().flex_1())
                    .child(link(
                        "pob-rescan",
                        tr!("Refresh builds"),
                        cx.listener(|this, _, _, cx| this.state.update(cx, |s, cx| s.pob_find(cx))),
                    )),
            )
            .when(builds.is_empty(), |d| {
                d.child(
                    div().px(px(4.)).child(text(tr!("No build saved by Path of Building in {}", dir), theme::muted())),
                )
            })
            .when(builds.len() > 8, |d| d.child(filter_input))
            // A long list scrolls in its own box: the header, the filter and the import below stay in view.
            // A thin bar on its right says the list goes on.
            .child(
                div()
                    .id("pob-builds-list")
                    .max_h(px(27. * rows as f32 - 1.))
                    .overflow_y_scroll()
                    .when(more > 0, |d| d.border_r_2().border_color(rgb(theme::border_hi())))
                    .child(list),
            )
            .when(more > 0, |d| {
                d.child(div().px(px(8.)).child(small(tr!("{} more: scroll or filter", more), theme::faint())))
            })
            .child(separator())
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
                    this.pob_close_menu(cx);
                    this.pages.pob_view = BuildView::Equipment;
                    this.state.update(cx, |s, cx| s.pob_load_code(&code, cx));
                }),
            )))
            .child(menu_row(
                "pob-characters-open",
                tr!("Import one of your characters…"),
                None,
                self.pages.pob_characters,
                cx.listener(|this, _, _, cx| {
                    this.pages.pob_characters = !this.pages.pob_characters;
                    if this.pages.pob_characters {
                        this.state.update(cx, |s, cx| s.pob_characters(false, cx));
                    }
                    cx.notify();
                }),
            ))
            .children(characters)
    }

    /// The account's characters (with PoB's sign-in), each imported into its own build.
    fn pob_characters_view(&mut self, cx: &mut Context<Self>) -> Div {
        let s = self.state.read(cx);
        let c = &s.pob.characters;
        let list = c.list.clone();
        let listing = c.listing;
        let importing = c.importing.clone();
        let linked = s.pob.character_hash.clone();
        let error = c.error.clone();
        let mut rows = div().flex().flex_col().gap(px(1.));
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
            let note = if busy_here { tr!("Importing…").to_string() } else { what };
            let name = ch.name.clone();
            // Two lines: the name, then class, level and league whole (a league name is long).
            rows = rows.child(
                div()
                    .id(("pob-character", i))
                    .px(px(8.))
                    .py(px(4.))
                    .flex()
                    .flex_col()
                    .rounded(px(4.))
                    .cursor_pointer()
                    .when(this_build, |d| d.bg(gpui::rgba(theme::with_alpha(theme::accent(), 0.12))))
                    .hover(|d| d.bg(rgb(theme::panel_hi())))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(if this_build { theme::accent_hi() } else { theme::text() }))
                            .child(ch.name.clone()),
                    )
                    .child(small(note, if busy_here { theme::accent() } else { theme::faint() }))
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
            .pl(px(12.))
            .child(
                // The link on the right edge of "Your builds" above (same padding), level with the first line.
                div()
                    .flex()
                    .items_start()
                    .gap(px(6.))
                    .pr(px(4.))
                    .child(
                        small(
                            tr!("Imported from pathofexile.com with Path of Building's sign-in, into its own build."),
                            theme::faint(),
                        )
                        .flex_1()
                        .min_w(px(0.)),
                    )
                    .child(link(
                        "pob-characters",
                        if listing {
                            tr!("Listing…")
                        } else if list.is_some() {
                            tr!("Refresh characters")
                        } else {
                            tr!("List my characters")
                        },
                        cx.listener(move |this, _, _, cx| {
                            this.state.update(cx, |s, cx| s.pob_characters(true, cx));
                        }),
                    )),
            )
            .child(rows)
            .children(error.map(|e| small(e, theme::warn())))
    }

    /// The main skill's menu: every group with an active skill, in PoB's order (buffs and auras faint), with the
    /// skills of a group that has more than one.
    fn pob_skill_menu(&mut self, cx: &mut Context<Self>) -> Div {
        let filter_input = self.search_input("pob-skills", tr!("Filter skills…"), cx);
        let filter = self.query("pob-skills", cx).to_lowercase();
        let Some(summary) = self.state.read(cx).pob.summary.clone() else { return div() };
        let groups = summary.listed_groups();
        let many = groups.len() > 12;
        let mut list = div()
            .id("pob-skill-menu")
            .track_scroll(&self.pages.pob_skill_scroll)
            // Exactly 16 rows (26 px and a 1 px gap each): scrolled to its end, or to bring a row into view, the list
            // stops on a whole row, never on a strip of a cut-off one under the filter.
            .max_h(px(16. * 27. - 1.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(1.));
        // The row of the main skill, brought into view when the menu opens.
        let (mut rows, mut main_row) = (0usize, None);
        for g in groups.iter().filter(|g| {
            filter.is_empty()
                || g.label.to_lowercase().contains(&filter)
                || g.skills.iter().any(|s| s.to_lowercase().contains(&filter))
        }) {
            let on = summary.main_group == Some(g.index);
            if on {
                main_row = Some(rows);
            }
            rows += 1 + if g.skills.len() > 1 { g.skills.len() } else { 0 };
            let index = g.index;
            let note = (g.supports > 0).then(|| SharedString::from(supports(g.supports)));
            list = list.child(
                menu_row(
                    ("pob-group", g.index as usize),
                    g.label.clone(),
                    note,
                    on,
                    cx.listener(move |this, _, _, cx| {
                        this.pob_close_menu(cx);
                        this.state.update(cx, |s, cx| {
                            s.pob_select(Selection { group: Some(index), ..Default::default() }, cx)
                        });
                    }),
                )
                .when(g.buff && !on, |d| d.opacity(0.55)),
            );
            if g.skills.len() > 1 {
                // A name the group has twice is told apart: "Living Lightning (attack)", "Living Lightning (spell)".
                // Parts of one name side by side ("Living Bolt (attack)", "Living Bolt (spell)"), names in the order
                // they first come; each keeps its own number for the selection.
                let mut labelled: Vec<(usize, String)> = g.skill_labels().into_iter().enumerate().collect();
                let name_of = |l: &str| l.rsplit_once(" (").map_or(l, |(n, _)| n).to_string();
                let first: Vec<String> = labelled.iter().map(|(_, l)| name_of(l)).collect();
                labelled.sort_by_key(|(i, l)| {
                    let name = name_of(l);
                    (first.iter().position(|f| *f == name).unwrap_or(*i), *i)
                });
                for (i, label) in labelled {
                    let n = i as u32 + 1;
                    list = list.child(
                        menu_row(
                            ("pob-skill", g.index as usize * 100 + i),
                            label,
                            None,
                            on && g.active == n,
                            cx.listener(move |this, _, _, cx| {
                                this.pob_close_menu(cx);
                                this.state.update(cx, |s, cx| {
                                    s.pob_select(
                                        Selection { group: Some(index), skill: Some(n), ..Default::default() },
                                        cx,
                                    )
                                });
                            }),
                        )
                        .ml(px(16.))
                        // A buff or reservation skill in a group that also deals damage (Herald of Chayula beside the
                        // Dreamer's Wrath it triggers): faint on its own.
                        .when(g.buffs.get(i).copied().unwrap_or(false) && !(on && g.active == n), |d| {
                            d.opacity(0.55)
                        }),
                    );
                }
            }
        }
        if groups.is_empty() {
            list = list.child(div().p(px(6.)).child(text(tr!("No skill to calculate in this build."), theme::muted())));
        }
        if self.pages.pob_skill_scroll_due
            && let Some(at) = main_row
        {
            // GPUI scrolls with the list's place from the frame before: on the menu's first frame it has none and
            // the scroll is lost. So the scroll is asked for once a frame has placed the rows.
            if self.pages.pob_skill_scroll.bounds_for_item(at).is_some() {
                // The main skill's group at the top (its header first, never a cut-off group's skills above it),
                // unless the list ends before: then as far down as it goes.
                let max = self.pages.pob_skill_scroll.max_offset().height;
                let top = px(at as f32 * 27.);
                let top = if top > max { max } else { top };
                self.pages.pob_skill_scroll.set_offset(gpui::point(px(0.), -top));
                self.pages.pob_skill_scroll_due = false;
            }
            cx.notify();
        }
        // A scroll bar on the right while the list is longer than its box: the rows above or below are there to find.
        // Its place is from the frame before: the wheel redraws the menu.
        let handle = &self.pages.pob_skill_scroll;
        let (view, max, at) = (handle.bounds().size.height, handle.max_offset().height, -handle.offset().y);
        if view <= px(0.) && rows > 16 {
            cx.notify();
        }
        let thumb = (view > px(0.) && max > px(0.)).then(|| {
            let (view, max, at) = (f32::from(view), f32::from(max), f32::from(at).clamp(0., f32::from(max)));
            let size = (view * view / (view + max)).max(24.);
            div()
                .absolute()
                .right(px(-4.))
                .top(px(at / max * (view - size)))
                .w(px(3.))
                .h(px(size))
                .rounded_full()
                .bg(rgb(theme::border_hi()))
        });
        let list = list.on_scroll_wheel(cx.listener(|_, _, _, cx| cx.notify()));
        self.pob_menu_box(320., cx)
            .when(many, |d| d.child(filter_input))
            .child(div().relative().child(list).children(thumb))
    }
}

/// This build's loadouts when it has them; else its trees, item sets and skill sets when there is more than one.
fn build_sets(summary: &Summary, state: &gpui::Entity<crate::state::Pover>) -> Option<Div> {
    let pick = |sel: Selection| {
        let st = state.clone();
        move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut gpui::App| {
            let sel = sel.clone();
            st.update(cx, |s, cx| s.pob_select(sel, cx));
        }
    };
    let row = |label: &str, chips: Vec<Stateful<Div>>| {
        div()
            .flex()
            .items_start()
            .gap(px(6.))
            .px(px(4.))
            .child(div().w(px(70.)).pt(px(4.)).flex_none().child(small(label.to_string(), theme::faint())))
            .child(div().flex_1().flex().flex_wrap().gap(px(4.)).children(chips))
    };
    let mut out = div().flex().flex_col().gap(px(4.));
    let mut any = false;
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
        out = out.child(row(tr!("Loadout"), chips));
        any = true;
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
            out = out.child(row(label, chips));
            any = true;
        }
    }
    any.then_some(out)
}

impl MainWindow {
    /// Debug demo: "build" loads the most recent build, "build-compare" also compares a ring with it,
    /// "build-missing" points Pover at a folder without PoB, "build-upgrades" opens the upgrades of the first ring
    /// ("build-upgrades-weapon" of the first weapon) and "build-upgrades-search" also searches them on trade (one
    /// real search); "build-upgrades-open" shows a made-up listing tried in the stats. "build-menu" opens the build
    /// menu, "build-skill" the main skill's, "build-item" the gloves' card, "build-hand" the helmet changed by
    /// hand ("-edit" with a modifier taken off and another's editor open). "build-skills" shows the Skills tab
    /// ("-pick" with the main skill's first support picked, "-try" its best replacement tried, "-edited" kept).
    /// "build-characters" shows made-up characters; "build-update-character" updates the build from its character
    /// (pathofexile.com, with PoB's sign-in, and saves the build: point POVER_DEMO_BUILD at a copy).
    #[cfg(debug_assertions)]
    pub(crate) fn build_demo(&mut self, page: &str, cx: &mut Context<Self>) {
        self.state.update(cx, |s, cx| {
            if page == "build-missing" {
                s.config.pob.dir = Some(std::env::temp_dir());
            }
            s.pob_open(cx);
            // A first start without PoB: Pover looked in the usual folders (a folder without PoB stands in for them
            // here, PoB being installed on this machine), and no folder was picked yet.
            if page == "build-missing" {
                s.config.pob.dir = None;
            }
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
                        ("Demo_Second", "Gemling Legionnaire", 71, "Conquerors of Wraeclast"),
                        ("Demo_Fresh", "Monk", 12, "Conquerors of Wraeclast"),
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
        // The Skills tab: the main skill's first support picked, its best replacement tried, or kept.
        let demo = match page {
            "build-skills-pick" => Some("pick"),
            "build-skills-try" => Some("try"),
            "build-skills-edited" => Some("use"),
            _ => None,
        };
        self.state.update(cx, |s, _| {
            s.pob.skills.demo = demo;
            // These pages wait for Path of Building longer than the game's grace period: the status bar keeps
            // telling the game as the quicker pages do ("in background"), not "not found".
            s.game.last_seen = Some(std::time::Instant::now() + std::time::Duration::from_secs(600));
        });
        // The Passive tree tab: a notable next to the tree pointed at, or planned.
        let demo = match page {
            "build-tree-hover" => Some("hover"),
            "build-tree-plan" => Some("plan"),
            _ => None,
        };
        self.state.update(cx, |s, _| s.pob.tree.demo = demo);
        let p = &mut self.pages;
        p.pob_view = match page {
            p if p.starts_with("build-upgrades") => BuildView::Upgrades,
            p if p.starts_with("build-skills") => BuildView::Skills,
            p if p.starts_with("build-tree") => BuildView::Tree,
            "build-compare" => BuildView::Compare,
            "build-hand" | "build-hand-edit" => BuildView::Hand,
            _ => BuildView::Equipment,
        };
        if page.starts_with("build-hand") {
            p.pob_hand.slot = Some("Helmet".into());
            p.pob_hand.demo_edit = page == "build-hand-edit";
        }
        if page == "build-upgrades-open" {
            p.pob_preview = Some("demo".into());
        }
        p.pob_menu = match page {
            "build-menu" | "build-characters" => Some(BuildMenu::Build),
            "build-skill" => Some(BuildMenu::Skill),
            _ => None,
        };
        p.pob_skill_scroll_due = p.pob_menu == Some(BuildMenu::Skill);
        p.pob_characters = page == "build-characters";
        if page == "build-item" {
            p.pob_item = Some("Gloves".into());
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
            theme::warn(),
        ));
    }
    if let Some(e) = &c.error {
        out.push(text(e.clone(), theme::danger()));
    }
    if let Some((file, pob_open)) = &c.saved {
        out.push(text(tr!("Imported and saved in Path of Building's builds as {}", file), theme::good()));
        if *pob_open {
            out.push(text(
                tr!(
                    "Path of Building is open: open the build again there before saving it, or it saves its old copy over the import"
                ),
                theme::warn(),
            ));
        }
    }
    out
}

pub(crate) fn pob_rarity(rarity: &str) -> &'static str {
    match rarity {
        "MAGIC" => "Magic",
        "RARE" => "Rare",
        "UNIQUE" | "RELIC" => "Unique",
        _ => "Normal",
    }
}
