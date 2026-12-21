//! Stash prices: a tag with the poe.ninja price on each slot of the special stash tab picked (a click-through
//! window over the stash's side of the game), and the strip over the game where the tab is picked. With the
//! Remnant window read from the screen, the same window draws each reward line's price beside it instead.

use gpui::prelude::FluentBuilder;
use gpui::{
    Context, Div, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, Subscription, Window, div, px, rgb, rgba,
};
use pover_core::remnant::RewardLine;
use pover_core::stash_tabs::{self, Options, StashTabs, TABS};
use pover_core::tr;

use crate::overlay::{self, Slot};
use crate::state::Pover;
use crate::theme;

/// How many of the most valuable slots stand out.
const BEST: usize = 3;

/// The tags over the stash.
pub struct StashLayer {
    slot: Slot,
    state: Entity<Pover>,
    _observe: Subscription,
}

impl StashLayer {
    pub fn new(slot: Slot, state: Entity<Pover>, cx: &mut Context<Self>) -> Self {
        let observe = cx.observe(&state, |_, _, cx| cx.notify());
        Self { slot, state, _observe: observe }
    }
}

/// How a tag stands out: the most valuable in gold, cheap ones (under one exalted orb) dimmed, the rest plain.
#[derive(Clone, Copy, PartialEq)]
enum Weight {
    Best,
    Plain,
    Cheap,
}

/// One price, at the bottom right of its stash box (where Exile-UI puts it). The most valuable are gold; their rank
/// (1 to 3) sits in the box's top-left corner ([`rank_badge`]), so it takes no room from the price.
fn tag(text: String, unit: &'static str, font: f32, weight: Weight) -> Div {
    let best = weight == Weight::Best;
    let color = match weight {
        Weight::Best => theme::gold(),
        Weight::Plain => theme::text(),
        // Grey, but a step lighter than other grey text: it sits over bright item pictures.
        Weight::Cheap => theme::mix(theme::muted(), theme::text(), 0.35),
    };
    div()
        .flex()
        .items_center()
        .gap(px(2.))
        .px(px(2.))
        .rounded(px(3.))
        .border_1()
        // Two looks only: gold for the most valuable, one neutral border for every other tag (cheap ones are told
        // by their grey text). Opaque, so the game under it doesn't tint some borders and not others.
        .border_color(rgb(if best { theme::gold() } else { theme::border_hi() }))
        // Cheap tags on the darkest, most opaque chip: their grey text must hold over bright currency pictures.
        .bg(rgba(match weight {
            Weight::Best => 0x3c2c0cee,
            Weight::Plain => 0x0e0c0af0,
            Weight::Cheap => 0x080706f4,
        }))
        .text_size(px(font))
        .line_height(px(font * 1.25))
        .font_weight(FontWeight::BOLD)
        .text_color(rgb(color))
        .child(
            div().flex().items_baseline().gap(px(2.)).child(text).child(
                // The unit as large as the number: gold on the most valuable tags only (gold means "top 3"); on the
                // others "div" bold and bright, "ex" grey, so 1.6 div and 16 ex don't read alike at a glance.
                div()
                    .font_weight(if unit == "div" { FontWeight::BOLD } else { FontWeight::NORMAL })
                    .text_color(rgb(if best {
                        0xe8c77a
                    } else if unit == "div" {
                        theme::text()
                    } else {
                        theme::muted()
                    }))
                    .child(unit),
            ),
        )
}

/// The rank of one of the most valuable (1 to 3), in its box's top-left corner: 1,088 div and 1.8 div don't read
/// alike, and the price keeps the box's whole width.
fn rank_badge(rank: usize, font: f32) -> Div {
    div()
        .absolute()
        .top(px(1.))
        .left(px(1.))
        .px(px(3.))
        .rounded(px(2.))
        .bg(rgb(theme::gold()))
        .text_color(rgb(0x1a1408))
        .text_size(px(font))
        .line_height(px(font * 1.15))
        .font_weight(FontWeight::BOLD)
        .child(format!("{rank}"))
}

