//! Price check overlay: the item laid out like the game's tooltip, where a click picks the lines to search for
//! (no typing needed), and under it the estimate and the cheapest listings on the official trade site. The listing
//! under the mouse shows whole in a window of its own beside it ([`PriceSide`]). Items sold in bulk show the best
//! exchange offers instead.

use std::collections::HashMap;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, AppContext, ClickEvent, Context, Div, ElementId, Entity, Focusable, FontWeight, HighlightStyle,
    InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Render, ScrollWheelEvent, SharedString, Stateful,
    StatefulInteractiveElement, Styled, StyledImage, StyledText, Subscription, Window, WindowControlArea, div, px, rgb,
    rgba,
};
use pover_core::augment;
use pover_core::i18n::{self, Lang};
use pover_core::item::{ModKind, ParsedItem};
use pover_core::item_lang::{self, PtDicts};
use pover_core::ninja::{self, value_parts};
use pover_core::price_log::money_parts;
use pover_core::score::{LineScore, line_score};
use pover_core::tr;
use pover_core::trade::{
    Confidence, Filter, FilterGroup, LineType, ListedLine, ListedWithin, Listing, ListingStatus, PricedIn, Section,
    SellerStatus, Target, age_label, age_text, currency_short, format_number,
};

use crate::images::Picture;
use crate::market::{AugmentEdit, BoundUndo, BuildPick, Market, Phase, PriceCheck};
use crate::overlay::{self, Slot};
use crate::state::{Pover, now_ms};
use crate::theme;
use crate::ui::item::rarity_color;
use crate::ui::text_input::{InputEvent, TextInput};
use crate::ui::widgets::{OnClick, button, chip, choice, icon_button, link, primary_button};
use crate::win32::focus;
use crate::win32::window::{self as native, open_external};

const WIDTH: f32 = 500.;
/// The listing beside it.
const SIDE_WIDTH: f32 = 440.;
/// Left gutter (tier marks) and the min / max boxes of a line.
const GUTTER: f32 = 30.;
const BOX: f32 = 46.;
/// The score column ("1.7/10").
const SCORE: f32 = 40.;

pub struct PricePopup {
    slot: Slot,
    state: Entity<Pover>,
    /// The min or max box a number is typed in (line, max), and its input.
    typing: Option<(usize, bool, Entity<TextInput>)>,
    typing_subs: Vec<Subscription>,
    /// The kind of augment the socket list shows ("Rune"), all when None.
    aug_kind: Option<String>,
    /// The augment list's filter: the input while typing in it, and the text typed (kept until the list closes).
    aug_input: Option<Entity<TextInput>>,
    aug_subs: Vec<Subscription>,
    aug_query: String,
    _observe: Subscription,
}

impl PricePopup {
    pub fn new(slot: Slot, state: Entity<Pover>, cx: &mut Context<Self>) -> Self {
        let observe = cx.observe(&state, |this, state, cx| {
            // The check closed or changed item while typing.
            if this.typing.is_some() && state.read(cx).price.as_ref().is_none_or(|p| p.query.is_none()) {
                this.stop_typing(false, cx);
            }
            // The augment list closed: its filter goes with it.
            let list_open =
                state.read(cx).price.as_ref().and_then(|p| p.augments.as_ref()).is_some_and(|a| a.open.is_some());
            if !list_open && (this.aug_input.is_some() || !this.aug_query.is_empty()) {
                this.stop_aug_filter(cx);
                this.aug_query.clear();
            }
            cx.notify()
        });
        Self {
            slot,
            state,
            typing: None,
            typing_subs: Vec::new(),
            aug_kind: None,
            aug_input: None,
            aug_subs: Vec::new(),
            aug_query: String::new(),
            _observe: observe,
        }
    }

    /// A click on the augment list's filter: the window takes the keyboard while the player types. Enter, ESC or
    /// clicking elsewhere gives it back to the game (ESC also clears the text).
    fn start_aug_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_typing(true, cx);
        if self.aug_input.is_some() {
            return;
        }
        let hwnd = self.slot.hwnd();
        native::set_activatable(hwnd, true);
        if !focus::set_foreground(hwnd) {
            log::warn!("price check: could not take the keyboard to filter the augments");
            native::set_activatable(hwnd, false);
            return;
        }
        self.state.update(cx, |s, _| s.game.typing_in = hwnd);
        let text = self.aug_query.clone();
        let input = cx.new(|cx| TextInput::new(cx, tr!("Type to filter: name or effect"), text).small());
        window.focus(&input.focus_handle(cx));
        self.aug_subs = vec![
            cx.subscribe(&input, |this, input, ev: &InputEvent, cx| match ev {
                InputEvent::Changed => {
                    this.aug_query = input.read(cx).text().to_string();
                    cx.notify();
                }
                InputEvent::Submit => this.stop_aug_filter(cx),
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                if !window.is_window_active() {
                    this.stop_aug_filter(cx);
                }
            }),
        ];
        self.aug_input = Some(input);
        cx.notify();
    }

    fn stop_aug_filter(&mut self, cx: &mut Context<Self>) {
        if self.aug_input.take().is_none() {
            return;
        }
        self.aug_subs.clear();
        let hwnd = self.slot.hwnd();
        native::set_activatable(hwnd, false);
        let game = self.state.update(cx, |s, _| {
            s.game.typing_in = 0;
            s.game.hwnd
        });
        if focus::foreground_hwnd() == hwnd {
            focus::set_foreground(game);
        }
        cx.notify();
    }

    /// A double click on a min or max box: the window takes the keyboard for a moment, to type the number.
    /// Enter (or clicking elsewhere) keeps it, ESC leaves the box as it was; the game gets the keyboard back.
    fn start_typing(&mut self, i: usize, max: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_typing(true, cx);
        self.stop_aug_filter(cx);
        let Some(f) = self.state.read(cx).price.as_ref().and_then(|p| p.query.as_ref()).and_then(|q| q.filters.get(i))
        else {
            return;
        };
        let text = if max { f.max } else { f.min }.or(f.value).map(format_number).unwrap_or_default();
        let hwnd = self.slot.hwnd();
        native::set_activatable(hwnd, true);
        if !focus::set_foreground(hwnd) {
            // Windows refused: the keys would go to the game.
            log::warn!("price check: could not take the keyboard to type a number");
            native::set_activatable(hwnd, false);
            return;
        }
        self.state.update(cx, |s, _| s.game.typing_in = hwnd);
        let input = cx.new(|cx| TextInput::new(cx, "", text).small());
        input.update(cx, |i, cx| i.select_everything(cx));
        window.focus(&input.focus_handle(cx));
        self.typing_subs = vec![
            cx.subscribe(&input, |this, _, ev: &InputEvent, cx| {
                if let InputEvent::Submit = ev {
                    this.stop_typing(true, cx);
                }
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                if !window.is_window_active() {
                    this.stop_typing(true, cx);
                }
            }),
        ];
        self.typing = Some((i, max, input));
        cx.notify();
    }

    /// Ends typing: keeps the number (`apply`, when it reads as one; empty clears the bound) or not.
    fn stop_typing(&mut self, apply: bool, cx: &mut Context<Self>) {
        let Some((i, max, input)) = self.typing.take() else { return };
        self.typing_subs.clear();
        let text = input.read(cx).text().trim().replace(',', ".");
        let value = if text.is_empty() { Some(None) } else { text.parse::<f64>().ok().map(Some) };
        let hwnd = self.slot.hwnd();
        native::set_activatable(hwnd, false);
        let game = self.state.update(cx, |s, cx| {
            s.game.typing_in = 0;
            if let Some(v) = value.filter(|_| apply) {
                s.price_edit(cx, |p| {
                    if let Some(f) = p.query.as_mut().and_then(|q| q.filters.get_mut(i)) {
                        if max {
                            f.max = v;
                        } else {
                            f.min = v;
                        }
                        f.enabled = true;
                    }
                });
            }
            s.game.hwnd
        });
        // The game gets the keyboard back (unless the player clicked another window).
        if focus::foreground_hwnd() == hwnd {
            focus::set_foreground(game);
        }
        cx.notify();
    }
}

type TypeBound = Rc<dyn Fn(usize, bool, &mut Window, &mut App)>;

/// The pictures of the currencies a check's prices are in, by their trade site ids.
#[derive(Default)]
struct Coins(HashMap<String, (String, Option<PathBuf>)>);

impl Coins {
    /// The usual currencies, and those of the open check's prices.
    fn of_check(s: &mut Pover, cx: &mut Context<Pover>) -> Self {
        let mut ids: Vec<String> = ["exalted", "divine", "chaos"].map(String::from).to_vec();
        if let Some(p) = &s.price {
            ids.extend(p.listings.iter().filter_map(|l| Some(l.price.as_ref()?.currency.clone())));
            ids.extend(p.offers.iter().flat_map(|r| r.offers.iter().map(|o| o.pay_currency.clone())));
        }
        ids.sort();
        ids.dedup();
        let Some(data) = s.market.data.clone() else { return Self::default() };
        let named: Vec<(String, String)> = ids
            .into_iter()
            .filter_map(|id| data.exchange.iter().find(|e| e.id == id).map(|e| (id, e.text.clone())))
            .collect();
        let wanted: Vec<Picture> = named.iter().map(|(_, n)| Picture::Currency(n.clone())).collect();
        let files = s.small_pictures(&wanted, cx);
        Self(named.into_iter().zip(wanted).map(|((id, n), pic)| (id, (n, files.get(&pic).cloned()))).collect())
    }

    /// The currency's picture, or its short name ("ex") while there is none.
    fn icon(&self, id: &str, size: f32) -> AnyElement {
        let short = SharedString::from(currency_short(id).to_string());
        match self.0.get(id).and_then(|(_, f)| f.clone()) {
            Some(f) => gpui::img(f)
                .size(px(size))
                .flex_none()
                .object_fit(gpui::ObjectFit::Contain)
                .with_fallback(move || div().child(short.clone()).into_any_element())
                .into_any_element(),
            None => div().child(short).into_any_element(),
        }
    }

    /// An amount and its currency's picture, in the text style around it.
    fn money(&self, amount: impl Into<SharedString>, id: &str, size: f32) -> Div {
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px((size / 5.).round()))
            .child(amount.into())
            .child(self.icon(id, size))
    }

    /// The currency's name, for a tooltip: none for the ones every price is in.
    fn rare_name(&self, id: &str) -> Option<String> {
        let (name, _) = self.0.get(id).filter(|_| !matches!(id, "exalted" | "divine" | "chaos"))?;
        Some(name.clone())
    }
}

/// What the item's lines need besides the check.
struct LineCtx {
    st: Entity<Pover>,
    /// A Portuguese game client: the item's lines are shown as it writes them.
    game: Option<Arc<PtDicts>>,
    /// Starts typing a number in a min or max box (line, max).
    type_bound: TypeBound,
    /// The box a number is typed in, with its input.
    typing: Option<(usize, bool, AnyElement)>,
    /// Under the item: the lines the build picked, or how to connect Path of Building.
    build_note: Option<AnyElement>,
    /// The "Use my build" chip for the Filters row, and how to connect Path of Building, when asked.
    pob_chip: Option<AnyElement>,
    pob_panel: Option<AnyElement>,
    /// The kind of augment the socket list shows, and how to pick another.
    aug_kind: Option<String>,
    set_aug_kind: Rc<dyn Fn(Option<String>, &mut App)>,
    /// The augment list's filter: its input while typing, the text typed, and how to start typing.
    aug_filter: Option<AnyElement>,
    aug_query: String,
    start_aug_filter: Rc<dyn Fn(&mut Window, &mut App)>,
    /// The Vaal and Fracturing Orbs' pictures, for the corrupted and fractured filters (once on disk).
    vaal_pic: Option<PathBuf>,
    fracture_pic: Option<PathBuf>,
    coins: Coins,
    /// The DPS and defences are searched at 20% quality: their lines say so in a tag.
    at_quality20: bool,
}

/// Click handler that changes the open check (the Search button runs it again).
fn edit(state: &Entity<Pover>, f: impl Fn(&mut PriceCheck) + 'static) -> OnClick {
    let state = state.clone();
    Box::new(move |_, _, cx| state.update(cx, |s, cx| s.price_edit(cx, |p| f(p))))
}

/// Click handler that changes the check and searches at once (options without filters to adjust).
fn edit_and_search(state: &Entity<Pover>, f: impl Fn(&mut PriceCheck) + 'static) -> OnClick {
    let state = state.clone();
    Box::new(move |_, _, cx| {
        state.update(cx, |s, cx| {
            s.price_edit(cx, |p| f(p));
            s.price_search(cx);
        })
    })
}

fn act(state: &Entity<Pover>, f: impl Fn(&mut Pover, &mut Context<Pover>) + 'static) -> OnClick {
    let state = state.clone();
    Box::new(move |_, _, cx| state.update(cx, |s, cx| f(s, cx)))
}

/// Changes line `i` of the open check. The click stays on this element (the line under it does not toggle).
fn edit_line(state: &Entity<Pover>, i: usize, f: impl Fn(&mut Filter) + 'static) -> OnClick {
    let state = state.clone();
    Box::new(move |_, _, cx| {
        cx.stop_propagation();
        state.update(cx, |s, cx| {
            s.price_edit(cx, |p| {
                if let Some(filter) = p.query.as_mut().and_then(|q| q.filters.get_mut(i)) {
                    f(filter);
                }
            })
        })
    })
}

/// A small outlined button for rows of many (each bulk offer's Whisper): it doesn't outweigh the price beside it.
fn small_button(id: impl Into<gpui::ElementId>, label: &'static str, on_click: OnClick) -> Stateful<Div> {
    div()
        .id(id)
        .h(px(20.))
        .px(px(7.))
        .flex()
        .items_center()
        .rounded(px(3.))
        .border_1()
        .border_color(rgb(theme::accent_dim()))
        .text_size(px(10.5))
        .text_color(rgb(theme::accent()))
        .cursor_pointer()
        .hover(|d| d.bg(rgba(theme::with_alpha(theme::accent(), 0.14))))
        .child(label)
        .on_click(on_click)
}

/// Whisper button: one click, one chat message (the row under it does not expand).
fn whisper(state: &Entity<Pover>, text: String) -> OnClick {
    let state = state.clone();
    Box::new(move |_, _, cx| {
        cx.stop_propagation();
        state.update(cx, |s, _| s.price_whisper(&text));
    })
}

fn status_color(status: SellerStatus) -> u32 {
    match status {
        SellerStatus::Online => theme::good(),
        SellerStatus::Afk => theme::warn(),
        SellerStatus::Offline => theme::faint(),
    }
}

fn dot(color: u32) -> Div {
    div().flex_none().size(px(6.)).rounded_full().bg(rgb(color))
}

/// A seller's dot: filled when online, a ring when away, so the two differ by shape too, not only by colour.
fn status_dot(status: SellerStatus) -> Div {
    match status {
        SellerStatus::Afk => div().flex_none().size(px(7.)).rounded_full().border_1().border_color(rgb(theme::warn())),
        s => dot(status_color(s)),
    }
}

fn small(text: impl Into<SharedString>, color: u32) -> Div {
    small_row(color).child(text.into())
}

/// A box in the same style, for a price or pieces side by side.
fn small_row(color: u32) -> Div {
    div().text_size(px(11.)).text_color(rgb(color))
}

/// The option after `current` in `all`, back to the first after the last.
fn next<T: Copy + PartialEq>(all: &[T], current: T) -> T {
    let i = all.iter().position(|x| *x == current).unwrap_or(0);
    all[(i + 1) % all.len()]
}

