//! Economy page: poe.ninja prices by category, favorites, an item's history and what it is worth in the base
//! currencies.

use gpui::prelude::FluentBuilder;
use std::collections::HashMap;
use std::path::PathBuf;

use gpui::{
    AnyElement, App, ClickEvent, Context, Div, ElementId, Entity, FontWeight, InteractiveElement, IntoElement,
    ObjectFit, ParentElement, SharedString, StatefulInteractiveElement, Styled, StyledImage, Window, div, img, px, rgb,
    rgba,
};
use pover_core::ninja::{self, NinjaItem, Rates, value_label};
use pover_core::tr;
use pover_core::trade::{format_amount, format_number};

use crate::images::Picture;
use crate::market::Market;
use crate::state::Pover;
use crate::theme;
use crate::ui::main_window::MainWindow;
use crate::ui::widgets::{button, chip, choice, link, panel, section_title, tip};
use crate::win32::window::open_external;

thread_local! {
    /// The unit of the Value column: 0 each row in its clearest unit, 1 every row in exalted orbs, 2 in divine orbs.
    static VALUE_UNIT: std::cell::Cell<u8> = const { std::cell::Cell::new(1) };
}

/// Under this many traded, a big change may be a handful of trades: the row's trend is faded and says so.
const LOW_VOLUME: f64 = 100.0;

/// An amount of divine orbs for the table's columns: two decimals under 10 (so "0.50" and "0.53" line up), whole
/// and grouped from 10 up ("1,088"), two significant digits under 0.01.
fn div_label(d: f64) -> String {
    if d >= 10.0 {
        format_amount(d.round())
    } else if d >= 0.01 {
        format!("{d:.2}")
    } else {
        amount_label(d)
    }
}

/// A row's value and the same in the other unit, in the unit picked above the table.
fn values(divine: f64, rates: Option<Rates>, unit: u8) -> (String, Option<String>) {
    let ex = rates.filter(|r| r.exalted > 0.0).map(|r| divine * r.exalted);
    // Big amounts whole and grouped ("1,088 div"), small ones with their decimals.
    let amount_label = |v: f64| if v >= 100.0 { format_amount(v.round()) } else { amount_label(v) };
    match (unit, ex) {
        // Big amounts whole, small ones with their decimals (a few exalted orbs).
        (1, Some(ex)) => {
            let n = if ex >= 100.0 { format_amount(ex.round()) } else { amount_label(ex) };
            (format!("{n} ex"), (divine > 0.0).then(|| format!("{} div", div_label(divine))))
        }
        (2, Some(ex)) => {
            let n = if ex >= 100.0 { format_amount(ex.round()) } else { amount_label(ex) };
            (format!("{} div", div_label(divine)), (divine > 0.0).then(|| format!("{n} ex")))
        }
        _ => (value_label(divine, rates), other_unit(divine, rates)),
    }
}

