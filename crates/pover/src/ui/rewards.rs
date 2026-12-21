//! Rewards page: every permanent campaign bonus, where and how to get it, and what you should have by now.
//! Ticks are the same as on the guide: the log ticks a bonus when the game gives it, and a click ticks it by hand.

use gpui::prelude::FluentBuilder;
use gpui::{
    Context, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, div,
    px, rgb, rgba,
};
use pover_core::progress::bonus_key;
use pover_core::rewards::{BonusKind, BonusRow, bonus_rows, search_bonus};
use pover_core::tr;

use crate::theme;
use crate::ui::hud::bonus_color;
use crate::ui::main_window::{MainWindow, running_text};
use crate::ui::widgets::{check_line, chip, choice, icon_button, link, progress_bar, stat_card, tip};

/// The row's tag. A bench is something the campaign unlocks, an orb a guaranteed find, the rest quest items.
fn kind_label(r: &BonusRow) -> &'static str {
    if r.kind == BonusKind::Other && r.bonus.title.ends_with(" Bench") {
        return tr!("Unlock");
    }
    if r.kind == BonusKind::Other && r.bonus.title.ends_with(" Orb") {
        return tr!("Item");
    }
    match r.kind {
        BonusKind::Passive => tr!("Passive"),
        BonusKind::Spirit => tr!("Spirit"),
        BonusKind::Resist => tr!("Resistance"),
        BonusKind::Life => tr!("Life"),
        BonusKind::Mana => tr!("Mana"),
        BonusKind::Choice => tr!("Choice"),
        BonusKind::Other => tr!("Quest item"),
    }
}

/// What a row's tag means, on hover.
fn kind_hint(r: &BonusRow) -> &'static str {
    if r.kind == BonusKind::Other && r.bonus.title.ends_with(" Bench") {
        return tr!("Unlock: something the campaign opens for good, like a crafting bench.");
    }
    if r.kind == BonusKind::Other && r.bonus.title.ends_with(" Orb") {
        return tr!("Item: a sure find on the way, not a bonus by itself.");
    }
    match r.kind {
        BonusKind::Passive => tr!("Passive: passive skill points, and as many weapon set points."),
        BonusKind::Spirit => tr!("Spirit: raises your maximum Spirit for good."),
        BonusKind::Resist => tr!("Resistance: a permanent resistance bonus."),
        BonusKind::Life => tr!("Life: a permanent maximum life bonus."),
        BonusKind::Mana => tr!("Mana: a permanent maximum mana bonus."),
        BonusKind::Choice => tr!("Choice: you pick one of a few permanent bonuses."),
        BonusKind::Other => tr!("Quest item: an item the quest needs, picked up on the way; not a bonus by itself."),
    }
}