fn category_label(category: &str) -> String {
    let last = category.rsplit('.').next().unwrap_or(category);
    let name = match last {
        "onesword" => tr!("one-hand sword"),
        "twosword" => tr!("two-hand sword"),
        "oneaxe" => tr!("one-hand axe"),
        "twoaxe" => tr!("two-hand axe"),
        "onemace" => tr!("one-hand mace"),
        "twomace" => tr!("two-hand mace"),
        "warstaff" => tr!("quarterstaff"),
        "chest" => tr!("body armour"),
        "activegem" => tr!("skill gem"),
        "supportgem" => tr!("support gem"),
        "dagger" => tr!("dagger"),
        "spear" => tr!("spear"),
        "crossbow" => tr!("crossbow"),
        "bow" => tr!("bow"),
        "wand" => tr!("wand"),
        "sceptre" => tr!("sceptre"),
        "talisman" => tr!("talisman"),
        "staff" => tr!("staff"),
        "helmet" => tr!("helmet"),
        "gloves" => tr!("gloves"),
        "boots" => tr!("boots"),
        "quiver" => tr!("quiver"),
        "shield" => tr!("shield"),
        "focus" => tr!("focus"),
        "buckler" => tr!("buckler"),
        "amulet" => tr!("amulet"),
        "belt" => tr!("belt"),
        "ring" => tr!("ring"),
        "jewel" => tr!("jewel"),
        "waystone" => tr!("waystone"),
        "tablet" => tr!("tablet"),
        "relic" => tr!("relic"),
        other => other,
    };
    tr!("Any {}", name)
}

