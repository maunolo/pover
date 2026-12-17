//! Crafting page: try currency, essences, omens and abyssal bones on an item without spending any, and see the odds
//! of the next step for every modifier it can roll (`pover_core::craft`).
//!
//! The currency is on the left, the item in the middle and its modifier pool on the right. A click on a currency
//! picks it (the pool shows its odds); a double click, or a drag onto the item, uses it.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, AppContext, ClickEvent, Context, Div, ElementId, Entity, Focusable, FontWeight,
    InteractiveElement, IntoElement, ObjectFit, ParentElement, Render, SharedString, Stateful,
    StatefulInteractiveElement, Styled, StyledImage, StyledText, Window, div, img, px, rgb, rgba,
};
use pover_core::augment;
use pover_core::craft::{
    self, Action, Bone, Catalyst, CraftItem, CraftMod, Crafted, Defence, DefenceSource, Element, Faction, Grade,
    KindDef, Mark, MetaRune, Odds, Omen, OmenFor, PREFIX, Rarity, Rng, SUFFIX, Session, Vaal,
};
use pover_core::i18n::{self, Lang};
use pover_core::item::ParsedItem;
use pover_core::item_lang::PtDicts;
use pover_core::mod_regex::attr_label;
use pover_core::ninja::value_label;
use pover_core::tr;
use pover_core::trade::format_number;

use crate::images::Picture;
use crate::theme;
use crate::ui::build::dropdown;
use crate::ui::builder::group_name;
use crate::ui::icons;
use crate::ui::item::rarity_color;
use crate::ui::main_window::{MainWindow, Tab};
use crate::ui::price::augment_color;
use crate::ui::text_input::TextInput;
use crate::ui::widgets::{
    OnClick, button, chip, choice, highlighted, link, menu_panel, panel, picture_select_box, primary_button,
    section_title, tip, type_icon,
};

const ILVL_KEY: &str = "craft-ilvl";
const TYPE_KEY: &str = "craft-type";
const BASE_KEY: &str = "craft-base";
const MOD_KEY: &str = "craft-mods";
/// The modifier editor's value fields: "craft-val-0", "craft-val-1"…
const VALUE_KEY: &str = "craft-val-";
/// The Build page's, likewise.
const BUILD_VALUE_KEY: &str = "pob-val-";
const DEFAULT_ILVL: u32 = 82;

pub(crate) const DESECRATED: u32 = 0xd88a6a;
const FRACTURED: u32 = 0xc9a66b;
pub(crate) const ESSENCE: u32 = 0xb48ad8;
const ENCHANT: u32 = 0x9fb8e8;
/// The game's colour for implicit modifiers, as the Build page's item cards draw them.
const IMPLICIT: u32 = 0x8ea8ff;
pub(crate) const CORRUPTED: u32 = 0xd25b5b;
const QUALITY: u32 = 0x8fc7a0;
/// Forgemarks, Bloodmarks and Bloodforged modifiers.
pub(crate) const MARK: u32 = 0xe0707a;
/// The lines socketed augments add, as the price check draws runes.
const RUNE: u32 = 0x9fd3e6;

/// Most tries of "Repeat until targets".
const REPEAT_MAX: u32 = 1000;

/// Side of a currency slot, and of its picture.
const SLOT: f32 = 44.;
const SLOT_ICON: f32 = 36.;

/// Most base pictures the base menu asks for at once (Body Armours have over 300 bases).
const MENU_PICTURES: usize = 80;

/// The attributes in the order the base menu's chips show them.
const ATTR_ORDER: [&str; 7] = ["str", "dex", "int", "str_dex", "str_int", "dex_int", "str_dex_int"];

/// The item picker's menus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CraftMenu {
    Type,
    Base,
}

impl CraftMenu {
    /// Its search field's key and placeholder.
    fn search(self) -> (&'static str, &'static str) {
        match self {
            CraftMenu::Type => (TYPE_KEY, tr!("Search item types…")),
            CraftMenu::Base => (BASE_KEY, tr!("Search bases…")),
        }
    }
}

/// What the pool can show the odds of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OddsFor {
    Transmutation,
    Augmentation,
    Regal,
    Alchemy,
    Exalted,
    Chaos,
    /// An abyssal bone: the choices offered when its modifier is revealed.
    Bone(Bone),
    /// The Reforging Bench: what the item's marks become.
    Reforge,
}

impl OddsFor {
    const ORBS: [OddsFor; 6] = [
        OddsFor::Transmutation,
        OddsFor::Augmentation,
        OddsFor::Regal,
        OddsFor::Alchemy,
        OddsFor::Exalted,
        OddsFor::Chaos,
    ];

    /// The orbs, the bones of items that take them, and the Reforging Bench when the item has a mark.
    fn choices(item: &CraftItem) -> Vec<OddsFor> {
        let mut out = Self::ORBS.to_vec();
        if item.kind().bone().is_some() {
            out.extend(Bone::ALL.map(OddsFor::Bone));
        }
        if has_marks(item) {
            out.push(OddsFor::Reforge);
        }
        out
    }

    fn action(self, grade: Grade) -> Action {
        match self {
            OddsFor::Transmutation => Action::Transmutation(grade),
            OddsFor::Augmentation => Action::Augmentation(grade),
            OddsFor::Regal => Action::Regal(grade),
            OddsFor::Alchemy => Action::Alchemy,
            OddsFor::Exalted => Action::Exalted(grade),
            OddsFor::Chaos => Action::Chaos(grade),
            OddsFor::Bone(b) => Action::Desecrate(b),
            OddsFor::Reforge => Action::Reforge,
        }
    }

    /// The odds a picked currency shows, if it has some.
    fn of(action: &Action) -> Option<OddsFor> {
        Some(match action {
            Action::Transmutation(_) => OddsFor::Transmutation,
            Action::Augmentation(_) => OddsFor::Augmentation,
            Action::Regal(_) => OddsFor::Regal,
            Action::Alchemy => OddsFor::Alchemy,
            Action::Exalted(_) => OddsFor::Exalted,
            Action::Chaos(_) => OddsFor::Chaos,
            Action::Desecrate(b) => OddsFor::Bone(*b),
            Action::Reforge => OddsFor::Reforge,
            _ => return None,
        })
    }

    /// The orb a crafter would use next on an item like this (the Reforging Bench once it has a mark).
    fn natural(item: &CraftItem) -> OddsFor {
        if has_marks(item) {
            return OddsFor::Reforge;
        }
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

/// The orbs, in the version picked, with the Vaal Orb and Hinekora's Lock.
fn orbs(grade: Grade) -> [Action; 11] {
    [
        Action::Transmutation(grade),
        Action::Augmentation(grade),
        Action::Regal(grade),
        Action::Alchemy,
        Action::Exalted(grade),
        Action::Chaos(grade),
        Action::Annulment,
        Action::Divine,
        Action::Fracturing,
        Action::Vaal,
        Action::Lock,
    ]
}

/// Vaal currency from Atziri's Temple, for corrupted items.
const TEMPLE: [Action; 2] = [Action::Architect, Action::Sacrifice];

/// The item has a mark the Reforging Bench can reforge (not one a Fracturing Orb fractured).
fn has_marks(item: &CraftItem) -> bool {
    item.mods.iter().any(|m| m.mark.is_some() && !m.fractured)
}

/// A mark's keyword in the game client's language.
fn mark_name(mark: Mark) -> String {
    i18n::game_word(match mark {
        Mark::Forge(Grade::Normal) => "forgemark",
        Mark::Forge(Grade::Greater) => "greater_forgemark",
        Mark::Forge(Grade::Perfect) => "perfect_forgemark",
        Mark::Upgrade => "upgrading_forgemark",
        Mark::Blood(_) => "bloodmark",
    })
}

/// The Bloodvial of a Bloodforged modifier's faction ("karui" → "Bloodvial of Komaki").
fn vial_of(blood: &str) -> Option<&'static str> {
    Faction::ALL.into_iter().find(|f| f.id() == blood).map(Faction::vial_name)
}

/// What a step is called: the currency it uses, or the Reforging Bench.
fn action_label(action: &Action, kind: &KindDef) -> String {
    match action {
        Action::Reforge => i18n::game_word("reforging_bench"),
        a => game_name(&a.item_name(kind)),
    }
}

/// How a currency is used, for the tooltips.
fn how_to_use(action: &Action) -> &'static str {
    match action {
        Action::Mark(..) => tr!("Drag it onto a modifier, or click it and then the modifier."),
        _ => tr!("Double-click it, or drag it onto the item, to use it."),
    }
}

/// What a currency does, for those whose name doesn't say it.
fn action_note(action: &Action) -> Option<&'static str> {
    Some(match action {
        Action::Catalyst(c) => c.label(),
        Action::Flux(_) => tr!("Turns one random resistance modifier of another element into this one."),
        Action::Rune(name) if name == MetaRune::SerlesTriumph.name() => {
            tr!("+1 suffix modifier allowed on a rare item.")
        }
        Action::Rune(name) if name == MetaRune::AstridsCreativity.name() => {
            tr!("The item can have 1 more crafted modifier.")
        }
        Action::Artificer => tr!("Adds an augment socket, up to the most the base can have."),
        Action::Vaal => tr!(
            "Corrupts the item: nothing more, 1 to 3 modifiers replaced, an enchantment, or an outcome of the item type. 25% each, a community estimate."
        ),
        Action::Lock => tr!("The item foresees the result of the next currency used on it: pick one to see it."),
        Action::Architect => tr!(
            "Corrupts a corrupted item again: one more enchantment, or the item is destroyed. 50% each, a community estimate."
        ),
        Action::Sacrifice => tr!(
            "On a corrupted rare item: one of its corruption enchantments gets larger values, and a random modifier (not fractured) is removed."
        ),
        Action::Mark(Mark::Forge(Grade::Normal), _) => tr!(
            "A Forgemark takes the place of a modifier of your choice. The Reforging Bench turns it into a fractured modifier of the same side (a guess: the game doesn't say)."
        ),
        Action::Mark(Mark::Forge(Grade::Greater), _) => tr!(
            "A Greater Forgemark takes the place of a modifier of your choice. The Reforging Bench turns it into a fractured modifier of level 35 or more, of the same side (a guess: the game doesn't say)."
        ),
        Action::Mark(Mark::Forge(Grade::Perfect), _) => tr!(
            "A Perfect Forgemark takes the place of a modifier of your choice. The Reforging Bench turns it into a fractured modifier of level 50 or more, of the same side (a guess: the game doesn't say)."
        ),
        Action::Mark(Mark::Upgrade, _) => tr!(
            "An Upgrading Forgemark goes on a modifier of your choice: the Reforging Bench makes it one tier better, fractured. Items up to level 35."
        ),
        Action::Mark(Mark::Blood(_), _) => tr!(
            "A Bloodmark takes the place of a suffix of your choice. The Reforging Bench turns it into a fractured Bloodforged modifier, each as likely. One per item, from item level 65."
        ),
        Action::Reforge => tr!(
            "Every mark becomes a fractured modifier. Marks only go on rare items with no fractured modifier, so the item takes no more."
        ),
        _ => return None,
    })
}

/// What a Vaal Orb did to the item: "Vaal Orb: a socket added".
fn vaal_text(v: Vaal) -> String {
    let what = match v {
        Vaal::Nothing => tr!("corrupted, nothing else changed").to_string(),
        Vaal::Rerolled(n) => tr!("{} modifiers replaced by new ones", n),
        Vaal::Enchanted => tr!("an enchantment added").to_string(),
        Vaal::Socket => tr!("a socket added").to_string(),
        Vaal::Quality => tr!("quality raised, up to 23%").to_string(),
        Vaal::Added => tr!("a modifier added past the limit").to_string(),
        Vaal::Removed => tr!("a modifier removed").to_string(),
    };
    format!("{}: {what}", game_name("Vaal Orb"))
}

/// The same orb in another version (Greater, Perfect).
fn regrade(action: &Action, g: Grade) -> Action {
    match action {
        Action::Transmutation(_) => Action::Transmutation(g),
        Action::Augmentation(_) => Action::Augmentation(g),
        Action::Regal(_) => Action::Regal(g),
        Action::Exalted(_) => Action::Exalted(g),
        Action::Chaos(_) => Action::Chaos(g),
        other => other.clone(),
    }
}

type OddsKey = (u64, u32, String, Action, BTreeSet<Omen>, BTreeSet<usize>);
type Pics = HashMap<Picture, PathBuf>;
/// A change made by hand, for the demos.
#[cfg(debug_assertions)]
type HandEdit = Box<dyn Fn(&CraftItem, &mut Rng) -> Result<CraftItem, &'static str>>;

/// How the pool's ＋ puts a modifier on the item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum AddAs {
    #[default]
    Normal,
    Fractured,
    Desecrated,
}

/// Where the hand editor works: the Crafting page's item, or an item the build wears (the Build page).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Host {
    Craft,
    Build,
}

impl Host {
    /// The modifier editor's value fields: "craft-val-0", "pob-val-0"…
    fn value_prefix(self) -> &'static str {
        match self {
            Host::Craft => VALUE_KEY,
            Host::Build => BUILD_VALUE_KEY,
        }
    }
}

/// What is open in a hand editor.
#[derive(Default)]
pub(crate) struct HandState {
    /// The modifier whose editor is open, with the item's version then: any other change closes it.
    pub editing: Option<(usize, u64)>,
    /// The socket whose augment list is open, likewise.
    socket_open: Option<(usize, u64)>,
    add_as: AddAs,
    /// Pool groups showing their tiers.
    pub open: HashSet<usize>,
}

/// The groups of the currency list's rune list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AugmentGroup {
    Rune,
    SoulCore,
    Idol,
    /// The rest: Abyssal Eyes, the Runes of Aldur and the like.
    Other,
}

impl AugmentGroup {
    const ALL: [AugmentGroup; 4] =
        [AugmentGroup::Rune, AugmentGroup::SoulCore, AugmentGroup::Idol, AugmentGroup::Other];

    /// The group of an augment kind ("Soul Core").
    fn of(kind: &str) -> Self {
        match kind {
            "Rune" => AugmentGroup::Rune,
            "Soul Core" => AugmentGroup::SoulCore,
            "Idol" => AugmentGroup::Idol,
            _ => AugmentGroup::Other,
        }
    }

    fn label(self) -> String {
        match self {
            AugmentGroup::Rune => i18n::game_word_plural("rune"),
            AugmentGroup::SoulCore => i18n::game_word_plural("soul_core"),
            AugmentGroup::Idol => i18n::game_word_plural("idol"),
            AugmentGroup::Other => tr!("Other").to_string(),
        }
    }
}

/// What an augment adds on items of this class, in the game client's words ("+14% to Fire Resistance").
fn augment_effect(name: &str, cls: &str, pt: Option<&PtDicts>) -> Vec<String> {
    let Some(a) = augment::all().iter().find(|a| a.name == name) else { return Vec::new() };
    let lines: Vec<String> =
        augment::lines_on(a, cls).into_iter().filter(|l| !l.contains('[')).map(str::to_string).collect();
    game_lines(&lines, pt)
}

/// What the page holds while the window lives. Nothing is saved.
pub(crate) struct CraftState {
    pub kind: usize,
    pub session: Option<Session>,
    pub grade: Grade,
    pub omens: BTreeSet<Omen>,
    /// The currency picked with a click.
    pub selected: Option<Action>,
    /// What the odds are for; `None` follows the item.
    pub odds_for: Option<OddsFor>,
    /// Modifiers wanted (a tier and the better ones of its group).
    pub targets: BTreeSet<usize>,
    /// The modifier editor, the socket list open, "Add as" and the pool groups open.
    pub hand: HandState,
    /// The group of augments the currency list's rune list shows (`None`: all).
    rune_group: Option<AugmentGroup>,
    /// The item picker's menu open.
    pub menu: Option<CraftMenu>,
    /// The menu a click outside just closed, so a click on its box doesn't open it again.
    menu_closed: Option<(CraftMenu, Instant)>,
    /// The kind whose bases the base menu lists; `None` lists every attribute's.
    base_filter: Option<usize>,
    /// Enter picked in a menu's search field: the page takes the keyboard back when it draws next.
    pub refocus: bool,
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
            selected: None,
            odds_for: None,
            targets: BTreeSet::new(),
            hand: HandState::default(),
            rune_group: None,
            menu: None,
            menu_closed: None,
            base_filter: None,
            refocus: false,
            rng: Rng::from_time(),
            odds: None,
        }
    }
}