impl Render for StashLayer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = self.state.read(cx);
        let Some(shown) = &s.stash else {
            return overlay::fit(&self.slot, div().size(px(1.)));
        };
        // Physical pixels of the game to this window's pixels.
        let k = 1.0 / window.scale_factor();
        if let Some(lines) = &shown.remnant {
            return overlay::fit(&self.slot, remnant_tags(lines, shown.client.h, k, s));
        }
        let tabs = StashTabs::get();
        let id = tabs.valid_tab(&s.config.stash.tab);
        let Some(tab) = tabs.tab(id) else {
            return overlay::fit(&self.slot, div().size(px(1.)));
        };
        let c = &s.config.stash;
        let opts = Options { in_folder: c.folders.iter().any(|f| f == id), offset_x: c.offset_x, offset_y: c.offset_y };
        let h = shown.client.h;
        let (slots, _) = tabs.layout(tab, h, opts);
        let exalted = s.market.rates.as_ref().map(|r| r.exalted);
        let mut root = div().relative().w(px(stash_tabs::stash_width(h) as f32 * k)).h(px(h as f32 * k));
        let priced: Vec<_> = slots
            .into_iter()
            .filter_map(|slot| {
                let v = s.market.divine_value(&slot.ninja_id)?;
                stash_tabs::passes_min(v, exalted, c.min).then_some((slot, v))
            })
            .collect();
        let values: Vec<(String, f64)> = priced.iter().map(|(slot, v)| (slot.ninja_id.clone(), *v)).collect();
        let best = stash_tabs::best_ids(&values, BEST);
        // Small enough to leave the item's picture readable, large enough to read while holding the key; and
        // inside its own slot: the font that fits the widest tag ("1.1k div"), down to 8 px, for every tag of the
        // tab, so no tag is drawn smaller than its neighbours.
        let wide = |text: &str, unit: &str, font: f32| {
            // Bahnschrift's widths, in ems: digits a little over half, points, commas and the "i" narrow.
            let em = |c: char| match c {
                '.' | ',' | 'i' | 'l' => 0.27,
                '0'..='9' | '<' => 0.56,
                _ => 0.52,
            };
            text.chars().chain(unit.chars()).map(em).sum::<f32>() * font + 8.
        };
        let tags: Vec<_> = priced
            .into_iter()
            .map(|(slot, v)| {
                let (text, unit) = stash_tabs::price_tag(v, exalted);
                (slot, v, text, unit)
            })
            // The unit's own orb needs no "1 ex" on it.
            .filter(|(slot, _, text, unit)| {
                !(text == "1.0" && matches!((slot.ninja_id.as_str(), *unit), ("exalted", "ex") | ("divine", "div")))
            })
            .collect();
        let font = tags
            .iter()
            .map(|(slot, _, text, unit)| {
                let size = slot.size as f32 * k;
                // A step larger than before: the values must hold over the essence tab's bright pictures.
                let mut font = (size * 0.32).clamp(10., 14.);
                while font > 8. && wide(text, unit, font) > size {
                    font -= 0.5;
                }
                font
            })
            .fold(14f32, f32::min);
        for (slot, v, text, unit) in tags {
            let size = slot.size as f32 * k;
            // A screenshot of the bench has no game under it: a faint outline shows the slot each tag belongs to
            // (only slots with a tag: an outline without one would read as a price missing).
            #[cfg(debug_assertions)]
            if crate::bench::capturing() {
                root = root.child(
                    div()
                        .absolute()
                        .left(px((slot.x as f32 * k).round()))
                        .top(px((slot.y as f32 * k).round()))
                        .size(px(size.round()))
                        .rounded(px(2.))
                        .border_1()
                        .border_color(rgba(0xffffff1c)),
                );
            }
            let rank = best.iter().position(|id| *id == slot.ninja_id).map(|i| i + 1);
            root = root.child(
                div()
                    .absolute()
                    // On whole pixels, so every tag's border is drawn as crisply as the next.
                    .left(px((slot.x as f32 * k).round()))
                    .top(px((slot.y as f32 * k).round()))
                    .w(px(size.round()))
                    .h(px(size.round()))
                    .flex()
                    .items_end()
                    .justify_end()
                    .children(rank.map(|r| rank_badge(r, (size * 0.3).clamp(9., 13.) * 0.85)))
                    .child(tag(text, unit, font, weight(rank.is_some(), v, exalted))),
            );
        }
        overlay::fit(&self.slot, root)
    }
}

