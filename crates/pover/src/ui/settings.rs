//! Settings page of the main window.

use gpui::prelude::FluentBuilder;
use gpui::{
    App, ClickEvent, Context, Div, ElementId, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, px, rgb,
};
use pover_core::config::{Config, Hotkeys};
use pover_core::hotkey::Accelerator;
use pover_core::i18n::Lang;
use pover_core::tr;
use pover_core::trade::{ListedWithin, ListingStatus, PricedIn};

use crate::market::Load;

use crate::state::Pover;
use crate::theme;
use crate::ui::main_window::{MainWindow, chip_ok, flip};
use crate::ui::widgets::{button, choice, icon_button, link, panel, primary_button, section_title, toggle};
use crate::update::UpdateStatus;
use crate::win32::window::open_external;

/// "− value +" control for a number setting.
fn stepper(
    id: &'static str,
    label: &'static str,
    value: String,
    minus: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    plus: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .py(px(2.))
        .child(div().flex_1().text_size(px(13.)).child(label))
        .child(icon_button(ElementId::Name(format!("{id}-").into()), "−", minus))
        .child(div().w(px(48.)).flex().justify_center().font_family(theme::FONT_MONO).text_size(px(12.)).child(value))
        .child(icon_button(ElementId::Name(format!("{id}+").into()), "+", plus))
}

/// Click handler that changes a number setting by `delta`, clamped.
fn nudge(
    state: &Entity<Pover>,
    field: fn(&mut Config) -> &mut f32,
    delta: f32,
    min: f32,
    max: f32,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let state = state.clone();
    move |_, _, cx| {
        state.update(cx, |s, cx| {
            let v = field(&mut s.config);
            *v = ((*v + delta) * 100.0).round().clamp(min * 100.0, max * 100.0) / 100.0;
            s.config_changed(cx);
        })
    }
}

fn row(label: &'static str, control: impl IntoElement) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(div().w(px(170.)).flex_none().text_size(px(13.)).child(label))
        .child(div().flex_1().min_w(px(0.)).child(control))
}

/// Where a hotkey lives in the config.
type HotkeyField = fn(&mut Hotkeys) -> &mut String;

const HOTKEYS: [(&str, &str, HotkeyField); 10] = [
    ("Previous step", "hk-prev", |h| &mut h.prev),
    ("Next step", "hk-next", |h| &mut h.next),
    ("Pause timer", "hk-pause", |h| &mut h.pause),
    ("Show / hide HUD", "hk-hud", |h| &mut h.toggle_hud),
    ("Omnikey (item info)", "hk-omni", |h| &mut h.omnikey),
    ("Go to hideout", "hk-hideout", |h| &mut h.hideout),
    ("Macro menu", "hk-macros", |h| &mut h.macro_menu),
    ("Regex menu", "hk-regex", |h| &mut h.regex_menu),
    ("Price check", "hk-price", |h| &mut h.price_check),
    ("Price check (pinned)", "hk-price-pin", |h| &mut h.price_check_locked),
];

/// Click handler that changes a trade setting.
fn set_trade(
    state: &Entity<Pover>,
    f: impl Fn(&mut Config) + 'static,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let state = state.clone();
    move |_, _, cx| {
        state.update(cx, |s, cx| {
            f(&mut s.config);
            s.config_changed(cx);
        })
    }
}

