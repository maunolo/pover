//! Stash prices: a tag with the poe.ninja price on each slot of the special stash tab picked (a click-through
//! window over the stash's side of the game), and the strip over the game where the tab is picked.

use gpui::prelude::FluentBuilder;
use gpui::{
    Context, Div, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, Subscription, Window, div, px, rgb, rgba,
};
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

/// One price, at the bottom right of its stash box (where Exile-UI puts it).
fn tag(text: String, unit: &'static str, font: f32, best: bool) -> Div {
    let color = if best { theme::GOLD } else { theme::TEXT };
    div()
        .flex()
        .items_baseline()
        .gap(px(1.))
        .px(px(2.))
        .rounded(px(3.))
        .border_1()
        .border_color(rgba(theme::with_alpha(if best { theme::GOLD } else { theme::ACCENT_DIM }, 0.8)))
        .bg(rgba(if best { 0x3c2c0cee } else { 0x0e0c0ae0 }))
        .text_size(px(font))
        .line_height(px(font * 1.25))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(color))
        .child(text)
        .child(
            div().text_size(px(font * 0.85)).font_weight(FontWeight::NORMAL).text_color(rgb(theme::MUTED)).child(unit),
        )
}

impl Render for StashLayer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = self.state.read(cx);
        let Some(shown) = s.stash else {
            return overlay::fit(&self.slot, div().size(px(1.)));
        };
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
        let priced: Vec<_> = slots
            .into_iter()
            .filter_map(|slot| {
                let v = s.market.divine_value(&slot.ninja_id)?;
                stash_tabs::passes_min(v, exalted, c.min).then_some((slot, v))
            })
            .collect();
        let values: Vec<(String, f64)> = priced.iter().map(|(slot, v)| (slot.ninja_id.clone(), *v)).collect();
        let best = stash_tabs::best_ids(&values, BEST);
        // Physical pixels of the game to this window's pixels.
        let k = 1.0 / window.scale_factor();
        let mut root = div().relative().w(px(stash_tabs::stash_width(h) as f32 * k)).h(px(h as f32 * k));
        for (slot, v) in priced {
            let (text, unit) = stash_tabs::price_tag(v, exalted);
            let size = slot.size as f32 * k;
            // Small enough to leave the item's picture readable.
            let font = (size * 0.27).clamp(8., 12.);
            root = root.child(
                div()
                    .absolute()
                    .left(px(slot.x as f32 * k))
                    .top(px(slot.y as f32 * k))
                    .w(px(size))
                    .h(px(size))
                    .flex()
                    .items_end()
                    .justify_end()
                    .child(tag(text, unit, font, best.contains(&slot.ninja_id))),
            );
        }
        overlay::fit(&self.slot, root)
    }
}

/// The strip over the game: the tab shown, and whether it sits in a stash folder.
pub struct StashStrip {
    slot: Slot,
    state: Entity<Pover>,
    _observe: Subscription,
}

impl StashStrip {
    pub fn new(slot: Slot, state: Entity<Pover>, cx: &mut Context<Self>) -> Self {
        let observe = cx.observe(&state, |_, _, cx| cx.notify());
        Self { slot, state, _observe: observe }
    }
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
        .when(on, |d| d.bg(rgba(theme::with_alpha(theme::ACCENT, 0.18))).text_color(rgb(theme::ACCENT_HI)))
        .when(!on, |d| d.text_color(rgb(theme::TEXT)).hover(|d| d.bg(rgb(theme::PANEL_HI))))
        .child(label.into())
}

impl Render for StashStrip {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = self.state.read(cx);
        if s.stash.is_none() {
            return overlay::fit(&self.slot, div().size(px(1.)));
        }
        let tabs = StashTabs::get();
        let current = tabs.valid_tab(&s.config.stash.tab).to_string();
        let in_folder = s.config.stash.folders.contains(&current);
        let kinds = tabs.tab(&current).map(|t| t.types.clone()).unwrap_or_default();
        let loading = kinds.iter().any(|k| s.market.tables_loading.contains(k));
        let loaded = kinds.iter().any(|k| s.market.tables.contains_key(k));
        let status = if loading {
            Some((tr!("Loading poe.ninja prices…").to_string(), theme::WARN))
        } else if let Some(e) = &s.market.ninja_error {
            Some((tr!("poe.ninja: {}", e), theme::DANGER))
        } else if !loaded {
            Some((tr!("No poe.ninja prices for this tab").to_string(), theme::MUTED))
        } else {
            None
        };
        let league = s.market.tables_league.clone();
        let mut row = div().flex().flex_wrap().items_center().gap(px(2.)).child(
            div()
                .px(px(6.))
                .text_size(px(11.))
                .text_color(rgb(theme::MUTED))
                .font_weight(FontWeight::SEMIBOLD)
                .child(tr!("STASH PRICES")),
        );
        for (i, (id, _)) in TABS.iter().enumerate() {
            let state = self.state.clone();
            row = row.child(
                strip_button(("stash-tab", i), stash_tabs::tab_label(id), *id == current)
                    .on_click(move |_, _, cx| state.update(cx, |s, cx| s.stash_pick_tab(id, cx))),
            );
        }
        let state = self.state.clone();
        let folder = strip_button(("stash-folder", 0), tr!("In a folder"), in_folder)
            .border_1()
            .border_color(rgb(theme::BORDER_HI))
            .on_click(move |_, _, cx| state.update(cx, |s, cx| s.stash_toggle_folder(cx)));
        let bottom = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(6.))
            .child(folder)
            .when(!league.is_empty(), |d| d.child(div().text_size(px(11.)).text_color(rgb(theme::FAINT)).child(league)))
            .children(status.map(|(t, color)| div().text_size(px(11.)).text_color(rgb(color)).child(t)));
        let content = div()
            .max_w(px(1100.))
            .p(px(4.))
            .flex()
            .flex_col()
            .gap(px(4.))
            .rounded(px(6.))
            .border_1()
            .border_color(rgb(theme::BORDER_HI))
            .bg(rgba(theme::with_alpha(theme::PANEL, 0.96)))
            .font_family(theme::FONT_UI)
            .child(row)
            .child(bottom);
        overlay::fit(&self.slot, content)
    }
}
