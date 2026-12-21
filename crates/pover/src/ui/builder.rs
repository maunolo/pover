//! Vendor regex builder: pick item types, then the modifiers to look for on each. Every type gets its own search, or
//! one search takes them all, ready to copy or to keep in the library (snippets from `pover_core::item_search`).

use std::collections::HashMap;

use gpui::prelude::FluentBuilder;
use gpui::{
    App, ClickEvent, Context, Div, ElementId, FontWeight, InteractiveElement, ParentElement, SharedString, Stateful,
    StatefulInteractiveElement, Styled, Window, div, px, rgb, rgba,
};
use pover_core::config::{BuilderMod, BuilderPicks, SavedSearch};
use pover_core::item_search::{
    ItemType, ModPick, ModSource, TypeSearch, catalog, joined_search, level_terms, saved_search,
};
use pover_core::map_search::SEARCH_LIMIT;
use pover_core::mod_regex::highest_roll;
use pover_core::tr;

use crate::theme;
use crate::ui::icons::icon;
use crate::ui::main_window::{MainWindow, RegexView};
use crate::ui::widgets::{
    button, chip, choice, icon_choice, link, panel, primary_button, regex_term_lines, section_title, tip,
};

/// What the builder holds while the window lives. Save turns it into saved searches, which keep these picks so
/// they can be opened here again.
#[derive(Debug, Default)]
pub(crate) struct BuilderState {
    /// Picked item types, in catalog order.
    pub types: Vec<String>,
    /// Type whose modifiers are listed.
    pub active: Option<String>,
    /// Picked modifiers of each type, in pick order.
    pub picks: HashMap<String, Vec<String>>,
    /// Every modifier must be on the item (one term each), instead of any one of them.
    pub all: bool,
    /// One search for every type (each still with its own modifiers), instead of one per type.
    pub joined: bool,
    /// Id of the saved search opened here: Update replaces it.
    pub editing: Option<String>,
    /// Every pick is shown as a chip, not only the first ones.
    pub chips_all: bool,
}

/// Chips shown before "+N more".
const CHIPS_SHOWN: usize = 8;

thread_local! {
    /// "What each piece finds" is open under the searches.
    static SHOW_PIECES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Picks as chips that wrap onto whole rows (never cut mid-row): the first ones, then "+N more" to see the rest (and
/// "Show fewer" back), so a long list can't push the search out of view.
pub(crate) fn pick_chips(
    id: &str,
    chips: Vec<Stateful<Div>>,
    all: bool,
    toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    let n = chips.len();
    // Never "+1 more": hiding one chip saves nothing, so that one is shown too.
    let more = Some(n.saturating_sub(CHIPS_SHOWN)).filter(|m| *m > 1).unwrap_or(0);
    let shown = if all { n } else { n.min(CHIPS_SHOWN) };
    let mut row = div().flex().flex_wrap().gap(px(4.)).children(chips.into_iter().take(shown));
    if more > 0 {
        let label = if all { tr!("Show fewer").to_string() } else { tr!("+{} more", more) };
        row = row.child(
            div()
                .id(ElementId::Name(format!("{id}:more").into()))
                .px(px(6.))
                .py(px(1.))
                .rounded(px(3.))
                .border_1()
                .border_color(rgb(theme::border()))
                .text_size(px(11.))
                .text_color(rgb(theme::accent_hi()))
                .cursor_pointer()
                .hover(|d| d.bg(rgb(theme::panel_hi())))
                .on_click(toggle)
                .child(label),
        );
    }
    row
}

impl BuilderState {
    pub fn toggle_type(&mut self, id: &str) {
        if let Some(i) = self.types.iter().position(|t| t == id) {
            self.types.remove(i);
            if self.active.as_deref() == Some(id) {
                self.active = self.types.first().cloned();
            }
        } else {
            self.types.push(id.to_string());
            self.types.sort_by_key(|t| catalog().types.iter().position(|c| &c.id == t));
            self.active = Some(id.to_string());
        }
    }

    pub fn toggle_mod(&mut self, type_id: &str, text: &str) {
        let list = self.picks.entry(type_id.to_string()).or_default();
        match list.iter().position(|t| t == text) {
            Some(i) => {
                list.remove(i);
            }
            None => list.push(text.to_string()),
        }
    }

    /// Adds a modifier to every picked type that can roll it. Returns how many types got it.
    pub fn add_everywhere(&mut self, text: &str) -> usize {
        let mut added = 0;
        for id in &self.types {
            let list = self.picks.entry(id.clone()).or_default();
            if catalog().get(id).is_some_and(|t| t.index_of(text).is_some()) && !list.iter().any(|t| t == text) {
                list.push(text.to_string());
                added += 1;
            }
        }
        added
    }

    /// The other picked types that can roll a modifier and don't have it yet (what "add everywhere" would add to).
    pub fn missing_on(&self, text: &str) -> Vec<&'static ItemType> {
        self.types
            .iter()
            .filter_map(|id| catalog().get(id))
            .filter(|t| t.index_of(text).is_some())
            .filter(|t| !self.picks.get(&t.id).is_some_and(|l| l.iter().any(|m| m == text)))
            .collect()
    }

    /// Picked modifiers of a type that it can roll (a search saved with older data may name others).
    pub fn picked(&self, type_id: &str) -> Vec<String> {
        let Some(t) = catalog().get(type_id) else { return Vec::new() };
        let list = self.picks.get(type_id).map(Vec::as_slice).unwrap_or_default();
        list.iter().filter(|m| t.index_of(m).is_some()).cloned().collect()
    }

    /// The joined search is on (it takes two types or more).
    pub fn joins(&self) -> bool {
        self.joined && self.types.len() > 1
    }
}

/// A type's name on its chip and title: Shields take the classes 1.0 split them into (Bucklers are a type of their
/// own).
fn type_label(t: &ItemType) -> String {
    if t.class == "Shields" { tr!("Tower & Crest Shields, Targes").to_string() } else { t.name.clone() }
}

/// A search card: one type's, the one of the type being edited (outlined), or the joined one.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Card {
    Plain,
    Active,
    Joined,
}