pub(crate) fn pt_game() -> bool {
    i18n::game_lang() == Lang::Pt
}

/// An item, currency or class name as the game client writes it.
pub(crate) fn game_name(en: &str) -> String {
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
pub(crate) fn game_lines(lines: &[String], pt: Option<&PtDicts>) -> Vec<String> {
    match pt.filter(|d| d.has_stats()) {
        Some(d) => lines.iter().map(|l| d.pt_stat(l, None)).collect(),
        None => lines.to_vec(),
    }
}

/// Lines with their roll ranges, in the game client's language when its lists are loaded.
pub(crate) fn game_ranged(text: &[String], pt: Option<&PtDicts>) -> Vec<String> {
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

pub(crate) fn tier_color(tier: u8) -> u32 {
    match tier {
        1 => theme::GOLD,
        2 | 3 => theme::GOOD,
        _ => theme::MUTED,
    }
}

pub(crate) fn affix_tag(affix: u8) -> &'static str {
    if affix == PREFIX { tr!("P") } else { tr!("S") }
}

fn lord_name(lord: &str) -> &'static str {
    match lord {
        "amanamu" => "Amanamu",
        "kurgal" => "Kurgal",
        "ulaman" => "Ulaman",
        _ => "",
    }
}

/// The key of the modifier editor's field for the value at `j`.
fn value_key(host: Host, j: usize) -> String {
    format!("{}{j}", host.value_prefix())
}

/// A roll range as a value field's placeholder: "80–89".
fn range_text((lo, hi, dec): (f64, f64, usize)) -> String {
    format!("{}–{}", craft::format_value(lo, dec), craft::format_value(hi, dec))
}

/// A defence's value as the item shows it: "898", "26%" (block).
fn defence_text(d: Defence, v: f64) -> String {
    if d == Defence::Block { format!("{}%", format_number(v)) } else { format_number(v) }
}

/// What a source adds to a defence: "+86 Armour", "−3% Block chance".
fn gain_text(d: Defence, v: f64) -> String {
    let sign = if v < 0.0 { "−" } else { "+" };
    format!("{sign}{} {}", defence_text(d, v.abs()), i18n::game_word(d.word()))
}

/// What a source adds to the item's defences, in one line: "+86 Armour · +12 Energy Shield".
fn gains_text(gains: &[(Defence, f64)]) -> String {
    gains.iter().map(|&(d, v)| gain_text(d, v)).collect::<Vec<_>>().join(" · ")
}

/// A small square button of a stepper: "−", "+", "✕". Dimmed when it does nothing; its click doesn't reach the row.
pub(crate) fn step_button(
    id: impl Into<ElementId>,
    glyph: &'static str,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    div()
        .id(id.into())
        .size(px(20.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(3.))
        .border_1()
        .border_color(rgb(theme::BORDER))
        .bg(rgb(theme::PANEL_HI))
        .text_size(px(12.))
        .text_color(rgb(theme::MUTED))
        .when(!enabled, |d| d.opacity(0.4))
        .cursor_pointer()
        .hover(|d| d.border_color(rgb(theme::BORDER_HI)).text_color(rgb(theme::TEXT)))
        .child(glyph)
        .on_click(move |e, w, cx| {
            cx.stop_propagation();
            on_click(e, w, cx);
        })
}

/// A line of the item's properties: a faint label and what it holds.
fn prop_row(label: impl Into<SharedString>, body: impl IntoElement) -> Div {
    div()
        .flex()
        .items_start()
        .gap(px(6.))
        .child(small(label, theme::FAINT).w(px(56.)).flex_none().pt(px(3.)))
        .child(div().flex_1().min_w(px(0.)).child(body))
}

/// An omen's name without "Omen of": "Sinistral Exaltation".
fn short_omen(name: &str) -> String {
    const PREFIXES: [&str; 7] = [
        "Omen of the ",
        "Omen of ",
        "Presságio dos ",
        "Presságio das ",
        "Presságio do ",
        "Presságio da ",
        "Presságio de ",
    ];
    PREFIXES
        .iter()
        .find_map(|p| name.strip_prefix(p))
        .map(|rest| {
            let mut c = rest.chars();
            c.next().map(|f| f.to_uppercase().chain(c).collect::<String>()).unwrap_or_default()
        })
        .unwrap_or_else(|| name.to_string())
}

// ---------------------------------------------------------------- pictures, tooltips, dragging

fn currency_pic(pics: &Pics, en: &str) -> Option<PathBuf> {
    pics.get(&Picture::Currency(en.to_string())).cloned()
}

/// A few letters of a currency's name, shown until its picture is there: "Exa", "Bod".
fn initials(en: &str) -> String {
    // Omens look alike: a mark, not letters.
    if en.starts_with("Omen of") {
        return "✦".into();
    }
    const SKIP: [&str; 8] = ["Orb", "of", "the", "Greater", "Perfect", "Lesser", "Omen", "Essence"];
    en.split_whitespace().find(|w| !SKIP.contains(w)).unwrap_or(en).chars().take(3).collect()
}

/// A chance for the summary line, 0% included.
fn chance_text(p: f64) -> String {
    if p <= 0.0 { "0%".into() } else { percent(p) }
}

/// A currency's picture, or a few letters of its name.
fn icon(file: Option<PathBuf>, en: &str, size: f32) -> AnyElement {
    let letters = SharedString::from(initials(en));
    let fallback =
        move || div().text_size(px(10.)).text_color(rgb(theme::MUTED)).child(letters.clone()).into_any_element();
    match file {
        Some(f) => {
            img(f).size(px(size)).flex_none().object_fit(ObjectFit::Contain).with_fallback(fallback).into_any_element()
        }
        None => fallback(),
    }
}

/// A currency dragged onto the item.
#[derive(Debug, Clone)]
struct Dragged(Action);

/// What follows the mouse while a currency is dragged.
struct DragIcon {
    file: Option<PathBuf>,
    name: String,
}

impl Render for DragIcon {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size(px(SLOT))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(6.))
            .border_1()
            .border_color(rgb(theme::ACCENT))
            .bg(rgba(theme::with_alpha(theme::PANEL_HI, 0.9)))
            .font_family(theme::FONT_UI)
            .child(icon(self.file.clone(), &self.name, SLOT_ICON))
    }
}

// ---------------------------------------------------------------- the item picker's menus

/// Where `query` (lower case) is in `text`, to light it up; `None` when lower case changes the text's length.
fn find_ci(text: &str, query: &str) -> Option<Range<usize>> {
    if query.is_empty() {
        return None;
    }
    let lower = text.to_lowercase();
    if lower.len() != text.len() {
        return None;
    }
    lower.find(query).map(|at| at..at + query.len())
}

/// A row of the item type menu.
struct TypeRow {
    cls: &'static str,
    group: &'static str,
    label: String,
    hit: Option<Range<usize>>,
    bases: usize,
}

/// The item types matching `query` (lower case), by group, with their base counts.
fn craft_type_rows(query: &str) -> Vec<TypeRow> {
    let kinds = &craft::data().kinds;
    let mut groups: Vec<&str> = Vec::new();
    let mut rows: Vec<TypeRow> = Vec::new();
    for k in kinds {
        if !groups.contains(&k.group.as_str()) {
            groups.push(&k.group);
        }
        match rows.iter_mut().find(|r| r.cls == k.cls) {
            Some(r) => r.bases += k.bases.len(),
            None => {
                let label = class_name(&k.cls);
                rows.push(TypeRow {
                    cls: &k.cls,
                    group: &k.group,
                    hit: find_ci(&label, query),
                    label,
                    bases: k.bases.len(),
                });
            }
        }
    }
    rows.retain(|r| query.is_empty() || r.label.to_lowercase().contains(query) || r.cls.to_lowercase().contains(query));
    rows.sort_by_key(|r| groups.iter().position(|g| *g == r.group));
    rows
}

/// A row of the base menu.
struct BaseRow {
    kind: usize,
    base: &'static str,
    label: String,
    hit: Option<Range<usize>>,
}

/// The kinds of the item's class told apart by attribute, in the chips' order; none for jewels (each is its own
/// kind) and classes without attributes.
fn attr_variants(kind: usize) -> Vec<usize> {
    let kinds = &craft::data().kinds;
    let cls = &kinds[kind].cls;
    let mut out: Vec<usize> = (0..kinds.len()).filter(|&i| kinds[i].cls == *cls && !kinds[i].attr.is_empty()).collect();
    out.sort_by_key(|&i| ATTR_ORDER.iter().position(|a| *a == kinds[i].attr));
    out
}

/// The bases the base menu lists for `query` (lower case): those of the kind `filter` names, or (with `None`, or
/// while typing) those of every kind of the item's class, the item's own first. Jewels list every jewel.
fn craft_base_rows(kind: usize, filter: Option<usize>, query: &str) -> Vec<BaseRow> {
    let kinds = &craft::data().kinds;
    let cls = &kinds[kind].cls;
    let variants = attr_variants(kind);
    let listed: Vec<usize> = match filter {
        _ if variants.is_empty() => (0..kinds.len()).filter(|&i| kinds[i].cls == *cls).collect(),
        Some(f) if query.is_empty() && variants.contains(&f) => vec![f],
        _ => std::iter::once(kind).chain(variants.into_iter().filter(|&i| i != kind)).collect(),
    };
    let mut rows = Vec::new();
    for k in listed {
        for b in &kinds[k].bases {
            let label = game_name(b);
            if query.is_empty() || label.to_lowercase().contains(query) || b.to_lowercase().contains(query) {
                rows.push(BaseRow { kind: k, base: b, hit: find_ci(&label, query), label });
            }
        }
    }
    rows
}

/// An attribute in short, for the base menu's chips and titles: "Str", "Str/Dex".
fn attr_short(k: &KindDef) -> String {
    match k.attr.as_str() {
        "str" => tr!("Str").to_string(),
        "dex" => tr!("Dex").to_string(),
        "int" => tr!("Int").to_string(),
        _ => kind_label(k),
    }
}

/// What the base box says under the base: its attribute, for the types that have one.
fn base_note(k: &KindDef) -> Option<SharedString> {
    (!k.attr.is_empty()).then(|| kind_label(k).into())
}

/// A base's picture, or its class's icon until the picture is there.
fn base_picture(file: Option<PathBuf>, cls: &str, size: f32) -> AnyElement {
    let frame = div()
        .size(px(size))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(3.))
        .border_1()
        .border_color(rgb(theme::BORDER))
        .bg(rgb(theme::BG));
    let icon = icons::icon(cls);
    let glyph = size * 0.6;
    match file {
        Some(f) => frame
            .child(
                img(f)
                    .size(px(size - 2.))
                    .object_fit(ObjectFit::Contain)
                    .with_fallback(move || type_icon(icon, glyph, theme::FAINT)),
            )
            .into_any_element(),
        None => frame.child(type_icon(icon, glyph, theme::FAINT)).into_any_element(),
    }
}

/// A group's title in a menu: "ARMOUR", "STR/DEX".
fn menu_head(text: SharedString) -> Div {
    div()
        .px(px(8.))
        .pt(px(6.))
        .pb(px(2.))
        .text_size(px(10.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(theme::FAINT))
        .child(SharedString::from(text.to_uppercase()))
}

/// The faint line at the bottom of a menu.
fn menu_foot(text: &str) -> Div {
    div()
        .pt(px(6.))
        .px(px(4.))
        .border_t_1()
        .border_color(rgb(theme::BORDER))
        .text_size(px(11.))
        .text_color(rgb(theme::FAINT))
        .child(text.to_string())
}

/// A row of the item picker's menus: an icon or picture, the name with the part typed lit, a faint note. `on` is
/// the one the item has; `top` is the one Enter picks.
fn pick_row(
    id: ElementId,
    lead: AnyElement,
    label: StyledText,
    note: Option<SharedString>,
    on: bool,
    top: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    div()
        .id(id)
        .min_h(px(26.))
        .px(px(8.))
        .py(px(3.))
        .flex()
        .items_center()
        .gap(px(8.))
        .rounded(px(4.))
        .cursor_pointer()
        .when(top && !on, |d| d.bg(rgb(theme::PANEL_HI)))
        .when(on, |d| d.bg(rgba(theme::with_alpha(theme::ACCENT, 0.12))))
        .hover(|d| d.bg(rgb(theme::PANEL_HI)))
        .child(lead)
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .truncate()
                .text_size(px(12.))
                .text_color(rgb(if on { theme::ACCENT_HI } else { theme::TEXT }))
                .child(label),
        )
        .children(note.map(|n| div().flex_none().text_size(px(11.)).text_color(rgb(theme::FAINT)).child(n)))
        .on_click(on_click)
}

impl MainWindow {
    fn craft_ilvl(&self, cx: &App) -> u32 {
        self.query(ILVL_KEY, cx).trim().parse::<u32>().ok().filter(|n| (1..=100).contains(n)).unwrap_or(DEFAULT_ILVL)
    }

    /// A new item of another kind, on `base` or the kind's first.
    fn craft_set_kind(&mut self, kind: usize, base: Option<String>, cx: &mut Context<Self>) {
        let c = &mut self.pages.craft;
        if c.kind == kind && c.session.is_some() {
            return;
        }
        c.kind = kind;
        c.targets.clear();
        c.hand.open.clear();
        self.craft_reset(base, cx);
    }

    /// An item type picked: the kind of that class with the item's attribute when it has one (Helmets Str/Dex →
    /// Gloves Str/Dex), else its first. The same class again changes nothing.
    fn craft_pick_type(&mut self, cls: &str, cx: &mut Context<Self>) {
        let kinds = &craft::data().kinds;
        let current = &kinds[self.pages.craft.kind];
        if current.cls == cls {
            return;
        }
        let same_attr = kinds.iter().position(|k| k.cls == cls && !k.attr.is_empty() && k.attr == current.attr);
        if let Some(kind) = same_attr.or_else(|| kinds.iter().position(|k| k.cls == cls)) {
            self.craft_set_kind(kind, None, cx);
        }
    }

    /// A base picked. One of the item's kind keeps its modifiers; one of another kind (attribute, jewel) starts a
    /// new item, since its modifier pool differs.
    fn craft_pick_base(&mut self, kind: usize, base: &str, cx: &mut Context<Self>) {
        if kind != self.pages.craft.kind {
            self.craft_set_kind(kind, Some(base.to_string()), cx);
            return;
        }
        if let Some(s) = self.pages.craft.session.as_mut()
            && s.item.base != base
        {
            // A base with room for fewer prefixes or suffixes than the item has (an Absent Amulet) starts over.
            if !s.item.fits_base(base) {
                self.craft_reset(Some(base.to_string()), cx);
                return;
            }
            s.item.base = base.to_string();
            s.version += 1;
        }
        cx.notify();
    }

    /// The search field of a menu of the item picker.
    fn craft_search(&mut self, menu: CraftMenu, cx: &mut Context<Self>) -> Entity<TextInput> {
        let (key, hint) = menu.search();
        self.search_input(key, hint, cx)
    }