/// A price beside each reward line of the Remnant window: the line's quantity times the poe.ninja price, the most
/// valuable in gold, and a dash for a reward poe.ninja has no price for.
fn remnant_tags(lines: &[RewardLine], h: i32, k: f32, s: &Pover) -> Div {
    let exalted = s.market.rates.as_ref().map(|r| r.exalted);
    let totals: Vec<Option<f64>> =
        lines.iter().map(|l| s.market.divine_by_name(&l.name).map(|v| v * l.qty as f64)).collect();
    let best = totals.iter().flatten().copied().fold(0.0, f64::max);
    // One column just past the longest line, so the prices line up.
    let column = lines.iter().map(|l| l.right).fold(0.0, f32::max) + h as f32 * 0.014;
    let mut root = div().relative().w(px((column + h as f32 * 0.25) * k)).h(px(h as f32 * k));
    for (line, total) in lines.iter().zip(totals) {
        let font = (line.height * 0.8 * k).clamp(10., 14.);
        let height = font * 1.25 + 2.;
        let tag = match total {
            Some(v) => {
                let (text, unit) = stash_tabs::price_tag(v, exalted);
                tag(text, unit, font, weight(v > 0.0 && v >= best, v, exalted))
            }
            None => div()
                .px(px(3.))
                .text_size(px(font))
                .line_height(px(font * 1.25))
                .text_color(rgb(theme::faint()))
                .child(tr!("no price")),
        };
        root = root.child(
            div().absolute().left(px(column * k)).top(px(line.mid_y * k - height / 2.)).h(px(height)).child(tag),
        );
    }
    root
}

/// A tag's weight: gold for the most valuable, dimmed under one exalted orb.
fn weight(best: bool, divine: f64, exalted: Option<f64>) -> Weight {
    if best {
        Weight::Best
    } else if exalted.is_some_and(|ex| divine * ex < 1.0) {
        Weight::Cheap
    } else {
        Weight::Plain
    }
}

/// The strip over the game: the tab shown, and whether it sits in a stash folder.
pub struct StashStrip {
    slot: Slot,
    state: Entity<Pover>,
    /// The rarer tabs (Ritual, Breach…) shown in the row, after More.
    more: bool,
    _observe: Subscription,
}

impl StashStrip {
    pub fn new(slot: Slot, state: Entity<Pover>, cx: &mut Context<Self>) -> Self {
        let observe = cx.observe(&state, |_, _, cx| cx.notify());
        Self { slot, state, more: false, _observe: observe }
    }
}

/// Tabs most players use, always in the strip; the others wait behind More.
const COMMON_TABS: usize = 8;