/// A category name in sentence case, as the app's other labels ("Soul cores", "Forgemarks & Bloodmarks"). The game's
/// own item names keep their capital, as in game.
fn sentence_case(label: &str) -> String {
    const NAMES: [&str; 2] = ["Bloodmarks", "Forgemarks"];
    label
        .split(' ')
        .enumerate()
        .map(|(i, w)| {
            let mut c = w.chars();
            match c.next() {
                Some(f) if i > 0 && !NAMES.contains(&w) => f.to_lowercase().chain(c).collect(),
                _ => w.to_string(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Category chip for the player's starred items.
pub(crate) const FAVORITES: &str = "favorites";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EcoSort {
    Value,
    Change,
    Volume,
}

/// The items the table shows: the search's matches in every loaded category, the favorites, or the category's.
fn shown_items<'a>(m: &'a Market, query: &str, cat: &str, favorites: &[String], sort: EcoSort) -> Vec<&'a NinjaItem> {
    let mut items: Vec<&NinjaItem> = if !query.is_empty() {
        m.tables.values().flat_map(|(_, list)| list).filter(|i| i.name.to_lowercase().contains(query)).collect()
    } else if cat == FAVORITES {
        favorites.iter().filter_map(|id| m.ninja_item(id)).collect()
    } else {
        m.tables.get(cat).map(|(_, list)| list.iter().collect()).unwrap_or_default()
    };
    // By value or change, the items too thinly traded to trust go under the others (still in their order): one
    // trade at 95 div is no reason to top the list. Sorted by what's traded, they fall last anyway.
    match sort {
        EcoSort::Value => items.sort_by(|a, b| few_trades(a).cmp(&few_trades(b)).then(b.divine.total_cmp(&a.divine))),
        EcoSort::Change => items.sort_by(|a, b| {
            few_trades(a).cmp(&few_trades(b)).then(b.change.unwrap_or(0.0).total_cmp(&a.change.unwrap_or(0.0)))
        }),
        EcoSort::Volume => items.sort_by(|a, b| b.volume.total_cmp(&a.volume)),
    }
    items.truncate(200);
    items
}

/// An item's picture in a list, or an empty slot of the same size while it loads.
fn item_icon(pics: &HashMap<String, PathBuf>, name: &str, size: f32) -> AnyElement {
    match pics.get(name) {
        Some(f) => img(f.clone()).size(px(size)).flex_none().object_fit(ObjectFit::Contain).into_any_element(),
        None => div().size(px(size)).flex_none().into_any_element(),
    }
}

/// Small bar chart (sparkline, history).
fn bars(values: &[f64], width: f32, height: f32, color: u32) -> Div {
    let mut chart = div().w(px(width)).h(px(height)).flex().items_end().gap(px(1.));
    if values.is_empty() {
        return chart;
    }
    let (min, max) = values.iter().fold((f64::MAX, f64::MIN), |(lo, hi), v| (lo.min(*v), hi.max(*v)));
    let span = (max - min).max(f64::EPSILON);
    for v in values {
        let h = 1.0 + ((v - min) / span) as f32 * (height - 1.0);
        chart = chart.child(div().flex_1().h(px(h)).rounded_t(px(1.)).bg(rgba(theme::with_alpha(color, 0.75))));
    }
    chart
}

/// Like [`format_amount`] (thousands grouped, as in the table), with two significant digits under 0.01 (a chaos
/// orb in divine orbs).
fn amount_label(v: f64) -> String {
    if v > 0.0 && v < 0.01 {
        let digits = (-v.log10()).ceil() as usize + 1;
        format!("{v:.digits$}")
    } else {
        format_amount(v)
    }
}

/// A rate with its hundredths up to 100 ("11.03"): the figures beside it are worked out from it, so a reader who
/// divides one by the other gets the same answer (246 / 11.03 = 22.3, not 246 / 11 = 22.4).
fn rate_label(v: f64) -> String {
    if v.abs() < 100.0 {
        format!("{v:.2}").trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        format_amount(v)
    }
}

/// How many of it were traded: poe.ninja counts the volume in divine orbs.
fn traded(item: &NinjaItem) -> Option<f64> {
    (item.divine > 0.0 && item.volume > 0.0).then(|| item.volume / item.divine)
}

/// Too few trades for its change and history to mean much.
fn few_trades(item: &NinjaItem) -> bool {
    traded(item).is_some_and(|n| n < 3.0)
}

/// An amount in the unit [`value_label`] doesn't use: exalted orbs from 1 divine up, divine orbs below.
fn other_unit(divine: f64, rates: Option<Rates>) -> Option<String> {
    let r = rates.filter(|r| r.exalted > 0.0)?;
    if divine >= 1.0 {
        Some(format!("{} ex", format_amount((divine * r.exalted).round())))
    } else if divine > 0.0 {
        Some(format!("{} div", amount_label(divine)))
    } else {
        None
    }
}

/// A row's 7 days: poe.ninja's change from a week ago, day by day (in %), drawn as the price itself (1 + change)
/// from zero, so a 2% move stays flat and a 600% climb shows as one: every row on the same footing.
fn spark_bars(changes: &[f64], width: f32, height: f32, color: u32) -> Div {
    let mut chart = div().w(px(width)).h(px(height)).flex().items_end().gap(px(1.));
    let prices: Vec<f64> = changes.iter().map(|c| (1.0 + c / 100.0).max(0.0)).collect();
    let max = prices.iter().copied().fold(0.0, f64::max);
    if max <= 0.0 {
        return chart;
    }
    for p in prices {
        let h = 1.0 + (p / max) as f32 * (height - 1.0);
        chart = chart.child(div().flex_1().h(px(h)).rounded_t(px(1.)).bg(rgba(theme::with_alpha(color, 0.75))));
    }
    chart
}

/// "+12.5%", "-2.1%"; from 100% up whole numbers with separators ("+2,459%").
fn change_label(change: Option<f64>) -> (String, u32) {
    let text = |c: f64| {
        let sign = if c > 0.0 { "+" } else { "-" };
        if c.abs() >= 100.0 {
            format!("{sign}{}%", format_amount(c.abs().round()))
        } else {
            format!("{sign}{:.1}%", c.abs())
        }
    };
    match change {
        Some(c) if c.abs() < 0.05 => ("0.0%".into(), theme::muted()),
        Some(c) if c > 0.0 => (text(c), theme::good()),
        Some(c) => (text(c), theme::danger()),
        None => ("—".into(), theme::faint()),
    }
}

fn star(id: ElementId, on: bool, state: &Entity<Pover>, item_id: String) -> impl IntoElement {
    let state = state.clone();
    div()
        .id(id)
        .w(px(18.))
        .h(px(18.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(3.))
        .font_family(theme::FONT_SYMBOL)
        .text_size(px(14.))
        .cursor_pointer()
        .text_color(rgb(if on { theme::gold() } else { theme::muted() }))
        .hover(|d| d.text_color(rgb(theme::gold())).bg(rgb(theme::panel_hi())))
        .child(if on { "★" } else { "☆" })
        .on_click(move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
            cx.stop_propagation();
            state.update(cx, |s, cx| s.toggle_favorite_price(&item_id, cx));
        })
}

/// The picked item: value in each base currency, history and a link to poe.ninja.
fn detail(item: &NinjaItem, market: &Market, rates: Option<Rates>, league_slug: &str) -> Div {
    let mut card = panel()
        .w(px(270.))
        .child(
            div()
                .flex()
                .flex_col()
                .child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child(item.name.clone()))
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(theme::faint()))
                        .child(market.category_label(&item.category)),
                ),
        )
        .child(
            div()
                .font_family(theme::FONT_MONO)
                .text_size(px(20.))
                .font_weight(FontWeight::BOLD)
                .text_color(rgb(theme::gold()))
                .child(value_label(item.divine, rates)),
        );
    if let Some(r) = rates {
        let mut worth = vec![format!("{} div", format_amount(item.divine))];
        if r.exalted > 0.0 && item.id != "exalted" {
            worth.push(format!("{} ex", format_amount(item.divine * r.exalted)));
        }
        if r.chaos > 0.0 && item.id != "chaos" {
            worth.push(format!("{} chaos", format_amount(item.divine * r.chaos)));
        }
        card = card.child(div().text_size(px(12.)).text_color(rgb(theme::muted())).child(worth.join(" · ")));
        if item.divine > 0.0 && item.divine < 1.0 {
            card = card.child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(theme::muted()))
                    .child(tr!("1 divine buys {}", format_number(1.0 / item.divine))),
            );
        }
    }
    let (change, color) = change_label(item.change);
    card = card.child(
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .text_size(px(12.))
            .child(div().text_color(rgb(theme::faint())).child(tr!("Last 7 days")))
            .child(div().text_color(rgb(color)).child(change)),
    );

    card = card.child(section_title(tr!("History")));
    match market.history.get(&item.details_id) {
        Some(Ok(h)) if !h.points.is_empty() => {
            let recent: Vec<&(String, f64)> = h.points.iter().rev().take(60).rev().collect();
            let values: Vec<f64> = recent.iter().map(|(_, v)| *v).collect();
            let (lo, hi) = values.iter().fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(*v), b.max(*v)));
            let unit = if h.against == "divine" { "div" } else { h.against.as_str() };
            let first = recent.first().map(|p| p.0.clone()).unwrap_or_default();
            let last = recent.last().map(|p| p.0.clone()).unwrap_or_default();
            let trend = match (values.first(), values.last()) {
                (Some(a), Some(b)) if (b - a).abs() <= a.abs() * 0.0005 => theme::muted(),
                (Some(a), Some(b)) if b > a => theme::good(),
                _ => theme::danger(),
            };
            card = card
                .child(bars(&values, 248., 70., trend))
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .text_size(px(10.))
                        .text_color(rgb(theme::faint()))
                        .child(first)
                        .child(last),
                )
                .child(div().text_size(px(11.)).text_color(rgb(theme::muted())).child(tr!(
                    "Low {} · high {} {}",
                    format_number(lo),
                    format_number(hi),
                    unit
                )));
        }
        Some(Ok(_)) => {
            card = card.child(div().text_size(px(12.)).text_color(rgb(theme::faint())).child(tr!("No history yet.")))
        }
        Some(Err(err)) => {
            card = card.child(div().text_size(px(12.)).text_color(rgb(theme::danger())).child(err.clone()))
        }
        None if market.history_loading.contains(&item.details_id) => {
            card = card.child(div().text_size(px(12.)).text_color(rgb(theme::muted())).child(tr!("Loading…")))
        }
        None => {}
    }
    if !item.details_id.is_empty() {
        let url = ninja::item_page(league_slug, &item.category, &item.details_id);
        card = card.child(link("eco-site", tr!("Open on poe.ninja ↗"), move |_, _, _| open_external(&url)));
    }
    card
}

