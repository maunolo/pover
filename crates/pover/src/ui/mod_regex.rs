//! Item base, tablet and relic builders: pick bases or types, a rarity and the modifiers, get one search to copy
//! or keep as a saved search (`pover_core::mod_regex`, a port of Guia do Exilado's builders).

use std::collections::HashMap;

use gpui::prelude::FluentBuilder;
use gpui::{
    App, Context, Div, ElementId, FontWeight, InteractiveElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, px, rgb, rgba,
};
use pover_core::config::{BuilderPicks, SavedSearch};
use pover_core::item_search::saved_search;
use pover_core::map_search::SEARCH_LIMIT;
use pover_core::mod_regex::{
    BASE_CLASSES, CLASS_GROUPS, Lang, ModKind, ModMode, ModSelection, PREFIX, StatLine, TABLET_PRESETS, TabletPreset,
    type_name,
};
use pover_core::tr;

use crate::theme;
use crate::ui::builder::{group_name, pick_chips, pick_line};
use crate::ui::icons::icon;
use crate::ui::main_window::{MainWindow, RegexView};
use crate::ui::widgets::{button, chip, choice, icon_choice, link, panel, primary_button, regex_text, section_title};

/// The searches, names and modifiers in the game client's language (Settings → Language).
fn lang() -> Lang {
    pover_core::i18n::game_lang()
}

/// What the three builders hold while the window lives.
#[derive(Debug, Default)]
pub(crate) struct ModRegexState {
    /// Picks of each builder, kept while switching. Typed numbers stay in their inputs.
    pub sels: HashMap<ModKind, ModSelection>,
    /// Saved search opened here, with its builder: Update replaces it.
    pub editing: Option<(ModKind, String)>,
    /// Every pick is shown as a chip, not only the first ones.
    pub chips_all: bool,
}

impl ModRegexState {
    fn sel(&self, kind: ModKind) -> ModSelection {
        self.sels.get(&kind).cloned().unwrap_or_else(|| ModSelection::new(kind, "rings"))
    }

    fn sel_mut(&mut self, kind: ModKind) -> &mut ModSelection {
        self.sels.entry(kind).or_insert_with(|| ModSelection::new(kind, "rings"))
    }
}

fn kind_id(kind: ModKind) -> &'static str {
    match kind {
        ModKind::Base => "base",
        ModKind::Tablet => "tablet",
        ModKind::Relic => "relic",
    }
}