/// Keys of the level inputs.
const ILVL_KEY: &str = "bld-ilvl";
const REQ_KEY: &str = "bld-req";

/// Key of the minimum input of a picked modifier.
fn min_key(type_id: &str, text: &str) -> String {
    format!("bmin:{type_id}:{text}")
}

/// A modifier with a box to tick. Unlike the campaign check lines, a ticked one stands out instead of fading.
pub(crate) fn pick_line(
    id: impl Into<ElementId>,
    on: bool,
    text: impl Into<SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let boxed = div()
        .flex_none()
        .size(px(11.))
        .rounded(px(2.))
        .border_1()
        .border_color(rgb(if on { theme::accent() } else { theme::faint() }))
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(9.))
        .line_height(px(11.))
        .font_weight(FontWeight::BOLD)
        .text_color(rgb(theme::bg()))
        .when(on, |d| d.bg(rgb(theme::accent())).child("✓"));
    div()
        .id(id.into())
        .flex()
        .items_center()
        .gap(px(6.))
        .px(px(2.))
        .rounded(px(3.))
        .cursor_pointer()
        .text_size(px(12.))
        .hover(|d| d.bg(rgba(theme::with_alpha(theme::panel_hi(), 0.7))))
        .child(boxed)
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .text_color(rgb(if on { theme::accent_hi() } else { theme::text() }))
                .child(text.into()),
        )
        .on_click(on_click)
}

/// Title of the joined search: "Boots, Rings" (the name it is saved under), or how many types.
fn joined_title(types: &[&str]) -> String {
    if types.len() <= 3 { types.join(", ") } else { tr!("{} item types", types.len()) }
}

/// Name of a group of item types or classes ("Armour", "One-handed"...) in Pover's language.
pub(crate) fn group_name(group: &str) -> SharedString {
    let name = match group {
        "Armour" => tr!("Armour"),
        "Off-hand" => tr!("Off-hand"),
        "One-handed" => tr!("One-handed"),
        "Two-handed" => tr!("Two-handed"),
        "Weapons" => tr!("Weapons"),
        "Jewellery" => tr!("Jewellery"),
        "Jewels & flasks" => tr!("Jewels & flasks"),
        "Other" => tr!("Other"),
        _ => return SharedString::from(group.to_string()),
    };
    SharedString::from(name)
}

/// Name of the saved search: the typed one, else the types ("Boots, Rings").
fn save_name(typed: &str, types: &[&str]) -> String {
    match typed.trim() {
        "" if types.len() <= 3 => types.join(", "),
        "" => tr!("Custom search").into(),
        t => t.to_string(),
    }
}

impl MainWindow {
    /// Debug demo: boots and rings with a few modifiers and a minimum, in one search with `joined`.
    #[cfg(debug_assertions)]
    pub(crate) fn builder_demo(&mut self, joined: bool, cx: &mut Context<Self>) {
        let mut b = BuilderState { joined, ..Default::default() };
        b.toggle_type("rings");
        b.toggle_type("boots");
        let res = ["+#% to Fire Resistance", "+#% to Cold Resistance", "+#% to Lightning Resistance"];
        for text in ["+# to maximum Life", "#% increased Movement Speed"].into_iter().chain(res) {
            b.toggle_mod("boots", text);
        }
        for text in ["+# to maximum Life", "#% increased Rarity of Items found"].into_iter().chain(res) {
            b.toggle_mod("rings", text);
        }
        self.pages.builder = b;
        let levels = if joined { [("75", ILVL_KEY), ("65", REQ_KEY)].as_slice() } else { &[] };
        for (min, key) in levels {
            self.search_input(key, tr!("any"), cx);
            self.set_query(key, min, cx);
        }
        for (key, min) in
            [(min_key("boots", "+# to maximum Life"), "80"), (min_key("boots", "#% increased Movement Speed"), "25")]
        {
            self.search_input(&key, tr!("any"), cx);
            self.set_query(&key, min, cx);
        }
    }

    /// The picks as kept with a saved search: every picked type, or only `only`.
    fn builder_record(&self, only: Option<&str>, cx: &App) -> BuilderPicks {
        let b = &self.pages.builder;
        let level = |key: &str| self.query(key, cx).trim().parse::<u32>().ok().filter(|n| *n > 0);
        let types: Vec<String> = b.types.iter().filter(|t| only.is_none_or(|o| o == t.as_str())).cloned().collect();
        let picks = types
            .iter()
            .map(|t| {
                let mods = b
                    .picked(t)
                    .iter()
                    .map(|text| BuilderMod { text: text.clone(), min: self.builder_min(t, text, cx) })
                    .collect();
                (t.clone(), mods)
            })
            .collect();
        BuilderPicks {
            types,
            picks,
            all: b.all,
            joined: b.joined && only.is_none(),
            item_level: level(ILVL_KEY),
            max_required_level: level(REQ_KEY),
            mod_regex: None,
            waystone: None,
        }
    }