impl MainWindow {
    pub(crate) fn economy_page(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let search = self.search_input("economy", tr!("Search an item (e.g. divine, soul core, omen)"), cx);
        let query = self.query("economy", cx).trim().to_lowercase();
        // Empty, it converts 10: "1 Divine Orb" is already the first exchange rate beside it.
        let amount_input = self.search_input("eco-amount", "10", cx);
        let typed_amount = self.query("eco-amount", cx);
        // Pictures of the rows and the base currencies, by name: the exchange's (poe.ninja's items are the
        // exchange's), else poe.ninja's own.
        let pics: HashMap<String, PathBuf> = {
            let (cat, sort) = (self.pages.eco_cat.clone(), self.pages.eco_sort);
            self.state.update(cx, |s, cx| {
                let names: Vec<(String, Option<String>)> =
                    shown_items(&s.market, &query, &cat, &s.config.economy.favorites, sort)
                        .iter()
                        .map(|i| (i.name.clone(), i.image.clone()))
                        .collect();
                let wanted: Vec<(String, Picture)> = ["Divine Orb", "Exalted Orb", "Chaos Orb"]
                    .into_iter()
                    .map(|n| (n.to_string(), None))
                    .chain(names)
                    .map(|(n, image)| {
                        let p = s.currency_picture(&n, image.as_deref());
                        (n, p)
                    })
                    .collect();
                let files = s.small_pictures(&wanted.iter().map(|(_, p)| p.clone()).collect::<Vec<_>>(), cx);
                wanted.into_iter().filter_map(|(n, p)| Some((n, files.get(&p)?.clone()))).collect()
            })
        };
        let st = self.state.clone();
        let s = self.state.read(cx);
        // The page fills the window and the table's rows scroll inside it: its column headings stay in view.
        let page = div().id("economy-page").size_full().p(px(10.)).flex().flex_col().gap(px(8.));
        let title = div().text_size(px(15.)).font_weight(FontWeight::BOLD).child(tr!("Economy"));
        if !s.config.trade.enabled {
            return page.child(title).child(
                div()
                    .text_size(px(13.))
                    .text_color(rgb(theme::muted()))
                    .child(tr!("Prices are off. Turn on \"Price check and poe.ninja prices\" in Settings.")),
            );
        }
        let m = &s.market;
        let league = s.league();
        let slug = s.league_slug();
        let rates = m.rates;
        let favorites = &s.config.economy.favorites;
        let cat = self.pages.eco_cat.clone();

        // ---- header
        // When the prices are from, as a time of day; amber once older than the half-hour refresh.
        let (updated, stale) = match m.loaded_at() {
            Some(t) => {
                let age = t.elapsed();
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_millis() as u64);
                let at = now.saturating_sub(age.as_millis() as u64);
                let clock = crate::win32::shell::local_time(at)
                    .map(|(_, _, _, h, mi)| format!("{h:02}:{mi:02}"))
                    .unwrap_or_default();
                (tr!("updated {} · refreshed every 30 minutes", clock), age.as_secs() > 30 * 60)
            }
            None if !m.tables_loading.is_empty() => (tr!("loading…").to_string(), false),
            None => (String::new(), false),
        };
        let refresh = st.clone();
        let header = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(title)
            .child(chip(league.clone(), theme::muted()))
            .child(
                div()
                    .flex_1()
                    .text_size(px(11.))
                    .text_color(rgb(if stale { theme::warn() } else { theme::faint() }))
                    .child(format!("poe.ninja · {updated}")),
            )
            .child(link("eco-ninja", "poe.ninja ↗", |_, _, _| open_external("https://poe.ninja/poe2/economy")))
            .child(button("eco-refresh", tr!("Refresh"), move |_, _, cx| {
                refresh.update(cx, |s, cx| s.refresh_ninja(cx))
            }));

