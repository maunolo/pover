//! Help page: every hotkey with what it does (as set in Settings), the other keys and clicks, and links.

use gpui::prelude::FluentBuilder;
use gpui::{
    Context, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, div,
    px, rgb,
};
use pover_core::config::Hotkeys;
use pover_core::update::RELEASES_PAGE;

use crate::theme;
use crate::ui::main_window::{MainWindow, Tab};
use crate::ui::widgets::{button, link, panel, section_title};
use crate::win32::window::open_external;

const REPO: &str = "https://github.com/maunolo/pover";

/// (name, binding, what it does), most used first.
/// Reads a hotkey from the config.
type Binding = fn(&Hotkeys) -> &String;

const HOTKEYS: [(&str, Binding, &str); 10] = [
    (
        "Price check",
        |h| &h.price_check,
        "Copies the item under the mouse and prices it on the trade site. Closes when the mouse moves away.",
    ),
    ("Price check (pinned)", |h| &h.price_check_locked, "The same, but the window stays until you close it."),
    (
        "Omnikey",
        |h| &h.omnikey,
        "Copies the item under the mouse: links to the Wiki, PoE2DB and Craft of Exile, or a waystone's verdict.",
    ),
    (
        "Regex menu",
        |h| &h.regex_menu,
        "Your saved searches: press 1–9, or the arrows and Enter, to paste one into the stash or vendor search.",
    ),
    ("Macro menu", |h| &h.macro_menu, "Your chat macros: press 1–9 to send one."),
    ("Go to hideout", |h| &h.hideout, "Sends /hideout in chat."),
    ("Show / hide HUD", |h| &h.toggle_hud, "Shows or hides the campaign HUD."),
    ("Pause timer", |h| &h.pause, "Pauses or resumes the speedrun timer."),
    ("Previous step", |h| &h.prev, "Moves the campaign guide one step back."),
    ("Next step", |h| &h.next, "Moves the campaign guide one step forward."),
];

/// Keys and clicks that are not settings.
const OTHER: [(&str, &str); 7] = [
    ("Hold ESC", "In game: brings Pover's window over the game. A short ESC still reaches the game."),
    ("ESC", "In Pover's window: hides it again."),
    ("Ctrl+F  Ctrl+V", "In game: pastes a search Pover copied into the stash or vendor search."),
    ("Click a line", "Price check: searches for that line, or drops it."),
    ("Scroll min / max", "Price check: changes the bound. A click sets it to the item's value or clears it."),
    ("Drag the header", "Moves the campaign HUD or the price check."),
    ("Tray icon", "Left click opens Pover, right click shows the menu."),
];

/// A key as a small key cap, or "off" when not set.
fn keycap(key: &str) -> Div {
    let off = key.trim().is_empty();
    div()
        .flex_none()
        .px(px(6.))
        .py(px(1.))
        .rounded(px(3.))
        .border_1()
        .border_color(rgb(if off { theme::BORDER } else { theme::BORDER_HI }))
        .bg(rgb(if off { theme::PANEL } else { theme::PANEL_HI }))
        .font_family(theme::FONT_MONO)
        .text_size(px(11.))
        .text_color(rgb(if off { theme::FAINT } else { theme::TEXT }))
        .child(if off { "off".to_string() } else { key.to_string() })
}

/// One row: the key in a fixed column, then the name and what it does.
fn key_row(key: Div, name: Option<&str>, text: &str) -> Div {
    div().flex().items_start().gap(px(10.)).py(px(3.)).child(div().w(px(120.)).flex_none().flex().child(key)).child(
        div()
            .flex_1()
            .min_w(px(0.))
            .flex()
            .flex_col()
            .when_some(name, |d, name| {
                d.child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(name.to_string()))
            })
            .child(div().text_size(px(12.)).text_color(rgb(theme::MUTED)).child(text.to_string())),
    )
}

impl MainWindow {
    pub(crate) fn help_page(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let s = self.state.read(cx);
        let hotkeys = s.config.hotkeys.clone();
        let esc_on = s.config.window.esc_menu;
        let dir = s.config_path().parent().map(|p| p.display().to_string()).unwrap_or_default();

        let keys = panel()
            .flex_1()
            .min_w(px(0.))
            .child(div().flex().items_center().child(div().flex_1().child(section_title("Hotkeys"))).child(link(
                "help-settings",
                "Change them in Settings",
                cx.listener(|this, _, _, cx| {
                    this.tab = Tab::Settings;
                    cx.notify();
                }),
            )))
            .children(HOTKEYS.iter().map(|(name, key, text)| key_row(keycap(key(&hotkeys)), Some(*name), text)))
            .child(div().text_size(px(11.)).text_color(rgb(theme::FAINT)).child(
                "Hotkeys work only while the game is in front, so they never get in the way elsewhere. Each press does \
                 one thing, as GGG's rules ask.",
            ));

        let other = panel().child(section_title("Other keys and clicks")).children(OTHER.iter().map(|(key, text)| {
            let text = if *key == "Hold ESC" && !esc_on { "Off: turn it on in Settings → Window." } else { *text };
            key_row(keycap(key), None, text)
        }));

        let links = [
            ("help-repo", "Pover on GitHub", REPO.to_string()),
            ("help-news", "What's new in each version", RELEASES_PAGE.to_string()),
            ("help-issue", "Report a problem or ask for a feature", format!("{REPO}/issues")),
            ("help-trade", "Trade site", "https://www.pathofexile.com/trade2".to_string()),
            ("help-ninja", "poe.ninja prices", "https://poe.ninja/poe2/economy".to_string()),
            ("help-db", "PoE2DB", "https://poe2db.tw/us/".to_string()),
        ];
        let open_dir = dir.clone();
        let links = panel()
            .child(section_title("Links"))
            .children(links.into_iter().map(|(id, label, url)| {
                link(id, format!("{label} ↗"), move |_, _, _| open_external(&url)).text_size(px(13.))
            }))
            .child(
                div()
                    .pt(px(4.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .flex_col()
                            .child(div().text_size(px(12.)).child("Settings, saved searches and runs"))
                            .child(
                                div()
                                    .font_family(theme::FONT_MONO)
                                    .text_size(px(11.))
                                    .text_color(rgb(theme::FAINT))
                                    .child(dir),
                            ),
                    )
                    .child(button("help-dir", "Open folder", move |_, _, _| open_external(&open_dir))),
            );

        div()
            .id("help-page")
            .size_full()
            .overflow_y_scroll()
            .p(px(10.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(px(8.))
                    .child(div().text_size(px(15.)).font_weight(FontWeight::BOLD).child("Help"))
                    .child(
                        div()
                            .font_family(theme::FONT_MONO)
                            .text_size(px(11.))
                            .text_color(rgb(theme::FAINT))
                            .child(concat!("Pover v", env!("CARGO_PKG_VERSION"))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(8.))
                    .child(keys)
                    .child(div().w(px(420.)).flex_none().flex().flex_col().gap(px(8.)).child(other).child(links)),
            )
    }
}
