//! Settings page of the main window.

use gpui::prelude::FluentBuilder;
use gpui::{
    App, ClickEvent, Context, Div, ElementId, Entity, FontWeight, InteractiveElement, IntoElement, KeyDownEvent,
    Modifiers, ModifiersChangedEvent, ParentElement, StatefulInteractiveElement, Styled, Window, div, px, rgb, rgba,
};
use pover_core::config::{Config, Hotkeys};
use pover_core::hotkey::{self, Accelerator};
use pover_core::i18n::Lang;
use pover_core::tr;
use pover_core::trade::{self, ListedWithin, ListingStatus, PricedIn};

use crate::market::Load;

use crate::state::Pover;
use crate::theme;
use crate::ui::main_window::{Apply, MainWindow, chip_ok, flip};
use crate::ui::text_input::TextInput;
use crate::ui::widgets::{button, choice, link, panel, primary_button, section_title, toggle, toggle_idle};
use crate::update::UpdateStatus;
use crate::win32::input;
use crate::win32::window::open_external;

/// "− value +" control for a number setting.
/// Half of a row of two cards: the card fills it, so both end at the same height.
fn column(card: Div) -> Div {
    div().flex_1().min_w(px(0.)).flex().flex_col().child(card.flex_1())
}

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
        // In the control column of `row`, as the other controls of the card are, not at its far edge.
        .child(div().min_w(px(170.)).mr(px(2.)).flex_none().text_size(px(13.)).child(label))
        .child(step_button(ElementId::Name(format!("{id}-").into()), "−", minus))
        .child(div().w(px(48.)).flex().justify_center().font_family(theme::FONT_MONO).text_size(px(12.)).child(value))
        .child(step_button(ElementId::Name(format!("{id}+").into()), "+", plus))
}

/// A trade league's name as players read it: the trade site's "HC " prefix spelled out.
fn league_label(id: &str) -> String {
    match id.strip_prefix("HC ") {
        Some(rest) => format!("Hardcore {rest}"),
        None => id.to_string(),
    }
}

/// A stepper's − or +: a boxed button, as the other buttons of the page are.
fn step_button(
    id: ElementId,
    label: &'static str,
    click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .size(px(28.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(4.))
        .border_1()
        .border_color(rgb(theme::border_hi()))
        .bg(rgb(theme::panel_hi()))
        .text_size(px(13.))
        .text_color(rgb(theme::text()))
        .cursor_pointer()
        .hover(|d| d.border_color(rgb(theme::accent())))
        .child(label)
        .on_click(click)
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

/// The sections' places in the page (and in its index), for links that open Settings at one.
pub(crate) mod section {
    pub const HOTKEYS: usize = 3;
    pub const HUD: usize = 4;
    #[cfg_attr(not(debug_assertions), allow(dead_code))] // only the benchmark opens it
    pub const PRICE: usize = 7;
    pub const UPDATES: usize = 9;
}

fn row(label: &'static str, control: impl IntoElement) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(div().w(px(170.)).flex_none().text_size(px(13.)).child(label))
        .child(div().flex_1().min_w(px(0.)).child(control))
}

/// A theme preset's name, in Pover's language.
fn preset_name(id: &str) -> String {
    match id {
        "ember" => tr!("Ember"),
        "twilight" => tr!("Twilight"),
        "frost" => tr!("Frost"),
        "contrast" => tr!("High contrast"),
        _ => tr!("Slate"),
    }
    .to_string()
}

/// An accent colour's name, in Pover's language.
fn accent_name(name: &str) -> String {
    match name {
        "Teal" => tr!("Teal"),
        "Amber" => tr!("Amber"),
        "Orange" => tr!("Orange"),
        "Violet" => tr!("Violet"),
        "Blue" => tr!("Blue"),
        "Pink" => tr!("Pink"),
        "Lime" => tr!("Lime"),
        "Yellow" => tr!("Yellow"),
        _ => tr!("Silver"),
    }
    .to_string()
}

/// How far the stash prices can be moved, in game pixels (more means the wrong tab or resolution).
const STASH_OFFSET: i32 = 40;

/// Where a hotkey lives in the config.
type HotkeyField = fn(&mut Hotkeys) -> &mut String;

/// (label, id, field) of every hotkey, in Pover's language.
/// The hotkeys in the Help page's groups and order: prices, menus and chat, campaign, build guide.
fn hotkey_fields() -> [(&'static str, &'static str, HotkeyField); 12] {
    [
        (tr!("Price check"), "hk-price", |h| &mut h.price_check),
        (tr!("Price check (pinned)"), "hk-price-pin", |h| &mut h.price_check_locked),
        (tr!("Stash prices (hold)"), "hk-stash", |h| &mut h.stash_prices),
        (tr!("Omnikey (item info)"), "hk-omni", |h| &mut h.omnikey),
        (tr!("Regex menu"), "hk-regex", |h| &mut h.regex_menu),
        (tr!("Macro menu"), "hk-macros", |h| &mut h.macro_menu),
        (tr!("Go to hideout"), "hk-hideout", |h| &mut h.hideout),
        (tr!("Previous step"), "hk-prev", |h| &mut h.prev),
        (tr!("Next step"), "hk-next", |h| &mut h.next),
        (tr!("Pause timer"), "hk-pause", |h| &mut h.pause),
        (tr!("Show / hide HUD"), "hk-hud", |h| &mut h.toggle_hud),
        (tr!("Build guide step"), "hk-build", |h| &mut h.build_step),
    ]
}

/// The group heading over hotkey `i` of [`hotkey_fields`], where a group starts.
fn hotkey_group(i: usize) -> Option<&'static str> {
    match i {
        0 => Some(tr!("Prices")),
        4 => Some(tr!("Menus and chat")),
        7 => Some(tr!("Campaign")),
        11 => Some(tr!("Build guide")),
        _ => None,
    }
}

/// The trade filters' names in Pover's language (their ids stay on the English names).
fn status_label(status: ListingStatus) -> &'static str {
    match status {
        ListingStatus::Available => tr!("Instant buyout + online sellers"),
        ListingStatus::Securable => tr!("Instant buyout"),
        ListingStatus::Online => tr!("Online sellers (whisper)"),
        ListingStatus::Any => tr!("Anyone"),
    }
}