        // ---- base rates: one line per base currency, in the others
        let rate_line = |from: &str, parts: Vec<String>| {
            let value = |t: String| {
                div()
                    .font_family(theme::FONT_MONO)
                    .text_size(px(15.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(theme::gold()))
                    .child(t)
            };
            let mut line = div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(item_icon(&pics, from, 22.))
                .child(div().text_size(px(13.)).child(format!("1 {from}")))
                .child(div().text_color(rgb(theme::faint())).child("="));
            for (k, p) in parts.into_iter().enumerate() {
                if k > 0 {
                    line = line.child(div().text_color(rgb(theme::faint())).child("·"));
                }
                line = line.child(value(p));
            }
            line
        };
        let rate_cards = rates.filter(|r| r.exalted > 0.0).map(|r| {
            let mut divine = vec![format!("{} ex", format_amount(r.exalted))];
            if r.chaos > 0.0 {
                divine.push(format!("{} chaos", format_amount(r.chaos)));
            }
            div().flex().flex_col().gap(px(6.)).child(rate_line("Divine Orb", divine)).when(r.chaos > 0.0, |d| {
                d.child(rate_line("Chaos Orb", vec![format!("{} ex", rate_label(r.exalted / r.chaos))]))
            })
        });

        // ---- categories, in groups (a group wraps to the next line whole); favorites first once there are some
        let fav_chip = choice("eco-fav", tr!("★ Favorites ({})", favorites.len()), cat == FAVORITES, {
            cx.listener(|this, _, _, cx| {
                this.pages.eco_cat = FAVORITES.into();
                cx.notify();
            })
        })
        .into_any_element();
        let group_of = |kind: &str| match kind {
            "Currency" | "Fragments" | "Essences" | "Ritual" => 0,
            "Runes" | "SoulCores" | "Idols" => 1,
            "UncutGems" | "LineageSupportGems" => 2,
            _ => 3,
        };
        // The last group is the league mechanics' items (Delirium, Breach, Expedition…): "Mechanics", not "League"
        // (which would read as a league picker under the league's chip). Favorites sit beside the search box.
        let group_names = [tr!("General"), tr!("Socketables"), tr!("Gems"), tr!("Mechanics")];
        let mut grouped: [Vec<gpui::AnyElement>; 4] = Default::default();
        for (kind, label) in m.ninja_categories() {
            let loading = m.tables_loading.contains(&kind);
            let label = sentence_case(&label);
            let text = if loading { format!("{label} …") } else { label };
            let g = group_of(&kind);
            grouped[g].push(
                choice(ElementId::Name(format!("eco-c-{kind}").into()), text, cat == kind, {
                    let st = st.clone();
                    cx.listener(move |this, _, _, cx| {
                        this.pages.eco_cat = kind.clone();
                        this.pages.eco_pick = None;
                        st.update(cx, |s, cx| s.ensure_ninja(&kind, cx));
                        cx.notify();
                    })
                })
                .into_any_element(),
            );
        }
        // Every group with its label, the first one too ("General": currency, fragments, essences, omens).
        let cats = grouped.into_iter().zip(group_names).enumerate().filter(|(_, (c, _))| !c.is_empty()).map(
            |(_, (chips, name))| {
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(4.))
                    .child(
                        div().text_size(px(10.)).text_color(rgb(theme::faint())).mr(px(2.)).child(name.to_uppercase()),
                    )
                    .children(chips)
            },
        );

