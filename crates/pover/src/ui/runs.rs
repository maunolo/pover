//! Runs page: the current campaign run against your record, act by act, a chart of both, past runs and a CSV
//! export.

use gpui::prelude::FluentBuilder;
use gpui::{
    Context, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, div,
    px, rgb, rgba,
};
use pover_core::timer::{PauseReason, TimerRun, TimerStatus, format_seconds, format_signed};
use pover_core::tr;

use crate::theme;
use crate::ui::main_window::MainWindow;
use crate::ui::widgets::{
    button, chip, disabled_button, link, panel, primary_button, progress_bar, section_title, stat_card,
};
use crate::win32::{shell, window::open_external};

/// Green when faster than the record, red when slower.
fn diff_color(diff: f64) -> u32 {
    if diff < 0.0 {
        theme::good()
    } else if diff > 0.0 {
        theme::danger()
    } else {
        theme::muted()
    }
}

/// "15 Dec 2026 06:33": the month by name, so the day and the month can't be mixed up.
fn run_date(ms: u64) -> String {
    let text = shell::date_time(ms);
    let months = [
        tr!("Jan"),
        tr!("Feb"),
        tr!("Mar"),
        tr!("Apr"),
        tr!("May"),
        tr!("Jun"),
        tr!("Jul"),
        tr!("Aug"),
        tr!("Sep"),
        tr!("Oct"),
        tr!("Nov"),
        tr!("Dec"),
    ];
    // date_time writes "dd/mm/yyyy hh:mm".
    let parts: Vec<&str> = text.splitn(2, ' ').collect();
    let date: Vec<&str> = parts.first().map(|d| d.split('/').collect()).unwrap_or_default();
    match (date.as_slice(), parts.get(1)) {
        ([d, m, y], Some(time)) => match m.parse::<usize>().ok().and_then(|m| months.get(m.wrapping_sub(1))) {
            Some(name) => format!("{d} {name} {y} {time}"),
            None => text.clone(),
        },
        _ => text.clone(),
    }
}

/// Width of the time columns (current, record, difference).
const TIME_W: f32 = 110.;

/// A time, right-aligned in its column so the digits line up (the mono font's figures are all one width).
fn cell(text: impl Into<gpui::SharedString>, w: f32, color: u32) -> Div {
    div()
        .w(px(w))
        .flex_none()
        .flex()
        .justify_end()
        .font_family(theme::FONT_MONO)
        .text_size(px(12.))
        .text_color(rgb(color))
        .child(text.into())
}