/// A switch in the strip: a small on/off track before its name, as the switches in Pover's settings.
fn strip_toggle(id: (&'static str, usize), label: impl Into<gpui::SharedString>, on: bool) -> gpui::Stateful<Div> {
    let track = div()
        .w(px(22.))
        .h(px(12.))
        .flex_none()
        .flex()
        .items_center()
        .px(px(2.))
        .rounded_full()
        .bg(rgb(if on { theme::accent() } else { theme::raised() }))
        .border_1()
        .border_color(rgb(if on { theme::accent() } else { theme::border_hi() }))
        .when(on, |d| d.justify_end())
        .child(div().size(px(7.)).rounded_full().bg(rgb(if on { theme::accent_ink() } else { theme::muted() })));
    div()
        .id(id)
        .h(px(24.))
        .px(px(8.))
        .flex()
        .items_center()
        .gap(px(6.))
        .rounded(px(4.))
        .cursor_pointer()
        .text_size(px(12.))
        .text_color(rgb(theme::text()))
        .hover(|d| d.bg(rgb(theme::panel_hi())))
        .child(track)
        .child(label.into())
}

fn strip_button(id: (&'static str, usize), label: impl Into<gpui::SharedString>, on: bool) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .h(px(24.))
        .px(px(8.))
        .flex()
        .items_center()
        .rounded(px(4.))
        .cursor_pointer()
        .text_size(px(12.))
        .when(on, |d| d.bg(rgba(theme::with_alpha(theme::accent(), 0.18))).text_color(rgb(theme::accent_hi())))
        .when(!on, |d| d.text_color(rgb(theme::text())).hover(|d| d.bg(rgb(theme::panel_hi()))))
        .child(label.into())
}

impl Render for StashStrip {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = self.state.read(cx);
        let Some(shown) = &s.stash else {
            return overlay::fit(&self.slot, div().size(px(1.)));
        };
        if shown.remnant.is_some() {
            return overlay::fit(&self.slot, remnant_strip(s));
        }
        let tabs = StashTabs::get();
        let current = tabs.valid_tab(&s.config.stash.tab).to_string();
        let in_folder = s.config.stash.folders.contains(&current);
        let kinds = tabs.tab(&current).map(|t| t.types.clone()).unwrap_or_default();
        let status = prices_status(s, &kinds, tr!("No poe.ninja prices for this tab"));
        let league = s.market.tables_league.clone();
        let mut row = div().flex().flex_wrap().items_center().gap(px(2.)).child(strip_label(tr!("STASH PRICES")));
        // The rarer tabs show after More when it's open, or when one of them is the tab shown.
        let current_rare = TABS.iter().position(|(id, _)| *id == current).is_some_and(|i| i >= COMMON_TABS);
        for (i, (id, _)) in TABS.iter().enumerate() {
            if i == COMMON_TABS {
                let rare = TABS.len() - COMMON_TABS;
                let label = if self.more { tr!("Fewer ‹").to_string() } else { tr!("More ({}) ›", rare) };
                // The tabs behind More, by name, under the pointer: no click to find the Abyss tab.
                let hidden: Vec<gpui::SharedString> =
                    TABS[COMMON_TABS..].iter().map(|(id, _)| stash_tabs::tab_label(id).into()).collect();
                row = row.child(
                    strip_button(("stash-more", 0), label, false)
                        .text_color(rgb(theme::muted()))
                        .when(!self.more, |d| d.tooltip(crate::ui::widgets::tip(vec![hidden.join(" · ").into()])))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.more = !this.more;
                            cx.notify();
                        })),
                );
            }
            if i >= COMMON_TABS && !self.more && !(current_rare && *id == current) {
                continue;
            }
            let state = self.state.clone();
            row = row.child(
                strip_button(("stash-tab", i), stash_tabs::tab_label(id), *id == current)
                    .on_click(move |_, _, cx| state.update(cx, |s, cx| s.stash_pick_tab(id, cx))),
            );
        }
        // Nothing is read from the screen: what the tabs are for, after them.
        row = row.child(
            div()
                .pl(px(6.))
                .text_size(px(11.))
                .text_color(rgb(theme::muted()))
                .child(tr!("← pick the tab you have open")),
        );
        // A switch: the game draws a tab in a folder lower.
        let state = self.state.clone();
        let folder = strip_toggle(("stash-folder", 0), tr!("In a folder"), in_folder)
            .on_click(move |_, _, cx| state.update(cx, |s, cx| s.stash_toggle_folder(cx)));
        // Cheap tags hidden, or not (Settings has the exact amount).
        let min = s.config.stash.min;
        let state = self.state.clone();
        // A switch as the folder's: on, the amount Settings has.
        let cheap_label = if min > 0.0 {
            tr!("Hide under {} ex", pover_core::trade::format_number(min))
        } else {
            tr!("Hide under 1 ex").to_string()
        };
        let cheap = strip_toggle(("stash-min", 0), cheap_label, min > 0.0)
            .on_click(move |_, _, cx| state.update(cx, |s, cx| s.stash_toggle_min(cx)));
        // The rate the tags were worked out with, so "203 ex" and "1.8 div" can be weighed.
        let rate = s.market.rates.as_ref().map(|r| r.exalted).filter(|ex| *ex > 0.0);
        let price_key = s.config.hotkeys.price_check.trim().to_string();
        // Groups apart, with a rule between them: the switches, the tags' key, what a tag is, the rate and league.
        let rule = || div().flex_none().w(px(1.)).h(px(16.)).bg(rgb(theme::faint()));
        let bottom = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(6.))
            .child(folder)
            .child(cheap)
            .children(status.map(|(t, color)| div().text_size(px(11.)).text_color(rgb(color)).child(t)))
            .child(div().flex_1())
            // What the tags' looks mean, each shown as it looks, in a group of its own.
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(8.))
                    .py(px(2.))
                    .rounded(px(4.))
                    .bg(rgb(theme::panel_hi()))
                    .child(key_chip(rank_badge(1, 10.).relative().top_0().left_0(), tr!("most valuable")))
                    .child(rule())
                    .child(key_chip(tag("0.40".into(), "ex", 10., Weight::Cheap), tr!("under 1 ex"))),
            )
            .child(rule())
            // Neutral: gold is the most valuable tags' colour only. In the strip's own font (the code font read as
            // stray debug text).
            .children(rate.map(|ex| {
                div()
                    .flex_none()
                    .text_size(px(11.5))
                    .text_color(rgb(theme::muted()))
                    .child(format!("1 div = {} ex", pover_core::trade::format_amount(ex.round())))
            }))
            // What a tag is and the league the prices are from: read once, so behind an ⓘ (the strip stays short
            // over the game).
            .child({
                let what = if price_key.is_empty() {
                    tr!("Each tag is the price of one item.").to_string()
                } else {
                    tr!("Each tag is the price of one item: {} prices a whole stack.", price_key)
                };
                let mut lines: Vec<gpui::SharedString> = vec![what.into()];
                if !league.is_empty() {
                    lines.push(tr!("League: {}", league).into());
                }
                div()
                    .id("stash-info")
                    .flex_none()
                    .pr(px(4.))
                    .font_family(theme::FONT_SYMBOL)
                    .text_size(px(13.))
                    .text_color(rgb(theme::muted()))
                    .hover(|d| d.text_color(rgb(theme::text())))
                    .tooltip(crate::ui::widgets::tip(lines))
                    .child("ⓘ")
            });
        overlay::fit(&self.slot, strip_frame().child(row).child(bottom))
    }
}