        // ---- rows
        let items = shown_items(m, &query, &cat, favorites, self.pages.eco_sort);
        let picked = self.pages.eco_pick.as_deref().and_then(|id| m.ninja_item(id));

        // ---- converter: an amount of one currency (or of the picked item) in the others
        let unit = self.pages.eco_unit.clone();
        // The currencies at the rates as shown beside it ("246 ex"), so 10 div reads 2,460 ex, not 2,459.
        let shown = |v: f64| format_amount(v).replace(',', "").parse::<f64>().ok().filter(|s| *s > 0.0).unwrap_or(v);
        let per_divine = |id: &str| -> Option<f64> {
            let r = rates.filter(|r| r.exalted > 0.0)?;
            match id {
                "divine" => Some(1.0),
                "exalted" => Some(1.0 / shown(r.exalted)),
                "chaos" => (r.chaos > 0.0).then(|| 1.0 / shown(r.chaos)),
                other => m.ninja_item(other).map(|i| i.divine).filter(|v| *v > 0.0),
            }
        };
        let mut units: Vec<(String, String)> = [("divine", "Divine"), ("exalted", "Exalted"), ("chaos", "Chaos")]
            .map(|(a, b)| (a.into(), b.into()))
            .into();
        for id in [Some(unit.as_str()), picked.map(|p| p.id.as_str())].into_iter().flatten() {
            if !units.iter().any(|(u, _)| u == id)
                && let Some(item) = m.ninja_item(id)
            {
                units.push((id.to_string(), item.name.clone()));
            }
        }
        let typed = typed_amount.trim().replace(',', ".");
        let amount = if typed.is_empty() {
            Some(10.0)
        } else {
            typed.parse::<f64>().ok().filter(|a| a.is_finite() && *a >= 0.0)
        };
        // 1 Divine Orb is already said on the left: the answer waits for an amount, another unit or an item.
        let asked = !typed.is_empty() && typed != "1" || unit != "divine" || picked.is_some();
        let (answer, answer_color) = match (amount, per_divine(&unit)) {
            (None, _) => (tr!("Type a number, like 2.5").to_string(), theme::warn()),
            (_, None) if rates.is_none() => (tr!("Loading prices…").to_string(), theme::muted()),
            (_, None) => (tr!("poe.ninja has no price for it.").to_string(), theme::faint()),
            (Some(a), Some(from)) => {
                let parts: Vec<String> = units
                    .iter()
                    .filter(|(id, _)| *id != unit)
                    .filter_map(|(id, name)| {
                        let n = amount_label(a * from / per_divine(id)?);
                        Some(match id.as_str() {
                            "divine" => format!("{n} div"),
                            "exalted" => format!("{n} ex"),
                            "chaos" => format!("{n} chaos"),
                            _ => format!("{n} × {name}"),
                        })
                    })
                    .collect();
                // The amount and the currency are typed and picked on the line above: the answer follows them.
                (parts.join(" · "), theme::gold())
            }
        };
        let unit_chips: Vec<_> = units
            .iter()
            .enumerate()
            .map(|(i, (id, name))| {
                let (on, id) = (*id == unit, id.clone());
                choice(
                    ("eco-unit", i),
                    name.clone(),
                    on,
                    cx.listener(move |this, _, _, cx| {
                        this.pages.eco_unit = id.clone();
                        cx.notify();
                    }),
                )
            })
            .collect();
        let converter = div()
            .w(px(440.))
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(section_title(tr!("Convert")))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(div().w(px(70.)).flex_none().child(amount_input))
                    .child(div().flex().flex_wrap().gap(px(4.)).children(unit_chips)),
            )
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(px(8.))
                    // Read in order: what is typed above, "=", then the answer (1 Divine Orb before anything is
                    // typed, so the box shows what it does).
                    .child(
                        div()
                            .w(px(70.))
                            .flex_none()
                            .flex()
                            .justify_end()
                            .font_family(theme::FONT_MONO)
                            .text_size(px(13.))
                            .text_color(rgb(theme::faint()))
                            .child("="),
                    )
                    .child(
                        div()
                            .font_family(theme::FONT_MONO)
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(answer_color))
                            .child(answer),
                    ),
            )
            .when(picked.is_none(), |d| {
                d.child(div().text_size(px(11.)).text_color(rgb(theme::faint())).child(if asked {
                    tr!("or click an item in the table")
                } else {
                    tr!("Type an amount, pick a currency, or click an item in the table")
                }))
            });
        let strip = panel().child(
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(section_title(tr!("Exchange rates")))
                        .children(rate_cards),
                )
                .child(div().w(px(1.)).h(px(64.)).bg(rgb(theme::border())))
                .child(converter),
        );

        let sort_head = |id: &'static str, label: &'static str, sort: EcoSort, width: f32, cx: &Context<Self>| {
            let on = self.pages.eco_sort == sort;
            div()
                .id(id)
                .w(px(width))
                .flex_none()
                .flex()
                .justify_end()
                .cursor_pointer()
                .text_color(rgb(if on { theme::accent() } else { theme::faint() }))
                .hover(|d| d.text_color(rgb(theme::text())))
                // The sort in use points down; the others show they can sort too.
                .child(if on { format!("{label} ↓") } else { format!("{label} ↕") })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.pages.eco_sort = sort;
                    cx.notify();
                }))
        };
        let head = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(6.))
            .pb(px(2.))
            .text_size(px(11.))
            .child(div().w(px(18.)))
            .child(div().w(px(22.)))
            .child(div().flex_1().text_color(rgb(theme::faint())).child(tr!("Item")))
            // The trend's own header over the trend; the sortable change beside it says what it is.
            .child(div().w(px(60.)).flex_none().flex().justify_center().text_color(rgb(theme::faint())).child(tr!("7 days")))
            .child(sort_head("eco-s-change", tr!("% change"), EcoSort::Change, 64., cx))
            .child(
                div()
                    .id("eco-s-volume-tip")
                    .tooltip(tip(vec![
                        tr!("Traded").into(),
                        tr!("How many poe.ninja saw traded on the currency exchange in its latest count (it doesn't say over how long). Under 100, the row's change is faded: it may be a few trades. Sorting goes by their worth.").into(),
                    ]))
                    .child(sort_head("eco-s-volume", tr!("Traded"), EcoSort::Volume, 70., cx)),
            )
            .child(sort_head("eco-s-value", tr!("Value"), EcoSort::Value, 96., cx))
            .child(div().w(px(84.)).flex_none().flex().justify_end().text_color(rgb(theme::faint())).child(
                match VALUE_UNIT.with(|v| v.get()) {
                    1 => tr!("In div"),
                    2 => tr!("In ex"),
                    _ => tr!("In ex / div"),
                },
            ))
            // The rows open their history: said in the header, not only on a row's hover.
            .child(div().w(px(58.)).flex_none().flex().justify_end().text_color(rgb(theme::faint())).child(tr!("History")));
        let value_unit = VALUE_UNIT.with(|v| v.get());
        let rows: Vec<_> = items
            .iter()
            .enumerate()
            .map(|(i, item)| {
                let on = picked.is_some_and(|p| p.id == item.id);
                let fav = favorites.contains(&item.id);
                let few = few_trades(item);
                let (change, color) =
                    if few { (tr!("few trades").to_string(), theme::faint()) } else { change_label(item.change) };
                // The line takes the change's colour: grey when flat or too few trades to tell.
                let trend = if item.change.is_some() && !few { color } else { theme::muted() };
                let count = traded(item);
                // Few trades: its change may be noise (a handful of trades), faded and said on hover.
                let low = !few && count.is_some_and(|n| n < LOW_VOLUME);
                let (value, other) = values(item.divine, rates, value_unit);
                let (id, category, details) = (item.id.clone(), item.category.clone(), item.details_id.clone());
                let st = st.clone();
                div()
                    .id(("eco-row", i))
                    .group("eco-row")
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(6.))
                    .py(px(4.))
                    .rounded(px(3.))
                    .cursor_pointer()
                    .when(on, |d| d.bg(rgba(theme::with_alpha(theme::accent(), 0.10))))
                    .hover(|d| d.bg(rgb(theme::panel_hi())))
                    .child(star(ElementId::Name(format!("eco-star-{}", item.id).into()), fav, &st, item.id.clone()))
                    .child(item_icon(&pics, &item.name, 22.))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .flex_col()
                            .child(div().truncate().text_size(px(13.)).child(item.name.clone()))
                            .when(!query.is_empty() || cat == FAVORITES, |d| {
                                d.child(
                                    div()
                                        .text_size(px(10.))
                                        .text_color(rgb(theme::faint()))
                                        .child(m.category_label(&item.category)),
                                )
                            }),
                    )
                    // Too few trades to draw a trend: a dashed baseline, not a flat block of bars.
                    .child(if few {
                        div()
                            .w(px(60.))
                            .h(px(16.))
                            .flex()
                            .items_end()
                            .child(
                                div().w_full().h(px(8.)).border_b_1().border_dashed().border_color(rgb(theme::faint())),
                            )
                            .into_any_element()
                    } else {
                        // Faded: under 100 traded, said on hover and in the line under the table.
                        div()
                            .id(("eco-spark", i))
                            .child(spark_bars(&item.spark, 60., 16., trend))
                            .when(low, |d| {
                                d.opacity(0.45).tooltip(tip(vec![
                                    tr!("Low volume").into(),
                                    tr!(
                                        "Only {} traded: a big change can be a few trades, not the market.",
                                        format_amount(count.unwrap_or_default().round())
                                    )
                                    .into(),
                                ]))
                            })
                            .into_any_element()
                    })
                    .child(
                        div()
                            .id(("eco-change", i))
                            .w(px(64.))
                            .flex_none()
                            .flex()
                            .justify_end()
                            .text_size(px(if few { 11. } else { 12. }))
                            // Few traded: the change in grey, not green or red (it may be a handful of trades).
                            .text_color(rgb(if low { theme::muted() } else { color }))
                            .child(change)
                            .when(low, |d| {
                                d.tooltip(tip(vec![
                                    tr!("Low volume").into(),
                                    tr!(
                                        "Only {} traded: a big change can be a few trades, not the market.",
                                        format_amount(count.unwrap_or_default().round())
                                    )
                                    .into(),
                                ]))
                            }),
                    )
                    .child(
                        div()
                            .id(("eco-traded", i))
                            .w(px(70.))
                            .flex_none()
                            .flex()
                            .justify_end()
                            .font_family(theme::FONT_MONO)
                            .text_size(px(11.))
                            .when(low, |d| {
                                d.tooltip(tip(vec![
                                    tr!("Low volume").into(),
                                    tr!(
                                        "Only {} traded: the price may be off, a few trades can move it.",
                                        format_amount(count.unwrap_or_default().round())
                                    )
                                    .into(),
                                ]))
                            })
                            // Under 100 traded: the count itself in the warning colour, with a mark.
                            .text_color(rgb(if low { theme::warn() } else { theme::faint() }))
                            .child(match count {
                                Some(n) if low => format!("⚠ {}", format_amount(n.round())),
                                Some(n) => format_amount(n.round()),
                                None => "—".to_string(),
                            }),
                    )
                    .child(
                        div()
                            .w(px(96.))
                            .flex_none()
                            .flex()
                            .justify_end()
                            .font_family(theme::FONT_MONO)
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            // Few trades: an uncertain price, "~" and a quieter colour, as the 7 days say.
                            .text_color(rgb(if few { theme::muted() } else { theme::gold() }))
                            .child(if few { format!("~{value}") } else { value }),
                    )
                    // The same in the other unit, to compare rows across the 1 divine line.
                    .child(
                        div()
                            .w(px(84.))
                            .flex_none()
                            .flex()
                            .justify_end()
                            .font_family(theme::FONT_MONO)
                            .text_size(px(11.))
                            .text_color(rgb(theme::faint()))
                            .children(other),
                    )
                    // Opens its history (and puts it in the converter): said on hover.
                    .child(
                        div()
                            .w(px(58.))
                            .flex_none()
                            .flex()
                            .justify_end()
                            .gap(px(3.))
                            .text_size(px(11.))
                            // A quiet "›" on every row, so the column under its header is never blank; the word
                            // and the accent only on the row under the mouse (and the one open), where a link on
                            // every row was noise.
                            .text_color(rgb(if on { theme::accent() } else { theme::faint() }))
                            .group_hover("eco-row", |d| d.text_color(rgb(theme::accent())))
                            .child(
                                div()
                                    .text_color(if on { rgb(theme::accent()) } else { rgba(0) })
                                    .group_hover("eco-row", |d| d.text_color(rgb(theme::accent())))
                                    .child(tr!("History")),
                            )
                            .child(div().text_size(px(13.)).child("›")),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.pages.eco_pick = Some(id.clone());
                        // The converter starts on it: "1 Hinekora's Lock = …".
                        this.pages.eco_unit = id.clone();
                        st.update(cx, |s, cx| s.ensure_history(&category, &details, cx));
                        cx.notify();
                    }))
                    .into_any_element()
            })
            .collect();

        let empty = if !rows.is_empty() {
            None
        } else if let Some(err) = &m.ninja_error {
            Some((tr!("poe.ninja did not answer: {}", err), theme::danger()))
        } else if !query.is_empty() {
            Some((tr!("Nothing matches. Only loaded categories are searched.").to_string(), theme::faint()))
        } else if cat == FAVORITES {
            Some((tr!("Star items (☆) to keep them here.").to_string(), theme::faint()))
        } else if m.tables_loading.contains(cat.as_str()) {
            Some((tr!("Loading prices…").to_string(), theme::muted()))
        } else {
            Some((tr!("No prices loaded. Press Refresh.").to_string(), theme::faint()))
        };
        // What the table shows: the category picked (or the search), and how many.
        let shown_label = if !query.is_empty() {
            tr!("Search: \"{}\"", query)
        } else if cat == FAVORITES {
            tr!("Favorites").to_string()
        } else {
            sentence_case(&m.category_label(&cat))
        };
        let unit_toggle = div().flex().gap(px(4.)).children(
            [(1u8, tr!("ex")), (2, tr!("div")), (0, tr!("Mixed"))].into_iter().map(|(u, label)| {
                choice(
                    ("eco-vu", u as usize),
                    label,
                    value_unit == u,
                    cx.listener(move |_, _, _, cx| {
                        VALUE_UNIT.with(|v| v.set(u));
                        cx.notify();
                    }),
                )
                .when(u == 0, |d| {
                    d.tooltip(tip(vec![
                        tr!("Each row in its clearest unit: divine orbs from 1 up, exalted orbs below.").into(),
                    ]))
                })
            }),
        );
        let shown_count = if rows.len() == 1 { tr!("1 item").to_string() } else { tr!("{} items", rows.len()) };
        // More rows than the card shows at the window's usual size.
        let many = rows.len() > 12;
        let table = panel()
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .gap(px(0.))
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(px(6.))
                    .px(px(6.))
                    .pb(px(4.))
                    .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(shown_label))
                    .child(div().text_size(px(11.)).text_color(rgb(theme::faint())).child(shown_count.clone()))
                    .child(div().flex_1())
                    .child(div().text_size(px(11.)).text_color(rgb(theme::faint())).child(tr!("Values in")))
                    .child(unit_toggle),
            )
            .child(head)
            .child(div().h(px(1.)).mb(px(2.)).bg(rgb(theme::border())))
            .child(
                // The rows scroll under a thin shadow at the bottom edge ("more below"): not a fade, which is how a
                // row with few trades looks.
                div()
                    .relative()
                    .flex_1()
                    .min_h(px(0.))
                    .child(
                        div()
                            .id("eco-rows")
                            .size_full()
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .pb(px(18.))
                            .children(rows)
                            .children(empty.map(|(text, color)| {
                                div().py(px(8.)).text_size(px(12.)).text_color(rgb(color)).child(text)
                            })),
                    )
                    // The last rows fade into the card, solid over the lowest part: a row cut at the edge is
                    // hidden rather than shown in half (its icon's top peeked out over the hint).
                    .child(div().absolute().left_0().right_0().bottom_0().h(px(40.)).bg(gpui::linear_gradient(
                        180.,
                        gpui::linear_color_stop(rgba(theme::with_alpha(theme::panel(), 0.)), 0.),
                        gpui::linear_color_stop(rgb(theme::panel()), 0.65),
                    ))),
            )
            // Said in words too, on its own line under a rule, once the list is longer than the card shows.
            .when(many, |d| {
                d.child(
                    div()
                        .pt(px(3.))
                        .border_t_1()
                        .border_color(rgb(theme::border()))
                        .flex()
                        .justify_center()
                        .text_size(px(11.))
                        .text_color(rgb(theme::faint()))
                        .child(tr!("↓ Scroll for more · {}", shown_count)),
                )
            });

        page.child(header)
            .child(strip)
            .child(div().flex().items_center().gap(px(8.)).child(div().w(px(560.)).child(search)).child(fav_chip))
            .child(div().flex().flex_wrap().gap_x(px(14.)).gap_y(px(4.)).children(cats))
            .child(div().flex_1().min_h(px(0.)).flex().items_start().gap(px(8.)).child(table).children(
                picked.map(|p| div().id("eco-detail").h_full().overflow_y_scroll().child(detail(p, m, rates, &slug))),
            ))
            .child(div().text_size(px(11.)).text_color(rgb(theme::faint())).child(SharedString::from(
                if VALUE_UNIT.with(|v| v.get()) == 0 {
                    tr!("Values under 1 divine are shown in exalted orbs. A faded trend and ⚠: under 100 traded, so a few trades can move it.")
                } else {
                    tr!("Click a row for its price history. A faded trend and ⚠: under 100 traded, so a few trades can move it.")
                },
            )))
    }
}