fn listed_label(listed: ListedWithin) -> &'static str {
    match listed {
        ListedWithin::AnyTime => tr!("Any time"),
        ListedWithin::Day => tr!("Last day"),
        ListedWithin::ThreeDays => tr!("Last 3 days"),
        ListedWithin::Week => tr!("Last week"),
        ListedWithin::TwoWeeks => tr!("Last 2 weeks"),
        ListedWithin::Month => tr!("Last month"),
    }
}

fn priced_label(priced: PricedIn) -> &'static str {
    match priced {
        PricedIn::Any => tr!("Any currency"),
        PricedIn::ExaltedOrDivine => tr!("Exalted or divine"),
        // Currency names stay as the game writes them.
        PricedIn::Exalted | PricedIn::Divine | PricedIn::Chaos => priced.label(),
    }
}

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
    /// A text box of this page. The box is made once and kept; its placeholder follows a change of language.
    fn field(
        &mut self,
        key: impl Into<String>,
        placeholder: &'static str,
        initial: &str,
        apply: Apply,
        cx: &mut Context<Self>,
    ) -> Entity<TextInput> {
        let input = self.input(key, placeholder, initial, apply, cx);
        input.update(cx, |i, cx| i.set_placeholder(placeholder, cx));
        input
    }

    /// A click on a hotkey's box: the next keys pressed become its hotkey. A click on the box recording stops it.
    fn hk_record(&mut self, id: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        if self.pages.hk_recording.is_some_and(|(r, _)| r == id) && self.key_focus.is_focused(window) {
            self.hk_stop(window, cx);
            return;
        }
        self.pages.hk_recording = Some((id, Modifiers::default()));
        window.focus(&self.key_focus);
        cx.notify();
    }

    fn hk_stop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pages.hk_recording = None;
        window.focus(&self.focus);
        cx.notify();
    }

    fn hk_set(&mut self, field: HotkeyField, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.state.update(cx, |s, cx| {
            *field(&mut s.config.hotkeys) = text;
            s.config_changed(cx);
        });
        self.hk_stop(window, cx);
    }

    /// A key pressed while recording: with the modifiers held, it is the hotkey. Esc stops recording, Backspace or
    /// Delete clears the hotkey. The key comes from what Windows saw (the names the window gives keys follow the
    /// keyboard's layout); nothing else hears it.
    fn hk_key_down(&mut self, field: HotkeyField, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let m = ev.keystroke.modifiers;
        if ev.is_held || m.platform {
            return;
        }
        let held: Vec<u32> = hotkey::known_keys().filter(|vk| input::was_key_down(*vk)).collect();
        let Some(vk) = hotkey::pressed_key(&held, &ev.keystroke.key) else {
            return;
        };
        // Shift+1 reaches the window as "!" without Shift: the keyboard says whether it is held.
        let acc =
            Accelerator { ctrl: m.control, alt: m.alt, shift: m.shift || input::was_key_down(input::VK_SHIFT), vk };
        let plain = !acc.ctrl && !acc.alt && !acc.shift;
        match vk {
            input::VK_ESCAPE => self.hk_stop(window, cx),
            0x08 | 0x2E if plain => self.hk_set(field, String::new(), window, cx),
            _ => self.hk_set(field, acc.label(), window, cx),
        }
    }

    /// Ctrl, Alt or Shift pressed or let go while recording: shown in the box. Capslock only comes this way.
    fn hk_modifiers(
        &mut self,
        id: &'static str,
        field: HotkeyField,
        ev: &ModifiersChangedEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let m = ev.modifiers;
        if input::was_key_down(input::VK_CAPITAL) {
            let acc = Accelerator { ctrl: m.control, alt: m.alt, shift: m.shift, vk: input::VK_CAPITAL };
            self.hk_set(field, acc.label(), window, cx);
            return;
        }
        self.pages.hk_recording = Some((id, m));
        cx.notify();
    }

    pub(crate) fn settings_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let st = self.state.clone();
        let s = self.state.read(cx);
        let c = s.config.clone();
        let log_file = s.log_file.clone();
        let log_error = s.log_error.clone();
        let candidates = s.log_candidates.clone();
        let conflicts = s.hotkey_conflicts.clone();
        let config_path = s.config_path();
        let (update_text, update_error) = s.update.status.describe(s.update.release.as_ref());
        // At the top only the version (or the check's error): the whole sentence is in Updates.
        let update_head =
            if update_error { update_text.clone() } else { tr!("Version {}", crate::update::current()).to_string() };
        let update_to = s
            .update
            .release
            .as_ref()
            .map(|r| r.version)
            .filter(|_| matches!(s.update.status, UpdateStatus::Available | UpdateStatus::InstallFailed(_)));
        let auto_league = s.public_league();
        let ended = s.ended_league().map(|l| {
            tr!("{} is no longer on the trade site: Pover uses {} until you pick another league.", l, auto_league)
        });
        let leagues: Vec<String> = s
            .market
            .data
            .as_ref()
            .map(|d| {
                d.leagues.iter().filter(|l| l.realm.is_empty() || l.realm == "poe2").map(|l| l.id.clone()).collect()
            })
            .unwrap_or_default();
        let data_note = match (&s.market.data, &s.market.data_load) {
            (_, Load::Loading) => Some((tr!("Loading the trade site's data…").to_string(), theme::muted())),
            (_, Load::Failed(e)) => Some((tr!("Could not load the trade site's data: {}", e), theme::danger())),
            (None, Load::Idle) => {
                Some((tr!("Leagues show once the trade site's data is loaded.").to_string(), theme::faint()))
            }
            (Some(_), Load::Idle) => None,
        };

        // ---- game log
        let manual = self.field(
            "log:file",
            tr!("Automatic (newest Client.txt)"),
            &c.log.file.as_ref().map(|p| p.display().to_string()).unwrap_or_default(),
            Box::new(|s, t| s.config.log.file = (!t.trim().is_empty()).then(|| t.trim().into())),
            cx,
        );
        let character = self.field(
            "log:char",
            tr!("Any (the last one that levels up)"),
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
                        .hover(|d| d.bg(rgb(theme::panel_hi())))
                        .font_family(theme::FONT_MONO)
                        .text_size(px(11.))
                        .text_color(rgb(theme::muted()))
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
            (_, Some(e)) => div().text_color(rgb(theme::danger())).child(e.clone()),
            // The path once: in the box when it was typed, here when it was found.
            (Some(f), None) if c.log.file.as_deref() == Some(f.as_path()) => {
                div().text_color(rgb(theme::good())).child(tr!("● Following this file"))
            }
            (Some(f), None) => div().text_color(rgb(theme::good())).child(tr!("Following {}", f.display())),
            (None, None) => div().text_color(rgb(theme::warn())).child(tr!("Looking for Client.txt…")),
        };
        let log_panel = panel()
            .child(section_title(tr!("Game log")))
            // In the body font: a status line, not a path to copy (the path is in the box under it).
            .child(log_status.text_size(px(12.)))
            .child(row(
                "Client.txt",
                div().flex().gap(px(6.)).child(div().flex_1().child(manual)).child(button(
                    "log-detect",
                    tr!("Detect"),
                    detect,
                )),
            ))
            .when(self.show_log_candidates, |d| {
                d.child(if picks.is_empty() {
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(theme::warn()))
                        .child(tr!("No Client.txt found in the usual Steam / standalone / Epic folders."))
                        .into_any_element()
                } else {
                    div().flex().flex_col().children(picks).into_any_element()
                })
            })
            .child(row(tr!("Character"), character));

        // ---- hotkeys
        let keys: Vec<(&'static str, String)> = hotkey_fields()
            .into_iter()
            .map(|(label, _, field)| (label, field(&mut c.hotkeys.clone()).trim().to_string()))
            .collect();
        let recording = self.pages.hk_recording.filter(|_| self.key_focus.is_focused(window));
        // Each group's heading, then its hotkeys two to a line (short boxes): the three groups fit in one view.
        let mut hk_rows = Vec::new();
        let mut hk_group: Vec<Div> = Vec::new();
        let pairs = |rows: &mut Vec<Div>| {
            div().flex().flex_wrap().gap_y(px(6.)).children(
                std::mem::take(rows)
                    .into_iter()
                    .map(|r| div().w(gpui::relative(0.5)).min_w(px(0.)).pr(px(12.)).child(r)),
            )
        };
        for (i, (label, id, field)) in hotkey_fields().into_iter().enumerate() {
            if let Some(group) = hotkey_group(i) {
                if !hk_group.is_empty() {
                    hk_rows.push(pairs(&mut hk_group));
                }
                hk_rows.push(
                    div()
                        .pt(px(if i == 0 { 2. } else { 8. }))
                        .pb(px(2.))
                        .border_b_1()
                        .border_color(rgb(theme::border()))
                        .text_size(px(11.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(theme::muted()))
                        .child(group.to_uppercase()),
                );
            }
            let value = keys[i].1.clone();
            let parsed = Accelerator::parse(&value);
            let twin = parsed.and_then(|a| {
                keys.iter()
                    .enumerate()
                    .find(|(j, (_, v))| *j != i && Accelerator::parse(v) == Some(a))
                    .map(|(_, k)| k.0)
            });
            let note = if value.is_empty() {
                None
            } else if parsed.is_none() {
                Some(chip_ok(false, tr!("Unknown key")))
            } else if parsed.is_some_and(|a| conflicts.contains(&a.label())) {
                Some(chip_ok(false, tr!("Taken by another program")))
            } else {
                twin.map(|other| chip_ok(false, &tr!("Same key as {}", other)))
            };
            let held = recording.filter(|(r, _)| *r == id).map(|(_, m)| m);
            let shown = match held {
                Some(m) if m.control || m.alt || m.shift => {
                    let mut parts: Vec<&str> = Vec::new();
                    for (on, name) in [(m.control, "Ctrl"), (m.alt, "Alt"), (m.shift, "Shift")] {
                        if on {
                            parts.push(name);
                        }
                    }
                    (format!("{}+…", parts.join("+")), theme::accent())
                }
                Some(_) => (tr!("Press a key… (Esc cancels)").to_string(), theme::accent()),
                // As the Help page shows an unset key: a dashed box asking for one.
                None if value.is_empty() => (tr!("Not set · click to set").to_string(), theme::muted()),
                None => (value.clone(), theme::text()),
            };
            let key_box = div()
                .id(ElementId::Name(format!("hk-box-{id}").into()))
                .w(px(164.))
                .flex_none()
                .overflow_hidden()
                .whitespace_nowrap()
                .h(px(28.))
                .px_2()
                .flex()
                .items_center()
                .rounded_md()
                .border_1()
                .border_color(rgb(if held.is_some() { theme::accent() } else { theme::border() }))
                .bg(rgb(theme::bg()))
                .font_family(theme::FONT_MONO)
                .when(value.is_empty() && held.is_none(), |d| {
                    // Muted and dashed: unset, and not the accent of a box that is listening for keys.
                    d.border_dashed().border_color(rgb(theme::border_hi())).font_family(theme::FONT_UI)
                })
                // The placeholder a step smaller than a key, so it fits the box whole in every language.
                .text_size(px(if value.is_empty() && held.is_none() { 12. } else { 13. }))
                .text_color(rgb(shown.1))
                .cursor_pointer()
                .when(held.is_none(), |d| d.hover(|d| d.border_color(rgb(theme::border_hi()))))
                .child(shown.0)
                .on_click(cx.listener(move |this, _, window, cx| this.hk_record(id, window, cx)))
                .when(held.is_some(), |d| {
                    d.track_focus(&self.key_focus)
                        .on_key_down(cx.listener(move |this, ev, window, cx| this.hk_key_down(field, ev, window, cx)))
                        .on_modifiers_changed(
                            cx.listener(move |this, ev, window, cx| this.hk_modifiers(id, field, ev, window, cx)),
                        )
                });
            let clear = {
                let st = st.clone();
                move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                    st.update(cx, |s, cx| {
                        field(&mut s.config.hotkeys).clear();
                        s.config_changed(cx);
                    })
                }
            };
            hk_group.push(row(
                label,
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(key_box)
                    .when(!value.is_empty() && held.is_none(), |d| {
                        d.child(
                            div()
                                .id(ElementId::Name(format!("hk-clear-{id}").into()))
                                .size(px(26.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(4.))
                                .border_1()
                                .border_color(rgb(theme::border()))
                                .text_size(px(14.))
                                .text_color(rgb(theme::muted()))
                                .cursor_pointer()
                                .hover(|d| d.text_color(rgb(theme::danger())).border_color(rgb(theme::danger())))
                                .tooltip(crate::ui::widgets::tip(vec![tr!("Clear this hotkey").into()]))
                                .child("×")
                                .on_click(clear),
                        )
                    })
                    .children(note),
            ));
        }
        if !hk_group.is_empty() {
            hk_rows.push(pairs(&mut hk_group));
        }
        let hotkeys = panel()
            .child(section_title(tr!("Hotkeys")))
            .child(div().text_size(px(12.)).text_color(rgb(theme::muted())).child(tr!(
                "Active only while the game is in front. Click a hotkey and press the keys you want (Esc cancels, Backspace clears it). Hold ESC to open this window over the game."
            )))
            .children(hk_rows);

        let build_guide = self.settings_build_guide(cx);

        // ---- HUD
        let reset_pos = st.clone();
        let hud = panel()
            .child(section_title(tr!("Campaign HUD")))
            .child(toggle("h-on", tr!("Show the HUD"), c.hud.enabled, flip(&st, |c| &mut c.hud.enabled)))
            .when(!c.hud.enabled, |d| {
                d.child(
                    div()
                        .pl(px(36.))
                        .text_size(px(12.))
                        .text_color(rgb(theme::muted()))
                        .child(tr!("Its other options show once it is on (they are kept).")),
                )
            })
            // The rest only matters with the HUD on: folded away while it is off, so the page is shorter and a normal
            // state shows no warning.
            .when(c.hud.enabled, |d| {
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(toggle_idle(
                            "h-game",
                            tr!("Only while the game is in front"),
                            c.hud.only_with_game,
                            !c.hud.enabled,
                            flip(&st, |c| &mut c.hud.only_with_game),
                        ))
                        .child(toggle_idle(
                            "h-camp",
                            tr!("Hide outside the campaign"),
                            c.hud.hide_outside_campaign,
                            !c.hud.enabled,
                            flip(&st, |c| &mut c.hud.hide_outside_campaign),
                        ))
                        .child(toggle_idle(
                            "h-timer",
                            tr!("Show the timer"),
                            c.hud.show_timers,
                            !c.hud.enabled,
                            flip(&st, |c| &mut c.hud.show_timers),
                        ))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(8.))
                                .when(!c.hud.enabled, |d| d.opacity(0.5))
                                .child(stepper(
                                    "h-op",
                                    tr!("Opacity"),
                                    format!("{:.0}%", c.hud.opacity * 100.0),
                                    nudge(&st, |c| &mut c.hud.opacity, -0.05, 0.3, 1.0),
                                    nudge(&st, |c| &mut c.hud.opacity, 0.05, 0.3, 1.0),
                                ))
                                .child(stepper(
                                    "h-sc",
                                    tr!("Size"),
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
                                                .text_color(rgb(theme::muted()))
                                                .child(tr!("Drag the HUD by its top bar to move it.")),
                                        )
                                        .child(button("h-pos", tr!("Reset position"), move |_, _, cx| {
                                            reset_pos.update(cx, |s, cx| {
                                                s.config.hud.position = None;
                                                s.config_changed(cx);
                                            })
                                        })),
                                ),
                        ),
                )
            });

        // ---- timer
        // How long without a key or mouse input counts as away: usual amounts, from a short break to a long one.
        const AFK: [u32; 9] = [10, 20, 30, 60, 120, 300, 600, 900, 1800];
        let afk_label = match c.timer.afk_seconds {
            s if s < 60 => format!("{s} s"),
            s if s % 60 == 0 => format!("{} min", s / 60),
            s => format!("{} min {} s", s / 60, s % 60),
        };
        let afk_minus = {
            let st = st.clone();
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                st.update(cx, |s, cx| {
                    let now = s.config.timer.afk_seconds;
                    s.config.timer.afk_seconds = AFK.iter().rev().copied().find(|v| *v < now).unwrap_or(AFK[0]);
                    s.config_changed(cx);
                })
            }
        };
        let afk_plus = {
            let st = st.clone();
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                st.update(cx, |s, cx| {
                    let now = s.config.timer.afk_seconds;
                    s.config.timer.afk_seconds = AFK.iter().copied().find(|v| *v > now).unwrap_or(AFK[AFK.len() - 1]);
                    s.config_changed(cx);
                })
            }
        };
        let timer = panel()
            .child(section_title(tr!("Speedrun timer")))
            .child(toggle("t-on", tr!("Timer on"), c.timer.enabled, flip(&st, |c| &mut c.timer.enabled)))
            .child(toggle(
                "t-auto",
                tr!("Start when the campaign starts"),
                c.timer.auto_start,
                flip(&st, |c| &mut c.timer.auto_start),
            ))
            .child(toggle(
                "t-focus",
                tr!("Pause when the game is not in front"),
                c.timer.pause_on_focus_loss,
                flip(&st, |c| &mut c.timer.pause_on_focus_loss),
            ))
            .child(toggle(
                "t-hide",
                tr!("Pause in the hideout"),
                c.timer.pause_in_hideout,
                flip(&st, |c| &mut c.timer.pause_in_hideout),
            ))
            .child(toggle("t-afk", tr!("Pause when away"), c.timer.pause_afk, flip(&st, |c| &mut c.timer.pause_afk)))
            .when(c.timer.pause_afk, |d| {
                d.child(stepper("t-afks", tr!("Away after"), afk_label, afk_minus, afk_plus)).child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(theme::faint()))
                        .child(tr!("Away: no key or mouse input in that time.")),
                )
            });

        // ---- items
        // Each toggle with a line on what it does, as the other cards have.
        let explain =
            |text: &'static str| div().pl(px(36.)).text_size(px(11.)).text_color(rgb(theme::faint())).child(text);
        let items = panel()
            .child(section_title(tr!("Items & waystones")))
            .child(toggle(
                "i-on",
                tr!("Item popup when you copy an item in game (Ctrl+C or the omnikey)"),
                c.item_info.enabled,
                flip(&st, |c| &mut c.item_info.enabled),
            ))
            .child(explain(tr!("A small window by the item: price check, crafting, links and what it does to your build.")))
            .child(toggle(
                "i-omni",
                tr!("Omnikey sends one Ctrl+Alt+C"),
                c.item_info.omnikey,
                flip(&st, |c| &mut c.item_info.omnikey),
            ))
            .child(explain(tr!("Its key (Hotkeys above) copies the item with the game's Ctrl+Alt+C. Off: the key stays free for the game.")))
            .child(toggle(
                "i-map",
                tr!("Waystone verdict"),
                c.map_info.enabled,
                flip(&st, |c| &mut c.map_info.enabled),
            ))
            .child(explain(tr!("A copied waystone is judged with your risk and farm profiles from the Maps page.")));

        // ---- trade
        let mut league_picks = vec![
            // Not the league's name, which the chip of that league beside it already shows: the two read as a
            // duplicate. Its name is on hover.
            choice("tr-auto", tr!("Auto: current league"), c.trade.league.is_empty(), {
                let st = st.clone();
                move |_, _, cx| st.update(cx, |s, cx| s.set_trade_league(String::new(), cx))
            })
            .tooltip(crate::ui::widgets::tip(vec![tr!("The current league: {}", league_label(&auto_league)).into()]))
            .into_any_element(),
        ];
        for (i, id) in leagues.iter().enumerate() {
            let pick = id.clone();
            league_picks.push(
                // "HC Name" spelled out, as the game and the plain "Hardcore" beside it write it.
                choice(("tr-lg", i), league_label(id), c.trade.league == *id, {
                    let st = st.clone();
                    move |_, _, cx| st.update(cx, |s, cx| s.set_trade_league(pick.clone(), cx))
                })
                .into_any_element(),
            );
        }
        // One pick out of a few: joined boxes, as "Filters start at" below.
        use crate::ui::widgets::{OnClick, Segment, segmented};
        let statuses: Vec<Segment> = ListingStatus::ALL
            .into_iter()
            .map(|status| {
                let click: OnClick = Box::new(set_trade(&st, move |c| c.trade.status = status));
                (status_label(status).into(), c.trade.status == status, click)
            })
            .collect();
        let listed: Vec<Segment> = ListedWithin::ALL
            .into_iter()
            .map(|listed| {
                let click: OnClick = Box::new(set_trade(&st, move |c| c.trade.listed = listed));
                (listed_label(listed).into(), c.trade.listed == listed, click)
            })
            .collect();
        let priced: Vec<Segment> = PricedIn::ALL
            .into_iter()
            .map(|priced| {
                let click: OnClick = Box::new(set_trade(&st, move |c| c.trade.priced_in = priced));
                (priced_label(priced).into(), c.trade.priced_in == priced, click)
            })
            .collect();
        let pays: Vec<Segment> = [("exalted", "Exalted"), ("divine", "Divine"), ("chaos", "Chaos")]
            .into_iter()
            .map(|(id, label)| {
                let click: OnClick = Box::new(set_trade(&st, move |c| c.trade.exchange_currency = id.into()));
                (label.into(), c.trade.exchange_currency == id, click)
            })
            .collect();
        // The same choices as the price check window's.
        let spreads: Vec<crate::ui::widgets::Segment> = [0u32, 5, 10, 20, 30]
            .into_iter()
            .map(|v| {
                let label: gpui::SharedString = if v == 0 { tr!("Exact").into() } else { format!("−{v}%").into() };
                let click: crate::ui::widgets::OnClick = Box::new(set_trade(&st, move |c| c.trade.spread = v));
                (label, c.trade.spread == v, click)
            })
            .collect();
        let refresh = st.clone();
        // Stash prices: the minimum shown (a stepper over usual amounts, as the other numbers of the card) and the
        // fine adjustment of the tags.
        const MINS: [f64; 10] = [0.0, 0.1, 0.5, 1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0];
        let min_now = c.stash.min;
        let min_minus = set_trade(&st, move |c| {
            c.stash.min = MINS.iter().rev().copied().find(|v| *v < min_now - 1e-9).unwrap_or(0.0)
        });
        let min_plus = set_trade(&st, move |c| {
            c.stash.min = MINS.iter().copied().find(|v| *v > min_now + 1e-9).unwrap_or(MINS[MINS.len() - 1])
        });
        let min_label =
            if min_now > 0.0 { format!("{} ex", trade::format_number(min_now)) } else { tr!("Off").to_string() };
        let stash_key = c.hotkeys.stash_prices.clone();
        let (ox, oy) = (c.stash.offset_x, c.stash.offset_y);
        let x_minus = set_trade(&st, |c| c.stash.offset_x = (c.stash.offset_x - 1).max(-STASH_OFFSET));
        let x_plus = set_trade(&st, |c| c.stash.offset_x = (c.stash.offset_x + 1).min(STASH_OFFSET));
        let y_minus = set_trade(&st, |c| c.stash.offset_y = (c.stash.offset_y - 1).max(-STASH_OFFSET));
        let y_plus = set_trade(&st, |c| c.stash.offset_y = (c.stash.offset_y + 1).min(STASH_OFFSET));
        let private = self.field(
            "tr:private",
            tr!("Its full name, e.g. My League (PL12345)"),
            &c.trade.private_league,
            Box::new(|s, t| s.config.trade.private_league = t.trim().to_string()),
            cx,
        );
        let account = self.field(
            "tr:account",
            tr!("Found when one of your listings shows up"),
            &c.trade.account,
            Box::new(|s, t| s.config.trade.account = t.trim().to_string()),
            cx,
        );

        let trade = panel()
            .child(section_title(tr!("Price check")))
            .child(toggle(
                "tr-on",
                tr!("Price check (trade site) and poe.ninja prices"),
                c.trade.enabled,
                flip(&st, |c| &mut c.trade.enabled),
            ))
            .when(c.trade.enabled, |d| {
                d.child(row(tr!("League"), div().flex().flex_wrap().gap(px(4.)).children(league_picks)))
                    .child(div().text_size(px(12.)).text_color(rgb(theme::faint())).child(tr!(
                        "Auto: the current softcore trade league, and the next one once it ends. A league picked by name stays until it ends."
                    )))
                    .children(data_note.map(|(text, color)| {
                        div().text_size(px(12.)).text_color(rgb(color)).child(text)
                    }))
                    .children(ended.map(|text| div().text_size(px(12.)).text_color(rgb(theme::warn())).child(text)))
                    .child(row(tr!("Private league"), private))
                    .child(div().text_size(px(12.)).text_color(rgb(theme::faint())).child(tr!(
                        "The trade site searches a private league only for its members, logged in: Pover builds the search and opens it in your browser. poe.ninja prices stay on the league above."
                    )))
                    .child(row(tr!("Your account"), account))
                    .child(div().text_size(px(12.)).text_color(rgb(theme::faint())).child(tr!(
                        "Your own listings are marked and left out of the estimate. Pover finds your account (Name#1234) when a listing of the character you play shows up; you can also type it."
                    )))
                    .child(row(tr!("Listings"), div().flex().child(segmented("tr-st", statuses))))
                    .child(row(tr!("Listed"), div().flex().child(segmented("tr-ls", listed))))
                    .child(row(tr!("Priced in"), div().flex().child(segmented("tr-pr", priced))))
                    .child(row(
                        tr!("Filters start at"),
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .child(crate::ui::widgets::segmented("tr-spread", spreads))
                            // What the pick does to a line, worked out.
                            .child(div().text_size(px(12.)).text_color(rgb(theme::faint())).child(tr!(
                                "e.g. +42% to Fire Resistance searches min {}",
                                trade::format_number((42.0 * (1.0 - f64::from(c.trade.spread) / 100.0)).floor())
                            ))),
                    ))
                    .child(row(tr!("Bulk items priced in"), div().flex().child(segmented("tr-pay", pays))))
                    .child(toggle(
                        "tr-build",
                        tr!("Start with the lines your build uses (Path of Building)"),
                        c.trade.build_lines,
                        flip(&st, |c| &mut c.trade.build_lines),
                    ))
                    .child(div().text_size(px(12.)).text_color(rgb(theme::faint())).child(tr!(
                        "Rare and magic gear: the check starts with the lines your build on the Build page values most. Without a build there, it starts as usual."
                    )))
            });

        // ---- stash prices and Remnants: a feature of its own, with the price check's poe.ninja prices.
        let stash = panel()
            .child(section_title(tr!("Stash prices & Remnants")))
            .child(div().text_size(px(12.)).text_color(rgb(theme::faint())).child(if stash_key.is_empty() {
                tr!("Set its hotkey above to show poe.ninja prices over the special stash tabs.").to_string()
            } else {
                tr!(
                    "Hold {} in your stash: each slot of the special tab you pick shows its poe.ninja price, the three most valuable marked. Nothing is read from the screen: pick the tab you have open.",
                    stash_key
                )
            }))
            .when(!c.trade.enabled, |d| {
                d.child(div().text_size(px(12.)).text_color(rgb(theme::warn())).child(tr!(
                    "Needs the price check on (poe.ninja prices)."
                )))
            })
            .child(stepper("st-min", tr!("Hide prices under (ex)"), min_label, min_minus, min_plus))
            .child(stepper("st-x", tr!("Prices sideways"), format!("{ox} px"), x_minus, x_plus))
            .child(stepper("st-y", tr!("Prices up or down"), format!("{oy} px"), y_minus, y_plus))
            .child(toggle(
                "st-remnant",
                tr!("Read the Remnant reward window (reads the screen)"),
                c.stash.read_remnant,
                flip(&st, |c| &mut c.stash.read_remnant),
            ))
            .child(div().pl(px(36.)).text_size(px(12.)).text_color(rgb(theme::faint())).child(tr!(
                "With the Runeshape Combinations window open, the same key prices each reward. Pover copies only that part of the screen once per key press, reads it with Windows' text recognition and keeps nothing. Off by default: GGG's rules allow it, but don't promise any tool stays allowed."
            )));

        // ---- window
        let title = self.field(
            "win:title",
            tr!("e.g. GeForce NOW"),
            &c.window.game_title,
            Box::new(|s, t| s.config.window.game_title = t.trim().to_string()),
            cx,
        );
        let dir = config_path.parent().map(|p| p.display().to_string()).unwrap_or_default();
        let open_dir = dir.clone();
        let win = panel()
            .child(section_title(tr!("Window")))
            .child(toggle(
                "w-esc",
                tr!("Hold ESC in game to open Pover"),
                c.window.esc_menu,
                flip(&st, |c| &mut c.window.esc_menu),
            ))
            .child(toggle(
                "w-min",
                tr!("Start minimized to the tray"),
                c.window.start_minimized,
                flip(&st, |c| &mut c.window.start_minimized),
            ))
            .child(row(tr!("Streaming window title"), title))
            .child(div().text_size(px(12.)).text_color(rgb(theme::muted())).child(tr!(
                "Playing through a streaming app? Type its window's title: the hotkeys then work while that window is in front."
            )));
        // The folder: a full-width row of its own (a path is long), with the updates.
        let folder = div()
            .pt(px(6.))
            .border_t_1()
            .border_color(rgb(theme::border()))
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(theme::muted()))
                            .child(tr!("Settings, data and logs folder (for bug reports)")),
                    )
                    .child(
                        div()
                            .font_family(theme::FONT_MONO)
                            .text_size(px(11.))
                            .text_color(rgb(theme::muted()))
                            .child(dir),
                    ),
            )
            .child(button("w-dir", tr!("Open folder"), move |_, _, _| open_external(&open_dir)));

        let updates = panel()
            .child(section_title(tr!("Updates")))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(12.))
                            .text_color(rgb(if update_error { theme::danger() } else { theme::text() }))
                            .child(update_text),
                    )
                    .when_some(update_to, |d, v| {
                        let (go, page) = (st.clone(), st.clone());
                        d.child(link("w-upd-notes", tr!("What's new"), move |_, _, cx| page.read(cx).open_releases()))
                            .child(primary_button("w-upd-go", tr!("Update to {}", v), move |_, _, cx| {
                                go.update(cx, |s, cx| s.install_update(cx))
                            }))
                    })
                    .child({
                        let check = st.clone();
                        button("w-upd-check", tr!("Check now"), move |_, _, cx| {
                            check.update(cx, |s, cx| s.check_update(cx))
                        })
                    }),
            )
            .child(toggle(
                "w-upd",
                tr!("Look for a new version on GitHub at start and every 6 hours"),
                c.window.check_updates,
                flip(&st, |c| &mut c.window.check_updates),
            ))
            // The trade site's data: refreshed on its own once a day, downloaded again here.
            .child(
                div()
                    .pt(px(6.))
                    .border_t_1()
                    .border_color(rgb(theme::border()))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().flex_1().text_size(px(12.)).text_color(rgb(theme::muted())).child(tr!(
                        "Leagues, modifiers and item names come from the trade site once a day (cache folder next to the settings)."
                    )))
                    .child(button("tr-refresh", tr!("Download again"), move |_, _, cx| {
                        refresh.update(cx, |s, cx| s.ensure_trade_data(true, cx))
                    })),
            )
            .child(folder);

        // ---- appearance
        let preset = c.appearance.theme.clone();
        let accent = c.appearance.accent.as_deref().and_then(theme::parse_hex);
        let preset_cards = div().flex().flex_wrap().gap(px(8.)).children(theme::PRESETS.iter().map(|p| {
            let on = p.id == preset || (p.id == "slate" && !theme::PRESETS.iter().any(|q| q.id == preset));
            let pal = theme::palette(p.id, accent);
            let (st, id) = (st.clone(), p.id);
            let bar = |c: u32, w: f32, h: f32| div().w(px(w)).h(px(h)).rounded(px(h / 2.)).bg(rgb(c));
            // A window in small: the side bar, a panel with a title, a line of text and the main button.
            let preview = div()
                .h(px(46.))
                .flex()
                .rounded(px(4.))
                .overflow_hidden()
                .border_1()
                // The current theme's border on every thumbnail: High contrast's own white one read as a second
                // selection beside the accent-outlined card.
                .border_color(rgb(theme::border()))
                .child(
                    div()
                        .w(px(20.))
                        .h_full()
                        .bg(rgb(pal.side))
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .p(px(4.))
                        .child(bar(pal.accent, 12., 3.))
                        .child(bar(pal.faint, 10., 3.))
                        .child(bar(pal.faint, 12., 3.)),
                )
                .child(
                    div().flex_1().p(px(4.)).bg(rgb(pal.bg)).child(
                        div()
                            .h_full()
                            .p(px(4.))
                            .rounded(px(3.))
                            .bg(rgb(pal.panel))
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(bar(pal.text, 44., 3.))
                            .child(bar(pal.muted, 60., 3.))
                            .child(
                                div()
                                    .flex()
                                    .gap(px(3.))
                                    .child(bar(pal.accent, 22., 6.))
                                    .child(bar(pal.gold, 6., 6.))
                                    .child(bar(pal.good, 6., 6.)),
                            ),
                    ),
                );
            div()
                .id(ElementId::Name(format!("theme-{}", p.id).into()))
                .w(px(132.))
                .p(px(8.))
                .flex()
                .flex_col()
                .gap(px(6.))
                .rounded(px(6.))
                .border_2()
                .border_color(rgb(if on { theme::accent() } else { theme::border() }))
                .bg(rgb(pal.bg))
                .cursor_pointer()
                .hover(|d| d.border_color(rgb(theme::border_hi())))
                .child(preview)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(12.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(pal.text))
                                .child(preset_name(p.id)),
                        )
                        .when(on, |d| d.child(div().text_size(px(11.)).text_color(rgb(pal.accent)).child("✓"))),
                )
                .on_click(move |_, _, cx| st.update(cx, |s, cx| s.set_theme(id, accent, cx)))
        }));
        let own = theme::palette(&preset, None).accent;
        // The theme's own colour first, on its own (a dot marks it), then the same swatches in the same order in
        // every theme: a swatch is always in its place.
        let swatch = |id: String, colour: u32, on: bool, label: String, pick: Option<u32>, own_mark: bool| {
            let (st, preset) = (st.clone(), preset.clone());
            div()
                .id(ElementId::Name(id.into()))
                .size(px(22.))
                .rounded(px(11.))
                .border_2()
                .border_color(rgb(if on { theme::text() } else { theme::bg() }))
                .bg(rgb(colour))
                .flex()
                .items_center()
                .justify_center()
                .when(own_mark, |d| d.child(div().size(px(6.)).rounded_full().bg(rgb(0x000000))))
                .cursor_pointer()
                .hover(|d| d.border_color(rgb(theme::muted())))
                .tooltip(crate::ui::widgets::tip(vec![label.into()]))
                .on_click(move |_, _, cx| st.update(cx, |s, cx| s.set_theme(&preset, pick, cx)))
        };
        let own_on = accent.is_none() || accent == Some(own);
        let mut swatches = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .child(swatch("accent-own".into(), own, own_on, tr!("The theme's own").into(), None, true))
            .child(div().text_size(px(11.)).text_color(rgb(theme::faint())).child(tr!("theme's own")))
            .child(div().w(px(1.)).h(px(18.)).mx(px(2.)).bg(rgb(theme::border_hi())));
        for (name, colour) in theme::ACCENTS.iter() {
            swatches = swatches.child(swatch(
                format!("accent-{name}"),
                *colour,
                !own_on && accent == Some(*colour),
                accent_name(name),
                Some(*colour),
                false,
            ));
        }
        // Back to the theme's own, in words, once another colour is picked.
        let back = (!own_on).then(|| {
            let (st, preset) = (st.clone(), preset.clone());
            link("accent-back", tr!("Back to the theme's colour"), move |_, _, cx| {
                st.update(cx, |s, cx| s.set_theme(&preset, None, cx))
            })
        });
        let hex_field = self.field(
            "theme:accent",
            "#hex",
            &c.appearance.accent.clone().unwrap_or_default(),
            Box::new(|s, t| {
                let t = t.trim();
                if t.is_empty() {
                    s.config.appearance.accent = None;
                } else if let Some(c) = theme::parse_hex(t) {
                    s.config.appearance.accent = Some(theme::to_hex(c));
                } else {
                    return;
                }
                theme::apply(theme::from_config(&s.config.appearance));
            }),
            cx,
        );
        let appearance = panel()
            .child(section_title(tr!("Appearance")))
            .child(div().flex().flex_col().gap(px(10.)).child(preset_cards).child(row(
                tr!("Accent colour"),
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(10.))
                    .child(swatches)
                    .child(div().w(px(96.)).child(hex_field))
                    .children(back)
                    // The accent in use, whichever way it was picked.
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .font_family(theme::FONT_MONO)
                            .text_size(px(11.))
                            .text_color(rgb(theme::muted()))
                            .child(div().size(px(10.)).rounded(px(2.)).bg(rgb(theme::accent())))
                            .child(tr!("now {}", theme::to_hex(theme::accent()))),
                    ),
            )))
            // A picked accent close to the warning or danger colour: those stand out less.
            .when_some(
                (!own_on)
                    .then(|| {
                        let a = theme::accent();
                        if theme::close_hues(a, theme::danger(), 35.) {
                            Some(tr!("This colour is close to the red of dangers: warnings may stand out less."))
                        } else if theme::close_hues(a, theme::warn(), 20.) {
                            Some(tr!("This colour is close to the yellow of warnings: they may stand out less."))
                        } else if theme::close_hues(a, 0xaf6025, 12.) || theme::close_hues(a, 0xffff77, 8.) {
                            // The game's unique orange and rare yellow: buttons could pass for item names.
                            Some(tr!("This colour is close to the game's unique or rare item colours: buttons may look like item names."))
                        } else {
                            None
                        }
                    })
                    .flatten(),
                |d, note| d.child(div().text_size(px(12.)).text_color(rgb(theme::warn())).child(note)),
            )
            .child(div().text_size(px(12.)).text_color(rgb(theme::muted())).child(tr!(
                "Colours change at once, in this window and the in-game overlays. The dot marks the theme's own accent. Item rarities keep the game's colours."
            )));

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
                                .text_color(rgb(theme::faint()))
                                .child(tr!("set from the items you copy")),
                        )
                    }),
            ))
            .child(div().text_size(px(12.)).text_color(rgb(theme::muted())).child(tr!(
                "The game client's language decides how copied items are read, the language of the regex searches, and the names of areas and bosses in the guide (as the game shows them)."
            )));

        // An index that stays on top: each name scrolls to its section (the scroll's children, in order).
        // (Two sections share a row: the entry names both.) The two longest names are shortened, so the index stays
        // on one row in every language.
        let sections: [&'static str; 10] = [
            tr!("Appearance"),
            tr!("Language"),
            tr!("Game log"),
            tr!("Hotkeys"),
            tr!("HUD & timer"),
            tr!("Build guide"),
            tr!("Items, waystones & window"),
            tr!("Price check"),
            tr!("Stash & Remnants"),
            tr!("Updates"),
        ];
        // The section at the top of the view (scroll spy); at the very bottom the one picked, which may not reach
        // the top.
        let scroll = &self.pages.settings_scroll;
        let at_bottom =
            scroll.max_offset().height > px(0.) && -scroll.offset().y >= scroll.max_offset().height - px(2.);
        let current = match self.pages.settings_section {
            Some(k) if at_bottom && k > scroll.top_item() => Some(k),
            _ => Some(scroll.top_item()),
        };
        let index = div().flex().flex_wrap().gap(px(4.)).children(sections.into_iter().enumerate().map(|(k, name)| {
            let on = current == Some(k);
            div()
                .id(("settings-index", k))
                .px(px(8.))
                .py(px(2.))
                .rounded(px(4.))
                .border_1()
                .border_color(rgb(if on { theme::accent() } else { theme::border() }))
                .when(on, |d| d.bg(rgba(theme::with_alpha(theme::accent(), 0.12))))
                .text_size(px(11.5))
                .text_color(rgb(if on { theme::accent() } else { theme::muted() }))
                .cursor_pointer()
                .hover(|d| d.text_color(rgb(theme::text())).border_color(rgb(theme::border_hi())))
                .child(name)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.pages.settings_section = Some(k);
                    this.pages.settings_scroll.scroll_to_top_of_item(k);
                    cx.notify();
                }))
        }));
        let body = div()
            .id("settings-page")
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .track_scroll(&self.pages.settings_scroll)
            .px(px(10.))
            .pb(px(10.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(appearance)
            .child(languages)
            .child(log_panel)
            .child(hotkeys)
            // Cards side by side end at the same height.
            .child(div().flex().gap(px(8.)).child(column(hud)).child(column(timer)))
            .child(build_guide)
            .child(div().flex().gap(px(8.)).child(column(items)).child(column(win)))
            .child(trade)
            .child(stash)
            // Rarely changed: last, with a note at the top when there is an update.
            .child(updates);
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                // A solid band with a rule under it: the scrolled cards pass under it cleanly.
                div()
                    .flex_none()
                    .px(px(10.))
                    .pt(px(10.))
                    .pb(px(8.))
                    .bg(rgb(theme::bg()))
                    .border_b_1()
                    .border_color(rgb(theme::border()))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(div().text_size(px(15.)).font_weight(FontWeight::BOLD).child(tr!("Settings")))
                            .when_some(update_to, |d, v| {
                                d.child(link(
                                    "settings-update-note",
                                    tr!("Pover {} is out ↓", v),
                                    cx.listener(|this, _, _, cx| {
                                        this.pages.settings_section = Some(section::UPDATES);
                                        this.pages.settings_scroll.scroll_to_top_of_item(section::UPDATES);
                                        cx.notify();
                                    }),
                                ))
                            })
                            // No update: only a failed check shows at the top (the title bar already has the
                            // version; the whole sentence is in Updates, the last section).
                            .when(update_to.is_none() && update_error, |d| {
                                d.child(div().flex_1()).child(
                                    link(
                                        "settings-update-state",
                                        update_head,
                                        cx.listener(|this, _, _, cx| {
                                            this.pages.settings_section = Some(section::UPDATES);
                                            this.pages.settings_scroll.scroll_to_top_of_item(section::UPDATES);
                                            cx.notify();
                                        }),
                                    )
                                    .text_size(px(11.))
                                    .text_color(rgb(if update_error {
                                        theme::danger()
                                    } else {
                                        theme::faint()
                                    })),
                                )
                            }),
                    )
                    .child(index),
            )
            .child(body)
    }
}
