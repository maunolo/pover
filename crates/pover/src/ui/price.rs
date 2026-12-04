//! Price check overlay: the item's search (filters the player can change, no typing needed) and the cheapest
//! listings on the official trade site, or the best exchange offers for items sold in bulk.

use gpui::prelude::FluentBuilder;
use gpui::{
    App, ClickEvent, Context, Div, ElementId, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    Render, ScrollWheelEvent, SharedString, StatefulInteractiveElement, Styled, Subscription, Window,
    WindowControlArea, div, px, rgb, rgba,
};
use pover_core::ninja::value_label;
use pover_core::trade::{
    Confidence, Filter, FilterGroup, ListingStatus, SellerStatus, age_label, currency_short, estimate, format_number,
};

use crate::market::{Market, Phase, PriceCheck};
use crate::overlay::{self, Slot};
use crate::state::{Pover, now_ms};
use crate::theme;
use crate::ui::item::rarity_color;
use crate::ui::widgets::{button, chip, choice, icon_button, link, primary_button};
use crate::win32::window::open_external;

const WIDTH: f32 = 480.;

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

fn header(p: &PriceCheck, st: &Entity<Pover>, league: String) -> Div {
    let item = &p.item;
    let mut sub: Vec<String> = Vec::new();
    if !item.item_class.is_empty() {
        sub.push(item.item_class.clone());
    }
    if let Some(l) = item.item_level {
        sub.push(format!("iLvl {l}"));
    }
    if let Some(q) = item.quality {
        sub.push(format!("Q {q}%"));
    }
    let title = div()
        .flex_1()
        .min_w(px(0.))
        .flex()
        .flex_col()
        .window_control_area(WindowControlArea::Drag)
        .child(
            div()
                .flex()
                .items_baseline()
                .gap(px(6.))
                .child(
                    div()
                        .text_size(px(14.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(rarity_color(&item.rarity)))
                        .truncate()
                        .child(SharedString::from(item.name.clone())),
                )
                .when(!item.base.is_empty() && item.base != item.name, |d| {
                    d.child(small(item.base.clone(), theme::MUTED).truncate())
                }),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(small(sub.join(" · "), theme::FAINT))
                .when(item.corrupted, |d| d.child(chip("Corrupted", theme::DANGER).text_size(px(10.))))
                .when_some(item.forged.clone(), |d, by| {
                    d.child(chip(format!("Forged: {by}"), theme::GOLD).text_size(px(10.)))
                })
                .child(chip(league, theme::INFO).text_size(px(10.))),
        );
    div()
        .flex()
        .items_start()
        .gap(px(6.))
        .child(title)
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

/// "Searching…", the error with a retry, or nothing.
fn phase_line(p: &PriceCheck, market: &Market, st: &Entity<Pover>) -> Option<Div> {
    let line = match &p.phase {
        Phase::Waiting => small("Loading the trade site's data…", theme::MUTED),
        Phase::Searching => small(format!("Searching {}…", p.league), theme::MUTED),
        Phase::Failed(err) => div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(div().flex_1().text_size(px(12.)).text_color(rgb(theme::DANGER)).child(err.clone()))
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
        Phase::Done => return None,
    };
    let _ = market;
    Some(line)
}

/// Changes filter `i` of the open check.
fn edit_filter(state: &Entity<Pover>, i: usize, f: impl Fn(&mut Filter) + 'static) -> OnClick {
    edit(state, move |p| {
        if let Some(filter) = p.query.as_mut().and_then(|q| q.filters.get_mut(i)) {
            f(filter);
        }
    })
}

/// A min or max: the mouse wheel moves it, a click sets it to the item's value or clears it.
fn bound_cell(i: usize, max: bool, f: &Filter, st: &Entity<Pover>) -> impl IntoElement {
    let value = if max { f.max } else { f.min };
    let wheel = st.clone();
    div()
        .id(ElementId::Name(format!("pc-{}-{i}", if max { "max" } else { "min" }).into()))
        .w(px(46.))
        .h(px(20.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(3.))
        .border_1()
        .border_color(rgb(if value.is_some() && f.enabled { theme::BORDER_HI } else { theme::BORDER }))
        .bg(rgb(theme::PANEL))
        .cursor_pointer()
        .hover(|d| d.border_color(rgb(theme::ACCENT_DIM)))
        .font_family(theme::FONT_MONO)
        .text_size(px(11.))
        .text_color(rgb(match value {
            Some(_) if f.enabled => theme::TEXT,
            Some(_) => theme::MUTED,
            None => theme::FAINT,
        }))
        .child(value.map(format_number).unwrap_or_else(|| if max { "max".into() } else { "min".into() }))
        .on_click(edit_filter(st, i, move |f| f.flip_bound(max)))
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

fn filter_row(i: usize, f: &Filter, st: &Entity<Pover>) -> Div {
    let on = f.enabled;
    let check = div()
        .id(("pc-f", i))
        .flex_none()
        .size(px(14.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(3.))
        .border_1()
        .border_color(rgb(if on { theme::ACCENT } else { theme::BORDER_HI }))
        .bg(rgb(if on { theme::ACCENT } else { theme::PANEL }))
        .text_color(rgb(theme::ACCENT_INK))
        .text_size(px(10.))
        .cursor_pointer()
        .child(if on { "✓" } else { "" })
        .on_click(edit_filter(st, i, |f| f.enabled = !f.enabled));
    let tag = f.group.label();
    let mut row = div()
        .flex()
        .items_center()
        .gap(px(6.))
        .py(px(1.))
        .child(check)
        .when(!tag.is_empty(), |d| {
            let color = match f.group {
                FilterGroup::Pseudo => theme::ACCENT,
                FilterGroup::Property => theme::INFO,
                FilterGroup::Implicit | FilterGroup::Rune => theme::MUTED,
                FilterGroup::Crafted => theme::GOLD,
                _ => theme::TAG_TOWN,
            };
            d.child(chip(tag, color).text_size(px(9.)).flex_none())
        })
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .truncate()
                .text_size(px(12.))
                .text_color(rgb(if on { theme::TEXT } else { theme::FAINT }))
                .child(f.label.clone()),
        )
        .when_some(f.tier, |d, t| d.child(small(format!("T{t}"), theme::FAINT)));
    if f.value.is_some() || f.min.is_some() || f.max.is_some() {
        // − / + move the bound that matters: the min, or the max when lower is better.
        let main_max = f.lower_better;
        row = row
            .child(icon_button(("pc-minus", i), "−", edit_filter(st, i, move |f| f.nudge(main_max, -1.0))))
            .child(icon_button(("pc-plus", i), "+", edit_filter(st, i, move |f| f.nudge(main_max, 1.0))))
            .child(bound_cell(i, false, f, st))
            .child(bound_cell(i, true, f, st));
    } else {
        row = row.child(div().w(px(140.)).flex_none());
    }
    row
}

fn search_view(p: &PriceCheck, market: &Market, st: &Entity<Pover>) -> Div {
    let mut view = div().flex().flex_col().gap(px(6.));
    let Some(q) = &p.query else {
        return view.children(phase_line(p, market, st));
    };

    // ---- options
    let mut opts = div().flex().flex_wrap().gap(px(4.));
    if let Some(cat) = q.category.filter(|_| q.name.is_none() && q.rarity == Some("nonunique")) {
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
            edit(st, |p| {
                let all = ListingStatus::ALL;
                let i = all.iter().position(|s| *s == p.status).unwrap_or(0);
                p.status = all[(i + 1) % all.len()];
            }),
        ));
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

    // ---- range and filters
    let spreads = [0u32, 5, 10, 20, 30].into_iter().map(|pct| {
        choice(
            ("pc-spread", pct as usize),
            format!("−{pct}%"),
            p.spread == pct,
            edit(st, move |p| {
                p.spread = pct;
                if let Some(q) = &mut p.query {
                    q.set_spread(pct as f64 / 100.0);
                }
            }),
        )
    });
    view = view.child(
        div()
            .flex()
            .items_center()
            .gap(px(4.))
            .child(small("From the item's rolls", theme::FAINT).mr(px(4.)))
            .children(spreads),
    );
    let mut rows: Vec<Div> =
        q.filters.iter().enumerate().filter(|(_, f)| !f.covered).map(|(i, f)| filter_row(i, f, st)).collect();
    let covered = q.filters.iter().filter(|f| f.covered).count();
    if covered > 0 {
        let label = if p.show_covered {
            "Hide the modifiers counted above ⌃".to_string()
        } else {
            format!("{covered} modifiers counted in DPS, crit or speed above ⌄")
        };
        rows.push(
            div().child(
                div()
                    .id("pc-covered")
                    .py(px(2.))
                    .cursor_pointer()
                    .text_size(px(11.))
                    .text_color(rgb(theme::MUTED))
                    .hover(|d| d.text_color(rgb(theme::TEXT)))
                    .child(label)
                    .on_click(act(st, |s, cx| {
                        if let Some(p) = &mut s.price {
                            p.show_covered = !p.show_covered;
                        }
                        cx.notify();
                    })),
            ),
        );
        if p.show_covered {
            rows.extend(q.filters.iter().enumerate().filter(|(_, f)| f.covered).map(|(i, f)| filter_row(i, f, st)));
        }
    }
    if !rows.is_empty() {
        view = view
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(small("Scroll over a number to change it; click it to set or clear.", theme::FAINT).flex_1())
                    .child(small("min", theme::FAINT).w(px(46.)).flex().justify_center())
                    .child(small("max", theme::FAINT).w(px(46.)).flex().justify_center()),
            )
            .child(
                div().id("pc-filters").max_h(px(340.)).overflow_y_scroll().flex().flex_col().gap(px(1.)).children(rows),
            );
    }
    if !q.unmatched.is_empty() {
        view = view.child(
            div()
                .flex()
                .flex_col()
                .child(small("Not searchable on the trade site:", theme::FAINT))
                .children(q.unmatched.iter().map(|l| small(format!("· {l}"), theme::FAINT))),
        );
    }

    // ---- actions
    let search_label = if p.dirty { "Search again" } else { "Search" };
    let search = act(st, |s, cx| s.price_search(cx));
    let mut actions = div().flex().items_center().gap(px(8.)).child(if p.dirty {
        primary_button("pc-search", search_label, search).into_any_element()
    } else {
        button("pc-search", search_label, search).into_any_element()
    });
    if let Some(url) = p.trade_page() {
        actions = actions.child(link("pc-site", "Open on the trade site ↗", move |_, _, _| open_external(&url)));
    }
    view = view.child(actions);
    view = view.children(phase_line(p, market, st));

    // ---- results
    if p.phase == Phase::Done
        && let Some(r) = &p.result
    {
        let prices: Vec<f64> = p
            .listings
            .iter()
            .filter_map(|l| l.price.as_ref().and_then(|pr| market.to_exalted(pr.amount, &pr.currency)))
            .collect();
        let mut summary = div().flex().items_center().gap(px(8.)).child(small(
            if r.total >= 10_000 { "10000+ listed".to_string() } else { format!("{} listed", r.total) },
            theme::MUTED,
        ));
        if let Some(e) = estimate(&prices) {
            let color = match e.confidence {
                Confidence::High => theme::GOOD,
                Confidence::Medium => theme::WARN,
                Confidence::Low => theme::FAINT,
            };
            // Exalted orbs per divine orb.
            let div_rate = market.divine_value("exalted").map(|v| 1.0 / v);
            let money = |ex: f64| match div_rate {
                Some(rate) if ex >= rate => format!("{} div", format_number(ex / rate)),
                _ => format!("{} ex", format_number(ex)),
            };
            let value = format!("≈ {}", money(e.value));
            let range = (e.high > e.low).then(|| format!("{} – {}", money(e.low), money(e.high)));
            summary = summary
                .child(
                    div()
                        .font_family(theme::FONT_MONO)
                        .text_size(px(14.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(theme::GOLD))
                        .child(value),
                )
                .child(small(e.confidence.label(), color))
                .children(range.map(|r| small(r, theme::FAINT)));
        } else if r.total == 0 {
            summary = summary.child(small("Nothing listed with these filters: try fewer or lower ones.", theme::WARN));
        }
        view = view.child(summary).child(listings(p, st));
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
    let mut list = div().id("pc-list").max_h(px(300.)).overflow_y_scroll().flex().flex_col().children(rows);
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
    view = view.children(phase_line(p, market, st));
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
            .child(header(p, &st, p.league.clone()))
            .child(div().h(px(1.)).bg(rgb(theme::BORDER)))
            .child(body);
        overlay::fit(&self.slot, content)
    }
}