    /// Opens a menu of the item picker with the cursor in its search field, or closes it. A click on its box right
    /// after a click outside closed it leaves it closed.
    fn craft_toggle_menu(&mut self, menu: CraftMenu, window: &mut Window, cx: &mut Context<Self>) {
        let c = &mut self.pages.craft;
        let just_closed = c.menu_closed.is_some_and(|(m, t)| m == menu && t.elapsed() < Duration::from_millis(300));
        c.menu_closed = None;
        if c.menu == Some(menu) {
            self.craft_close_menu(window, cx);
            return;
        }
        if just_closed {
            return;
        }
        c.menu = Some(menu);
        c.base_filter = Some(c.kind);
        let input = self.craft_search(menu, cx);
        self.set_query(menu.search().0, "", cx);
        window.focus(&input.focus_handle(cx));
        cx.notify();
    }

    /// Closes the menu open; the page takes the keyboard back from its search field (Ctrl+Z works again).
    pub(crate) fn craft_close_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(m) = self.pages.craft.menu.take() else { return };
        self.pages.craft.menu_closed = Some((m, Instant::now()));
        if self.craft_search(m, cx).focus_handle(cx).is_focused(window) {
            window.focus(&self.focus);
        }
        cx.notify();
    }

    /// Enter in a menu's search field picks its top row; in a value field of the modifier editor, the modifier takes
    /// the values typed.
    pub(crate) fn craft_search_submitted(&mut self, key: &str, cx: &mut Context<Self>) {
        if key.starts_with(VALUE_KEY) {
            self.hand_values_submitted(Host::Craft, cx);
            return;
        }
        if key.starts_with(BUILD_VALUE_KEY) {
            self.hand_values_submitted(Host::Build, cx);
            return;
        }
        let c = &self.pages.craft;
        let picked = match (c.menu, key) {
            (Some(CraftMenu::Type), TYPE_KEY) => {
                let query = self.query(TYPE_KEY, cx).trim().to_lowercase();
                let first = craft_type_rows(&query).into_iter().next();
                first.map(|r| self.craft_pick_type(r.cls, cx)).is_some()
            }
            (Some(CraftMenu::Base), BASE_KEY) => {
                let query = self.query(BASE_KEY, cx).trim().to_lowercase();
                let first = craft_base_rows(c.kind, c.base_filter, &query).into_iter().next();
                first.map(|r| self.craft_pick_base(r.kind, r.base, cx)).is_some()
            }
            _ => false,
        };
        if picked {
            let c = &mut self.pages.craft;
            c.menu_closed = c.menu.take().map(|m| (m, Instant::now()));
            c.refocus = true;
            cx.notify();
        }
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
        let used = craft::omens_used(&action, &c.omens, &session.item);
        match session.apply(&action, &c.omens, &mut c.rng) {
            Ok(_) => {
                // Omens are used up, as in game.
                for o in used {
                    c.omens.remove(&o);
                }
                cx.notify();
            }
            Err(why) => self.toast(why, theme::WARN, cx),
        }
    }

    /// Uses a currency `max` times, or (`until`) until the item has every target; one step to undo.
    fn craft_repeat(&mut self, action: Action, max: u32, until: bool, cx: &mut Context<Self>) {
        let c = &mut self.pages.craft;
        let Some(session) = c.session.as_mut() else { return };
        let used = craft::omens_used(&action, &c.omens, &session.item);
        let done = if until { c.targets.clone() } else { BTreeSet::new() };
        match session.repeat(&action, &c.omens, max, &done, &mut c.rng) {
            Ok(n) => {
                for o in used {
                    c.omens.remove(&o);
                }
                let (have, of) = session.item.targets_met(&done);
                if until && have == of {
                    self.toast(tr!("Every target after {} tries.", n), theme::GOOD, cx);
                } else if until {
                    self.toast(tr!("No luck after {} tries.", n), theme::WARN, cx);
                } else if n < max {
                    self.toast(tr!("Stopped after {} tries: it no longer works on the item.", n), theme::WARN, cx);
                }
                cx.notify();
            }
            Err(why) => self.toast(why, theme::WARN, cx),
        }
    }

    /// Picks a currency: the pool shows its odds.
    fn craft_select(&mut self, action: Action, cx: &mut Context<Self>) {
        let c = &mut self.pages.craft;
        if let Some(o) = OddsFor::of(&action) {
            c.odds_for = Some(o);
        }
        c.selected = Some(action);
        cx.notify();
    }

    /// Goes back one step; the omens it used up are on again.
    pub(crate) fn craft_undo(&mut self, cx: &mut Context<Self>) {
        let c = &mut self.pages.craft;
        let Some(omens) = c.session.as_mut().and_then(Session::undo) else { return };
        for o in omens {
            c.omens.retain(|x| !x.clashes_with(o));
            c.omens.insert(o);
        }
        cx.notify();
    }

    /// Takes the step undone again, with the same result.
    pub(crate) fn craft_redo(&mut self, cx: &mut Context<Self>) {
        let c = &mut self.pages.craft;
        let Some(omens) = c.session.as_mut().and_then(Session::redo) else { return };
        for o in omens {
            c.omens.remove(&o);
        }
        cx.notify();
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
                    c.hand.open.clear();
                }
                c.kind = it.kind;
                c.session = Some(Session::new(it));
                c.odds_for = None;
                c.selected = None;
                c.menu = None;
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

    // ------------------------------------------------------------ changes by hand

    fn hand(&self, host: Host) -> &HandState {
        match host {
            Host::Craft => &self.pages.craft.hand,
            Host::Build => &self.pages.pob_hand.hand,
        }
    }

    fn hand_mut(&mut self, host: Host) -> &mut HandState {
        match host {
            Host::Craft => &mut self.pages.craft.hand,
            Host::Build => &mut self.pages.pob_hand.hand,
        }
    }

    /// The item changed by hand, and its version: a number every change to it changes.
    fn hand_item(&self, host: Host) -> Option<(&CraftItem, u64)> {
        match host {
            Host::Craft => self.pages.craft.session.as_ref().map(|s| (&s.item, s.version)),
            Host::Build => self.pages.pob_hand.current(),
        }
    }

    /// The modifier whose editor is open, while the item is as it was when it opened.
    pub(crate) fn hand_editing(&self, host: Host) -> Option<usize> {
        let version = self.hand_item(host)?.1;
        self.hand(host).editing.filter(|&(_, v)| v == version).map(|(i, _)| i)
    }

    /// The socket whose augment list is open, likewise.
    fn hand_socket_open(&self, host: Host) -> Option<usize> {
        let version = self.hand_item(host)?.1;
        self.hand(host).socket_open.filter(|&(_, v)| v == version).map(|(i, _)| i)
    }

    /// A change made by hand: on the Crafting page one step to undo, nothing used up; on the Build page a change
    /// the build is calculated with. The modifier editor stays open; a change it can't make says why.
    pub(crate) fn hand_edit(
        &mut self,
        host: Host,
        change: impl FnOnce(&CraftItem, &mut Rng) -> Result<CraftItem, &'static str>,
        cx: &mut Context<Self>,
    ) -> bool {
        let editing = self.hand_editing(host);
        let done = match host {
            Host::Craft => {
                let c = &mut self.pages.craft;
                let Some(s) = c.session.as_mut() else { return false };
                change(&s.item, &mut c.rng).map(|item| s.edit(item))
            }
            Host::Build => self.pob_hand_edit(change, cx),
        };
        match done {
            Ok(()) => {
                let version = self.hand_item(host).map_or(0, |(_, v)| v);
                self.hand_mut(host).editing = editing.map(|i| (i, version));
                cx.notify();
                true
            }
            Err(why) => {
                self.toast(why, theme::WARN, cx);
                false
            }
        }
    }

    /// Takes a modifier off the item (its ✕). The editor of another modifier stays open on it.
    pub(crate) fn hand_remove(&mut self, host: Host, at: usize, cx: &mut Context<Self>) {
        let editing = self.hand_editing(host);
        if self.hand_edit(host, |it, _| it.without_mod(at), cx) {
            let version = self.hand_item(host).map_or(0, |(_, v)| v);
            self.hand_mut(host).editing = match editing {
                Some(i) if i > at => Some((i - 1, version)),
                Some(i) if i < at => Some((i, version)),
                _ => None,
            };
        }
    }

    /// Opens the editor of a modifier (its tier, values and state), or closes it.
    pub(crate) fn hand_toggle_editor(&mut self, host: Host, at: usize, cx: &mut Context<Self>) {
        let open = self.hand_editing(host) == Some(at);
        let Some(version) = self.hand_item(host).map(|(_, v)| v) else { return };
        self.hand_mut(host).editing = (!open).then_some((at, version));
        if !open {
            self.hand_show_values(host, cx);
        }
        cx.notify();
    }

    /// The editor's value fields, each with its range as the placeholder.
    fn hand_value_inputs(&mut self, host: Host, text: &[String], cx: &mut Context<Self>) -> Vec<Entity<TextInput>> {
        craft::ranges(text)
            .into_iter()
            .enumerate()
            .map(|(j, r)| self.search_input(&value_key(host, j), &range_text(r), cx))
            .collect()
    }

    /// The editor's value fields show the values of its modifier.
    fn hand_show_values(&mut self, host: Host, cx: &mut Context<Self>) {
        let Some(at) = self.hand_editing(host) else { return };
        let Some(m) = self.hand_item(host).and_then(|(it, _)| it.mods.get(at)).cloned() else { return };
        let Some(d) = m.def() else { return };
        self.hand_value_inputs(host, &d.text, cx);
        for (j, ((_, _, dec), v)) in craft::ranges(&d.text).into_iter().zip(&m.values).enumerate() {
            self.set_query(&value_key(host, j), &craft::format_value(*v, dec), cx);
        }
    }

    /// Enter in a value field: the modifier takes the values typed (a field left as it was keeps its value).
    fn hand_values_submitted(&mut self, host: Host, cx: &mut Context<Self>) {
        let Some(at) = self.hand_editing(host) else { return };
        let Some(old) = self.hand_item(host).and_then(|(it, _)| it.mods.get(at)).map(|m| m.values.clone()) else {
            return;
        };
        let values: Vec<f64> = old
            .iter()
            .enumerate()
            .map(|(j, &was)| self.query(&value_key(host, j), cx).trim().replace(',', ".").parse().unwrap_or(was))
            .collect();
        self.hand_set_values(host, at, values, cx);
    }

    /// The modifier at `at` with these values, kept within their ranges; the fields show the values kept.
    fn hand_set_values(&mut self, host: Host, at: usize, values: Vec<f64>, cx: &mut Context<Self>) {
        if self.hand_edit(host, |it, _| it.with_values(at, &values), cx) {
            self.hand_show_values(host, cx);
        }
    }

    /// The modifier at `at` as another tier of its group.
    fn hand_set_tier(&mut self, host: Host, at: usize, id: usize, cx: &mut Context<Self>) {
        if self.hand_edit(host, |it, _| it.with_tier(at, id), cx) {
            self.hand_show_values(host, cx);
        }
    }

    /// The modifier at `at` with new values rolled.
    fn hand_reroll_values(&mut self, host: Host, at: usize, cx: &mut Context<Self>) {
        let ok = self.hand_edit(
            host,
            |it, rng| match it.mods.get(at).and_then(CraftMod::def) {
                Some(d) => it.with_values(at, &craft::roll(&d.text, rng)),
                None => Err(tr!("This modifier can't roll on this item.")),
            },
            cx,
        );
        if ok {
            self.hand_show_values(host, cx);
        }
    }

    /// Adds a modifier of the pool (its ＋), fractured or desecrated as "Add as" says.
    fn hand_add(&mut self, host: Host, id: usize, cx: &mut Context<Self>) {
        let add = self.hand(host).add_as;
        self.hand_edit(host, |it, rng| it.with_mod(id, add == AddAs::Fractured, add == AddAs::Desecrated, rng), cx);
    }

    /// Opens a socket's augment list, or closes it.
    fn hand_toggle_socket(&mut self, host: Host, socket: usize, cx: &mut Context<Self>) {
        let open = self.hand_socket_open(host) == Some(socket);
        let Some(version) = self.hand_item(host).map(|(_, v)| v) else { return };
        self.hand_mut(host).socket_open = (!open).then_some((socket, version));
        cx.notify();
    }

    /// Puts an augment in a socket (`None`: empties it) and closes its list.
    fn hand_set_augment(&mut self, host: Host, socket: usize, augment: Option<usize>, cx: &mut Context<Self>) {
        if self.hand_edit(host, |it, _| it.with_augment(socket, augment), cx) {
            self.hand_mut(host).socket_open = None;
        }
    }

    /// "Add as" in a hand editor's pool: normal, fractured, or desecrated where the item takes abyssal bones.
    pub(crate) fn hand_add_as_row(&mut self, host: Host, item: &CraftItem, cx: &mut Context<Self>) -> Div {
        let bones = item.kind().bone().is_some();
        let add_as = match self.hand(host).add_as {
            AddAs::Desecrated if !bones => AddAs::Normal,
            a => a,
        };
        let mut ways =
            vec![(AddAs::Normal, i18n::game_word("normal")), (AddAs::Fractured, i18n::game_word("fractured"))];
        if bones {
            ways.push((AddAs::Desecrated, i18n::game_word("desecrated")));
        }
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(4.))
            .child(small(tr!("Add as"), theme::FAINT).pr(px(4.)))
            .children(ways.into_iter().map(|(a, label)| {
                choice(
                    ElementId::Name(format!("cr-add-as:{a:?}").into()),
                    label,
                    a == add_as,
                    cx.listener(move |this, _, _, cx| {
                        this.hand_mut(host).add_as = a;
                        cx.notify();
                    }),
                )
            }))
            .child(small(tr!("+ on a tier puts it on the item."), theme::FAINT).pl(px(4.)))
    }

    /// Debug demo: a rare item a few steps in, with targets; "craft-reveal" with a desecrated modifier to reveal;
    /// "craft-bone" with the odds of an abyssal bone; "craft-lock" with catalyst quality and Hinekora's Lock
    /// foreseeing a Chaos Orb; "craft-vaal" with a rune and a Vaal Orb's enchantment; "craft-temple" twice corrupted by
    /// an Architect's Orb, with an Orb of Sacrifice picked; "craft-forge" with a Forgemark and a Bloodmark to reforge;
    /// "craft-edit" changed by hand (quality, runes with Astrid's Creativity, two crafted modifiers) with a modifier's
    /// editor open; "craft-sockets" the same with a socket's augment list open; "craft-runes" the same with the
    /// currency list's runes shown and one picked; "craft-try" that item tried in the build on the Build page (the
    /// build in POVER_DEMO_BUILD, else the one Pover has).
    #[cfg(debug_assertions)]
    pub(crate) fn craft_demo(&mut self, page: &str, cx: &mut Context<Self>) {
        let kinds = &craft::data().kinds;
        let (id, base) = match page {
            "craft-reveal" => ("rings", "Gold Ring"),
            "craft-bone" => ("rings", "Ruby Ring"),
            "craft-lock" => ("rings", "Sapphire Ring"),
            "craft-vaal" | "craft-edit" | "craft-sockets" | "craft-runes" | "craft-try" => ("body_armours_str", ""),
            "craft-temple" => ("rings", "Ruby Ring"),
            "craft-forge" => ("bows", ""),
            _ => ("boots_dex", "Lizardscale Boots"),
        };
        let Some(kind) = kinds.iter().position(|k| k.id == id) else { return };
        let base = if base.is_empty() { kinds[kind].bases[0].as_str() } else { base };
        let c = &mut self.pages.craft;
        c.kind = kind;
        c.rng = Rng::new(42);
        let mut s = Session::new(CraftItem::new(kind, base, DEFAULT_ILVL));
        let none = BTreeSet::new();
        let steps: &[Action] = match page {
            "craft-reveal" => &[Action::Alchemy, Action::Exalted(Grade::Normal), Action::Desecrate(Bone::Preserved)],
            "craft-bone" => &[Action::Alchemy],
            "craft-lock" => &[Action::Alchemy, Action::Catalyst(Catalyst::Flesh), Action::Lock],
            "craft-vaal" | "craft-edit" | "craft-sockets" | "craft-runes" | "craft-try" => &[Action::Alchemy],
            "craft-temple" | "craft-forge" => {
                &[Action::Alchemy, Action::Exalted(Grade::Normal), Action::Exalted(Grade::Normal)]
            }
            _ => &[
                Action::Transmutation(Grade::Greater),
                Action::Augmentation(Grade::Normal),
                Action::Regal(Grade::Normal),
            ],
        };
        for a in steps {
            let omens =
                if matches!(a, Action::Desecrate(_)) { [Omen::Liege].into_iter().collect() } else { none.clone() };
            let _ = s.apply(a, &omens, &mut c.rng);
        }
        // Serle's Triumph in a socket added by hand.
        if page == "craft-vaal"
            && let Ok(it) = s.item.with_socket_count(1)
        {
            s.edit(it);
            let _ = s.apply(&MetaRune::SerlesTriumph.action(), &none, &mut c.rng);
        }
        // Changed by hand: 20% quality, an Iron Rune and Astrid's Creativity, the best increased Armour and two
        // crafted modifiers (Astrid's allows the second).
        let mut editing = None;
        if matches!(page, "craft-edit" | "craft-sockets" | "craft-runes" | "craft-try") {
            let k = &kinds[kind];
            let find = |name: &str| augment::all().iter().position(|a| a.name == name);
            let (iron, astrid) = (find("Iron Rune"), find(MetaRune::AstridsCreativity.name()));
            let armour =
                k.groups.iter().find(|g| g.label == "#% increased Armour" && !g.desecrated).map(|g| g.tiers[0].0);
            let crafted: Vec<usize> = s.item.crafted_pool().into_iter().map(|(id, _)| id).collect();
            let mut steps: Vec<HandEdit> = vec![
                Box::new(|it, _| it.with_quality(20)),
                Box::new(|it, _| it.with_socket_count(3)),
                Box::new(move |it, _| it.with_augment(0, iron)),
                Box::new(move |it, _| it.with_augment(1, astrid)),
            ];
            if let Some(id) = armour {
                steps.push(Box::new(move |it, rng| it.with_mod(id, false, false, rng)));
            }
            // A crafted suffix and a crafted prefix, where they fit.
            for affix in [SUFFIX, PREFIX] {
                let ids: Vec<usize> =
                    crafted.iter().copied().filter(|&id| craft::data().mods[id].affix == affix).collect();
                steps.push(Box::new(move |it, rng| {
                    ids.iter().find_map(|&id| it.with_mod(id, false, false, rng).ok()).ok_or("")
                }));
            }
            for step in steps {
                if let Ok(it) = step(&s.item, &mut c.rng) {
                    s.edit(it);
                }
            }
            if page == "craft-edit" {
                editing = armour.and_then(|id| s.item.mods.iter().position(|m| m.def == Some(id)));
            } else if page == "craft-sockets" {
                c.hand.socket_open = Some((2, s.version));
            } else {
                c.rune_group = Some(AugmentGroup::Rune);
            }
        }
        // A Vaal Orb that added an enchantment; then an Architect's Orb that didn't destroy the item.
        if page == "craft-vaal" || page == "craft-temple" {
            for _ in 0..50 {
                let _ = s.apply(&Action::Vaal, &none, &mut c.rng);
                if s.item.vaal == Some(Vaal::Enchanted) {
                    break;
                }
                s.undo();
            }
        }
        if page == "craft-temple" {
            for _ in 0..50 {
                let _ = s.apply(&Action::Architect, &none, &mut c.rng);
                if s.item.twice {
                    break;
                }
                s.undo();
            }
        }
        // A Perfect Forgemark on the first prefix and a Bloodmark on the first suffix, ready for the bench.
        if page == "craft-forge" {
            let at = |affix: u8| s.item.mods.iter().position(|m| m.affix == affix);
            if let (Some(p), Some(x)) = (at(PREFIX), at(SUFFIX)) {
                let _ = s.apply(&Action::Mark(Mark::Forge(Grade::Perfect), Some(p)), &none, &mut c.rng);
                let _ = s.apply(&Action::Mark(Mark::Blood(Faction::Karui), Some(x)), &none, &mut c.rng);
            }
        }
        let k = &kinds[kind];
        c.targets.clear();
        c.hand.open.clear();
        if page == "craft-bone" {
            // A suffix of Amanamu's as the target, with the Omen of the Liege on (the ring has room for suffixes).
            if let Some(g) = k
                .groups
                .iter()
                .position(|g| g.desecrated && g.affix == SUFFIX && g.label.contains("Fire and Chaos Resistances"))
            {
                c.targets.extend(k.groups[g].tiers.iter().take(2).map(|t| t.0));
                c.hand.open.insert(g);
            }
            c.omens = [Omen::Liege].into_iter().collect();
            c.selected = Some(Action::Desecrate(Bone::Preserved));
            c.odds_for = Some(OddsFor::Bone(Bone::Preserved));
        } else if page == "craft-forge" {
            // The Bloodforged modifiers as targets, their section opened, and a Forgemark currency picked.
            for g in (0..k.groups.len()).filter(|&g| k.groups[g].blood).take(2) {
                c.targets.extend(k.groups[g].tiers.iter().map(|t| t.0));
            }
            c.omens = none;
            c.selected = Some(Action::Mark(Mark::Forge(Grade::Greater), None));
            c.odds_for = Some(OddsFor::Reforge);
        } else {
            let want = |label: &str, upto: usize| {
                k.groups
                    .iter()
                    .position(|g| g.label == label && !g.desecrated)
                    .map(|g| (g, k.groups[g].tiers.iter().take(upto).map(|t| t.0)))
            };
            for (label, upto) in [("#% increased Movement Speed", 2), ("+# to maximum Life", 3)] {
                if let Some((g, ids)) = want(label, upto) {
                    c.targets.extend(ids);
                    c.hand.open.insert(g);
                }
            }
            c.omens = if page == "craft-temple" { none } else { [Omen::SinistralExaltation].into_iter().collect() };
            c.selected = match page {
                "craft" => Some(Action::Exalted(Grade::Normal)),
                "craft-lock" => Some(Action::Chaos(Grade::Normal)),
                "craft-temple" => Some(Action::Sacrifice),
                "craft-runes" => Some(Action::Rune("Glacial Rune".into())),
                _ => None,
            };
            c.odds_for = None;
        }
        let version = s.version;
        c.session = Some(s);
        c.menu = None;
        c.hand.editing = editing.map(|i| (i, version));
        if page == "craft-edit" {
            self.hand_show_values(Host::Craft, cx);
            // The pool filtered to the Armour modifiers, their tiers open.
            self.search_input(MOD_KEY, tr!("Filter modifiers…"), cx);
            self.set_query(MOD_KEY, "armour", cx);
            let k = &craft::data().kinds[kind];
            if let Some(g) = k.groups.iter().position(|g| g.label == "#% increased Armour" && !g.desecrated) {
                self.pages.craft.hand.open.insert(g);
            }
        }
        if page == "craft-bone" {
            // The pool filtered, so the desecrated modifiers show without scrolling.
            self.search_input(MOD_KEY, tr!("Filter modifiers…"), cx);
            self.set_query(MOD_KEY, "chaos res", cx);
        }
        if page == "craft-forge" {
            // The pool filtered to the Bloodforged modifiers ("Grants Skill: …" and the like).
            self.search_input(MOD_KEY, tr!("Filter modifiers…"), cx);
            self.set_query(MOD_KEY, "of blood", cx);
        }
        // "craft-type": the item type menu, typed in; "craft-base": the base menu; "craft-base-search": typed in.
        let open = match page {
            "craft-type" => Some((CraftMenu::Type, "sw")),
            "craft-base" => Some((CraftMenu::Base, "")),
            "craft-base-search" => Some((CraftMenu::Base, "steel")),
            _ => None,
        };
        if let Some((menu, typed)) = open {
            self.pages.craft.menu = Some(menu);
            self.pages.craft.base_filter = Some(kind);
            self.craft_search(menu, cx);
            self.set_query(menu.search().0, typed, cx);
        }
        if page == "craft-try" {
            if let Some(file) = std::env::var_os("POVER_DEMO_BUILD") {
                self.state.update(cx, |s, cx| {
                    s.pob_open(cx);
                    s.pob_load_file(file.into(), cx);
                });
            }
            self.craft_try_in_build(cx);
        }
        cx.notify();
    }

    /// The item made here, compared with the build on the Build page: each slot it fits, and Put on.
    fn craft_try_in_build(&mut self, cx: &mut Context<Self>) {
        let Some(s) = self.pages.craft.session.as_ref() else { return };
        let text = pover_core::build_item::pob_text(&s.item);
        self.tab = Tab::Build;
        self.pages.pob_view = crate::ui::build::BuildView::Compare;
        self.pages.pob_preview = None;
        self.pages.pob_changes = None;
        self.pages.confirm = None;
        self.pages.picker = None;
        self.state.update(cx, |s, cx| s.pob_compare_crafted(text, cx));
        cx.notify();
    }

    /// The pictures the page shows: they download the first time, and the page redraws as they come.
    fn craft_pictures(&mut self, cx: &mut Context<Self>) -> Pics {
        let c = &self.pages.craft;
        let Some(s) = c.session.as_ref() else { return Pics::new() };
        let kind = s.item.kind();
        let mut names: Vec<String> = orbs(c.grade).iter().map(|a| a.item_name(kind)).collect();
        for src in [Crafted::Essence, Crafted::Alloy, Crafted::Liquid] {
            names.extend(kind.essence_names(s.item.rarity, src).into_iter().map(String::from));
        }
        if kind.takes_catalysts() {
            names.extend(Catalyst::ALL.map(|x| x.name(kind.is_jewel())));
        }
        if !kind.flux.is_empty() {
            names.extend(Element::ALL.map(|e| e.flux_name().to_string()));
        }
        if kind.takes_runes() {
            names.push(Action::Artificer.item_name(kind));
            names.extend(MetaRune::ALL.map(|r| r.name().to_string()));
            // The rune picked in the list (the list itself shows no pictures).
            if let Some(Action::Rune(name)) = &c.selected {
                names.push(name.clone());
            }
        }
        if kind.bone().is_some() {
            names.extend(Bone::ALL.map(|b| Action::Desecrate(b).item_name(kind)));
        }
        names.extend(kind.marks().into_iter().filter_map(|m| kind.mark_currency(m)).map(String::from));
        names.extend(TEMPLE.iter().map(|a| a.item_name(kind)));
        names.extend(Omen::TOGGLES.iter().chain([&Omen::AbyssalEchoes]).map(|o| o.name().to_string()));
        names.extend(s.spent.keys().cloned());
        names.extend(c.selected.as_ref().map(|a| a.item_name(kind)));
        let currency: Vec<Picture> = names.into_iter().filter(|n| !n.is_empty()).map(Picture::Currency).collect();
        // The currency is shown small; the item's art large, on its card.
        let art: Vec<Picture> = kind.art_of(&s.item.base).map(|a| Picture::Art(a.to_string())).into_iter().collect();
        self.state.update(cx, |st, cx| {
            let mut pics = st.small_pictures(&currency, cx);
            pics.extend(st.pictures(&art, cx));
            pics
        })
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
        let pics = self.craft_pictures(cx);
        let setup = self.craft_setup(&pics, cx);
        let currency = self.craft_currency(&pics, cx);
        let item = self.craft_item(&pics, pt, cx);
        let spent = self.craft_spent(&pics, cx);
        let pool = self.craft_pool(pt, cx);
        page.child(setup).child(
            div()
                .flex()
                .flex_wrap()
                .items_start()
                .gap(px(8.))
                .child(div().w(px(292.)).flex_none().child(currency))
                .child(div().w(px(340.)).flex_none().flex().flex_col().gap(px(8.)).child(item).children(spent))
                .child(div().flex_1().min_w(px(360.)).child(pool)),
        )
    }

    /// The item picker: its type and base, each a select box with a searchable menu, and the item level.
    fn craft_setup(&mut self, pics: &Pics, cx: &mut Context<Self>) -> Div {
        let kinds = &craft::data().kinds;
        let c = &self.pages.craft;
        let current = &kinds[c.kind];
        let open = c.menu;
        let base = c.session.as_ref().map(|s| s.item.base.clone()).unwrap_or_default();

        let type_box = picture_select_box(
            "cr-type",
            Some(type_icon(icons::icon(&current.cls), 20., theme::MUTED)),
            class_name(&current.cls),
            Some(group_name(&current.group)),
            open == Some(CraftMenu::Type),
            cx.listener(|this, _, window, cx| this.craft_toggle_menu(CraftMenu::Type, window, cx)),
        );
        let art = current.art_of(&base).and_then(|a| pics.get(&Picture::Art(a.to_string()))).cloned();
        let base_box = picture_select_box(
            "cr-base",
            Some(base_picture(art, &current.cls, 30.)),
            game_name(&base),
            base_note(current),
            open == Some(CraftMenu::Base),
            cx.listener(|this, _, window, cx| this.craft_toggle_menu(CraftMenu::Base, window, cx)),
        )
        // As tall as the type box, with or without the attribute line.
        .h(px(40.));
        let type_menu = (open == Some(CraftMenu::Type)).then(|| self.craft_type_menu(cx));
        let base_menu = (open == Some(CraftMenu::Base)).then(|| self.craft_base_menu(cx));
        let ilvl = self.search_input(ILVL_KEY, &DEFAULT_ILVL.to_string(), cx);
        let field = |title: SharedString, body: Div| {
            div().flex().flex_col().gap(px(4.)).child(section_title(title)).child(body)
        };
        panel().child(
            div()
                .flex()
                .flex_wrap()
                .items_end()
                .gap(px(12.))
                .child(field(tr!("Item type").into(), div().w(px(220.)).child(dropdown(type_box, type_menu))))
                .child(field(tr!("Base").into(), div().w(px(280.)).child(dropdown(base_box, base_menu))))
                .child(field(
                    i18n::game_word("item_level").into(),
                    div()
                        .h(px(40.))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(div().w(px(60.)).flex_none().child(ilvl))
                        .child(small(tr!("Modifiers above the item level can't roll."), theme::FAINT)),
                )),
        )
    }

    /// A menu's box, closed by a click outside it.
    fn craft_menu_box(&self, width: f32, cx: &mut Context<Self>) -> Div {
        menu_panel()
            .w(px(width))
            .gap(px(6.))
            .occlude()
            .on_mouse_down_out(cx.listener(|this, _, window, cx| this.craft_close_menu(window, cx)))
    }

    /// The item types, by group, with their base counts. Typing filters them; Enter picks the top one.
    fn craft_type_menu(&mut self, cx: &mut Context<Self>) -> Div {
        let input = self.craft_search(CraftMenu::Type, cx);
        let query = self.query(TYPE_KEY, cx).trim().to_lowercase();
        let kind = self.pages.craft.kind;
        let current = craft::data().kinds[kind].cls.as_str();
        let rows = craft_type_rows(&query);
        let mut list = div().flex().flex_col().gap(px(1.));
        let mut group = "";
        for (n, r) in rows.iter().enumerate() {
            if r.group != group {
                group = r.group;
                list = list.child(menu_head(group_name(group)));
            }
            let on = r.cls == current;
            let cls = r.cls;
            list = list.child(pick_row(
                ElementId::Name(format!("cr-type:{cls}").into()),
                type_icon(icons::icon(cls), 16., if on { theme::ACCENT_HI } else { theme::MUTED }),
                highlighted(&r.label, r.hit.clone()),
                Some(r.bases.to_string().into()),
                on,
                n == 0 && !query.is_empty(),
                cx.listener(move |this, _, window, cx| {
                    this.craft_pick_type(cls, cx);
                    this.craft_close_menu(window, cx);
                }),
            ));
        }
        if rows.is_empty() {
            list = list.child(small(tr!("Nothing found."), theme::FAINT).px(px(8.)).py(px(4.)));
        }
        self.craft_menu_box(290., cx)
            .child(input)
            .child(div().id("cr-type-list").max_h(px(380.)).overflow_y_scroll().child(list))
            .child(menu_foot(tr!("Enter picks the top row · Esc closes")))
    }

    /// The bases of the item's type with their pictures: one attribute at a time (chips), or every attribute while
    /// typing. A base that would start a new item says so once the item has been worked on.
    fn craft_base_menu(&mut self, cx: &mut Context<Self>) -> Div {
        let input = self.craft_search(CraftMenu::Base, cx);
        let query = self.query(BASE_KEY, cx).trim().to_lowercase();
        let kinds = &craft::data().kinds;
        let c = &self.pages.craft;
        let (kind, filter) = (c.kind, c.base_filter);
        let shown = c.session.as_ref().map(|s| s.item.base.clone()).unwrap_or_default();
        let worked = c.session.as_ref().is_some_and(Session::can_undo);
        let rows = craft_base_rows(kind, filter, &query);
        // The item's modifiers don't fit the row's base: another kind's pool, or room for fewer of them.
        let restarts: Vec<bool> = rows
            .iter()
            .map(|r| {
                (r.kind != kind && worked)
                    || (r.kind == kind && c.session.as_ref().is_some_and(|s| !s.item.fits_base(r.base)))
            })
            .collect();
        let wanted: Vec<Picture> = rows
            .iter()
            .take(MENU_PICTURES)
            .filter_map(|r| kinds[r.kind].art_of(r.base).map(|a| Picture::Art(a.to_string())))
            .collect();
        let pics = self.state.update(cx, |s, cx| s.small_pictures(&wanted, cx));

        let mut menu = self.craft_menu_box(390., cx).child(input);
        let chips = attr_variants(kind);
        if chips.len() > 1 {
            let typing = !query.is_empty();
            let pick = |filter: Option<usize>| {
                cx.listener(move |this: &mut Self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>| {
                    this.pages.craft.base_filter = filter;
                    this.set_query(BASE_KEY, "", cx);
                    cx.notify();
                })
            };
            // Tighter than other chips, so a type's attributes fit on one line.
            let mut row = div()
                .flex()
                .flex_wrap()
                .gap(px(3.))
                .child(choice("cr-attr:all", tr!("All"), !typing && filter.is_none(), pick(None)).px(px(6.)));
            for k in chips {
                row = row.child(
                    choice(
                        ElementId::Name(format!("cr-attr:{}", kinds[k].id).into()),
                        attr_short(&kinds[k]),
                        !typing && filter == Some(k),
                        pick(Some(k)),
                    )
                    .px(px(6.)),
                );
            }
            menu = menu.child(row);
        }

        let headers = rows.iter().any(|r| r.kind != rows[0].kind) && kinds[kind].cls != "Jewels";
        let mut list = div().flex().flex_col().gap(px(1.));
        let mut last = None;
        let mut new_item = false;
        for (n, r) in rows.iter().enumerate() {
            if headers && last != Some(r.kind) {
                list = list.child(menu_head(attr_short(&kinds[r.kind]).into()));
            }
            last = Some(r.kind);
            let on = r.kind == kind && r.base == shown;
            // A base whose implicits change the room: how many prefixes and suffixes it has room for when rare.
            let k = &kinds[r.kind];
            let [p, s] = k.allowed(r.base);
            let room = (p != 0 || s != 0).then(|| {
                let most = |n: u8, change: i32| (i32::from(n) + change).max(0);
                tr!("Prefixes {} · Suffixes {}", most(k.prefixes, p), most(k.suffixes, s))
            });
            let restart = restarts[n].then(|| tr!("new item").to_string());
            new_item |= restart.is_some();
            let note = match (room, restart) {
                (Some(a), Some(b)) => Some(format!("{a} · {b}")),
                (a, b) => a.or(b),
            }
            .map(SharedString::from);
            let art = kinds[r.kind].art_of(r.base).and_then(|a| pics.get(&Picture::Art(a.to_string()))).cloned();
            let (k, base) = (r.kind, r.base);
            list = list.child(pick_row(
                ElementId::Name(format!("cr-base:{}:{base}", kinds[k].id).into()),
                base_picture(art, &kinds[k].cls, 24.),
                highlighted(&r.label, r.hit.clone()),
                note,
                on,
                n == 0 && !query.is_empty(),
                cx.listener(move |this, _, window, cx| {
                    this.craft_pick_base(k, base, cx);
                    this.craft_close_menu(window, cx);
                }),
            ));
        }
        if rows.is_empty() {
            list = list.child(small(tr!("Nothing found."), theme::FAINT).px(px(8.)).py(px(4.)));
        }
        let foot = if new_item {
            tr!("A base marked \"new item\" starts over: the item's modifiers don't fit it.")
        } else if attr_variants(kind).len() > 1 && query.is_empty() {
            tr!("Typing searches every attribute.")
        } else {
            tr!("Enter picks the top row · Esc closes")
        };
        menu.child(div().id("cr-base-list").max_h(px(340.)).overflow_y_scroll().child(list)).child(menu_foot(foot))
    }

    /// A currency: a click picks it (its odds show), a double click or a drag onto the item uses it. One that can't
    /// be used now is dimmed and says why.
    fn craft_slot(
        &self,
        action: Action,
        kind: &KindDef,
        file: Option<PathBuf>,
        why: Option<&'static str>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let en = action.item_name(kind);
        let selected = self.pages.craft.selected.as_ref() == Some(&action);
        let usable = why.is_none();
        let mut lines: Vec<SharedString> = vec![game_name(&en).into()];
        lines.extend(action_note(&action).map(SharedString::from));
        lines.push(why.unwrap_or(how_to_use(&action)).into());
        let dragged = (file.clone(), en.clone());
        let use_it = action.clone();
        div()
            .id(ElementId::Name(format!("cr-slot:{action:?}").into()))
            .size(px(SLOT))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(4.))
            .border_1()
            .border_color(rgb(if selected {
                theme::GOLD
            } else if usable {
                theme::BORDER_HI
            } else {
                theme::BORDER
            }))
            .bg(rgba(if selected {
                theme::with_alpha(theme::GOLD, 0.12)
            } else {
                theme::with_alpha(theme::PANEL_HI, 1.0)
            }))
            .cursor_pointer()
            .hover(|s| s.border_color(rgb(theme::ACCENT_DIM)))
            .child(div().when(!usable, |d| d.opacity(0.35)).child(icon(file, &en, SLOT_ICON)))
            .tooltip(tip(lines))
            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                window.focus(&this.focus);
                // Every second click of a run uses it: double clicks in a row use it once each.
                if e.click_count().is_multiple_of(2) {
                    this.craft_apply(use_it.clone(), cx);
                } else {
                    this.craft_select(use_it.clone(), cx);
                }
            }))
            .on_drag(Dragged(action), move |_, _, _, cx| {
                let (file, name) = dragged.clone();
                cx.new(|_| DragIcon { file, name })
            })
    }

    /// The other augments that do something on the item (runes, soul cores, idols...), a group at a time, each
    /// with what it adds: picked, used and dragged as the currency above (into the first empty socket).
    fn craft_rune_list(
        &self,
        item: &CraftItem,
        omens: &BTreeSet<Omen>,
        pt: Option<&PtDicts>,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let all = augment::all();
        let cls = &item.kind().cls;
        let choices: Vec<usize> = item
            .augment_choices()
            .into_iter()
            .filter(|&a| !MetaRune::ALL.iter().any(|r| r.name() == all[a].name))
            .collect();
        if choices.is_empty() {
            return None;
        }
        let count = |g: AugmentGroup| choices.iter().filter(|&&a| AugmentGroup::of(&all[a].kind) == g).count();
        let group = self.pages.craft.rune_group.filter(|&g| count(g) > 0);
        let pick = |g: Option<AugmentGroup>, label: String, n: usize, cx: &mut Context<Self>| {
            let key = match g {
                Some(g) => format!("cr-runes:{g:?}"),
                None => "cr-runes:all".into(),
            };
            choice(
                ElementId::Name(key.into()),
                format!("{label} {n}"),
                group == g,
                cx.listener(move |this, _, _, cx| {
                    this.pages.craft.rune_group = g;
                    cx.notify();
                }),
            )
            .px(px(6.))
        };
        let mut chips = vec![pick(None, tr!("All").to_string(), choices.len(), cx)];
        for g in AugmentGroup::ALL {
            let n = count(g);
            if n > 0 {
                chips.push(pick(Some(g), g.label(), n, cx));
            }
        }
        let selected = self.pages.craft.selected.clone();
        let mut rows = Vec::new();
        for a in choices.into_iter().filter(|&a| group.is_none_or(|g| AugmentGroup::of(&all[a].kind) == g)) {
            let x = &all[a];
            let action = Action::Rune(x.name.clone());
            let why = item.check(&action, omens).err();
            let name = game_name(&x.name);
            let effect = augment_effect(&x.name, cls, pt);
            let mut lines: Vec<SharedString> = vec![name.clone().into()];
            lines.extend(effect.iter().cloned().map(SharedString::from));
            lines.push(why.unwrap_or(how_to_use(&action)).into());
            let on = selected.as_ref() == Some(&action);
            let (use_it, dragged) = (action.clone(), x.name.clone());
            rows.push(
                div()
                    .id(ElementId::Name(format!("cr-rune:{a}").into()))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .px(px(5.))
                    .py(px(2.))
                    .rounded(px(3.))
                    .border_1()
                    .border_color(rgb(if on { theme::GOLD } else { theme::PANEL }))
                    .when(on, |d| d.bg(rgba(theme::with_alpha(theme::GOLD, 0.12))))
                    .cursor_pointer()
                    .hover(|d| d.bg(rgb(theme::PANEL_HI)))
                    .when(why.is_some(), |d| d.opacity(0.5))
                    .child(
                        div()
                            .w(px(118.))
                            .flex_none()
                            .truncate()
                            .text_size(px(11.))
                            .text_color(rgb(augment_color(&x.kind)))
                            .child(name),
                    )
                    .child(small(effect.join(" · "), theme::MUTED).flex_1().min_w(px(0.)).truncate())
                    .tooltip(tip(lines))
                    .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                        window.focus(&this.focus);
                        if e.click_count().is_multiple_of(2) {
                            this.craft_apply(use_it.clone(), cx);
                        } else {
                            this.craft_select(use_it.clone(), cx);
                        }
                    }))
                    .on_drag(Dragged(action), move |_, _, _, cx| {
                        let name = dragged.clone();
                        cx.new(|_| DragIcon { file: None, name })
                    }),
            );
        }
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .pt(px(4.))
                .child(div().flex().flex_wrap().gap(px(4.)).children(chips))
                .child(
                    div()
                        .id("cr-rune-list")
                        .max_h(px(180.))
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .p(px(3.))
                        .rounded(px(4.))
                        .border_1()
                        .border_color(rgb(theme::BORDER))
                        .bg(rgb(theme::PANEL))
                        .children(rows),
                ),
        )
    }

    fn craft_omen(&self, o: Omen, on: bool, file: Option<PathBuf>, cx: &mut Context<Self>) -> Stateful<Div> {
        let name = game_name(o.name());
        let hint = if on { tr!("On: the next step it changes uses it up.") } else { tr!("Click to switch it on.") };
        div()
            .id(ElementId::Name(format!("cr-omen:{o:?}").into()))
            .h(px(26.))
            .pl(px(2.))
            .pr(px(7.))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(4.))
            .rounded(px(4.))
            .border_1()
            .border_color(rgb(if on { theme::GOLD } else { theme::BORDER }))
            .bg(rgba(if on { theme::with_alpha(theme::GOLD, 0.12) } else { theme::with_alpha(theme::PANEL, 1.0) }))
            .cursor_pointer()
            .hover(|s| s.border_color(rgb(theme::BORDER_HI)))
            .child(icon(file, o.name(), 20.))
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(if on { theme::GOLD } else { theme::MUTED }))
                    .child(short_omen(&name)),
            )
            .tooltip(tip(vec![name.into(), hint.into()]))
            .on_click(cx.listener(move |this, _, _, cx| this.craft_toggle_omen(o, cx)))
    }

    /// Orbs, essences, bones and omens, with the currency picked.
    fn craft_currency(&mut self, pics: &Pics, cx: &mut Context<Self>) -> Div {
        let c = &self.pages.craft;
        let Some(s) = c.session.as_ref() else { return div() };
        let item = s.item.clone();
        let kind = item.kind();
        let omens = c.omens.clone();
        let grade = c.grade;
        let selected = c.selected.clone();
        let why = |a: &Action| item.check(a, &omens).err();
        let pt = if pt_game() { self.state.read(cx).market.pt.clone() } else { None };

        let grades =
            div().flex().items_center().gap(px(4.)).child(small(tr!("Orb version"), theme::FAINT).pr(px(4.))).children(
                Grade::ALL.map(|g| {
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
                            let c = &mut this.pages.craft;
                            c.grade = g;
                            c.selected = c.selected.as_ref().map(|a| regrade(a, g));
                            cx.notify();
                        }),
                    )
                }),
            );
        let slots = |list: Vec<Action>, this: &Self, cx: &mut Context<Self>| -> Div {
            let slots: Vec<Stateful<Div>> = list
                .into_iter()
                .map(|a| {
                    let file = currency_pic(pics, &a.item_name(kind));
                    let w = why(&a);
                    this.craft_slot(a, kind, file, w, cx)
                })
                .collect();
            div().flex().flex_wrap().gap(px(4.)).children(slots)
        };
        let orb_slots = slots(orbs(grade).to_vec(), self, cx);
        let has_targets = !c.targets.is_empty();
        let info = match &selected {
            Some(a) => {
                let en = a.item_name(kind);
                let (ten, until) = (a.clone(), a.clone());
                // A mark goes on a modifier the player picks: nothing to repeat.
                let repeat = (why(a).is_none() && !matches!(a, Action::Mark(..))).then(|| {
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(4.))
                        .pt(px(2.))
                        .child(small(tr!("Repeat"), theme::FAINT).pr(px(2.)))
                        .child(button(
                            "cr-repeat-10",
                            "×10",
                            cx.listener(move |this, _, _, cx| this.craft_repeat(ten.clone(), 10, false, cx)),
                        ))
                        .when(has_targets, |d| {
                            d.child(button(
                                "cr-repeat-targets",
                                tr!("Until targets"),
                                cx.listener(move |this, _, _, cx| {
                                    this.craft_repeat(until.clone(), REPEAT_MAX, true, cx)
                                }),
                            ))
                        })
                });
                div()
                    .flex()
                    .items_start()
                    .gap(px(6.))
                    .min_h(px(26.))
                    .child(icon(currency_pic(pics, &en), &en, 22.))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .flex_col()
                            .child(div().text_size(px(12.)).text_color(rgb(theme::TEXT)).child(game_name(&en)))
                            .children(action_note(a).map(|n| small(n, theme::MUTED)))
                            .children(match a {
                                Action::Rune(name) if action_note(a).is_none() => {
                                    let effect = augment_effect(name, &kind.cls, pt.as_deref()).join(" · ");
                                    (!effect.is_empty()).then(|| small(effect, theme::MUTED))
                                }
                                _ => None,
                            })
                            .child(match why(a) {
                                Some(w) => small(w, theme::WARN),
                                None => small(how_to_use(a), theme::FAINT),
                            })
                            .children(repeat),
                    )
            }
            None => small(
                tr!("Click a currency for its odds. Double-click it, or drag it onto the item, to use it."),
                theme::FAINT,
            ),
        };
        let mut p =
            panel().child(section_title(i18n::game_word("currency"))).child(grades).child(orb_slots).child(info);

        let crafted: [(Crafted, String, &str); 3] = [
            (Crafted::Essence, i18n::game_word_plural("essence"), "cr-essences"),
            (Crafted::Alloy, tr!("Alloys").to_string(), "cr-alloys"),
            (Crafted::Liquid, tr!("Liquid Emotions").to_string(), "cr-liquids"),
        ];
        for (src, title, id) in crafted {
            let list: Vec<Action> =
                kind.essence_names(item.rarity, src).into_iter().map(|n| Action::Essence(n.to_string())).collect();
            if !list.is_empty() {
                let grid = slots(list, self, cx);
                p = p.child(section_title(title)).child(div().id(id).max_h(px(146.)).overflow_y_scroll().child(grid));
            }
        }
        if kind.bone().is_some() {
            let bones = slots(Bone::ALL.map(Action::Desecrate).to_vec(), self, cx);
            p = p.child(section_title(i18n::game_word_plural("abyssal_bone"))).child(bones);
        }
        // Conquerors of Wraeclast: marks on modifiers, then the Reforging Bench.
        let marks = kind.marks();
        if !marks.is_empty() {
            let list = slots(marks.into_iter().map(|m| Action::Mark(m, None)).collect(), self, cx);
            let bench = i18n::game_word("reforging_bench");
            let why_not = why(&Action::Reforge);
            let mut lines: Vec<SharedString> = vec![bench.clone().into()];
            lines.extend(action_note(&Action::Reforge).map(SharedString::from));
            lines.extend(why_not.map(SharedString::from));
            let reforge = div().when(why_not.is_some(), |d| d.opacity(0.45)).child(
                button(
                    "cr-reforge",
                    tr!("Reforge"),
                    cx.listener(|this, _, _, cx| this.craft_apply(Action::Reforge, cx)),
                )
                .tooltip(tip(lines)),
            );
            p = p
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_x(px(8.))
                        .child(section_title(tr!("Conquerors of Wraeclast")))
                        .child(small(tr!("marks on modifiers, reforged at the {}", bench), theme::FAINT)),
                )
                .child(list)
                .child(div().flex().child(reforge));
        }
        let temple = slots(TEMPLE.to_vec(), self, cx);
        p = p
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_x(px(8.))
                    .child(section_title(tr!("Atziri's Temple")))
                    .child(small(tr!("Vaal currency for corrupted items"), theme::FAINT)),
            )
            .child(temple);
        if kind.takes_catalysts() {
            let list = slots(Catalyst::ALL.map(Action::Catalyst).to_vec(), self, cx);
            p = p
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_x(px(8.))
                        .child(section_title(tr!("Catalysts")))
                        .child(small(tr!("fill the quality to 20%, not counted"), theme::FAINT)),
                )
                .child(list);
        }
        if !kind.flux.is_empty() {
            let list = slots(Element::ALL.map(Action::Flux).to_vec(), self, cx);
            p = p.child(section_title(tr!("Fluxes"))).child(list);
        }
        if kind.takes_runes() {
            let mut list = vec![Action::Artificer];
            list.extend(MetaRune::ALL.map(MetaRune::action));
            let list = slots(list, self, cx);
            let others = self.craft_rune_list(&item, &omens, pt.as_deref(), cx);
            p = p.child(section_title(i18n::game_word_plural("rune"))).child(list).children(others);
        }

        // Omens, by the step they change.
        let groups: [(OmenFor, String); 6] = [
            (OmenFor::Exalted, game_name("Exalted Orb")),
            (OmenFor::Chaos, game_name("Chaos Orb")),
            (OmenFor::Annulment, game_name("Orb of Annulment")),
            (OmenFor::Essence, tr!("Perfect essence").to_string()),
            (OmenFor::Divine, game_name("Divine Orb")),
            (OmenFor::Desecration, i18n::game_word("abyssal_bone")),
        ];
        let mut list = div().flex().flex_col().gap(px(5.));
        for (on, label) in groups {
            if on == OmenFor::Desecration && kind.bone().is_none() {
                continue;
            }
            let toggles: Vec<Stateful<Div>> = Omen::TOGGLES
                .into_iter()
                .filter(|o| o.works_on() == on)
                .map(|o| self.craft_omen(o, omens.contains(&o), currency_pic(pics, o.name()), cx))
                .collect();
            list = list.child(small(label, theme::FAINT)).child(div().flex().flex_wrap().gap(px(4.)).children(toggles));
        }
        p.child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(px(8.))
                .child(section_title(i18n::game_word_plural("omen")))
                .child(small(tr!("on until the orb they change is used"), theme::FAINT)),
        )
        .child(list)
    }

    /// The item in the middle, with its picture: currency is dropped on it. Its modifiers show their tiers; an
    /// unrevealed desecrated modifier offers its choices.
    fn craft_item(&mut self, pics: &Pics, pt: Option<&PtDicts>, cx: &mut Context<Self>) -> Div {
        let c = &self.pages.craft;
        let Some(s) = c.session.as_ref() else { return div() };
        let (can_undo, can_redo) = (s.can_undo(), s.can_redo());
        let item = s.item.clone();
        let kind = item.kind();
        let targets = c.targets.clone();
        let color = rarity_color(item.rarity.name());
        let title = if item.rarity == Rarity::Rare { game_name(&item.base) } else { item.title() };
        let editing = self.hand_editing(Host::Craft);
        let art = kind.art_of(&item.base).and_then(|a| pics.get(&Picture::Art(a.to_string()))).cloned();
        // With Hinekora's Lock on, the currency picked shows its result before it's used.
        let foreseen = item.locked.and(c.selected.clone()).filter(|a| *a != Action::Lock).map(|a| {
            let out = item.apply(&a, &c.omens, &mut Rng::new(0));
            (a, out)
        });
        let marked = item.mods.iter().any(|m| m.mark.is_some());
        let reforge_why = marked.then(|| item.check(&Action::Reforge, &c.omens).err());
        let wearable = pover_core::pob::is_equipment(&kind.cls) && !item.destroyed;

        let tools = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .when(item.corrupted && !item.twice, |d| d.child(chip(i18n::game_word("corrupted"), CORRUPTED)))
            .when(item.twice, |d| d.child(chip(i18n::game_word("twice_corrupted"), CORRUPTED)))
            .when(item.destroyed, |d| d.child(chip(tr!("Destroyed"), theme::DANGER)))
            .when(item.sanctified, |d| d.child(chip(tr!("Sanctified"), theme::GOLD)))
            .when(item.locked.is_some(), |d| d.child(chip(game_name("Hinekora's Lock"), theme::ACCENT)))
            .child(div().flex_1())
            .when(wearable, |d| {
                d.child(
                    button("cr-try-build", tr!("Try in build"), cx.listener(|this, _, _, cx| this.craft_try_in_build(cx)))
                        .tooltip(tip(vec![
                            tr!("Opens the Build page with this item in each slot it fits, as Path of Building calculates it.").into(),
                            tr!("Put on there puts it in your build as a change you can undo.").into(),
                        ])),
                )
            })
            .child(div().when(!can_undo, |d| d.opacity(0.45)).child(button(
                "cr-undo",
                format!("↶ {}", tr!("Undo")),
                cx.listener(|this, _, _, cx| this.craft_undo(cx)),
            )))
            .child(div().when(!can_redo, |d| d.opacity(0.45)).child(button(
                "cr-redo",
                format!("{} ↷", tr!("Redo")),
                cx.listener(|this, _, _, cx| this.craft_redo(cx)),
            )));
        let frame = div()
            .h(px(178.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(6.))
            .border_1()
            .border_color(rgb(theme::BORDER))
            .bg(rgba(theme::with_alpha(theme::BG, 0.8)))
            .drag_over::<Dragged>(|s, _, _, _| {
                s.border_color(rgb(theme::ACCENT)).bg(rgba(theme::with_alpha(theme::ACCENT, 0.10)))
            })
            .child(match art {
                Some(f) => img(f).w(px(160.)).h(px(166.)).object_fit(ObjectFit::ScaleDown).into_any_element(),
                None => small(game_name(&item.base), theme::FAINT).into_any_element(),
            });
        let mut card = panel()
            .on_drop(cx.listener(|this, d: &Dragged, _, cx| this.craft_apply(d.0.clone(), cx)))
            .drag_over::<Dragged>(|s, _, _, _| s.border_color(rgb(theme::ACCENT_DIM)))
            .child(tools)
            .child(frame)
            .child(
                div()
                    .flex()
                    .justify_center()
                    .text_size(px(15.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(color))
                    .child(title),
            )
            .child(div().flex().justify_center().child(small(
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
            )));
        card = card.child(self.hand_props(Host::Craft, &item, true, pt, cx));
        if let Some(d) = craft_defences(&item) {
            card = card.child(d);
        }
        let mut extras: Vec<Div> = Vec::new();
        if let Some((cat, q)) = item.quality {
            extras.push(small(tr!("{}: +{}% · {}", i18n::game_word("quality"), q, cat.label()), QUALITY));
        }
        if item.crafted_count() > 0 || item.crafted_max() > 1 {
            extras.push(small(tr!("Crafted modifiers: {}/{}", item.crafted_count(), item.crafted_max()), ESSENCE));
        }
        if let Some(v) = item.vaal {
            extras.push(small(vaal_text(v), CORRUPTED));
        }
        if !extras.is_empty() {
            card = card.child(div().flex().flex_col().items_center().children(extras));
        }
        // The base's implicits, with their roll ranges: the simulator doesn't roll them.
        let implicits = item.kind().implicits_of(&item.base);
        if !implicits.is_empty() {
            card = card.child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(6.))
                    .child(small(tr!("Implicit"), theme::FAINT).w(px(48.)).flex_none())
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(12.))
                            .text_color(rgb(IMPLICIT))
                            .children(game_ranged(implicits, pt)),
                    ),
            );
        }
        if !item.enchants.is_empty() {
            let lines: Vec<String> = item.enchants.iter().flat_map(CraftMod::lines).collect();
            card = card.child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(6.))
                    .child(small(tr!("Enchant"), theme::FAINT).w(px(48.)).flex_none())
                    .child(div().flex_1().text_size(px(12.)).text_color(rgb(ENCHANT)).children(game_lines(&lines, pt))),
            );
        }
        // What the socketed augments add, the same stat added together.
        let augments = item.augment_lines();
        if !augments.is_empty() {
            card = card.child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(6.))
                    .child(small(i18n::game_word_plural("rune"), theme::FAINT).w(px(48.)).flex_none())
                    .child(div().flex_1().text_size(px(12.)).text_color(rgb(RUNE)).children(game_lines(&augments, pt))),
            );
        }
        if item.mods.is_empty() {
            card = card.child(
                small(tr!("No modifiers yet: add one with a currency, or with + in the pool."), theme::MUTED)
                    .py(px(4.)),
            );
        }
        let order: Vec<usize> = (0..item.mods.len())
            .filter(|&i| item.mods[i].affix == PREFIX)
            .chain((0..item.mods.len()).filter(|&i| item.mods[i].affix == SUFFIX))
            .collect();
        for i in order {
            card = card.child(self.hand_mod_row(Host::Craft, &item, i, &targets, pt, cx));
            if editing == Some(i) {
                card = card.children(self.hand_mod_editor(Host::Craft, &item, i, pt, cx));
            }
        }
        // The Reforging Bench on the card too: its place in the currency list is often below the window's edge.
        if let Some(why_not) = reforge_why {
            let note = match why_not {
                Some(why) => why.to_string(),
                None => tr!("Every mark becomes a fractured modifier at the {}.", i18n::game_word("reforging_bench")),
            };
            card = card.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().flex_none().when(why_not.is_some(), |d| d.opacity(0.45)).child(primary_button(
                        "cr-card-reforge",
                        tr!("Reforge"),
                        cx.listener(|this, _, _, cx| this.craft_apply(Action::Reforge, cx)),
                    )))
                    .child(small(note, theme::FAINT)),
            );
        }
        let (have, wanted) = item.targets_met(&targets);
        if wanted > 0 {
            let done = have == wanted;
            card = card.child(
                small(
                    tr!("Targets on the item: {} of {}", have, wanted),
                    if done { theme::GOOD } else { theme::MUTED },
                )
                .when(done, |d| d.font_weight(FontWeight::SEMIBOLD)),
            );
        }
        if item.locked.is_some() {
            card = card.child(craft_foreseen(&item, foreseen, pt));
        }
        card.child(small(
            tr!(
                "Double-click a currency, or drag it onto the item. Click a modifier to change it, ✕ removes it. Ctrl+Z undoes a step, Ctrl+Y takes it again."
            ),
            theme::FAINT,
        ))
    }

    /// A modifier of the item: its side, tier, lines, range and state, ✕ to remove it; a click opens its editor.
    pub(crate) fn hand_mod_row(
        &mut self,
        host: Host,
        item: &CraftItem,
        i: usize,
        targets: &BTreeSet<usize>,
        pt: Option<&PtDicts>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let m: &CraftMod = &item.mods[i];
        let kind = item.kind();
        // A mark dropped on the row goes on this modifier; other currency goes on the item, as dropped on its card.
        let drop = (host == Host::Craft).then(|| {
            cx.listener(move |this: &mut Self, d: &Dragged, _: &mut Window, cx: &mut Context<Self>| {
                let action = match d.0 {
                    Action::Mark(mark, _) => Action::Mark(mark, Some(i)),
                    ref other => other.clone(),
                };
                this.craft_apply(action, cx)
            })
        });
        let row = div()
            .id(ElementId::Name(format!("cr-mod:{i}").into()))
            .px(px(2.))
            .rounded(px(3.))
            .border_1()
            .border_color(rgba(0x0000_0000))
            .when_some(drop, |d, drop| {
                d.on_drop(drop).drag_over::<Dragged>(|s, d, _, _| {
                    if matches!(d.0, Action::Mark(..)) { s.bg(rgba(theme::with_alpha(MARK, 0.18))) } else { s }
                })
            });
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
                let lord = lord_name(&d.lord);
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
                        .when(targets.contains(&id), |r| r.child(chip("★", theme::GOLD)))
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
            return row.flex().items_start().gap(px(6.)).child(tag).child(col).child(remove_button(host, i, cx));
        }
        // A mark currency picked: a click puts it on this modifier. Otherwise a click opens its editor.
        let picked = match (host, &self.pages.craft.selected) {
            (Host::Craft, Some(Action::Mark(mark, _))) => Some(Action::Mark(*mark, Some(i))),
            _ => None,
        }
        .filter(|a| item.check(a, &self.pages.craft.omens).is_ok());
        let editing = self.hand_editing(host) == Some(i);
        let row = match picked {
            Some(action) => row
                .cursor_pointer()
                .border_color(rgba(theme::with_alpha(MARK, 0.45)))
                .hover(|s| s.bg(rgba(theme::with_alpha(MARK, 0.18))))
                .on_click(cx.listener(move |this, _, _, cx| this.craft_apply(action.clone(), cx))),
            None if m.def.is_some() => row
                .cursor_pointer()
                .when(editing, |d| {
                    d.border_color(rgb(theme::ACCENT_DIM)).bg(rgba(theme::with_alpha(theme::ACCENT, 0.08)))
                })
                .hover(|s| s.bg(rgba(theme::with_alpha(theme::PANEL_HI, 0.8))))
                .on_click(cx.listener(move |this, _, _, cx| this.hand_toggle_editor(host, i, cx))),
            None => row,
        };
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
            None if m.mark.is_some() => chip("◆", MARK),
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
        if let Some(vial) = def.and_then(|d| vial_of(&d.blood)) {
            marks.push((i18n::game_word("bloodforged"), MARK));
            marks.push((game_name(vial), MARK));
        }
        if let (Some(Mark::Upgrade), Some((t, _))) = (m.mark, tier) {
            // Fractured by a Fracturing Orb, the mark is stuck: the bench can't use it.
            let text = if m.fractured {
                mark_name(Mark::Upgrade)
            } else {
                format!("{} → T{}", mark_name(Mark::Upgrade), t.saturating_sub(1))
            };
            marks.push((text, MARK));
        }
        if item.enhanced(m) {
            marks.push((i18n::game_word("quality"), QUALITY));
        }
        if target {
            marks.push((tr!("target").to_string(), theme::GOLD));
        }
        // How much it adds to the item's own defences.
        for (d, v) in item.defence_gain(DefenceSource::Mod(i)) {
            marks.push((gain_text(d, v), if v < 0.0 { theme::WARN } else { theme::GOOD }));
        }
        // A Forgemark or Bloodmark in place of a modifier: what the Reforging Bench makes of it.
        let (lines, color, note) = match m.mark.filter(|_| def.is_none()) {
            Some(mark) => {
                let side = if m.affix == PREFIX { tr!("prefix") } else { tr!("suffix") };
                let bench = i18n::game_word("reforging_bench");
                let note = match mark {
                    _ if m.fractured => tr!("Fractured, so the {} can't reforge it", bench),
                    Mark::Blood(_) => {
                        tr!("Becomes a fractured {} suffix at the {}", i18n::game_word("bloodforged"), bench)
                    }
                    m if m.min_level() > 0 => {
                        tr!("Becomes a fractured {} of level {} or more at the {}", side, m.min_level(), bench)
                    }
                    _ => tr!("Becomes a fractured {} at the {}", side, bench),
                };
                (vec![mark_name(mark)], MARK, Some(note))
            }
            None => (game_lines(&item.lines_of(m), pt), color, None),
        };
        let range = def.map(|d| game_ranged(&d.text, pt).join(" / "));
        row.flex()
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
                    .when_some(note, |d, n| d.child(small(n, theme::FAINT)))
                    .when(def.is_none() && m.mark.is_none(), |d| {
                        d.child(small(tr!("Not in the modifier list"), theme::FAINT))
                    })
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
            .child(remove_button(host, i, cx))
    }

    /// The editor of the modifier at `at`, under its row: its tier, its values, fractured or desecrated.
    pub(crate) fn hand_mod_editor(
        &mut self,
        host: Host,
        item: &CraftItem,
        at: usize,
        pt: Option<&PtDicts>,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let m = item.mods.get(at)?;
        let id = m.def?;
        let d = m.def()?;
        let kind = item.kind();
        let mods = &craft::data().mods;
        let mut body = div()
            .ml(px(22.))
            .p(px(6.))
            .flex()
            .flex_col()
            .gap(px(6.))
            .rounded(px(4.))
            .border_1()
            .border_color(rgb(theme::ACCENT_DIM))
            .bg(rgba(theme::with_alpha(theme::ACCENT, 0.05)));

        // The tiers of its group, the one it is lit; those above the item level are faint (they still go on).
        if let Some(g) = kind.group_of(id) {
            let tiers = &kind.groups[g].tiers;
            let chips = tiers.iter().enumerate().map(|(t, &(tid, _))| {
                let on = tid == id;
                let tier = t as u8 + 1;
                let lines: Vec<SharedString> =
                    std::iter::once(SharedString::from(format!("T{tier} · {}", tr!("lvl {}", mods[tid].lvl))))
                        .chain(game_ranged(&mods[tid].text, pt).into_iter().map(SharedString::from))
                        .collect();
                div()
                    .id(ElementId::Name(format!("cr-ed-tier:{tid}").into()))
                    .h(px(20.))
                    .px(px(5.))
                    .flex()
                    .items_center()
                    .rounded(px(3.))
                    .border_1()
                    .border_color(rgb(if on { theme::ACCENT } else { theme::BORDER }))
                    .when(on, |d| d.bg(rgba(theme::with_alpha(theme::ACCENT, 0.14))))
                    .text_size(px(11.))
                    .text_color(rgb(tier_color(tier)))
                    .when(mods[tid].lvl > item.ilvl, |d| d.opacity(0.5))
                    .cursor_pointer()
                    .hover(|d| d.border_color(rgb(theme::BORDER_HI)))
                    .child(format!("T{tier}"))
                    .tooltip(tip(lines))
                    .on_click(cx.listener(move |this, _, _, cx| this.hand_set_tier(host, at, tid, cx)))
            });
            body = body.child(prop_row(tr!("Tier"), div().flex().flex_wrap().gap(px(3.)).children(chips)));
        }

        // Its values: Enter takes the typed ones.
        let ranges = craft::ranges(&d.text);
        if !ranges.is_empty() {
            let inputs = self.hand_value_inputs(host, &d.text, cx);
            let (low, high): (Vec<f64>, Vec<f64>) = ranges.iter().map(|&(lo, hi, _)| (lo, hi)).unzip();
            let fields = inputs.into_iter().zip(&ranges).map(|(input, &r)| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(div().w(px(54.)).flex_none().child(input))
                    .child(small(range_text(r), theme::FAINT))
            });
            body = body.child(prop_row(
                tr!("Values"),
                div().flex().flex_col().gap(px(4.)).child(div().flex().flex_wrap().gap(px(6.)).children(fields)).child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.))
                        .child(link(
                            "cr-ed-min",
                            tr!("Lowest"),
                            cx.listener(move |this, _, _, cx| this.hand_set_values(host, at, low.clone(), cx)),
                        ))
                        .child(link(
                            "cr-ed-max",
                            tr!("Highest"),
                            cx.listener(move |this, _, _, cx| this.hand_set_values(host, at, high.clone(), cx)),
                        ))
                        .child(link(
                            "cr-ed-roll",
                            tr!("Roll again"),
                            cx.listener(move |this, _, _, cx| this.hand_reroll_values(host, at, cx)),
                        ))
                        .child(small(tr!("Enter takes the values typed."), theme::FAINT)),
                ),
            ));
        }

        // Fractured or desecrated, where the item allows it: the Abyssal Lords' own are always desecrated,
        // Bloodforged ones always fractured.
        let lords = kind.desecrated.contains(&id);
        let blood = !d.blood.is_empty();
        let (fractured, desecrated) = (m.fractured, m.desecrated);
        let mut states = div().flex().flex_wrap().gap(px(4.));
        if !blood {
            states = states.child(choice(
                "cr-ed-fractured",
                i18n::game_word("fractured"),
                fractured,
                cx.listener(move |this, _, _, cx| {
                    this.hand_edit(host, |it, _| it.with_marks(at, !fractured, desecrated), cx);
                }),
            ));
        }
        if !lords && item.can_desecrate(id) {
            states = states.child(choice(
                "cr-ed-desecrated",
                i18n::game_word("desecrated"),
                desecrated,
                cx.listener(move |this, _, _, cx| {
                    this.hand_edit(host, |it, _| it.with_marks(at, fractured, !desecrated), cx);
                }),
            ));
        }
        let fixed = if lords {
            Some(tr!("An Abyssal Lord's modifier: always desecrated."))
        } else if blood {
            Some(tr!("A Bloodforged modifier: always fractured."))
        } else if d.essence {
            Some(tr!("A crafted modifier (essence, alloy or Liquid Emotion)."))
        } else {
            None
        };
        body = body.child(prop_row(
            tr!("State"),
            div().flex().flex_col().gap(px(3.)).child(states).children(fixed.map(|f| small(f, theme::FAINT))),
        ));
        Some(body)
    }

    /// The item's rarity (when `rarity`), quality and augment sockets, each changed by hand.
    pub(crate) fn hand_props(
        &mut self,
        host: Host,
        item: &CraftItem,
        rarity: bool,
        pt: Option<&PtDicts>,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut props = div().flex().flex_col().gap(px(4.));
        let rarities = [Rarity::Normal, Rarity::Magic, Rarity::Rare].map(|r| {
            let word = match r {
                Rarity::Normal => i18n::game_word("normal"),
                Rarity::Magic => i18n::game_word("magic"),
                Rarity::Rare => i18n::game_word("rare"),
            };
            let on = item.rarity == r;
            choice(
                ElementId::Name(format!("cr-rarity:{}", r.name()).into()),
                word,
                on,
                cx.listener(move |this, _, _, cx| {
                    this.hand_edit(host, |it, _| it.with_rarity(r), cx);
                }),
            )
            .when(on, |d| d.text_color(rgb(rarity_color(r.name()))))
        });
        if rarity {
            props = props.child(prop_row(tr!("Rarity"), div().flex().flex_wrap().gap(px(4.)).children(rarities)));
        }

        // Quality, on armour and weapons: what it adds to the defences next to it.
        let q = item.item_quality;
        let limit = item.quality_limit().max(q);
        if limit > 0 {
            let set = |to: u32, cx: &mut Context<Self>| -> OnClick {
                Box::new(cx.listener(move |this: &mut Self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>| {
                    this.hand_edit(host, |it, _| it.with_quality(to), cx);
                }))
            };
            let gains = gains_text(&item.defence_gain(DefenceSource::Quality));
            let row = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(4.))
                .child(step_button("cr-q-down", "−", q > 0, set(q.saturating_sub(1), cx)))
                .child(
                    div()
                        .w(px(36.))
                        .flex()
                        .justify_center()
                        .text_size(px(12.))
                        .text_color(rgb(if q > 0 { QUALITY } else { theme::MUTED }))
                        .child(format!("+{q}%")),
                )
                .child(step_button("cr-q-up", "+", q < limit, set(q + 1, cx)))
                .child(div().w(px(6.)))
                .child(choice("cr-q-none", "0%", q == 0, set(0, cx)).px(px(6.)))
                .child(choice("cr-q-max", format!("{limit}%"), q == limit, set(limit, cx)).px(px(6.)));
            let col = div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(row)
                .when(!gains.is_empty(), |d| d.child(small(gains, theme::GOOD)));
            props = props.child(prop_row(i18n::game_word("quality"), col));
        }

        // Augment sockets: how many, and what each holds (a click opens its list).
        let n = item.sockets.len();
        let most = item.socket_limit().max(n);
        if most > 0 {
            let open = self.hand_socket_open(host);
            let count = |to: usize, cx: &mut Context<Self>| -> OnClick {
                Box::new(cx.listener(move |this: &mut Self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>| {
                    this.hand_edit(host, |it, _| it.with_socket_count(to), cx);
                }))
            };
            let mut row = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(4.))
                .child(step_button("cr-sock-down", "−", n > 0, count(n.saturating_sub(1), cx)))
                .child(div().w(px(36.)).flex().justify_center().text_size(px(12.)).child(format!("{n}/{most}")))
                .child(step_button("cr-sock-up", "+", n < most, count(n + 1, cx)));
            for s in 0..n {
                let aug = item.sockets[s].and_then(|a| augment::all().get(a));
                let (name, color) = match aug {
                    Some(a) => (game_name(&a.name), augment_color(&a.kind)),
                    None => (tr!("Empty").to_string(), theme::FAINT),
                };
                let mut lines: Vec<SharedString> = vec![name.clone().into()];
                lines.extend(game_lines(&item.socket_lines(s), pt).into_iter().map(SharedString::from));
                let gains = gains_text(&item.defence_gain(DefenceSource::Socket(s)));
                if !gains.is_empty() {
                    lines.push(gains.into());
                }
                lines.push(tr!("Click to change it.").into());
                let on = open == Some(s);
                row = row.child(
                    div()
                        .id(ElementId::Name(format!("cr-sock:{s}").into()))
                        .max_w(px(150.))
                        .h(px(20.))
                        .px(px(6.))
                        .flex()
                        .items_center()
                        .rounded(px(3.))
                        .border_1()
                        .border_color(rgb(if on { theme::ACCENT_DIM } else { theme::BORDER_HI }))
                        .bg(rgb(if on { theme::PANEL_HI } else { theme::PANEL }))
                        .text_size(px(11.))
                        .text_color(rgb(color))
                        .cursor_pointer()
                        .hover(|d| d.border_color(rgb(theme::ACCENT_DIM)))
                        .child(div().truncate().child(name))
                        .tooltip(tip(lines))
                        .on_click(cx.listener(move |this, _, _, cx| this.hand_toggle_socket(host, s, cx))),
                );
            }
            let mut col = div().flex().flex_col().gap(px(4.)).child(row);
            if let Some(s) = open.filter(|&s| s < n) {
                col = col.child(self.hand_augment_list(host, item, s, pt, cx));
            }
            props = props.child(prop_row(tr!("Sockets"), col));
        }
        props
    }

    /// The augments that fit a socket, with what each adds on this item: a click puts it in.
    fn hand_augment_list(
        &mut self,
        host: Host,
        item: &CraftItem,
        socket: usize,
        pt: Option<&PtDicts>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let cls = &item.kind().cls;
        let current = item.sockets.get(socket).copied().flatten();
        let entry = |key: String,
                     name: String,
                     color: u32,
                     effect: String,
                     pick: Option<usize>,
                     cx: &mut Context<Self>| {
            let on = current == pick;
            let lines: Vec<SharedString> =
                [name.clone(), effect.clone()].into_iter().filter(|l| !l.is_empty()).map(SharedString::from).collect();
            div()
                .id(ElementId::Name(key.into()))
                .flex()
                .items_center()
                .gap(px(6.))
                .px(px(5.))
                .py(px(2.))
                .rounded(px(3.))
                .cursor_pointer()
                .when(on, |d| d.bg(rgba(theme::with_alpha(theme::ACCENT, 0.1))))
                .hover(|d| d.bg(rgb(theme::PANEL_HI)))
                .child(div().w(px(118.)).flex_none().truncate().text_size(px(11.)).text_color(rgb(color)).child(name))
                .child(small(effect, theme::MUTED).flex_1().min_w(px(0.)).truncate())
                .tooltip(tip(lines))
                .on_click(cx.listener(move |this, _, _, cx| this.hand_set_augment(host, socket, pick, cx)))
        };
        let mut list =
            vec![entry("cr-aug:none".into(), tr!("Empty socket").into(), theme::FAINT, String::new(), None, cx)];
        for a in item.augment_choices() {
            let x = &augment::all()[a];
            let lines: Vec<String> =
                augment::lines_on(x, cls).into_iter().filter(|l| !l.contains('[')).map(str::to_string).collect();
            let effect = game_lines(&lines, pt).join(" · ");
            list.push(entry(format!("cr-aug:{a}"), game_name(&x.name), augment_color(&x.kind), effect, Some(a), cx));
        }
        div()
            .id("cr-aug-list")
            .max_h(px(200.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .p(px(3.))
            .rounded(px(4.))
            .border_1()
            .border_color(rgb(theme::BORDER_HI))
            .bg(rgb(theme::BG))
            .children(list)
    }

    /// What the steps used up, and what it would have cost at poe.ninja's prices.
    fn craft_spent(&mut self, pics: &Pics, cx: &mut Context<Self>) -> Option<Div> {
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
                            .w(px(30.))
                            .flex_none()
                            .font_family(theme::FONT_MONO)
                            .text_size(px(12.))
                            .child(format!("{n}×")),
                    )
                    .child(icon(currency_pic(pics, name), name, 20.))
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

    /// Every modifier the item kind can roll, by group with its tiers, and the odds of the currency picked: the
    /// chance an orb adds each one, or an abyssal bone offers it among the choices.
    fn craft_pool(&mut self, pt: Option<&PtDicts>, cx: &mut Context<Self>) -> Div {
        let filter = self.search_input(MOD_KEY, tr!("Filter modifiers…"), cx);
        let query = self.query(MOD_KEY, cx).trim().to_lowercase();
        let c = &mut self.pages.craft;
        let Some(s) = c.session.as_ref() else { return div() };
        let item = s.item.clone();
        let kind = item.kind();
        let choices = OddsFor::choices(&item);
        let usable = |o: OddsFor| item.check(&o.action(c.grade), &c.omens).is_ok();
        let odds_for =
            c.odds_for.filter(|o| choices.contains(o) && usable(*o)).unwrap_or_else(|| OddsFor::natural(&item));
        let bone = matches!(odds_for, OddsFor::Bone(_));
        let reforge = odds_for == OddsFor::Reforge;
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
        let open = c.hand.open.clone();
        let grade = c.grade;
        let omens = c.omens.clone();
        let (price, rates) = {
            let st = self.state.read(cx);
            (st.market.divine_by_name(&action.item_name(kind)), st.market.rates)
        };

        let chooser = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(4.))
            .child(small(tr!("Odds for"), theme::FAINT).pr(px(4.)))
            .children(choices.into_iter().map(|o| {
                let ok = item.check(&o.action(grade), &omens).is_ok();
                choice(
                    ElementId::Name(format!("cr-odds:{o:?}").into()),
                    action_label(&o.action(grade), kind),
                    o == odds_for,
                    cx.listener(move |this, _, _, cx| {
                        this.pages.craft.odds_for = Some(o);
                        cx.notify();
                    }),
                )
                .when(!ok, |d| d.opacity(0.5))
            }));
        let orb_name = action_label(&action, kind);
        let gold = |text: String| {
            div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(theme::GOLD)).child(text)
        };
        let summary = match (&odds, targets.is_empty()) {
            (None, _) => small(tr!("{} can't be used on the item now.", orb_name), theme::WARN),
            (Some(_), true) => {
                small(tr!("Click a tier's ☆ to make it a target, with the better tiers of its group."), theme::MUTED)
            }
            (Some(o), false) if bone => div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(gold(tr!("{}: {} to offer a target among the three choices", orb_name, chance_text(o.any))))
                .children(o.rerolled.map(|r| {
                    small(
                        tr!(
                            "{} with the choices rolled again ({})",
                            chance_text(r),
                            game_name(Omen::AbyssalEchoes.name())
                        ),
                        theme::MUTED,
                    )
                })),
            // Marks take currency each: no tries to count.
            (Some(o), false) if reforge => gold(tr!("{}: {} to make a target", orb_name, chance_text(o.any))),
            (Some(o), false) => {
                let tries = (o.any > 0.0).then(|| (1.0 / o.any).round().max(1.0));
                let line = tries.map(|n| match price {
                    Some(p) => {
                        tr!("About 1 in {} tries from this item (≈ {})", format_number(n), value_label(p * n, rates))
                    }
                    None => tr!("About 1 in {} tries from this item", format_number(n)),
                });
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(gold(tr!("{}: {} to add a target", orb_name, chance_text(o.any))))
                    .children(line.map(|l| small(l, theme::MUTED)))
            }
        };
        let sampled = odds.as_ref().is_some_and(|o| !o.exact);

        let fams: HashSet<&str> =
            item.mods.iter().filter_map(|m| m.def()).flat_map(|d| d.fam.iter().map(String::as_str)).collect();
        let mods = &craft::data().mods;
        let shown = |g: usize| {
            query.is_empty()
                || kind.groups[g].tiers.iter().any(|&(id, _)| {
                    game_ranged(&mods[id].text, pt).join(" ").to_lowercase().contains(&query)
                        || mods[id].name.to_lowercase().contains(&query)
                })
        };
        let of = |affix: u8, desecrated: bool, blood: bool| -> Vec<usize> {
            (0..kind.groups.len())
                .filter(|&g| {
                    let group = &kind.groups[g];
                    group.affix == affix && group.desecrated == desecrated && group.blood == blood && shown(g)
                })
                .collect()
        };
        // (title, groups, the colour of a section of special modifiers, whose rows say their side).
        let mut sections: Vec<(String, Vec<usize>, Option<u32>)> = vec![
            (tr!("Prefixes").into(), of(PREFIX, false, false), None),
            (tr!("Suffixes").into(), of(SUFFIX, false, false), None),
        ];
        if kind.bone().is_some() {
            let lords = [of(PREFIX, true, false), of(SUFFIX, true, false)].concat();
            sections.push((tr!("Desecrated modifiers").into(), lords, Some(DESECRATED)));
        }
        if !kind.bloodmarks.is_empty() {
            let blood = [of(PREFIX, false, true), of(SUFFIX, false, true)].concat();
            let title = tr!("{} modifiers", i18n::game_word_plural("bloodforged"));
            sections.push((title, blood, Some(MARK)));
        }
        let mut list = div().flex().flex_col().gap(px(1.));
        for (title, groups, special) in sections {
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
                let lord = lord_name(&mods[best].lord);
                let vial = vial_of(&mods[best].blood).map(game_name);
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
                    .when(special.is_some(), |d| {
                        d.child(small(affix_tag(group.affix), theme::FAINT).w(px(10.)).flex_none())
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .text_size(px(12.))
                            .text_color(rgb(if rollable.is_empty() || on_item {
                                theme::FAINT
                            } else {
                                special.unwrap_or(theme::TEXT)
                            }))
                            .child(text),
                    )
                    .when_some(target_tier, |d, t| d.child(chip(format!("★ T{}+", t + 1), theme::GOLD)))
                    .when(!lord.is_empty(), |d| d.child(chip(lord, DESECRATED)))
                    .when_some(vial, |d, v| d.child(chip(v, MARK)))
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
                        let open = &mut this.pages.craft.hand.open;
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
                                )
                                .child(add_button(Host::Craft, id, cx)),
                        );
                    }
                }
            }
        }
        // The crafted modifiers essences, alloys and Liquid Emotions add: put on by hand only.
        let crafted: Vec<(usize, Vec<&str>)> = item
            .crafted_pool()
            .into_iter()
            .filter(|(id, names)| {
                query.is_empty()
                    || game_ranged(&mods[*id].text, pt).join(" ").to_lowercase().contains(&query)
                    || names.iter().any(|n| game_name(n).to_lowercase().contains(&query))
            })
            .collect();
        if !crafted.is_empty() {
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .pt(px(6.))
                    .child(section_title(tr!("Crafted modifiers")))
                    .child(small(crafted.len().to_string(), theme::FAINT))
                    .child(small(tr!("from essences, alloys and Liquid Emotions"), theme::FAINT)),
            );
            for (id, names) in crafted {
                let d = &mods[id];
                let on_item = d.fam.iter().any(|f| fams.contains(f.as_str()));
                let names: Vec<String> = names.iter().map(|n| game_name(n)).collect();
                let from = match names.len() {
                    0 => String::new(),
                    1 => names[0].clone(),
                    n => format!("{} +{}", names[0], n - 1),
                };
                let mut lines: Vec<SharedString> =
                    game_ranged(&d.text, pt).into_iter().map(SharedString::from).collect();
                lines.extend(names.into_iter().map(SharedString::from));
                list = list.child(
                    div()
                        .id(ElementId::Name(format!("cr-crafted:{id}").into()))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .min_h(px(22.))
                        .px(px(4.))
                        .rounded(px(3.))
                        .hover(|d| d.bg(rgba(theme::with_alpha(theme::PANEL_HI, 0.8))))
                        .child(small(affix_tag(d.affix), theme::FAINT).w(px(10.)).flex_none())
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .text_size(px(12.))
                                .text_color(rgb(if on_item { theme::FAINT } else { ESSENCE }))
                                .child(game_ranged(&d.text, pt).join(" / ")),
                        )
                        .when(on_item, |r| r.child(chip(tr!("on item"), theme::MUTED)))
                        .child(small(from, theme::FAINT).max_w(px(140.)).truncate().flex_none())
                        .child(add_button(Host::Craft, id, cx))
                        .tooltip(tip(lines)),
                );
            }
        }
        // How the + puts a modifier on the item.
        let add_row = self.hand_add_as_row(Host::Craft, &item, cx);
        let note = if bone {
            tr!(
                "Chance each modifier is among the three choices when it's revealed. The choices are a guess: the game doesn't publish them."
            )
        } else if reforge {
            tr!("Chance each modifier comes from the item's marks. Open a group for its tiers.")
        } else {
            tr!("Open a group for its tiers: level, share of the group's weight and chance.")
        };
        let sampled_note = if reforge {
            tr!("Counted over 4000 tries (several marks have too many ways to count).")
        } else {
            tr!("Counted over 4000 tries (four modifiers have too many ways to count).")
        };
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
            .when(sampled, |d| d.child(small(sampled_note, theme::FAINT)))
            .child(small(note, theme::FAINT))
            .child(add_row)
            .child(list)
    }
}

