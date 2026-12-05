//! Price check overlay: the item laid out like the game's tooltip, where a click picks the lines to search for
//! (no typing needed), and under it the estimate and the cheapest listings on the official trade site. Items
//! sold in bulk show the best exchange offers instead.

use std::ops::Range;

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, ClickEvent, Context, Div, ElementId, Entity, FontWeight, HighlightStyle, InteractiveElement,
    IntoElement, ParentElement, Render, ScrollWheelEvent, SharedString, Stateful, StatefulInteractiveElement, Styled,
    StyledText, Subscription, Window, WindowControlArea, div, px, rgb, rgba,
};
use pover_core::item::ParsedItem;
use pover_core::ninja::value_label;
use pover_core::trade::{
    Confidence, Filter, FilterGroup, ListedWithin, ListingStatus, PricedIn, Section, SellerStatus, age_label,
    currency_short, estimate, format_number,
};

use crate::market::{Market, Phase, PriceCheck};
use crate::overlay::{self, Slot};
use crate::state::{Pover, now_ms};
use crate::theme;
use crate::ui::item::rarity_color;
use crate::ui::widgets::{button, chip, choice, icon_button, link, primary_button};
use crate::win32::window::open_external;

const WIDTH: f32 = 500.;
/// Left gutter (tier marks) and the min / max boxes of a line.
const GUTTER: f32 = 30.;
const BOX: f32 = 46.;

pub struct PricePopup {
    slot: Slot,
    state: Entity<Pover>,
    _observe: Subscription,
}

impl PricePopup {
    pub fn new(slot: Slot, state: Entity<Pover>, cx: &mut Context<Self>) -> Self {
        let observe = cx.observe(&state, |_, _, cx| cx.notify());
        Self { slot, state, _observe: observe }
    }
}

type OnClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// Click handler that changes the open check (the Search button runs it again).
fn edit(state: &Entity<Pover>, f: impl Fn(&mut PriceCheck) + 'static) -> OnClick {
    let state = state.clone();
    Box::new(move |_, _, cx| state.update(cx, |s, cx| s.price_edit(cx, |p| f(p))))
}

/// Click handler that changes the check and searches at once (options without filters to adjust).
fn edit_and_search(state: &Entity<Pover>, f: impl Fn(&mut PriceCheck) + 'static) -> OnClick {
    let state = state.clone();
    Box::new(move |_, _, cx| {
        state.update(cx, |s, cx| {
            s.price_edit(cx, |p| f(p));
            s.price_search(cx);
        })
    })
}

fn act(state: &Entity<Pover>, f: impl Fn(&mut Pover, &mut Context<Pover>) + 'static) -> OnClick {
    let state = state.clone();
    Box::new(move |_, _, cx| state.update(cx, |s, cx| f(s, cx)))
}

/// Changes line `i` of the open check. The click stays on this element (the line under it does not toggle).
fn edit_line(state: &Entity<Pover>, i: usize, f: impl Fn(&mut Filter) + 'static) -> OnClick {
    let state = state.clone();
    Box::new(move |_, _, cx| {
        cx.stop_propagation();
        state.update(cx, |s, cx| {
            s.price_edit(cx, |p| {
                if let Some(filter) = p.query.as_mut().and_then(|q| q.filters.get_mut(i)) {
                    f(filter);
                }
            })
        })
    })
}

/// Whisper button: one click, one chat message (the row under it does not expand).
fn whisper(state: &Entity<Pover>, text: String) -> OnClick {
    let state = state.clone();
    Box::new(move |_, _, cx| {
        cx.stop_propagation();
        state.update(cx, |s, _| s.price_whisper(&text));
    })
}

fn status_color(status: SellerStatus) -> u32 {
    match status {
        SellerStatus::Online => theme::GOOD,
        SellerStatus::Afk => theme::WARN,
        SellerStatus::Offline => theme::FAINT,
    }
}

fn dot(color: u32) -> Div {
    div().flex_none().size(px(6.)).rounded_full().bg(rgb(color))
}

fn small(text: impl Into<SharedString>, color: u32) -> Div {
    div().text_size(px(11.)).text_color(rgb(color)).child(text.into())
}

/// The option after `current` in `all`, back to the first after the last.
fn next<T: Copy + PartialEq>(all: &[T], current: T) -> T {
    let i = all.iter().position(|x| *x == current).unwrap_or(0);
    all[(i + 1) % all.len()]
}

