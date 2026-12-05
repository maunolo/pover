//! Crafting page: try currency, essences, omens and abyssal bones on an item without spending any, and see the odds
//! of the next orb for every modifier it can roll (`pover_core::craft`).

use std::collections::{BTreeSet, HashSet};

use gpui::prelude::FluentBuilder;
use gpui::{
    App, ClickEvent, Context, Div, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px, rgb, rgba,
};
use pover_core::craft::{
    self, Action, Bone, CraftItem, CraftMod, Grade, KindDef, Odds, Omen, OmenFor, PREFIX, Rarity, Rng, SUFFIX, Session,
};
use pover_core::i18n::{self, Lang};
use pover_core::item::ParsedItem;
use pover_core::item_lang::PtDicts;
use pover_core::mod_regex::attr_label;
use pover_core::ninja::value_label;
use pover_core::tr;
use pover_core::trade::format_number;

use crate::theme;
use crate::ui::builder::group_name;
use crate::ui::item::rarity_color;
use crate::ui::main_window::{MainWindow, Tab};
use crate::ui::widgets::{button, chip, choice, link, panel, section_title};

const ILVL_KEY: &str = "craft-ilvl";
const BASE_KEY: &str = "craft-base";
const MOD_KEY: &str = "craft-mods";
const DEFAULT_ILVL: u32 = 82;

const DESECRATED: u32 = 0xd88a6a;
const FRACTURED: u32 = 0xc9a66b;
const ESSENCE: u32 = 0xb48ad8;

/// The orbs whose odds the pool can show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OddsFor {
    Transmutation,
    Augmentation,
    Regal,
    Alchemy,
    Exalted,
    Chaos,
}

impl OddsFor {
    const ALL: [OddsFor; 6] = [
        OddsFor::Transmutation,
        OddsFor::Augmentation,
        OddsFor::Regal,
        OddsFor::Alchemy,
        OddsFor::Exalted,
        OddsFor::Chaos,
    ];

    fn action(self, grade: Grade) -> Action {
        match self {
            OddsFor::Transmutation => Action::Transmutation(grade),
            OddsFor::Augmentation => Action::Augmentation(grade),
            OddsFor::Regal => Action::Regal(grade),
            OddsFor::Alchemy => Action::Alchemy,
            OddsFor::Exalted => Action::Exalted(grade),
            OddsFor::Chaos => Action::Chaos(grade),
        }
    }

    /// The orb a crafter would use next on an item like this.
    fn natural(item: &CraftItem) -> OddsFor {
        match item.rarity {
            Rarity::Normal => OddsFor::Transmutation,
            Rarity::Magic if item.mods.len() < 2 => OddsFor::Augmentation,
            Rarity::Magic => OddsFor::Regal,
            Rarity::Rare if item.count(PREFIX) + item.count(SUFFIX) < item.max(PREFIX) + item.max(SUFFIX) => {
                OddsFor::Exalted
            }
            Rarity::Rare => OddsFor::Chaos,
        }
    }
}

type OddsKey = (u64, u32, String, Action, BTreeSet<Omen>, BTreeSet<usize>);

/// What the page holds while the window lives. Nothing is saved.
pub(crate) struct CraftState {
    pub kind: usize,
    pub session: Option<Session>,
    pub grade: Grade,
    pub omens: BTreeSet<Omen>,
    /// Orb picked for the odds; `None` follows the item.
    pub odds_for: Option<OddsFor>,
    /// Modifiers wanted (a tier and the better ones of its group).
    pub targets: BTreeSet<usize>,
    /// Pool groups showing their tiers.
    pub open: HashSet<usize>,
    /// The item picker is open (it folds once crafting starts).
    pub setup_open: bool,
    rng: Rng,
    odds: Option<(OddsKey, Option<Odds>)>,
}

impl Default for CraftState {
    fn default() -> Self {
        let kinds = &craft::data().kinds;
        let kind = kinds.iter().position(|k| k.id == "rings").unwrap_or(0);
        let session = kinds.get(kind).map(|k| Session::new(CraftItem::new(kind, &k.bases[0], DEFAULT_ILVL)));
        Self {
            kind,
            session,
            grade: Grade::Normal,
            omens: BTreeSet::new(),
            odds_for: None,
            targets: BTreeSet::new(),
            open: HashSet::new(),
            setup_open: true,
            rng: Rng::from_time(),
            odds: None,
        }
    }
}

fn pt_game() -> bool {
    i18n::game_lang() == Lang::Pt
}

/// An item, currency or class name as the game client writes it.
fn game_name(en: &str) -> String {
    if pt_game()
        && let Some(pt) = PtDicts::offline().pt_name(en)
    {
        return pt.to_string();
    }
    en.to_string()
}

fn class_name(cls: &str) -> String {
    if pt_game()
        && let Some(pt) = PtDicts::offline().pt_class(cls)
    {
        return pt.to_string();
    }
    cls.to_string()
}

/// Lines with values, in the game client's language when its lists are loaded.
fn game_lines(lines: &[String], pt: Option<&PtDicts>) -> Vec<String> {
    match pt.filter(|d| d.has_stats()) {
        Some(d) => lines.iter().map(|l| d.pt_stat(l, None)).collect(),
        None => lines.to_vec(),
    }
}

/// Lines with their roll ranges, in the game client's language when its lists are loaded.
fn game_ranged(text: &[String], pt: Option<&PtDicts>) -> Vec<String> {
    match pt.filter(|d| d.has_stats()) {
        Some(d) => craft::pt_ranged(text, d),
        None => text.to_vec(),
    }
}