/// An item state the search can ask for ("Mirrored").
fn toggle_label(label: &'static str) -> &'static str {
    match label {
        "Mirrored" => tr!("Mirrored"),
        "Sanctified" => tr!("Sanctified"),
        "Desecrated" => tr!("Desecrated"),
        "Crafted" => tr!("Crafted"),
        other => other,
    }
}

/// The special state of a modifier line ("fractured").
fn state_label(state: &'static str) -> &'static str {
    match state {
        "fractured" => tr!("fractured"),
        "desecrated" => tr!("desecrated"),
        "crafted" => tr!("crafted"),
        other => other,
    }
}

/// What a modifier already counts in ("in defences").
fn covered_label(by: &'static str) -> String {
    match by {
        "defences" => tr!("in defences").to_string(),
        "speed" => tr!("in speed").to_string(),
        "crit" => tr!("in crit").to_string(),
        other => tr!("in {}", other),
    }
}

/// "PRICE CHECK", the league, Pin and close. Dragging the bar moves the window.
fn top_bar(p: &PriceCheck, st: &Entity<Pover>) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .h(px(22.))
                .flex()
                .items_center()
                .gap(px(8.))
                .window_control_area(WindowControlArea::Drag)
                .child(
                    div()
                        .text_size(px(11.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(theme::faint()))
                        .child(tr!("PRICE CHECK")),
                )
                // Neutral: a fixed blue read as an accent that ignored the theme (Ember, Twilight).
                .child(chip(p.league.clone(), theme::muted()).text_size(px(10.))),
        )
        .child(
            div()
                .id("pc-pin")
                .px(px(6.))
                .h(px(20.))
                .flex()
                .items_center()
                .rounded(px(3.))
                .cursor_pointer()
                .text_size(px(11.))
                .border_1()
                .border_color(rgb(if p.locked { theme::accent_dim() } else { theme::border() }))
                .text_color(rgb(if p.locked { theme::accent() } else { theme::muted() }))
                .hover(|d| d.bg(rgb(theme::panel_hi())))
                .child(if p.locked { tr!("Pinned") } else { tr!("Pin") })
                .on_click(act(st, |s, cx| {
                    if let Some(p) = &mut s.price {
                        p.locked = !p.locked;
                    }
                    cx.notify();
                })),
        )
        .child(icon_button(
            "pc-close",
            "✕",
            act(st, |s, cx| {
                s.close_price();
                cx.notify();
            }),
        ))
}

/// How many items the copied stack holds, when more than one.
fn stack_size(item: &ParsedItem) -> Option<u32> {
    item.property("Stack Size")
        .or_else(|| item.property("Tamanho da Pilha"))
        .and_then(|v| v.split('/').next())
        .and_then(|n| n.trim().replace([',', '.'], "").parse::<u32>().ok())
        .filter(|n| *n > 1)
}

/// The unique's name a click on the item's name searches again (an unidentified one only when its base has one).
fn unique_name(p: &PriceCheck) -> Option<String> {
    if p.item.rarity != "Unique" {
        return None;
    }
    let q = p.query.as_ref()?;
    if p.item.unidentified {
        return (q.unique_choices.len() == 1).then(|| q.unique_choices[0].clone());
    }
    Some(p.item.name.clone())
}

/// The item's name and base, centered like the game's tooltip, with its states; a stack says how many it holds.
/// A search's name is a switch: a click searches the item's base (any rare bow → Snakewood Shortbows; a unique →
/// any item on its base) or back, and a "same base" tag says when the search is the base's.
fn head(p: &PriceCheck, game: Option<&PtDicts>, st: &Entity<Pover>) -> AnyElement {
    let item = &p.item;
    let stack = stack_size(item).map(|n| format!(" × {n}")).unwrap_or_default();
    let color = rarity_color(&item.rarity);
    // A Portuguese client: the names it shows (a rare's own name was never translated).
    let named = |en: &str| game.and_then(|d| d.pt_name(en)).unwrap_or(en).to_string();
    let mut states: Vec<Div> = Vec::new();
    if item.corrupted {
        states.push(chip(tr!("Corrupted"), theme::danger()));
    }
    if item.unidentified {
        states.push(chip(tr!("Unidentified"), theme::warn()));
    }
    if item.mirrored {
        states.push(chip(tr!("Mirrored"), theme::info()));
    }
    if item.sanctified {
        states.push(chip(tr!("Sanctified"), theme::gold()));
    }
    if let Some(by) = &item.forged {
        states.push(chip(tr!("Forged by the {}", by), theme::gold()));
    }
    let unique = unique_name(p);
    let switch = p.query.as_ref().filter(|q| q.can_switch_base(unique.as_deref()));
    let same_base = switch.is_some_and(|q| q.searches_base());
    let has_base = !item.base.is_empty() && item.base != item.name;
    // On a Portuguese client, the English base under it: the listings and the trade site use it.
    let en_base = game.filter(|_| has_base).and_then(|d| d.pt_name(&item.base)).map(|_| item.base.clone());
    let tag = || same_base.then(|| chip(tr!("same base"), theme::accent()).text_size(px(10.)).flex_none());
    let base_line = has_base.then(|| {
        div()
            .max_w_full()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(6.))
            .child(
                div()
                    .min_w(px(0.))
                    .truncate()
                    .text_size(px(12.))
                    .text_color(rgba(theme::with_alpha(color, 0.85)))
                    .child(SharedString::from(named(&item.base))),
            )
            .children(tag())
    });
    let en_line = en_base.map(|en| div().text_size(px(10.5)).text_color(rgb(theme::faint())).child(en));
    let mut block = div()
        .id("pc-head")
        .flex()
        .flex_col()
        .items_center()
        .px(px(8.))
        .py(px(2.))
        .rounded(px(4.))
        .child(
            div()
                .max_w_full()
                .flex()
                .items_center()
                .justify_center()
                .gap(px(6.))
                .child(
                    div()
                        .min_w(px(0.))
                        .truncate()
                        .text_size(px(15.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(color))
                        .child(SharedString::from(format!("{}{stack}", named(&item.name)))),
                )
                // A one-line name (magic, normal) carries the tag itself.
                .when(!has_base, |d| d.children(tag())),
        )
        .children(base_line)
        .children(en_line);
    if let Some(q) = switch {
        let now: SharedString = if q.name.is_some() {
            tr!("Searching this unique by name.").into()
        } else if same_base {
            tr!("Searching this base only.").into()
        } else {
            tr!("Searching: {}", q.category.as_deref().map(category_label).unwrap_or_default()).into()
        };
        let then: SharedString = if q.name.is_some() {
            tr!("Click: any item on this base").into()
        } else if unique.is_some() {
            tr!("Click: this unique again").into()
        } else if same_base {
            tr!("Click: {}", q.category.as_deref().map(category_label).unwrap_or_default().to_lowercase()).into()
        } else {
            tr!("Click: this base only").into()
        };
        let unique = unique.clone();
        block = block
            .cursor_pointer()
            .hover(|d| d.bg(rgb(theme::panel_hi())))
            .tooltip(crate::ui::widgets::tip(vec![now, then]))
            .on_click(edit(st, move |p| {
                if let Some(q) = &mut p.query {
                    q.switch_base(unique.as_deref());
                }
            }));
    }
    div()
        .flex()
        .flex_col()
        .items_center()
        .pb(px(6.))
        .border_b_1()
        .border_color(rgb(theme::border()))
        .child(block)
        .when(!states.is_empty(), |d| {
            d.child(
                div()
                    .mt(px(4.))
                    .flex()
                    .flex_wrap()
                    .justify_center()
                    .gap(px(6.))
                    .children(states.into_iter().map(|c| c.text_size(px(10.)))),
            )
        })
        .into_any_element()
}

/// Under the item: Path of Building weighing the lines, or the lines it picked.
fn build_note(p: &PriceCheck, st: &Entity<Pover>) -> Option<Div> {
    let note =
        |text: &'static str, color: u32| Some(div().py(px(3.)).flex().justify_center().child(small(text, color)));
    match p.build_pick {
        BuildPick::Asking => note(tr!("Path of Building is weighing the lines for your build…"), theme::muted()),
        BuildPick::Picked => note(tr!("⚔ Started with the lines your build uses (Path of Building)"), theme::accent()),
        BuildPick::Ready => Some(
            div().py(px(3.)).flex().justify_center().child(
                link(
                    "pc-build-lines",
                    tr!("⚔ Search with the lines your build uses (Path of Building)"),
                    act(st, |s, cx| s.price_build_lines(cx)),
                )
                .text_size(px(11.)),
            ),
        ),
        BuildPick::Usual => None,
    }
}

/// Rare and magic equipment, no build set, the setting on: a small "Use my build" chip in the Filters row (not a
/// line between the item and its listings), with how to connect Path of Building folded under the row until asked.
fn pob_hint(p: &PriceCheck, s: &Pover, st: &Entity<Pover>) -> Option<(AnyElement, Option<AnyElement>)> {
    let fits = s.config.trade.build_lines
        && p.query.is_some()
        && p.build_pick == BuildPick::Usual
        && matches!(p.item.rarity.as_str(), "Rare" | "Magic")
        && pover_core::pob::is_equipment(&p.item.item_class);
    // Closed once, it stays closed (Settings → Price check still has the switch).
    if !fits || s.config.pob.build.is_some() || !s.config.trade.pob_hint {
        return None;
    }
    let open = p.pob_help;
    let flip = st.clone();
    // The toolbar's neutral chip look: an accent outline there means "set to other than the default", and this
    // chip changes nothing until its help is open.
    let chip = div()
        .id("pc-pob-help")
        .h(px(24.))
        .px(px(7.))
        .flex()
        .flex_none()
        .items_center()
        .rounded(px(4.))
        .border_1()
        .border_color(rgb(if open { theme::accent_dim() } else { theme::border() }))
        .bg(if open { rgba(theme::with_alpha(theme::accent(), 0.12)) } else { rgb(theme::panel()) })
        .text_size(px(11.))
        .text_color(rgb(if open { theme::accent_hi() } else { theme::muted() }))
        .cursor_pointer()
        .hover(|d| d.border_color(rgb(theme::border_hi())).text_color(rgb(theme::text())))
        .child(tr!("⚔ Use my build"))
        .tooltip(crate::ui::widgets::tip(vec![
            tr!("Path of Building can start this check with the lines your build uses.").into(),
        ]))
        .on_click(move |_, _, cx| {
            // The chip sits in the Filters row: a click here doesn't also open the filters.
            cx.stop_propagation();
            flip.update(cx, |s, cx| {
                if let Some(p) = &mut s.price {
                    p.pob_help = !p.pob_help;
                }
                cx.notify();
            })
        })
        .into_any_element();
    if !open {
        return Some((chip, None));
    }
    let to_page = st.clone();
    let page = button("pc-pob-page", tr!("Open the Build page"), move |_, _, cx| {
        if let Some(main) = to_page.read(cx).windows.main {
            let _ = main.update(cx, |w, _, cx| {
                w.tab = crate::ui::main_window::Tab::Build;
                cx.notify();
            });
        }
        to_page.update(cx, |s, cx| s.show_main(true, cx));
    });
    let close = {
        let st = st.clone();
        link("pc-pob-close", tr!("Don't show again"), move |_, _, cx| {
            st.update(cx, |s, cx| {
                s.config.trade.pob_hint = false;
                s.config_changed(cx);
            })
        })
        .text_size(px(11.))
        .text_color(rgb(theme::muted()))
    };
    let panel = div()
        .p(px(8.))
        .flex()
        .flex_col()
        .gap(px(6.))
        .rounded(px(5.))
        .border_1()
        .border_color(rgb(theme::border()))
        .bg(rgb(theme::panel()))
        .child(small(tr!("Path of Building can start this check with the lines your build uses."), theme::muted()))
        .child(crate::ui::build::pob_steps(s, false))
        .child(div().flex().items_center().gap(px(8.)).child(page).child(div().flex_1()).child(close));
    Some((chip, Some(panel.into_any_element())))
}

/// "Loading…" or the error with a retry; "Searching…" too unless the estimate panel says it.
fn phase_line(p: &PriceCheck, st: &Entity<Pover>, searching: bool) -> Option<Div> {
    let line = match &p.phase {
        Phase::Waiting => small(tr!("Loading the trade site's data…"), theme::muted()),
        Phase::Searching if searching => small(tr!("Searching {}…", p.league), theme::muted()),
        Phase::Private => small(
            tr!(
                "{} is a private league: the trade site searches it only for its members, logged in, so the search opens in your browser. Pick the lines first; the browser search uses every line you pick.",
                p.league
            ),
            theme::muted(),
        )
        .w_full(),
        Phase::Failed(err) => div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(div().flex_1().text_size(px(12.)).text_color(rgb(theme::danger())).child(err.clone()))
            // Refused by the rate limit: the browser can still run the search.
            .when_some(p.trade_page().filter(|_| p.bulk.is_none()), |d, url| {
                d.child(link("pc-err-site", tr!("Open on the trade site ↗"), move |_, _, _| open_external(&url)))
            })
            .child(button(
                "pc-retry",
                tr!("Retry"),
                act(st, |s, cx| {
                    if s.market.data.is_none() {
                        if let Some(p) = &mut s.price {
                            p.phase = Phase::Waiting;
                        }
                        s.ensure_trade_data(true, cx);
                    } else {
                        s.price_search(cx);
                    }
                }),
            )),
        _ => return None,
    };
    Some(line)
}

// ---------------------------------------------------------------- the item's lines

/// A property or requirement line ("Item Level: 81"), not a modifier.
fn is_property(f: &Filter) -> bool {
    matches!(f.section, Section::Stats | Section::Item)
}

/// Text color of a modifier line: (selected, not selected).
fn mod_colors(f: &Filter) -> (u32, u32) {
    match f.group {
        // Totals and open affixes: information, not actions, so plain text (the accent means "clickable").
        FilterGroup::Pseudo => (theme::text(), theme::muted()),
        FilterGroup::Crafted => (0xc3ccff, 0x8f99c9),
        FilterGroup::Rune | FilterGroup::Enchant => (0x9fd3e6, 0x78a4b3),
        FilterGroup::Fractured => (0xdcc48e, 0xa39370),
        FilterGroup::Desecrated => (0xb9a5f7, 0x8a7bc0),
        _ => (0x8ea8ff, 0x6f7fc2),
    }
}

/// Parts in parentheses: roll ranges ("8(1-19)") and damage ranges ("166.9 (35-138)").
fn parenthesized(line: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(open) = line[from..].find('(').map(|i| from + i) {
        let Some(close) = line[open..].find(')').map(|i| open + i + 1) else { break };
        out.push(open..close);
        from = close;
    }
    out
}

/// One line of text: ranges faint; for properties, the value (after "Label: ") in `value_color`.
fn line_text(line: &str, value_from: Option<usize>, value_color: u32) -> StyledText {
    let style = |color: u32| HighlightStyle { color: Some(rgb(color).into()), ..Default::default() };
    let value_part = |start: usize, end: usize, out: &mut Vec<(Range<usize>, HighlightStyle)>| {
        if let Some(v) = value_from {
            let start = start.max(v);
            if start < end {
                out.push((start..end, style(value_color)));
            }
        }
    };
    let mut highlights: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
    let mut cursor = 0;
    for r in parenthesized(line) {
        value_part(cursor, r.start, &mut highlights);
        cursor = r.end;
        highlights.push((r, style(theme::faint())));
    }
    value_part(cursor, line.len(), &mut highlights);
    StyledText::new(SharedString::from(line.to_string())).with_highlights(highlights)
}

fn tag(text: impl Into<SharedString>, color: u32) -> Div {
    chip(text, color).flex_none().px(px(4.)).py(px(0.)).text_size(px(9.5))
}

/// A min or max box. On a selected line: the mouse wheel moves the bound, a click sets it to the item's value or
/// clears it. On other lines it shows on hover, and a click (or the wheel) selects the line.
fn bound_box(i: usize, max: bool, f: &Filter, lc: &mut LineCtx) -> AnyElement {
    if let Some((_, _, input)) = lc.typing.take_if(|(ti, tm, _)| *ti == i && *tm == max) {
        return div().w(px(BOX)).flex_none().child(input).into_any_element();
    }
    let value = if max { f.max } else { f.min };
    let on = f.enabled;
    let wheel = lc.st.clone();
    let click = lc.st.clone();
    let type_bound = lc.type_bound.clone();
    // No bound: a dim dash (the column header says min or max), so an empty box never reads as a value.
    let text = value.map(format_number).unwrap_or_else(|| "–".to_string());
    // A DPS line shows its damage range ("Physical Damage: 43-80") but searches the DPS: its bounds say "dps", so
    // a minimum of 79 doesn't read as a damage roll.
    let unit = match &f.target {
        pover_core::trade::Target::Prop { field, .. } if field.ends_with("dps") && value.is_some() => Some("dps"),
        _ => None,
    };
    let cell = div()
        .id(ElementId::Name(format!("pc-{}-{i}", if max { "max" } else { "min" }).into()))
        .w(px(BOX))
        .h(px(20.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(3.))
        .border_1()
        .font_family(theme::FONT_MONO)
        .text_size(px(11.))
        .cursor_pointer()
        .child(text)
        .children(unit.map(|u| div().pt(px(2.)).text_size(px(8.)).text_color(rgb(theme::faint())).child(u)));
    let cell = if on {
        // An empty box: only its dash until the mouse is on it, so it never reads as a filled one.
        cell.border_color(if value.is_some() { rgba(theme::with_alpha(theme::border_hi(), 1.0)) } else { rgba(0) })
            .when(value.is_some(), |d| d.bg(rgb(theme::panel())))
            .text_color(rgb(if value.is_some() { theme::text() } else { theme::faint() }))
            .hover(|d| d.border_color(rgb(theme::accent_dim())))
    } else {
        cell.border_color(rgba(0))
            .text_color(rgba(0))
            .group_hover("pc-line", |d| d.border_color(rgb(theme::border())).text_color(rgb(theme::faint())))
    };
    cell.on_click(move |ev: &ClickEvent, window: &mut Window, cx: &mut App| {
        cx.stop_propagation();
        if ev.click_count() >= 2 {
            // A double click types the number: the first click is undone.
            click.update(cx, |s, cx| {
                s.price_edit(cx, |p| {
                    let undo = p.bound_undo.take().filter(|u| (u.line, u.max_box) == (i, max));
                    if let (Some(u), Some(f)) = (undo, p.query.as_mut().and_then(|q| q.filters.get_mut(i))) {
                        (f.min, f.max, f.enabled) = (u.min, u.max, u.enabled);
                    }
                })
            });
            type_bound(i, max, window, cx);
            return;
        }
        click.update(cx, |s, cx| {
            s.price_edit(cx, |p| {
                let Some(f) = p.query.as_mut().and_then(|q| q.filters.get_mut(i)) else { return };
                let undo = BoundUndo { line: i, max_box: max, min: f.min, max: f.max, enabled: f.enabled };
                if f.enabled {
                    f.flip_bound(max);
                } else {
                    f.enabled = true;
                }
                p.bound_undo = Some(undo);
            })
        });
    })
    .on_scroll_wheel(move |ev: &ScrollWheelEvent, _: &mut Window, cx: &mut App| {
        cx.stop_propagation();
        let y = ev.delta.pixel_delta(px(20.)).y;
        if y == px(0.) {
            return;
        }
        let steps = if y > px(0.) { 1.0 } else { -1.0 };
        wheel.update(cx, |s, cx| {
            s.price_edit(cx, |p| {
                if let Some(f) = p.query.as_mut().and_then(|q| q.filters.get_mut(i)) {
                    f.nudge(max, steps);
                }
            })
        });
    })
    .into_any_element()
}

/// The score of a line, colored by how much it matters.
fn score_cell(score: Option<LineScore>, modifier: bool) -> Div {
    let cell = div().w(px(SCORE)).flex_none().flex().justify_center().font_family(theme::FONT_MONO).text_size(px(11.));
    match score {
        Some(s) => {
            let color = if s.value >= 7.0 {
                theme::good()
            } else if s.value >= 4.0 {
                theme::text()
            } else {
                theme::muted()
            };
            // Out of 10, said on every score: a lone "1.7" doesn't tell its scale.
            cell.items_baseline()
                .text_color(rgb(color))
                .child(format!("{:.1}", s.value))
                .child(div().text_size(px(8.5)).text_color(rgb(theme::faint())).child("/10"))
        }
        // A modifier or a picked line without a score: counted in a DPS or speed line, or too little data.
        None if modifier => cell.text_color(rgb(theme::muted())).child("—"),
        None => cell,
    }
}

/// One line of the item: click to search for it (or drop it). `score` is Some when the item has a score column.
fn item_line(i: usize, f: &Filter, lc: &mut LineCtx, score: Option<Option<LineScore>>) -> Stateful<Div> {
    let st = &lc.st.clone();
    let on = f.enabled;
    let searchable = f.searchable();
    let prop = is_property(f);
    let (text_color, value_color) = if prop {
        match (searchable, on) {
            (false, _) => (theme::faint(), theme::muted()),
            (true, true) => (theme::text(), theme::text()),
            (true, false) => (theme::muted(), theme::text()),
        }
    } else {
        let (bright, dim) = mod_colors(f);
        (if on { bright } else { dim }, theme::text())
    };

    let mut tags: Vec<AnyElement> = Vec::new();
    if let Some(state) = f.state() {
        let color = if f.group == FilterGroup::Crafted { theme::gold() } else { mod_colors(f).0 };
        let state = state_label(state);
        if f.normal.is_some() {
            // The modifier of any type (the default), only fractured (desecrated, crafted), or only normal: a click
            // goes round.
            let (label, color) = match f.line_type {
                LineType::Any => (tr!("{} or normal ⇄", state), color),
                LineType::Only => (tr!("{} only ⇄", state), color),
                LineType::Normal => (tr!("not {} ⇄", state), theme::info()),
            };
            tags.push(
                tag(label, color)
                    .id(("pc-state", i))
                    .cursor_pointer()
                    .hover(move |d| d.bg(rgba(theme::with_alpha(color, 0.28))))
                    .on_click(edit_line(st, i, |f| {
                        f.line_type = f.line_type.next();
                        f.enabled = true;
                    }))
                    .into_any_element(),
            );
        } else {
            tags.push(tag(state, color).into_any_element());
        }
    }
    if f.for_build {
        // The Build page's mark: Path of Building says the line matters to the build.
        tags.push(tag("⚔", theme::accent()).into_any_element());
    }
    // A line counted in a total and searched no other way has no min and max: its "in pDPS" takes their column, on
    // every such line alike, instead of sitting after the text or wrapping under it as the text's length decides.
    let bounds = searchable && (f.value.is_some() || f.min.is_some() || f.max.is_some());
    let mut covered = None;
    if let Some(by) = f.covered_by {
        let t = tag(covered_label(by), theme::faint());
        // On, the min and max boxes show, so the tag goes after the text.
        if bounds && on { tags.push(t.into_any_element()) } else { covered = Some(t) }
    }
    if !searchable && !prop {
        tags.push(tag(tr!("not on the trade site"), theme::faint()).into_any_element());
    }
    // A DPS or defence line raised to 20% quality: said in a tag, so the line itself stays short.
    if lc.at_quality20 && f.quality_swap.is_some() {
        tags.push(tag(tr!("at 20% quality"), theme::info()).into_any_element());
    }
    // The item's own quality, while the search prices it at 20%: said, so "+12%" doesn't contradict the numbers.
    if lc.at_quality20 && matches!(&f.target, Target::Prop { field, .. } if *field == "quality") {
        tags.push(tag(tr!("priced at 20%"), theme::info()).into_any_element());
    }

    // A Portuguese client: each line as it writes it.
    let shown = match &lc.game {
        Some(d) => {
            let id = match &f.target {
                Target::Stat(id) => Some(id.as_str()),
                _ => None,
            };
            let pt = |l: &str| if prop { item_lang::pt_property(l) } else { d.pt_stat(l, id) };
            f.text.split('\n').map(pt).collect::<Vec<_>>().join("\n")
        }
        None => f.text.clone(),
    };
    let lines: Vec<&str> = shown.split('\n').collect();
    let last = lines.len().saturating_sub(1);
    let mut text = div().flex_1().min_w(px(0.)).py(px(1.)).flex().flex_col().justify_center();
    let mut tags = Some(tags);
    // A damage line searches its DPS: "Physical Damage: 43-80" and the "80 pDPS" its min box takes, in a tag of
    // its own, so the box reads as the DPS's and not the damage range's.
    let dps_line = matches!(f.target, Target::Prop { field, .. } if field.ends_with("dps"));
    for (n, line) in lines.into_iter().enumerate() {
        let (line, dps) = match line.rsplit_once(" · ") {
            Some((head, dps)) if dps_line && dps.ends_with("DPS") => (head, Some(dps)),
            _ => (line, None),
        };
        let value_from = if prop { line.find(": ").map(|i| i + 2) } else { None };
        let mut row_tags = if n == last { tags.take().unwrap_or_default() } else { Vec::new() };
        if let Some(dps) = dps {
            row_tags
                .insert(0, tag(dps.to_string(), if on { theme::accent() } else { theme::muted() }).into_any_element());
        }
        // The tags go under the text when both don't fit on one line.
        text = text.child(
            div()
                .w_full()
                .flex()
                .flex_wrap()
                .items_center()
                // Properties centred, as the game's tooltip has them; modifiers left, right after their tier mark,
                // so each line starts where the eye expects it.
                .when(prop, |d| d.justify_center())
                .gap(px(5.))
                .child(
                    div()
                        .min_w(px(0.))
                        .max_w_full()
                        .text_size(px(12.5))
                        .line_height(px(17.))
                        .text_color(rgb(text_color))
                        .child(line_text(line, value_from, value_color)),
                )
                .children(row_tags),
        );
    }

    let gutter = if !f.mark.is_empty() {
        f.mark.clone()
    } else if on {
        "●".into()
    } else {
        String::new()
    };
    div()
        .id(("pc-line", i))
        .group("pc-line")
        .relative()
        .flex()
        .items_center()
        .gap(px(6.))
        .min_h(px(22.))
        .pr(px(8.))
        .when(on, |d| {
            // A neutral lift and the accent bar: an accent tint would muddy the modifier colours over it (Ember).
            d.bg(rgba(theme::with_alpha(0xffffff, 0.055))).child(
                div().absolute().left_0().top(px(3.)).bottom(px(3.)).w(px(2.)).rounded(px(1.)).bg(rgb(theme::accent())),
            )
        })
        .when(searchable, |d| {
            let hover = if on { theme::with_alpha(0xffffff, 0.085) } else { theme::with_alpha(0xffffff, 0.035) };
            d.cursor_pointer().hover(move |d| d.bg(rgba(hover))).on_click(edit_line(st, i, |f| f.enabled = !f.enabled))
        })
        .child(
            div()
                .w(px(GUTTER))
                .flex_none()
                .flex()
                .justify_center()
                .font_family(theme::FONT_MONO)
                .text_size(px(9.5))
                .text_color(rgb(if on { theme::accent() } else { theme::faint() }))
                .child(gutter),
        )
        .child(text)
        .child({
            // The score and the min and max boxes. A line already counted in a DPS, speed or defence line says so
            // across all three ("in pDPS"): its score would only be a dash, and off its boxes show under the pointer.
            let modifier = matches!(
                f.section,
                Section::Prefix | Section::Suffix | Section::Modifier | Section::Implicit | Section::Enchant
            );
            let mut right = div().relative().flex_none().flex().items_center().gap(px(6.));
            if let Some(s) = score {
                right = right.child(if covered.is_some() {
                    score_cell(None, false)
                } else {
                    score_cell(s, modifier || on)
                });
            }
            right = if bounds {
                right.child(bound_box(i, false, f, lc)).child(bound_box(i, true, f, lc))
            } else {
                right.child(div().w(px(BOX * 2. + 6.)).flex_none())
            };
            right.children(covered.map(|t| {
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(t)
                    .when(bounds, |d| d.group_hover("pc-line", |d| d.opacity(0.)))
            }))
        })
}

/// Small-caps title of a tooltip section ("PREFIXES").
fn section_label(label: &str) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .px(px(10.))
        .pb(px(2.))
        .child(
            div()
                .text_size(px(9.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(theme::faint()))
                .child(label.to_uppercase()),
        )
        .child(div().flex_1().h(px(1.)).bg(rgb(theme::border())))
}

/// The item as the game's tooltip shows it, one section after another.
fn tooltip(filters: &[Filter], scores: &[Option<LineScore>], lc: &mut LineCtx) -> Stateful<Div> {
    let scored = scores.iter().any(Option::is_some);
    let mut sections: Vec<Div> = Vec::new();
    let mut i = 0;
    while i < filters.len() {
        let section = filters[i].section;
        let mut sec = div()
            .flex()
            .flex_col()
            .py(px(3.))
            .when(!sections.is_empty(), |d| d.border_t_1().border_color(rgb(theme::border())));
        // "Totals" holding only the open prefix and suffix counts is named for them.
        let open_affixes_only = section == Section::Total
            && filters[i..]
                .iter()
                .take_while(|f| f.section == section)
                .all(|f| matches!(&f.target, Target::Stat(id) if id.contains("empty")));
        let label = if open_affixes_only { tr!("Open affixes") } else { section.label() };
        if !label.is_empty() {
            sec = sec.child(section_label(label));
        }
        // Properties not searched for sit two to a row under the searched ones: a click picks one (and gives it its
        // own row, with its min and max).
        let mut quiet: Vec<usize> = Vec::new();
        while i < filters.len() && filters[i].section == section {
            let f = &filters[i];
            let typed = lc.typing.as_ref().is_some_and(|(t, _, _)| *t == i);
            if is_property(f) && !f.enabled && !typed {
                quiet.push(i);
            } else {
                sec = sec.child(item_line(i, f, lc, scored.then(|| scores.get(i).copied().flatten())));
            }
            i += 1;
        }
        for pair in quiet.chunks(2) {
            sec = sec.child(
                div()
                    .flex()
                    .px(px(GUTTER / 2.))
                    .children(pair.iter().map(|&n| quiet_cell(n, &filters[n], lc)))
                    .when(pair.len() == 1, |d| d.child(div().flex_1())),
            );
        }
        sections.push(sec);
    }
    div()
        .id("pc-tip")
        .max_h(px(500.))
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .rounded(px(5.))
        .border_1()
        .border_color(rgb(theme::border()))
        .bg(rgb(theme::card()))
        .children(sections)
        .child(div().py(px(4.)).border_t_1().border_color(rgb(theme::border())).flex().justify_center().child(small(
            if scored {
                tr!("Click a line to search for it · wheel or double-click min/max · score: worth to the price")
            } else {
                tr!("Click a line to search for it · wheel or double-click min or max to change it")
            },
            theme::muted(),
        )))
}

/// A property line not searched for, in half a row: a click searches for it.
fn quiet_cell(i: usize, f: &Filter, lc: &LineCtx) -> Stateful<Div> {
    let searchable = f.searchable();
    let shown = match &lc.game {
        Some(_) => item_lang::pt_property(&f.text),
        None => f.text.clone(),
    };
    let value_from = shown.find(": ").map(|i| i + 2);
    let (text_color, value_color) =
        if searchable { (theme::muted(), theme::text()) } else { (theme::faint(), theme::muted()) };
    div()
        .id(("pc-quiet", i))
        .flex_1()
        .min_w(px(0.))
        .min_h(px(20.))
        .px(px(4.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(3.))
        .text_size(px(12.))
        .line_height(px(16.))
        .text_color(rgb(text_color))
        .child(line_text(&shown, value_from, value_color))
        // The item's own quality while the search counts it at 20%: said beside it, so the +12% and the damage
        // above it (at 20%) don't contradict each other.
        .when(lc.at_quality20 && matches!(&f.target, Target::Prop { field, .. } if *field == "quality"), |d| {
            d.gap(px(4.)).child(
                div().text_size(px(11.)).text_color(rgb(theme::info())).child(format!("→ {}", tr!("priced at 20%"))),
            )
        })
        .when(searchable, |d| {
            d.cursor_pointer()
                .hover(|d| d.bg(rgba(theme::with_alpha(0xffffff, 0.035))).text_color(rgb(theme::text())))
                .on_click(edit_line(&lc.st, i, |f| f.enabled = true))
        })
}

// ---------------------------------------------------------------- a listed item

/// The game's colour for a fractured modifier.
const FRACTURED: u32 = 0xdcc48e;

/// Text color of a listed item's line.
fn listed_color(l: &ListedLine) -> u32 {
    match (l.origin, l.kind) {
        (Some("crafted"), _) => 0xc3ccff,
        (Some("fractured"), _) => FRACTURED,
        (_, ModKind::Desecrated) => 0xb9a5f7,
        (_, ModKind::Implicit | ModKind::Rune | ModKind::Enchant) => 0x9fd3e6,
        (_, ModKind::Unique) => 0xe5803c,
        _ => 0x8ea8ff,
    }
}

/// A listed item whole, as its tooltip shows it, beside the price check while the mouse is on its listing (or pinned
/// by a click).
fn listed_preview(l: &Listing, pinned: bool, game: Option<&PtDicts>, coins: &Coins) -> Div {
    let it = &l.item;
    // A Portuguese client: the listed item as it would show it.
    let named = |en: &str| game.and_then(|d| d.pt_name(en)).unwrap_or(en).to_string();
    let color = rarity_color(&it.rarity);
    let mut sections: Vec<Div> = Vec::new();
    let section = |rows: Vec<Div>| div().flex().flex_col().px(px(10.)).py(px(4.)).children(rows);
    let center = |text: String, color: u32| {
        div().w_full().flex().justify_center().text_size(px(12.)).text_color(rgb(color)).child(text)
    };

    // Name and base, under a label: this is a listed item, not the copied one.
    let mut title = vec![
        div()
            .w_full()
            .flex()
            .justify_center()
            .pb(px(2.))
            .text_size(px(9.5))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(if pinned { theme::accent() } else { theme::faint() }))
            .child(tr!("LISTING PREVIEW")),
    ];
    if !it.name.is_empty() {
        title.push(center(named(&it.name), color).font_weight(FontWeight::SEMIBOLD).text_size(px(13.5)));
    }
    if !it.base.is_empty() {
        title.push(center(named(&it.base), color).font_weight(FontWeight::SEMIBOLD));
    }
    if title.len() == 1 {
        title.push(center(l.name.clone(), color));
    }
    sections.push(section(title));

    // Properties, DPS and requirements.
    let mut props: Vec<Div> = it
        .properties
        .iter()
        .map(|line| {
            let line = if game.is_some() { item_lang::pt_property(line) } else { line.clone() };
            let value_from = line.find(": ").map(|i| i + 2);
            center(String::new(), theme::muted()).child(line_text(&line, value_from, theme::text()))
        })
        .collect();
    if let Some((total, phys, ele)) = it.dps {
        // The total only when it isn't one of its parts already.
        let one_part = (total - phys).abs() < 0.5 || (total - ele).abs() < 0.5;
        let mut parts = if one_part { vec![] } else { vec![format!("DPS {}", format_number(total.round()))] };
        if phys > 0.0 {
            parts.push(format!("pDPS {}", format_number(phys.round())));
        }
        if ele > 0.0 {
            parts.push(format!("eDPS {}", format_number(ele.round())));
        }
        // The trade site's numbers count the weapon at 20% quality, whatever it has: the pDPS it has now and its
        // quality first, so it compares with the player's own item, then the site's figures.
        match physical_dps(&it.properties).filter(|_| phys > 0.0) {
            Some(now) => {
                let quality = item_quality(&it.properties).unwrap_or(0);
                props.push(center(
                    tr!("pDPS {} now · quality +{}%", format_number(now.round()), quality),
                    theme::gold(),
                ));
                props.push(
                    center(tr!("At 20% quality, as the trade site counts it: {}", parts.join(" · ")), theme::muted())
                        .text_size(px(11.)),
                );
            }
            None => {
                props.push(center(parts.join(" · "), theme::gold()));
                props.push(
                    center(tr!("DPS at 20% quality, as the trade site counts it").to_string(), theme::faint())
                        .text_size(px(10.5)),
                );
            }
        }
    }
    if !it.requirements.is_empty() {
        let req = if game.is_some() { item_lang::pt_requirements(&it.requirements) } else { it.requirements.clone() };
        props.push(center(tr!("Requires: {}", req.replace(" · ", ", ")), theme::muted()));
    }
    if let Some(lv) = l.ilvl {
        props.push(center(tr!("Item Level: {}", lv), theme::muted()));
    }
    if !props.is_empty() {
        sections.push(section(props));
    }

    // Modifiers, a section per kind: augments and implicits, then the rest; prefixes and suffixes under their own
    // names when the listing says which is which, as the player's own item shows them.
    let line_row = |line: &pover_core::trade::ListedLine| {
        // Left, right after the tier in its own column, like the item's own lines: the two read the same way.
        div()
            .flex()
            .items_start()
            .gap(px(5.))
            .child(
                div()
                    .w(px(GUTTER))
                    .flex_none()
                    .flex()
                    .justify_center()
                    .font_family(theme::FONT_MONO)
                    .text_size(px(10.))
                    .line_height(px(16.))
                    .text_color(rgb(theme::muted()))
                    .child(line.tier.clone().unwrap_or_default()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .flex_col()
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .text_color(rgb(listed_color(line)))
                    .children(line.text.split('\n').enumerate().map(|(n, t)| {
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(5.))
                            // Long ones go on to the next line: nothing of a listing is cut.
                            .child(
                                div()
                                    .min_w(px(0.))
                                    .max_w_full()
                                    .child(game.map_or_else(|| t.to_string(), |d| d.pt_stat(t, None))),
                            )
                            .when(n == 0, |d| d.children(line.origin.map(|o| tag(o, listed_color(line)))))
                    })),
            )
    };
    let augment =
        |l: &pover_core::trade::ListedLine| matches!(l.kind, ModKind::Enchant | ModKind::Rune | ModKind::Implicit);
    let tier_kind = |l: &pover_core::trade::ListedLine| l.tier.as_deref().and_then(|t| t.chars().next());
    let mut lines = it.lines.iter().peekable();
    while let Some(head) = lines.peek().copied() {
        let first = augment(head);
        let group: Vec<_> = std::iter::from_fn(|| lines.next_if(|l| augment(l) == first)).collect();
        let affixed = !first && group.iter().any(|l| matches!(tier_kind(l), Some('P' | 'S')));
        let mut sec = div().flex().flex_col().py(px(4.));
        if affixed {
            for (letter, label) in [(Some('P'), tr!("Prefixes")), (Some('S'), tr!("Suffixes"))] {
                let these: Vec<_> = group.iter().filter(|l| tier_kind(l) == letter).collect();
                if !these.is_empty() {
                    sec = sec.child(section_label(label).pt(px(3.))).children(these.into_iter().map(|l| line_row(l)));
                }
            }
            sec = sec.children(group.iter().filter(|l| !matches!(tier_kind(l), Some('P' | 'S'))).map(|l| line_row(l)));
        } else {
            sec = sec.children(group.iter().map(|l| line_row(l)));
        }
        sections.push(sec);
    }
    if it.sockets > 0 {
        let s =
            if it.sockets == 1 { tr!("1 augment socket").to_string() } else { tr!("{} augment sockets", it.sockets) };
        sections.push(section(vec![center(s, theme::muted())]));
    }
    if l.corrupted {
        sections.push(section(vec![center(tr!("Corrupted").into(), theme::danger())]));
    }

    // Who sells it.
    let who = l.character.clone().unwrap_or_else(|| l.seller.clone());
    let price = small_row(theme::gold()).font_family(theme::FONT_MONO).font_weight(FontWeight::SEMIBOLD);
    let price = match &l.price {
        Some(pr) => price.child(coins.money(format_number(pr.amount), &pr.currency, 15.)),
        None => price.child(tr!("no price")),
    };
    let mut foot = div()
        .flex()
        .items_center()
        .gap(px(6.))
        .px(px(10.))
        .py(px(5.))
        .child(price)
        // The gold the game also takes to buy it, beside the price it adds to (not by the close hint).
        .when_some(l.fee, |d, fee| {
            d.child(
                small(tr!("+ {} gold to buy", pover_core::trade::format_amount(fee as f64)), theme::muted())
                    .flex_none(),
            )
        })
        .child(status_dot(l.status))
        // The seller, with "yours" right after the name.
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .flex()
                .items_center()
                .gap(px(5.))
                // one_line, not truncate: a shrinking flex child keeps its "…" only this way.
                .child(crate::ui::widgets::one_line(small(who, theme::muted()).min_w(px(0.))))
                .when(l.own, |d| d.child(tag(tr!("yours · not counted"), theme::accent()).flex_none())),
        );
    foot = foot.child(small(
        if pinned { tr!("click the listing again to close") } else { tr!("click the listing to keep it") },
        theme::faint(),
    ));

    let mut card = div().flex().flex_col();
    for (n, s) in sections.into_iter().enumerate() {
        card = card.child(s.when(n > 0, |d| d.border_t_1().border_color(rgb(theme::border()))));
    }
    div()
        .flex()
        .flex_col()
        .rounded(px(5.))
        .border_1()
        .border_color(rgb(if pinned { theme::accent_dim() } else { theme::border_hi() }))
        .bg(rgb(theme::card()))
        .child(card)
        .child(foot.border_t_1().border_color(rgb(theme::border())))
}

/// A listed weapon's physical DPS as it is, from its properties ("Physical Damage: 49-85", "Attacks per Second:
/// 1.30"): the trade site's own figure counts it at 20% quality.
fn physical_dps(properties: &[String]) -> Option<f64> {
    let value = |label: &str| properties.iter().find_map(|p| p.strip_prefix(label)?.strip_prefix(": ").map(str::trim));
    let (lo, hi) = value("Physical Damage")?.split_once('-')?;
    let aps: f64 = value("Attacks per Second")?.parse().ok()?;
    let (lo, hi): (f64, f64) = (lo.trim().parse().ok()?, hi.trim().parse().ok()?);
    Some((lo + hi) / 2.0 * aps)
}

/// A listed item's quality ("Quality: +12%" → 12).
fn item_quality(properties: &[String]) -> Option<u32> {
    let v = properties.iter().find_map(|p| p.strip_prefix("Quality: "))?;
    v.trim().trim_start_matches('+').trim_end_matches('%').parse().ok()
}

/// Augments by kind (runes, soul cores, idols...), the strongest first in each.
pub(crate) fn sort_augments(choices: &mut [usize]) {
    let kind_order = |k: &str| ["Rune", "Soul Core", "Idol", "Abyssal Eye"].iter().position(|x| *x == k).unwrap_or(9);
    choices.sort_by(|&i, &j| {
        let (x, y) = (&augment::all()[i], &augment::all()[j]);
        kind_order(&x.kind)
            .cmp(&kind_order(&y.kind))
            .then(y.level.unwrap_or(0).cmp(&x.level.unwrap_or(0)))
            .then(x.name.cmp(&y.name))
    });
}

/// An augment kind's name, plural, for the list's headings and chips.
pub(crate) fn kind_label(kind: &str) -> &'static str {
    match kind {
        "Rune" => tr!("Runes"),
        "Soul Core" => tr!("Soul Cores"),
        "Idol" => tr!("Idols"),
        "Abyssal Eye" => tr!("Abyssal Eyes"),
        _ => tr!("Other"),
    }
}