fn category_label(category: &str) -> String {
    let last = category.rsplit('.').next().unwrap_or(category);
    let name = match last {
        "onesword" => "one-hand sword",
        "twosword" => "two-hand sword",
        "oneaxe" => "one-hand axe",
        "twoaxe" => "two-hand axe",
        "onemace" => "one-hand mace",
        "twomace" => "two-hand mace",
        "warstaff" => "quarterstaff",
        "chest" => "body armour",
        "activegem" => "skill gem",
        "supportgem" => "support gem",
        other => other,
    };
    format!("Any {name}")
}

/// "PRICE CHECK", the league, Pin and close. Dragging the bar moves the window.
fn top_bar(p: &PriceCheck, st: &Entity<Pover>) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .h(px(22.))
                .flex()
                .items_center()
                .gap(px(8.))
                .window_control_area(WindowControlArea::Drag)
                .child(
                    div()
                        .text_size(px(11.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(theme::FAINT))
                        .child("PRICE CHECK"),
                )
                .child(chip(p.league.clone(), theme::INFO).text_size(px(10.))),
        )
        .child(
            div()
                .id("pc-pin")
                .px(px(6.))
                .h(px(20.))
                .flex()
                .items_center()
                .rounded(px(3.))
                .cursor_pointer()
                .text_size(px(11.))
                .border_1()
                .border_color(rgb(if p.locked { theme::ACCENT_DIM } else { theme::BORDER }))
                .text_color(rgb(if p.locked { theme::ACCENT } else { theme::MUTED }))
                .hover(|d| d.bg(rgb(theme::PANEL_HI)))
                .child(if p.locked { "Pinned" } else { "Pin" })
                .on_click(act(st, |s, cx| {
                    if let Some(p) = &mut s.price {
                        p.locked = !p.locked;
                    }
                    cx.notify();
                })),
        )
        .child(icon_button(
            "pc-close",
            "✕",
            act(st, |s, cx| {
                s.close_price();
                cx.notify();
            }),
        ))
}