fn kind_label(k: &KindDef) -> String {
    if k.cls == "Jewels" {
        return game_name(&k.bases[0]);
    }
    match k.attr.as_str() {
        "" => class_name(&k.cls),
        "str_dex_int" => tr!("Str/Dex/Int").to_string(),
        a => attr_label(a).to_string(),
    }
}

fn small(text: impl Into<SharedString>, color: u32) -> Div {
    div().text_size(px(11.)).text_color(rgb(color)).child(text.into())
}

fn percent(p: f64) -> String {
    if p <= 0.0 {
        "—".into()
    } else if p < 0.001 {
        "<0.1%".into()
    } else {
        format!("{}%", format_number(p * 100.0))
    }
}

fn tier_color(tier: u8) -> u32 {
    match tier {
        1 => theme::GOLD,
        2 | 3 => theme::GOOD,
        _ => theme::MUTED,
    }
}

fn affix_tag(affix: u8) -> &'static str {
    if affix == PREFIX { tr!("P") } else { tr!("S") }
}

/// A currency button; one that can't be used now stays clickable and says why.
fn orb_button(
    id: impl Into<ElementId>,
    label: String,
    usable: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id.into())
        .px(px(8.))
        .h(px(26.))
        .flex()
        .items_center()
        .rounded(px(4.))
        .border_1()
        .border_color(rgb(if usable { theme::BORDER_HI } else { theme::BORDER }))
        .bg(rgb(if usable { theme::PANEL_HI } else { theme::PANEL }))
        .text_size(px(12.))
        .text_color(rgb(if usable { theme::TEXT } else { theme::FAINT }))
        .cursor_pointer()
        .hover(|s| s.border_color(rgb(theme::ACCENT_DIM)).bg(rgb(theme::RAISED)))
        .child(label)
        .on_click(on_click)
}

impl MainWindow {
    fn craft_ilvl(&self, cx: &App) -> u32 {
        self.query(ILVL_KEY, cx).trim().parse::<u32>().ok().filter(|n| (1..=100).contains(n)).unwrap_or(DEFAULT_ILVL)
    }

    fn craft_set_kind(&mut self, kind: usize, cx: &mut Context<Self>) {
        let c = &mut self.pages.craft;
        if c.kind == kind && c.session.is_some() {
            return;
        }
        c.kind = kind;
        c.targets.clear();
        c.open.clear();
        self.set_query(BASE_KEY, "", cx);
        self.craft_reset(None, cx);
    }

    /// A new normal item of the picked kind (on `base`, or the one shown, or the kind's first).
    fn craft_reset(&mut self, base: Option<String>, cx: &mut Context<Self>) {
        let ilvl = self.craft_ilvl(cx);
        let c = &mut self.pages.craft;
        let Some(k) = craft::data().kinds.get(c.kind) else { return };
        let shown = c.session.as_ref().filter(|s| s.item.kind == c.kind).map(|s| s.item.base.clone());
        let base = base.or(shown).filter(|b| k.bases.contains(b)).unwrap_or_else(|| k.bases[0].clone());
        c.session = Some(Session::new(CraftItem::new(c.kind, &base, ilvl)));
        cx.notify();
    }

    fn craft_apply(&mut self, action: Action, cx: &mut Context<Self>) {
        let c = &mut self.pages.craft;
        let Some(session) = c.session.as_mut() else { return };
        let used = craft::omens_used(&action, &c.omens, session.item.kind());
        match session.apply(&action, &c.omens, &mut c.rng) {
            Ok(_) => {
                c.setup_open = false;
                // Omens are used up, as in game.
                for o in used {
                    c.omens.remove(&o);
                }
                cx.notify();
            }
            Err(why) => self.toast(why, theme::WARN, cx),
        }
    }

    /// Loads an item copied in game and shows the page.
    pub(crate) fn craft_load(&mut self, item: &ParsedItem, cx: &mut Context<Self>) {
        self.tab = Tab::Craft;
        match CraftItem::from_parsed(item) {
            Ok(it) => {
                let ilvl = it.ilvl;
                let c = &mut self.pages.craft;
                if c.kind != it.kind {
                    c.targets.clear();
                    c.open.clear();
                }
                c.kind = it.kind;
                c.session = Some(Session::new(it));
                c.odds_for = None;
                c.setup_open = false;
                self.search_input(ILVL_KEY, &DEFAULT_ILVL.to_string(), cx);
                self.set_query(ILVL_KEY, &ilvl.to_string(), cx);
                cx.notify();
            }
            Err(why) => self.toast(why, theme::WARN, cx),
        }
    }

    fn craft_use_copied(&mut self, cx: &mut Context<Self>) {
        let s = self.state.read(cx);
        let item = s.item.as_ref().map(|c| c.item.clone()).or_else(|| s.last_copied.clone());
        match item {
            Some(item) => self.craft_load(&item, cx),
            None => self.toast(tr!("Copy an item in game first (Ctrl+Alt+C)."), theme::WARN, cx),
        }
    }

    fn craft_toggle_omen(&mut self, omen: Omen, cx: &mut Context<Self>) {
        let omens = &mut self.pages.craft.omens;
        if !omens.remove(&omen) {
            omens.retain(|o| !o.clashes_with(omen));
            omens.insert(omen);
        }
        cx.notify();
    }