/// Text color of an augment kind.
pub(crate) fn augment_color(kind: &str) -> u32 {
    match kind {
        // Runes and soul cores are currency items: the game's currency tan.
        "Rune" | "Soul Core" => 0xaa9e82,
        "Idol" => 0xb9a5f7,
        "Abyssal Eye" => 0xe58f8f,
        _ => theme::muted(),
    }
}

/// The item's sockets: click one to put another augment in it (or none), and the price check searches the item as
/// it would be with it.
fn augments_row(a: &AugmentEdit, item_class: &str, st: &Entity<Pover>, lc: &mut LineCtx) -> Div {
    let sockets = a.picks.iter().enumerate().map(|(n, pick)| {
        let aug = pick.and_then(|i| augment::all().get(i));
        let (name, color) = match aug {
            Some(x) => (x.name.clone(), augment_color(&x.kind)),
            None if a.found.is_none() && !a.changed => ("?".to_string(), theme::faint()),
            None => (tr!("Empty").to_string(), theme::faint()),
        };
        // "Socket 1: Empty": a socket to click, not a stray word.
        let name = tr!("Socket {}: {}", n + 1, name);
        let open = a.open == Some(n);
        div()
            .id(("pc-sock", n))
            .px(px(7.))
            .py(px(2.))
            .rounded(px(4.))
            .border_1()
            .border_color(rgb(if open { theme::accent_dim() } else { theme::border_hi() }))
            .bg(rgb(if open { theme::panel_hi() } else { theme::panel() }))
            .text_size(px(11.5))
            .text_color(rgb(color))
            .cursor_pointer()
            .hover(|d| d.border_color(rgb(theme::accent_dim())))
            .child(format!("{name} ▾"))
            .on_click(act(st, move |s, cx| s.price_augment_list(Some(n), cx)))
    });
    let note = if a.changed {
        Some(div().flex().items_center().gap(px(6.)).child(small(tr!("priced with these"), theme::accent())).child(
            link("pc-aug-reset", tr!("As copied"), {
                let st = st.clone();
                move |_, _, cx| st.update(cx, |s, cx| s.price_set_augment(None, None, cx))
            }),
        ))
    } else if a.found.is_none() {
        Some(div().child(small(tr!("could not tell which augments these are"), theme::faint())))
    } else {
        None
    };
    let mut row = div().flex().flex_col().gap(px(4.)).child(
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(5.))
            .child(small(tr!("Augments"), theme::faint()))
            .children(sockets)
            .children(note),
    );
    if let Some(socket) = a.open {
        let entry = |key: usize, name: String, color: u32, effect: String, pick: Option<usize>| {
            let current = a.picks.get(socket).copied().flatten() == pick;
            // The name, and the whole effect under it (no word cut off).
            div()
                .id(("pc-aug", key))
                .flex()
                .flex_col()
                .px(px(6.))
                .py(px(3.))
                .rounded(px(3.))
                .cursor_pointer()
                .when(current, |d| d.bg(rgba(theme::with_alpha(theme::accent(), 0.1))))
                .hover(|d| d.bg(rgb(theme::panel_hi())))
                .child(div().text_size(px(11.5)).text_color(rgb(color)).child(name))
                .when(!effect.is_empty(), |d| d.child(small(effect, theme::muted())))
                .on_click(act(st, move |s, cx| s.price_set_augment(Some(socket), pick, cx)))
        };
        // By kind (runes, soul cores, idols...), the strongest first in each; chips above show one kind.
        let mut choices = augment::choices(item_class);
        sort_augments(&mut choices);
        let mut kinds: Vec<String> = Vec::new();
        for &i in &choices {
            let k = &augment::all()[i].kind;
            if !kinds.contains(k) {
                kinds.push(k.clone());
            }
        }
        let shown_kind = lc.aug_kind.clone().filter(|k| kinds.contains(k));
        let query = lc.aug_query.trim().to_lowercase();
        let mut list = Vec::new();
        if query.is_empty() {
            list.push(entry(0, tr!("Empty socket").into(), theme::faint(), String::new(), None).into_any_element());
        }
        // A heading per kind, and under it one per level (the level an item needs to take them), so the rows don't
        // all repeat it.
        let mut last: Option<(&str, Option<u32>)> = None;
        let mut count = 0;
        for &i in &choices {
            let x = &augment::all()[i];
            if shown_kind.as_ref().is_some_and(|k| *k != x.kind) {
                continue;
            }
            let effect = augment::lines_on(x, item_class).join(" · ");
            if !query.is_empty() && !x.name.to_lowercase().contains(&query) && !effect.to_lowercase().contains(&query) {
                continue;
            }
            if last.map(|(k, _)| k) != Some(x.kind.as_str()) {
                list.push(
                    div()
                        .px(px(6.))
                        .pt(px(5.))
                        .pb(px(1.))
                        .text_size(px(10.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(augment_color(&x.kind)))
                        .child(kind_label(&x.kind).to_uppercase())
                        .into_any_element(),
                );
            }
            if last != Some((x.kind.as_str(), x.level))
                && let Some(lv) = x.level
            {
                list.push(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .px(px(6.))
                        .pt(px(3.))
                        .child(small(tr!("Level {}", lv), theme::faint()).text_size(px(10.)))
                        .child(div().flex_1().h(px(1.)).bg(rgb(theme::border())))
                        .into_any_element(),
                );
            }
            last = Some((x.kind.as_str(), x.level));
            count += 1;
            list.push(entry(i + 1, x.name.clone(), augment_color(&x.kind), effect, Some(i)).into_any_element());
        }
        if count == 0 {
            list.push(small(tr!("No augment matches"), theme::faint()).px(px(6.)).py(px(4.)).into_any_element());
        }
        // Typing narrows the list (a click on the box takes the keyboard for it).
        let filter_box = match lc.aug_filter.take() {
            Some(input) => div().flex_1().min_w(px(0.)).child(input).into_any_element(),
            None => {
                let start = lc.start_aug_filter.clone();
                let empty = lc.aug_query.is_empty();
                div()
                    .id("pc-aug-filter")
                    .flex_1()
                    .min_w(px(0.))
                    .h(px(22.))
                    .px(px(6.))
                    .flex()
                    .items_center()
                    .rounded(px(3.))
                    .border_1()
                    .border_color(rgb(theme::border_hi()))
                    .bg(rgb(theme::panel()))
                    .text_size(px(11.5))
                    .text_color(rgb(if empty { theme::faint() } else { theme::text() }))
                    .cursor_text()
                    .hover(|d| d.border_color(rgb(theme::accent_dim())))
                    .child(if empty { tr!("Type to filter: name or effect").to_string() } else { lc.aug_query.clone() })
                    .on_click(move |_, window, cx| start(window, cx))
                    .into_any_element()
            }
        };
        let chip_for = |key: usize, label: String, kind: Option<String>| {
            let on = shown_kind == kind;
            let set = lc.set_aug_kind.clone();
            choice(("pc-aug-kind", key), label, on, move |_, _, cx| set(kind.clone(), cx))
        };
        let mut kind_chips = vec![chip_for(0, tr!("All").to_string(), None)];
        for (n, k) in kinds.iter().enumerate() {
            kind_chips.push(chip_for(n + 1, kind_label(k).to_string(), Some(k.clone())));
        }
        // A dropdown over the item block (painted after it): opening it never makes the window taller, so the
        // listings at the bottom stay in view.
        row = row.relative().child(
            gpui::deferred(
                div()
                    .absolute()
                    .top(px(30.))
                    .left_0()
                    .right_0()
                    .flex()
                    .flex_col()
                    .p(px(3.))
                    .rounded(px(5.))
                    .border_1()
                    .border_color(rgb(theme::border_hi()))
                    .bg(rgb(theme::card()))
                    .shadow_lg()
                    .child(div().flex().px(px(3.)).pb(px(4.)).child(filter_box))
                    .child(div().flex().flex_wrap().gap(px(4.)).px(px(3.)).pb(px(4.)).children(kind_chips))
                    // The last entry seen fades out over the list's bottom edge, so a cut one never reads as a
                    // whole rune without its effect.
                    .child(
                        div()
                            .relative()
                            .child(
                                div()
                                    .id("pc-aug-list")
                                    .max_h(px(260.))
                                    .overflow_y_scroll()
                                    .flex()
                                    .flex_col()
                                    .pb(px(if count > 8 { 18. } else { 0. }))
                                    .children(list),
                            )
                            .when(count > 8, |d| {
                                d.child(div().absolute().left_0().right_0().bottom_0().h(px(30.)).bg(
                                    gpui::linear_gradient(
                                        180.,
                                        gpui::linear_color_stop(rgba(theme::with_alpha(theme::card(), 0.0)), 0.),
                                        gpui::linear_color_stop(rgb(theme::card()), 1.),
                                    ),
                                ))
                            }),
                    )
                    .child(
                        div().px(px(6.)).pt(px(3.)).pb(px(3.)).border_t_1().border_color(rgb(theme::border())).child(
                            small(
                                if count > 8 {
                                    tr!("{} augments · scroll for more", count)
                                } else {
                                    tr!("{} augments", count)
                                },
                                theme::faint(),
                            ),
                        ),
                    )
                    // A soft edge under the dropdown: a line of the item it ends over fades out instead of showing
                    // cut in half below it.
                    .child(div().absolute().left_0().right_0().bottom(px(-22.)).h(px(22.)).bg(gpui::linear_gradient(
                        180.,
                        gpui::linear_color_stop(rgba(theme::with_alpha(theme::card(), 0.97)), 0.),
                        gpui::linear_color_stop(rgba(theme::with_alpha(theme::card(), 0.0)), 1.),
                    ))),
            )
            .with_priority(1),
        );
    }
    row
}