    /// Opens a saved search in the builder it was made in, with its picks; Update then replaces it. One typed by
    /// hand opens in the library.
    pub(crate) fn builder_open(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(search) = self.state.read(cx).config.regex.saved.iter().find(|s| s.id == id).cloned() else {
            return;
        };
        let Some(mut p) = search.builder.clone() else {
            self.pages.regex_edit = Some(search.id);
            self.pages.regex_view = RegexView::Library;
            cx.notify();
            return;
        };
        if let Some(w) = p.waystone.take() {
            self.waystone_open(&search, w, cx);
            return;
        }
        if let Some(sel) = p.mod_regex.take() {
            self.mod_regex_open(&search, sel, cx);
            return;
        }
        let mut b = BuilderState { all: p.all, joined: p.joined, editing: Some(search.id), ..Default::default() };
        // Types the game dropped since are left out.
        for t in p.types.iter().filter(|t| catalog().get(t).is_some()) {
            b.toggle_type(t);
        }
        b.active = b.types.first().cloned();
        let mut mins = Vec::new();
        for (t, mods) in &p.picks {
            let Some(item_type) = catalog().get(t) else { continue };
            for m in mods.iter().filter(|m| item_type.index_of(&m.text).is_some()) {
                b.picks.entry(t.clone()).or_default().push(m.text.clone());
                mins.push((min_key(t, &m.text), m.min.map(|n| n.to_string()).unwrap_or_default()));
            }
        }
        self.pages.builder = b;
        let levels = [(ILVL_KEY, p.item_level), (REQ_KEY, p.max_required_level)];
        for (key, value) in levels.iter().map(|(k, v)| (k.to_string(), v.map(|n| n.to_string()).unwrap_or_default())) {
            self.search_input(&key, tr!("any"), cx);
            self.set_query(&key, &value, cx);
        }
        for (key, value) in mins {
            self.search_input(&key, tr!("any"), cx);
            self.set_query(&key, &value, cx);
        }
        self.search_input("builder-name", tr!("Name (optional)"), cx);
        self.set_query("builder-name", &search.name, cx);
        self.pages.regex_view = RegexView::Vendor;
        cx.notify();
    }

    /// The saved search opened here, if it still exists.
    fn builder_editing(&self, cx: &App) -> Option<SavedSearch> {
        let id = self.pages.builder.editing.as_deref()?;
        self.state.read(cx).config.regex.saved.iter().find(|s| s.id == id).cloned()
    }

    /// Replaces the saved search opened here with the current picks, keeping its place, star and category.
    fn builder_update(&mut self, cx: &mut Context<Self>) {
        let Some(old) = self.builder_editing(cx) else { return };
        let searches = self.builder_searches(cx);
        if searches.is_empty() {
            return;
        }
        let names: Vec<&str> = searches.iter().map(|(t, _)| t.name.as_str()).collect();
        let name = save_name(&self.query("builder-name", cx), &names);
        let variants = match self.builder_joined(cx) {
            Some(joined) if joined.too_long() => return,
            Some(joined) => vec![joined.text],
            None => searches.iter().map(|(_, s)| s.text.clone()).collect(),
        };
        let builder = Some(self.builder_record(None, cx));
        self.state.update(cx, |s, cx| {
            if let Some(x) = s.config.regex.saved.iter_mut().find(|x| x.id == old.id) {
                x.name = name;
                x.variants = variants;
                x.builder = builder;
            }
            s.config_changed(cx);
        });
        self.toast(tr!("Updated \"{}\" in the library.", old.name), theme::good(), cx);
    }

    /// Minimum typed for a picked modifier (none when empty or 0).
    fn builder_min(&self, type_id: &str, text: &str, cx: &App) -> Option<u32> {
        self.query(&min_key(type_id, text), cx).trim().parse().ok().filter(|n| *n > 0)
    }

    /// The picks of every picked type, with their minimums.
    fn builder_picks(&self, cx: &App) -> Vec<(&'static ItemType, Vec<ModPick>)> {
        let b = &self.pages.builder;
        b.types
            .iter()
            .filter_map(|id| catalog().get(id))
            .map(|t| {
                let picks = b
                    .picked(&t.id)
                    .iter()
                    .map(|text| ModPick { text: text.clone(), min: self.builder_min(&t.id, text, cx) })
                    .collect();
                (t, picks)
            })
            .collect()
    }

    /// The search of every picked type.
    fn builder_searches(&self, cx: &App) -> Vec<(&'static ItemType, TypeSearch)> {
        let all = self.pages.builder.all;
        let levels = self.builder_levels(cx);
        self.builder_picks(cx).into_iter().map(|(t, picks)| (t, t.search(&picks, all).with_terms(&levels))).collect()
    }

    /// The one search for every picked type, when it is on.
    fn builder_joined(&self, cx: &App) -> Option<TypeSearch> {
        let b = &self.pages.builder;
        b.joins().then(|| joined_search(&self.builder_picks(cx), b.all).with_terms(&self.builder_levels(cx)))
    }

    /// Terms for the typed minimum item level and maximum required level.
    fn builder_levels(&self, cx: &App) -> Vec<String> {
        let level = |key: &str| self.query(key, cx).trim().parse::<u32>().ok().filter(|n| *n > 0);
        level_terms(level(ILVL_KEY), level(REQ_KEY))
    }

    /// Saves the searches: one saved search with a variant per type (or the joined search), or one per type
    /// (`each`).
    pub(crate) fn builder_save(&mut self, each: bool, cx: &mut Context<Self>) {
        let searches = self.builder_searches(cx);
        if searches.is_empty() {
            return;
        }
        let typed = self.query("builder-name", cx);
        let names: Vec<&str> = searches.iter().map(|(t, _)| t.name.as_str()).collect();
        let with_picks = |mut s: SavedSearch, picks: BuilderPicks| {
            s.builder = Some(picks);
            s
        };
        if !each && self.builder_joined(cx).is_some_and(|s| s.too_long()) {
            return;
        }
        let new: Vec<SavedSearch> = if let Some(joined) = self.builder_joined(cx).filter(|_| !each) {
            vec![with_picks(saved_search(&save_name(&typed, &names), vec![joined.text]), self.builder_record(None, cx))]
        } else if each {
            searches
                .iter()
                .map(|(t, s)| {
                    let name = if typed.trim().is_empty() {
                        t.name.clone()
                    } else {
                        format!("{} · {}", typed.trim(), t.name)
                    };
                    with_picks(saved_search(&name, vec![s.text.clone()]), self.builder_record(Some(&t.id), cx))
                })
                .collect()
        } else {
            let variants = searches.iter().map(|(_, s)| s.text.clone()).collect();
            vec![with_picks(saved_search(&save_name(&typed, &names), variants), self.builder_record(None, cx))]
        };
        let n = new.len();
        self.state.update(cx, |s, cx| {
            for (k, x) in new.into_iter().enumerate() {
                s.config.regex.saved.insert(k, x);
            }
            s.config_changed(cx);
        });
        let msg =
            if n == 1 { tr!("Saved to the library.").to_string() } else { tr!("Saved {} searches to the library.", n) };
        self.toast(msg, theme::good(), cx);
    }

