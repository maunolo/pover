//! Campaign HUD: the current guide step, the level indicator and the speedrun timer, over the game.

use gpui::prelude::FluentBuilder;
use gpui::{
    Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, Render, StatefulInteractiveElement,
    Styled, Subscription, Window, WindowControlArea, div, px, rgb, rgba,
};
use pover_core::data::BonusCategory;
use pover_core::progress::{bonus_key, optional_key};
use pover_core::rewards::{bonuses_of, rewards_of};
use pover_core::timer::{TimerStatus, format_seconds};
use pover_core::tr;

use crate::overlay::{self, Slot};
use crate::state::Pover;
use crate::theme;
use crate::ui::widgets::{check_line, icon_button, kind_tag, level_color, reward_chip, title_target};

pub struct Hud {
    slot: Slot,
    state: Entity<Pover>,
    _observe: Subscription,
}

impl Hud {
    pub fn new(slot: Slot, state: Entity<Pover>, cx: &mut Context<Self>) -> Self {
        let observe = cx.observe(&state, |_, _, cx| cx.notify());
        Self { slot, state, _observe: observe }
    }
}

pub fn bonus_color(cat: &BonusCategory) -> u32 {
    match cat {
        BonusCategory::Resist => theme::info(),
        BonusCategory::Spirit => theme::tag_town(),
        BonusCategory::Passive => theme::gold(),
        BonusCategory::Vitals => theme::good(),
        // A pick of the player's: its own colour, apart from the plain "other" rewards.
        BonusCategory::Choice => 0xf472b6,
        BonusCategory::Other => theme::text(),
    }
}

impl Render for Hud {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let wanted = crate::ui::guide_game::hud_pictures(self.state.read(cx));
        let pics = if wanted.is_empty() {
            Default::default()
        } else {
            self.state.update(cx, |s, cx| s.small_pictures(&wanted, cx))
        };
        let s = self.state.read(cx);
        let k = s.config.hud.scale.clamp(0.7, 1.6);
        let alpha = s.config.hud.opacity.clamp(0.3, 1.0);
        let sz = |v: f32| px(v * k);

        let area_id = s.game.area_id.clone().unwrap_or_default();
        let area_name = s.data.area_name(&area_id).to_string();
        let act = s.data.act_of(&area_id).filter(|a| *a <= s.data.last_act());
        let level = s.level_info();
        let view = s.guide.view(s.data, &s.config.guide);
        // In a hideout (or anywhere outside the acts), the act of the step the guide is on.
        let act = act.or_else(|| view.current.map(|st| st.act));

