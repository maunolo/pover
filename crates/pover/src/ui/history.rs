//! Price checks page: every price check, newest first, grouped by day, with what it was worth then and the search
//! to open again on the trade site.

use gpui::prelude::FluentBuilder;
use gpui::{
    Context, Div, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement,
    Styled, div, px, rgb, rgba,
};
use pover_core::price_log::PriceRecord;
use pover_core::tr;
use pover_core::trade::Confidence;

use crate::state::now_ms;
use crate::theme;
use crate::ui::item::rarity_color;
use crate::ui::main_window::MainWindow;
use crate::ui::widgets::{button, chip, choice, panel, section_title, tip};
use crate::win32::shell::local_time;
use crate::win32::window::open_external;

const DAY_MS: u64 = 86_400_000;

fn small(text: impl Into<gpui::SharedString>, color: u32) -> Div {
    div().text_size(px(11.)).text_color(rgb(color)).child(text.into())
}

/// "Today", "Yesterday", or the day in words like them: "Sunday, 14 December" (the year when it isn't this one).
fn day_label(ms: u64, now: u64) -> String {
    let day = |t: u64| local_time(t).map(|(y, m, d, _, _)| (y, m, d));
    let this = day(ms);
    if this.is_some() && this == day(now) {
        tr!("Today").into()
    } else if this.is_some() && this == day(now.saturating_sub(DAY_MS)) {
        tr!("Yesterday").into()
    } else {
        let year_now = day(now).map(|(y, _, _)| y);
        this.map(|(y, m, d)| {
            let date = tr!("{}, {} {}", weekday_name(weekday(y.into(), m.into(), d.into())), d, month_name(m.into()));
            if Some(y) == year_now { date } else { format!("{date} {y}") }
        })
        .unwrap_or_default()
    }
}

/// The day of the week of a date, 0 for Sunday (Sakamoto's method).
fn weekday(y: u32, m: u32, d: u32) -> u32 {
    const T: [u32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if m < 3 { y - 1 } else { y };
    (y + y / 4 - y / 100 + y / 400 + T[(m as usize).clamp(1, 12) - 1] + d) % 7
}

fn weekday_name(w: u32) -> &'static str {
    match w {
        0 => tr!("Sunday"),
        1 => tr!("Monday"),
        2 => tr!("Tuesday"),
        3 => tr!("Wednesday"),
        4 => tr!("Thursday"),
        5 => tr!("Friday"),
        _ => tr!("Saturday"),
    }
}

pub(crate) fn month_name(m: u32) -> &'static str {
    match m {
        1 => tr!("January"),
        2 => tr!("February"),
        3 => tr!("March"),
        4 => tr!("April"),
        5 => tr!("May"),
        6 => tr!("June"),
        7 => tr!("July"),
        8 => tr!("August"),
        9 => tr!("September"),
        10 => tr!("October"),
        11 => tr!("November"),
        _ => tr!("December"),
    }
}