impl MainWindow {
    pub(crate) fn rewards_page(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let search = self.search_input("rewards", tr!("Search a reward or place (e.g. charm, Deshar, act 3)"), cx);
        let query = self.query("rewards", cx);
        let s = self.state.read(cx);
        let data = s.data;
        let view = s.guide.view(data, &s.config.guide);
        let current = view.current.map(|st| st.id.clone());
        let rows = bonus_rows(data, current.as_deref(), view.finished);
        let got: Vec<bool> = rows.iter().map(|r| s.is_checked(&bonus_key(r.bonus))).collect();

        // Totals over every bonus (filters do not change them).
        // Per kind: got, all, and what the guide's progress says you should have by now.
        let sum = |kind: BonusKind| {
            rows.iter().zip(&got).filter(|(r, _)| r.kind == kind).fold((0, 0, 0), |(g, t, e), (r, ok)| {
                let v = r.bonus.value.unwrap_or(0);
                (g + if *ok { v } else { 0 }, t + v, e + if r.behind { v } else { 0 })
            })
        };
        let (passive, spirit) = (sum(BonusKind::Passive), sum(BonusKind::Spirit));
        let total_label = |name: &str, expected: u32| {
            if expected > 0 { tr!("{} · {} by now", name, expected) } else { name.to_string() }
        };
        // The third card's kinds, each counted: resistances, life and mana, then the choices (charms, flasks…).
        let kind_count = |pick: &dyn Fn(BonusKind) -> bool| {
            rows.iter()
                .zip(&got)
                .filter(|(r, _)| pick(r.kind))
                .fold((0, 0), |(g, t), (_, ok)| (g + usize::from(*ok), t + 1))
        };
        let res = kind_count(&|k| k == BonusKind::Resist);
        let vitals = kind_count(&|k| matches!(k, BonusKind::Life | BonusKind::Mana));
        let choices = kind_count(&|k| k == BonusKind::Choice);
        let others: Vec<bool> = rows
            .iter()
            .zip(&got)
            .filter(|(r, _)| !matches!(r.kind, BonusKind::Passive | BonusKind::Spirit | BonusKind::Other))
            .map(|(_, g)| *g)
            .collect();
        let count = got.iter().filter(|g| **g).count();
        let pct = if rows.is_empty() { 0. } else { count as f32 * 100. / rows.len() as f32 };
        let missed = rows.iter().zip(&got).filter(|(r, ok)| r.behind && !**ok).count();

        // Where the guide is: the act and the step's number in it, as the Campaign page counts them.
        let here_at = view.current.map(|cur| {
            let k = view.steps.iter().filter(|st| st.act == cur.act).position(|st| st.id == cur.id).unwrap_or(0);
            (cur.act, k + 1)
        });
        // A total card is also a filter: a click lists only its rewards, a second click every kind again.
        let kind_on = self.pages.rw_kind;
        let kind_card = |k: u8, card: Div, cx: &Context<Self>| {
            let on = kind_on == k;
            div()
                .id(("rw-kind", k as usize))
                .flex_1()
                .min_w(px(0.))
                .flex()
                .rounded(px(6.))
                .cursor_pointer()
                .hover(|d| d.opacity(0.85))
                .when(on, |d| d.border_1().border_color(rgb(theme::accent())))
                .child(card)
                .tooltip(tip(vec![
                    tr!("Totals over Acts 1–6.").into(),
                    if on { tr!("Click: show every kind again") } else { tr!("Click: list only these rewards") }.into(),
                ]))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.pages.rw_kind = if this.pages.rw_kind == k { 0 } else { k };
                    cx.notify();
                }))
        };
        let stats = div()
            .flex()
            .gap(px(8.))
            .child(kind_card(
                1,
                stat_card(
                    format!("{}/{}", passive.0, passive.1),
                    // Each book gives as many weapon set points: both totals, each with its own number.
                    total_label(&tr!("Passive points · {}/{} weapon set points", passive.0, passive.1), passive.2),
                    theme::gold(),
                ),
                cx,
            ))
            .child(kind_card(
                2,
                stat_card(
                    format!("{}/{}", spirit.0, spirit.1),
                    total_label(tr!("Spirit from quests"), spirit.2),
                    theme::tag_town(),
                ),
                cx,
            ))
            .child(kind_card(
                3,
                // Each kind's count stays with its name: the segments wrap whole, never "life and mana" / "0/3".
                stat_card(
                    format!("{}/{}", others.iter().filter(|g| **g).count(), others.len()),
                    tr!("Other bonuses"),
                    theme::info(),
                )
                .child(
                    div().flex().flex_wrap().gap_x(px(6.)).text_size(px(11.)).text_color(rgb(theme::faint())).children(
                        [
                            tr!("resistances {}/{}", res.0, res.1),
                            tr!("life and mana {}/{}", vitals.0, vitals.1),
                            tr!("choices {}/{}", choices.0, choices.1),
                        ]
                        .into_iter()
                        .map(|t| div().whitespace_nowrap().child(t)),
                    ),
                ),
                cx,
            ))
            // Opens the list of the missed ones.
            .child(
                div()
                    .id("rw-missed")
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .when(missed > 0, |d| d.cursor_pointer().hover(|d| d.opacity(0.85)))
                    .child(stat_card(
                        // A check, not a big "0" that reads like a score: a count only once something is missed.
                        if missed > 0 { format!("{missed}") } else { "✓".to_string() },
                        // Missed is read from the guide: bonuses of the steps before yours.
                        if missed > 0 {
                            tr!("Missed so far · click to see them").to_string()
                        } else {
                            // How far the check reaches: the bonuses before your guide step.
                            match &here_at {
                                Some((a, k)) => tr!("None missed up to Act {}, step {}", a, k),
                                None => tr!("None missed (by your guide step)").to_string(),
                            }
                        },
                        // Good news in green: grey would read as disabled.
                        if missed > 0 { theme::danger() } else { theme::good() },
                    ))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if missed > 0 {
                            this.pages.rw_status = 3;
                            cx.notify();
                        }
                    })),
            );

        // Filters: "act 3" in the search wins over the act chips.
        let (query_act, _) = rows.first().map(|r| search_bonus(data, r, &query)).unwrap_or((None, true));
        let p = &self.pages;
        let act = query_act.unwrap_or(p.rw_act);
        let searching = !query.trim().is_empty();
        let acts: Vec<u32> = {
            let mut a: Vec<u32> = rows.iter().map(|r| r.bonus.act).collect();
            a.dedup();
            a
        };
        let act_chips = div().flex().gap(px(4.)).children(std::iter::once(0).chain(acts.iter().copied()).map(|a| {
            choice(("rw-act", a as usize), if a == 0 { tr!("All").into() } else { tr!("Act {}", a) }, act == a, {
                cx.listener(move |this, _, _, cx| {
                    this.pages.rw_act = a;
                    cx.notify();
                })
            })
        }));
        let behind = rows.iter().filter(|r| r.behind).count();
        let permanent = rows.iter().filter(|r| r.kind != BonusKind::Other).count();
        let status_chips = div().flex().gap(px(4.)).children(
            [
                (0u8, tr!("All ({})", rows.len())),
                (1, tr!("Should have by now ({})", behind)),
                (3, tr!("Missed ({})", missed)),
                (2, tr!("Still to get ({})", rows.len() - behind)),
                (4, tr!("Permanent only ({})", permanent)),
            ]
            .into_iter()
            .map(|(v, label)| {
                choice(("rw-st", v as usize), label, p.rw_status == v, {
                    cx.listener(move |this, _, _, cx| {
                        this.pages.rw_status = v;
                        cx.notify();
                    })
                })
            }),
        );

        let visible: Vec<(usize, &BonusRow)> = rows
            .iter()
            .enumerate()
            .filter(|(_, r)| act == 0 || r.bonus.act == act)
            .filter(|(_, r)| match p.rw_kind {
                1 => r.kind == BonusKind::Passive,
                2 => r.kind == BonusKind::Spirit,
                3 => !matches!(r.kind, BonusKind::Passive | BonusKind::Spirit | BonusKind::Other),
                _ => true,
            })
            .filter(|(i, r)| match p.rw_status {
                1 => r.behind,
                2 => !r.behind,
                3 => r.behind && !got[*i],
                4 => r.kind != BonusKind::Other,
                _ => true,
            })
            .filter(|(_, r)| search_bonus(data, r, &query).1)
            .collect();

        // "You are here": a line before the first reward still ahead of your guide step.
        let here_label = view.current.map(|cur| {
            let k = view.steps.iter().filter(|st| st.act == cur.act).position(|st| st.id == cur.id).unwrap_or(0);
            tr!("You are here · Act {}, step {}", cur.act, k + 1)
        });
        let mut here_done = here_label.is_none() || searching || act != 0 || !matches!(p.rw_status, 0 | 4);
        let here_line = |label: String| {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .py(px(3.))
                .px(px(6.))
                .child(div().size(px(7.)).rounded_full().bg(rgb(theme::accent())))
                .child(
                    div()
                        .flex_none()
                        .text_size(px(11.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(theme::accent()))
                        .child(label),
                )
                .child(div().flex_1().h(px(1.)).bg(rgba(theme::with_alpha(theme::accent(), 0.5))))
                .child(
                    div()
                        .flex_none()
                        .text_size(px(11.))
                        .text_color(rgb(theme::muted()))
                        .child(tr!("Everything below is still ahead")),
                )
        };
        let mut groups: Vec<Div> = Vec::new();
        for a in &acts {
            let in_act: Vec<&(usize, &BonusRow)> = visible.iter().filter(|(_, r)| r.bonus.act == *a).collect();
            if in_act.is_empty() {
                continue;
            }
            let all_in_act: Vec<usize> = (0..rows.len()).filter(|i| rows[*i].bonus.act == *a).collect();
            let got_in_act = all_in_act.iter().filter(|i| got[**i]).count();
            let closed = !searching && p.rw_closed.contains(a);
            let a = *a;
            let header = div()
                .id(("rw-act-h", a as usize))
                .flex()
                .items_center()
                .gap(px(8.))
                .py(px(4.))
                .cursor_pointer()
                .child(div().text_size(px(13.)).font_weight(FontWeight::BOLD).child(tr!("Act {}", a)))
                .child(div().flex_1().h(px(1.)).bg(rgb(theme::border())))
                .child(
                    div().font_family(theme::FONT_MONO).text_size(px(11.)).text_color(rgb(theme::muted())).child(tr!(
                        "{} of {} collected",
                        got_in_act,
                        all_in_act.len()
                    )),
                )
                .child(div().w(px(14.)).text_color(rgb(theme::faint())).child(if closed { "▸" } else { "▾" }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.pages.rw_closed.remove(&a) {
                        this.pages.rw_closed.insert(a);
                    }
                    cx.notify();
                }));
            let mut group = div().flex().flex_col().gap(px(2.)).child(header);
            for (i, r) in in_act {
                if !here_done && !r.behind {
                    here_done = true;
                    if !closed && let Some(label) = here_label.clone() {
                        group = group.child(here_line(label));
                    }
                }
                if !closed {
                    group = group.child(self.reward_row(*i, r, got[*i], cx));
                }
            }
            groups.push(group);
        }

        let list = if groups.is_empty() {
            div().py(px(20.)).text_color(rgb(theme::muted())).child(tr!("Nothing found with this search or filter."))
        } else {
            div().flex().flex_col().gap(px(8.)).children(groups)
        };

        div()
            .id("rewards-page")
            .size_full()
            .overflow_y_scroll()
            .p(px(10.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_weight(FontWeight::BOLD)
                            .child(tr!("Rewards & permanent bonuses")),
                    )
                    .child(div().flex_1()),
            )
            .child(stats)
            .child(progress_bar(pct, theme::accent()))
            .child(div().flex().items_center().gap(px(6.)).child(div().flex_1().child(search)).when(searching, |d| {
                d.child(icon_button("rw-clear", "✕", cx.listener(|this, _, _, cx| this.set_query("rewards", "", cx))))
            }))
            .child({
                // Two filters, each named, with a line between them.
                let named = |name: &'static str, chips: Div| {
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(div().text_size(px(11.)).text_color(rgb(theme::faint())).child(name))
                        .child(chips)
                };
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(12.))
                    .child(named(tr!("Act"), act_chips))
                    .child(div().w(px(1.)).h(px(18.)).bg(rgb(theme::border_hi())))
                    .child(named(tr!("Show"), status_chips))
            })
            .child(list)
    }

    fn reward_row(&self, i: usize, r: &BonusRow, got: bool, cx: &Context<Self>) -> Div {
        let b = r.bonus;
        let open = self.pages.rw_open.contains(&i);
        let key = bonus_key(b);
        let state = self.state.clone();
        let step_id = r.step.map(|s| s.id.clone());
        // The step's number in its act, as the Campaign page counts them.
        let step_no = r.step.and_then(|st| {
            let s = self.state.read(cx);
            let view = s.guide.view(s.data, &s.config.guide);
            view.steps.iter().filter(|x| x.act == st.act).position(|x| x.id == st.id).map(|k| k + 1)
        });
        let missed = r.behind && !got;
        let color = bonus_color(&b.cat);
        // Details only when there is more than the row shows: the choices, a warning, or a long "how".
        let more = !b.options.is_empty() || b.warn.is_some() || b.how.chars().count() > 150;
        let line = div()
            .id(("rw-row", i))
            .group("rw-row")
            .flex()
            .items_start()
            .gap(px(8.))
            .px(px(6.))
            .py(px(5.))
            .rounded(px(4.))
            .when(more, |d| d.cursor_pointer())
            .hover(|d| d.bg(rgb(theme::panel_hi())))
            .when(r.now, |d| {
                d.bg(rgba(theme::with_alpha(theme::accent(), 0.10))).border_l_2().border_color(rgb(theme::accent()))
            })
            .child(div().w(px(22.)).flex_none().child(check_line(
                ("rw-check", i),
                got,
                "",
                color,
                18.,
                move |_, _, cx| {
                    cx.stop_propagation();
                    state.update(cx, |s, cx| s.toggle_check(&key, cx))
                },
            )))
            // Each kind in the colour of its total card above (passive gold, Spirit purple, resistances blue, life
            // and mana green, a pick of yours pink). Unlocks and items are no permanent stat: an outline, no fill.
            // Left-aligned in a fixed column: every badge starts at the same x.
            .child(
                div()
                    .id(("rw-tag", i))
                    .w(px(84.))
                    .flex_none()
                    .flex()
                    .justify_start()
                    .tooltip(tip(vec![kind_hint(r).into()]))
                    .child(
                        if r.kind == BonusKind::Other {
                            div()
                                .px(px(6.))
                                .py(px(1.))
                                .rounded(px(3.))
                                .border_1()
                                .border_color(rgb(theme::border_hi()))
                                .text_color(rgb(theme::muted()))
                                .child(kind_label(r).to_uppercase())
                        } else {
                            chip(kind_label(r).to_uppercase(), color)
                        }
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(10.)),
                    ),
            )
            // What you get, and under it how to get it (two lines at most; the details hold all of it).
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .flex_col()
                    // The reward first, then where (grey), as the Campaign page writes a step and its area.
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_baseline()
                            .gap_x(px(8.))
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(if got { theme::muted() } else { theme::text() }))
                                    .child(pover_core::i18n::game_text(&b.title)),
                            )
                            // A Book of Specialisation gives as many weapon set points too (the log has both lines).
                            .when(r.kind == BonusKind::Passive && b.value.is_some(), |d| {
                                d.child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(rgb(theme::gold()))
                                        .child(tr!("+{} weapon set points", b.value.unwrap_or(0))),
                                )
                            })
                            // What the row opens, in words, beside the title.
                            .when(more, |d| {
                                let label = match (b.options.is_empty(), open) {
                                    (false, false) => tr!("Choices ▸"),
                                    (false, true) => tr!("Choices ▾"),
                                    (true, false) => tr!("Details ▸"),
                                    (true, true) => tr!("Details ▾"),
                                };
                                d.child(div().text_size(px(11.)).text_color(rgb(theme::accent())).child(label))
                            }),
                    )
                    // Where, at the start of the second line (the same place on every row), then how.
                    .when(!open, |d| {
                        d.child(
                            div()
                                .max_w(px(860.))
                                .overflow_hidden()
                                .line_clamp(2)
                                .text_ellipsis()
                                .text_size(px(12.))
                                .text_color(rgb(theme::muted()))
                                .child(
                                    gpui::StyledText::new(if b.place.is_empty() {
                                        running_text(&b.how)
                                    } else {
                                        format!("{} · {}", b.place, running_text(&b.how))
                                    })
                                    .with_highlights([(
                                        0..b.place.len(),
                                        gpui::HighlightStyle {
                                            color: Some(rgb(theme::text()).into()),
                                            ..Default::default()
                                        },
                                    )]),
                                ),
                        )
                    })
                    .when(open, |d| {
                        d.child(div().text_size(px(12.)).text_color(rgb(theme::text())).child(b.place.clone()))
                    }),
            )
            .when(missed, |d| d.child(chip(tr!("Missed?"), theme::warn())))
            .when(r.now, |d| d.child(chip(tr!("Now"), theme::accent())))
            // Straight to the guide's step; the row itself opens the details.
            .when_some(step_id.clone(), |d, id| {
                d.child(
                    div()
                        .id(("rw-go", i))
                        .flex_none()
                        .px(px(6.))
                        .py(px(1.))
                        .rounded(px(3.))
                        .text_size(px(11.))
                        // On every row, quiet (faint until the row is under the mouse): ten of these must not be the
                        // loudest thing on the page.
                        // A link's colour (dimmed, so ten of them stay quiet), full accent on the row of now.
                        .text_color(rgb(if r.now { theme::accent() } else { theme::accent_dim() }))
                        .group_hover("rw-row", |d| d.text_color(rgb(theme::accent())))
                        .hover(|d| {
                            d.text_color(rgb(theme::accent())).bg(rgba(theme::with_alpha(theme::accent(), 0.12)))
                        })
                        .child(match step_no {
                            Some(n) => tr!("Step {} ›", n),
                            None => tr!("Guide step ›").to_string(),
                        })
                        .tooltip(tip(vec![tr!("Go to this step in the guide").into()]))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.go_to_step(&id, cx);
                        })),
                )
            })
            .when(more, |d| {
                d.on_click(cx.listener(move |this, _, _, cx| {
                    if !this.pages.rw_open.remove(&i) {
                        this.pages.rw_open.insert(i);
                    }
                    cx.notify();
                }))
            });
        let mut row = div().flex().flex_col().child(line);
        if open {
            let mut details = div()
                .ml(px(32.))
                .mb(px(4.))
                .pl(px(10.))
                .border_l_1()
                .border_color(rgb(theme::border_hi()))
                .flex()
                .flex_col()
                .gap(px(3.))
                .text_size(px(12.))
                .child(div().text_color(rgb(theme::muted())).child(running_text(&b.how)));
            for o in &b.options {
                details = details.child(div().text_color(rgb(theme::text())).child(format!("• {o}")));
            }
            if let Some(w) = &b.warn {
                details = details.child(div().text_color(rgb(theme::warn())).child(format!("⚠ {w}")));
            }
            if let Some(id) = step_id {
                details = details.child(link(
                    ("rw-go-link", i),
                    tr!("Go to this step →"),
                    cx.listener(move |this, _, _, cx| {
                        this.go_to_step(&id, cx);
                    }),
                ));
            }
            row = row.child(details);
        }
        row
    }
}
