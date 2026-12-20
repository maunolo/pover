//! Quick menus at the cursor: saved regex searches (F6) and chat macros (F3). Pick with 1–9, arrows + Enter
//! (searches) or a click. The game keeps focus the whole time.

use gpui::prelude::FluentBuilder;
use gpui::{
    Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, Render, StatefulInteractiveElement,
    Styled, Subscription, Window, div, px, rgb, rgba,
};
use pover_core::tr;

use crate::overlay::{self, Slot};
use crate::state::{MenuKind, Pover};
use crate::theme;

pub struct QuickMenu {
    slot: Slot,
    state: Entity<Pover>,
    _observe: Subscription,
}

impl QuickMenu {
    pub fn new(slot: Slot, state: Entity<Pover>, cx: &mut Context<Self>) -> Self {
        let observe = cx.observe(&state, |_, _, cx| cx.notify());
        Self { slot, state, _observe: observe }
    }
}

impl Render for QuickMenu {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = self.state.read(cx);
        let Some(menu) = &s.menu else {
            return overlay::fit(&self.slot, div().size(px(1.)));
        };
        let kind = menu.kind;
        let entries = s.menu_entries(kind);
        let title = match kind {
            MenuKind::Macros => tr!("Macros"),
            // The name its hotkey has in Settings and the guide ("the regex menu").
            MenuKind::Regex => tr!("Regex menu"),
        };
        // The key that opens it, after its name: "Macros · F3".
        let key = match kind {
            MenuKind::Macros => s.config.hotkeys.macro_menu.clone(),
            MenuKind::Regex => s.config.hotkeys.regex_menu.clone(),
        };
        let title = if key.trim().is_empty() { title.to_string() } else { format!("{title} · {key}") };
        let hideout = s.config.hotkeys.hideout.trim().to_string();
        let rows = entries.iter().enumerate().map(|(i, e)| {
            let selected = i == menu.selected;
            let state = self.state.clone();
            div()
                .id(("menu-row", i))
                .min_h(px(if kind == MenuKind::Regex { 38. } else { 28. }))
                .px(px(6.))
                .py(px(if selected && kind == MenuKind::Regex { 4. } else { 0. }))
                .flex()
                .items_center()
                .gap(px(8.))
                .rounded(px(4.))
                .cursor_pointer()
                .when(selected, |d| d.bg(rgba(theme::with_alpha(theme::accent(), 0.14))))
                .hover(|d| d.bg(rgb(theme::panel_hi())))
                .child(
                    div()
                        .size(px(18.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(3.))
                        .bg(rgb(if selected { theme::accent() } else { theme::raised() }))
                        .text_color(rgb(if selected { theme::accent_ink() } else { theme::muted() }))
                        // The interface font: the code font draws its 4 open, unlike the other digits.
                        .text_size(px(11.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(format!("{}", i + 1)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .truncate()
                                .text_size(px(13.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(theme::text()))
                                .child(capitalized(&e.label)),
                        )
                        // A search's text under its name, as code: one line (a wrap at a space read as two terms),
                        // cut with "…" and whole on hover; all of it on the one picked, wrapped where a search may
                        // break, to check before pasting.
                        .when(kind == MenuKind::Regex, |d| {
                            let code = div()
                                .id(("menu-code", i))
                                .mt(px(2.))
                                .px(px(4.))
                                .py(px(1.))
                                .rounded(px(3.))
                                .bg(rgb(theme::raised()))
                                .font_family(theme::FONT_MONO)
                                .text_size(px(11.))
                                .text_color(rgb(if selected { theme::text() } else { theme::muted() }));
                            d.child(if selected {
                                code.child(crate::ui::widgets::regex_text(&e.detail))
                            } else {
                                // Cut by count, with "…": the column is a fixed width in a fixed-width font (GPUI's
                                // own ellipsis measured no width here and left a bare "…", and without one the menu's
                                // edge cut the text mid-term).
                                code.overflow_hidden()
                                    .whitespace_nowrap()
                                    .tooltip(crate::ui::widgets::tip(vec![e.detail.clone().into()]))
                                    .child(cut_code(&e.detail))
                            })
                        }),
                )
                .child(match kind {
                    // The hideout has a key of its own, shown on its row: no need to open this menu for it.
                    // Three fixed columns: the key chip (most rows have none), the command, left-aligned so every
                    // command starts at the same place, and the Enter glyph.
                    MenuKind::Macros => div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(div().w(px(34.)).flex_none().flex().justify_end().when(
                            !hideout.is_empty() && e.detail.trim().eq_ignore_ascii_case("/hideout"),
                            |d| {
                                d.child(
                                    div()
                                        .px(px(4.))
                                        .rounded(px(3.))
                                        .border_1()
                                        .border_color(rgb(theme::border_hi()))
                                        .font_family(theme::FONT_MONO)
                                        .text_size(px(10.))
                                        .text_color(rgb(theme::muted()))
                                        .child(hideout.clone()),
                                )
                            },
                        ))
                        // A fixed width: every command starts at the same place, with a key chip or without.
                        .child(
                            div()
                                .w(px(112.))
                                .flex_none()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .font_family(theme::FONT_MONO)
                                .text_size(px(11.))
                                // The picked row's command bright, the others a step back.
                                .text_color(rgb(if selected { theme::text() } else { theme::muted() }))
                                .child(e.detail.clone()),
                        )
                        .child(
                            // A fixed box: the glyph on the picked row doesn't push its command left.
                            div()
                                .w(px(14.))
                                .flex_none()
                                .overflow_hidden()
                                .text_size(px(12.))
                                .text_color(rgb(theme::accent()))
                                .child(if selected { "↵" } else { "" }),
                        ),
                    // How long the search is against the game's box (250), right-aligned: faint, amber once it
                    // nears the limit, red when it doesn't fit. Then Enter on the one picked.
                    MenuKind::Regex => div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child({
                            let n = e.detail.chars().count();
                            div()
                                .w(px(44.))
                                .flex()
                                .justify_end()
                                .font_family(theme::FONT_MONO)
                                .text_size(px(10.))
                                .text_color(rgb(match n {
                                    n if n > 250 => theme::danger(),
                                    n if n > 200 => theme::warn(),
                                    _ => theme::faint(),
                                }))
                                .child(format!("{n}/250"))
                        })
                        .child(
                            // A fixed box: the glyph on the picked row doesn't push its command left.
                            div()
                                .w(px(14.))
                                .flex_none()
                                .overflow_hidden()
                                .text_size(px(12.))
                                .text_color(rgb(theme::accent()))
                                .child(if selected { "↵" } else { "" }),
                        ),
                })
                // A search cut on a row not picked: the whole of it on hover (↑↓ picks it, which wraps it too).
                .when(kind == MenuKind::Regex && !selected, |d| {
                    d.tooltip(crate::ui::widgets::tip(vec![e.detail.clone().into()]))
                })
                .on_click(move |_, _, cx| state.update(cx, |s, cx| s.menu_pick(i, cx)))
        });
        let hint = match kind {
            MenuKind::Macros => tr!("1–9 send · ↑↓ Enter · Esc close"),
            MenuKind::Regex => tr!("1–9 paste · ↑↓ Enter · Esc close"),
        };
        let goes_to = match kind {
            MenuKind::Macros => tr!("sends to chat"),
            MenuKind::Regex => tr!("pastes in the search box"),
        };
        // Room below the last search: how to fill it.
        let empty_slot = (kind == MenuKind::Regex && entries.len() < 9).then(|| {
            let text = if s.config.regex.quick.only_favorites {
                tr!("Add a search to the quick menu on the Regex page")
            } else {
                tr!("Save a search on the Regex page to add it here")
            };
            div()
                .min_h(px(28.))
                .px(px(6.))
                .flex()
                .items_center()
                .gap(px(8.))
                .rounded(px(4.))
                .border_1()
                .border_dashed()
                .border_color(rgb(theme::border()))
                // A "+", not a number: it is no search, and its number pastes nothing.
                .child(
                    div()
                        .size(px(18.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(14.))
                        .text_color(rgb(theme::faint()))
                        .child("+"),
                )
                .child(div().text_size(px(11.)).text_color(rgb(theme::muted())).child(text))
        });
        // The page where they are made, in the main window.
        let edit = {
            let state = self.state.clone();
            div()
                .id("menu-edit")
                .font_family(theme::FONT_UI)
                .text_size(px(11.))
                .text_color(rgb(theme::accent()))
                .cursor_pointer()
                .hover(|d| d.text_color(rgb(theme::accent_hi())).underline())
                .child(match kind {
                    MenuKind::Macros => tr!("Edit macros…"),
                    MenuKind::Regex => tr!("Edit searches…"),
                })
                .on_click(move |_, _, cx| {
                    let main = state.read(cx).windows.main;
                    if let Some(main) = main {
                        let _ = main.update(cx, |w, _, cx| {
                            w.tab = match kind {
                                MenuKind::Macros => crate::ui::main_window::Tab::Macros,
                                MenuKind::Regex => crate::ui::main_window::Tab::Regex,
                            };
                            cx.notify();
                        });
                    }
                    state.update(cx, |s, cx| {
                        s.close_menu();
                        s.show_main(true, cx);
                    });
                })
        };
        let content = div()
            .w(px(340.))
            .p(px(4.))
            .rounded(px(6.))
            .border_1()
            .border_color(rgb(theme::border_hi()))
            .bg(rgba(theme::with_alpha(theme::bg(), 0.96)))
            .font_family(theme::FONT_UI)
            .flex()
            .flex_col()
            .gap(px(1.))
            .child(
                div()
                    .h(px(24.))
                    .px(px(6.))
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(theme::muted()))
                            .child(title),
                    )
                    // Where a pick goes, in place of a bare count.
                    .child(div().text_size(px(11.)).text_color(rgb(theme::muted())).child(goes_to)),
            )
            .children(rows)
            .children(empty_slot)
            .child(
                div()
                    .mt(px(3.))
                    .pt(px(4.))
                    .px(px(6.))
                    .pb(px(2.))
                    .border_t_1()
                    .border_color(rgb(theme::border()))
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .font_family(theme::FONT_MONO)
                            .text_size(px(10.5))
                            .text_color(rgb(theme::text()))
                            .child(hint),
                    )
                    .child(edit),
            );
        overlay::fit(&self.slot, content)
    }
}

/// A name with its first letter in capitals ("hideout" → "Hideout"), as the others are. A name that starts with a
/// sign keeps the game's own case after it ("+ to Level of skills", as the game writes "+1 to Level of …").
/// A search as one line of the quick menu: at most 32 characters (what the column holds in its code font), cut
/// with "…" so a cut search never reads as complete.
fn cut_code(text: &str) -> String {
    const MAX: usize = 32;
    if text.chars().count() <= MAX {
        return text.to_string();
    }
    let mut out: String = text.chars().take(MAX - 1).collect();
    out.push('…');
    out
}

fn capitalized(name: &str) -> String {
    match name.chars().next() {
        Some(c) if c.is_lowercase() => format!("{}{}", c.to_uppercase(), &name[c.len_utf8()..]),
        _ => name.to_string(),
    }
}