        let (prev, next, hide) = (self.state.clone(), self.state.clone(), self.state.clone());
        let header =
            div()
                .h(sz(26.))
                .px(sz(8.))
                .flex()
                .items_center()
                .gap(sz(6.))
                .border_b_1()
                .border_color(rgb(theme::border()))
                .child(
                    div()
                        .id("hud-drag")
                        .flex_1()
                        .h_full()
                        .flex()
                        .items_center()
                        .gap(sz(6.))
                        .overflow_hidden()
                        .window_control_area(WindowControlArea::Drag)
                        // The handle in the muted grey (faint, it was all but invisible: nothing said the HUD can be
                        // moved); it and the act never shrink, a long area name is cut instead.
                        .child(
                            div()
                                .flex_none()
                                .text_color(rgb(theme::mix(theme::muted(), theme::text(), 0.45)))
                                .text_size(sz(12.5))
                                .font_weight(FontWeight::BOLD)
                                .child("⋮⋮"),
                        )
                        .children(act.map(|a| {
                            div()
                                .flex_none()
                                .text_size(sz(12.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(theme::text()))
                                .child(tr!("Act {}", a))
                        }))
                        .child(
                            div()
                                .min_w(px(0.))
                                .truncate()
                                .text_size(sz(12.))
                                .text_color(rgb(theme::muted()))
                                .child(if act.is_some() { format!("· {area_name}") } else { area_name }),
                        ),
                )
                .child(
                    // The step within its act, as the Campaign page counts ("3/21" in Act 1), not the whole guide.
                    div().font_family(theme::FONT_MONO).text_size(sz(10.5)).text_color(rgb(theme::muted())).child({
                        let act_now = view.current.map(|st| st.act);
                        let in_act: Vec<usize> = view
                            .steps
                            .iter()
                            .enumerate()
                            .filter(|(_, st)| Some(st.act) == act_now)
                            .map(|(i, _)| i)
                            .collect();
                        match in_act.iter().position(|&i| i == view.index) {
                            Some(n) => tr!("step {} of {}", n + 1, in_act.len()),
                            None => tr!("step {} of {}", (view.index + 1).min(view.total), view.total),
                        }
                    }),
                )
                .child(
                    div().id("hud-prev-tip").tooltip(crate::ui::widgets::tip(vec![tr!("Previous step").into()])).child(
                        icon_button("hud-prev", "‹", move |_, _, cx| prev.update(cx, |s, cx| s.guide_prev(cx))),
                    ),
                )
                .child(
                    div().id("hud-next-tip").tooltip(crate::ui::widgets::tip(vec![tr!("Next step").into()])).child(
                        icon_button("hud-next", "›", move |_, _, cx| next.update(cx, |s, cx| s.guide_next(cx))),
                    ),
                )
                .child(icon_button("hud-hide", "×", move |_, _, cx| {
                    hide.update(cx, |s, cx| {
                        s.hud_hidden = true;
                        cx.notify();
                    })
                }));

        let mut body = div().px(sz(10.)).py(sz(8.)).flex().flex_col().gap(sz(4.));
        match view.current {
            Some(step) if !view.finished => {
                // As on the Campaign page: a boss's name only (not its article), bold, in a pale tint of the BOSS
                // tag's red; a place in a travel step's title stays plain. The accent means a link or a button.
                let range = title_target(&step.title, step.target.as_deref())
                    .filter(|_| step.kind == pover_core::data::StepKind::Boss)
                    .map(|r| {
                        let part = &step.title[r.clone()];
                        let skip = ["o ", "a ", "os ", "as ", "the ", "The "]
                            .iter()
                            .find(|a| part.starts_with(**a))
                            .map_or(0, |a| a.len());
                        if skip < r.len() { r.start + skip..r.end } else { r }
                    });
                // "Defeat the Bloated Miller", as the Campaign page words it (the same length: the boss's range holds).
                let shown = crate::ui::main_window::running_text(&step.title);
                let title = gpui::StyledText::new(gpui::SharedString::from(shown)).with_highlights(
                    range.filter(|r| r.end <= step.title.len() && r.start < r.end).map(|r| {
                        (
                            r,
                            gpui::HighlightStyle {
                                color: Some(rgb(theme::mix(theme::text(), theme::danger(), 0.35)).into()),
                                font_weight: Some(FontWeight::BOLD),
                                ..Default::default()
                            },
                        )
                    }),
                );
                body = body.child(
                    div().flex().items_start().gap(sz(6.)).child(kind_tag(&step.kind).flex_none().mt(sz(1.))).child(
                        div()
                            .flex_1()
                            .text_size(sz(14.))
                            .line_height(sz(18.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(theme::text()))
                            .child(title),
                    ),
                );
                let line = |text: String, color: u32| {
                    div().text_size(sz(12.)).line_height(sz(16.)).text_color(rgb(color)).child(text)
                };
                // The character well past the step's area (a guide left behind, a new character on an old run):
                // say so, and one click to the first step whose area fits the character.
                let top_of = |st: &pover_core::data::Step| {
                    s.data.area(&st.area).and_then(|a| a.level_max.or(a.level_min)).map(|l| l.ceil() as u32)
                };
                if let (Some(c), Some(top)) = (level.char_level, top_of(step))
                    && c >= top + 6
                {
                    let fits = view.steps.iter().skip(view.index + 1).find(|st| {
                        top_of(st).is_some_and(|t| {
                            pover_core::level::LevelInfo::new(Some(c), Some(t))
                                .diff
                                .is_some_and(|d| d < 3 + c as i32 / 16)
                        })
                    });
                    body = body.child(line(tr!("You're level {}, this step is for level {}.", c, top), theme::warn()));
                    if let Some(to) = fits {
                        let (id, state) = (to.id.clone(), self.state.clone());
                        // Its own size, not the HUD's width: a button, not a banner.
                        body = body.child(
                            div().flex().child(
                                div()
                                    .id("hud-jump")
                                    .flex()
                                    .items_center()
                                    .gap(sz(6.))
                                    .px(sz(8.))
                                    .py(sz(3.))
                                    .rounded(px(4.))
                                    .border_1()
                                    .border_color(rgba(theme::with_alpha(theme::accent(), 0.6)))
                                    .bg(rgba(theme::with_alpha(theme::accent(), 0.10)))
                                    .text_size(sz(12.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(theme::accent()))
                                    .cursor_pointer()
                                    .hover(|d| d.bg(rgba(theme::with_alpha(theme::accent(), 0.2))))
                                    .child(tr!("Jump to my level (Act {})", to.act))
                                    .on_click(move |_, _, cx| state.update(cx, |s, cx| s.guide_go_to(&id, cx))),
                            ),
                        );
                    }
                }
                // Bonuses tick themselves when the log shows them; both lists can be ticked by hand.
                let check = |id: (&'static str, usize), key: String, text: String, color: u32| {
                    let state = self.state.clone();
                    let checked = s.is_checked(&key);
                    check_line(id, checked, text, color, 12. * k, move |_, _, cx| {
                        state.update(cx, |s, cx| s.toggle_check(&key, cx))
                    })
                };
                for (i, b) in bonuses_of(s.data, step).into_iter().enumerate() {
                    body = body.child(check(
                        ("hud-bonus", i),
                        bonus_key(b),
                        pover_core::i18n::game_text(&b.title),
                        bonus_color(&b.cat),
                    ));
                }
                // A bullet only for a list: one note reads as a sentence.
                let list = step.notes.len() > 1;
                for n in step.notes.iter().take(4) {
                    body = body.child(line(if list { format!("· {n}") } else { n.clone() }, theme::muted()));
                }
                if s.config.guide.show_optionals {
                    for (i, o) in step.optionals.iter().enumerate().take(3) {
                        body = body.child(check(
                            ("hud-opt", i),
                            optional_key(&step.id, i),
                            tr!("(optional) {}", o.text),
                            theme::muted(),
                        ));
                    }
                }
                let rewards: Vec<_> = rewards_of(s.data, step).into_iter().flat_map(|r| r.items).collect();
                if !rewards.is_empty() {
                    body = body
                        .child(div().pt(sz(2.)).flex().flex_wrap().gap_1().children(rewards.iter().map(reward_chip)));
                }
                // In town: a reminder that the starred searches are one key away.
                if let Some(n) = s.vendor_tip() {
                    let key = s.config.hotkeys.regex_menu.clone();
                    body = body.child(
                        div()
                            .mt(sz(2.))
                            .px(sz(6.))
                            .py(sz(4.))
                            .rounded(px(4.))
                            .bg(rgba(theme::with_alpha(theme::gold(), 0.10)))
                            .flex()
                            .items_center()
                            .gap(sz(6.))
                            .child(div().text_size(sz(12.)).text_color(rgb(theme::gold())).child("◆"))
                            .child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .text_size(sz(12.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(theme::gold()))
                                            .child(tr!("Make the most of the vendor visit")),
                                    )
                                    .child(div().text_size(sz(11.)).text_color(rgb(theme::muted())).child(if n == 1 {
                                        tr!("1 favorite search available").to_string()
                                    } else {
                                        tr!("{} favorite searches available", n)
                                    })),
                            )
                            .when(!key.is_empty(), |d| {
                                d.child(
                                    div()
                                        .px(sz(5.))
                                        .rounded(px(3.))
                                        .border_1()
                                        .border_color(rgb(theme::border_hi()))
                                        .font_family(theme::FONT_MONO)
                                        .text_size(sz(11.))
                                        .text_color(rgb(theme::text()))
                                        .child(key),
                                )
                            }),
                    );
                }
            }
            _ => {
                body = body.child(div().text_size(sz(13.)).text_color(rgb(theme::good())).child(if view.finished {
                    tr!("Campaign complete")
                } else {
                    tr!("No guide step for this area")
                }));
            }
        }

        // The build guide's step, under the campaign's.
        body = body.children(crate::ui::guide_game::hud_line(s, &pics, k, &self.state));

        let show_timer = s.config.hud.show_timers && s.config.timer.enabled;
        let env = s.timer_env();
        let status = s.timer.status(&s.config.timer, &env);
        let reason = s.timer.pause_reason(&s.config.timer, &env);
        let footer = div()
            .h(sz(28.))
            .px(sz(8.))
            .flex()
            .items_center()
            .gap(sz(8.))
            .border_t_1()
            .border_color(rgb(theme::border()))
            .font_family(theme::FONT_MONO)
            .text_size(sz(12.))
            // A timer not started has no time to show: its state says it once, at the right.
            .when(show_timer && status != TimerStatus::Idle, |d| {
                let running = status == TimerStatus::Running;
                d.child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(if running { theme::text() } else { theme::muted() }))
                        .child(format!("⏱ {}", format_seconds(s.timer.total_seconds()))),
                )
                .when(s.timer.state.run.is_some(), |d| {
                    d.child(
                        div()
                            .flex()
                            .gap(sz(4.))
                            .child(div().font_family(theme::FONT_UI).text_color(rgb(theme::muted())).child(tr!("Act")))
                            .child(
                                div()
                                    .text_color(rgb(theme::muted()))
                                    .child(format_seconds(s.timer.act_seconds(s.data.last_act()))),
                            ),
                    )
                })
            })
            .when(level.char_level.is_some(), |d| {
                let c = level.char_level.unwrap_or(0);
                // The gap in words ("1 over": you're a level above the area), coloured as the Campaign page's verdict.
                // Over the area is a pacing hint for a speedrun (the area gives less than the next one would), not
                // an experience penalty: said as what to do.
                let text = match (level.area_level, level.diff) {
                    // As the Campaign page says it ("Ahead: move on").
                    (Some(a), Some(d)) if d > 0 => tr!("Level {} · area {} · {}", c, a, level.state_label()),
                    (Some(a), Some(d)) if d < 0 => tr!("Level {} · area {} · {} under", c, a, -d),
                    (Some(a), _) => tr!("Level {} · area {}", c, a),
                    (None, _) => tr!("Level {}", c),
                };
                // Words in the UI font (the timer's figures stay monospaced): the line fits the HUD's width.
                d.child(div().font_family(theme::FONT_UI).text_color(rgb(level_color(&level.state))).child(text))
            })
            .child(div().flex_1())
            .when(show_timer, |d| {
                let label = match (status, reason) {
                    (TimerStatus::Running, _) => None,
                    (TimerStatus::Paused, Some(r)) => Some((r.label().to_string(), theme::warn())),
                    (TimerStatus::Paused, None) => Some((tr!("Paused").into(), theme::warn())),
                    (TimerStatus::Finished, _) => Some((tr!("Finished").into(), theme::accent())),
                    (TimerStatus::Idle, _) => Some((format!("⏱ {}", tr!("Not started")), theme::muted())),
                };
                // A status in words, not a button: it can't be clicked.
                d.children(
                    label.map(|(t, c)| {
                        div().font_family(theme::FONT_UI).text_size(sz(11.5)).text_color(rgb(c)).child(t)
                    }),
                )
            });

        let content = div()
            .w(sz(364.))
            .rounded(px(6.))
            .border_1()
            .border_color(rgba(theme::with_alpha(theme::border_hi(), alpha)))
            .bg(rgba(theme::with_alpha(theme::bg(), alpha)))
            .font_family(theme::FONT_UI)
            .flex()
            .flex_col()
            .child(header)
            .child(body)
            .child(footer);
        overlay::fit(&self.slot, content)
    }
}
