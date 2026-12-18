//! Help page: every hotkey with what it does (as set in Settings), the other keys and clicks, and links.

use gpui::prelude::FluentBuilder;
use gpui::{
    Context, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, div,
    px, rgb,
};
use pover_core::config::Hotkeys;
use pover_core::tr;
use pover_core::update::RELEASES_PAGE;

use crate::theme;
use crate::ui::main_window::{MainWindow, Tab};
use crate::ui::widgets::{button, link, panel, section_title};
use crate::win32::window::open_external;

const REPO: &str = "https://github.com/maunolo/pover";

/// Reads a hotkey from the config.
type Binding = fn(&Hotkeys) -> &String;

/// (name, binding, what it does), most used first.
fn hotkey_rows() -> [(&'static str, Binding, &'static str); 11] {
    [
        (
            tr!("Price check"),
            |h| &h.price_check,
            tr!("Copies the item under the mouse and prices it on the trade site. Closes when the mouse moves away."),
        ),
        (
            tr!("Price check (pinned)"),
            |h| &h.price_check_locked,
            tr!("The same, but the window stays until you close it."),
        ),
        (
            tr!("Stash prices (hold)"),
            |h| &h.stash_prices,
            tr!(
                "While held, poe.ninja prices over the special stash tab you pick at the top (currency, fragments, essences, runes and more)."
            ),
        ),
        (
            "Omnikey",
            |h| &h.omnikey,
            tr!(
                "Copies the item under the mouse: links to the Wiki, PoE2DB and Craft of Exile, what it changes in your build, or a waystone's verdict."
            ),
        ),
        (
            tr!("Regex menu"),
            |h| &h.regex_menu,
            tr!(
                "Your saved searches: press 1–9, or the arrows and Enter, to paste one into the stash or vendor search."
            ),
        ),
        (tr!("Macro menu"), |h| &h.macro_menu, tr!("Your chat macros: press 1–9 to send one.")),
        (tr!("Go to hideout"), |h| &h.hideout, tr!("Sends /hideout in chat.")),
        (tr!("Show / hide HUD"), |h| &h.toggle_hud, tr!("Shows or hides the campaign HUD.")),
        (tr!("Pause timer"), |h| &h.pause, tr!("Pauses or resumes the speedrun timer.")),
        (tr!("Previous step"), |h| &h.prev, tr!("Moves the campaign guide one step back.")),
        (tr!("Next step"), |h| &h.next, tr!("Moves the campaign guide one step forward.")),
    ]
}

/// Keys and clicks that are not settings. Holding ESC says so when it is turned off.
fn other_keys(esc_on: bool) -> [(&'static str, &'static str); 10] {
    [
        (
            tr!("Hold ESC"),
            if esc_on {
                tr!("In game: brings Pover's window over the game. A short ESC still reaches the game.")
            } else {
                tr!("Off: turn it on in Settings → Window.")
            },
        ),
        ("ESC", tr!("In Pover's window: hides it again.")),
        ("Ctrl+F  Ctrl+V", tr!("In game: pastes a search Pover copied into the stash or vendor search.")),
        (tr!("Click a line"), tr!("Price check: searches for that line, or drops it.")),
        (
            tr!("Scroll min / max"),
            tr!("Price check: changes the bound. A click sets it to the item's value or clears it."),
        ),
        (tr!("Drag the header"), tr!("Moves the campaign HUD or the price check.")),
        ("Ctrl+Z / Ctrl+Y", tr!("Crafting: undoes a step, or takes it again.")),
        (
            tr!("Double-click"),
            tr!(
                "Crafting: a currency's icon uses it on the item (or drag it onto the item). One click only shows its odds."
            ),
        ),
        (tr!("Right-click"), tr!("Passive tree: an attribute passive switches to the next attribute.")),
        (tr!("Tray icon"), tr!("Left click opens Pover, right click shows the menu.")),
    ]
}

/// A cap per key: "Ctrl+F  Ctrl+V" (two spaces) are pressed one after the other ("then"), "Ctrl+Z / Ctrl+Y" are
/// either ("or").
fn key_sequence(keys: &str) -> Div {
    let (parts, word): (Vec<&str>, &str) = if keys.contains(" / ") {
        (keys.split(" / ").collect(), tr!("or"))
    } else {
        (keys.split("  ").collect(), tr!("then"))
    };
    let mut row = div().flex().flex_wrap().items_center().gap(px(4.));
    for (i, k) in parts.into_iter().enumerate() {
        if i > 0 {
            row = row.child(div().text_size(px(10.)).text_color(rgb(theme::faint())).child(word));
        }
        row = row.child(keycap(k));
    }
    row
}