/// "Filters start at  exact | −5% | −10% | −20% | −30%".
fn spread_control(p: &PriceCheck, st: &Entity<Pover>) -> Div {
    let parts = [0u32, 5, 10, 20, 30].into_iter().enumerate().map(|(n, pct)| {
        let on = p.spread == pct;
        div()
            .id(("pc-spread", pct as usize))
            .px(px(8.))
            .py(px(2.))
            .when(n > 0, |d| d.border_l_1().border_color(rgb(theme::border())))
            .text_size(px(11.))
            .cursor_pointer()
            .when(on, |d| d.bg(rgba(theme::with_alpha(theme::accent(), 0.16))))
            .text_color(rgb(if on { theme::accent_hi() } else { theme::muted() }))
            .hover(|d| d.text_color(rgb(theme::text())))
            .child(if pct == 0 { tr!("exact").to_string() } else { format!("−{pct}%") })
            .on_click(edit(st, move |p| {
                p.spread = pct;
                if let Some(q) = &mut p.query {
                    q.set_spread(pct as f64 / 100.0);
                }
            }))
    });
    div().flex().items_center().gap(px(6.)).child(small(tr!("Filters start at"), theme::faint())).child(
        div().flex().rounded(px(4.)).border_1().border_color(rgb(theme::border())).overflow_hidden().children(parts),
    )
}

/// How many listings the estimate's count stands for: the trade site's total, less the player's own found among
/// them (the estimate leaves those out). "10000+" stays as it is: the site stops counting there.
fn others_listed(total: u32, own: usize) -> u32 {
    if total >= 10_000 { total } else { total.saturating_sub(own as u32) }
}

/// The estimate from the listings, the Search button and the trade site link.
fn estimate_panel(p: &PriceCheck, market: &Market, st: &Entity<Pover>, coins: &Coins) -> Div {
    let changed = p.dirty && p.phase != Phase::Searching;
    let mut label = if p.phase == Phase::Searching {
        tr!("Searching…")
    } else if changed {
        tr!("Changed since the last search")
    } else {
        tr!("Estimated value")
    };
    let big = |color: u32| {
        div().font_family(theme::FONT_MONO).text_size(px(20.)).font_weight(FontWeight::BOLD).text_color(rgb(color))
    };
    let mut value = None;
    let mut sub: Vec<Div> = Vec::new();
    // The player's own listings found: left out of the estimate, and so of the count beside it.
    let own = p.listings.iter().filter(|l| l.own).count();
    if let Some(r) = p.result.as_ref().filter(|_| p.phase == Phase::Done) {
        let listed = match others_listed(r.total, own) {
            10_000.. => tr!("10000+ listed").to_string(),
            1 => tr!("1 listed").to_string(),
            n => tr!("{} listed", n),
        };
        if let Some(e) = p.estimate(market) {
            // Exalted orbs per divine orb.
            let div_rate = market.divine_value("exalted").map(|v| 1.0 / v);
            let money = |ex: f64, sign: &str, size: f32| {
                let (amount, id) = money_parts(ex, div_rate);
                coins.money(format!("{sign}{amount}"), id, size)
            };
            // Changed filters: the old estimate stays, struck through, until the search is made again.
            value = Some(
                big(if changed { theme::faint() } else { theme::gold() })
                    .when(changed, |d| d.line_through().opacity(0.6))
                    .child(money(e.value, "≈ ", 24.)),
            );
            let color = match e.confidence {
                Confidence::High => theme::good(),
                Confidence::Medium | Confidence::Low => theme::warn(),
            };
            if e.high > e.low {
                let range = small_row(theme::muted()).flex().items_center().gap(px(4.));
                sub.push(range.child(money(e.low, "", 14.)).child("–").child(money(e.high, "", 14.)));
            }
            sub.push(small(e.confidence.label(), color));
            sub.push(small(listed, theme::muted()));
        } else if r.total == 0 {
            if !changed {
                label = tr!("Nothing listed");
            }
            value = Some(big(theme::faint()).child("—"));
            let lines = p.query.as_ref().map_or(0, |q| q.filters.iter().filter(|f| f.enabled).count());
            // One click to ask again with lower minimums; then fewer lines is up to the player.
            match [5u32, 10, 20, 30].into_iter().find(|s| *s > p.spread) {
                Some(next) if !changed => {
                    sub.push(small(tr!("No listing has all {} lines at these numbers.", lines), theme::warn()));
                    sub.push(div().child(link(
                        "pc-widen",
                        tr!("Lower the minimums by {}% and search again", next),
                        edit_and_search(st, move |p| {
                            p.spread = next;
                            if let Some(q) = &mut p.query {
                                q.set_spread(next as f64 / 100.0);
                            }
                        }),
                    )));
                }
                _ => sub.push(small(tr!("Try fewer lines or lower numbers."), theme::warn())),
            }
        } else {
            value = Some(big(theme::faint()).child("—"));
            sub.push(small(tr!("{}, none with a price", listed), theme::muted()));
        }
    } else if p.phase == Phase::Searching {
        value = Some(big(theme::faint()).child("…"));
        sub.push(match (crate::net::trade_wait(), &p.result) {
            (Some(s), _) => small(tr!("Waiting for the trade site's search limit: {} s", s), theme::warn()),
            (None, Some(r)) => small(
                match others_listed(r.total, 0) {
                    10_000.. => tr!("10000+ listed, reading the cheapest…").to_string(),
                    n => tr!("{} listed, reading the cheapest…", n),
                },
                theme::muted(),
            ),
            (None, None) => small(tr!("Asking the trade site ({})", p.league), theme::muted()),
        });
    } else if p.phase == Phase::Private {
        label = tr!("Private league");
        value = Some(
            div()
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(theme::text()))
                .child(tr!("No estimate: private leagues are searched on the trade site")),
        );
    }
    // Something to go by until the listings are read, or when the site refused the search: what this same item was
    // worth the last time.
    if matches!(p.phase, Phase::Searching | Phase::Failed(_))
        && let Some((r, v)) = p.last_check.as_ref().and_then(|r| Some((r, r.value?)))
    {
        label = tr!("Last check");
        let (amount, id) = money_parts(v, r.div_rate);
        value = Some(big(theme::muted()).child(coins.money(format!("≈ {amount}"), id, 24.)));
        let ago = tr!("{} ago", age_text((now_ms().saturating_sub(r.at) / 1000) as i64));
        sub.insert(0, small(ago, theme::text()));
    }
    let private = p.phase == Phase::Private;
    if p.phase == Phase::Done && own > 0 && !changed {
        let note = if own == 1 { tr!("1 of yours left out").to_string() } else { tr!("{} of yours left out", own) };
        sub.push(small(note, theme::accent()));
    }
    if changed && !private {
        sub = vec![small(tr!("Search again to update the estimate."), theme::muted())];
    }
    let mut parts: Vec<Div> = Vec::new();
    for (n, s) in sub.into_iter().enumerate() {
        if n > 0 {
            parts.push(small("·", theme::faint()));
        }
        parts.push(s);
    }
    let left = div()
        .flex_1()
        .min_w(px(0.))
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(
            div()
                .text_size(px(10.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(theme::faint()))
                .child(label.to_uppercase()),
        )
        .children(value)
        .child(div().flex().flex_wrap().items_center().gap(px(6.)).children(parts))
        .when(private, |d| {
            d.child(small(
                tr!(
                    "{} is a private league: the trade site searches it only for its members, logged in, so the search opens in your browser. Pick the lines first; the browser search uses every line you pick.",
                    p.league
                ),
                theme::muted(),
            ))
        });

    let search_label = if p.dirty { tr!("Search again") } else { tr!("Search") };
    let search = act(st, |s, cx| s.price_search(cx));
    let mut right = div().flex_none().flex().flex_col().items_end().gap(px(6.));
    if private {
        // The search with the lines picked now, on the site.
        if let Some(url) = p.trade_page() {
            right = right
                .child(primary_button("pc-site", tr!("Search on the trade site"), move |_, _, _| open_external(&url)));
        }
    } else {
        // The window's main action: filled with the accent in every theme.
        right = right.child(primary_button("pc-search", search_label, search));
        if let Some(url) = p.trade_page() {
            right = right.child(link("pc-site", tr!("Trade site ↗"), move |_, _, _| open_external(&url)));
        }
    }
    div()
        .flex()
        .items_center()
        .gap(px(10.))
        .px(px(10.))
        .py(px(8.))
        .rounded(px(5.))
        .border_1()
        .border_color(rgb(if p.dirty && !private { theme::accent_dim() } else { theme::border() }))
        .bg(rgb(theme::panel()))
        .child(left)
        .child(right)
}