    /// Makes a tier and the better ones of its group the targets, or (clicked again) none of the group.
    fn craft_target(&mut self, id: usize, cx: &mut Context<Self>) {
        let c = &mut self.pages.craft;
        let k = &craft::data().kinds[c.kind];
        let Some(g) = k.group_of(id) else { return };
        let tiers = &k.groups[g].tiers;
        let upto = tiers.iter().position(|&(t, _)| t == id).unwrap_or(0);
        let want: BTreeSet<usize> = tiers[..=upto].iter().map(|&(t, _)| t).collect();
        let had: BTreeSet<usize> = tiers.iter().map(|&(t, _)| t).filter(|t| c.targets.contains(t)).collect();
        c.targets.retain(|t| !had.contains(t));
        if had != want {
            c.targets.extend(want);
        }
        cx.notify();
    }

    /// Debug demo: a rare item a few steps in, with targets; "craft-reveal" with a desecrated modifier to reveal.
    #[cfg(debug_assertions)]
    pub(crate) fn craft_demo(&mut self, page: &str, cx: &mut Context<Self>) {
        let kinds = &craft::data().kinds;
        let (id, base) =
            if page == "craft-reveal" { ("rings", "Gold Ring") } else { ("boots_dex", "Lizardscale Boots") };
        let Some(kind) = kinds.iter().position(|k| k.id == id) else { return };
        let c = &mut self.pages.craft;
        c.kind = kind;
        c.rng = Rng::new(42);
        let mut s = Session::new(CraftItem::new(kind, base, DEFAULT_ILVL));
        let none = BTreeSet::new();
        let steps: &[Action] = if page == "craft-reveal" {
            &[Action::Alchemy, Action::Exalted(Grade::Normal), Action::Desecrate(Bone::Preserved)]
        } else {
            &[Action::Transmutation(Grade::Greater), Action::Augmentation(Grade::Normal), Action::Regal(Grade::Normal)]
        };
        for a in steps {
            let omens =
                if matches!(a, Action::Desecrate(_)) { [Omen::Liege].into_iter().collect() } else { none.clone() };
            let _ = s.apply(a, &omens, &mut c.rng);
        }
        let k = &kinds[kind];
        let want = |label: &str, upto: usize| {
            k.groups
                .iter()
                .position(|g| g.label == label)
                .map(|g| (g, k.groups[g].tiers.iter().take(upto).map(|t| t.0)))
        };
        c.targets.clear();
        c.open.clear();
        for (label, upto) in [("#% increased Movement Speed", 2), ("+# to maximum Life", 3)] {
            if let Some((g, ids)) = want(label, upto) {
                c.targets.extend(ids);
                c.open.insert(g);
            }
        }
        c.omens = [Omen::SinistralExaltation].into_iter().collect();
        c.session = Some(s);
        c.odds_for = None;
        c.setup_open = false;
        cx.notify();
    }

    pub(crate) fn craft_page(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let page = div().id("craft-page").size_full().overflow_y_scroll().p(px(10.)).flex().flex_col().gap(px(8.));
        let header = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(div().text_size(px(15.)).font_weight(FontWeight::BOLD).child(tr!("Crafting")))
            .child(small(
                tr!("Try currency on an item without spending any. Odds from poe2db's modifier weights."),
                theme::MUTED,
            ))
            .child(div().flex_1())
            .child(button(
                "craft-copied",
                tr!("Use copied item"),
                cx.listener(|this, _, _, cx| this.craft_use_copied(cx)),
            ))
            .child(button("craft-new", tr!("Start over"), cx.listener(|this, _, _, cx| this.craft_reset(None, cx))));
        let page = page.child(header);
        if craft::data().kinds.is_empty() || self.pages.craft.session.is_none() {
            return page.child(small(tr!("Couldn't read the modifiers."), theme::DANGER));
        }

        // The typed item level applies to the item at once.
        let ilvl = self.craft_ilvl(cx);
        let typed = !self.query(ILVL_KEY, cx).trim().is_empty();
        if let Some(s) = self.pages.craft.session.as_mut()
            && s.item.ilvl != ilvl
            && typed
        {
            s.item.ilvl = ilvl;
            s.version += 1;
        }

        let pt = if pt_game() { self.state.read(cx).market.pt.clone() } else { None };
        let pt = pt.as_deref();
        let setup = self.craft_setup(cx);
        let card = self.craft_item_card(pt, cx);
        let actions = self.craft_actions(cx);
        let spent = self.craft_spent(cx);
        let pool = self.craft_pool(pt, cx);
        page.child(setup).child(
            div()
                .flex()
                .flex_wrap()
                .items_start()
                .gap(px(8.))
                .child(
                    div()
                        .w(px(390.))
                        .flex_none()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(card)
                        .children(spent)
                        .child(actions),
                )
                .child(div().flex_1().min_w(px(360.)).child(pool)),
        )
    }