thread_local! {
    /// "What each piece finds" is open under the search.
    static SHOW_PIECES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The item base list is open after a base was picked (it folds to one line until Change).
    static BASES_OPEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Keys of the inputs.
const USES_KEY: &str = "mr-uses";
const ILVL_KEY: &str = "mr-ilvl";

fn min_key(kind: ModKind, key: &str) -> String {
    format!("mr-min:{}:{key}", kind_id(kind))
}

fn name_key(kind: ModKind) -> String {
    format!("mr-name:{}", kind_id(kind))
}

fn base_query_key(kind: ModKind) -> String {
    format!("mr-bq:{}", kind_id(kind))
}

fn mod_query_key(kind: ModKind) -> String {
    format!("mr-mq:{}", kind_id(kind))
}

/// A typed whole number from 0 to `max` (0 when empty or not a number).
fn number(text: &str, max: u32) -> u32 {
    text.trim().parse::<f64>().ok().filter(|n| n.is_finite()).map_or(0, |n| n.floor().clamp(0., f64::from(max)) as u32)
}

/// Highest value of a stat as text: "45", "7.9".
fn max_text(max: f64) -> String {
    if max.fract() == 0. { format!("{max:.0}") } else { format!("{max}") }
}

fn small_label(text: impl Into<SharedString>) -> Div {
    div().text_size(px(11.)).text_color(rgb(theme::faint())).child(text.into())
}

/// Name of a base in the lists: the full name, or the short type name of tablets and relics.
fn base_label(kind: ModKind, b: &pover_core::mod_regex::RegexBase) -> String {
    if kind == ModKind::Base { b.name(lang()).to_string() } else { type_name(b, lang()) }
}

impl MainWindow {
    /// The picks of a builder with the numbers typed in its boxes.
    fn mr_selection(&self, kind: ModKind, cx: &App) -> ModSelection {
        let mut sel = self.pages.mod_regex.sel(kind);
        for (key, min) in sel.mods.iter_mut() {
            *min = number(&self.query(&min_key(kind, key), cx), 9999);
        }
        sel.min_uses = if kind == ModKind::Tablet { number(&self.query(USES_KEY, cx), 100) } else { 0 };
        sel.min_item_level = if kind == ModKind::Base { number(&self.query(ILVL_KEY, cx), 100) } else { 0 };
        sel
    }

    /// Puts picks in their builder, numbers included, and shows it.
    fn mr_load(&mut self, sel: ModSelection, name: &str, cx: &mut Context<Self>) {
        let kind = sel.kind;
        let text = |n: u32| if n > 0 { n.to_string() } else { String::new() };
        let mut boxes: Vec<(String, &str, String)> =
            sel.mods.iter().map(|(key, min)| (min_key(kind, key), tr!("any"), text(*min))).collect();
        match kind {
            ModKind::Tablet => boxes.push((USES_KEY.into(), tr!("any"), text(sel.min_uses))),
            ModKind::Base => boxes.push((ILVL_KEY.into(), tr!("any"), text(sel.min_item_level))),
            ModKind::Relic => {}
        }
        boxes.push((name_key(kind), tr!("Name (optional)"), name.to_string()));
        boxes.push((base_query_key(kind), "", String::new()));
        boxes.push((mod_query_key(kind), "", String::new()));
        for (key, hint, value) in boxes {
            if !hint.is_empty() {
                self.search_input(&key, hint, cx);
            }
            self.set_query(&key, &value, cx);
        }
        self.pages.mod_regex.sels.insert(kind, sel);
        self.pages.regex_view = RegexView::of_kind(kind);
        if kind == ModKind::Tablet {
            self.state.update(cx, |s, cx| s.ensure_tablet_prices(cx));
        }
        cx.notify();
    }

    /// Puts a ready-made tablet search in the builder, as a new search.
    pub(crate) fn mr_preset(&mut self, preset: &TabletPreset, cx: &mut Context<Self>) {
        let kind = ModKind::Tablet;
        if self.pages.mod_regex.editing.as_ref().is_some_and(|(k, _)| *k == kind) {
            self.pages.mod_regex.editing = None;
        }
        let sel = preset.apply(&self.mr_selection(kind, cx));
        self.mr_load(sel, preset.label(), cx);
    }

    /// The ready-made tablet searches: a click fills the builder, a click on the one in use clears it.
    fn mr_presets(&mut self, sel: &ModSelection, cx: &mut Context<Self>) -> Div {
        let chips = TABLET_PRESETS.iter().map(|p| {
            let on = p.is_on(sel);
            let click = cx.listener(move |this, _, _, cx| {
                if on {
                    this.mr_reset(ModKind::Tablet, cx);
                } else {
                    this.mr_preset(p, cx);
                }
            });
            let id = ElementId::Name(format!("mrp:{}", p.id).into());
            icon_choice(id, icon(p.base.unwrap_or("tablets")), p.label(), on, click)
        });
        panel()
            .child(section_title(tr!("By strategy")))
            .child(div().flex().flex_wrap().gap(px(4.)).children(chips))
            .child(small_label(tr!(
                "The modifiers 1.0 farming guides ask for. One click fills the builder; then change anything you like."
            )))
    }

    /// poe.ninja's prices of the picked tablet types, by rarity.
    fn mr_tablet_prices(&self, sel: &ModSelection, cx: &App) -> Option<Div> {
        let market = &self.state.read(cx).market;
        let rows: Vec<Div> = sel
            .chosen_bases()
            .into_iter()
            .filter_map(|b| {
                let prices: Vec<Div> = ModKind::Tablet
                    .rarities()
                    .iter()
                    .filter_map(|r| {
                        let p = market.tablets.iter().find(|p| p.base == b.en && p.rarity == r.id)?;
                        Some(
                            div()
                                .flex()
                                .gap(px(4.))
                                .child(div().text_color(rgb(crate::ui::item::rarity_color(r.en))).child(r.name(lang())))
                                .child(pover_core::ninja::value_label(p.divine, market.rates)),
                        )
                    })
                    .collect();
                (!prices.is_empty()).then(|| {
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(12.))
                        .text_size(px(12.))
                        .child(small_label(type_name(b, lang())).w(px(96.)).flex_none())
                        .children(prices)
                })
            })
            .collect();
        (!rows.is_empty()).then(|| {
            div()
                .flex()
                .flex_col()
                .gap(px(3.))
                .children(rows)
                .child(small_label(tr!("poe.ninja's estimates, whatever the modifiers.")))
        })
    }

    /// Opens a saved search in the builder it came from; Update then replaces it.
    pub(crate) fn mod_regex_open(&mut self, search: &SavedSearch, sel: ModSelection, cx: &mut Context<Self>) {
        self.pages.mod_regex.editing = Some((sel.kind, search.id.clone()));
        self.mr_load(sel, &search.name, cx);
    }

    /// Debug demo: a few picks in each builder, so a capture shows a real search.
    #[cfg(debug_assertions)]
    pub(crate) fn mod_regex_demo(&mut self, kind: ModKind, cx: &mut Context<Self>) {
        let list = |items: &[&str]| items.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let mins = |items: &[(&str, u32)]| items.iter().map(|(k, m)| (k.to_string(), *m)).collect();
        let mut sel = ModSelection::new(kind, if kind == ModKind::Base { "boots" } else { "rings" });
        match kind {
            ModKind::Base => {
                sel.attr = "dex".into();
                sel.bases = list(&["Lizardscale Boots", "Serpentscale Boots"]);
                sel.rarity = list(&["rare"]);
                sel.mods = mins(&[
                    ("+# to maximum Life", 80),
                    ("#% increased Movement Speed", 25),
                    ("+#% to Fire Resistance", 0),
                    ("+#% to Cold Resistance", 0),
                ]);
                sel.mode = ModMode::Affix;
                sel.min_item_level = 75;
            }
            ModKind::Tablet => {
                sel.bases = list(&["Breach Tablet", "Ritual Tablet"]);
                sel.rarity = list(&["rare", "magic"]);
                sel.mods =
                    mins(&[("#% increased Rarity of Items found in Map", 8), ("#% increased Pack Size in Map", 0)]);
                sel.min_uses = 3;
            }
            ModKind::Relic => {
                sel.bases = list(&["Urn Relic"]);
                sel.mods = mins(&[("#% increased maximum Honour", 20), ("#% increased Movement Speed", 0)]);
                sel.mode = ModMode::All;
            }
        }
        self.pages.mod_regex.editing = None;
        self.mr_load(sel, "", cx);
    }

    /// The saved search being edited in this builder, if it still exists.
    fn mr_editing(&self, kind: ModKind, cx: &App) -> Option<SavedSearch> {
        let (_, id) = self.pages.mod_regex.editing.as_ref().filter(|(k, _)| *k == kind)?;
        self.state.read(cx).config.regex.saved.iter().find(|s| &s.id == id).cloned()
    }

    /// Saves the search, or (`update`) replaces the saved search opened here.
    pub(crate) fn mr_save(&mut self, kind: ModKind, update: bool, cx: &mut Context<Self>) {
        let sel = self.mr_selection(kind, cx);
        let search = sel.search(lang());
        // Over the game limit the search would be cut in the middle of a term and find the wrong items.
        if search.is_empty() || search.over {
            return;
        }
        let typed = self.query(&name_key(kind), cx);
        let name = if typed.trim().is_empty() { sel.suggested_name(lang()) } else { typed.trim().to_string() };
        let builder = Some(BuilderPicks { mod_regex: Some(sel), ..Default::default() });
        if update && let Some(old) = self.mr_editing(kind, cx) {
            self.state.update(cx, |s, cx| {
                if let Some(x) = s.config.regex.saved.iter_mut().find(|x| x.id == old.id) {
                    x.name = name;
                    x.variants = vec![search.text];
                    x.builder = builder;
                }
                s.config_changed(cx);
            });
            self.toast(tr!("Updated \"{}\" in the library.", old.name), theme::good(), cx);
            return;
        }
        let mut new = saved_search(&name, vec![search.text]);
        new.builder = builder;
        self.state.update(cx, |s, cx| {
            s.config.regex.saved.insert(0, new);
            s.config_changed(cx);
        });
        self.toast(tr!("Saved to the library."), theme::good(), cx);
    }

    /// Back to nothing picked (the item class stays).
    fn mr_reset(&mut self, kind: ModKind, cx: &mut Context<Self>) {
        let cls = self.pages.mod_regex.sel(kind).cls;
        self.pages.mod_regex.sels.insert(kind, ModSelection::new(kind, &cls));
        if self.pages.mod_regex.editing.as_ref().is_some_and(|(k, _)| *k == kind) {
            self.pages.mod_regex.editing = None;
        }
        for key in [USES_KEY.to_string(), ILVL_KEY.to_string(), name_key(kind)] {
            self.set_query(&key, "", cx);
        }
        cx.notify();
    }

    fn mr_set_class(&mut self, cls: &str, cx: &mut Context<Self>) {
        let kind = ModKind::Base;
        if self.pages.mod_regex.sel(kind).cls == cls {
            return;
        }
        self.pages.mod_regex.sels.insert(kind, ModSelection::new(kind, cls));
        for key in [base_query_key(kind), mod_query_key(kind), ILVL_KEY.to_string()] {
            self.set_query(&key, "", cx);
        }
        cx.notify();
    }

    fn mr_toggle_mod(&mut self, kind: ModKind, key: &str, cx: &mut Context<Self>) {
        self.pages.mod_regex.sel_mut(kind).toggle_mod(key);
        // A modifier picked again starts with no minimum.
        self.set_query(&min_key(kind, key), "", cx);
        cx.notify();
    }

    pub(crate) fn mod_regex_view(&mut self, kind: ModKind, cx: &mut Context<Self>) -> Div {
        let intro = match kind {
            ModKind::Base => tr!("Pick an item class and its bases, then the modifiers to look for."),
            ModKind::Tablet => tr!("Pick tablet types, then the modifiers to look for."),
            ModKind::Relic => tr!("Pick Trial of the Sekhemas relic types, then the modifiers to look for."),
        };
        let view = div().flex().flex_col().gap(px(8.)).child(
            div()
                .text_size(px(12.))
                .text_color(rgb(theme::muted()))
                .child(tr!("{} Copy and paste in the stash search (Ctrl+F, Ctrl+V), or save it.", intro)),
        );
        let sel = self.mr_selection(kind, cx);
        if sel.file().is_none() {
            return view.child(
                div()
                    .py(px(12.))
                    .text_size(px(12.))
                    .text_color(rgb(theme::danger()))
                    .child(tr!("Couldn't read the modifiers.")),
            );
        }
        let classes = match kind {
            ModKind::Base => Some(self.mr_classes(&sel, cx)),
            ModKind::Tablet => Some(self.mr_presets(&sel, cx)),
            ModKind::Relic => None,
        };
        let bases = self.mr_bases(kind, &sel, cx);
        let mods = self.mr_mods(kind, &sel, cx);
        let result = self.mr_result(kind, &sel, cx);
        view.children(classes).child(
            div()
                .flex()
                .flex_wrap()
                .items_start()
                .gap(px(8.))
                .child(div().flex_1().min_w(px(340.)).flex().flex_col().gap(px(8.)).child(bases).child(mods))
                .child(div().w(px(330.)).flex_none().child(result)),
        )
    }

    /// Item class chips by group, with their icons (base builder).
    fn mr_classes(&mut self, sel: &ModSelection, cx: &mut Context<Self>) -> Div {
        let rows: Vec<Div> = CLASS_GROUPS
            .iter()
            .map(|g| {
                let chips = BASE_CLASSES.iter().filter(|c| c.group == *g).map(|c| {
                    let id = c.id;
                    icon_choice(
                        ElementId::Name(format!("mrc:{id}").into()),
                        icon(c.name(Lang::En)),
                        c.name(lang()),
                        sel.cls == id,
                        cx.listener(move |this, _, _, cx| this.mr_set_class(id, cx)),
                    )
                });
                // Time-Lost jewels have their own modifiers, with no Portuguese wording or tiers in the base
                // data: the Vendor builder searches them, so the row says where.
                let time_lost = (*g == "Jewels & flasks").then(|| {
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .h(px(26.))
                        .text_size(px(11.))
                        .text_color(rgb(theme::faint()))
                        .child(tr!("Time-Lost Jewels:"))
                        .child(link(
                            "mr-timelost",
                            tr!("in Vendor"),
                            cx.listener(|this, _, _, cx| {
                                this.pages.regex_view = RegexView::Vendor;
                                cx.notify();
                            }),
                        ))
                });
                div()
                    .flex()
                    .items_start()
                    .gap(px(8.))
                    .child(small_label(group_name(g)).w(px(100.)).flex_none().pt(px(4.)))
                    .child(div().flex_1().flex().flex_wrap().gap(px(4.)).children(chips).children(time_lost))
            })
            .collect();
        panel().child(section_title(tr!("Item class"))).children(rows)
    }

    /// Bases or types to pick, then the rarity and the uses or item level.
    fn mr_bases(&mut self, kind: ModKind, sel: &ModSelection, cx: &mut Context<Self>) -> Div {
        let title = match kind {
            ModKind::Base => tr!("Item base"),
            ModKind::Tablet => tr!("Tablet type"),
            ModKind::Relic => tr!("Relic type"),
        };
        let header = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(section_title(title))
            .when(!sel.bases.is_empty(), |d| d.child(chip(sel.bases.len().to_string(), theme::accent())));
        let mut p = panel().child(header);
        let mut query = String::new();
        // Picked bases fold to one line, so the modifiers are in view; Change opens the list again.
        let folded = kind == ModKind::Base
            && !sel.bases.is_empty()
            && !BASES_OPEN.with(|o| o.get())
            && self.query(&base_query_key(kind), cx).is_empty();
        if folded {
            let all = sel.file().map(|f| f.data.bases.as_slice()).unwrap_or_default();
            let names: Vec<String> = sel
                .bases
                .iter()
                .map(|en| all.iter().find(|b| &b.en == en).map_or_else(|| en.clone(), |b| b.name(lang()).to_string()))
                .collect();
            p = p.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().flex_1().min_w(px(0.)).text_size(px(12.)).child(names.join(", ")))
                    .child(link(
                        "mr-bases-change",
                        tr!("Change"),
                        cx.listener(|_, _, _, cx| {
                            BASES_OPEN.with(|o| o.set(true));
                            cx.notify();
                        }),
                    )),
            );
        } else if kind == ModKind::Base {
            let attrs = sel.attrs();
            if !attrs.is_empty() {
                let any = [("", tr!("Any"))].into_iter().chain(attrs);
                p = p.child(div().flex().flex_wrap().gap(px(4.)).children(any.map(|(a, label)| {
                    choice(
                        ElementId::Name(format!("mra:{a}").into()),
                        label,
                        sel.attr == a,
                        cx.listener(move |this, _, _, cx| {
                            this.pages.mod_regex.sel_mut(kind).set_attr(a);
                            cx.notify();
                        }),
                    )
                })));
            }
            let search = self.search_input(&base_query_key(kind), tr!("Search bases…"), cx);
            p = p.child(div().flex().items_center().gap(px(8.)).child(div().flex_1().child(search)).when(
                !sel.bases.is_empty(),
                |d| {
                    d.child(link(
                        "mr-bases-done",
                        tr!("Done"),
                        cx.listener(|this, _, _, cx| {
                            BASES_OPEN.with(|o| o.set(false));
                            this.set_query(&base_query_key(ModKind::Base), "", cx);
                            cx.notify();
                        }),
                    ))
                },
            ));
            query = self.query(&base_query_key(kind), cx);
        }
        // Tablet and relic types with their icons; item bases (many) by name.
        let list = if folded { Vec::new() } else { sel.base_list(&query, lang()) };
        let chips: Vec<_> = list
            .into_iter()
            .map(|b| {
                let en = b.en.clone();
                let id = ElementId::Name(format!("mrb:{}", b.en).into());
                let on = sel.bases.contains(&b.en);
                let click = cx.listener(move |this, _, _, cx| {
                    this.pages.mod_regex.sel_mut(kind).toggle_base(&en);
                    // Picking: the list stays open for the next one.
                    BASES_OPEN.with(|o| o.set(true));
                    cx.notify();
                });
                if kind == ModKind::Base {
                    choice(id, base_label(kind, b), on, click)
                } else {
                    icon_choice(id, icon(&b.en), base_label(kind, b), on, click)
                }
            })
            .collect();
        p = if folded {
            p
        } else if chips.is_empty() {
            p.child(small_label(tr!("No base matches.")).py(px(4.)))
        } else {
            // Long base lists scroll on their own, so the modifiers stay close.
            p.child(
                div()
                    .id("mr-bases")
                    .when(kind == ModKind::Base, |d| d.max_h(px(150.)).overflow_y_scroll())
                    .child(div().flex().flex_wrap().gap(px(4.)).children(chips)),
            )
        };
        let rarities = kind.rarities();
        if !rarities.is_empty() {
            p = p.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(small_label(tr!("Rarity")).w(px(96.)).flex_none())
                    .children(rarities.iter().map(|r| {
                        let id = r.id;
                        choice(
                            ElementId::Name(format!("mrr:{id}").into()),
                            r.name(lang()),
                            sel.rarity.iter().any(|x| x == id),
                            cx.listener(move |this, _, _, cx| {
                                this.pages.mod_regex.sel_mut(kind).toggle_rarity(id);
                                cx.notify();
                            }),
                        )
                    })),
            );
        }
        let level = match kind {
            ModKind::Tablet => Some((tr!("Min uses left"), USES_KEY)),
            ModKind::Base => Some((tr!("Min item level"), ILVL_KEY)),
            ModKind::Relic => None,
        };
        if let Some((label, key)) = level {
            p = p.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(small_label(label).w(px(96.)).flex_none())
                    .child(div().w(px(60.)).flex_none().child(self.search_input(key, tr!("any"), cx))),
            );
        }
        if kind == ModKind::Tablet {
            p = p.children(self.mr_tablet_prices(sel, cx));
        }
        p
    }

    /// Prefixes and suffixes to pick, with a minimum where the line has one number.
    fn mr_mods(&mut self, kind: ModKind, sel: &ModSelection, cx: &mut Context<Self>) -> Div {
        let filter = self.search_input(&mod_query_key(kind), tr!("Filter modifiers…"), cx);
        let groups = sel.groups(&self.query(&mod_query_key(kind), cx), lang());
        let picked = sel.picked().len();
        let mode = div().flex().gap(px(4.)).children(
            [
                (ModMode::Any, tr!("Any")),
                (ModMode::All, tr!("All")),
                (ModMode::Affix, tr!("One prefix and one suffix")),
            ]
            .map(|(m, label)| {
                choice(
                    ElementId::Name(format!("mrm:{m:?}").into()),
                    label,
                    sel.mode == m,
                    cx.listener(move |this, _, _, cx| {
                        this.pages.mod_regex.sel_mut(kind).mode = m;
                        cx.notify();
                    }),
                )
            }),
        );
        let mut list = div().flex().flex_col().gap(px(1.));
        if groups.is_empty() {
            list = list.child(small_label(tr!("No modifier matches.")).py(px(8.)));
        }
        for (generation, lines) in groups {
            let all_on = sel.group_on(&lines);
            let title = if generation == PREFIX { tr!("Prefixes") } else { tr!("Suffixes") };
            let group = lines.clone();
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .pt(px(6.))
                    .child(section_title(title))
                    .child(small_label(format!("{}", lines.len())))
                    .child(div().flex_1())
                    .child(link(
                        ElementId::Name(format!("mrg:{generation}").into()),
                        if all_on { tr!("Select none") } else { tr!("Select all") },
                        cx.listener(move |this, _, _, cx| {
                            this.pages.mod_regex.sel_mut(kind).toggle_group(&group);
                            cx.notify();
                        }),
                    )),
            );
            for l in lines {
                let on = sel.mods.contains_key(&l.key);
                list = list.child(self.mr_row(kind, l, on, cx));
            }
        }
        panel()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(section_title(tr!("Modifiers")))
                    .child(small_label(tr!("{} picked", picked)))
                    .child(div().flex_1())
                    .child(mode),
            )
            .child(filter)
            .child(list)
    }

    /// One modifier: tick to pick; a picked one with a number gets a minimum box.
    fn mr_row(&mut self, kind: ModKind, l: &'static StatLine, on: bool, cx: &mut Context<Self>) -> Div {
        let key = l.key.clone();
        let check = pick_line(
            ElementId::Name(format!("mrl:{}", l.key).into()),
            on,
            l.text(lang()).to_string(),
            cx.listener(move |this, _, _, cx| this.mr_toggle_mod(kind, &key, cx)),
        );
        let row =
            div().flex().items_center().gap(px(6.)).min_h(px(22.)).child(div().flex_1().min_w(px(0.)).child(check));
        if !(on && l.has_min()) {
            return row;
        }
        // A minimum: "≥" before the box, empty for any (as every level and minimum box on the page says).
        row.child(div().text_size(px(11.)).text_color(rgb(theme::faint())).child("≥"))
            .child(div().w(px(60.)).flex_none().child(self.search_input(&min_key(kind, &l.key), tr!("any"), cx)))
            .child(small_label(tr!("up to {}", max_text(l.max))).w(px(64.)).flex_none())
    }

    /// What is picked (each removable), the search with its length, Copy, and saving.
    fn mr_result(&mut self, kind: ModKind, sel: &ModSelection, cx: &mut Context<Self>) -> Div {
        let name_input = self.search_input(&name_key(kind), tr!("Name (optional)"), cx);
        let suggested = sel.suggested_name(lang());
        let typed_name = !self.query(&name_key(kind), cx).trim().is_empty();
        name_input.update(cx, |i, cx| i.set_placeholder(tr!("Name (optional)"), cx));
        let search = sel.search(lang());
        let editing = self.mr_editing(kind, cx);

        // Picks as chips; a click takes one out.
        let mut chips: Vec<(String, String, u32)> = Vec::new();
        for b in sel.chosen_bases() {
            chips.push((format!("b:{}", b.en), base_label(kind, b), theme::accent()));
        }
        // Rarities in the game's colours (blue is Magic, yellow Rare), never the accent's.
        for r in kind.rarities().iter().filter(|r| sel.rarity.iter().any(|x| x == r.id)) {
            chips.push((format!("r:{}", r.id), r.name(lang()).into(), crate::ui::item::rarity_color(r.en)));
        }
        // Conditions in plain text colour: blue is the Magic rarity's.
        if sel.min_uses > 0 {
            chips.push(("uses".into(), tr!("Uses left ≥ {}", sel.min_uses), theme::text()));
        }
        if sel.min_item_level > 0 {
            chips.push(("ilvl".into(), tr!("Item level ≥ {}", sel.min_item_level), theme::text()));
        }
        for l in sel.picked() {
            let min = sel.mods[&l.key];
            // Every numbered line says its minimum, "any" included, so only the ones with a minimum aren't a guess.
            let line = l.text(lang());
            let text = if min > 0 {
                tr!("{} (min. {})", line, min)
            } else if line.contains('#') {
                tr!("{} (any)", line)
            } else {
                line.to_string()
            };
            chips.push((format!("m:{}", l.key), text, theme::muted()));
        }
        // Many picks: the first ones and "+N more", so the search, Copy and Save stay in view under them.
        let chips = chips
            .into_iter()
            .map(|(id, text, color)| {
                // A long modifier wraps inside the panel.
                chip(format!("{text}  ✕"), color)
                    .max_w_full()
                    .id(ElementId::Name(format!("mrx:{id}").into()))
                    .cursor_pointer()
                    .hover(|d| d.text_color(rgb(theme::text())))
                    .on_click(cx.listener(move |this, _, _, cx| this.mr_remove(kind, &id, cx)))
            })
            .collect();
        let chips = pick_chips(
            "mr-chips",
            chips,
            self.pages.mod_regex.chips_all,
            cx.listener(|this, _, _, cx| {
                this.pages.mod_regex.chips_all = !this.pages.mod_regex.chips_all;
                cx.notify();
            }),
        );

        let hint = match sel.mode {
            ModMode::Any => tr!("Items with at least one picked modifier."),
            ModMode::All => tr!("Items with every picked modifier."),
            ModMode::Affix => tr!("Items with a picked prefix and a picked suffix."),
        };
        let card = if search.is_empty() {
            let why = if sel.need_both() {
                tr!("Pick at least one prefix and one suffix.")
            } else {
                tr!("Nothing picked yet.")
            };
            div()
                .p(px(8.))
                .rounded(px(4.))
                .border_1()
                .border_color(rgb(if sel.need_both() { theme::warn() } else { theme::border() }))
                .bg(rgb(theme::panel_hi()))
                .text_size(px(12.))
                .text_color(rgb(if sel.need_both() { theme::warn() } else { theme::faint() }))
                .child(why)
        } else {
            let text = search.text.clone();
            let over = search.over;
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .p(px(8.))
                .rounded(px(4.))
                .border_1()
                .border_color(rgb(if over { theme::danger() } else { theme::border() }))
                .bg(rgb(theme::panel_hi()))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .truncate()
                                .text_size(px(12.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(kind.label()),
                        )
                        .child(
                            div()
                                .font_family(theme::FONT_MONO)
                                .text_size(px(10.))
                                .text_color(rgb(if over { theme::danger() } else { theme::faint() }))
                                .child(format!("{}/{SEARCH_LIMIT}", search.len())),
                        )
                        .when(!over, |d| {
                            d.child(button(
                                "mr-copy",
                                tr!("Copy"),
                                cx.listener(move |this, _, _, cx| this.copy_search(text.clone(), cx)),
                            ))
                        }),
                )
                .child(
                    div()
                        .px(px(6.))
                        .py(px(4.))
                        .rounded(px(3.))
                        .bg(rgb(theme::bg()))
                        .font_family(theme::FONT_MONO)
                        .text_size(px(11.))
                        .text_color(rgb(theme::accent_hi()))
                        .child(regex_text(&search.text)),
                )
                .when(over, |d| {
                    d.child(div().text_size(px(11.)).text_color(rgb(theme::danger())).child(tr!(
                        "{} characters over the game's {}: take out a modifier or a base.",
                        search.len().saturating_sub(SEARCH_LIMIT),
                        SEARCH_LIMIT
                    )))
                })
        };
        let can_save = !search.is_empty() && !search.over;
        // What each piece of the search finds, as on the Waystones builder: behind a link, under the search.
        let show_pieces = SHOW_PIECES.with(|s| s.get());
        let pieces = (!search.is_empty()).then(|| {
            let rows: Vec<Div> = if show_pieces {
                sel.pieces(lang())
                    .into_iter()
                    .map(|(term, what)| {
                        div()
                            .flex()
                            .items_start()
                            .gap(px(8.))
                            .text_size(px(11.))
                            .child(
                                div()
                                    .w(px(110.))
                                    .flex_none()
                                    .font_family(theme::FONT_MONO)
                                    .text_color(rgb(theme::gold()))
                                    .child(term),
                            )
                            .child(div().flex_1().min_w(px(0.)).text_color(rgb(theme::muted())).child(what))
                    })
                    .collect()
            } else {
                Vec::new()
            };
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(div().flex().child(link(
                    "mr-pieces",
                    if show_pieces { tr!("</> Hide what each piece finds") } else { tr!("</> What each piece finds") },
                    cx.listener(|_, _, _, cx| {
                        SHOW_PIECES.with(|s| s.set(!s.get()));
                        cx.notify();
                    }),
                )))
                .children(rows)
        });
        // Like the Vendor builder: the name and Save (or Update, Save as new and Cancel) right under the title, above
        // the search, so they stay in view and sit in the same place on every builder.
        let save_block = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .when_some(editing.as_ref(), |d, old| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .px(px(8.))
                        .py(px(5.))
                        .rounded(px(4.))
                        .bg(rgba(theme::with_alpha(theme::accent(), 0.12)))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .text_size(px(11.))
                                .text_color(rgb(theme::accent_hi()))
                                .child(tr!("Editing \"{}\" from the library.", old.name)),
                        ),
                )
            })
            // A new search: the name and Save on one line, so Save stays in view on a long panel. Editing: the name
            // on its own line, Update and Save as new under it. Left empty, the name proposed is said in full (it
            // can be longer than the box).
            .child(if can_save && editing.is_none() {
                div().flex().items_center().gap(px(6.)).child(div().flex_1().min_w(px(0.)).child(name_input)).child(
                    primary_button(
                        "mr-save",
                        tr!("Save"),
                        cx.listener(move |this, _, _, cx| this.mr_save(kind, false, cx)),
                    ),
                )
            } else {
                div().child(name_input)
            })
            .when(can_save && !typed_name, |d| {
                d.child(small_label(tr!("Saved as \"{}\" unless you type a name.", suggested)))
            })
            .when(editing.is_some(), |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_end()
                        .gap(px(6.))
                        .when(can_save && editing.is_some(), |d| {
                            d.child(primary_button(
                                "mr-update",
                                tr!("Update"),
                                cx.listener(move |this, _, _, cx| this.mr_save(kind, true, cx)),
                            ))
                            .child(button(
                                "mr-save",
                                tr!("Save as new"),
                                cx.listener(move |this, _, _, cx| this.mr_save(kind, false, cx)),
                            ))
                        })
                        // As in the library's editor: Cancel leaves the search as it was saved.
                        .when(editing.is_some(), |d| {
                            d.child(button(
                                "mr-cancel",
                                tr!("Cancel"),
                                cx.listener(|this, _, _, cx| {
                                    this.pages.mod_regex.editing = None;
                                    cx.notify();
                                }),
                            ))
                        }),
                )
            });
        panel()
            // "SEARCH", the noun: "Search" alone is the verb of the buttons elsewhere (section titles are upper case).
            .child(div().flex().items_center().child(div().flex_1().child(section_title(tr!("SEARCH")))).when(
                sel.has_selection(),
                |d| {
                    d.child(link(
                        "mr-clear",
                        tr!("Clear selection"),
                        cx.listener(move |this, _, _, cx| this.mr_reset(kind, cx)),
                    ))
                },
            ))
            .child(save_block)
            // Then the search, what it finds and is made of.
            .child(card)
            .children(pieces)
            .child(small_label(hint))
            .when(
                !sel.bases.is_empty()
                    || !sel.rarity.is_empty()
                    || !sel.mods.is_empty()
                    || sel.min_uses > 0
                    || sel.min_item_level > 0,
                |d| d.child(chips),
            )
    }

    /// Takes one pick out (a chip of the result).
    fn mr_remove(&mut self, kind: ModKind, id: &str, cx: &mut Context<Self>) {
        let (what, key) = id.split_once(':').unwrap_or((id, ""));
        match what {
            "b" => self.pages.mod_regex.sel_mut(kind).toggle_base(key),
            "r" => self.pages.mod_regex.sel_mut(kind).toggle_rarity(key),
            "m" => return self.mr_toggle_mod(kind, key, cx),
            "uses" => self.set_query(USES_KEY, "", cx),
            "ilvl" => self.set_query(ILVL_KEY, "", cx),
            _ => {}
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_numbers() {
        assert_eq!(number("", 100), 0);
        assert_eq!(number(" 12 ", 100), 12);
        assert_eq!(number("12.7", 100), 12);
        assert_eq!(number("-3", 100), 0);
        assert_eq!(number("500", 100), 100);
        assert_eq!(number("abc", 100), 0);
        assert_eq!(max_text(45.0), "45");
        assert_eq!(max_text(7.9), "7.9");
    }
}