/// A chip of the options toolbar: short, with the whole setting and what a click does in its tooltip. Outlined in
/// the accent when set to other than the default.
fn tool_chip(
    id: impl Into<ElementId>,
    label: impl IntoElement,
    active: bool,
    tip: Vec<SharedString>,
    on_click: OnClick,
) -> Stateful<Div> {
    div()
        .id(id.into())
        .h(px(24.))
        .px(px(7.))
        .flex()
        .flex_none()
        .items_center()
        .rounded(px(4.))
        .border_1()
        .border_color(rgb(if active { theme::accent_dim() } else { theme::border() }))
        .bg(if active { rgba(theme::with_alpha(theme::accent(), 0.12)) } else { rgb(theme::panel()) })
        .text_size(px(11.))
        .text_color(rgb(if active { theme::accent_hi() } else { theme::muted() }))
        .cursor_pointer()
        .hover(|d| d.border_color(rgb(theme::border_hi())).text_color(rgb(theme::text())))
        .child(label)
        .tooltip(crate::ui::widgets::tip(tip))
        .on_click(on_click)
}

/// A square of the options toolbar holding an icon, ringed in `ring` when it filters something.
///
/// `label`: the state in a few words after the icon ("Any rarity", "Rare", "Not corrupted"), so it reads without a
/// hover; `None` for the icon alone.
fn icon_toggle(
    id: &'static str,
    ring: Option<u32>,
    icon: AnyElement,
    label: Option<SharedString>,
    tip: Vec<SharedString>,
    on_click: Option<OnClick>,
) -> Stateful<Div> {
    let clickable = on_click.is_some();
    let labelled = label.is_some();
    div()
        .id(id)
        .relative()
        .h(px(24.))
        .when(!labelled, |d| d.w(px(24.)))
        .when(labelled, |d| d.pl(px(3.)).pr(px(7.)).gap(px(4.)))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .rounded(px(4.))
        .border_1()
        .border_color(rgb(ring.unwrap_or(theme::border())))
        .bg(match ring {
            Some(c) => rgba(theme::with_alpha(c, 0.14)),
            None => rgb(theme::panel()),
        })
        .when(clickable, |d| d.cursor_pointer().hover(|d| d.border_color(rgb(theme::border_hi()))))
        .child(icon)
        .when_some(label, |d, l| {
            // The ring's colour, a step lighter when the ring is the dim accent (dim text reads as disabled).
            let c = ring.map(|c| if c == theme::accent_dim() { theme::accent_hi() } else { c });
            d.child(div().text_size(px(11.)).text_color(rgb(c.unwrap_or(theme::muted()))).child(l))
        })
        .tooltip(crate::ui::widgets::tip(tip))
        .when_some(on_click, |d, f| d.on_click(f))
}

/// The rarity searched, as the game names it, and its colour (`None`: any).
fn searched_rarity(r: Option<&str>) -> Option<(&'static str, u32)> {
    let named = |en: &'static str| Some((en, rarity_color(en)));
    match r {
        Some("normal") => named("Normal"),
        Some("magic") => named("Magic"),
        Some("rare") => named("Rare"),
        Some("unique") => named("Unique"),
        _ => None,
    }
}

/// The rarity icon: a gem in the searched rarity's colour (the game's grey, blue, gold, orange), an outline for
/// any. A unique searched by name keeps its own; its base (a click on its name) can be searched in any rarity.
fn rarity_toggle(q: &pover_core::trade::PriceQuery, item_unique: bool, st: &Entity<Pover>) -> Stateful<Div> {
    let by_name = q.name.is_some();
    let shown = searched_rarity(q.rarity);
    let (path, color) = match shown {
        Some((_, c)) => (crate::ui::icons::icon("rarity"), c),
        None => (crate::ui::icons::icon("rarity-any"), theme::muted()),
    };
    let icon = match path {
        Some(p) => gpui::svg().path(p).size(px(15.)).text_color(rgb(color)).into_any_element(),
        None => div().text_size(px(12.)).text_color(rgb(color)).child("◆").into_any_element(),
    };
    let now: SharedString = match (q.rarity, shown) {
        (_, Some((en, _))) => tr!("Rarity: {} only", i18n::game_word(&en.to_lowercase())).into(),
        (Some("nonunique"), None) => tr!("Rarity: any but unique").into(),
        _ => tr!("Rarity: any").into(),
    };
    let then: SharedString = if by_name {
        tr!("This unique is searched by name: click its name above to search any item on its base.").into()
    } else {
        tr!("Click for the next rarity.").into()
    };
    // Coloured only when it narrows the search; the unique's own orange stays as it is.
    let ring = shown.filter(|_| !by_name).map(|(_, c)| c);
    let click = (!by_name).then(|| {
        edit(st, move |p| {
            if let Some(q) = &mut p.query {
                q.next_rarity(item_unique);
            }
        })
    });
    // The rarity in words ("Rare"), in its colour once it narrows the search; "Any rarity" at the default.
    let label = Some(match (q.rarity, shown) {
        (_, Some((en, _))) => {
            let w = i18n::game_word(&en.to_lowercase());
            let mut c = w.chars();
            SharedString::from(c.next().map(|f| f.to_uppercase().chain(c).collect::<String>()).unwrap_or_default())
        }
        (Some("nonunique"), None) => tr!("Not unique").into(),
        _ => tr!("Any rarity").into(),
    });
    icon_toggle("pc-rarity", ring, icon, label, vec![now, then], click)
}

/// The corrupted filter as the Vaal Orb: grey for any, ringed red for only corrupted, struck through for only
/// items that aren't.
fn corrupted_toggle(state: Option<bool>, pic: Option<PathBuf>, st: &Entity<Pover>) -> Stateful<Div> {
    let words: [SharedString; 3] = match state {
        None => [
            tr!("Corrupted: any").into(),
            tr!("Corrupted or not: both are searched").into(),
            tr!("Click: only corrupted").into(),
        ],
        Some(true) => {
            [tr!("Corrupted").into(), tr!("Only corrupted items").into(), tr!("Click: only not corrupted").into()]
        }
        Some(false) => {
            [tr!("Not corrupted").into(), tr!("Only items that aren't corrupted").into(), tr!("Click: both").into()]
        }
    };
    let click = edit(st, |p| {
        if let Some(q) = &mut p.query {
            q.next_corrupted();
        }
    });
    orb_toggle("pc-corr", state, pic, "V", theme::danger(), words, click)
}

/// The fractured filter, the same way, as the Fracturing Orb.
fn fractured_toggle(state: Option<bool>, pic: Option<PathBuf>, st: &Entity<Pover>) -> Stateful<Div> {
    let words: [SharedString; 3] = match state {
        None => [
            tr!("Fractured: any").into(),
            tr!("Fractured or not: both are searched").into(),
            tr!("Click: only fractured").into(),
        ],
        Some(true) => [
            tr!("Fractured").into(),
            tr!("Only items with a fractured modifier").into(),
            tr!("Click: only not fractured").into(),
        ],
        Some(false) => [
            tr!("Not fractured").into(),
            tr!("Only items without a fractured modifier").into(),
            tr!("Click: both").into(),
        ],
    };
    let click = edit(st, |p| {
        if let Some(q) = &mut p.query {
            q.next_fractured();
        }
    });
    orb_toggle("pc-frac", state, pic, "F", FRACTURED, words, click)
}

/// A filter of three states shown as an orb: grey for any, ringed in `color` for only items that have it, struck
/// through for only items that don't. `words`: the state in short, in full, and what a click does.
fn orb_toggle(
    id: &'static str,
    state: Option<bool>,
    pic: Option<PathBuf>,
    letter: &'static str,
    color: u32,
    words: [SharedString; 3],
    click: OnClick,
) -> Stateful<Div> {
    let any = state.is_none();
    let fallback = move || {
        div().text_size(px(11.)).font_weight(FontWeight::BOLD).text_color(rgb(color)).child(letter).into_any_element()
    };
    let orb = match pic {
        Some(f) => gpui::img(f)
            .size(px(20.))
            .object_fit(gpui::ObjectFit::Contain)
            .grayscale(any)
            .when(any, |i| i.opacity(0.8))
            .with_fallback(fallback)
            .into_any_element(),
        None => div().when(any, |d| d.opacity(0.8)).child(fallback()).into_any_element(),
    };
    let icon = div()
        .relative()
        .size(px(20.))
        .flex()
        .items_center()
        .justify_center()
        .child(orb)
        .when(state == Some(false), |d| {
            d.children(
                crate::ui::icons::icon("slash")
                    .map(|p| gpui::svg().path(p).absolute().inset_0().size(px(20.)).text_color(rgb(theme::text()))),
            )
        })
        .into_any_element();
    let ring = state.map(|on| if on { color } else { theme::accent_dim() });
    let [label, now, then] = words;
    icon_toggle(id, ring, icon, Some(label), vec![now, then], Some(click))
}

fn search_view(p: &PriceCheck, market: &Market, st: &Entity<Pover>, lc: &mut LineCtx) -> Div {
    let mut view = div().flex().flex_col().gap(px(6.));
    let Some(q) = &p.query else {
        // A gem waits for poe.ninja's lineage gems first.
        if p.phase == Phase::Waiting && market.lineage_gem(&p.item).is_none() {
            return view.child(small(tr!("Loading poe.ninja prices…"), theme::muted()));
        }
        return view.children(phase_line(p, st, true));
    };

    // ---- the estimate first: the answer the window is for, over the filters and the item
    view = view.child(estimate_panel(p, market, st, &lc.coins));
    // A private league's reason is in the estimate card.
    view = view.children(phase_line(p, st, false).filter(|_| p.phase != Phase::Private));

    // ---- the search's options, all in view, in two rows that keep their place in every state: what the item is
    // (rarity, corrupted, fractured, quality, its states), then which listings count (sellers, age, currency; the
    // build's chip at the end). Outlined in the accent: set to other than the default.
    let row_label =
        |t: String| div().w(px(52.)).flex_none().text_size(px(11.)).text_color(rgb(theme::faint())).child(t);
    let mut bar = div().flex().flex_wrap().items_center().gap(px(4.)).child(row_label(tr!("Item").to_string()));
    let mut sellers = div().flex().flex_wrap().items_center().gap(px(4.)).child(row_label(tr!("Listings").to_string()));
    let item_unique = p.item.rarity == "Unique";
    if q.rarity.is_some() || item_unique {
        bar = bar.child(rarity_toggle(q, item_unique, st));
    }
    bar = bar.child(corrupted_toggle(q.corrupted, lc.vaal_pic.clone(), st));
    if q.can_be_fractured() {
        bar = bar.child(fractured_toggle(q.fractured, lc.fracture_pic.clone(), st));
    }
    let status_short = match p.status {
        ListingStatus::Securable => tr!("Instant"),
        ListingStatus::Available => tr!("Instant + online"),
        ListingStatus::Online => tr!("In person"),
        ListingStatus::Any => tr!("Any seller"),
    };
    sellers = sellers.child(tool_chip(
        "pc-status",
        status_short.to_string(),
        p.status != ListingStatus::default(),
        vec![
            tr!("Sellers: {}", p.status.label().to_lowercase()).into(),
            tr!("Click: {}", next(&ListingStatus::ALL, p.status).label().to_lowercase()).into(),
        ],
        edit(st, |p| p.status = next(&ListingStatus::ALL, p.status)),
    ));
    let age_short = match p.listed {
        ListedWithin::AnyTime => tr!("Any age"),
        ListedWithin::Day => tr!("1 day"),
        ListedWithin::ThreeDays => tr!("3 days"),
        ListedWithin::Week => tr!("1 week"),
        ListedWithin::TwoWeeks => tr!("2 weeks"),
        ListedWithin::Month => tr!("1 month"),
    };
    sellers = sellers.child(tool_chip(
        "pc-listed",
        age_short.to_string(),
        p.listed != ListedWithin::AnyTime,
        vec![
            tr!("Listed: {}", p.listed.label().to_lowercase()).into(),
            tr!("Click: {}", next(&ListedWithin::ALL, p.listed).label().to_lowercase()).into(),
        ],
        edit(st, |p| p.listed = next(&ListedWithin::ALL, p.listed)),
    ));
    let priced_in: &[&str] = match p.priced {
        PricedIn::Any => &[],
        PricedIn::ExaltedOrDivine => &["exalted", "divine"],
        PricedIn::Exalted => &["exalted"],
        PricedIn::Divine => &["divine"],
        PricedIn::Chaos => &["chaos"],
    };
    let priced_short = div()
        .flex()
        .items_center()
        .gap(px(3.))
        .child(if priced_in.is_empty() { tr!("Any currency") } else { tr!("Priced in") })
        .children(priced_in.iter().map(|id| lc.coins.icon(id, 16.)));
    sellers = sellers.child(tool_chip(
        "pc-priced",
        priced_short,
        p.priced != PricedIn::Any,
        vec![
            tr!("Priced in: {}", p.priced.label().to_lowercase()).into(),
            tr!("Click: {}", next(&PricedIn::ALL, p.priced).label().to_lowercase()).into(),
        ],
        edit(st, |p| p.priced = next(&PricedIn::ALL, p.priced)),
    ));
    if q.has_quality20() {
        bar = bar.child(tool_chip(
            "pc-q20",
            tr!("20% quality").to_string(),
            q.at_quality20,
            vec![
                tr!("DPS and defences searched as if the item had 20% quality.").into(),
                if q.at_quality20 {
                    tr!("On: click to search the item's own quality.")
                } else {
                    tr!("Off: click to turn on.")
                }
                .into(),
            ],
            edit(st, |p| {
                let spread = p.spread as f64 / 100.0;
                if let Some(q) = &mut p.query {
                    q.set_quality20(!q.at_quality20, spread);
                }
            }),
        ));
    }
    for (t_i, t) in q.toggles.iter().enumerate() {
        bar = bar.child(tool_chip(
            ("pc-toggle", t_i),
            toggle_label(t.label).to_string(),
            t.enabled,
            vec![
                if t.enabled {
                    tr!("Only items with this state. Click to allow any.")
                } else {
                    tr!("Any item, with or without this state. Click to require it.")
                }
                .into(),
            ],
            edit(st, move |p| {
                if let Some(t) = p.query.as_mut().and_then(|q| q.toggles.get_mut(t_i)) {
                    t.enabled = !t.enabled;
                }
            }),
        ));
    }
    // At the end of the second row: the first is full on a weapon or armour.
    sellers = sellers.child(div().flex_1()).children(lc.pob_chip.take());
    view = view.child(div().flex().flex_col().gap(px(4.)).child(bar).child(sellers));
    view = view.children(lc.pob_panel.take());

    if q.unique_choices.len() > 1 {
        let picks = q.unique_choices.iter().enumerate().map(|(i, name)| {
            let n = name.clone();
            choice(
                ("pc-uniq", i),
                name.clone(),
                q.name.as_deref() == Some(name),
                edit(st, move |p| {
                    if let Some(q) = &mut p.query {
                        q.name = Some(n.clone());
                    }
                }),
            )
        });
        view = view
            .child(small(tr!("Unidentified unique: which one is it?"), theme::warn()))
            .child(div().flex().flex_wrap().gap(px(4.)).children(picks));
    }

    if let Some(a) = &p.augments {
        view = view.child(augments_row(a, &p.item.item_class, st, lc));
    }
    // The augment list open over the item: the item under it all but hidden, so no line shows half cut by the
    // list's edge.
    let under_list = p.augments.as_ref().is_some_and(|a| a.open.is_some());

    // ---- the item
    if !q.filters.is_empty() {
        let scores: Vec<Option<LineScore>> = q.filters.iter().map(|f| line_score(f, &p.item.item_class)).collect();
        let scored = scores.iter().any(Option::is_some);
        let column =
            |label: &'static str, w: f32| small(label, theme::muted()).w(px(w)).flex_none().flex().justify_center();
        view = view
            .child(
                div()
                    .when(under_list, |d| d.opacity(0.08))
                    .flex()
                    .items_end()
                    .gap(px(6.))
                    .pr(px(9.))
                    .child(div().flex_1().min_w(px(0.)).child(spread_control(p, st)))
                    .when(scored, |d| d.child(column(tr!("score"), SCORE)))
                    .child(column(tr!("min"), BOX))
                    .child(column(tr!("max"), BOX)),
            )
            .child(div().when(under_list, |d| d.opacity(0.08)).child(tooltip(&q.filters, &scores, lc)))
            .children(lc.build_note.take());
    }

    // ---- the listings
    if p.phase == Phase::Done && !p.listings.is_empty() {
        // Dimmed with the item while the augment list is open over them.
        view = view.child(div().when(under_list, |d| d.opacity(0.08)).child(listings(p, market, st, &lc.coins)));
    }
    view
}