/// A pool modifier's +: puts it on the item, as "Add as" says.
pub(crate) fn add_button(host: Host, id: usize, cx: &mut Context<MainWindow>) -> Stateful<Div> {
    step_button(
        ElementId::Name(format!("cr-add:{id}").into()),
        "+",
        true,
        cx.listener(move |this, _, _, cx| this.hand_add(host, id, cx)),
    )
    .size(px(18.))
    .text_color(rgb(theme::ACCENT))
    .tooltip(tip(vec![tr!("Put it on the item").into()]))
}

/// A modifier's ✕: takes it off the item.
fn remove_button(host: Host, i: usize, cx: &mut Context<MainWindow>) -> Stateful<Div> {
    step_button(
        ElementId::Name(format!("cr-del:{i}").into()),
        "✕",
        true,
        cx.listener(move |this, _, _, cx| this.hand_remove(host, i, cx)),
    )
    .tooltip(tip(vec![tr!("Remove this modifier").into()]))
}

/// The item's own defences (those its base has): the base's value and the item's, with its modifiers, augments and
/// quality. `None` for items without any (jewellery).
pub(crate) fn craft_defences(item: &CraftItem) -> Option<Div> {
    let values = item.defences();
    if values.is_empty() {
        return None;
    }
    let rows = values.into_iter().map(|v| {
        let changed = (v.value - v.base).abs() >= 0.5;
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(
                div()
                    .flex_1()
                    .text_size(px(12.))
                    .text_color(rgb(theme::MUTED))
                    .child(i18n::game_word(v.defence.word())),
            )
            .child(
                div()
                    .font_family(theme::FONT_MONO)
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(if changed { theme::ACCENT_HI } else { theme::TEXT }))
                    .child(defence_text(v.defence, v.value)),
            )
            .child(
                small(tr!("base {}", defence_text(v.defence, v.base)), theme::FAINT)
                    .w(px(72.))
                    .flex_none()
                    .flex()
                    .justify_end(),
            )
    });
    Some(
        div()
            .flex()
            .flex_col()
            .gap(px(1.))
            .px(px(6.))
            .py(px(4.))
            .rounded(px(4.))
            .bg(rgba(theme::with_alpha(theme::BG, 0.6)))
            .children(rows),
    )
}

