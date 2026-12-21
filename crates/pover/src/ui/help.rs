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

/// The key column of the hotkeys and the pages (a key cap or a page name).
const KEY_W: f32 = 112.;
/// The other keys and clicks: room for a click's name on two lines at most.
const CLICK_W: f32 = 140.;

/// Reads a hotkey from the config.
type Binding = fn(&Hotkeys) -> &String;

/// (group, name, binding, what it does), most used first in each group.
fn hotkey_rows() -> [(&'static str, &'static str, Binding, &'static str); 12] {
    let (prices, menus, campaign, guide) = (tr!("Prices"), tr!("Menus and chat"), tr!("Campaign"), tr!("Build guide"));
    [
        (
            prices,
            tr!("Price check"),
            |h| &h.price_check,
            tr!("Copies the item under the mouse and prices it on the trade site. Closes when the mouse moves away."),
        ),
        (
            prices,
            tr!("Price check (pinned)"),
            |h| &h.price_check_locked,
            tr!("The same, but the window stays until you close it."),
        ),
        (
            prices,
            tr!("Stash prices (hold)"),
            |h| &h.stash_prices,
            tr!(
                "While held, poe.ninja prices over the special stash tab you pick at the top (currency, fragments, essences, runes and more). With the Remnant reader on (Settings → Stash prices & Remnants), it also prices the Remnant reward window."
            ),
        ),
        (
            prices,
            "Omnikey",
            |h| &h.omnikey,
            tr!(
                "Copies the item under the mouse: links to the Wiki, PoE2DB and Craft of Exile, what it changes in your build, or a waystone's verdict. It sends the game's Ctrl+Alt+C, so keep that bound in game."
            ),
        ),
        (
            menus,
            tr!("Regex menu"),
            |h| &h.regex_menu,
            tr!(
                "Your saved searches: press 1–9, or the arrows and Enter, to paste one into the stash or vendor search."
            ),
        ),
        (menus, tr!("Macro menu"), |h| &h.macro_menu, tr!("Your chat macros: press 1–9 to send one.")),
        (menus, tr!("Go to hideout"), |h| &h.hideout, tr!("Sends /hideout in chat.")),
        (campaign, tr!("Show / hide HUD"), |h| &h.toggle_hud, tr!("Shows or hides the campaign HUD.")),
        (campaign, tr!("Pause timer"), |h| &h.pause, tr!("Pauses or resumes the speedrun timer.")),
        (campaign, tr!("Previous step"), |h| &h.prev, tr!("Moves the campaign guide one step back.")),
        (campaign, tr!("Next step"), |h| &h.next, tr!("Moves the campaign guide one step forward.")),
        (
            guide,
            tr!("Build guide step"),
            |h| &h.build_step,
            tr!("Shows the Guide page's step in game: its gems, passives and gear."),
        ),
    ]
}

/// A key to press, or something to do with the mouse.
enum Input {
    Keys(&'static str),
    Mouse(&'static str),
}

/// Keys and clicks that are not settings, by where they work: (group, input, what it does). Holding ESC says so
/// when it is turned off.
fn other_keys(esc_on: bool) -> Vec<(&'static str, Input, &'static str)> {
    let (game, price, campaign, craft, tree) =
        (tr!("In game"), tr!("Price check"), tr!("Campaign"), tr!("Crafting"), tr!("Passive tree"));
    let pages = tr!("Other pages");
    vec![
        (
            game,
            Input::Keys(tr!("Hold ESC")),
            if esc_on {
                tr!("Brings Pover's window over the game. A short ESC still reaches the game.")
            } else {
                tr!("Off: turn it on in Settings → Window.")
            },
        ),
        (game, Input::Keys("ESC"), tr!("In Pover's window: hides it again.")),
        (
            game,
            Input::Keys("Ctrl+C"),
            tr!(
                "Over an item: copies it. Then Compare copied item on the Build page compares it with your gear, and the Loot filter page shows what your filter does with it."
            ),
        ),
        (game, Input::Keys("Ctrl+F  Ctrl+V"), tr!("Pastes a search Pover copied into the stash or vendor search.")),
        (game, Input::Mouse(tr!("Click the tray icon")), tr!("Left click opens Pover, right click shows the menu.")),
        (price, Input::Mouse(tr!("Click a line")), tr!("Searches for that line, or drops it.")),
        (
            price,
            Input::Mouse(tr!("Scroll over min or max")),
            tr!("Raises or lowers that min or max value. A click sets it to the item's value or clears it."),
        ),
        (
            price,
            Input::Mouse(tr!("Double-click min or max")),
            tr!("Type a number; Enter keeps it, ESC gives up. The keyboard goes back to the game after."),
        ),
        (price, Input::Mouse(tr!("Drag the header")), tr!("Moves the price check, or the campaign HUD.")),
        (
            campaign,
            Input::Mouse(tr!("Click ‹ or ›")),
            tr!(
                "On the Campaign page, its HUD and the build guide's in-game card: the previous or next step, by hand."
            ),
        ),
        (craft, Input::Keys("Ctrl+Z / Ctrl+Y"), tr!("Undoes a step, or takes it again.")),
        (
            craft,
            Input::Mouse(tr!("Double-click a currency")),
            tr!("Uses it on the item (or drag it onto the item). One click only shows its odds."),
        ),
        (tree, Input::Mouse(tr!("Drag · wheel")), tr!("Moves it, zooms in or out.")),
        // The tree's three view buttons, one row each: a glyph next to what it does.
        (tree, Input::Mouse("◎"), tr!("Button in the tree's corner: frames your tree.")),
        (tree, Input::Mouse("✦"), tr!("Button in the tree's corner: frames the ascendancy.")),
        (tree, Input::Mouse("⤢"), tr!("Button in the tree's corner: shows the whole tree.")),
        (tree, Input::Mouse(tr!("Right-click")), tr!("An attribute passive switches to the next attribute.")),
        (pages, Input::Mouse(tr!("Click a box")), tr!("Rewards and Campaign: ticks a bonus or an optional by hand.")),
        (
            pages,
            Input::Mouse(tr!("Click ☆")),
            tr!("Regex: puts the search in the quick menu. Economy: adds the item to your Favorites."),
        ),
        (pages, Input::Mouse(tr!("Click a base")), tr!("Loot filter: pick a base, then Move here on another tier.")),
        (pages, Input::Mouse(tr!("Click ✕ twice")), tr!("Runs: deletes a past run (the first click asks).")),
    ]
}

/// Each page in a line: what it is for (the name opens it).
fn pages(trade_on: bool) -> Vec<(Tab, &'static str, &'static str)> {
    let mut v = vec![
        (Tab::Campaign, tr!("Campaign"), tr!("The act guide, the timer and your level against the area.")),
        (Tab::Rewards, tr!("Rewards"), tr!("Every permanent bonus of the campaign, and the ones you missed.")),
        (Tab::Runs, tr!("Runs"), tr!("Your timed runs, act by act, against your record.")),
        (Tab::Maps, tr!("Maps"), tr!("Rate waystone modifiers, then copy a search that skips the bad ones.")),
        (Tab::Regex, "Regex", tr!("Saved searches, and builders for the stash and vendor search.")),
        (Tab::Loot, tr!("Loot filter"), tr!("Move or hide what your loot filter shows, and save it for the game.")),
        (Tab::Craft, tr!("Crafting"), tr!("Try currency on an item, with the odds, before you spend it.")),
        (Tab::Build, tr!("Build"), tr!("Your Path of Building build: gear, skills, tree and upgrades.")),
        (Tab::Guide, tr!("Guide"), tr!("Follow a build guide step by step while levelling.")),
        (Tab::Macros, "Macros", tr!("Chat commands on a key.")),
    ];
    if trade_on {
        v.push((Tab::Economy, tr!("Economy"), tr!("poe.ninja prices of currency and league items.")));
        v.push((Tab::History, tr!("Price checks"), tr!("Every price check you made, with its estimate.")));
    }
    v
}

/// A mouse action: an outlined pill with no fill, in the text font (keys are filled caps in the mono font), so
/// "Click the tray icon" never reads as a key's name.
fn mouse(text: &str) -> Div {
    div().w_full().flex().child(
        div()
            .max_w(px(CLICK_W))
            .px(px(8.))
            .py(px(1.))
            .rounded(px(9.))
            .border_1()
            .border_dashed()
            .border_color(rgb(theme::border_hi()))
            .font_family(if text.starts_with('◎') { theme::FONT_SYMBOL } else { theme::FONT_UI })
            .text_size(px(11.))
            .text_color(rgb(theme::muted()))
            .child(text.to_string()),
    )
}

/// A cap per key: "Ctrl+F  Ctrl+V" (two spaces) are pressed one after the other ("then"), "Ctrl+Z / Ctrl+Y" are
/// either ("or").
fn key_sequence(keys: &str) -> Div {
    let (parts, word): (Vec<&str>, &str) = if keys.contains(" / ") {
        (keys.split(" / ").collect(), tr!("or"))
    } else {
        (keys.split("  ").collect(), tr!("then"))
    };
    let mut row = div().w_full().flex().flex_wrap().items_center().gap(px(4.));
    for (i, k) in parts.into_iter().enumerate() {
        if i > 0 {
            row = row.child(div().text_size(px(10.)).text_color(rgb(theme::faint())).child(word));
        }
        row = row.child(keycap(k));
    }
    row
}

/// A key as a small key cap; a key not set is an empty dashed cap "Not set" and a "Set" link on the same line, in
/// the caps' column and size, as the Campaign page writes it (a click opens Settings).
fn keycap(key: &str) -> Div {
    if key.trim().is_empty() {
        return div()
            .flex()
            .items_center()
            .gap_x(px(6.))
            .text_size(px(11.))
            .child(
                div()
                    .flex_none()
                    .px(px(6.))
                    .py(px(1.))
                    .rounded(px(3.))
                    .border_1()
                    .border_dashed()
                    .border_color(rgb(theme::border_hi()))
                    .text_color(rgb(theme::faint()))
                    .whitespace_nowrap()
                    .child(tr!("Not set")),
            )
            .child(div().flex_none().whitespace_nowrap().text_color(rgb(theme::accent())).child(tr!("Set")));
    }
    // A long click ("Right-click an attribute passive") wraps inside its cap instead of running out of it.
    div()
        .max_w(px(132.))
        .px(px(6.))
        .py(px(1.))
        .rounded(px(3.))
        .border_1()
        .border_color(rgb(theme::border_hi()))
        .bg(rgb(theme::panel_hi()))
        .font_family(theme::FONT_MONO)
        .text_size(px(11.))
        .text_color(rgb(theme::text()))
        .child(key.to_string())
}

/// A group's small heading: muted capitals over a line (only links are coloured).
fn group_head(name: &str, first: bool) -> Div {
    div()
        .pt(px(if first { 0. } else { 8. }))
        .pb(px(2.))
        .border_b_1()
        .border_color(rgb(theme::border()))
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(theme::muted()))
        .child(name.to_uppercase())
}

/// One row: the key in a fixed column (`w` wide), then the name and what it does.
fn key_row(key: Div, w: f32, name: Option<&str>, text: &str) -> Div {
    // A column: a cap keeps its own width, and a long click name (full width) wraps inside it instead of running
    // into the text.
    div()
        .flex()
        .items_start()
        .gap(px(10.))
        .py(px(3.))
        .child(div().w(px(w)).flex_none().flex().flex_col().items_start().child(key))
        .child(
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
    pub(crate) fn open_hotkey_settings(&mut self, cx: &mut Context<Self>) {
        self.tab = Tab::Settings;
        self.pages.settings_section = Some(crate::ui::settings::section::HOTKEYS);
        self.pages.settings_scroll.scroll_to_top_of_item(crate::ui::settings::section::HOTKEYS);
        cx.notify();
    }

    pub(crate) fn help_page(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let s = self.state.read(cx);
        let hotkeys = s.config.hotkeys.clone();
        let esc_on = s.config.window.esc_menu;
        let trade_on = s.config.trade.enabled;
        let dir = s.config_path().parent().map(|p| p.display().to_string()).unwrap_or_default();
        // The folder as Windows writes it short (%APPDATA%\pover): the full path is long and personal.
        let short_dir = ["APPDATA", "LOCALAPPDATA", "USERPROFILE"]
            .iter()
            .find_map(|v| {
                let base = std::env::var(v).ok().filter(|b| !b.is_empty())?;
                dir.strip_prefix(&base).map(|rest| format!("%{v}%{rest}"))
            })
            .unwrap_or_else(|| dir.clone());

        let keys = panel()
            .child(div().flex().items_center().child(div().flex_1().child(section_title(tr!("Hotkeys")))).child(link(
                "help-settings",
                tr!("Change them in Settings"),
                cx.listener(|this, _, _, cx| this.open_hotkey_settings(cx)),
            )))
            // Under a small heading per group. A key (or "Not set") opens Settings at the hotkeys, to change it.
            .children(hotkey_rows().iter().enumerate().flat_map(|(k, (group, name, key, text))| {
                let first = k == 0 || hotkey_rows()[k - 1].0 != *group;
                let cap = div()
                    .id(("help-key", k))
                    .cursor_pointer()
                    .hover(|d| d.opacity(0.8))
                    .child(keycap(key(&hotkeys)))
                    .tooltip(crate::ui::widgets::tip(vec![tr!("Click to change it in Settings").into()]))
                    .on_click(cx.listener(|this, _, _, cx| this.open_hotkey_settings(cx)));
                let head = first.then(|| group_head(group, k == 0));
                // Right-aligned in its column: a short key ("F6") sits next to its title, not far left of it.
                head.into_iter().chain(std::iter::once(key_row(
                    div().w(px(KEY_W)).flex().justify_end().child(cap),
                    KEY_W,
                    Some(*name),
                    text,
                )))
            }))
            .child(div().text_size(px(11.)).text_color(rgb(theme::muted())).child(tr!(
                "Hotkeys work only while the game is in front, so they never get in the way elsewhere. Each press does one thing, as GGG's rules ask."
            )));

        // The problems players hit most, and what fixes them: what Help is for when something is stuck.
        let fixes: [(&str, &str); 4] = [
            (
                tr!("A hotkey does nothing"),
                tr!(
                    "Hotkeys work only while the game is in front. If the game runs as administrator, run Pover as administrator too: Windows keeps the keys from it otherwise. A key another program already uses shows as taken in Settings."
                ),
            ),
            (
                tr!("The price check or the item info shows nothing"),
                tr!(
                    "Pover presses the game's own Ctrl+Alt+C (copy the item with its full text) for you: keep that key bound in the game, and point at the item when you press the hotkey. Programs that watch every key (a chat app's shortcuts) see that Ctrl+Alt+C too: give their shortcut another key."
                ),
            ),
            (
                tr!("The guide doesn't follow you"),
                tr!(
                    "Pover follows the game's Client.txt log. If Settings says it is still looking for it, press Detect there or paste the file's path."
                ),
            ),
            (
                tr!("A price check finds no listings"),
                tr!(
                    "Check the league in Settings. The trade site limits how often searches run: Pover waits and says so, rather than search again."
                ),
            ),
        ];
        let troubleshoot = panel()
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(div().flex_1().child(section_title(tr!("Something not working?"))))
                    .child(link(
                        "help-fix-settings",
                        tr!("Open Settings"),
                        cx.listener(|this, _, _, cx| {
                            this.tab = crate::ui::main_window::Tab::Settings;
                            cx.notify();
                        }),
                    )),
            )
            // Across the page's width, two fixes per row.
            .child(div().flex().flex_wrap().gap_x(px(16.)).children(fixes.into_iter().map(|(problem, fix)| {
                div()
                    .w(gpui::relative(0.48))
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .py(px(3.))
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(theme::text()))
                            .child(problem),
                    )
                    .child(div().text_size(px(12.)).text_color(rgb(theme::muted())).child(fix))
            })));

        let rows = other_keys(esc_on);
        let other = panel().child(section_title(tr!("Other keys and clicks"))).children(
            rows.iter().enumerate().flat_map(|(k, (group, input, text))| {
                let first = k == 0 || rows[k - 1].0 != *group;
                let key = match input {
                    Input::Keys(keys) => key_sequence(keys),
                    Input::Mouse(m) => mouse(m),
                };
                first
                    .then(|| group_head(group, k == 0))
                    .into_iter()
                    .chain(std::iter::once(key_row(key, CLICK_W, None, text)))
            }),
        );

        // What each page is for; a name opens its page.
        // First on the page, in two columns: what Pover has, for a new player.
        // Read down each column, in the sidebar's order.
        let all_pages = pages(trade_on);
        let half = all_pages.len().div_ceil(2);
        let mut page_cols = vec![Vec::new(), Vec::new()];
        for (i, (tab, name, text)) in all_pages.into_iter().enumerate() {
            page_cols[usize::from(i >= half)].push(key_row(
                // The sidebar's glyph beside the name, so the list maps onto the sidebar.
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        div()
                            .w(px(14.))
                            .flex()
                            .justify_center()
                            .font_family(theme::FONT_SYMBOL)
                            .text_size(px(12.))
                            .text_color(rgb(theme::faint()))
                            .child(tab.glyph()),
                    )
                    .child(link(
                        ("help-page", i),
                        name,
                        cx.listener(move |this, _, _, cx| {
                            this.tab = tab;
                            cx.notify();
                        }),
                    )),
                KEY_W,
                None,
                text,
            ));
        }
        let page_list = panel().child(section_title(tr!("Pages · click one to open it"))).child(
            div().flex().gap(px(12.)).children(
                page_cols
                    .into_iter()
                    .map(|col| div().flex_1().min_w(px(0.)).flex().flex_col().gap_y(px(2.)).children(col)),
            ),
        );

        let links = [
            ("help-repo", tr!("Pover on GitHub"), REPO.to_string()),
            ("help-news", tr!("What's new in each version"), RELEASES_PAGE.to_string()),
            ("help-issue", tr!("Report a problem"), format!("{REPO}/issues")),
            ("help-trade", tr!("Trade site"), "https://www.pathofexile.com/trade2".to_string()),
            ("help-ninja", tr!("poe.ninja prices"), "https://poe.ninja/poe2/economy".to_string()),
            ("help-db", "PoE2DB", "https://poe2db.tw/us/".to_string()),
        ];
        let (open_dir, copy_dir) = (dir.clone(), dir.clone());
        let links = panel()
            .child(section_title(tr!("Links")))
            // Three columns across the page's foot, under both columns of keys.
            .child(div().flex().flex_wrap().gap_y(px(6.)).children(links.into_iter().map(|(id, label, url)| {
                div()
                    .w_1_3()
                    .child(link(id, format!("{label} ↗"), move |_, _, _| open_external(&url)).text_size(px(13.)))
            })))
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
                    .child(button("help-dir", tr!("Open folder"), move |_, _, _| open_external(&open_dir)))
                    .child(button(
                        "help-dir-copy",
                        tr!("Copy path"),
                        cx.listener(move |this, _, _, cx| {
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(copy_dir.clone()));
                            this.toast(tr!("Folder path copied"), theme::good(), cx);
                        }),
                    )),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .gap(px(6.))
                    .text_size(px(12.))
                    .child(div().flex_none().text_color(rgb(theme::faint())).child(tr!("Folder:")))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .font_family(theme::FONT_MONO)
                            .text_color(rgb(theme::muted()))
                            .child(short_dir),
                    ),
            );

        // A jump row under the title that stays put while the page scrolls: the body's children in order are the
        // pages (0), the two key columns (1), the fixes (2) and the links (3).
        let jumps = [
            (tr!("Pages"), 0usize),
            (tr!("Hotkeys"), 1),
            (tr!("Other keys and clicks"), 1),
            (tr!("Something not working?"), 2),
            (tr!("Links"), 3),
        ];
        let jump_row = div().flex().items_center().gap(px(12.)).children(jumps.into_iter().enumerate().map(
            |(n, (label, item))| {
                link(
                    ("help-jump", n),
                    label,
                    cx.listener(move |this, _, _, cx| {
                        if item == 3 {
                            this.pages.help_scroll.scroll_to_bottom();
                        } else {
                            this.pages.help_scroll.scroll_to_top_of_item(item);
                        }
                        cx.notify();
                    }),
                )
                .text_size(px(12.))
            },
        ));
        let header = div()
            .flex()
            .items_baseline()
            .gap(px(16.))
            .px(px(10.))
            .pt(px(10.))
            .pb(px(6.))
            .border_b_1()
            .border_color(rgb(theme::border_hi()))
            // The version is in the title bar already.
            .child(div().text_size(px(15.)).font_weight(FontWeight::BOLD).child(tr!("Help")))
            .child(div().text_size(px(11.)).text_color(rgb(theme::faint())).child(tr!("Jump to")))
            .child(jump_row);

        let body = div()
            .id("help-page")
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .track_scroll(&self.pages.help_scroll)
            .p(px(10.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(page_list)
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(8.))
                    // The hotkeys on the left; the other keys and clicks on the right.
                    .child(div().flex_1().min_w(px(0.)).flex().flex_col().gap(px(8.)).child(keys))
                    .child(div().w(px(440.)).flex_none().flex().flex_col().gap(px(8.)).child(other)),
            )
            // The fixes and the links across the whole width, so no column ends far above the other.
            .child(troubleshoot)
            .child(links);
        // Text scrolling up fades out under the header's line instead of showing half a line.
        div().size_full().flex().flex_col().child(header).child(
            div().flex_1().min_h(px(0.)).relative().flex().flex_col().child(body).child(
                div().absolute().left_0().right_0().top_0().h(px(14.)).bg(gpui::linear_gradient(
                    180.,
                    gpui::linear_color_stop(rgb(theme::bg()), 0.),
                    gpui::linear_color_stop(gpui::rgba(theme::with_alpha(theme::bg(), 0.0)), 1.),
                )),
            ),
        )
    }
}