/// An amount of a currency in exalted orbs, when poe.ninja prices both.
fn in_exalted(market: &Market, amount: f64, currency: &str) -> Option<f64> {
    let ex = market.divine_value("exalted").filter(|v| *v > 0.0)?;
    Some(amount * market.divine_value(currency)? / ex)
}

/// "≈ 0.3" exalted orbs: a price in another currency in the estimate's unit, so the rows compare.
fn exalted_hint(market: &Market, amount: f64, currency: &str) -> Option<String> {
    if currency == "exalted" {
        return None;
    }
    let ex = in_exalted(market, amount, currency)?;
    Some(format!("≈ {}", format_number(if ex >= 10.0 { ex.round() } else { (ex * 10.0).round() / 10.0 })))
}

fn listings(p: &PriceCheck, market: &Market, st: &Entity<Pover>, coins: &Coins) -> Div {
    let now = (now_ms() / 1000) as i64;
    // Instant buyout only: every row is, so no row says it. Read from the rows shown (not the filter as it is
    // now): a filter changed since the search must not change how the last search's rows are laid out.
    let all_instant = !p.listings.is_empty() && p.listings.iter().all(|l| l.instant || l.own);
    // The filters changed since: these are the last search's, their text dimmed until it's made again (the seller
    // dots keep their colours, so the key under the rows still matches them).
    let stale = p.dirty;
    let dim = move |d: Div| d.when(stale, |d| d.opacity(0.5));
    // Cheapest first, by the exalted value of each price: the trade site's order puts "1 regal" (≈ 0.9 ex) and
    // "1 alch" (≈ 1.2 ex) before "1 ex" rows, so its top row isn't the floor. Ties (and prices with no rate) keep
    // the site's order; rows with no price go last.
    let value = |i: usize| {
        p.listings[i]
            .price
            .as_ref()
            .and_then(|pr| {
                if pr.currency == "exalted" { Some(pr.amount) } else { in_exalted(market, pr.amount, &pr.currency) }
            })
            .unwrap_or(f64::INFINITY)
    };
    let mut order: Vec<usize> = (0..p.listings.len()).collect();
    order.sort_by(|&a, &b| value(a).total_cmp(&value(b)));
    let rows = order.into_iter().map(|i| (i, &p.listings[i])).map(|(i, l)| {
        let open = p.expanded.as_deref() == Some(l.id.as_str());
        let id = l.id.clone();
        let price = match &l.price {
            Some(pr) => coins.money(format_number(pr.amount), &pr.currency, 16.),
            None => div().child(tr!("no price")),
        };
        let currency = l.price.as_ref().and_then(|pr| coins.rare_name(&pr.currency));
        let price = price
            .id(("pc-price", i))
            .when_some(currency, |d, name| d.tooltip(crate::ui::widgets::tip(vec![name.into()])));
        let ex = l
            .price
            .as_ref()
            .and_then(|pr| exalted_hint(market, pr.amount, &pr.currency))
            .map(|t| coins.money(t, "exalted", 13.));
        let who = l.character.clone().unwrap_or_else(|| l.seller.clone());
        let own = l.own;
        let hover_st = st.clone();
        let hover_id = l.id.clone();
        let mut line = div()
            .id(("pc-l", i))
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(4.))
            .py(px(3.))
            .rounded(px(3.))
            .cursor_pointer()
            .hover(|d| d.bg(rgb(theme::panel_hi())))
            .child(dim(div()
                .w(px(78.))
                .flex_none()
                .font_family(theme::FONT_MONO)
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                // The player's own listing: left out of the estimate, so its price is struck and dimmed.
                .text_color(rgb(if own { theme::faint() } else { theme::gold() }))
                .when(own, |d| d.line_through())
                .child(price)))
            .child(dim(div()
                .w(px(58.))
                .flex_none()
                .font_family(theme::FONT_MONO)
                .text_size(px(10.5))
                .text_color(rgb(theme::muted()))
                .children(ex)))
            // Instant buyout: the seller needn't be there, so no status dot (and no key for it under the rows).
            .child(if all_instant { div().w(px(6.)).flex_none() } else { status_dot(l.status) })
            // The seller, whole: "yours" goes in the last column, where the player's own listing has no button.
            .child(dim(div()
                .flex_1()
                .min_w(px(0.))
                .flex()
                .items_center()
                .child(crate::ui::widgets::one_line(div().min_w(px(0.)).text_size(px(12.))).child(who))))
            // Fixed columns, so every row lines up (yours or not).
            .child(dim(div()
                .w(px(30.))
                .flex_none()
                .flex()
                .justify_end()
                .children(l.ilvl.map(|lv| small(lv.to_string(), theme::muted())))))
            .when(l.corrupted, |d| d.child(dim(small("corr.", theme::danger()))))
            .child(dim(div()
                .w(px(34.))
                .flex_none()
                .flex()
                .justify_end()
                .child(small(age_label(&l.indexed, now), theme::muted()))));
        // The last column: how to buy it (nothing on the player's own). A fixed width, so the item level and age
        // columns line up on every row whatever the badge.
        let last: gpui::AnyElement = if l.own {
            div()
                .id(("pc-own", i))
                .child(tag(tr!("yours"), theme::accent()))
                .tooltip(crate::ui::widgets::tip(vec![tr!("Your own listing: not counted in the estimate.").into()]))
                .into_any_element()
        } else if l.instant && !all_instant {
            chip(tr!("Instant"), theme::accent()).text_size(px(10.)).into_any_element()
        } else if l.instant {
            div().into_any_element()
        } else if let Some(w) = l.whisper.clone().filter(|_| l.status != SellerStatus::Offline) {
            button(("pc-w", i), tr!("Whisper"), whisper(st, w)).into_any_element()
        } else {
            small("offline", theme::faint()).into_any_element()
        };
        line = line.child(dim(div().w(px(64.)).flex_none().flex().justify_end().child(last)));
        line = line
            .when(open, |d| d.bg(rgba(theme::with_alpha(theme::accent(), 0.1))))
            .on_click(act(st, move |s, cx| {
                if let Some(p) = &mut s.price {
                    p.expanded = if p.expanded.as_deref() == Some(id.as_str()) { None } else { Some(id.clone()) };
                }
                s.price_listing_shown(cx);
            }))
            .on_hover(move |hovered: &bool, _: &mut Window, cx: &mut App| {
                let (hovered, id) = (*hovered, hover_id.clone());
                hover_st.update(cx, |s, cx| {
                    let Some(p) = &mut s.price else { return };
                    if hovered {
                        p.hovered = Some(id);
                    } else if p.hovered.as_ref() == Some(&id) {
                        p.hovered = None;
                    } else {
                        return;
                    }
                    s.price_listing_shown(cx);
                });
            });
        line
    });
    let mut list = div().id("pc-list").max_h(px(180.)).overflow_y_scroll().flex().flex_col().children(rows);
    if p.loading_more {
        list = list.child(small(tr!("Loading…"), theme::muted()).py(px(4.)));
    } else if p.more_to_load() {
        list = list.child(div().pt(px(4.)).child(button(
            "pc-more",
            tr!("Load 10 more"),
            act(st, |s, cx| s.price_more(cx)),
        )));
    }
    // Column names over the rows, at the rows' widths.
    let head = |label: &'static str, w: Option<f32>, end: bool| {
        let d = small(label, theme::muted()).text_size(px(10.5));
        match w {
            Some(w) => d.w(px(w)).flex_none().flex().when(end, |d| d.justify_end()),
            None => d.flex_1().min_w(px(0.)),
        }
    };
    let header = div()
        .flex()
        .items_center()
        .gap(px(8.))
        .px(px(4.))
        .child(head(tr!("Price"), Some(78. + 8. + 58.), false))
        .child(div().w(px(6.)).flex_none())
        .child(head(tr!("Seller"), None, false))
        .child(head(tr!("ilvl"), Some(30.), true))
        .child(head(tr!("Listed"), Some(34.), true))
        .child(div().w(px(64.)).flex_none());
    // Under the rows: what the seller dots mean, the order the rows come in, and how an instant buyout is bought.
    let key = |status: SellerStatus, label: &'static str| {
        div()
            .flex()
            .items_center()
            .gap(px(4.))
            .child(status_dot(status))
            .child(small(label, theme::muted()).text_size(px(10.5)))
    };
    let legend = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(10.))
        .px(px(4.))
        .pt(px(3.))
        .when(!all_instant, |d| {
            d.child(key(SellerStatus::Online, tr!("online"))).child(key(SellerStatus::Afk, tr!("away")))
        })
        .child(small(tr!("cheapest first, in exalted"), theme::muted()).text_size(px(10.5)))
        .when(all_instant && !p.listings.is_empty(), |d| {
            d.child(small(tr!("instant buyout: buy it on the trade site"), theme::muted()).text_size(px(10.5)))
        });
    div()
        .flex()
        .flex_col()
        .gap(px(2.))
        // The same columns fresh or stale; a stale table only gets this caption over it.
        .when(stale, |d| {
            d.child(
                small(tr!("From the last search · search again for new listings"), theme::warn())
                    .text_size(px(10.5))
                    .px(px(4.)),
            )
        })
        .child(header)
        .child(list)
        .child(legend)
}

/// A bulk offer row's height, and how many show before the list scrolls.
const OFFER_ROW: f32 = 25.;
const OFFER_ROWS: usize = 11;