/// What Hinekora's Lock shows: the item after the currency picked, its new modifiers marked.
fn craft_foreseen(
    item: &CraftItem,
    foreseen: Option<(Action, Result<craft::Outcome, &'static str>)>,
    pt: Option<&PtDicts>,
) -> Div {
    let kind = item.kind();
    let frame = div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .p(px(6.))
        .rounded(px(4.))
        .border_1()
        .border_color(rgb(theme::ACCENT_DIM))
        .bg(rgba(theme::with_alpha(theme::ACCENT, 0.06)));
    let Some((action, out)) = foreseen else {
        return frame.child(small(
            tr!("{}: pick a currency to see its result before you use it.", game_name("Hinekora's Lock")),
            theme::MUTED,
        ));
    };
    let name = game_name(&action.item_name(kind));
    let out = match out {
        Ok(o) => o.item,
        Err(why) => return frame.child(small(tr!("Foreseen with {}: {}", name, why), theme::WARN)),
    };
    let mut frame = frame.child(small(tr!("Foreseen with {}:", name), theme::ACCENT));
    let order: Vec<usize> = (0..out.mods.len())
        .filter(|&i| out.mods[i].affix == PREFIX)
        .chain((0..out.mods.len()).filter(|&i| out.mods[i].affix == SUFFIX))
        .collect();
    for i in order {
        let m = &out.mods[i];
        let new = !item.mods.contains(m);
        let lines = if m.unrevealed.is_some() {
            vec![tr!("Unrevealed desecrated modifier").to_string()]
        } else {
            game_lines(&out.lines_of(m), pt)
        };
        frame = frame.child(
            div()
                .flex()
                .gap(px(6.))
                .child(small(if new { "+" } else { "" }, theme::GOOD).w(px(8.)).flex_none())
                .child(small(affix_tag(m.affix), theme::FAINT).w(px(12.)).flex_none())
                .child(
                    div()
                        .flex_1()
                        .text_size(px(11.))
                        .text_color(rgb(if new { theme::GOOD } else { theme::MUTED }))
                        .children(lines),
                ),
        );
    }
    if out.mods.is_empty() {
        frame = frame.child(small(tr!("No modifiers."), theme::MUTED));
    }
    frame
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind(id: &str) -> usize {
        craft::data().kinds.iter().position(|k| k.id == id).unwrap()
    }

    #[test]
    fn item_types_group_and_filter() {
        let all = craft_type_rows("");
        assert_eq!(all[0].group, "Jewellery");
        let body = all.iter().find(|r| r.cls == "Body Armours").unwrap();
        let bases: usize = craft::data().kinds.iter().filter(|k| k.cls == "Body Armours").map(|k| k.bases.len()).sum();
        assert_eq!(body.bases, bases);
        // One row per class: attributes and jewels are picked in the base menu.
        assert_eq!(all.iter().filter(|r| r.cls == "Jewels").count(), 1);
        let sw: Vec<&str> = craft_type_rows("sw").iter().map(|r| r.cls).collect();
        assert_eq!(sw, ["One Hand Swords", "Two Hand Swords"]);
        assert_eq!(craft_type_rows("sw")[0].hit, Some(9..11));
    }

    #[test]
    fn bases_by_attribute_or_all_while_typing() {
        let dex = kind("boots_dex");
        let one = craft_base_rows(dex, Some(dex), "");
        assert!(!one.is_empty() && one.iter().all(|r| r.kind == dex));
        // Every attribute, the item's own first.
        let all = craft_base_rows(dex, None, "");
        assert_eq!(all[0].kind, dex);
        assert!(all.iter().any(|r| r.kind == kind("boots_str")));
        // Typing searches every attribute, whatever the chip.
        let studded = craft_base_rows(dex, Some(dex), "studded");
        assert_eq!(studded[0].kind, dex);
        assert!(studded.iter().any(|r| r.kind != dex));
        assert!(studded.iter().all(|r| r.label.to_lowercase().contains("studded")));
        // The chips, in attribute order.
        let chips: Vec<&str> = attr_variants(dex).iter().map(|&k| craft::data().kinds[k].attr.as_str()).collect();
        assert_eq!(chips[..3], ["str", "dex", "int"]);
    }

    #[test]
    fn jewels_list_every_jewel() {
        let ruby = kind("ruby");
        assert!(attr_variants(ruby).is_empty());
        let rows = craft_base_rows(ruby, Some(ruby), "");
        let jewels = craft::data().kinds.iter().filter(|k| k.cls == "Jewels").count();
        assert_eq!(rows.len(), jewels);
        assert_eq!(craft_base_rows(ruby, Some(ruby), "time-lost").len(), 4);
    }

    #[test]
    fn typed_text_lights_up() {
        assert_eq!(find_ci("Steeltoe Boots", "toe"), Some(5..8));
        assert_eq!(find_ci("Steeltoe Boots", ""), None);
        assert_eq!(find_ci("Steeltoe Boots", "x"), None);
    }
}