/// The item's name and base, centered like the game's tooltip, with its states.
fn head(item: &ParsedItem) -> Div {
    let color = rarity_color(&item.rarity);
    let mut states: Vec<Div> = Vec::new();
    if item.corrupted {
        states.push(chip("Corrupted", theme::DANGER));
    }
    if item.unidentified {
        states.push(chip("Unidentified", theme::WARN));
    }
    if item.mirrored {
        states.push(chip("Mirrored", theme::INFO));
    }
    if item.sanctified {
        states.push(chip("Sanctified", theme::GOLD));
    }
    if let Some(by) = &item.forged {
        states.push(chip(format!("Forged by the {by}"), theme::GOLD));
    }
    div()
        .flex()
        .flex_col()
        .items_center()
        .pb(px(6.))
        .border_b_1()
        .border_color(rgb(theme::BORDER))
        .child(
            div()
                .max_w_full()
                .truncate()
                .text_size(px(15.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(color))
                .child(SharedString::from(item.name.clone())),
        )
        .when(!item.base.is_empty() && item.base != item.name, |d| {
            d.child(
                div()
                    .max_w_full()
                    .truncate()
                    .text_size(px(12.))
                    .text_color(rgba(theme::with_alpha(color, 0.85)))
                    .child(SharedString::from(item.base.clone())),
            )
        })
        .when(!states.is_empty(), |d| {
            d.child(
                div()
                    .mt(px(4.))
                    .flex()
                    .flex_wrap()
                    .justify_center()
                    .gap(px(6.))
                    .children(states.into_iter().map(|c| c.text_size(px(10.)))),
            )
        })
}

/// "Loading…" or the error with a retry; "Searching…" too unless the estimate panel says it.
fn phase_line(p: &PriceCheck, st: &Entity<Pover>, searching: bool) -> Option<Div> {
    let line = match &p.phase {
        Phase::Waiting => small("Loading the trade site's data…", theme::MUTED),
        Phase::Searching if searching => small(format!("Searching {}…", p.league), theme::MUTED),
        Phase::Failed(err) => div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(div().flex_1().text_size(px(12.)).text_color(rgb(theme::DANGER)).child(err.clone()))
            // Refused by the rate limit: the browser can still run the search.
            .when_some(p.trade_page().filter(|_| p.bulk.is_none()), |d, url| {
                d.child(link("pc-err-site", "Open on the trade site ↗", move |_, _, _| open_external(&url)))
            })
            .child(button(
                "pc-retry",
                "Retry",
                act(st, |s, cx| {
                    if s.market.data.is_none() {
                        if let Some(p) = &mut s.price {
                            p.phase = Phase::Waiting;
                        }
                        s.ensure_trade_data(true, cx);
                    } else {
                        s.price_search(cx);
                    }
                }),
            )),
        _ => return None,
    };
    Some(line)
}

// ---------------------------------------------------------------- the item's lines

/// A property or requirement line ("Item Level: 81"), not a modifier.
fn is_property(f: &Filter) -> bool {
    matches!(f.section, Section::Stats | Section::Item)
}

/// Text color of a modifier line: (selected, not selected).
fn mod_colors(f: &Filter) -> (u32, u32) {
    match f.group {
        FilterGroup::Pseudo => (theme::ACCENT_HI, 0x5c9a92),
        FilterGroup::Crafted => (0xc3ccff, 0x8f99c9),
        FilterGroup::Rune | FilterGroup::Enchant => (0x9fd3e6, 0x78a4b3),
        FilterGroup::Fractured => (0xdcc48e, 0xa39370),
        FilterGroup::Desecrated => (0xb9a5f7, 0x8a7bc0),
        _ => (0x8ea8ff, 0x6f7fc2),
    }
}

/// Parts in parentheses: roll ranges ("8(1-19)") and damage ranges ("166.9 (35-138)").
fn parenthesized(line: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(open) = line[from..].find('(').map(|i| from + i) {
        let Some(close) = line[open..].find(')').map(|i| open + i + 1) else { break };
        out.push(open..close);
        from = close;
    }
    out
}

/// One line of text: ranges faint; for properties, the value (after "Label: ") in `value_color`.
fn line_text(line: &str, value_from: Option<usize>, value_color: u32) -> StyledText {
    let style = |color: u32| HighlightStyle { color: Some(rgb(color).into()), ..Default::default() };
    let value_part = |start: usize, end: usize, out: &mut Vec<(Range<usize>, HighlightStyle)>| {
        if let Some(v) = value_from {
            let start = start.max(v);
            if start < end {
                out.push((start..end, style(value_color)));
            }
        }
    };
    let mut highlights: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
    let mut cursor = 0;
    for r in parenthesized(line) {
        value_part(cursor, r.start, &mut highlights);
        cursor = r.end;
        highlights.push((r, style(theme::FAINT)));
    }
    value_part(cursor, line.len(), &mut highlights);
    StyledText::new(SharedString::from(line.to_string())).with_highlights(highlights)
}

fn tag(text: impl Into<SharedString>, color: u32) -> Div {
    chip(text, color).flex_none().px(px(4.)).py(px(0.)).text_size(px(9.5))
}

/// A min or max box. On a selected line: the mouse wheel moves the bound, a click sets it to the item's value or
/// clears it. On other lines it shows on hover, and a click (or the wheel) selects the line.
fn bound_box(i: usize, max: bool, f: &Filter, st: &Entity<Pover>) -> Stateful<Div> {
    let value = if max { f.max } else { f.min };
    let on = f.enabled;
    let wheel = st.clone();
    let text = value.map(format_number).unwrap_or_else(|| if max { "max".into() } else { "min".into() });
    let cell = div()
        .id(ElementId::Name(format!("pc-{}-{i}", if max { "max" } else { "min" }).into()))
        .w(px(BOX))
        .h(px(20.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(3.))
        .border_1()
        .font_family(theme::FONT_MONO)
        .text_size(px(11.))
        .cursor_pointer()
        .child(text);
    let cell = if on {
        cell.border_color(rgb(theme::BORDER_HI))
            .bg(rgb(theme::PANEL))
            .text_color(rgb(if value.is_some() { theme::TEXT } else { theme::FAINT }))
            .hover(|d| d.border_color(rgb(theme::ACCENT_DIM)))
    } else {
        cell.border_color(rgba(0))
            .text_color(rgba(0))
            .group_hover("pc-line", |d| d.border_color(rgb(theme::BORDER)).text_color(rgb(theme::FAINT)))
    };
    cell.on_click(edit_line(st, i, move |f| {
        if f.enabled {
            f.flip_bound(max);
        } else {
            f.enabled = true;
        }
    }))
    .on_scroll_wheel(move |ev: &ScrollWheelEvent, _: &mut Window, cx: &mut App| {
        cx.stop_propagation();
        let y = ev.delta.pixel_delta(px(20.)).y;
        if y == px(0.) {
            return;
        }
        let steps = if y > px(0.) { 1.0 } else { -1.0 };
        wheel.update(cx, |s, cx| {
            s.price_edit(cx, |p| {
                if let Some(f) = p.query.as_mut().and_then(|q| q.filters.get_mut(i)) {
                    f.nudge(max, steps);
                }
            })
        });
    })
}

/// One line of the item: click to search for it (or drop it).
fn item_line(i: usize, f: &Filter, st: &Entity<Pover>) -> Stateful<Div> {
    let on = f.enabled;
    let searchable = f.searchable();
    let prop = is_property(f);
    let (text_color, value_color) = if prop {
        match (searchable, on) {
            (false, _) => (theme::FAINT, theme::MUTED),
            (true, true) => (theme::TEXT, theme::TEXT),
            (true, false) => (theme::MUTED, theme::TEXT),
        }
    } else {
        let (bright, dim) = mod_colors(f);
        (if on { bright } else { dim }, theme::TEXT)
    };

    let mut tags: Vec<AnyElement> = Vec::new();
    if f.group == FilterGroup::Crafted {
        tags.push(tag("crafted", theme::GOLD).into_any_element());
    }
    if let Some(state) = f.state() {
        let color = mod_colors(f).0;
        if f.normal.is_some() {
            // Fractured (desecrated), or priced as if the line were a normal modifier.
            let (label, color) =
                if f.as_normal { (format!("not {state} ⇄"), theme::INFO) } else { (format!("{state} ⇄"), color) };
            tags.push(
                tag(label, color)
                    .id(("pc-state", i))
                    .cursor_pointer()
                    .hover(move |d| d.bg(rgba(theme::with_alpha(color, 0.28))))
                    .on_click(edit_line(st, i, |f| {
                        f.as_normal = !f.as_normal;
                        f.enabled = true;
                    }))
                    .into_any_element(),
            );
        } else {
            tags.push(tag(state, color).into_any_element());
        }
    }
    if let Some(by) = f.covered_by {
        tags.push(tag(format!("in {by}"), theme::FAINT).into_any_element());
    }
    if !searchable && !prop {
        tags.push(tag("not on the trade site", theme::FAINT).into_any_element());
    }

    let lines: Vec<&str> = f.text.split('\n').collect();
    let last = lines.len().saturating_sub(1);
    let mut text = div().flex_1().min_w(px(0.)).py(px(1.)).flex().flex_col().justify_center();
    let mut tags = Some(tags);
    for (n, line) in lines.into_iter().enumerate() {
        let value_from = if prop { line.find(": ").map(|i| i + 2) } else { None };
        let row_tags = if n == last { tags.take().unwrap_or_default() } else { Vec::new() };
        text = text.child(
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_center()
                .gap(px(5.))
                .child(
                    div()
                        .min_w(px(0.))
                        .truncate()
                        .text_size(px(12.5))
                        .line_height(px(17.))
                        .text_color(rgb(text_color))
                        .child(line_text(line, value_from, value_color)),
                )
                .children(row_tags),
        );
    }

    let gutter = if !f.mark.is_empty() {
        f.mark.clone()
    } else if on {
        "●".into()
    } else {
        String::new()
    };
    let bounds = searchable && (f.value.is_some() || f.min.is_some() || f.max.is_some());
    div()
        .id(("pc-line", i))
        .group("pc-line")
        .relative()
        .flex()
        .items_center()
        .gap(px(6.))
        .min_h(px(22.))
        .pr(px(8.))
        .when(on, |d| {
            d.bg(rgba(theme::with_alpha(theme::ACCENT, 0.085))).child(
                div().absolute().left_0().top(px(3.)).bottom(px(3.)).w(px(2.)).rounded(px(1.)).bg(rgb(theme::ACCENT)),
            )
        })
        .when(searchable, |d| {
            let hover = if on { theme::with_alpha(theme::ACCENT, 0.13) } else { theme::with_alpha(0xffffff, 0.035) };
            d.cursor_pointer().hover(move |d| d.bg(rgba(hover))).on_click(edit_line(st, i, |f| f.enabled = !f.enabled))
        })
        .child(
            div()
                .w(px(GUTTER))
                .flex_none()
                .flex()
                .justify_center()
                .font_family(theme::FONT_MONO)
                .text_size(px(9.5))
                .text_color(rgb(if on { theme::ACCENT } else { theme::FAINT }))
                .child(gutter),
        )
        .child(text)
        .map(|d| {
            if bounds {
                d.child(bound_box(i, false, f, st)).child(bound_box(i, true, f, st))
            } else {
                d.child(div().w(px(BOX * 2. + 6.)).flex_none())
            }
        })
}

/// Small-caps title of a tooltip section ("PREFIXES").
fn section_label(label: &str) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .px(px(10.))
        .pb(px(2.))
        .child(
            div()
                .text_size(px(9.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(theme::FAINT))
                .child(label.to_uppercase()),
        )
        .child(div().flex_1().h(px(1.)).bg(rgb(theme::BORDER)))
}

/// The item as the game's tooltip shows it, one section after another.
fn tooltip(filters: &[Filter], st: &Entity<Pover>) -> Stateful<Div> {
    let mut sections: Vec<Div> = Vec::new();
    let mut i = 0;
    while i < filters.len() {
        let section = filters[i].section;
        let mut sec = div()
            .flex()
            .flex_col()
            .py(px(3.))
            .when(!sections.is_empty(), |d| d.border_t_1().border_color(rgb(theme::BORDER)));
        if !section.label().is_empty() {
            sec = sec.child(section_label(section.label()));
        }
        while i < filters.len() && filters[i].section == section {
            sec = sec.child(item_line(i, &filters[i], st));
            i += 1;
        }
        sections.push(sec);
    }
    div()
        .id("pc-tip")
        .max_h(px(500.))
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .rounded(px(5.))
        .border_1()
        .border_color(rgb(theme::BORDER))
        .bg(rgb(0x141619))
        .children(sections)
        .child(
            div()
                .py(px(5.))
                .border_t_1()
                .border_color(rgb(theme::BORDER))
                .flex()
                .justify_center()
                .child(small("Click a line to search for it · scroll over min or max to change it", theme::FAINT)),
        )
}

/// "Filters start at  exact | −5% | −10% | −20% | −30%".
fn spread_control(p: &PriceCheck, st: &Entity<Pover>) -> Div {
    let parts = [0u32, 5, 10, 20, 30].into_iter().enumerate().map(|(n, pct)| {
        let on = p.spread == pct;
        div()
            .id(("pc-spread", pct as usize))
            .px(px(8.))
            .py(px(2.))
            .when(n > 0, |d| d.border_l_1().border_color(rgb(theme::BORDER)))
            .text_size(px(11.))
            .cursor_pointer()
            .when(on, |d| d.bg(rgba(theme::with_alpha(theme::ACCENT, 0.16))))
            .text_color(rgb(if on { theme::ACCENT_HI } else { theme::MUTED }))
            .hover(|d| d.text_color(rgb(theme::TEXT)))
            .child(if pct == 0 { "exact".to_string() } else { format!("−{pct}%") })
            .on_click(edit(st, move |p| {
                p.spread = pct;
                if let Some(q) = &mut p.query {
                    q.set_spread(pct as f64 / 100.0);
                }
            }))
    });
    div().flex().items_center().gap(px(6.)).child(small("Filters start at", theme::FAINT)).child(
        div().flex().rounded(px(4.)).border_1().border_color(rgb(theme::BORDER)).overflow_hidden().children(parts),
    )
}

/// The estimate from the listings, the Search button and the trade site link.
fn estimate_panel(p: &PriceCheck, market: &Market, st: &Entity<Pover>) -> Div {
    let changed = p.dirty && p.phase != Phase::Searching;
    let mut label = if p.phase == Phase::Searching {
        "Searching…"
    } else if changed {
        "Changed since the last search"
    } else {
        "Estimated value"
    };
    let big = |text: String, color: u32| {
        div()
            .font_family(theme::FONT_MONO)
            .text_size(px(20.))
            .font_weight(FontWeight::BOLD)
            .text_color(rgb(color))
            .child(text)
    };
    let mut value = None;
    let mut sub: Vec<Div> = Vec::new();
    if let Some(r) = p.result.as_ref().filter(|_| p.phase == Phase::Done) {
        let prices: Vec<f64> = p
            .listings
            .iter()
            .filter_map(|l| l.price.as_ref().and_then(|pr| market.to_exalted(pr.amount, &pr.currency)))
            .collect();
        let listed = if r.total >= 10_000 { "10000+ listed".to_string() } else { format!("{} listed", r.total) };
        if let Some(e) = estimate(&prices) {
            // Exalted orbs per divine orb.
            let div_rate = market.divine_value("exalted").map(|v| 1.0 / v);
            let money = |ex: f64| match div_rate {
                Some(rate) if ex >= rate => format!("{} div", format_number(ex / rate)),
                _ => format!("{} ex", format_number(ex)),
            };
            value = Some(big(format!("≈ {}", money(e.value)), if changed { theme::MUTED } else { theme::GOLD }));
            let color = match e.confidence {
                Confidence::High => theme::GOOD,
                Confidence::Medium | Confidence::Low => theme::WARN,
            };
            if e.high > e.low {
                sub.push(small(format!("{} – {}", money(e.low), money(e.high)), theme::MUTED));
            }
            sub.push(small(e.confidence.label(), color));
            sub.push(small(listed, theme::MUTED));
        } else if r.total == 0 {
            if !changed {
                label = "Nothing listed";
            }
            value = Some(big("—".into(), theme::FAINT));
            sub.push(small("Try fewer lines or lower numbers.", theme::WARN));
        } else {
            value = Some(big("—".into(), theme::FAINT));
            sub.push(small(format!("{listed}, none with a price"), theme::MUTED));
        }
    } else if p.phase == Phase::Searching {
        value = Some(big("…".into(), theme::FAINT));
        sub.push(small(format!("Asking the trade site ({})", p.league), theme::MUTED));
    }
    if changed {
        sub = vec![small("Search again to update the estimate.", theme::MUTED)];
    }
    let mut parts: Vec<Div> = Vec::new();
    for (n, s) in sub.into_iter().enumerate() {
        if n > 0 {
            parts.push(small("·", theme::FAINT));
        }
        parts.push(s);
    }
    let left = div()
        .flex_1()
        .min_w(px(0.))
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(
            div()
                .text_size(px(10.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(theme::FAINT))
                .child(label.to_uppercase()),
        )
        .children(value)
        .child(div().flex().flex_wrap().items_center().gap(px(6.)).children(parts));

    let search_label = if p.dirty { "Search again" } else { "Search" };
    let search = act(st, |s, cx| s.price_search(cx));
    let mut right = div().flex_none().flex().flex_col().items_end().gap(px(6.)).child(if p.dirty {
        primary_button("pc-search", search_label, search).into_any_element()
    } else {
        button("pc-search", search_label, search).into_any_element()
    });
    if let Some(url) = p.trade_page() {
        right = right.child(link("pc-site", "Trade site ↗", move |_, _, _| open_external(&url)));
    }
    div()
        .flex()
        .items_center()
        .gap(px(10.))
        .px(px(10.))
        .py(px(8.))
        .rounded(px(5.))
        .border_1()
        .border_color(rgb(if p.dirty { theme::ACCENT_DIM } else { theme::BORDER }))
        .bg(rgb(theme::PANEL))
        .child(left)
        .child(right)
}

fn search_view(p: &PriceCheck, market: &Market, st: &Entity<Pover>) -> Div {
    let mut view = div().flex().flex_col().gap(px(6.));
    let Some(q) = &p.query else {
        return view.children(phase_line(p, st, true));
    };

    // ---- options
    let mut opts = div().flex().flex_wrap().gap(px(4.));
    if let Some(cat) = q.category.as_deref().filter(|_| q.name.is_none() && q.rarity == Some("nonunique")) {
        opts = opts
            .child(choice(
                "pc-cat",
                category_label(cat),
                !q.by_base,
                edit(st, |p| {
                    if let Some(q) = &mut p.query {
                        q.by_base = false;
                    }
                }),
            ))
            .child(choice(
                "pc-base",
                "Same base",
                q.by_base,
                edit(st, |p| {
                    if let Some(q) = &mut p.query {
                        q.by_base = true;
                    }
                }),
            ));
    }
    if q.name.is_none() && q.rarity.is_some_and(|r| r != "unique") {
        let rarity = match q.rarity {
            Some("rare") => "Rare only",
            Some("magic") => "Magic only",
            Some("normal") => "Normal only",
            _ => "Any rarity",
        };
        opts = opts.child(choice(
            "pc-rarity",
            rarity,
            q.rarity != Some("nonunique"),
            edit(st, |p| {
                if let Some(q) = &mut p.query {
                    q.rarity = Some(match q.rarity {
                        Some("nonunique") => "rare",
                        Some("rare") => "magic",
                        Some("magic") => "normal",
                        _ => "nonunique",
                    });
                }
            }),
        ));
    }
    let corrupted = match q.corrupted {
        None => "Corrupted: any",
        Some(true) => "Corrupted",
        Some(false) => "Not corrupted",
    };
    opts = opts
        .child(choice(
            "pc-corr",
            corrupted,
            q.corrupted.is_some(),
            edit(st, |p| {
                if let Some(q) = &mut p.query {
                    q.corrupted = match q.corrupted {
                        None => Some(true),
                        Some(true) => Some(false),
                        Some(false) => None,
                    };
                }
            }),
        ))
        .child(choice(
            "pc-status",
            p.status.label(),
            true,
            edit(st, |p| p.status = next(&ListingStatus::ALL, p.status)),
        ))
        .child(choice(
            "pc-listed",
            format!("Listed: {}", p.listed.label().to_lowercase()),
            p.listed != ListedWithin::AnyTime,
            edit(st, |p| p.listed = next(&ListedWithin::ALL, p.listed)),
        ))
        .child(choice(
            "pc-priced",
            format!("Priced in {}", p.priced.label().to_lowercase()),
            p.priced != PricedIn::Any,
            edit(st, |p| p.priced = next(&PricedIn::ALL, p.priced)),
        ));
    if q.has_quality20() {
        opts = opts.child(choice(
            "pc-q20",
            "At 20% quality",
            q.at_quality20,
            edit(st, |p| {
                let spread = p.spread as f64 / 100.0;
                if let Some(q) = &mut p.query {
                    q.set_quality20(!q.at_quality20, spread);
                }
            }),
        ));
    }
    for (t_i, t) in q.toggles.iter().enumerate() {
        opts = opts.child(choice(
            ("pc-toggle", t_i),
            t.label,
            t.enabled,
            edit(st, move |p| {
                if let Some(t) = p.query.as_mut().and_then(|q| q.toggles.get_mut(t_i)) {
                    t.enabled = !t.enabled;
                }
            }),
        ));
    }
    view = view.child(opts);

    if q.unique_choices.len() > 1 {
        let picks = q.unique_choices.iter().enumerate().map(|(i, name)| {
            let n = name.clone();
            choice(
                ("pc-uniq", i),
                name.clone(),
                q.name.as_deref() == Some(name),
                edit(st, move |p| {
                    if let Some(q) = &mut p.query {
                        q.name = Some(n.clone());
                    }
                }),
            )
        });
        view = view
            .child(small("Unidentified unique: which one is it?", theme::WARN))
            .child(div().flex().flex_wrap().gap(px(4.)).children(picks));
    }

    // ---- the item
    if !q.filters.is_empty() {
        let column = |label: &'static str| small(label, theme::FAINT).w(px(BOX)).flex_none().flex().justify_center();
        view = view
            .child(
                div()
                    .flex()
                    .items_end()
                    .gap(px(6.))
                    .pr(px(9.))
                    .child(div().flex_1().min_w(px(0.)).child(spread_control(p, st)))
                    .child(column("min"))
                    .child(column("max")),
            )
            .child(tooltip(&q.filters, st));
    }

    // ---- estimate and results
    view = view.child(estimate_panel(p, market, st));
    view = view.children(phase_line(p, st, false));
    if p.phase == Phase::Done && !p.listings.is_empty() {
        view = view.child(listings(p, st));
    }
    view
}

fn listings(p: &PriceCheck, st: &Entity<Pover>) -> Div {
    let now = (now_ms() / 1000) as i64;
    let rows = p.listings.iter().enumerate().map(|(i, l)| {
        let open = p.expanded.as_deref() == Some(l.id.as_str());
        let id = l.id.clone();
        let price = l
            .price
            .as_ref()
            .map(|pr| format!("{} {}", format_number(pr.amount), currency_short(&pr.currency)))
            .unwrap_or_else(|| "no price".into());
        let who = l.character.clone().unwrap_or_else(|| l.seller.clone());
        let mut line = div()
            .id(("pc-l", i))
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(4.))
            .py(px(3.))
            .rounded(px(3.))
            .cursor_pointer()
            .hover(|d| d.bg(rgb(theme::PANEL_HI)))
            .child(
                div()
                    .w(px(78.))
                    .flex_none()
                    .font_family(theme::FONT_MONO)
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(theme::GOLD))
                    .child(price),
            )
            .child(dot(status_color(l.status)))
            .child(div().flex_1().min_w(px(0.)).truncate().text_size(px(12.)).child(who))
            .when_some(l.ilvl, |d, lv| d.child(small(format!("i{lv}"), theme::FAINT)))
            .when(l.corrupted, |d| d.child(small("corr.", theme::DANGER)))
            .child(
                div()
                    .w(px(26.))
                    .flex_none()
                    .flex()
                    .justify_end()
                    .child(small(age_label(&l.indexed, now), theme::FAINT)),
            );
        line = if l.instant {
            line.child(chip("Instant", theme::ACCENT).text_size(px(10.)))
        } else if let Some(w) = l.whisper.clone().filter(|_| l.status != SellerStatus::Offline) {
            line.child(button(("pc-w", i), "Whisper", whisper(st, w)))
        } else {
            line.child(small("offline", theme::FAINT))
        };
        line = line.on_click(edit(st, move |p| {
            p.expanded = if p.expanded.as_deref() == Some(id.as_str()) { None } else { Some(id.clone()) };
        }));
        let mut row = div().flex().flex_col().child(line);
        if open {
            row = row.child(
                div()
                    .ml(px(86.))
                    .mb(px(4.))
                    .pl(px(8.))
                    .border_l_1()
                    .border_color(rgb(theme::BORDER_HI))
                    .flex()
                    .flex_col()
                    .child(small(l.name.clone(), theme::MUTED))
                    .children(l.mods.iter().map(|m| small(m.clone(), theme::TEXT)))
                    .when_some(l.fee, |d, fee| d.child(small(format!("Gold fee {fee}"), theme::FAINT))),
            );
        }
        row
    });
    let mut list = div().id("pc-list").max_h(px(180.)).overflow_y_scroll().flex().flex_col().children(rows);
    if p.loading_more {
        list = list.child(small("Loading…", theme::MUTED).py(px(4.)));
    } else if p.more_to_load() {
        list = list.child(div().pt(px(4.)).child(button("pc-more", "Load 10 more", act(st, |s, cx| s.price_more(cx)))));
    }
    div().child(list)
}

fn bulk_view(p: &PriceCheck, market: &Market, st: &Entity<Pover>) -> Div {
    let Some(bulk) = &p.bulk else { return div() };
    let mut view = div().flex().flex_col().gap(px(6.));
    let pays = [("exalted", "Exalted"), ("divine", "Divine"), ("chaos", "Chaos")]
        .into_iter()
        .filter(|(id, _)| *id != bulk.id)
        .enumerate()
        .map(|(i, (id, label))| {
            choice(("pc-pay", i), label, p.pay == id, edit_and_search(st, move |p| p.pay = id.into()))
        });
    let online = p.status != ListingStatus::Any;
    view = view.child(
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(4.))
            .child(chip("Bulk exchange", theme::ACCENT).text_size(px(10.)).mr(px(4.)))
            .child(small("Pay with", theme::FAINT))
            .children(pays)
            .child(div().w(px(6.)))
            .child(choice("pc-online", "Online", online, edit_and_search(st, |p| p.status = ListingStatus::Online)))
            .child(choice("pc-any", "Any", !online, edit_and_search(st, |p| p.status = ListingStatus::Any))),
    );
    if let Some(n) = market.ninja_item(&bulk.id) {
        let change = n.change.map(|c| format!(" · 7d {c:+.0}%")).unwrap_or_default();
        view = view.child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(small("poe.ninja", theme::FAINT))
                .child(
                    div()
                        .font_family(theme::FONT_MONO)
                        .text_size(px(14.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(theme::GOLD))
                        .child(match market.rates {
                            // The divine orb itself: its price in exalted orbs.
                            Some(r) if n.id == "divine" && r.exalted > 0.0 => {
                                format!("{} ex", format_number(r.exalted))
                            }
                            rates => value_label(n.divine, rates),
                        }),
                )
                .child(small(format!("each{change}"), theme::MUTED)),
        );
    }
    if let Some(url) = p.trade_page() {
        view = view.child(link("pc-site", "Open on the trade site ↗", move |_, _, _| open_external(&url)));
    }
    view = view.children(phase_line(p, st, true));
    let now = (now_ms() / 1000) as i64;
    if let Some(r) = &p.offers {
        if r.offers.is_empty() {
            let msg = if market.ninja_item(&bulk.id).is_some() {
                "No online seller on the trade site for this currency. Most currency trades at the in-game                  Currency Exchange, at about the poe.ninja rate above."
            } else {
                "No online seller for this currency right now. Try another currency, or Any."
            };
            view = view.child(small(msg, theme::WARN));
        }
        let rows = r.offers.iter().take(20).enumerate().map(|(i, o)| {
            let who = o.character.clone().unwrap_or_else(|| o.seller.clone());
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(4.))
                .py(px(3.))
                .child(
                    div()
                        .w(px(84.))
                        .flex_none()
                        .font_family(theme::FONT_MONO)
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(theme::GOLD))
                        .child(format!("{} {}", format_number(o.rate()), currency_short(&o.pay_currency))),
                )
                .child(small(
                    format!("{} for {} · stock {}", format_number(o.pay), format_number(o.get), o.stock),
                    theme::MUTED,
                ))
                .child(dot(status_color(o.status)))
                .child(div().flex_1().min_w(px(0.)).truncate().text_size(px(12.)).child(who))
                .child(small(age_label(&o.indexed, now), theme::FAINT))
                .when_some(o.whisper.clone().filter(|_| o.status != SellerStatus::Offline), |d, w| {
                    d.child(button(("pc-xw", i), "Whisper", whisper(st, w)))
                })
        });
        view = view.child(div().id("pc-offers").max_h(px(320.)).overflow_y_scroll().flex().flex_col().children(rows));
    }
    view
}

impl Render for PricePopup {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let st = self.state.clone();
        let s = self.state.read(cx);
        let Some(p) = &s.price else {
            return overlay::fit(&self.slot, div().size(px(1.)));
        };
        let body = if p.bulk.is_some() { bulk_view(p, &s.market, &st) } else { search_view(p, &s.market, &st) };
        let content = div()
            .w(px(WIDTH))
            .p(px(10.))
            .rounded(px(6.))
            .border_1()
            .border_color(rgb(theme::BORDER_HI))
            .bg(rgba(theme::with_alpha(theme::BG, 0.97)))
            .font_family(theme::FONT_UI)
            .text_color(rgb(theme::TEXT))
            .text_size(px(12.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(top_bar(p, &st))
            .child(head(&p.item))
            .child(body);
        overlay::fit(&self.slot, content)
    }
}