    /// Item class, attribute or jewel, base and item level; folded to one line while crafting.
    fn craft_setup(&mut self, cx: &mut Context<Self>) -> Div {
        let kinds = &craft::data().kinds;
        let current = &kinds[self.pages.craft.kind];
        let toggle = |open: bool, cx: &mut Context<Self>| {
            link(
                "cr-setup",
                if open { tr!("Hide ⌃") } else { tr!("Change item ⌄") },
                cx.listener(|this, _, _, cx| {
                    this.pages.craft.setup_open = !this.pages.craft.setup_open;
                    cx.notify();
                }),
            )
        };
        if !self.pages.craft.setup_open {
            let item = self.pages.craft.session.as_ref().map(|s| (s.item.base.clone(), s.item.ilvl));
            let (base, ilvl) = item.unwrap_or_default();
            let kind = if current.attr.is_empty() || current.cls == "Jewels" {
                class_name(&current.cls)
            } else {
                format!("{} · {}", class_name(&current.cls), kind_label(current))
            };
            return panel().child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(section_title(tr!("Item")))
                    .child(div().text_size(px(12.)).child(format!(
                        "{kind} · {} · {} {ilvl}",
                        game_name(&base),
                        i18n::game_word("item_level")
                    )))
                    .child(div().flex_1())
                    .child(toggle(false, cx)),
            );
        }
        let mut groups: Vec<&str> = Vec::new();
        for k in kinds {
            if !groups.contains(&k.group.as_str()) {
                groups.push(&k.group);
            }
        }
        let rows: Vec<Div> = groups
            .into_iter()
            .map(|g| {
                let mut classes: Vec<&str> = Vec::new();
                for k in kinds.iter().filter(|k| k.group == g) {
                    if !classes.contains(&k.cls.as_str()) {
                        classes.push(&k.cls);
                    }
                }
                let chips = classes.into_iter().map(|cls| {
                    let first = kinds.iter().position(|k| k.cls == cls).unwrap_or(0);
                    let upcoming = kinds[first].upcoming;
                    let label = if upcoming { tr!("{} (new)", class_name(cls)) } else { class_name(cls) };
                    let same = current.cls == cls;
                    choice(
                        ElementId::Name(format!("crc:{cls}").into()),
                        label,
                        same,
                        cx.listener(move |this, _, _, cx| {
                            // The class shown keeps its attribute or jewel.
                            if !same {
                                this.craft_set_kind(first, cx);
                            }
                        }),
                    )
                });
                div()
                    .flex()
                    .items_start()
                    .gap(px(8.))
                    .child(small(group_name(g), theme::FAINT).w(px(100.)).flex_none().pt(px(4.)))
                    .child(div().flex_1().flex().flex_wrap().gap(px(4.)).children(chips))
            })
            .collect();

        let variants: Vec<usize> = (0..kinds.len()).filter(|&i| kinds[i].cls == current.cls).collect();
        let variant_row = (variants.len() > 1).then(|| {
            let title = if current.cls == "Jewels" { tr!("Jewel") } else { tr!("Attribute") };
            div().flex().items_center().gap(px(8.)).child(small(title, theme::FAINT).w(px(100.)).flex_none()).child(
                div().flex_1().flex().flex_wrap().gap(px(4.)).children(variants.into_iter().map(|i| {
                    choice(
                        ElementId::Name(format!("crv:{}", kinds[i].id).into()),
                        kind_label(&kinds[i]),
                        i == self.pages.craft.kind,
                        cx.listener(move |this, _, _, cx| this.craft_set_kind(i, cx)),
                    )
                })),
            )
        });