fn bulk_view(p: &PriceCheck, market: &Market, st: &Entity<Pover>, coins: &Coins) -> Div {
    let Some(bulk) = &p.bulk else { return div() };
    let mut view = div().flex().flex_col().gap(px(6.));
    let pays = [("exalted", "Exalted"), ("divine", "Divine"), ("chaos", "Chaos")]
        .into_iter()
        .filter(|(id, _)| *id != bulk.id)
        .enumerate()
        .map(|(i, (id, label))| {
            choice(("pc-pay", i), "", p.pay == id, edit_and_search(st, move |p| p.pay = id.into()))
                .child(coins.icon(id, 16.))
                .tooltip(crate::ui::widgets::tip(vec![label.into()]))
        });
    let online = p.status != ListingStatus::Any;
    // The site lists the offers only to players logged in: nothing here to choose.
    let only_ninja = p.only_ninja(market);
    view = view.when(!only_ninja, |d| {
        d.child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(4.))
                .child(chip(tr!("Bulk exchange"), theme::accent()).text_size(px(10.)).mr(px(4.)))
                // The currency the offers are priced in: the same words whether the player buys or sells.
                .child(small(tr!("Priced in"), theme::muted()))
                .children(pays)
                .child(div().w(px(6.)))
                .child(small(tr!("Sellers"), theme::faint()))
                .child(choice("pc-online", "Online", online, edit_and_search(st, |p| p.status = ListingStatus::Online)))
                .child(choice("pc-any", tr!("Any"), !online, edit_and_search(st, |p| p.status = ListingStatus::Any))),
        )
    });
    // ---- the estimate card, as for an item: the cheapest offers, and poe.ninja's price
    let ninja = market.ninja_item(&bulk.id).map(|n| {
        let change = n.change.map(|c| format!("7d {c:+.0}%"));
        let each = match market.rates {
            // The divine orb itself: its price in exalted orbs.
            Some(r) if n.id == "divine" && r.exalted > 0.0 => (format_number(r.exalted), "exalted"),
            rates => value_parts(n.divine, rates),
        };
        (each, change)
    });
    let cheapest: Vec<&pover_core::trade::Offer> = p
        .offers
        .as_ref()
        .map(|r| r.offers.iter().filter(|o| o.rate().is_finite()).take(5).collect())
        .unwrap_or_default();
    let big = |amount: String, id: &str| {
        div()
            .font_family(theme::FONT_MONO)
            .text_size(px(20.))
            .font_weight(FontWeight::BOLD)
            .text_color(rgb(theme::gold()))
            .child(coins.money(amount, id, 24.))
    };
    let row = |color: u32| small_row(color).flex().flex_wrap().items_center().gap(px(4.));
    // The stack copied, at this price each: what selling it would fetch, without the sum to do.
    let stack =
        |label: String, amount: String, id: &str| row(theme::text()).child(label).child(coins.money(amount, id, 14.));
    let mut left = div().flex_1().min_w(px(0.)).flex().flex_col().gap(px(2.));
    let mut sub = row(theme::muted());
    if let Some(first) = cheapest.first() {
        let unit = first.pay_currency.as_str();
        let (lo, hi) = cheapest.iter().map(|o| o.rate()).fold((f64::MAX, f64::MIN), |(a, b), r| (a.min(r), b.max(r)));
        left = left
            .child(
                div()
                    .text_size(px(10.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(theme::faint()))
                    .child(tr!("Cheapest offers").to_uppercase()),
            )
            .child(big(format_number(lo), unit));
        if hi > lo {
            let range = format!("{} – {}", format_number(lo), format_number(hi));
            sub = sub.child(tr!("cheapest {}:", cheapest.len())).child(coins.money(range, unit, 14.));
        }
        // An optimistic figure: these are the cheapest asks.
        if let Some(n) = stack_size(&p.item) {
            let sum = format_number(lo * f64::from(n));
            left = left.child(stack(tr!("Your {} at the cheapest price: about", n), sum, unit));
        }
        if let Some(((each, id), change)) = ninja {
            sub = sub
                .when(hi > lo, |d| d.child("·"))
                .child("poe.ninja")
                .child(coins.money(each, id, 14.))
                .children(change.map(|c| format!("· {c}")));
        }
    } else {
        left = left.child(
            div()
                .text_size(px(10.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(theme::faint()))
                .child("POE.NINJA"),
        );
        match ninja {
            Some(((each, id), change)) => {
                left = left.child(big(format!("≈ {each}"), id));
                let value = market.to_exalted(1.0, &bulk.id);
                if let (Some(n), Some(ex)) = (stack_size(&p.item), value) {
                    // Divine orbs in exalted ones: "3 are about 3 divine" says nothing.
                    let rate = market.to_exalted(1.0, "divine").filter(|_| bulk.id != "divine");
                    let (sum, id) = money_parts(ex * f64::from(n), rate);
                    left = left.child(stack(tr!("Your {}: about", n), sum, id));
                }
                sub = sub.child(tr!("each")).children(change.map(|c| format!("· {c}")));
            }
            None => sub = sub.child(tr!("poe.ninja has no price for it.")),
        }
    }
    left = left.child(sub);
    let mut right = div().flex_none().flex().flex_col().items_end();
    if let Some(url) = p.trade_page() {
        right = right.child(link("pc-site", tr!("Trade site ↗"), move |_, _, _| open_external(&url)));
    }
    view = view.child(
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(10.))
            .py(px(8.))
            .rounded(px(5.))
            .border_1()
            .border_color(rgb(theme::border()))
            .bg(rgb(theme::panel()))
            .child(left)
            .child(right),
    );
    view = view.children(phase_line(p, st, true));
    if only_ninja {
        view = view.child(small(
            tr!(
                "The trade site now shows bulk offers only to players logged in, which Pover never is. The in-game Currency Exchange trades at about the price above."
            ),
            theme::muted(),
        ));
    }
    let now = (now_ms() / 1000) as i64;
    if let Some(r) = &p.offers {
        if r.offers.is_empty() {
            let msg = if market.ninja_item(&bulk.id).is_some() {
                tr!(
                    "No online seller on the trade site for this currency. Most currency trades at the in-game Currency Exchange, at about the poe.ninja rate above."
                )
            } else {
                tr!("No online seller for this currency right now. Try another currency, or Any.")
            };
            view = view.child(small(msg, theme::warn()));
        }
        // Price, seller, then the stock right-aligned in a column of its own, the age, and a small Whisper: the
        // price and the stock are what the rows compare.
        let shown = r.offers.len().min(20);
        // The rows are sellers' asks, to buy from (the card above says what selling the stack would fetch): a
        // seller with fewer than the stack copied is only dimmed, not flagged as a problem.
        let need = stack_size(&p.item).filter(|n| *n > 1);
        let rows = r.offers.iter().take(20).enumerate().map(|(i, o)| {
            let short = need.is_some_and(|n| (o.stock as f64) < f64::from(n));
            let who = o.character.clone().unwrap_or_else(|| o.seller.clone());
            div()
                .id(("pc-xrow", i))
                .group("pc-xrow")
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(4.))
                // A fixed height, and a list exactly OFFER_ROWS rows tall: no row is ever cut in half at its edge.
                .h(px(OFFER_ROW))
                .flex_none()
                .rounded(px(3.))
                .hover(|d| d.bg(rgb(theme::panel_hi())))
                .child(
                    div()
                        .w(px(84.))
                        .flex_none()
                        .font_family(theme::FONT_MONO)
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(theme::gold()))
                        .child(coins.money(format_number(o.rate()), &o.pay_currency, 16.)),
                )
                .child(status_dot(o.status))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(crate::ui::widgets::one_line(div().min_w(px(0.)).text_size(px(12.))).child(who))
                        // The trade as listed only when it isn't one for one (the rate says that already).
                        .when(o.get != 1.0, |d| {
                            d.child(
                                small(tr!("{} for {}", format_number(o.pay), format_number(o.get)), theme::faint())
                                    .flex_none(),
                            )
                        }),
                )
                .child(
                    div()
                        .w(px(72.))
                        .flex_none()
                        .flex()
                        .justify_end()
                        .font_family(theme::FONT_MONO)
                        .text_size(px(11.5))
                        .text_color(rgb(if short { theme::muted() } else { theme::text() }))
                        .child(o.stock.to_string()),
                )
                .child(
                    div()
                        .w(px(30.))
                        .flex_none()
                        .flex()
                        .justify_end()
                        .child(small(age_label(&o.indexed, now), theme::faint())),
                )
                .child(
                    div()
                        .w(px(58.))
                        .flex_none()
                        .flex()
                        .justify_end()
                        // A step quieter until the row is under the mouse: a column of bright buttons drowns the
                        // prices, but they must still read as buttons.
                        .opacity(0.75)
                        .group_hover("pc-xrow", |d| d.opacity(1.))
                        .when_some(o.whisper.clone().filter(|_| o.status != SellerStatus::Offline), |d, w| {
                            d.child(small_button(("pc-xw", i), tr!("Whisper"), whisper(st, w)).tooltip(
                                crate::ui::widgets::tip(vec![
                                    tr!("Whispers this seller in game to buy from them.").into(),
                                ]),
                            ))
                        }),
                )
        });
        // Column names over the rows, at the rows' widths.
        let head = |label: &'static str, w: Option<f32>, end: bool| {
            let d = small(label, theme::muted()).text_size(px(10.5));
            match w {
                Some(w) => d.w(px(w)).flex_none().flex().when(end, |d| d.justify_end()),
                None => d.flex_1().min_w(px(0.)),
            }
        };
        if shown > 0 {
            view = view.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(4.))
                    .child(head(tr!("Price each"), Some(84.), false))
                    .child(div().w(px(6.)).flex_none())
                    .child(head(tr!("Seller"), None, false))
                    .child(head(tr!("Stock"), Some(72.), true))
                    .child(head(tr!("Listed"), Some(30.), true))
                    .child(div().w(px(58.)).flex_none()),
            );
        }
        // More rows than fit: a count line under them says so, as the augment list does (a faded last row read as
        // a disabled one).
        view = view.child(
            div()
                .id("pc-offers")
                .max_h(px(OFFER_ROW * OFFER_ROWS as f32))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .children(rows),
        );
        if shown > OFFER_ROWS {
            view = view.child(div().px(px(4.)).flex().justify_center().child(small(
                if shown == r.offers.len() {
                    tr!("{} offers · scroll for more", shown)
                } else {
                    tr!("{} of {} offers · scroll for more", shown, r.offers.len())
                },
                theme::muted(),
            )));
        }
        // What the seller dots mean, as under an item's listings.
        if shown > 0 {
            let key = |status: SellerStatus, label: &'static str| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(status_dot(status))
                    .child(small(label, theme::muted()).text_size(px(10.5)))
            };
            view = view.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(4.))
                    .child(key(SellerStatus::Online, tr!("online")))
                    .child(key(SellerStatus::Afk, tr!("away")))
                    .child(small(tr!("sellers' asks, cheapest first"), theme::muted()).text_size(px(10.5))),
            );
        }
    }
    view
}

/// A lineage gem: poe.ninja's price, its page there, and the trade site's search for it.
fn lineage_view(p: &PriceCheck, market: &Market, league_slug: &str, coins: &Coins) -> Div {
    let Some(gem) = &p.lineage else { return div() };
    let change = gem.change.map(|c| format!("7d {c:+.0}%"));
    let left = div()
        .flex_1()
        .min_w(px(0.))
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(
            div()
                .text_size(px(10.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(theme::faint()))
                .child(tr!("poe.ninja value").to_uppercase()),
        )
        .child(
            div()
                .font_family(theme::FONT_MONO)
                .text_size(px(20.))
                .font_weight(FontWeight::BOLD)
                .text_color(rgb(if gem.divine > 0.0 { theme::gold() } else { theme::faint() }))
                .child(if gem.divine > 0.0 {
                    let (amount, id) = value_parts(gem.divine, market.rates);
                    coins.money(amount, id, 24.)
                } else {
                    div().child("—")
                }),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(6.))
                .child(chip(i18n::game_word("lineage_gem"), theme::gold()).text_size(px(10.)))
                .children(change.map(|c| small(c, theme::muted()))),
        );
    let page = ninja::item_page(league_slug, ninja::LINEAGE_GEMS, &gem.details_id);
    let mut right = div().flex_none().flex().flex_col().items_end().gap(px(6.)).child(link(
        "pc-ninja",
        tr!("Open on poe.ninja ↗"),
        move |_, _, _| open_external(&page),
    ));
    if let Some(url) = p.trade_page() {
        right = right.child(link("pc-site", tr!("Trade site ↗"), move |_, _, _| open_external(&url)));
    }
    div()
        .flex()
        .items_center()
        .gap(px(10.))
        .px(px(10.))
        .py(px(8.))
        .rounded(px(5.))
        .border_1()
        .border_color(rgb(theme::border()))
        .bg(rgb(theme::panel()))
        .child(left)
        .child(right)
}

impl Render for PricePopup {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let st = self.state.clone();
        let me = cx.entity().downgrade();
        let typing = self.typing.as_ref().map(|(i, max, input)| {
            // ESC leaves the box as it was.
            let box_el = div()
                .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| {
                    if ev.keystroke.key == "escape" {
                        cx.stop_propagation();
                        this.stop_typing(false, cx);
                    }
                }))
                .child(input.clone())
                .into_any_element();
            (*i, *max, box_el)
        });
        let me2 = me.clone();
        let me3 = me.clone();
        let aug_filter = self.aug_input.as_ref().map(|input| {
            div()
                .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| {
                    if ev.keystroke.key == "escape" {
                        cx.stop_propagation();
                        this.aug_query.clear();
                        this.stop_aug_filter(cx);
                    }
                }))
                .child(input.clone())
                .into_any_element()
        });
        let mut lc = LineCtx {
            at_quality20: false,
            vaal_pic: None,
            fracture_pic: None,
            coins: Coins::default(),
            aug_filter,
            aug_query: self.aug_query.clone(),
            start_aug_filter: Rc::new(move |window, cx| {
                let _ = me3.update(cx, |this, cx| this.start_aug_filter(window, cx));
            }),
            st: st.clone(),
            type_bound: Rc::new(move |i, max, window, cx| {
                let _ = me.update(cx, |this, cx| this.start_typing(i, max, window, cx));
            }),
            typing,
            game: None,
            build_note: None,
            pob_chip: None,
            pob_panel: None,
            aug_kind: self.aug_kind.clone(),
            set_aug_kind: Rc::new(move |kind, cx| {
                let _ = me2.update(cx, |this, cx| {
                    this.aug_kind = kind;
                    cx.notify();
                });
            }),
        };
        if self.state.read(cx).price.is_some() {
            lc.coins = self.state.update(cx, Coins::of_check);
        }
        // The filters' orbs, asked for only while a search shows its options.
        if self.state.read(cx).price.as_ref().is_some_and(|p| p.query.is_some()) {
            let orbs = ["Vaal Orb", "Fracturing Orb"].map(|n| Picture::Currency(n.into()));
            let mut files = self.state.update(cx, |s, cx| s.small_pictures(&orbs, cx));
            [lc.vaal_pic, lc.fracture_pic] = orbs.map(|o| files.remove(&o));
        }
        let s = self.state.read(cx);
        let Some(p) = &s.price else {
            return overlay::fit(&self.slot, div().size(px(1.)));
        };
        if i18n::game_lang() == Lang::Pt {
            lc.game = s.market.pt.clone();
        }
        lc.at_quality20 = p.query.as_ref().is_some_and(|q| q.at_quality20);
        lc.build_note = build_note(p, &st).map(IntoElement::into_any_element);
        if let Some((chip, panel)) = pob_hint(p, s, &st) {
            lc.pob_chip = Some(chip);
            lc.pob_panel = panel;
        }
        let body = if p.lineage.is_some() {
            lineage_view(p, &s.market, &s.league_slug(), &lc.coins)
        } else if p.bulk.is_some() {
            bulk_view(p, &s.market, &st, &lc.coins)
        } else {
            search_view(p, &s.market, &st, &mut lc)
        };
        let content = div()
            .w(px(WIDTH))
            .p(px(10.))
            .rounded(px(6.))
            .border_1()
            .border_color(rgb(theme::border_hi()))
            .bg(rgba(theme::with_alpha(theme::bg(), 0.97)))
            .font_family(theme::FONT_UI)
            .text_color(rgb(theme::text()))
            .text_size(px(12.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(top_bar(p, &st))
            .child(head(
                p,
                (i18n::game_lang() == Lang::Pt).then(|| lc.game.as_deref().unwrap_or(PtDicts::offline())),
                &st,
            ))
            .child(body);
        overlay::fit(&self.slot, content)
    }
}

/// The listing under the mouse (or the one clicked), whole, in a window beside the price check: the copied item stays
/// in view to compare.
pub struct PriceSide {
    slot: Slot,
    state: Entity<Pover>,
    /// The last one shown: it stays until the window hides, a moment after the mouse left.
    last: Option<Listing>,
    _observe: Subscription,
}

impl PriceSide {
    pub fn new(slot: Slot, state: Entity<Pover>, cx: &mut Context<Self>) -> Self {
        let observe = cx.observe(&state, |this, state, cx| {
            let p = state.read(cx).price.as_ref();
            match p.and_then(PriceCheck::shown_listing) {
                Some(l) => this.last = Some(l.clone()),
                None if p.is_none() => this.last = None,
                None => return,
            }
            cx.notify();
        });
        let last = state.read(cx).price.as_ref().and_then(PriceCheck::shown_listing).cloned();
        Self { slot, state, last, _observe: observe }
    }
}

impl Render for PriceSide {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(l) = &self.last else {
            return overlay::fit(&self.slot, div().size(px(1.)));
        };
        let coins = self.state.update(cx, Coins::of_check);
        let s = self.state.read(cx);
        let pinned = s.price.as_ref().is_some_and(|p| p.expanded.as_ref() == Some(&l.id));
        let game = (i18n::game_lang() == Lang::Pt).then(|| s.market.pt.as_deref().unwrap_or(PtDicts::offline()));
        let content = div()
            .w(px(SIDE_WIDTH))
            .font_family(theme::FONT_UI)
            .text_color(rgb(theme::text()))
            .text_size(px(12.))
            .child(listed_preview(l, pinned, game, &coins));
        overlay::fit(&self.slot, content)
    }
}

#[cfg(test)]
mod tests {
    use super::others_listed;

    #[test]
    fn the_count_leaves_out_the_players_own_listings() {
        assert_eq!(others_listed(3277, 1), 3276);
        assert_eq!(others_listed(3277, 0), 3277);
        assert_eq!(others_listed(1, 1), 0);
        // The site stops counting at 10000: nothing to take away from "10000+".
        assert_eq!(others_listed(10_000, 2), 10_000);
    }
}