/// A line searched, its bounds written as the price check shows them: "+42% to Critical Damage Bonus  min 38"
/// rather than "(38+)".
fn searched_line(line: &str, width: f32) -> Div {
    let split = line.trim_end().strip_suffix(')').and_then(|l| {
        let at = l.rfind(" (")?;
        let inner = &l[at + 2..];
        // As market::filter_line writes them: "(38+)", "(38–45)", "(≤ 45)", "(38)".
        let num = |t: &str| t.replace(',', "").parse::<f64>().is_ok();
        let bound = if let Some(min) = inner.strip_suffix('+') {
            num(min).then(|| tr!("min {}", min))
        } else if let Some(max) = inner.strip_prefix("≤ ") {
            num(max).then(|| tr!("max {}", max))
        } else if let Some((a, b)) = inner.split_once('–') {
            (num(a) && num(b)).then(|| format!("{a}–{b}"))
        } else {
            num(inner).then(|| inner.to_string())
        }?;
        Some((l[..at].to_string(), bound))
    });
    match split {
        // The text in a column of its own, so every bound starts at the same x.
        Some((text, bound)) => {
            div().flex().items_baseline().gap(px(8.)).child(small(text, theme::text()).w(px(width)).flex_none()).child(
                // A value, not a link: in the text colour (the accent is for actions).
                div()
                    .font_family(theme::FONT_MONO)
                    .text_size(px(11.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(theme::text()))
                    .child(bound),
            )
        }
        None => small(line.to_string(), theme::text()),
    }
}

/// The width of the lines' column: the longest line's (about 6 px a character at this size), so each bound sits
/// close after its line.
fn lines_width(lines: &[String]) -> f32 {
    let longest = lines.iter().map(|l| l.rfind(" (").map_or(l.len(), |at| at)).max().unwrap_or(0);
    (longest as f32 * 5.6 + 12.).clamp(160., 460.)
}

/// When a check ran, as the day headers say days: "Friday, 18 December, 13:43" (the year when it isn't this one).
fn checked_at(ms: u64, now: u64) -> String {
    let Some((y, m, d, h, mi)) = local_time(ms) else { return String::new() };
    let date = tr!("{}, {} {}", weekday_name(weekday(y.into(), m.into(), d.into())), d, month_name(m.into()));
    let year = (local_time(now).map(|t| t.0) != Some(y)).then(|| format!(" {y}")).unwrap_or_default();
    format!("{date}{year}, {h:02}:{mi:02}")
}

fn clock(ms: u64) -> String {
    local_time(ms).map(|(_, _, _, h, mi)| format!("{h:02}:{mi:02}")).unwrap_or_default()
}

fn confidence_color(c: Confidence) -> u32 {
    match c {
        Confidence::High => theme::good(),
        Confidence::Medium | Confidence::Low => theme::warn(),
    }
}

impl MainWindow {
    pub(crate) fn history_page(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let search = self.search_input("history", tr!("Filter by name, base, item class or line…"), cx);
        let query = self.query("history", cx);
        let st = self.state.clone();
        let s = self.state.read(cx);
        let total = s.price_log.len();
        let kind = self.pages.history_kind;
        let mut records: Vec<PriceRecord> = s
            .price_log
            .iter()
            .filter(|r| r.matches(&query))
            .filter(|r| match kind {
                1 => !r.bulk,
                2 => r.bulk,
                3 => r.value.is_some(),
                _ => true,
            })
            .cloned()
            .collect();
        let by_value = self.pages.history_by_value;
        if by_value {
            // In divine orbs, so checks of different days (and rates) compare.
            let worth = |r: &PriceRecord| r.value.map(|v| v / r.div_rate.filter(|d| *d > 0.0).unwrap_or(1.0));
            records.sort_by(|a, b| worth(b).unwrap_or(-1.0).total_cmp(&worth(a).unwrap_or(-1.0)));
        }
        let hotkey = s.config.hotkeys.price_check.clone();
        let league = s.league();
        let page = div().id("history-page").size_full().overflow_y_scroll().p(px(10.)).flex().flex_col().gap(px(8.));

        let clear_armed = self.armed("history-clear");
        let header = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(div().text_size(px(15.)).font_weight(FontWeight::BOLD).child(tr!("Price checks")))
            // How many there are, and how many are kept at most (the oldest go past it).
            .when(total > 0, |d| {
                d.child(chip(
                    if total == 1 {
                        tr!("1 check · the last {} are kept", pover_core::price_log::KEEP)
                    } else {
                        tr!("{} checks · the last {} are kept", total, pover_core::price_log::KEEP)
                    },
                    theme::muted(),
                ))
            })
            .child(div().flex_1())
            .when(total > 0, |d| {
                d.child(
                    button(
                        "history-clear",
                        if clear_armed {
                            tr!("Delete all {} checks? Click again", total)
                        } else {
                            tr!("Clear all").to_string()
                        },
                        cx.listener(move |this, _, _, cx| {
                            if this.confirmed("history-clear", cx) {
                                this.pages.history_open.clear();
                                this.state.update(cx, |s, cx| s.clear_price_records(cx));
                            }
                        }),
                    )
                    // Small, with its words in the danger colour like "Delete this check" (it can't be taken back);
                    // the question it asks once more gets the danger border too.
                    .text_size(px(11.))
                    .text_color(rgb(theme::danger()))
                    .when(clear_armed, |b| b.text_color(rgb(theme::danger())).border_color(rgb(theme::danger())))
                    .tooltip(tip(vec![
                        tr!("Deletes every price check kept here").into(),
                        tr!("Asks once more before it deletes.").into(),
                    ])),
                )
            });
        let page = page.child(header);
        if total == 0 {
            return page.child(panel().child(section_title(tr!("Nothing here yet"))).child(
                div().text_size(px(13.)).text_color(rgb(theme::muted())).child(tr!(
                    "Every price check lands here with its estimate, so you can see what an item was worth and open the same search again. Hover an item in game and press {}.",
                    hotkey
                )),
            ));
        }
        // A long list must not squeeze the filter box.
        let kinds = [tr!("All"), tr!("Items"), tr!("Bulk"), tr!("With a price")];
        let filters = div()
            .flex_none()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(4.))
            .child(div().w(px(360.)).child(search))
            .children(kinds.into_iter().enumerate().map(|(k, label)| {
                choice(
                    ("hist-kind", k),
                    label,
                    kind as usize == k,
                    cx.listener(move |this, _, _, cx| {
                        this.pages.history_kind = k as u8;
                        cx.notify();
                    }),
                )
            }))
            .child(div().flex_1())
            .child(small(tr!("Sort:"), theme::faint()))
            .child(choice(
                "hist-newest",
                tr!("Newest"),
                !by_value,
                cx.listener(|this, _, _, cx| {
                    this.pages.history_by_value = false;
                    cx.notify();
                }),
            ))
            .child(choice(
                "hist-value",
                tr!("Value"),
                by_value,
                cx.listener(|this, _, _, cx| {
                    this.pages.history_by_value = true;
                    cx.notify();
                }),
            ));
        let page = page.child(filters);
        if records.is_empty() {
            return page.child(small(tr!("No check matches the filter."), theme::muted()));
        }

        let now = now_ms();
        let mut list = div().flex_none().flex().flex_col().gap(px(2.));
        let mut last_day = String::new();
        for r in records {
            let day = day_label(r.at, now);
            // By value the days mix: no day headings.
            if !by_value && day != last_day {
                list = list.child(section_title(day.clone()).pt(px(if last_day.is_empty() { 0. } else { 8. })));
                last_day = day;
            }
            let open = self.pages.history_open.contains(&r.id);
            list = list.child(self.history_row(&r, open, &league, &st, cx));
        }
        page.child(list)
    }

    fn history_row(
        &self,
        r: &PriceRecord,
        open: bool,
        league: &str,
        st: &gpui::Entity<crate::state::Pover>,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = r.id;
        let mut about: Vec<String> = Vec::new();
        if !r.base.is_empty() && r.base != r.name {
            about.push(r.base.clone());
        }
        if !r.item_class.is_empty() {
            about.push(r.item_class.clone());
        }
        if let Some(l) = r.item_level {
            // As the game writes it.
            about.push(tr!("Item Level {}", l));
        }
        // The league only when it isn't the one played now (Standard, another league): then it stands out, as a tag.
        let other_league = (!r.league.is_empty() && r.league != league).then(|| r.league.clone());
        let mut facts: Vec<Div> = Vec::new();
        // A bulk check prices one of the currency ("each", beside the price); under it, on a line of its own, the
        // stack copied and its worth, so the facts after it keep to one line.
        let stack_line = (r.bulk && r.value.is_some())
            .then(|| r.stack.zip(r.stack_total()))
            .flatten()
            .map(|(n, total)| small(tr!("×{} = {} total", n, total), theme::muted()));
        if let Some(range) = r.range_label() {
            facts.push(small(range, theme::muted()));
        }
        if let Some(c) = r.confidence {
            facts.push(small(c.label(), confidence_color(c)));
        }
        if r.private {
            facts.push(small(tr!("searched in your browser"), theme::muted()));
        }
        // Nothing listed: the way on, the same search with fewer filters on the site.
        if !r.private && r.value.is_none() && r.listed == 0 {
            facts.push(small(tr!("try fewer filters on the trade site"), theme::muted()));
        }
        // "0 listed" would repeat "nothing listed".
        if !r.private && !(r.value.is_none() && r.listed == 0) {
            let text = match (r.bulk, r.listed) {
                (true, 1) => tr!("1 offer").to_string(),
                (true, n) => tr!("{} offers", n),
                (false, 10_000..) => tr!("10000+ listed").to_string(),
                (false, 1) => tr!("1 listed").to_string(),
                (false, n) => tr!("{} listed", n),
            };
            facts.push(small(text, theme::faint()));
        }
        let mut facts_row = div().flex().flex_wrap().items_center().gap(px(6.));
        // Each "·" goes with the fact after it: a wrapped line starts with "· 37 offers", never ends on a lone "·".
        for (n, f) in facts.into_iter().enumerate() {
            facts_row = facts_row.child(if n > 0 {
                div().flex().items_center().gap(px(6.)).child(small("·", theme::faint())).child(f)
            } else {
                f
            });
        }
        let value_color = if r.value.is_some() { theme::gold() } else { theme::faint() };
        // The first two lines searched, their text only ("+42% to Critical Damage Bonus"), then how many more. A
        // unique is found by its name: that comes first.
        let mut searched: Vec<String> = Vec::new();
        if r.rarity == "Unique" && !r.name.is_empty() && r.name != r.base {
            searched.push(tr!("By name: {}", r.name));
        }
        let mut all_lines: Vec<SharedString> = Vec::new();
        if !r.bulk {
            let texts: Vec<&str> = r.lines.iter().map(|l| l.rfind(" (").map_or(l.as_str(), |at| &l[..at])).collect();
            all_lines = r.lines.iter().map(|l| SharedString::from(l.clone())).collect();
            searched.extend(texts.iter().take(2).map(|t| t.to_string()));
            if texts.len() > 2 {
                if let Some(last) = searched.last_mut() {
                    *last = tr!("{} · +{} more", last, texts.len() - 2);
                }
            }
        }
        let url = r.url.clone();
        let del = st.clone();
        // Delete sits in the opened row, away from the row's link and chevron, and asks once more: a check
        // deleted can't come back.
        let del_key = format!("hist-del:{id}");
        let del_armed = self.armed(&del_key);
        let summary = div()
            .id(ElementId::Name(format!("hist-{id}").into()))
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(8.))
            .py(px(6.))
            .cursor_pointer()
            .hover(|d| d.bg(rgba(theme::with_alpha(theme::panel_hi(), 0.7))))
            // The whole row opens its details (a chevron at its end says so).
            .child(
                div()
                    .w(px(38.))
                    .flex_none()
                    .font_family(theme::FONT_MONO)
                    .text_size(px(11.))
                    .text_color(rgb(theme::faint()))
                    .child(clock(r.at)),
            )
            // The name, then its price right beside it (not across the row), then the actions at the end.
            .child(
                div()
                    .w(px(330.))
                    .flex_none()
                    .min_w(px(0.))
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                div()
                                    .min_w(px(0.))
                                    .truncate()
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(rarity_color(&r.rarity)))
                                    .child(r.name.clone()),
                            )
                            .when(r.bulk, |d| d.child(chip(tr!("bulk"), theme::accent()).text_size(px(9.5))))
                            // Another league is information, not a problem: a quiet tag.
                            .children(other_league.map(|l| chip(l, theme::muted()).text_size(px(9.5)))),
                    )
                    .child(small(about.join(" · "), theme::faint()).truncate()),
            )
            .child(
                div()
                    .w(px(300.))
                    .flex_none()
                    .min_w(px(0.))
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(px(1.))
                    // A price in large type, its left edge on the same line as every row's; no price ("nothing
                    // listed", "private league") as a quiet tag.
                    .child(if r.value.is_some() {
                        div()
                            .flex()
                            .items_baseline()
                            .gap(px(5.))
                            .child(
                                div()
                                    .font_family(theme::FONT_MONO)
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(value_color))
                                    .child(r.value_label()),
                            )
                            .when(r.bulk, |d| d.child(small(tr!("each"), theme::muted())))
                    } else {
                        chip(r.value_label(), theme::muted())
                    })
                    .children(stack_line)
                    .child(facts_row),
            )
            // What was searched, in short (its first lines, without their bounds): two checks of the same base read
            // apart without opening them. The whole list is in the opened row.
            .child(
                div()
                    .id(ElementId::Name(format!("hist-lines-{id}").into()))
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .children(searched.into_iter().map(|l| small(l, theme::muted()).truncate()))
                    // Every line searched on hover (the "+N more" ones too), as the opened row lists them.
                    .when(all_lines.len() > 2, |d| d.tooltip(tip(all_lines.clone()))),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    // Quiet: the prices are what this page is read for; the link lights up under the mouse.
                    .child(
                        div()
                            .id(("hist-site", id as usize))
                            .text_size(px(12.))
                            .text_color(rgb(theme::muted()))
                            .cursor_pointer()
                            .hover(|d| d.text_color(rgb(theme::accent())).underline())
                            .child(tr!("Trade site ↗"))
                            .on_click(move |_, _, _| open_external(&url)),
                    ),
            )
            .child(
                div()
                    .w(px(14.))
                    .flex_none()
                    .flex()
                    .justify_center()
                    .text_size(px(14.))
                    .text_color(rgb(if open { theme::accent() } else { theme::faint() }))
                    .child(if open { "▾" } else { "›" }),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if !this.pages.history_open.remove(&id) {
                    this.pages.history_open.insert(id);
                }
                cx.notify();
            }));
        let mut row = div()
            .rounded(px(5.))
            .border_1()
            .border_color(rgb(if open { theme::border_hi() } else { theme::border() }))
            .bg(rgb(theme::panel()))
            .overflow_hidden()
            .child(summary);
        if open {
            // The lines under a header naming their two columns: the item's line, and what the search asked of it.
            let width = lines_width(&r.lines);
            let bounded = !r.bulk && r.lines.iter().any(|l| l.trim_end().ends_with(')'));
            let lines = if r.lines.is_empty() {
                vec![small(tr!("Searched by base and rarity only."), theme::muted())]
            } else {
                r.lines.iter().map(|l| searched_line(l, width)).collect()
            };
            let lines_head = if bounded {
                div()
                    .flex()
                    .items_baseline()
                    .gap(px(8.))
                    .pt(px(4.))
                    .child(small(tr!("Lines searched"), theme::faint()).w(px(width)).flex_none())
                    .child(small(tr!("Searched for"), theme::faint()))
            } else {
                small(if r.bulk { tr!("Exchange") } else { tr!("Lines searched") }, theme::faint()).pt(px(4.))
            };
            // What the search was: its lines (the item's roll, then the bound asked for), the settings it ran with,
            // and where and when. (The row has the estimate and the trade site link already.)
            let mut search = vec![tr!("Checked {}", checked_at(r.at, now_ms()))];
            if !r.league.is_empty() {
                search.push(tr!("in {}", r.league));
            }
            let settings = (!r.searched.is_empty()).then(|| {
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(4.))
                    .children(r.searched.iter().map(|t| chip(t.clone(), theme::muted())))
            });
            row = row.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .pl(px(56.))
                    .pr(px(10.))
                    .pb(px(8.))
                    .pt(px(2.))
                    .border_t_1()
                    .border_color(rgb(theme::border()))
                    .child(lines_head)
                    .children(lines)
                    .when(!r.bulk && r.lines.iter().any(|l| l.ends_with("+)")), |d| {
                        d.child(small(
                            tr!("Each line shows the item's own roll; after it, the minimum this search asked for."),
                            theme::faint(),
                        ))
                    })
                    .when_some(settings, |d, settings| {
                        d.child(small(tr!("Search settings"), theme::faint()).pt(px(4.))).child(settings)
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .pt(px(2.))
                            .child(small(search.join(" · "), theme::muted()).flex_1())
                            // In the danger colour: it can't be taken back.
                            .child(
                                div()
                                    .id(("hist-del", id as usize))
                                    .flex_none()
                                    .text_size(px(12.))
                                    .text_color(rgb(theme::danger()))
                                    .cursor_pointer()
                                    .hover(|d| d.underline())
                                    .child(if del_armed {
                                        tr!("Delete? Click again")
                                    } else {
                                        tr!("Delete this check")
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        if this.confirmed(&del_key, cx) {
                                            del.update(cx, |s, cx| s.delete_price_record(id, cx));
                                        }
                                    })),
                            ),
                    ),
            );
        }
        row
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_of_the_week() {
        // 14 December 2026 is a Monday; 1 January 2000 a Saturday; 29 February 2024 a Thursday.
        assert_eq!(weekday(2026, 12, 14), 1);
        assert_eq!(weekday(2000, 1, 1), 6);
        assert_eq!(weekday(2024, 2, 29), 4);
    }
}