/// One entry of the strip's key: a tag as it looks, and what it means.
fn key_chip(sample: Div, meaning: &'static str) -> Div {
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap(px(4.))
        .child(sample)
        .child(div().text_size(px(11.5)).text_color(rgb(theme::text())).child(meaning))
}

fn strip_frame() -> Div {
    div()
        .max_w(px(1100.))
        .p(px(4.))
        .flex()
        .flex_col()
        .gap(px(4.))
        .rounded(px(6.))
        .border_1()
        .border_color(rgb(theme::border_hi()))
        .bg(rgba(theme::with_alpha(theme::panel(), 0.96)))
        .font_family(theme::FONT_UI)
}

fn strip_label(text: &'static str) -> Div {
    div().px(px(6.)).text_size(px(11.)).text_color(rgb(theme::muted())).font_weight(FontWeight::SEMIBOLD).child(text)
}

/// Loading, poe.ninja's error, or no prices for these categories.
fn prices_status(s: &Pover, kinds: &[String], none: &'static str) -> Option<(String, u32)> {
    let loading = kinds.iter().any(|k| s.market.tables_loading.contains(k));
    let loaded = kinds.iter().any(|k| s.market.tables.contains_key(k));
    if loading {
        Some((tr!("Loading poe.ninja prices…").to_string(), theme::warn()))
    } else if let Some(e) = &s.market.ninja_error {
        Some((tr!("poe.ninja: {}", e), theme::danger()))
    } else if !loaded {
        Some((none.to_string(), theme::muted()))
    } else {
        None
    }
}

/// The strip over the Remnant window's prices: what they are, the league, and the prices' state.
fn remnant_strip(s: &Pover) -> Div {
    let kinds: Vec<String> = pover_core::remnant::categories().into_iter().map(str::to_string).collect();
    let status = prices_status(s, &kinds, tr!("No poe.ninja prices for these rewards"));
    let league = s.market.tables_league.clone();
    let row = div()
        .flex()
        .items_center()
        .gap(px(8.))
        .pr(px(6.))
        .h(px(24.))
        .child(strip_label(tr!("REMNANT PRICES")))
        .child(
            div()
                .text_size(px(12.))
                .text_color(rgb(theme::text()))
                .child(tr!("each line: its quantity × the poe.ninja price")),
        )
        .when(!league.is_empty(), |d| d.child(div().text_size(px(11.)).text_color(rgb(theme::muted())).child(league)))
        .children(status.map(|(t, color)| div().text_size(px(11.)).text_color(rgb(color)).child(t)));
    strip_frame().child(row)
}