    pub(crate) fn builder_view(&mut self, cx: &mut Context<Self>) -> Div {
        let types_panel = self.builder_types(cx);
        let mut view = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(div().text_size(px(12.)).text_color(rgb(theme::muted())).child(tr!(
                "Pick item types, then the modifiers to look for on each. Every type gets its own search, or join them into one. Copy and paste in the stash or vendor search (Ctrl+F, Ctrl+V), or save them."
            )))
            .child(types_panel);
        if self.pages.builder.types.is_empty() {
            return view.child(
                div()
                    .py(px(12.))
                    .text_size(px(12.))
                    .text_color(rgb(theme::faint()))
                    .child(tr!("Pick one or more item types above.")),
            );
        }
        let mods = self.builder_mods(cx);
        let results = self.builder_results(cx);
        view = view.child(
            div()
                .flex()
                .flex_wrap()
                .items_start()
                .gap(px(8.))
                .child(div().flex_1().min_w(px(340.)).child(mods))
                .child(div().w(px(330.)).flex_none().child(results)),
        );
        view
    }

    /// Item type chips by group, with their icons.
    fn builder_types(&mut self, cx: &mut Context<Self>) -> Div {
        let b = &self.pages.builder;
        let rows: Vec<Div> = catalog()
            .groups
            .iter()
            .map(|g| {
                let chips = catalog().types.iter().filter(|t| &t.group == g).map(|t| {
                    let on = b.types.contains(&t.id);
                    let n = b.picked(&t.id).len();
                    let name = if t.upcoming { tr!("{} (new)", type_label(t)) } else { type_label(t) };
                    let label = if on && n > 0 { format!("{name} · {n}") } else { name };
                    let id = t.id.clone();
                    icon_choice(
                        ElementId::Name(format!("bt:{}", t.id).into()),
                        icon(&t.name),
                        label,
                        on,
                        cx.listener(move |this, _, _, cx| {
                            this.pages.builder.toggle_type(&id);
                            cx.notify();
                        }),
                    )
                });
                div()
                    .flex()
                    .items_start()
                    .gap(px(8.))
                    .child(
                        div()
                            .w(px(100.))
                            .flex_none()
                            .pt(px(4.))
                            .text_size(px(11.))
                            .text_color(rgb(theme::faint()))
                            .child(group_name(g)),
                    )
                    .child(div().flex_1().flex().flex_wrap().gap(px(4.)).children(chips))
            })
            .collect();
        panel().child(section_title(tr!("Item types"))).children(rows)
    }