        let shown = self.pages.craft.session.as_ref().map(|s| s.item.base.clone()).unwrap_or_default();
        let filter = self.search_input(BASE_KEY, tr!("Search bases…"), cx);
        let query = self.query(BASE_KEY, cx).trim().to_lowercase();
        let bases = current.bases.iter().filter(|b| query.is_empty() || game_name(b).to_lowercase().contains(&query));
        let base_chips: Vec<_> = bases
            .map(|b| {
                let base = b.clone();
                choice(
                    ElementId::Name(format!("crb:{b}").into()),
                    game_name(b),
                    *b == shown,
                    cx.listener(move |this, _, _, cx| {
                        if let Some(s) = this.pages.craft.session.as_mut() {
                            s.item.base = base.clone();
                            s.version += 1;
                        }
                        cx.notify();
                    }),
                )
            })
            .collect();
        let ilvl = self.search_input(ILVL_KEY, &DEFAULT_ILVL.to_string(), cx);
        panel()
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(section_title(tr!("Item")))
                    .child(div().flex_1())
                    .child(toggle(true, cx)),
            )
            .children(rows)
            .children(variant_row)
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(8.))
                    .child(small(tr!("Base"), theme::FAINT).w(px(100.)).flex_none().pt(px(4.)))
                    .child(
                        div().flex_1().flex().flex_col().gap(px(4.)).child(div().w(px(220.)).child(filter)).child(
                            div()
                                .id("cr-bases")
                                .max_h(px(96.))
                                .overflow_y_scroll()
                                .child(div().flex().flex_wrap().gap(px(4.)).children(base_chips)),
                        ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(small(i18n::game_word("item_level"), theme::FAINT).w(px(100.)).flex_none())
                    .child(div().w(px(48.)).flex_none().child(ilvl))
                    .child(small(tr!("Modifiers above the item level can't roll."), theme::FAINT)),
            )
    }

    /// The item as the game would show it, with tiers; an unrevealed desecrated modifier offers its choices.
    fn craft_item_card(&mut self, pt: Option<&PtDicts>, cx: &mut Context<Self>) -> Div {
        let c = &self.pages.craft;
        let Some(s) = c.session.as_ref() else { return div() };
        let item = s.item.clone();
        let kind = item.kind();
        let targets = c.targets.clone();
        let color = rarity_color(item.rarity.name());
        let title = if item.rarity == Rarity::Rare { game_name(&item.base) } else { item.title() };
        let rarity = match item.rarity {
            Rarity::Normal => i18n::game_word("normal"),
            Rarity::Magic => i18n::game_word("magic"),
            Rarity::Rare => i18n::game_word("rare"),
        };
        let mut card = panel()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(14.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(color))
                            .child(title),
                    )
                    .child(chip(rarity, color)),
            )
            .child(small(
                tr!(
                    "{}: {} · Prefixes {}/{} · Suffixes {}/{}",
                    i18n::game_word("item_level"),
                    item.ilvl,
                    item.count(PREFIX),
                    item.max(PREFIX),
                    item.count(SUFFIX),
                    item.max(SUFFIX)
                ),
                theme::FAINT,
            ));
        if item.mods.is_empty() {
            return card.child(small(tr!("No modifiers yet."), theme::MUTED).py(px(4.)));
        }
        let order: Vec<usize> = (0..item.mods.len())
            .filter(|&i| item.mods[i].affix == PREFIX)
            .chain((0..item.mods.len()).filter(|&i| item.mods[i].affix == SUFFIX))
            .collect();
        for i in order {
            card = card.child(self.craft_mod_row(&item, i, kind, &targets, pt, cx));
        }
        let wanted: BTreeSet<usize> = targets.iter().filter_map(|&t| kind.group_of(t)).collect();
        if !wanted.is_empty() {
            let have = wanted
                .iter()
                .filter(|&&g| {
                    item.mods.iter().any(|m| m.def.is_some_and(|d| targets.contains(&d) && kind.group_of(d) == Some(g)))
                })
                .count();
            let done = have == wanted.len();
            card = card.child(
                small(
                    tr!("Targets on the item: {} of {}", have, wanted.len()),
                    if done { theme::GOOD } else { theme::MUTED },
                )
                .when(done, |d| d.font_weight(FontWeight::SEMIBOLD)),
            );
        }
        card
    }

    fn craft_mod_row(
        &mut self,
        item: &CraftItem,
        i: usize,
        kind: &KindDef,
        targets: &BTreeSet<usize>,
        pt: Option<&PtDicts>,
        cx: &mut Context<Self>,
    ) -> Div {
        let m: &CraftMod = &item.mods[i];
        let tag = div()
            .w(px(16.))
            .flex_none()
            .text_size(px(10.))
            .font_weight(FontWeight::BOLD)
            .text_color(rgb(theme::FAINT))
            .child(affix_tag(m.affix));
        if let Some(u) = &m.unrevealed {
            let side = if m.affix == PREFIX {
                tr!("Unrevealed desecrated prefix")
            } else {
                tr!("Unrevealed desecrated suffix")
            };
            let mut col = div()
                .flex_1()
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(div().text_size(px(12.)).text_color(rgb(DESECRATED)).child(side));
            col = col
                .child(small(tr!("Pick one (the choices are a guess: the game doesn't publish them)."), theme::FAINT));
            for (pick, &id) in u.options.iter().enumerate() {
                let d = &craft::data().mods[id];
                let lord = match d.lord.as_str() {
                    "amanamu" => "Amanamu",
                    "kurgal" => "Kurgal",
                    "ulaman" => "Ulaman",
                    _ => "",
                };
                col = col.child(
                    div()
                        .id(ElementId::Name(format!("cr-rev:{i}:{pick}").into()))
                        .px(px(6.))
                        .py(px(3.))
                        .rounded(px(3.))
                        .border_1()
                        .border_color(rgb(theme::BORDER_HI))
                        .bg(rgb(theme::PANEL_HI))
                        .cursor_pointer()
                        .hover(|s| s.border_color(rgb(DESECRATED)))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(div().flex_1().text_size(px(12.)).children(game_ranged(&d.text, pt)))
                        .when(!lord.is_empty(), |r| r.child(chip(lord, DESECRATED)))
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.craft_apply(Action::Reveal { at: i, pick }, cx)),
                        ),
                );
            }
            if !u.rerolled {
                col = col.child(link(
                    ElementId::Name(format!("cr-reroll:{i}").into()),
                    tr!("Roll the choices again ({})", game_name(Omen::AbyssalEchoes.name())),
                    cx.listener(move |this, _, _, cx| this.craft_apply(Action::Reroll(i), cx)),
                ));
            }
            return div().flex().items_start().gap(px(6.)).child(tag).child(col);
        }
        let def = m.def();
        let tier = m.def.and_then(|d| kind.tier(d));
        let target = m.def.is_some_and(|d| targets.contains(&d));
        let color = if m.fractured {
            FRACTURED
        } else if m.desecrated {
            DESECRATED
        } else if def.is_some_and(|d| d.essence) {
            ESSENCE
        } else {
            theme::TEXT
        };
        let tier_chip = match tier {
            Some((t, _)) => chip(format!("T{t}"), tier_color(t)),
            None => chip("?", theme::FAINT),
        };
        let mut marks: Vec<(String, u32)> = Vec::new();
        if m.fractured {
            marks.push((i18n::game_word("fractured"), FRACTURED));
        }
        if m.desecrated {
            marks.push((i18n::game_word("desecrated"), DESECRATED));
        }
        if def.is_some_and(|d| d.essence) {
            marks.push((i18n::game_word("essence"), ESSENCE));
        }
        if target {
            marks.push((tr!("target").to_string(), theme::GOLD));
        }
        let lines = game_lines(&m.lines(), pt);
        let range = def.map(|d| game_ranged(&d.text, pt).join(" / "));
        div()
            .flex()
            .items_start()
            .gap(px(6.))
            .child(tag.pt(px(2.)))
            .child(div().w(px(26.)).flex_none().child(tier_chip))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .flex_col()
                    .child(div().text_size(px(12.)).text_color(rgb(color)).children(lines))
                    .when_some(range, |d, r| d.child(small(r, theme::FAINT)))
                    .when(def.is_none(), |d| d.child(small(tr!("Not in the modifier list"), theme::FAINT)))
                    .when(!marks.is_empty(), |d| {
                        d.child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap(px(4.))
                                .pt(px(2.))
                                .children(marks.into_iter().map(|(t, c)| chip(t, c))),
                        )
                    }),
            )
    }

    /// Orbs, essences, bones and omens; Undo.
    fn craft_actions(&mut self, cx: &mut Context<Self>) -> Div {
        let c = &self.pages.craft;
        let Some(s) = c.session.as_ref() else { return div() };
        let item = s.item.clone();
        let kind = item.kind();
        let omens = c.omens.clone();
        let grade = c.grade;
        let can_undo = s.can_undo();
        let usable = |a: &Action| item.check(a, &omens).is_ok();
        let orb = |id: &'static str, action: Action| {
            let label = game_name(&action.item_name(kind));
            let ok = usable(&action);
            orb_button(id, label, ok, cx.listener(move |this, _, _, cx| this.craft_apply(action.clone(), cx)))
        };
        let orbs = div()
            .flex()
            .flex_wrap()
            .gap(px(4.))
            .child(orb("cr-transmute", Action::Transmutation(grade)))
            .child(orb("cr-augment", Action::Augmentation(grade)))
            .child(orb("cr-regal", Action::Regal(grade)))
            .child(orb("cr-alch", Action::Alchemy))
            .child(orb("cr-exalt", Action::Exalted(grade)))
            .child(orb("cr-chaos", Action::Chaos(grade)))
            .child(orb("cr-annul", Action::Annulment))
            .child(orb("cr-divine", Action::Divine))
            .child(orb("cr-fracture", Action::Fracturing));
        let grades = div()
            .flex()
            .items_center()
            .gap(px(4.))
            .child(small(tr!("Orb version"), theme::FAINT).w(px(86.)).flex_none())
            .children(Grade::ALL.map(|g| {
                let label = match g {
                    Grade::Normal => tr!("Plain"),
                    Grade::Greater => tr!("Greater"),
                    Grade::Perfect => tr!("Perfect"),
                };
                choice(
                    ElementId::Name(format!("cr-grade:{g:?}").into()),
                    label,
                    grade == g,
                    cx.listener(move |this, _, _, cx| {
                        this.pages.craft.grade = g;
                        cx.notify();
                    }),
                )
            }));
        let mut p = panel()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(section_title(i18n::game_word("currency")))
                    .child(div().flex_1())
                    .child(button(
                        "cr-undo",
                        tr!("Undo"),
                        cx.listener(|this, _, _, cx| {
                            if let Some(s) = this.pages.craft.session.as_mut() {
                                s.undo();
                            }
                            cx.notify();
                        }),
                    ))
                    .when(!can_undo, |d| d.opacity(0.6)),
            )
            .child(grades)
            .child(orbs);

        let essences = kind.essence_names(item.rarity);
        if !essences.is_empty() {
            let chips = essences.into_iter().map(|name| {
                let action = Action::Essence(name.to_string());
                let ok = usable(&action);
                orb_button(
                    ElementId::Name(format!("cr-ess:{name}").into()),
                    game_name(name),
                    ok,
                    cx.listener(move |this, _, _, cx| this.craft_apply(action.clone(), cx)),
                )
            });
            p = p.child(section_title(i18n::game_word_plural("essence"))).child(
                div()
                    .id("cr-essences")
                    .max_h(px(120.))
                    .overflow_y_scroll()
                    .child(div().flex().flex_wrap().gap(px(4.)).children(chips)),
            );
        }
        if kind.bone().is_some() {
            let bones = Bone::ALL.map(|b| {
                let action = Action::Desecrate(b);
                let ok = usable(&action);
                orb_button(
                    ElementId::Name(format!("cr-bone:{b:?}").into()),
                    game_name(&action.item_name(kind)),
                    ok,
                    cx.listener(move |this, _, _, cx| this.craft_apply(action.clone(), cx)),
                )
            });
            p = p
                .child(section_title(i18n::game_word_plural("abyssal_bone")))
                .child(div().flex().flex_wrap().gap(px(4.)).children(bones));
        }

        // Omens, by the step they change.
        let groups: [(OmenFor, String); 7] = [
            (OmenFor::Exalted, game_name("Exalted Orb")),
            (OmenFor::Chaos, game_name("Chaos Orb")),
            (OmenFor::Annulment, game_name("Orb of Annulment")),
            (OmenFor::Regal, game_name("Regal Orb")),
            (OmenFor::Alchemy, game_name("Orb of Alchemy")),
            (OmenFor::Essence, tr!("Perfect essence").to_string()),
            (OmenFor::Desecration, i18n::game_word("abyssal_bone")),
        ];
        let mut list = div().flex().flex_col().gap(px(4.));
        for (on, label) in groups {
            if on == OmenFor::Desecration && kind.bone().is_none() {
                continue;
            }
            let chips = Omen::TOGGLES.into_iter().filter(|o| o.works_on() == on).map(|o| {
                let name = game_name(o.name());
                let short = [
                    "Omen of the ",
                    "Omen of ",
                    "Presságio dos ",
                    "Presságio das ",
                    "Presságio do ",
                    "Presságio da ",
                    "Presságio de ",
                ]
                .iter()
                .find_map(|p| name.strip_prefix(p))
                .map(|rest| {
                    let mut c = rest.chars();
                    c.next().map(|f| f.to_uppercase().chain(c).collect::<String>()).unwrap_or_default()
                })
                .unwrap_or_else(|| name.clone());
                choice(
                    ElementId::Name(format!("cr-omen:{o:?}").into()),
                    short,
                    omens.contains(&o),
                    cx.listener(move |this, _, _, cx| this.craft_toggle_omen(o, cx)),
                )
            });
            list = list.child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(8.))
                    .child(small(label, theme::FAINT).w(px(86.)).flex_none().pt(px(4.)))
                    .child(div().flex_1().flex().flex_wrap().gap(px(4.)).children(chips)),
            );
        }
        p.child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(section_title(i18n::game_word_plural("omen")))
                .child(small(tr!("on until the orb they change is used"), theme::FAINT)),
        )
        .child(list)
    }

    /// What the steps used up, and what it would have cost at poe.ninja's prices.
    fn craft_spent(&mut self, cx: &mut Context<Self>) -> Option<Div> {
        let s = self.pages.craft.session.as_ref()?;
        if s.spent.is_empty() {
            return None;
        }
        let spent = s.spent.clone();
        let steps = s.steps();
        let st = self.state.read(cx);
        let mut total = 0.0;
        let mut priced = true;
        let rows: Vec<Div> = spent
            .iter()
            .map(|(name, n)| {
                let value = st.market.divine_by_name(name).map(|v| v * f64::from(*n));
                match value {
                    Some(v) => total += v,
                    None => priced = false,
                }
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        div()
                            .w(px(36.))
                            .flex_none()
                            .font_family(theme::FONT_MONO)
                            .text_size(px(12.))
                            .child(format!("{n}×")),
                    )
                    .child(div().flex_1().text_size(px(12.)).child(game_name(name)))
                    .children(value.map(|v| small(value_label(v, st.market.rates), theme::MUTED)))
            })
            .collect();
        let rates = st.market.rates;
        Some(
            panel()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(section_title(tr!("Used so far")))
                        .child(small(tr!("{} steps", steps), theme::FAINT))
                        .child(div().flex_1())
                        .when(total > 0.0, |d| {
                            d.child(
                                div()
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(theme::GOLD))
                                    .child(if priced {
                                        tr!("≈ {}", value_label(total, rates))
                                    } else {
                                        tr!("≥ {}", value_label(total, rates))
                                    }),
                            )
                        }),
                )
                .children(rows),
        )
    }

    /// Every modifier the item kind can roll, by group with its tiers, and the odds of the picked orb.
    fn craft_pool(&mut self, pt: Option<&PtDicts>, cx: &mut Context<Self>) -> Div {
        let filter = self.search_input(MOD_KEY, tr!("Filter modifiers…"), cx);
        let query = self.query(MOD_KEY, cx).trim().to_lowercase();
        let c = &mut self.pages.craft;
        let Some(s) = c.session.as_ref() else { return div() };
        let item = s.item.clone();
        let kind = item.kind();
        let natural = OddsFor::natural(&item);
        let usable = |o: OddsFor| item.check(&o.action(c.grade), &c.omens).is_ok();
        let odds_for = c.odds_for.filter(|o| usable(*o)).unwrap_or(natural);
        let action = odds_for.action(c.grade);
        let key: OddsKey =
            (s.version, item.ilvl, item.base.clone(), action.clone(), c.omens.clone(), c.targets.clone());
        if c.odds.as_ref().is_none_or(|(k, _)| *k != key) {
            let targets: HashSet<usize> = c.targets.iter().copied().collect();
            let odds = item.odds(&action, &c.omens, &targets);
            c.odds = Some((key, odds));
        }
        let odds = c.odds.as_ref().and_then(|(_, o)| o.clone());
        let targets = c.targets.clone();
        let open = c.open.clone();
        let grade = c.grade;
        let omens = c.omens.clone();

        let chooser = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(4.))
            .child(small(tr!("Odds for"), theme::FAINT).pr(px(4.)))
            .children(OddsFor::ALL.map(|o| {
                let ok = item.check(&o.action(grade), &omens).is_ok();
                choice(
                    ElementId::Name(format!("cr-odds:{o:?}").into()),
                    game_name(&o.action(grade).item_name(kind)),
                    o == odds_for,
                    cx.listener(move |this, _, _, cx| {
                        this.pages.craft.odds_for = Some(o);
                        cx.notify();
                    }),
                )
                .when(!ok, |d| d.opacity(0.5))
            }));
        let orb_name = game_name(&action.item_name(kind));
        let summary = match (&odds, targets.is_empty()) {
            (None, _) => small(tr!("{} can't be used on the item now.", orb_name), theme::WARN),
            (Some(_), true) => {
                small(tr!("Click a tier's ☆ to make it a target, with the better tiers of its group."), theme::MUTED)
            }
            (Some(o), false) => div()
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(theme::GOLD))
                .child(tr!("{}: {} to add a target", orb_name, percent(o.any))),
        };
        let sampled = odds.as_ref().is_some_and(|o| !o.exact);

        let fams: HashSet<&str> =
            item.mods.iter().filter_map(|m| m.def()).flat_map(|d| d.fam.iter().map(String::as_str)).collect();
        let mods = &craft::data().mods;
        let mut list = div().flex().flex_col().gap(px(1.));
        for affix in [PREFIX, SUFFIX] {
            let title = if affix == PREFIX { tr!("Prefixes") } else { tr!("Suffixes") };
            let groups: Vec<usize> = (0..kind.groups.len())
                .filter(|&g| kind.groups[g].affix == affix)
                .filter(|&g| {
                    query.is_empty()
                        || kind.groups[g].tiers.iter().any(|&(id, _)| {
                            game_ranged(&mods[id].text, pt).join(" ").to_lowercase().contains(&query)
                                || mods[id].name.to_lowercase().contains(&query)
                        })
                })
                .collect();
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .pt(px(6.))
                    .child(section_title(title))
                    .child(small(groups.len().to_string(), theme::FAINT))
                    .child(div().flex_1())
                    .child(small(tr!("chance"), theme::FAINT).w(px(56.)).flex_none()),
            );
            for g in groups {
                let group = &kind.groups[g];
                let rollable: Vec<(usize, u32)> =
                    group.tiers.iter().copied().filter(|&(id, _)| mods[id].lvl <= item.ilvl).collect();
                let best = rollable.first().or(group.tiers.last()).map(|&(id, _)| id).unwrap_or(group.tiers[0].0);
                let chance: f64 =
                    group.tiers.iter().filter_map(|(id, _)| odds.as_ref().and_then(|o| o.per_mod.get(id))).sum();
                let on_item = mods[best].fam.iter().any(|f| fams.contains(f.as_str()));
                let target_tier = group.tiers.iter().rposition(|(id, _)| targets.contains(id));
                let is_open = open.contains(&g);
                let text = game_ranged(&mods[best].text, pt).join(" / ");
                let span = match (rollable.first(), rollable.len()) {
                    (Some(&(id, _)), n) if n > 0 => {
                        let (t, of) = kind.tier(id).unwrap_or((1, 1));
                        if t == of { format!("T{t}") } else { format!("T{t}–T{of}") }
                    }
                    _ => tr!("item level too low").to_string(),
                };
                let row = div()
                    .id(ElementId::Name(format!("cr-g:{g}").into()))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .min_h(px(22.))
                    .px(px(4.))
                    .rounded(px(3.))
                    .cursor_pointer()
                    .hover(|d| d.bg(rgba(theme::with_alpha(theme::PANEL_HI, 0.8))))
                    .child(small(if is_open { "▾" } else { "▸" }, theme::FAINT).w(px(10.)).flex_none())
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .text_size(px(12.))
                            .text_color(rgb(if rollable.is_empty() || on_item { theme::FAINT } else { theme::TEXT }))
                            .child(text),
                    )
                    .when_some(target_tier, |d, t| d.child(chip(format!("★ T{}+", t + 1), theme::GOLD)))
                    .when(on_item, |d| d.child(chip(tr!("on item"), theme::MUTED)))
                    .child(small(span, theme::FAINT).flex_none())
                    .child(
                        div()
                            .w(px(56.))
                            .flex_none()
                            .font_family(theme::FONT_MONO)
                            .text_size(px(11.))
                            .text_color(rgb(if chance > 0.0 { theme::ACCENT_HI } else { theme::FAINT }))
                            .child(percent(chance)),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let open = &mut this.pages.craft.open;
                        if !open.remove(&g) {
                            open.insert(g);
                        }
                        cx.notify();
                    }));
                list = list.child(row);
                if is_open {
                    let total: u32 = rollable.iter().map(|&(_, w)| w).sum();
                    for (t, &(id, w)) in group.tiers.iter().enumerate() {
                        let d = &mods[id];
                        let can = d.lvl <= item.ilvl;
                        let star = targets.contains(&id);
                        let p = odds.as_ref().and_then(|o| o.per_mod.get(&id)).copied().unwrap_or(0.0);
                        list = list.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .pl(px(16.))
                                .min_h(px(20.))
                                .text_size(px(11.))
                                .text_color(rgb(if can { theme::MUTED } else { theme::FAINT }))
                                .child(
                                    div()
                                        .id(ElementId::Name(format!("cr-star:{id}").into()))
                                        .w(px(14.))
                                        .flex_none()
                                        .cursor_pointer()
                                        .text_color(rgb(if star { theme::GOLD } else { theme::FAINT }))
                                        .hover(|s| s.text_color(rgb(theme::GOLD)))
                                        .child(if star { "★" } else { "☆" })
                                        .on_click(cx.listener(move |this, _, _, cx| this.craft_target(id, cx))),
                                )
                                .child(
                                    div()
                                        .w(px(24.))
                                        .flex_none()
                                        .text_color(rgb(tier_color(t as u8 + 1)))
                                        .child(format!("T{}", t + 1)),
                                )
                                .child(div().w(px(46.)).flex_none().child(tr!("lvl {}", d.lvl)))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.))
                                        .text_color(rgb(if can { theme::TEXT } else { theme::FAINT }))
                                        .child(game_ranged(&d.text, pt).join(" / ")),
                                )
                                .child(div().w(px(40.)).flex_none().font_family(theme::FONT_MONO).child(
                                    if can && total > 0 {
                                        percent(f64::from(w) / f64::from(total))
                                    } else {
                                        "—".into()
                                    },
                                ))
                                .child(
                                    div()
                                        .w(px(56.))
                                        .flex_none()
                                        .font_family(theme::FONT_MONO)
                                        .text_color(rgb(if p > 0.0 { theme::ACCENT_HI } else { theme::FAINT }))
                                        .child(percent(p)),
                                ),
                        );
                    }
                }
            }
        }
        panel()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(section_title(tr!("Modifier pool")))
                    .child(small(game_name(&item.base), theme::FAINT))
                    .child(div().flex_1())
                    .child(div().w(px(200.)).child(filter)),
            )
            .child(chooser)
            .child(summary)
            .when(sampled, |d| {
                d.child(small(
                    tr!("Counted over 4000 tries (four modifiers have too many ways to count)."),
                    theme::FAINT,
                ))
            })
            .child(small(
                tr!("Open a group for its tiers: level, share of the group's weight and chance."),
                theme::FAINT,
            ))
            .child(list)
    }
}