impl MainWindow {
    pub(crate) fn settings_page(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let st = self.state.clone();
        let s = self.state.read(cx);
        let c = s.config.clone();
        let log_file = s.log_file.clone();
        let log_error = s.log_error.clone();
        let candidates = s.log_candidates.clone();
        let conflicts = s.hotkey_conflicts.clone();
        let config_path = s.config_path();
        let (update_text, update_error) = s.update.status.describe(s.update.release.as_ref());
        let update_to = s
            .update
            .release
            .as_ref()
            .map(|r| r.version)
            .filter(|_| matches!(s.update.status, UpdateStatus::Available | UpdateStatus::InstallFailed(_)));
        let auto_league = s.public_league();
        let leagues: Vec<String> = s
            .market
            .data
            .as_ref()
            .map(|d| {
                d.leagues.iter().filter(|l| l.realm.is_empty() || l.realm == "poe2").map(|l| l.id.clone()).collect()
            })
            .unwrap_or_default();
        let data_note = match (&s.market.data, &s.market.data_load) {
            (_, Load::Loading) => Some(("Loading the trade site's data…".to_string(), theme::MUTED)),
            (_, Load::Failed(e)) => Some((format!("Could not load the trade site's data: {e}"), theme::DANGER)),
            (None, Load::Idle) => {
                Some(("Leagues show once the trade site's data is loaded.".to_string(), theme::FAINT))
            }
            (Some(_), Load::Idle) => None,
        };

        // ---- game log
        let manual = self.input(
            "log:file",
            "Automatic (newest Client.txt)",
            &c.log.file.as_ref().map(|p| p.display().to_string()).unwrap_or_default(),
            Box::new(|s, t| s.config.log.file = (!t.trim().is_empty()).then(|| t.trim().into())),
            cx,
        );
        let character = self.input(
            "log:char",
            "Any (the last one that levels up)",
            &c.log.character,
            Box::new(|s, t| s.config.log.character = t.trim().to_string()),
            cx,
        );
        let detect = {
            let st = st.clone();
            cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.show_log_candidates = !this.show_log_candidates;
                st.update(cx, |s, cx| s.refresh_log_candidates(cx));
                cx.notify();
            })
        };
        let picks: Vec<_> = if self.show_log_candidates {
            candidates
                .iter()
                .enumerate()
                .map(|(i, cand)| {
                    let path = cand.file.display().to_string();
                    let shown = path.clone();
                    let st = st.clone();
                    div()
                        .id(("log-cand", i))
                        .px(px(8.))
                        .py(px(4.))
                        .rounded(px(4.))
                        .cursor_pointer()
                        .hover(|d| d.bg(rgb(theme::PANEL_HI)))
                        .font_family(theme::FONT_MONO)
                        .text_size(px(11.))
                        .text_color(rgb(theme::MUTED))
                        .child(format!("{shown}  ({} KB)", cand.size / 1024))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let p = path.clone();
                            st.update(cx, |s, cx| {
                                s.config.log.file = Some(p.clone().into());
                                s.config_changed(cx);
                            });
                            this.set_input_text("log:file", &path, cx);
                            this.show_log_candidates = false;
                            cx.notify();
                        }))
                        .into_any_element()
                })
                .collect()
        } else {
            Vec::new()
        };
        let log_status = match (&log_file, &log_error) {
            (_, Some(e)) => div().text_color(rgb(theme::DANGER)).child(e.clone()),
            (Some(f), None) => div().text_color(rgb(theme::GOOD)).child(format!("Following {}", f.display())),
            (None, None) => div().text_color(rgb(theme::WARN)).child("Looking for Client.txt…"),
        };
        let log_panel = panel()
            .child(section_title("Game log"))
            .child(log_status.font_family(theme::FONT_MONO).text_size(px(11.)))
            .child(row(
                "Client.txt",
                div().flex().gap(px(6.)).child(div().flex_1().child(manual)).child(button(
                    "log-detect",
                    "Detect",
                    detect,
                )),
            ))
            .when(self.show_log_candidates, |d| {
                d.child(if picks.is_empty() {
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(theme::WARN))
                        .child("No Client.txt found in the usual Steam / standalone / Epic folders.")
                        .into_any_element()
                } else {
                    div().flex().flex_col().children(picks).into_any_element()
                })
            })
            .child(row("Character", character));

        // ---- hotkeys
        let mut hk_rows = Vec::new();
        for (label, key, field) in HOTKEYS {
            let mut tmp = c.hotkeys.clone();
            let value = field(&mut tmp).clone();
            let input = self.input(
                format!("hk:{key}"),
                "Not set",
                &value,
                Box::new(move |s, t| *field(&mut s.config.hotkeys) = t.trim().to_string()),
                cx,
            );
            let parsed = Accelerator::parse(&value);
            let note = if value.trim().is_empty() {
                None
            } else if parsed.is_none() {
                Some(chip_ok(false, "Unknown key"))
            } else if parsed.is_some_and(|a| conflicts.contains(&a.label())) {
                Some(chip_ok(false, "Taken by another program"))
            } else {
                None
            };
            hk_rows.push(row(
                label,
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(div().w(px(150.)).font_family(theme::FONT_MONO).child(input))
                    .children(note),
            ));
        }
        let hotkeys = panel()
            .child(section_title("Hotkeys"))
            .child(div().text_size(px(12.)).text_color(rgb(theme::MUTED)).child(
                "Active only while the game is in front. Write keys like F5, Ctrl+Alt+D, Capslock. Hold ESC to open this window over the game.",
            ))
            .children(hk_rows);

        // ---- HUD
        let reset_pos = st.clone();
        let hud = panel()
            .child(section_title("Campaign HUD"))
            .child(toggle("h-on", "Show the HUD", c.hud.enabled, flip(&st, |c| &mut c.hud.enabled)))
            .child(toggle(
                "h-game",
                "Only while the game is in front",
                c.hud.only_with_game,
                flip(&st, |c| &mut c.hud.only_with_game),
            ))
            .child(toggle(
                "h-camp",
                "Hide outside the campaign",
                c.hud.hide_outside_campaign,
                flip(&st, |c| &mut c.hud.hide_outside_campaign),
            ))
            .child(toggle("h-timer", "Show the timer", c.hud.show_timers, flip(&st, |c| &mut c.hud.show_timers)))
            .child(stepper(
                "h-op",
                "Opacity",
                format!("{:.0}%", c.hud.opacity * 100.0),
                nudge(&st, |c| &mut c.hud.opacity, -0.05, 0.3, 1.0),
                nudge(&st, |c| &mut c.hud.opacity, 0.05, 0.3, 1.0),
            ))
            .child(stepper(
                "h-sc",
                "Size",
                format!("{:.0}%", c.hud.scale * 100.0),
                nudge(&st, |c| &mut c.hud.scale, -0.1, 0.7, 1.6),
                nudge(&st, |c| &mut c.hud.scale, 0.1, 0.7, 1.6),
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(12.))
                            .text_color(rgb(theme::MUTED))
                            .child("Drag the HUD by its top bar to move it."),
                    )
                    .child(button("h-pos", "Reset position", move |_, _, cx| {
                        reset_pos.update(cx, |s, cx| {
                            s.config.hud.position = None;
                            s.config_changed(cx);
                        })
                    })),
            );

        // ---- timer
        let afk_minus = {
            let st = st.clone();
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                st.update(cx, |s, cx| {
                    s.config.timer.afk_seconds = s.config.timer.afk_seconds.saturating_sub(30).max(30);
                    s.config_changed(cx);
                })
            }
        };
        let afk_plus = {
            let st = st.clone();
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                st.update(cx, |s, cx| {
                    s.config.timer.afk_seconds = (s.config.timer.afk_seconds + 30).min(1800);
                    s.config_changed(cx);
                })
            }
        };
        let timer = panel()
            .child(section_title("Speedrun timer"))
            .child(toggle("t-on", "Timer on", c.timer.enabled, flip(&st, |c| &mut c.timer.enabled)))
            .child(toggle(
                "t-auto",
                "Start when the campaign starts",
                c.timer.auto_start,
                flip(&st, |c| &mut c.timer.auto_start),
            ))
            .child(toggle(
                "t-focus",
                "Pause when the game is not in front",
                c.timer.pause_on_focus_loss,
                flip(&st, |c| &mut c.timer.pause_on_focus_loss),
            ))
            .child(toggle(
                "t-hide",
                "Pause in the hideout",
                c.timer.pause_in_hideout,
                flip(&st, |c| &mut c.timer.pause_in_hideout),
            ))
            .child(toggle("t-afk", "Pause when away", c.timer.pause_afk, flip(&st, |c| &mut c.timer.pause_afk)))
            .when(c.timer.pause_afk, |d| {
                d.child(stepper("t-afks", "Away after", format!("{}s", c.timer.afk_seconds), afk_minus, afk_plus))
            });

        // ---- items
        let items = panel()
            .child(section_title("Items & waystones"))
            .child(toggle(
                "i-on",
                "Item popup after a copy in game (Ctrl+C)",
                c.item_info.enabled,
                flip(&st, |c| &mut c.item_info.enabled),
            ))
            .child(toggle(
                "i-omni",
                "Omnikey sends one Ctrl+Alt+C",
                c.item_info.omnikey,
                flip(&st, |c| &mut c.item_info.omnikey),
            ))
            .child(toggle("i-map", "Waystone verdict", c.map_info.enabled, flip(&st, |c| &mut c.map_info.enabled)));

        // ---- trade
        let mut league_picks = vec![
            choice("tr-auto", format!("Auto ({auto_league})"), c.trade.league.is_empty(), {
                let st = st.clone();
                move |_, _, cx| st.update(cx, |s, cx| s.set_trade_league(String::new(), cx))
            })
            .into_any_element(),
        ];
        for (i, id) in leagues.iter().enumerate() {
            let pick = id.clone();
            league_picks.push(
                choice(("tr-lg", i), id.clone(), c.trade.league == *id, {
                    let st = st.clone();
                    move |_, _, cx| st.update(cx, |s, cx| s.set_trade_league(pick.clone(), cx))
                })
                .into_any_element(),
            );
        }
        let statuses = ListingStatus::ALL.into_iter().map(|status| {
            choice(
                ElementId::Name(format!("tr-st-{}", status.label()).into()),
                status.label(),
                c.trade.status == status,
                set_trade(&st, move |c| c.trade.status = status),
            )
        });
        let listed = ListedWithin::ALL.into_iter().map(|listed| {
            choice(
                ElementId::Name(format!("tr-ls-{}", listed.label()).into()),
                listed.label(),
                c.trade.listed == listed,
                set_trade(&st, move |c| c.trade.listed = listed),
            )
        });
        let priced = PricedIn::ALL.into_iter().map(|priced| {
            choice(
                ElementId::Name(format!("tr-pr-{}", priced.label()).into()),
                priced.label(),
                c.trade.priced_in == priced,
                set_trade(&st, move |c| c.trade.priced_in = priced),
            )
        });
        let pays = [("exalted", "Exalted"), ("divine", "Divine"), ("chaos", "Chaos")].into_iter().map(|(id, label)| {
            choice(
                ElementId::Name(format!("tr-pay-{id}").into()),
                label,
                c.trade.exchange_currency == id,
                set_trade(&st, move |c| c.trade.exchange_currency = id.into()),
            )
        });
        let spread_minus = set_trade(&st, |c| c.trade.spread = c.trade.spread.saturating_sub(5));
        let spread_plus = set_trade(&st, |c| c.trade.spread = (c.trade.spread + 5).min(50));
        let refresh = st.clone();
        let private = self.input(
            "tr:private",
            "Its full name, e.g. My League (PL12345)",
            &c.trade.private_league,
            Box::new(|s, t| s.config.trade.private_league = t.trim().to_string()),
            cx,
        );
        let account = self.input(
            "tr:account",
            "Found when one of your listings shows up",
            &c.trade.account,
            Box::new(|s, t| s.config.trade.account = t.trim().to_string()),
            cx,
        );

        let trade = panel()
            .child(section_title("Price check"))
            .child(toggle(
                "tr-on",
                "Price check (trade site) and poe.ninja prices",
                c.trade.enabled,
                flip(&st, |c| &mut c.trade.enabled),
            ))
            .when(c.trade.enabled, |d| {
                d.child(row("League", div().flex().flex_wrap().gap(px(4.)).children(league_picks)))
                    .children(data_note.map(|(text, color)| {
                        div().text_size(px(12.)).text_color(rgb(color)).child(text)
                    }))
                    .child(row("Private league", private))
                    .child(div().text_size(px(12.)).text_color(rgb(theme::FAINT)).child(
                        "The trade site searches a private league only for its members, logged in: Pover builds the search and opens it in your browser. poe.ninja prices stay on the league above.",
                    ))
                    .child(row("Your account", account))
                    .child(div().text_size(px(12.)).text_color(rgb(theme::FAINT)).child(
                        "Your own listings are marked and left out of the estimate. Pover finds your account (Name#1234) when a listing of the character you play shows up; you can also type it.",
                    ))
                    .child(row("Listings", div().flex().flex_wrap().gap(px(4.)).children(statuses)))
                    .child(row("Listed", div().flex().flex_wrap().gap(px(4.)).children(listed)))
                    .child(row("Priced in", div().flex().flex_wrap().gap(px(4.)).children(priced)))
                    .child(stepper(
                        "tr-spread",
                        "Filters start below the item's rolls by",
                        format!("{}%", c.trade.spread),
                        spread_minus,
                        spread_plus,
                    ))
                    .child(row("Bulk items priced in", div().flex().gap(px(4.)).children(pays)))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(div().flex_1().text_size(px(12.)).text_color(rgb(theme::MUTED)).child(
                                "Leagues, modifiers and item names come from the trade site once a day (cache folder next to the settings).",
                            ))
                            .child(button("tr-refresh", "Download again", move |_, _, cx| {
                                refresh.update(cx, |s, cx| s.ensure_trade_data(true, cx))
                            })),
                    )
            });

        // ---- window
        let title = self.input(
            "win:title",
            "e.g. GeForce NOW",
            &c.window.game_title,
            Box::new(|s, t| s.config.window.game_title = t.trim().to_string()),
            cx,
        );
        let dir = config_path.parent().map(|p| p.display().to_string()).unwrap_or_default();
        let open_dir = dir.clone();
        let win = panel()
            .child(section_title("Window"))
            .child(toggle(
                "w-esc",
                "Hold ESC in game to open Pover",
                c.window.esc_menu,
                flip(&st, |c| &mut c.window.esc_menu),
            ))
            .child(toggle(
                "w-min",
                "Start minimized to the tray",
                c.window.start_minimized,
                flip(&st, |c| &mut c.window.start_minimized),
            ))
            .child(row("Streaming window title", title))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .font_family(theme::FONT_MONO)
                            .text_size(px(11.))
                            .text_color(rgb(theme::FAINT))
                            .child(dir),
                    )
                    .child(button("w-dir", "Open folder", move |_, _, _| open_external(&open_dir))),
            );

        let updates = panel()
            .child(section_title("Updates"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(12.))
                            .text_color(rgb(if update_error { theme::DANGER } else { theme::TEXT }))
                            .child(update_text),
                    )
                    .when_some(update_to, |d, v| {
                        let (go, page) = (st.clone(), st.clone());
                        d.child(link("w-upd-notes", "What's new", move |_, _, cx| page.read(cx).open_releases())).child(
                            primary_button("w-upd-go", format!("Update to {v}"), move |_, _, cx| {
                                go.update(cx, |s, cx| s.install_update(cx))
                            }),
                        )
                    })
                    .child({
                        let check = st.clone();
                        button("w-upd-check", "Check now", move |_, _, cx| check.update(cx, |s, cx| s.check_update(cx)))
                    }),
            )
            .child(toggle(
                "w-upd",
                "Look for a new version on GitHub at start and every 6 hours",
                c.window.check_updates,
                flip(&st, |c| &mut c.window.check_updates),
            ));

        // ---- languages
        let lang_choice = |id: &'static str, lang: Lang, on: bool, game: bool| {
            let st = st.clone();
            choice(id, lang.name(), on, move |_, _, cx| {
                st.update(cx, |s, cx| if game { s.set_game_lang(lang, cx) } else { s.set_app_lang(lang, cx) })
            })
        };
        let languages = panel()
            .child(section_title(tr!("Language")))
            .child(row(
                tr!("Pover"),
                div()
                    .flex()
                    .gap(px(4.))
                    .child(lang_choice("lang-app-en", Lang::En, c.language.app == Lang::En, false))
                    .child(lang_choice("lang-app-pt", Lang::Pt, c.language.app == Lang::Pt, false)),
            ))
            .child(row(
                tr!("Game client"),
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(lang_choice("lang-game-en", Lang::En, c.language.game == Lang::En, true))
                    .child(lang_choice("lang-game-pt", Lang::Pt, c.language.game == Lang::Pt, true))
                    .when(!c.language.game_picked, |d| {
                        d.child(
                            div()
                                .ml(px(4.))
                                .text_size(px(11.))
                                .text_color(rgb(theme::FAINT))
                                .child(tr!("set from the items you copy")),
                        )
                    }),
            ))
            .child(div().text_size(px(12.)).text_color(rgb(theme::MUTED)).child(tr!(
                "The game client's language decides how copied items are read and the language of the regex searches."
            )));

        div()
            .id("settings-page")
            .size_full()
            .overflow_y_scroll()
            .p(px(10.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(div().text_size(px(15.)).font_weight(FontWeight::BOLD).child("Settings"))
            .child(updates)
            .child(languages)
            .child(log_panel)
            .child(hotkeys)
            .child(div().flex().gap(px(8.)).child(div().flex_1().child(hud)).child(div().flex_1().child(timer)))
            .child(div().flex().gap(px(8.)).child(div().flex_1().child(items)).child(div().flex_1().child(win)))
            .child(trade)
    }
}
