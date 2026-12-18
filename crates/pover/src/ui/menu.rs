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
            MenuKind::Regex if s.config.regex.quick.only_favorites => tr!("Favorite searches"),
            MenuKind::Regex => tr!("Searches"),
        };
        // The key that opens it, after its name: "Macros · F3".
        let key = match kind {
            MenuKind::Macros => s.config.hotkeys.macro_menu.clone(),
            MenuKind::Regex => s.config.hotkeys.regex_menu.clone(),
        };
        let title = if key.trim().is_empty() { title.to_string() } else { format!("{title} · {key}") };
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
                        .font_family(theme::FONT_MONO)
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
                        // A search's start under its name, as the macros show their command: which one it is
                        // at a glance, without opening the Regex page.
                        // All of it, wrapped where a search may break, to check before pasting.
                        .when(kind == MenuKind::Regex, |d| {
                            d.child(
                                div()
                                    .font_family(theme::FONT_MONO)
                                    .text_size(px(11.))
                                    .text_color(rgb(if selected { theme::text() } else { theme::muted() }))
                                    .child(crate::ui::widgets::regex_text(&e.detail)),
                            )
                        }),
                )
                .child(match kind {
                    MenuKind::Macros => div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            div()
                                .font_family(theme::FONT_MONO)
                                .text_size(px(11.))
                                .text_color(rgb(theme::text()))
                                .child(e.detail.clone()),
                        )
                        .child(
                            div().w(px(12.)).text_size(px(12.)).text_color(rgb(theme::accent())).child(if selected {
                                "↵"
                            } else {
                                ""
                            }),
                        ),
                    // How long the search is (the game's box takes 250), and Enter on the one picked.
                    MenuKind::Regex => div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            div()
                                .font_family(theme::FONT_MONO)
                                .text_size(px(11.))
                                .text_color(rgb(if e.detail.len() > 250 { theme::danger() } else { theme::muted() }))
                                .child(format!("{}/250", e.detail.len())),
                        )
                        .child(
                            div().w(px(12.)).text_size(px(12.)).text_color(rgb(theme::accent())).child(if selected {
                                "↵"
                            } else {
                                ""
                            }),
                        ),
                })
                .on_click(move |_, _, cx| state.update(cx, |s, cx| s.menu_pick(i, cx)))
        });
        let hint = match kind {
            MenuKind::Macros => tr!("1-9 send · ↑↓ Enter · Esc close"),
            MenuKind::Regex => tr!("1-9 paste · ↑↓ Enter · Esc close"),
        };
        // The hideout has a key of its own: no need to open this menu for it.
        let hideout = s.config.hotkeys.hideout.trim();
        let goes_to = match kind {
            MenuKind::Macros if !hideout.is_empty() => format!("{} · {hideout}: /hideout", tr!("sends to chat")),
            MenuKind::Macros => tr!("sends to chat").to_string(),
            MenuKind::Regex => tr!("pastes in the search box").to_string(),
        };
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

/// A name with its first letter in capitals ("+ level of skills" → "+ Level of skills"), as the others are.
fn capitalized(name: &str) -> String {
    match name.char_indices().find(|(_, c)| c.is_alphabetic()) {
        Some((i, c)) if c.is_lowercase() => format!("{}{}{}", &name[..i], c.to_uppercase(), &name[i + c.len_utf8()..]),
        _ => name.to_string(),
    }
}