/// A key as a small key cap, or "Not set".
fn keycap(key: &str) -> Div {
    let off = key.trim().is_empty();
    // A long click ("Right-click an attribute passive") wraps inside its cap instead of running out of it.
    div()
        .max_w(px(132.))
        .px(px(6.))
        .py(px(1.))
        .rounded(px(3.))
        .border_1()
        .border_color(rgb(if off { theme::border() } else { theme::border_hi() }))
        .bg(rgb(if off { theme::panel() } else { theme::panel_hi() }))
        .font_family(theme::FONT_MONO)
        .text_size(px(11.))
        .text_color(rgb(if off { theme::faint() } else { theme::text() }))
        .child(if off { tr!("Not set").to_string() } else { key.to_string() })
}

/// One row: the key in a fixed column, then the name and what it does.
fn key_row(key: Div, name: Option<&str>, text: &str) -> Div {
    div().flex().items_start().gap(px(10.)).py(px(3.)).child(div().w(px(156.)).flex_none().flex().child(key)).child(
        div()
            .flex_1()
            .min_w(px(0.))
            .flex()
            .flex_col()
            .when_some(name, |d, name| {
                d.child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(name.to_string()))
            })
            .child(div().text_size(px(12.)).text_color(rgb(theme::muted())).child(text.to_string())),
    )
}

impl MainWindow {
    /// Settings, scrolled to its Hotkeys section.
    fn open_hotkey_settings(&mut self, cx: &mut Context<Self>) {
        self.tab = Tab::Settings;
        self.pages.settings_scroll.scroll_to_top_of_item(4);
        cx.notify();
    }

    pub(crate) fn help_page(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let s = self.state.read(cx);
        let hotkeys = s.config.hotkeys.clone();
        let esc_on = s.config.window.esc_menu;
        let dir = s.config_path().parent().map(|p| p.display().to_string()).unwrap_or_default();

        let keys = panel()
            .flex_1()
            .min_w(px(0.))
            .child(div().flex().items_center().child(div().flex_1().child(section_title(tr!("Hotkeys")))).child(link(
                "help-settings",
                tr!("Change them in Settings"),
                cx.listener(|this, _, _, cx| this.open_hotkey_settings(cx)),
            )))
            // A key (or "Not set") opens Settings at the hotkeys, to change it.
            .children(hotkey_rows().iter().enumerate().map(|(k, (name, key, text))| {
                let cap = div()
                    .id(("help-key", k))
                    .cursor_pointer()
                    .hover(|d| d.opacity(0.8))
                    .child(keycap(key(&hotkeys)))
                    .on_click(cx.listener(|this, _, _, cx| this.open_hotkey_settings(cx)));
                key_row(div().child(cap), Some(*name), text)
            }))
            .child(div().text_size(px(11.)).text_color(rgb(theme::faint())).child(tr!(
                "Hotkeys work only while the game is in front, so they never get in the way elsewhere. Each press does one thing, as GGG's rules ask."
            )));

        let other = panel()
            .child(section_title(tr!("Other keys and clicks")))
            .children(other_keys(esc_on).iter().map(|(key, text)| key_row(key_sequence(key), None, text)));

        let links = [
            ("help-repo", tr!("Pover on GitHub"), REPO.to_string()),
            ("help-news", tr!("What's new in each version"), RELEASES_PAGE.to_string()),
            ("help-issue", tr!("Report a problem or ask for a feature"), format!("{REPO}/issues")),
            ("help-trade", tr!("Trade site"), "https://www.pathofexile.com/trade2".to_string()),
            ("help-ninja", tr!("poe.ninja prices"), "https://poe.ninja/poe2/economy".to_string()),
            ("help-db", "PoE2DB", "https://poe2db.tw/us/".to_string()),
        ];
        let open_dir = dir.clone();
        let links = panel()
            .child(section_title(tr!("Links")))
            .children(links.into_iter().map(|(id, label, url)| {
                link(id, format!("{label} ↗"), move |_, _, _| open_external(&url)).text_size(px(13.))
            }))
            // The label and the button on one line, the folder on its own below (a path breaks badly).
            .child(
                div()
                    .pt(px(4.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div().flex_1().min_w(px(0.)).text_size(px(12.)).child(tr!("Settings, saved searches and runs")),
                    )
                    .child(button("help-dir", tr!("Open folder"), move |_, _, _| open_external(&open_dir))),
            )
            .child(
                div()
                    .w_full()
                    .truncate()
                    .font_family(theme::FONT_MONO)
                    .text_size(px(11.))
                    .text_color(rgb(theme::faint()))
                    .child(dir),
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
                    .child(div().text_size(px(15.)).font_weight(FontWeight::BOLD).child(tr!("Help")))
                    .child(
                        div()
                            .font_family(theme::FONT_MONO)
                            .text_size(px(11.))
                            .text_color(rgb(theme::faint()))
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