    /// Modifier list of the type being edited, with the type tabs and a filter.
    fn builder_mods(&mut self, cx: &mut Context<Self>) -> Div {
        let filter = self.search_input("builder", tr!("Filter modifiers…"), cx);
        let q = self.query("builder", cx).trim().to_lowercase();
        let b = &self.pages.builder;
        let Some(t) = b.active.as_deref().and_then(|id| catalog().get(id)) else {
            return panel();
        };
        let multi = b.types.len() > 1;
        let tabs =
            div().flex().flex_wrap().gap(px(4.)).children(b.types.iter().filter_map(|id| catalog().get(id)).map(|x| {
                let id = x.id.clone();
                choice(
                    ElementId::Name(format!("btab:{}", x.id).into()),
                    type_label(x),
                    x.id == t.id,
                    cx.listener(move |this, _, _, cx| {
                        this.pages.builder.active = Some(id.clone());
                        cx.notify();
                    }),
                )
            }));
        let picked: Vec<String> = b.picked(&t.id).to_vec();
        let all = b.all;
        // Any or all of the picks: in the modifiers' header, as on the other builders.
        let mode = div()
            .id("bld-mode")
            .flex()
            .gap(px(4.))
            .children([(false, tr!("Any")), (true, tr!("All"))].map(|(on, label)| {
                choice(
                    if on { "bld-all" } else { "bld-any" },
                    label,
                    all == on,
                    cx.listener(move |this, _, _, cx| {
                        this.pages.builder.all = on;
                        cx.notify();
                    }),
                )
            }))
            // Why there is no "one prefix and one suffix" here, when the other builders have it.
            .tooltip(tip(vec![
                tr!("Any: items with at least one pick. All: items with every pick.").into(),
                tr!("No prefix-and-suffix choice here: the modifiers of these item types aren't split into prefixes and suffixes in Pover's list.").into(),
            ]));
        let mut list = div().flex().flex_col().gap(px(1.));
        let mut group = None;
        let mut shown = 0;
        for (i, m) in t.mods.iter().enumerate() {
            if !q.is_empty() && !m.text.to_lowercase().contains(&q) && !m.group.label().to_lowercase().contains(&q) {
                continue;
            }
            if group != Some(m.group) {
                group = Some(m.group);
                list = list.child(section_title(m.group.label()).pt(px(6.)));
            }
            shown += 1;
            let on = picked.contains(&m.text);
            list = list.child(self.builder_row(t, i, on, multi, cx));
        }
        if shown == 0 {
            list = list.child(
                div().py(px(8.)).text_size(px(12.)).text_color(rgb(theme::faint())).child(tr!("No modifier matches.")),
            );
        }

        panel()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(section_title(tr!("Modifiers on {}", type_label(t))))
                    .when(t.upcoming, |d| d.child(chip(tr!("next league"), theme::warn())))
                    .child(
                        div().text_size(px(11.)).text_color(rgb(theme::faint())).child(tr!("{} picked", picked.len())),
                    )
                    .child(div().flex_1())
                    .child(mode),
            )
            .when(t.upcoming, |d| {
                d.child(div().text_size(px(11.)).text_color(rgb(theme::muted())).child(tr!(
                    "{} come with the next league. These modifiers are from the game files and may change at launch.",
                    t.name
                )))
            })
            // What Any or All finds, beside the switch (the searches column stays short enough for its first view).
            .child(div().text_size(px(11.)).text_color(rgb(theme::faint())).child(if all {
                tr!("All: items with every picked modifier.")
            } else {
                tr!("Any: items with at least one picked modifier.")
            }))
            .when(multi, |d| d.child(tabs))
            .child(filter)
            .child(list)
    }

    /// One modifier: tick to pick; picked ones get a minimum (whole numbers), "all types" and their snippet.
    fn builder_row(&mut self, t: &'static ItemType, i: usize, on: bool, multi: bool, cx: &mut Context<Self>) -> Div {
        let m = &t.mods[i];
        let (tid, text) = (t.id.clone(), m.text.clone());
        let check = pick_line(
            ElementId::Name(format!("bm:{}:{i}", t.id).into()),
            on,
            m.text.clone(),
            cx.listener(move |this, _, _, cx| {
                this.pages.builder.toggle_mod(&tid, &text);
                cx.notify();
            }),
        );
        let mut row =
            div().flex().items_center().gap(px(6.)).min_h(px(22.)).child(div().flex_1().min_w(px(0.)).child(check));
        // What the tag means on hover: the search finds these lines like any other.
        let tag = |what: &str, label: &'static str, color: u32, why: &'static str| {
            div()
                .id(ElementId::Name(format!("bsrc:{}:{i}:{what}", t.id).into()))
                .child(chip(label, color))
                .tooltip(tip(vec![why.into(), tr!("The search finds it like any other line.").into()]))
        };
        row = match m.source {
            ModSource::Desecrated => row.child(tag(
                "d",
                tr!("desecrated"),
                theme::tag_town(),
                tr!("Only from desecrating with an abyssal bone (Abyss)."),
            )),
            ModSource::Essence => row.child(tag("e", tr!("essence"), theme::info(), tr!("Only from an essence."))),
            ModSource::Normal => row,
        };
        if !on {
            return row;
        }
        // Fixed columns (min, all types) so they line up from one modifier to the next. The piece of the search each
        // pick makes is listed under the searches ("What each piece finds"), not on every row.
        // A minimum: "≥" before the box, empty for any (as every level and minimum box on the page says).
        let mut min = div().w(px(78.)).flex_none().flex().items_center().gap(px(4.));
        // "up to" the highest roll, as the Item bases, Tablets and Relics builders say (blank when not known).
        let mut up_to = div().w(px(56.)).flex_none().text_size(px(11.)).text_color(rgb(theme::faint()));
        if t.min_token(i, 1).is_some() {
            min = min
                .child(div().text_size(px(11.)).text_color(rgb(theme::faint())).child("≥"))
                .child(div().flex_1().child(self.search_input(&min_key(&t.id, &m.text), tr!("any"), cx)));
            if let Some(max) = highest_roll(&t.id, &m.text) {
                let max = if max.fract() == 0. { format!("{max:.0}") } else { format!("{max}") };
                up_to = up_to.child(tr!("up to {}", max));
            }
        }
        row = row.child(min).child(up_to);
        // A small action, framed like one: it adds the modifier to the other picked types that can roll it, named
        // ("+ Rings") or counted; once it is on all of them, a quiet "✓ on 2 types".
        let mut everywhere = div().w(px(92.)).flex_none().flex().justify_end();
        if multi {
            let missing = self.pages.builder.missing_on(&m.text);
            let here_min = self.query(&min_key(&t.id, &m.text), cx).trim().to_string();
            if missing.is_empty() {
                // Said as what it is: picked on these types (named on hover, each with its own minimum), every picked
                // one that can roll it. Each type keeps its own minimum, so when they differ the row says so and
                // offers to use this one everywhere.
                let b = &self.pages.builder;
                let on: Vec<(String, String)> = b
                    .types
                    .iter()
                    .filter_map(|id| catalog().get(id))
                    .filter(|x| b.picked(&x.id).contains(&m.text))
                    .map(|x| (x.id.clone(), type_label(x)))
                    .collect();
                let mins: Vec<String> =
                    on.iter().map(|(id, _)| self.query(&min_key(id, &m.text), cx).trim().to_string()).collect();
                let same = mins.iter().all(|v| *v == here_min);
                let mut lines = vec![SharedString::from(tr!("Picked on:"))];
                for ((_, name), v) in on.iter().zip(&mins) {
                    let min = if v.is_empty() { tr!("any").to_string() } else { format!("≥ {v}") };
                    lines.push(format!("{name}: {min}").into());
                }
                lines.push(tr!("Each type keeps its own minimum.").into());
                // This minimum fits on every type (none of them rolls lower at most).
                let fits = here_min
                    .parse::<f64>()
                    .is_ok_and(|v| on.iter().all(|(id, _)| highest_roll(id, &m.text).is_none_or(|max| max >= v)));
                if on.len() > 1 && !same && fits {
                    let ids: Vec<String> = on.iter().map(|(id, _)| id.clone()).collect();
                    let (text, value) = (m.text.clone(), here_min.clone());
                    everywhere = everywhere.child(
                        button(
                            ElementId::Name(format!("ball:{}:{i}", t.id).into()),
                            tr!("Use {} on all types", here_min),
                            cx.listener(move |this, _, _, cx| {
                                for id in &ids {
                                    this.search_input(&min_key(id, &text), tr!("any"), cx);
                                    this.set_query(&min_key(id, &text), &value, cx);
                                }
                                cx.notify();
                            }),
                        )
                        .text_size(px(11.))
                        .px(px(6.))
                        .py(px(1.))
                        .tooltip(tip(lines)),
                    );
                } else {
                    let label = if on.len() <= 1 {
                        tr!("✓ only here").to_string()
                    } else if same {
                        tr!("✓ on {} types", on.len())
                    } else {
                        tr!("own minimums").to_string()
                    };
                    everywhere = everywhere.child(
                        div()
                            .id(ElementId::Name(format!("ball:{}:{i}", t.id).into()))
                            .text_size(px(11.))
                            .text_color(rgb(theme::muted()))
                            .child(label)
                            .tooltip(tip(lines)),
                    );
                }
            } else {
                let names: Vec<SharedString> = missing.iter().map(|t| SharedString::from(type_label(t))).collect();
                let label = match missing.as_slice() {
                    [one] if type_label(one).chars().count() <= 9 => format!("+ {}", type_label(one)),
                    [_] => tr!("+ 1 type").to_string(),
                    more => tr!("+ {} types", more.len()),
                };
                let text = m.text.clone();
                let mut lines = vec![SharedString::from(tr!("Also pick it on:"))];
                lines.extend(names);
                // The same minimum goes with it where the type can roll that high (any value elsewhere).
                let v = here_min.parse::<f64>().ok();
                let ids: Vec<String> = missing
                    .iter()
                    .filter(|x| v.is_some_and(|v| highest_roll(&x.id, &m.text).is_none_or(|max| max >= v)))
                    .map(|x| x.id.clone())
                    .collect();
                lines.push(if ids.is_empty() {
                    tr!("With any value.").into()
                } else {
                    tr!("With the same minimum (≥ {}) where it can roll that high.", here_min).into()
                });
                let value = here_min.clone();
                everywhere = everywhere.child(
                    button(
                        ElementId::Name(format!("ball:{}:{i}", t.id).into()),
                        label,
                        cx.listener(move |this, _, _, cx| {
                            for id in &ids {
                                this.search_input(&min_key(id, &text), tr!("any"), cx);
                                this.set_query(&min_key(id, &text), &value, cx);
                            }
                            let n = this.pages.builder.add_everywhere(&text);
                            let msg = match n {
                                1 => tr!("Added to 1 more type.").to_string(),
                                n => tr!("Added to {} more types.", n),
                            };
                            this.toast(msg, theme::good(), cx);
                            cx.notify();
                        }),
                    )
                    .text_size(px(11.))
                    .px(px(6.))
                    .py(px(1.))
                    .tooltip(tip(lines)),
                );
            }
        }
        row.child(everywhere)
    }

    /// One search, ready to copy: title, length, the text and what is wrong with it.
    fn search_card(
        &mut self,
        id: String,
        title: String,
        s: &TypeSearch,
        none: String,
        card: Card,
        cx: &mut Context<Self>,
    ) -> Div {
        let text = s.text.clone();
        let len = s.len();
        let over = len.saturating_sub(SEARCH_LIMIT);
        // At the limit or close to it: the next pick may not fit.
        let near = !s.too_long() && len + 10 >= SEARCH_LIMIT;
        let border = if s.too_long() {
            theme::danger()
        } else if card == Card::Active {
            theme::accent()
        } else {
            theme::border()
        };
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .p(px(8.))
            .rounded(px(4.))
            .border_1()
            .border_color(rgb(border))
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
                            .child(title),
                    )
                    .child(
                        div()
                            .font_family(theme::FONT_MONO)
                            .text_size(px(10.))
                            .text_color(rgb(if s.too_long() {
                                theme::danger()
                            } else if near {
                                theme::warn()
                            } else {
                                theme::faint()
                            }))
                            .child(format!("{len}/{SEARCH_LIMIT}")),
                    )
                    // At the limit: said beside the count, in the card's first line (a line under the text would fall
                    // below the window's edge with the editing controls open), the whole of it on hover.
                    .when(near, |d| {
                        d.child(
                            div()
                                .id(ElementId::Name(format!("{id}:near").into()))
                                .flex_none()
                                .text_size(px(11.))
                                .text_color(rgb(theme::warn()))
                                .child(tr!("at the limit"))
                                .tooltip(tip(vec![if card == Card::Joined {
                                    tr!("At the game's limit: one more pick will make it too long, then split it into a search per type.")
                                } else {
                                    tr!("At the game's limit: one more pick will make it too long.")
                                }
                                .into()])),
                        )
                    })
                    // Over the limit the game cuts the search: copying it is still possible, but said plainly.
                    .child(button(
                        ElementId::Name(id.into()),
                        if s.too_long() { tr!("Copy anyway") } else { tr!("Copy") },
                        cx.listener(move |this, _, _, cx| this.copy_search(text.clone(), cx)),
                    )),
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
                    .child(regex_term_lines(&s.text)),
            )
            // At the limit but not over: the whole of every pick is in it (the builder never drops one to fit).
            .when(near, |d| {
                d.child(div().text_size(px(11.)).text_color(rgb(theme::faint())).child(tr!("Nothing left out: every pick fits.")))
            })
            .when(s.mods == 0, |d| d.child(div().text_size(px(11.)).text_color(rgb(theme::faint())).child(none)))
            // How far over, what to drop, and (joined) the way out: a search per type.
            .when(s.too_long(), |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(div().flex_1().min_w_0().text_size(px(11.)).text_color(rgb(theme::danger())).child(
                            if card == Card::Joined {
                                tr!(
                                    "{} characters over the game's {}: the game would cut the end off. Take out a pick or a type, or split it into a search per type.",
                                    over,
                                    SEARCH_LIMIT
                                )
                            } else {
                                tr!(
                                    "{} characters over the game's {}: the game would cut the end off. Take out a pick, or set the levels to any.",
                                    over,
                                    SEARCH_LIMIT
                                )
                            },
                        ))
                        .when(card == Card::Joined, |d| {
                            d.child(button(
                                "bld-split",
                                tr!("Split into separate"),
                                cx.listener(|this, _, _, cx| {
                                    this.pages.builder.joined = false;
                                    cx.notify();
                                }),
                            ))
                        }),
                )
            })
    }

    /// The search of each picked type (or the joined one), the any/all and per type/joined switches, and saving.
    fn builder_results(&mut self, cx: &mut Context<Self>) -> Div {
        let name_input = self.search_input("builder-name", tr!("Name (optional)"), cx);
        let label = |text: &'static str| div().text_size(px(11.)).text_color(rgb(theme::faint())).child(text);
        // The two levels share a line, or take one each when their labels are too long for it. The boxes are as
        // wide as the input is at least.
        let level = |text: &'static str, input| {
            div().flex().items_center().gap(px(6.)).child(label(text)).child(div().w(px(60.)).flex_none().child(input))
        };
        let levels = div()
            .flex()
            .flex_wrap()
            .justify_between()
            .gap(px(6.))
            .child(level(tr!("Min item level"), self.search_input(ILVL_KEY, tr!("any"), cx)))
            .child(level(tr!("Max required level"), self.search_input(REQ_KEY, tr!("any"), cx)));
        let editing = self.builder_editing(cx);
        let b = &self.pages.builder;
        let (joined, multi) = (b.joins(), b.types.len() > 1);
        let searches = self.builder_searches(cx);
        // A joined search over the game's limit can't be saved: pasted, the game would cut its end off.
        let blocked = self.builder_joined(cx).is_some_and(|s| s.too_long());
        // Left empty, the name it gets, as the other builders say it.
        let suggested = (!searches.is_empty() && self.query("builder-name", cx).trim().is_empty()).then(|| {
            let names: Vec<&str> = searches.iter().map(|(t, _)| t.name.as_str()).collect();
            save_name("", &names)
        });
        let switch = |a: (&'static str, &'static str, bool),
                      b: (&'static str, &'static str, bool),
                      set: fn(&mut BuilderState, bool),
                      cx: &mut Context<Self>| {
            div()
                .flex()
                .gap(px(4.))
                .child(choice(
                    a.0,
                    a.1,
                    a.2,
                    cx.listener(move |this, _, _, cx| {
                        set(&mut this.pages.builder, false);
                        cx.notify();
                    }),
                ))
                .child(choice(
                    b.0,
                    b.1,
                    b.2,
                    cx.listener(move |this, _, _, cx| {
                        set(&mut this.pages.builder, true);
                        cx.notify();
                    }),
                ))
        };
        // What each way does, on hover: the cards under it show the result (one per type, or one for all).
        let join = switch(
            ("bld-each", tr!("Separate"), !joined),
            ("bld-joined", tr!("Joined"), joined),
            |b, on| b.joined = on,
            cx,
        )
        .id("bld-join")
        .tooltip(tip(vec![
            tr!("Separate: a search for each type.").into(),
            tr!("Joined: one search for every type, each with its own modifiers.").into(),
        ]));
        let active = b.active.clone();
        let cards: Vec<Div> = match self.builder_joined(cx) {
            Some(s) => {
                let names: Vec<&str> = searches.iter().map(|(t, _)| t.name.as_str()).collect();
                let title = joined_title(&names);
                let none = tr!("No modifiers picked: this finds every item of these types.").to_string();
                vec![self.search_card("bcopy:joined".into(), title, &s, none, Card::Joined, cx)]
            }
            None => {
                // In the types' own order, as the name and the chips list them: the type whose modifiers are listed
                // is outlined where it is (cards that jumped to the top on each pick were hard to find again).
                searches
                    .iter()
                    .map(|(t, s)| {
                        let none = tr!("No modifiers picked: this finds every {}.", t.name.to_lowercase());
                        let card =
                            if multi && active.as_deref() == Some(t.id.as_str()) { Card::Active } else { Card::Plain };
                        self.search_card(format!("bcopy:{}", t.id), type_label(t), s, none, card, cx)
                    })
                    .collect()
            }
        };
        // What is picked, as on the other builders: each type and each modifier (with its minimum), a click takes
        // it out.
        let mut picked: Vec<(String, String, u32)> = Vec::new();
        for (t, picks) in self.builder_picks(cx) {
            picked.push((format!("t:{}", t.id), type_label(t), theme::accent()));
            for p in picks {
                let text = match p.min {
                    Some(n) => tr!("{} (min. {})", p.text, n),
                    None if p.text.contains('#') => tr!("{} (any)", p.text),
                    None => p.text.clone(),
                };
                picked.push((format!("m:{}:{}", t.id, p.text), text, theme::muted()));
            }
        }
        let chips = picked
            .into_iter()
            .map(|(id, text, color)| {
                let key = id.clone();
                chip(format!("{text}  ✕"), color)
                    .max_w_full()
                    .id(ElementId::Name(format!("bldx:{id}").into()))
                    .cursor_pointer()
                    .hover(|d| d.text_color(rgb(theme::text())))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(t) = key.strip_prefix("t:") {
                            this.pages.builder.toggle_type(t);
                        } else if let Some((t, m)) = key.strip_prefix("m:").and_then(|k| k.split_once(':')) {
                            this.pages.builder.toggle_mod(t, m);
                        }
                        cx.notify();
                    }))
            })
            .collect();
        let picked_chips = pick_chips(
            "bld-chips",
            chips,
            self.pages.builder.chips_all,
            cx.listener(|this, _, _, cx| {
                this.pages.builder.chips_all = !this.pages.builder.chips_all;
                cx.notify();
            }),
        );
        // Each pick's piece of the search beside its modifier, to check what a short piece like "ze i" finds.
        let show_pieces = SHOW_PIECES.with(|s| s.get());
        let mut piece_rows: Vec<Div> = Vec::new();
        if show_pieces {
            for (t, picks) in self.builder_picks(cx) {
                for p in picks {
                    let Some(i) = t.mods.iter().position(|m| m.text == p.text) else { continue };
                    let term = p.min.and_then(|n| t.min_token(i, n)).or_else(|| t.token(i).map(str::to_string));
                    let Some(term) = term else { continue };
                    piece_rows.push(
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
                            .child(div().flex_1().min_w_0().text_color(rgb(theme::muted())).child(if multi {
                                format!("{} · {}", p.text, type_label(t))
                            } else {
                                p.text.clone()
                            })),
                    );
                }
            }
        }
        let pieces = div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(div().flex().child(link(
                "bld-pieces",
                if show_pieces { tr!("</> Hide what each piece finds") } else { tr!("</> What each piece finds") },
                cx.listener(|_, _, _, cx| {
                    SHOW_PIECES.with(|s| s.set(!s.get()));
                    cx.notify();
                }),
            )))
            .children(piece_rows);
        let editing_line = editing.as_ref().map(|old| {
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
                        .text_size(px(11.))
                        .text_color(rgb(theme::accent_hi()))
                        .child(tr!("Editing \"{}\" from the library.", old.name)),
                )
        });
        // As on the other builders: the searches at the top, what they find and are made of, then the name and Save.
        panel()
            .child(div().flex().items_center().child(div().flex_1().child(section_title(tr!("Searches")))).child(link(
                "bld-clear",
                tr!("Clear selection"),
                cx.listener(|this, _, _, cx| {
                    this.pages.builder = BuilderState::default();
                    this.set_query(ILVL_KEY, "", cx);
                    this.set_query(REQ_KEY, "", cx);
                    cx.notify();
                }),
            )))
            .when(multi, |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .child(
                            div().flex_1().text_size(px(11.)).text_color(rgb(theme::faint())).child(tr!("Item types")),
                        )
                        .child(join),
                )
            })
            // The levels and the name with Save before the searches: with several types the cards are tall, and Save
            // must stay in the first view. The cards follow, then what they find and are made of.
            .child(levels)
            .children(editing_line)
            .when(blocked, |d| {
                d.child(name_input.clone()).child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(div().flex_1().min_w_0().text_size(px(11.)).text_color(rgb(theme::danger())).child(tr!(
                            "Too long to save as one search. Save a search per type, or pick fewer modifiers."
                        )))
                        .child(primary_button(
                            "bld-save-split",
                            tr!("Save each"),
                            cx.listener(|this, _, _, cx| this.builder_save(true, cx)),
                        )),
                )
            })
            // Editing: the name on its own line, then Update, Save as new and Cancel, as in the library's editor.
            .when(!blocked && editing.is_some(), |d| {
                d.child(name_input.clone()).child(
                    div()
                        .flex()
                        .items_center()
                        .justify_end()
                        .gap(px(6.))
                        .child(primary_button(
                            "bld-update",
                            tr!("Update"),
                            cx.listener(|this, _, _, cx| this.builder_update(cx)),
                        ))
                        .child(button(
                            "bld-save",
                            tr!("Save as new"),
                            cx.listener(|this, _, _, cx| this.builder_save(false, cx)),
                        ))
                        .child(button(
                            "bld-cancel",
                            tr!("Cancel"),
                            cx.listener(|this, _, _, cx| {
                                this.pages.builder.editing = None;
                                cx.notify();
                            }),
                        )),
                )
            })
            // A new search: the name and Save on one line.
            .when(!blocked && editing.is_none(), |d| {
                d.child(
                    div().flex().items_center().gap(px(6.)).child(div().flex_1().min_w_0().child(name_input)).child(
                        primary_button(
                            "bld-save",
                            tr!("Save"),
                            cx.listener(|this, _, _, cx| this.builder_save(false, cx)),
                        ),
                    ),
                )
                .children(suggested.map(|name| {
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(theme::faint()))
                        .child(tr!("Saved as \"{}\" unless you type a name.", name))
                }))
            })
            .children(cards)
            .child(pieces)
            .child(picked_chips)
            .when(multi && !joined, |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(div().flex_1().min_w_0().text_size(px(11.)).text_color(rgb(theme::faint())).child(tr!(
                            "Save keeps one search with a variant per type. Or save a search for each type:"
                        )))
                        .child(button(
                            "bld-save-each",
                            tr!("Save each"),
                            cx.listener(|this, _, _, cx| this.builder_save(true, cx)),
                        )),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_types_and_modifiers() {
        let mut b = BuilderState::default();
        b.toggle_type("rings");
        b.toggle_type("boots");
        // Catalog order, the last picked is the one edited.
        assert_eq!(b.types, ["boots", "rings"]);
        assert_eq!(b.active.as_deref(), Some("boots"));
        b.toggle_mod("boots", "+# to maximum Life");
        b.toggle_mod("boots", "#% increased Movement Speed");
        b.toggle_mod("boots", "#% increased Movement Speed");
        assert_eq!(b.picked("boots"), ["+# to maximum Life"]);
        // Rings roll life too; movement speed is boots only.
        assert_eq!(b.add_everywhere("+# to maximum Life"), 1);
        assert_eq!(b.add_everywhere("+# to maximum Life"), 0);
        // Back on boots only.
        assert_eq!(b.add_everywhere("#% increased Movement Speed"), 1);
        assert_eq!(b.picked("boots"), ["+# to maximum Life", "#% increased Movement Speed"]);
        assert_eq!(b.picked("rings"), ["+# to maximum Life"]);
        b.toggle_type("boots");
        assert_eq!(b.active.as_deref(), Some("rings"));
        assert_eq!(save_name("", &["Boots", "Rings"]), "Boots, Rings");
        assert_eq!(save_name("", &["A", "B", "C", "D"]), "Custom search");
        assert_eq!(save_name(" Mine ", &["A"]), "Mine");
    }
}