impl MainWindow {
    pub(crate) fn runs_page(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let s = self.state.read(cx);
        let data = s.data;
        let last_act = data.last_act();
        let env = s.timer_env();
        let status = s.timer.status(&s.config.timer, &env);
        let reason = s.timer.pause_reason(&s.config.timer, &env);
        let run: Option<TimerRun> = s.timer.state.run.clone();
        let best: Option<TimerRun> = s.timer.best_run(last_act).cloned();
        let view = s.guide.view(data, &s.config.guide);
        let history: Vec<TimerRun> = s.timer.state.history.clone();
        let current_act = s.timer.state.current_act;
        let tcfg = s.config.timer.clone();
        let pause_key = s.config.hotkeys.pause.clone();

        // One row per act of the campaign, whether or not the guide has its steps yet.
        struct ActRow {
            act: u32,
            secs: f64,
            rec: f64,
            done: usize,
            total: usize,
            first_step: Option<String>,
        }
        let acts: Vec<ActRow> = (1..=last_act)
            .map(|a| {
                let steps: Vec<(usize, &pover_core::data::Step)> =
                    view.steps.iter().enumerate().filter(|(_, st)| st.act == a).map(|(i, st)| (i, *st)).collect();
                ActRow {
                    act: a,
                    secs: run.as_ref().and_then(|r| r.acts.get(a as usize - 1).copied()).unwrap_or(0.0),
                    rec: best.as_ref().and_then(|r| r.acts.get(a as usize - 1).copied()).unwrap_or(0.0),
                    done: steps.iter().filter(|(i, _)| *i < view.index || view.finished).count(),
                    total: steps.len(),
                    first_step: steps.first().map(|(_, st)| st.id.clone()),
                }
            })
            .collect();
        // The act being timed is not done: its time so far against the record's whole act would read as a lead.
        let live_act = run.as_ref().filter(|r| !r.finished).map(|_| current_act);
        let compared: Vec<&ActRow> =
            acts.iter().filter(|r| r.secs > 0.0 && r.rec > 0.0 && Some(r.act) != live_act).collect();
        let comparison =
            (!compared.is_empty() && run.is_some()).then(|| compared.iter().map(|r| r.secs - r.rec).sum::<f64>());
        // The last act both have finished: what the lead or the lag counts up to.
        let compared_to = compared.last().map(|r| r.act).unwrap_or(0);

        let total = run.as_ref().map_or(0.0, TimerRun::total);
        let stats = div()
            .flex()
            .gap(px(8.))
            // The timer's state on the card too: a paused run says so beside its time.
            .child(if status == TimerStatus::Paused && run.is_some() {
                // Muted, not yellow: gold is the record's colour on the card beside it.
                stat_card(format_seconds(total), tr!("Total time · ❚❚ paused"), theme::muted())
            } else {
                stat_card(format_seconds(total), tr!("Total time"), theme::text())
            })
            .child(if run.is_some() {
                stat_card(tr!("Act {}", current_act), tr!("Current act"), theme::text())
            } else {
                // A value like the other cards, the state in words under it.
                stat_card("—".to_string(), tr!("Current act · not started yet"), theme::faint())
            })
            // The same four cards in every state: a value not known yet is a faint dash.
            .child(match &best {
                Some(b) => stat_card(format_seconds(b.total()), tr!("Best run"), theme::gold()),
                None => stat_card("—".to_string(), tr!("Best run · none finished yet"), theme::faint()),
            })
            .child(match comparison {
                Some(c) => stat_card(
                    format_signed(c),
                    if c < 0.0 {
                        tr!("After Act {} · ahead of the record", compared_to)
                    } else if c > 0.0 {
                        tr!("After Act {} · behind the record", compared_to)
                    } else {
                        tr!("After Act {} · level with the record", compared_to)
                    },
                    diff_color(c),
                ),
                None => stat_card("—".to_string(), tr!("Against the record"), theme::faint()),
            });

        let status_text = match (status, reason) {
            // Before any run: how one starts, beside the button that starts it.
            (TimerStatus::Idle, _) if run.is_none() => {
                tr!("Press Start, or just enter Act 1: the timer starts on its own.").to_string()
            }
            (TimerStatus::Idle, _) => tr!("Stopped").to_string(),
            (TimerStatus::Running, _) => tr!("Running").into(),
            (TimerStatus::Finished, _) => tr!("Finished").into(),
            // Who paused it, and how it goes on.
            (TimerStatus::Paused, Some(PauseReason::Manual) | None) if pause_key.is_empty() => {
                tr!("Paused by you: press Resume to go on").to_string()
            }
            (TimerStatus::Paused, Some(PauseReason::Manual) | None) => {
                tr!("Paused by you: press Resume or {} to go on", pause_key)
            }
            (TimerStatus::Paused, Some(r)) => tr!("Paused on its own ({}): it goes on by itself", r.label()),
        };
        let (toggle_state, export_state) = (self.state.clone(), self.state.clone());
        let has_runs = !history.is_empty() || run.is_some();
        let reset_armed = self.armed("runs-reset");
        let actions = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(
                div()
                    .flex_1()
                    .text_size(px(12.))
                    .text_color(rgb(match status {
                        TimerStatus::Running => theme::good(),
                        TimerStatus::Paused => theme::warn(),
                        TimerStatus::Finished => theme::accent(),
                        TimerStatus::Idle => theme::muted(),
                    }))
                    .child(status_text),
            )
            .child(primary_button(
                "runs-toggle",
                match status {
                    TimerStatus::Running => tr!("❚❚ Pause"),
                    TimerStatus::Paused => tr!("▶ Resume"),
                    _ => tr!("▶ Start"),
                },
                move |_, _, cx| toggle_state.update(cx, |s, cx| s.timer_toggle(cx)),
            ))
            // Before any run: there, but greyed, saying why.
            .when(!has_runs, |d| {
                d.child(disabled_button(
                    "runs-csv-off",
                    tr!("Export to a spreadsheet (CSV)"),
                    tr!("No runs yet: start the timer first. The file goes to your Documents folder, under Pover.")
                        .into(),
                ))
            })
            .when(has_runs, |d| {
                d.child(button(
                    "runs-csv",
                    tr!("Export to a spreadsheet (CSV)"),
                    cx.listener(move |this, _, _, cx| {
                        let s = export_state.read(cx);
                        if s.timer.state.history.is_empty() && s.timer.state.run.is_none() {
                            this.toast(tr!("No runs to export yet: start the timer first."), theme::warn(), cx);
                            return;
                        }
                        match s.export_runs_csv() {
                            Ok(path) => this.toast(tr!("CSV saved to {}", path.display()), theme::good(), cx),
                            Err(err) => this.toast(err, theme::danger(), cx),
                        }
                    }),
                ))
            })
            .when(has_runs, |d| {
                d.child(button("runs-folder", tr!("Open the export folder"), |_, _, _| {
                    if let Some(dir) = shell::documents().map(|d| d.join("Pover"))
                        && std::fs::create_dir_all(&dir).is_ok()
                    {
                        open_external(&dir.to_string_lossy());
                    }
                }))
            })
            // Last, apart from the exports behind a divider, in the danger colour: it throws the run away (a second
            // click confirms).
            .when(run.is_some(), |d| {
                d.child(div().mx(px(4.)).w(px(1.)).h(px(20.)).bg(rgb(theme::border_hi()))).child(
                    div()
                        .id("runs-reset")
                        .h(px(26.))
                        .px(px(10.))
                        .flex()
                        .items_center()
                        .rounded(px(4.))
                        .border_1()
                        .border_color(rgba(theme::with_alpha(theme::danger(), if reset_armed { 1.0 } else { 0.6 })))
                        .when(reset_armed, |d| d.bg(rgba(theme::with_alpha(theme::danger(), 0.18))))
                        .text_size(px(12.))
                        .text_color(rgb(theme::danger()))
                        .cursor_pointer()
                        .hover(|d| d.bg(rgba(theme::with_alpha(theme::danger(), 0.12))))
                        .child(if reset_armed { tr!("Reset the run? Click again") } else { tr!("↺ Reset") })
                        .tooltip(crate::ui::widgets::tip(vec![
                            tr!("Throws the current run away. Asks once more before it does.").into(),
                        ]))
                        .on_click(cx.listener(|this, _, _, cx| {
                            if this.confirmed("runs-reset", cx) {
                                this.state.update(cx, |s, cx| s.timer_reset(cx));
                            }
                        })),
                )
            });

        // Act table.
        let head = div()
            .flex()
            .gap(px(8.))
            .px(px(6.))
            .text_size(px(11.))
            .text_color(rgb(theme::faint()))
            .child(div().w(px(50.)).child(tr!("Act")))
            .child(div().flex_1().child(tr!("Progress")))
            .child(div().w(px(96.)).mr(px(16.)).flex().justify_end().child(tr!("Steps")))
            .child(div().w(px(TIME_W)).flex().justify_end().child(tr!("This run")))
            .child(div().w(px(TIME_W)).flex().justify_end().child(tr!("Record")))
            .child(div().w(px(TIME_W)).flex().justify_end().child(tr!("Difference")));
        let table_rows = acts.iter().map(|r| {
            // The act being timed: none before the first run starts.
            let on = run.is_some() && r.act == view.current.map(|st| st.act).unwrap_or(0) && !view.finished;
            let live = Some(r.act) == live_act;
            let diff = (r.secs > 0.0 && r.rec > 0.0 && !live).then_some(r.secs - r.rec);
            let pct = if r.total == 0 { 0. } else { r.done as f32 * 100. / r.total as f32 };
            let first = r.first_step.clone();
            div()
                .id(("runs-act", r.act as usize))
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(6.))
                .py(px(5.))
                .rounded(px(4.))
                .cursor_pointer()
                .hover(|d| d.bg(rgb(theme::panel_hi())))
                // Every row has the bar's room, so the selected one doesn't shift.
                .border_l_2()
                .border_color(if on { rgb(theme::accent()).into() } else { gpui::transparent_black() })
                // The act's name as the timer and the other pages write it.
                .child(
                    div()
                        .w(px(50.))
                        .flex_none()
                        .text_size(px(12.))
                        .text_color(rgb(if on { theme::accent() } else { theme::text() }))
                        .child(tr!("Act {}", r.act)),
                )
                // The bar fills its column up to the step count, so no gap opens between them.
                .child(div().flex_1().min_w(px(0.)).map(|d| {
                    if r.total > 0 {
                        // A finished act in a dimmed accent (the bar reads as filled, not as an empty track);
                        // green and red are kept for the time differences. Every bar has the column's full length:
                        // a partial act says so in the step count.
                        d.child(progress_bar(
                            pct,
                            if r.done == r.total { theme::accent_dim() } else { theme::accent() },
                        ))
                    } else {
                        d.text_size(px(11.))
                            .text_color(rgb(theme::faint()))
                            .child(tr!("Timed, but the guide has no steps for this act yet"))
                    }
                }))
                .child(
                    // A gutter after the count: it doesn't run into the times.
                    div()
                        .w(px(96.))
                        .mr(px(16.))
                        .flex_none()
                        .flex()
                        .justify_end()
                        .gap(px(4.))
                        .text_size(px(11.))
                        .text_color(rgb(theme::muted()))
                        // An act the guide covers in a few broad steps only: its count is rough, marked with a *
                        // that the line under the table explains in words (not a warning colour: nothing is wrong
                        // with the run).
                        .when(r.total > 0 && crate::ui::main_window::partial_act(r.act), |d| {
                            d.child(div().text_color(rgb(theme::faint())).child("*"))
                        })
                        .when(r.total > 0, |d| {
                            d.child(tr!("{} of {}", r.done, r.total))
                                .when(r.done == r.total, |d| d.child(div().text_color(rgb(theme::accent())).child("✓")))
                        }),
                )
                // An empty value is a faint dash in every column.
                .child(if r.secs > 0.0 {
                    cell(format_seconds(r.secs), TIME_W, theme::text())
                } else {
                    cell("—", TIME_W, theme::faint())
                })
                .child(if r.rec > 0.0 {
                    cell(format_seconds(r.rec), TIME_W, theme::muted())
                } else {
                    cell("—", TIME_W, theme::faint())
                })
                // The act being timed: how much of the record's act is left (or how far past it the run is).
                .child(if live && r.secs > 0.0 && r.rec > 0.0 && r.secs < r.rec {
                    cell(tr!("{} left on record", format_seconds(r.rec - r.secs)), TIME_W, theme::muted())
                        .font_family(theme::FONT_UI)
                        .text_size(px(11.))
                } else if live && r.secs > 0.0 && r.rec > 0.0 {
                    cell(tr!("{} past the record", format_signed(r.secs - r.rec)), TIME_W, theme::danger())
                        .font_family(theme::FONT_UI)
                        .text_size(px(11.))
                } else if live && r.secs > 0.0 {
                    cell(tr!("in progress"), TIME_W, theme::muted()).font_family(theme::FONT_UI).text_size(px(11.))
                } else {
                    cell(
                        diff.map(format_signed).unwrap_or_else(|| "—".into()),
                        TIME_W,
                        diff.map(diff_color).unwrap_or(theme::faint()),
                    )
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(id) = &first {
                        this.go_to_step(id, cx);
                    }
                }))
        });
        // When the timer stops on its own, as set in Settings, and where a run ends.
        let mut pauses = vec![tr!("at the login screen")];
        if tcfg.pause_in_hideout {
            pauses.push(tr!("in your hideout"));
        }
        if tcfg.pause_on_focus_loss {
            pauses.push(tr!("while the game isn't in front"));
        }
        let idle = tcfg.pause_afk.then(|| tr!("after {} s idle", tcfg.afk_seconds));
        let mut pauses: Vec<String> = pauses.into_iter().map(str::to_string).collect();
        pauses.extend(idle);
        let rules = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(6.))
            .px(px(6.))
            .text_size(px(11.))
            .text_color(rgb(theme::faint()))
            .child(tr!("The timer pauses {}. A run ends when you leave Act {}.", pauses.join(", "), last_act))
            .child(link(
                "runs-rules",
                tr!("Change in Settings"),
                cx.listener(|this, _, _, cx| {
                    this.tab = crate::ui::main_window::Tab::Settings;
                    this.pages.settings_section = Some(crate::ui::settings::section::HUD);
                    this.pages.settings_scroll.scroll_to_top_of_item(crate::ui::settings::section::HUD);
                    cx.notify();
                }),
            ));
        // The acts whose step count is rough, said in words under the table (the * in their row).
        let rough: Vec<String> = acts
            .iter()
            .filter(|r| r.total > 0 && crate::ui::main_window::partial_act(r.act))
            .map(|r| tr!("Act {}", r.act))
            .collect();
        let rough_note = (!rough.is_empty()).then(|| {
            div().px(px(6.)).text_size(px(11.)).text_color(rgb(theme::faint())).child(tr!(
                "* {}: the guide has the main route only, in a few broad steps, so the step count is rough. The timer works as in every act.",
                rough.join(", ")
            ))
        });
        let table = panel()
            .gap(px(2.))
            .child(head)
            .children(table_rows)
            .child(div().pt(px(4.)).child(rules))
            .children(rough_note);

        // Chart: current run against the record, per act.
        let bars: Vec<&ActRow> = acts.iter().filter(|r| r.secs > 0.0 || r.rec > 0.0).collect();
        let max = bars.iter().map(|r| r.secs.max(r.rec)).fold(1.0, f64::max);
        // Each bar with its time over it; the record's in a lighter grey than the panel, so it reads.
        let record_color = theme::with_alpha(theme::muted(), 0.45);
        // The act still being timed: a pale, outlined bar marked "so far", as it is not a whole act yet.
        let bar = |v: f64, color: u32, text: u32, partial: bool| {
            let h = if v > 0.0 { (v / max * 84.0).max(2.0) } else { 0.0 };
            div()
                .w(px(44.))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(2.))
                .when(v > 0.0, |d| {
                    d.child(
                        div()
                            .font_family(theme::FONT_MONO)
                            .text_size(px(10.))
                            .text_color(rgb(text))
                            .child(format_seconds(v)),
                    )
                })
                .when(partial && v > 0.0, |d| {
                    d.child(
                        div()
                            .text_size(px(9.))
                            .line_height(px(10.))
                            .text_color(rgb(theme::muted()))
                            .child(tr!("so far")),
                    )
                })
                .child(div().w(px(22.)).h(px(h as f32)).rounded_t(px(2.)).map(|d| {
                    if partial {
                        // (Only this run's bar is ever partial: its colour is the accent.)
                        d.bg(rgba(theme::with_alpha(theme::accent(), 0.28)))
                            .border_1()
                            .border_b_0()
                            .border_color(rgb(theme::accent()))
                    } else {
                        d.bg(rgba(color))
                    }
                }))
        };
        // Runs but no timed act yet: what the chart will show. Before any run, Past runs says it all (one card).
        let chart_empty = (bars.is_empty() && has_runs).then(|| {
            panel().child(section_title(tr!("Time per act"))).child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(theme::muted()))
                    .child(tr!("Your time per act charts here, beside your record.")),
            )
        });
        let chart = (!bars.is_empty()).then(|| {
            panel()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(section_title(tr!("Time per act")))
                        .child(div().flex_1())
                        .child(div().size(px(8.)).bg(rgb(theme::accent())))
                        .child(div().text_size(px(11.)).text_color(rgb(theme::muted())).child(tr!("This run")))
                        .child(div().size(px(8.)).bg(rgba(record_color)))
                        .child(div().text_size(px(11.)).text_color(rgb(theme::muted())).child(tr!("Record"))),
                )
                .child(div().h(px(140.)).flex().items_end().justify_around().children(bars.iter().map(|r| {
                    // Every act's slot the same width (two bars), whatever is drawn in it, so the acts stay evenly spaced.
                    div()
                        .min_w(px(90.))
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(4.))
                        .child(
                            div()
                                .flex()
                                .items_end()
                                .gap(px(2.))
                                // Only the bars there are: an act with the record alone (not reached in this run) has
                                // its label and difference centred under that one bar, not under an empty slot beside it.
                                .when(r.secs > 0.0, |d| {
                                    d.child(bar(
                                        r.secs,
                                        theme::with_alpha(theme::accent(), 1.0),
                                        theme::text(),
                                        Some(r.act) == live_act,
                                    ))
                                })
                                .when(r.rec > 0.0, |d| d.child(bar(r.rec, record_color, theme::muted(), false))),
                        )
                        .child(div().text_size(px(11.)).text_color(rgb(theme::faint())).child(tr!("Act {}", r.act)))
                        // The difference itself, under each act: what a runner looks for, too small to see in bars.
                        // The act being timed says what the table says: the record's time left (or how far past).
                        .child({
                            let live = Some(r.act) == live_act;
                            let whole = !live && r.secs > 0.0 && r.rec > 0.0;
                            let d = r.secs - r.rec;
                            let cell = div()
                                .font_family(theme::FONT_MONO)
                                .text_size(px(11.))
                                .font_weight(FontWeight::SEMIBOLD);
                            if whole {
                                cell.text_color(rgb(diff_color(d))).child(format_signed(d))
                            } else if live && r.secs > 0.0 && r.rec > 0.0 && d < 0.0 {
                                cell.font_family(theme::FONT_UI)
                                    .font_weight(FontWeight::NORMAL)
                                    .text_color(rgb(theme::muted()))
                                    .child(tr!("{} left", format_seconds(-d)))
                            } else if live && r.secs > 0.0 && r.rec > 0.0 {
                                cell.text_color(rgb(theme::danger())).child(format_signed(d))
                            } else {
                                cell.text_color(rgb(theme::faint())).child("—")
                            }
                        })
                })))
        });

        // Past runs: a table whose act columns line up, each act's best split (over finished runs) in green.
        let best_id = best.as_ref().map(|b| b.id.clone());
        let acts_n = last_act as usize;
        let best_split: Vec<f64> = (0..acts_n)
            .map(|a| {
                history
                    .iter()
                    .filter(|r| r.finished)
                    .filter_map(|r| r.acts.get(a).copied().filter(|v| *v > 0.0))
                    .fold(f64::INFINITY, f64::min)
            })
            .collect();
        const SPLIT_W: f32 = 64.;
        let past_head = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(6.))
            .text_size(px(11.))
            .text_color(rgb(theme::faint()))
            .child(div().w(px(130.)).flex_none().child(tr!("Started")))
            .child(div().w(px(110.)).flex_none().child(tr!("Character")))
            .child(div().w(px(70.)).flex_none().flex().justify_end().child(tr!("Total")))
            .child(div().w(px(70.)).flex_none().child(tr!("Result")))
            .child(div().w(px(76.)).flex_none().flex().justify_end().child(tr!("vs record")))
            .children(
                (1..=last_act).map(|a| div().w(px(SPLIT_W)).flex_none().flex().justify_end().child(tr!("Act {}", a))),
            )
            .child(div().flex_1());
        let past = history.iter().map(|r| {
            let id = r.id.clone();
            let key = format!("runs-del:{id}");
            let armed = self.armed(&key);
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(6.))
                .py(px(4.))
                .rounded(px(4.))
                .hover(|d| d.bg(rgb(theme::panel_hi())))
                .child(cell(run_date(r.started_at), 130., theme::muted()).justify_start())
                .child(
                    div()
                        .w(px(110.))
                        .flex_none()
                        .truncate()
                        .text_size(px(12.))
                        .child(r.character.clone().unwrap_or_else(|| "—".into())),
                )
                .child(cell(format_seconds(r.total()), 70., if r.finished { theme::text() } else { theme::muted() }))
                .child(div().w(px(70.)).flex_none().child(if best_id.as_deref() == Some(id.as_str()) {
                    chip(tr!("Record"), theme::gold())
                } else if r.finished {
                    chip(tr!("Finished"), theme::good())
                } else {
                    chip(tr!("Unfinished"), theme::faint())
                }))
                // A finished run's gap to the record, so no one works it out by hand.
                .child({
                    let gap = best.as_ref().filter(|b| r.finished && b.id != r.id).map(|b| r.total() - b.total());
                    match gap {
                        Some(g) => cell(format_signed(g), 76., diff_color(g)),
                        None => cell("—", 76., theme::faint()),
                    }
                })
                .children((0..acts_n).map(|a| {
                    let v = r.acts.get(a).copied().unwrap_or(0.0);
                    let top = v > 0.0 && r.finished && (v - best_split[a]).abs() < 0.5;
                    if v > 0.0 {
                        cell(format_seconds(v), SPLIT_W, if top { theme::good() } else { theme::muted() })
                            .when(top, |d| d.font_weight(FontWeight::BOLD))
                    } else {
                        cell("—", SPLIT_W, theme::faint())
                    }
                }))
                .child(div().flex_1())
                // A quiet ✕ (deleting is the rarest thing done here), a button asking again once clicked.
                .map(|d| {
                    let on_click = cx.listener(move |this, _, _, cx| {
                        if this.confirmed(&key, cx) {
                            this.state.update(cx, |s, cx| s.delete_run(&id, cx));
                        }
                    });
                    let el_id = gpui::ElementId::Name(format!("runs-del:{}", r.id).into());
                    if armed {
                        d.child(button(el_id, tr!("Delete? Click again"), on_click))
                    } else {
                        d.child(crate::ui::widgets::icon_button(el_id, "✕", on_click))
                    }
                })
        });
        let past_panel = panel()
            .gap(px(2.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(div().flex_1().child(section_title(tr!("Past runs ({})", history.len()))))
                    .when(!history.is_empty(), |d| {
                        // The one thing to know inline; the rest on hover.
                        d.child(
                            div()
                                .id("runs-legend")
                                .flex()
                                .items_center()
                                .gap(px(5.))
                                .text_size(px(11.))
                                .text_color(rgb(theme::muted()))
                                .child(div().size(px(8.)).rounded(px(2.)).bg(rgb(theme::good())))
                                .child(tr!("best act time"))
                                .child(div().text_color(rgb(theme::faint())).child("ⓘ"))
                                .tooltip(crate::ui::widgets::tip(vec![
                                    tr!("Green: your best time for that act").into(),
                                    tr!("✕ deletes a run (click twice)").into(),
                                    tr!("The record is the fastest finished run").into(),
                                ])),
                        )
                    }),
            )
            // Before any run: one plain line, no empty chart.
            .when(history.is_empty(), |d| {
                d.child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(theme::muted()))
                        .child(tr!(
                            "No past runs yet. Each finished run shows up here with its time per act, charted beside your record (the fastest run). You can export runs to a spreadsheet or delete them."
                        )),
                )
            })
            .when(!history.is_empty(), |d| d.child(past_head))
            .children(past);

        div()
            .id("runs-page")
            .size_full()
            .overflow_y_scroll()
            .p(px(10.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(div().text_size(px(15.)).font_weight(FontWeight::BOLD).child(tr!("Campaign runs")))
            .child(stats)
            .child(actions)
            .child(table)
            .children(chart)
            .children(chart_empty)
            .child(past_panel)
    }
}
