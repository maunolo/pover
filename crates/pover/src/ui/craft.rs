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
    self, Action, Bone, Catalyst, CraftItem, CraftMod, Crafted, Defence, DefenceSource, Element, Faction, FreeStep,
    Grade, KindDef, Mark, MetaRune, Odds, Omen, OmenFor, PREFIX, Rarity, Rng, SUFFIX, Session, Vaal,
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
use crate::ui::price::{augment_color, sort_augments};
use crate::ui::text_input::TextInput;
use crate::ui::widgets::{
    OnClick, button, chip, choice, highlighted, link, menu_panel, one_line, panel, picture_select_box, primary_button,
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
/// Desecrated in a theme whose accent is close to the terracotta above (Ember's copper, an orange accent of the
/// player's): a dusty rose, so a desecrated line never reads as a picked chip or a link.
const DESECRATED_ALT: u32 = 0xe0909a;

/// The colour of desecrated modifiers in the current theme: [`DESECRATED`], or [`DESECRATED_ALT`] when the accent
/// would look the same.
pub(crate) fn desecrated() -> u32 {
    let distance = |a: u32, b: u32| -> i32 {
        [16, 8, 0].iter().map(|s| ((a >> s & 0xff) as i32 - (b >> s & 0xff) as i32).abs()).sum()
    };
    let accent = theme::accent();
    if distance(accent, DESECRATED) >= 120 || distance(accent, DESECRATED) >= distance(accent, DESECRATED_ALT) {
        DESECRATED
    } else {
        DESECRATED_ALT
    }
}
const FRACTURED: u32 = 0xc9a66b;
pub(crate) const ESSENCE: u32 = 0xb48ad8;
const ENCHANT: u32 = 0x9fb8e8;
/// The game's colour for implicit modifiers, as the Build page's item cards draw them.
const IMPLICIT: u32 = 0x8ea8ff;
pub(crate) const CORRUPTED: u32 = 0xd25b5b;
const QUALITY: u32 = 0x8fc7a0;
/// Forgemarks, Bloodmarks and Bloodforged modifiers: an orchid of their own, apart from the red of danger and
/// corruption and from the essences' lilac.
pub(crate) const MARK: u32 = 0xd57fbf;
/// The lines socketed augments add, as the price check draws runes.
const RUNE: u32 = 0x9fd3e6;

/// Most tries of "Repeat until targets".
const REPEAT_MAX: u32 = 1000;

/// Side of a currency slot, and of its picture.
const SLOT: f32 = 44.;
const SLOT_ICON: f32 = 36.;
/// A Conquerors of Wraeclast tile: wider, for its whole name on two lines.
const MARK_SLOT: f32 = 62.;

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

/// The step a currency's omens change: those omens show under its card when it's picked.
fn omen_for(a: &Action) -> Option<OmenFor> {
    Some(match a {
        Action::Exalted(_) => OmenFor::Exalted,
        Action::Chaos(_) => OmenFor::Chaos,
        Action::Annulment => OmenFor::Annulment,
        Action::Divine => OmenFor::Divine,
        Action::Desecrate(_) => OmenFor::Desecration,
        Action::Essence(n) if EssenceTier::of(n) == EssenceTier::Perfect => OmenFor::Essence,
        _ => return None,
    })
}

/// The currency can add a modifier, so repeating it until a target lands can end.
fn adds_modifiers(a: &Action) -> bool {
    !matches!(
        a,
        Action::Annulment
            | Action::Divine
            | Action::Fracturing
            | Action::Sacrifice
            | Action::Architect
            | Action::Lock
            | Action::Catalyst(_)
            | Action::Flux(_)
            | Action::Rune(_)
            | Action::Reveal { .. }
            | Action::Reroll(_)
    )
}

/// A reason as the end of a sentence: "...here: only an Orb of Sacrifice...".
fn lower_first(text: &str) -> String {
    let mut c = text.chars();
    match c.next() {
        // Keep names ("Omen of...", "Exalted Orb...") as they are: only a plain first word is lowered.
        Some(f)
            if f.is_uppercase()
                && text.split(' ').next().is_some_and(|w| {
                    ["Only", "The", "No", "It", "A", "An", "This", "Needs", "Works", "Can't", "Not"].contains(&w)
                }) =>
        {
            f.to_lowercase().chain(c).collect()
        }
        _ => text.to_string(),
    }
}

/// Vaal currency from Atziri's Temple, for corrupted items.
const TEMPLE: [Action; 2] = [Action::Architect, Action::Sacrifice];
/// The currency sections folded at first (their ids).
const FOLDED: [&str; 5] = ["cr-alloys", "cr-liquids", "cr-catalysts", "cr-fluxes", "cr-runes"];

/// A currency section: open, its title and `body` under the others; folded, its title only, on the shared row.
fn shelve(
    secs: Div,
    shelf: &mut Vec<Stateful<Div>>,
    head: Stateful<Div>,
    folded: bool,
    body: impl FnOnce(Div) -> Div,
) -> Div {
    if folded {
        shelf.push(head);
        secs
    } else {
        body(secs.child(head))
    }
}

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
            "A Forgemark takes the place of a modifier of your choice. The Forgemaster's Bench turns it into a fractured modifier of the same side (a guess: the game doesn't say)."
        ),
        Action::Mark(Mark::Forge(Grade::Greater), _) => tr!(
            "A Greater Forgemark takes the place of a modifier of your choice. The Forgemaster's Bench turns it into a fractured modifier of level 35 or more, of the same side (a guess: the game doesn't say)."
        ),
        Action::Mark(Mark::Forge(Grade::Perfect), _) => tr!(
            "A Perfect Forgemark takes the place of a modifier of your choice. The Forgemaster's Bench turns it into a fractured modifier of level 50 or more, of the same side (a guess: the game doesn't say)."
        ),
        Action::Mark(Mark::Upgrade, _) => tr!(
            "An Upgrading Forgemark goes on a modifier of your choice: the Forgemaster's Bench makes it one tier better, fractured. Items up to level 35."
        ),
        Action::Mark(Mark::Blood(_), _) => tr!(
            "A Bloodmark takes the place of a suffix of your choice. The Forgemaster's Bench turns it into a fractured Bloodforged modifier, each as likely. One per item, from item level 65."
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
    /// The socket whose list a click outside just closed, so the click on its chip doesn't open it again.
    socket_closed: Option<(usize, Instant)>,
    add_as: AddAs,
    /// Pool groups showing their tiers.
    pub open: HashSet<usize>,
    /// The editor just opened: the Crafting page scrolls it into view once it is drawn.
    pub reveal: std::rc::Rc<std::cell::Cell<bool>>,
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
    /// The currency sections with nothing usable on the item are shown too.
    pub show_unusable: bool,
    /// The "Odds for" chips the item can't take are shown (struck out) too, not only counted.
    show_unusable_odds: bool,
    /// The currency sections folded to their title (a click on it opens them again).
    folded: HashSet<&'static str>,
    rng: Rng,
    odds: Option<(OddsKey, Option<Odds>)>,
    /// The page's scroll, to bring an editor that opens below the window's edge into view.
    pub scroll: gpui::ScrollHandle,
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
            show_unusable: false,
            show_unusable_odds: false,
            // The ones that only fix the item or add a known modifier start folded: the orbs, essences, bones and
            // omens stay in view.
            folded: FOLDED.into_iter().collect(),
            rng: Rng::from_time(),
            scroll: gpui::ScrollHandle::new(),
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
        Some(d) => lines.iter().map(|l| pt_decimals(&d.pt_stat(l, None))).collect(),
        None => lines.iter().map(|l| singular(l)).collect(),
    }
}

/// The game data writes a few lines in the plural whatever the number ("Can have 1 additional Crafted Modifiers"
/// for Astrid's Creativity): with 1, the singular.
fn singular(line: &str) -> String {
    match line.strip_suffix("Modifiers") {
        Some(head) if head.starts_with("Can have 1 additional ") => format!("{head}Modifier"),
        _ => line.to_string(),
    }
}

/// The Portuguese client writes decimals with a comma ("a cada 0,5 segundo"): the numbers Pover fills in follow it.
fn pt_decimals(line: &str) -> String {
    let c: Vec<char> = line.chars().collect();
    (0..c.len())
        .map(|i| {
            let between = i > 0 && i + 1 < c.len() && c[i - 1].is_ascii_digit() && c[i + 1].is_ascii_digit();
            if c[i] == '.' && between { ',' } else { c[i] }
        })
        .collect()
}

/// Lines with their roll ranges, in the game client's language when its lists are loaded.
/// A hybrid modifier's parts one under the other, so a line never wraps in the middle of a part.
fn hybrid(lines: Vec<String>) -> Div {
    div().flex().flex_col().children(lines)
}

pub(crate) fn game_ranged(text: &[String], pt: Option<&PtDicts>) -> Vec<String> {
    match pt.filter(|d| d.has_stats()) {
        Some(d) => craft::pt_ranged(text, d).iter().map(|l| pt_decimals(l)).collect(),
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

/// A heading of the augment list, in its order.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum AugmentSection {
    /// Raises the item's defences in this socket.
    Defence,
    Runes,
    Ancient,
    Warding,
    /// Runes with a name ("Craiceann's Rune of Warding", "Legacy of …").
    Named,
    /// Soul cores, idols…: by the kind's place in the list.
    Kind(usize, String),
}

impl AugmentSection {
    fn label(&self) -> String {
        match self {
            Self::Defence => tr!("Raise this item's defences").to_string(),
            Self::Runes => crate::ui::price::kind_label("Rune").to_string(),
            Self::Ancient => tr!("Ancient runes").to_string(),
            Self::Warding => tr!("Warding runes").to_string(),
            Self::Named => tr!("Named runes").to_string(),
            Self::Kind(_, kind) => crate::ui::price::kind_label(kind).to_string(),
        }
    }
}

/// Where an augment goes in the list, with its family and tier there ("Greater Body Rune" → runes, "Body Rune",
/// 2), from its name: Lesser, plain, Greater and Perfect in that order.
fn augment_section(kind: &str, name: &str, defence: bool) -> (AugmentSection, String, u8) {
    let (family, tier) = [("Lesser ", 0u8), ("Greater ", 2), ("Perfect ", 3)]
        .iter()
        .find_map(|(p, t)| name.strip_prefix(p).map(|rest| (rest.to_string(), *t)))
        .unwrap_or_else(|| (name.to_string(), 1));
    let section = if kind != "Rune" {
        let order = ["Rune", "Soul Core", "Idol", "Abyssal Eye"].iter().position(|k| *k == kind).unwrap_or(9);
        AugmentSection::Kind(order, kind.to_string())
    } else if name.contains('\'') || name.starts_with("Legacy of ") {
        AugmentSection::Named
    } else if name.starts_with("Ancient ") {
        AugmentSection::Ancient
    } else if name.starts_with("Warding Rune") {
        AugmentSection::Warding
    } else {
        AugmentSection::Runes
    };
    let section = if defence { AugmentSection::Defence } else { section };
    // Out of the rune families, the list's own order (the strongest first) is kept.
    match section {
        AugmentSection::Runes | AugmentSection::Defence if kind == "Rune" => (section, family, tier),
        _ => (section, String::new(), 0),
    }
}

fn small(text: impl Into<SharedString>, color: u32) -> Div {
    div().text_size(px(11.)).text_color(rgb(color)).child(text.into())
}

/// A poe.ninja value as the page writes it, prices and costs alike: whole exalted (decimals only under one), with
/// the divines beside them from one divine up ("883 ex · 3.6 div": no brackets, it often sits inside some), in the
/// language's decimal mark. Without the exalted rate, divines.
fn cost(divine: f64, rates: Option<pover_core::ninja::Rates>) -> String {
    use pover_core::trade::format_amount;
    match rates {
        Some(r) if r.exalted > 0.0 => {
            let ex = divine * r.exalted;
            let ex = if ex >= 1.0 { format_amount(ex.round()) } else { format_amount(ex) };
            if divine >= 1.0 {
                i18n::decimal(&format!("{ex} ex · {} div", format_amount((divine * 10.0).round() / 10.0)))
            } else {
                i18n::decimal(&format!("{ex} ex"))
            }
        }
        _ => i18n::decimal(&value_label(divine, rates)),
    }
}

/// A chance in the pool's columns: always two decimals, so the column's decimal points line up ("2.60%" over
/// "12.50%").
fn column_percent(p: f64) -> String {
    if p <= 0.0 {
        "—".into()
    } else if p < 0.00005 {
        pover_core::i18n::decimal("<0.01%")
    } else {
        pover_core::i18n::decimal(&format!("{:.2}%", p * 100.0))
    }
}

pub(crate) fn tier_color(tier: u8) -> u32 {
    match tier {
        1 => theme::gold(),
        2 | 3 => theme::good(),
        _ => theme::muted(),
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
    i18n::decimal(&if d == Defence::Block { format!("{}%", format_number(v)) } else { format_number(v) })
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
        .border_color(rgb(theme::border()))
        .bg(rgb(theme::panel_hi()))
        .text_size(px(12.))
        .text_color(rgb(theme::muted()))
        .when(!enabled, |d| d.opacity(0.4))
        .cursor_pointer()
        .hover(|d| d.border_color(rgb(theme::border_hi())).text_color(rgb(theme::text())))
        .child(glyph)
        .on_click(move |e, w, cx| {
            cx.stop_propagation();
            on_click(e, w, cx);
        })
}

/// A small text action beside a stepper ("Set to 0%"): accent when it does something, faint when the value is already
/// there.
fn end_action(
    id: impl Into<ElementId>,
    label: String,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let d = div().id(id.into()).flex_none().text_size(px(11.)).child(label);
    if enabled {
        d.text_color(rgb(theme::accent()))
            .cursor_pointer()
            .hover(|d| d.text_color(rgb(theme::accent_hi())).underline())
            .on_click(move |e, w, cx| {
                cx.stop_propagation();
                on_click(e, w, cx);
            })
    } else {
        d.text_color(rgb(theme::faint()))
    }
}

/// A line of the item's properties: a faint label and what it holds.
fn prop_row(label: impl Into<SharedString>, body: impl IntoElement) -> Div {
    div()
        .flex()
        .items_start()
        .gap(px(6.))
        .child(small(label, theme::faint()).w(px(56.)).flex_none().pt(px(3.)))
        .child(div().flex_1().min_w(px(0.)).child(body))
}

/// A property of the item that is text (Implicit, Runes, Crafted): the label lined up with `prop_row`'s.
fn info_row(label: impl Into<SharedString>, body: impl IntoElement) -> Div {
    div()
        .flex()
        .items_start()
        .gap(px(6.))
        .child(small(label, theme::faint()).w(px(56.)).flex_none().pt(px(1.)))
        .child(div().flex_1().min_w(px(0.)).child(body))
}

/// A line of the card's text, 12 px.
fn text_line(text: impl Into<SharedString>, color: u32) -> Div {
    div().text_size(px(12.)).text_color(rgb(color)).child(text.into())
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

/// A currency's short name under its picture: "Exalt", "Body", "Gnawed", "Runic". The full name is in its tooltip.
fn slot_label(action: &Action, kind: &KindDef) -> String {
    let word = match action {
        Action::Transmutation(_) => tr!("Transmute"),
        Action::Augmentation(_) => tr!("Augment"),
        Action::Regal(_) => tr!("Regal"),
        Action::Alchemy => tr!("Alchemy"),
        Action::Exalted(_) => tr!("Exalt"),
        Action::Chaos(_) => tr!("Chaos"),
        Action::Annulment => tr!("Annul"),
        Action::Divine => tr!("Divine"),
        Action::Fracturing => tr!("Fracture"),
        Action::Vaal => tr!("Vaal"),
        Action::Lock => tr!("Lock"),
        Action::Architect => tr!("Architect"),
        Action::Sacrifice => tr!("Sacrifice"),
        Action::Desecrate(Bone::Gnawed) => tr!("Gnawed"),
        Action::Desecrate(Bone::Preserved) => tr!("Preserved"),
        Action::Desecrate(Bone::Ancient) => tr!("Ancient"),
        Action::Reforge => return String::new(),
        _ => return short_name(&game_name(&action.item_name(kind))),
    };
    word.to_string()
}

/// A Conquerors of Wraeclast mark's name under its tile: the whole name ("Scarlet Hide", "Sanguar Thread"), or a
/// Bloodvial's faction ("Komaki"), in the client's language.
fn mark_label(action: &Action, kind: &KindDef) -> String {
    let en = action.item_name(kind);
    match en.strip_prefix("Bloodvial of ") {
        Some(faction) => faction.to_string(),
        None => game_name(&en),
    }
}

/// A currency's name without its common words, in English or Portuguese: "Perfect Essence of the Body" → "Body",
/// "The Runebinder's Alloy" → "Runebinder's", "Essência de Corpo Perfeita" → "Corpo".
fn short_name(name: &str) -> String {
    const SKIP: [&str; 31] = [
        "Lesser",
        "Greater",
        "Perfect",
        "Essence",
        "of",
        "the",
        "The",
        "Alloy",
        "Catalyst",
        "Refined",
        "Flux",
        "Liquid",
        "Orb",
        "Bloodvial",
        "Essência",
        "de",
        "da",
        "do",
        "das",
        "dos",
        "Inferior",
        "Superior",
        "Perfeita",
        "Perfeito",
        "Maior",
        "Liga",
        "Catalisador",
        "Refinado",
        "Fluxo",
        "Orbe",
        "Frasco",
    ];
    let words: Vec<&str> = name.split_whitespace().filter(|w| !SKIP.contains(w)).collect();
    if words.is_empty() { name.to_string() } else { words.join(" ") }
}

/// An essence's tier, from its English name: the essence grid groups them by it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EssenceTier {
    Lesser,
    Plain,
    Greater,
    Perfect,
}

impl EssenceTier {
    fn of(en: &str) -> Self {
        if en.starts_with("Lesser ") {
            Self::Lesser
        } else if en.starts_with("Greater ") {
            Self::Greater
        } else if en.starts_with("Perfect ") {
            Self::Perfect
        } else {
            Self::Plain
        }
    }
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
/// Always one decimal ("13.5%", "5.2%", "16.7%"), so the headlines read alike.
fn chance_text(p: f64) -> String {
    if p <= 0.0 {
        "0%".into()
    } else if p < 0.001 {
        pover_core::i18n::decimal("<0.1%")
    } else {
        pover_core::i18n::decimal(&format!("{:.1}%", p * 100.0))
    }
}

/// A currency's picture, or a few letters of its name.
fn icon(file: Option<PathBuf>, en: &str, size: f32) -> AnyElement {
    icon_in(file, en, size, false)
}

/// The icon, grey when `grey` (a currency the item can't take: a red mark only dimmed still reads as usable).
fn icon_in(file: Option<PathBuf>, en: &str, size: f32, grey: bool) -> AnyElement {
    let letters = SharedString::from(initials(en));
    let fallback =
        move || div().text_size(px(10.)).text_color(rgb(theme::muted())).child(letters.clone()).into_any_element();
    match file {
        Some(f) => img(f)
            .size(px(size))
            .flex_none()
            .object_fit(ObjectFit::Contain)
            .grayscale(grey)
            .with_fallback(fallback)
            .into_any_element(),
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
            .border_color(rgb(theme::accent()))
            .bg(rgba(theme::with_alpha(theme::panel_hi(), 0.9)))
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
        .border_color(rgb(theme::border()))
        .bg(rgb(theme::bg()));
    let icon = icons::icon(cls);
    let glyph = size * 0.6;
    match file {
        Some(f) => frame
            .child(
                img(f)
                    .size(px(size - 2.))
                    .object_fit(ObjectFit::Contain)
                    .with_fallback(move || type_icon(icon, glyph, theme::faint())),
            )
            .into_any_element(),
        None => frame.child(type_icon(icon, glyph, theme::faint())).into_any_element(),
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
        .text_color(rgb(theme::faint()))
        .child(SharedString::from(text.to_uppercase()))
}

/// The faint line at the bottom of a menu.
fn menu_foot(text: &str) -> Div {
    div()
        .pt(px(6.))
        .px(px(4.))
        .border_t_1()
        .border_color(rgb(theme::border()))
        .text_size(px(11.))
        .text_color(rgb(theme::faint()))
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
        .when(top && !on, |d| d.bg(rgb(theme::panel_hi())))
        .when(on, |d| d.bg(rgba(theme::with_alpha(theme::accent(), 0.12))))
        .hover(|d| d.bg(rgb(theme::panel_hi())))
        .child(lead)
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .truncate()
                .text_size(px(12.))
                .text_color(rgb(if on { theme::accent_hi() } else { theme::text() }))
                .child(label),
        )
        .children(note.map(|n| div().flex_none().text_size(px(11.)).text_color(rgb(theme::faint())).child(n)))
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
            Err(why) => self.toast(why, theme::warn(), cx),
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
                    self.toast(tr!("Every target after {} tries.", n), theme::good(), cx);
                } else if until {
                    self.toast(tr!("No luck after {} tries.", n), theme::warn(), cx);
                } else if n < max {
                    self.toast(tr!("Stopped after {} tries: it no longer works on the item.", n), theme::warn(), cx);
                }
                cx.notify();
            }
            Err(why) => self.toast(why, theme::warn(), cx),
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
            Err(why) => self.toast(why, theme::warn(), cx),
        }
    }

    fn craft_use_copied(&mut self, cx: &mut Context<Self>) {
        let s = self.state.read(cx);
        let item = s.item.as_ref().map(|c| c.item.clone()).or_else(|| s.last_copied.clone());
        match item {
            Some(item) => self.craft_load(&item, cx),
            None => self.toast(tr!("Copy an item in game first (Ctrl+Alt+C)."), theme::warn(), cx),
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
                self.toast(why, theme::warn(), cx);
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
            self.hand_mut(host).reveal.set(true);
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
        let h = self.hand_mut(host);
        let just_closed =
            h.socket_closed.take().is_some_and(|(s, t)| s == socket && t.elapsed() < Duration::from_millis(300));
        h.socket_open = (!open && !just_closed).then_some((socket, version));
        cx.notify();
    }

    /// Closes the augment list open over the page (a click outside it).
    fn hand_close_socket(&mut self, host: Host, cx: &mut Context<Self>) {
        let h = self.hand_mut(host);
        if let Some((s, _)) = h.socket_open.take() {
            h.socket_closed = Some((s, Instant::now()));
            cx.notify();
        }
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
            vec![(AddAs::Normal, tr!("Plain").to_string()), (AddAs::Fractured, i18n::game_word("fractured"))];
        if bones {
            ways.push((AddAs::Desecrated, i18n::game_word("desecrated")));
        }
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(4.))
            .child(small(tr!("Add as"), theme::faint()).pr(px(4.)))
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
            .child(small(tr!("+ on a tier puts it on the item."), theme::faint()).pl(px(4.)))
    }

    /// Debug demo: a rare item a few steps in, with targets; "craft-reveal" with a desecrated modifier to reveal;
    /// "craft-bone" with the odds of an abyssal bone; "craft-lock" with catalyst quality and Hinekora's Lock
    /// foreseeing a Chaos Orb; "craft-vaal" with a rune and a Vaal Orb's enchantment; "craft-temple" twice corrupted by
    /// an Architect's Orb, with an Orb of Sacrifice picked; "craft-forge" with a Forgemark and a Bloodmark to reforge;
    /// "craft-edit" changed by hand (quality, runes with Astrid's Creativity, two crafted modifiers) with a modifier's
    /// editor open; "craft-sockets" the same with a socket's augment list open; "craft-runes" the same with the
    /// currency list's runes shown and one picked; "craft-try" that item tried in the build on the Build page (the
    /// build in POVER_DEMO_BUILD, else the one Pover has); "craft-breach" an amulet with caster quality, the Essence
    /// of the Breach's +20% to Maximum Quality and +3 to Level of all Spell Skills, a Sibilant Catalyst picked to
    /// fill it to 40%; "craft-breach-full" the same filled.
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
            "craft-breach" | "craft-breach-full" => ("amulets", "Jade Amulet"),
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
            "craft-breach" | "craft-breach-full" => &[Action::Alchemy, Action::Catalyst(Catalyst::Sibilant)],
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
        // The Essence of the Breach, then +3 to Level of all Spell Skills by hand (in place of a suffix if need be);
        // "craft-breach-full" then fills the quality to 40%.
        if page.starts_with("craft-breach") {
            let _ = s.apply(&Action::Essence("Essence of the Breach".into()), &none, &mut c.rng);
            let spells = kinds[kind]
                .mods
                .iter()
                .map(|&(id, _)| id)
                .find(|&id| craft::data().mods[id].text == ["+3 to Level of all Spell Skills"]);
            if let Some(id) = spells {
                let mut it = s.item.clone();
                if it.count(SUFFIX) >= it.max(SUFFIX)
                    && let Some(at) = it.mods.iter().position(|m| m.affix == SUFFIX && !m.fractured)
                    && let Ok(fewer) = it.without_mod(at)
                {
                    it = fewer;
                }
                if let Ok(it) = it.with_mod(id, false, false, &mut c.rng) {
                    s.edit(it);
                }
            }
            if page == "craft-breach-full" {
                let _ = s.apply(&Action::Catalyst(Catalyst::Sibilant), &none, &mut c.rng);
            }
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
            // An omen on the Exalted Orb page only: elsewhere it would grey out currencies it has nothing to do with.
            c.omens = if page == "craft" { [Omen::SinistralExaltation].into_iter().collect() } else { none };
            c.selected = match page {
                "craft" => Some(Action::Exalted(Grade::Normal)),
                "craft-lock" => Some(Action::Chaos(Grade::Normal)),
                "craft-temple" => Some(Action::Sacrifice),
                "craft-runes" => Some(Action::Rune("Glacial Rune".into())),
                "craft-breach" => Some(Action::Catalyst(Catalyst::Sibilant)),
                _ => None,
            };
            // The odds of the currency picked, as a click on it shows them.
            c.odds_for = c.selected.as_ref().and_then(OddsFor::of);
        }
        let version = s.version;
        c.session = Some(s);
        c.menu = None;
        c.hand.editing = editing.map(|i| (i, version));
        c.hand.reveal.set(editing.is_some());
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

    pub(crate) fn craft_page(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let page = div()
            .id("craft-page")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.pages.craft.scroll)
            .p(px(10.))
            .flex()
            .flex_col()
            .gap(px(8.));
        let header = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(div().text_size(px(15.)).font_weight(FontWeight::BOLD).child(tr!("Crafting")))
            .child(small(
                tr!("Try currency on an item without spending any. Odds from poe2db's modifier weights."),
                theme::muted(),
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
            return page.child(small(tr!("Couldn't read the modifiers."), theme::danger())).into_any_element();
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

        // What each currency costs (the odds' "≈ price", what the steps used up): poe.ninja's tables, loaded once and
        // again when they're old; nothing while loading or fresh. After a failure, not again from here (each frame
        // would ask): the Economy page's refresh does.
        self.state.update(cx, |s, cx| {
            if s.config.trade.enabled && s.market.ninja_error.is_none() {
                s.ensure_all_ninja(cx);
            }
        });
        let pt = if pt_game() { self.state.read(cx).market.pt.clone() } else { None };
        let pt = pt.as_deref();
        // One picked currency for the whole page: with none picked, the one whose odds the pool shows is (its
        // details, Repeat and a double-click on the left use it).
        {
            let c = &mut self.pages.craft;
            if c.selected.is_none()
                && let Some(s) = c.session.as_ref()
            {
                let item = &s.item;
                let o = c.odds_for.unwrap_or_else(|| OddsFor::natural(item));
                let a = o.action(c.grade);
                if OddsFor::choices(item).contains(&o) && item.check(&a, &c.omens).is_ok() {
                    c.odds_for = Some(o);
                    c.selected = Some(a);
                }
            }
        }
        let pics = self.craft_pictures(cx);
        let setup = self.craft_setup(&pics, cx);
        let currency = self.craft_currency(&pics, cx);
        let item = self.craft_item(&pics, pt, cx);
        let spent = self.craft_spent(&pics, cx);
        let pool = self.craft_pool(pt, cx);
        let page = page.pb(px(28.)).child(setup).child(
            div()
                .flex()
                .flex_wrap()
                .items_start()
                .gap(px(8.))
                .child(div().w(px(292.)).flex_none().child(currency))
                // Block layout, not a flex column: a flex column sized the card from a narrower first measure and left
                // a blank under it, which pushed "Used so far" off the window.
                .child(div().w(px(340.)).flex_none().child(item).children(spent.map(|d| d.mt(px(8.)))))
                .child(div().flex_1().min_w(px(360.)).child(pool)),
        );
        // A fade over the scroll area's bottom edge: the columns go on below (the page scrolls), and a line cut there
        // reads as cut, not as the whole text. While there is more below, a strip under the page says so in words
        // (a fade alone read as the page ending there). The strip is its own row, never over the page: a pill drawn
        // over the fade covered currency names. Always the same height, so the page never jumps when it empties.
        let scroll = &self.pages.craft.scroll;
        let max = scroll.max_offset().height;
        let more = max > px(4.) && -scroll.offset().y < max - px(4.);
        let fade = div().absolute().left_0().right_0().bottom_0().h(px(28.)).bg(gpui::linear_gradient(
            180.,
            gpui::linear_color_stop(rgba(theme::with_alpha(theme::bg(), 0.0)), 0.),
            gpui::linear_color_stop(rgb(theme::bg()), 0.9),
        ));
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(div().relative().flex_1().min_h(px(0.)).child(page).when(more, |d| d.child(fade)))
            .child(
                div()
                    .flex_none()
                    .h(px(20.))
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .border_t_1()
                    .border_color(rgb(if more { theme::border() } else { theme::bg() }))
                    .text_size(px(11.))
                    .text_color(rgb(theme::muted()))
                    .when(more, |d| d.child(tr!("↓ Scroll for more: the columns go on below"))),
            )
            .into_any_element()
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
            Some(type_icon(icons::icon(&current.cls), 20., theme::muted())),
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
                        .child(small(tr!("Modifiers above the item level can't roll."), theme::faint())),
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
                type_icon(icons::icon(cls), 16., if on { theme::accent_hi() } else { theme::muted() }),
                highlighted(&r.label, r.hit.clone()),
                Some(if r.bases == 1 { tr!("1 base").into() } else { tr!("{} bases", r.bases).into() }),
                on,
                n == 0 && !query.is_empty(),
                cx.listener(move |this, _, window, cx| {
                    this.craft_pick_type(cls, cx);
                    this.craft_close_menu(window, cx);
                }),
            ));
        }
        if rows.is_empty() {
            list = list.child(small(tr!("Nothing found."), theme::faint()).px(px(8.)).py(px(4.)));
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
            let restart = restarts[n].then(|| tr!("starts over").to_string());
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
                base_picture(art, &kinds[k].cls, 34.),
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
            list = list.child(small(tr!("Nothing found."), theme::faint()).px(px(8.)).py(px(4.)));
        }
        let foot = if new_item {
            tr!("A base marked \"starts over\" clears the item: its modifiers don't fit it.")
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
        let group = SharedString::from(format!("cr-slot-group:{action:?}"));
        let frame = div()
            .size(px(SLOT))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(4.))
            .border_1()
            .border_color(rgb(if selected {
                theme::gold()
            } else if usable {
                theme::border_hi()
            } else {
                theme::border()
            }))
            .bg(rgba(if selected {
                theme::with_alpha(theme::gold(), 0.12)
            } else {
                theme::with_alpha(theme::panel_hi(), 1.0)
            }))
            // No hover mark while a menu is open over the page: only the picked tile stands out then.
            .when(self.pages.craft.menu.is_none(), |d| {
                d.group_hover(group.clone(), |s| s.border_color(rgb(theme::accent_dim())))
            })
            .child(div().when(!usable, |d| d.opacity(0.55)).child(icon_in(file, &en, SLOT_ICON, !usable)));
        // Its short name under the picture, so the currencies that look alike tell apart without a hover. The
        // Conquerors' marks differ only by a word ("Scarlet Hide", "Undying Hide"): their whole name, on two lines
        // of a wider tile.
        let mark = matches!(action, Action::Mark(..));
        let tile_w = if mark { MARK_SLOT } else { SLOT };
        let colour = if selected {
            theme::gold()
        } else if usable {
            theme::text()
        } else {
            theme::muted()
        };
        let label = if mark {
            div()
                .w(px(tile_w))
                .text_center()
                .text_size(px(9.))
                .line_height(px(11.))
                .overflow_hidden()
                .line_clamp(2)
                .text_color(rgb(colour))
                .child(mark_label(&action, kind))
        } else {
            // A little wider than the tile (into the gaps beside it), so whole short names fit: "Transmute",
            // "Preserved", "Ampliação". Longer ones have a deliberate short form ending in a period ("Conserv.").
            one_line(
                div()
                    .w(px(SLOT + 6.))
                    .mx(px(-3.))
                    .text_center()
                    .text_size(px(9.5))
                    .text_color(rgb(colour))
                    .child(slot_label(&action, kind)),
            )
        };
        div()
            .id(ElementId::Name(format!("cr-slot:{action:?}").into()))
            .group(group)
            .w(px(tile_w))
            .flex_none()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(1.))
            .cursor_pointer()
            .child(frame)
            .child(label)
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
                    .border_color(rgb(if on { theme::gold() } else { theme::panel() }))
                    .when(on, |d| d.bg(rgba(theme::with_alpha(theme::gold(), 0.12))))
                    .cursor_pointer()
                    .hover(|d| d.bg(rgb(theme::panel_hi())))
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
                    .child(small(effect.join(" · "), theme::muted()).flex_1().min_w(px(0.)).truncate())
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
                        .border_color(rgb(theme::border()))
                        .bg(rgb(theme::panel()))
                        .children(rows),
                ),
        )
    }

    /// An omen's switch; `usable`: the currency it changes works on the item now. An omen that would do nothing (that
    /// currency unusable, or the omen itself, as Catalysing Exaltation on boots) is dimmed, and says why.
    fn craft_omen(
        &self,
        o: Omen,
        on: bool,
        usable: bool,
        file: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let name = game_name(o.name());
        let own = self.pages.craft.session.as_ref().and_then(|s| craft::omen_why_not(o, &s.item));
        let usable = usable && own.is_none();
        let hint = match (on, usable) {
            (true, _) => tr!("On: the next step it changes uses it up."),
            (false, true) => tr!("Click to switch it on."),
            (false, false) => own.unwrap_or(tr!("The currency it changes can't be used on the item now.")),
        };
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
            .border_color(rgb(if on { theme::gold() } else { theme::border() }))
            .bg(rgba(if on { theme::with_alpha(theme::gold(), 0.12) } else { theme::with_alpha(theme::panel(), 1.0) }))
            // Not usable now: a ⊘ says so (a dim chip alone read as unselected or broken); the reason is on hover.
            .when(!usable && !on, |d| d.opacity(0.7))
            .cursor_pointer()
            .hover(|s| s.border_color(rgb(theme::border_hi())))
            .child(icon(file, o.name(), 20.))
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(if on { theme::gold() } else { theme::muted() }))
                    .child(short_omen(&name)),
            )
            .when(!usable && !on, |d| d.child(div().text_size(px(10.)).text_color(rgb(theme::faint())).child("⊘")))
            .tooltip(tip(vec![name.into(), hint.into()]))
            .on_click(cx.listener(move |this, _, _, cx| this.craft_toggle_omen(o, cx)))
    }

    /// Whether a currency section shows folded: folded by a click, and not holding the currency picked.
    fn craft_fold(&self, id: &'static str, has_pick: bool) -> bool {
        !has_pick && self.pages.craft.folded.contains(id)
    }

    /// A currency section's title: a click folds it to this line, or opens it again.
    fn craft_fold_head(
        &self,
        id: &'static str,
        title: SharedString,
        note: Option<String>,
        folded: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id(ElementId::Name(format!("{id}-head").into()))
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(6.))
            .cursor_pointer()
            .child(div().w(px(10.)).text_size(px(10.)).text_color(rgb(theme::muted())).child(if folded {
                "▸"
            } else {
                "▾"
            }))
            .child(section_title(title))
            // The note wraps inside the column (on a line of its own when it doesn't fit beside the title).
            // Folded on the shared row, the note goes to the tooltip.
            .children(
                note.clone()
                    .filter(|_| !folded)
                    .map(|n| div().min_w(px(0.)).max_w_full().child(small(n, theme::faint()))),
            )
            .tooltip(tip(note
                .filter(|_| folded)
                .map(SharedString::from)
                .into_iter()
                .chain([SharedString::from(if folded { tr!("Click to open") } else { tr!("Click to fold") })])
                .collect()))
            .on_click(cx.listener(move |this, _, _, cx| {
                let f = &mut this.pages.craft.folded;
                if !f.remove(id) {
                    f.insert(id);
                }
                cx.notify();
            }))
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
        let show_unusable = c.show_unusable;
        // A section where nothing works on the item now is folded into one line (unless its currency is picked).
        let mut hidden: Vec<String> = Vec::new();
        let mut unusable = 0;
        // A folded section with the currency picked in it shows anyway.
        let picked = |list: &[Action]| selected.as_ref().is_some_and(|s| list.contains(s));
        let mut dead = |list: &[Action], title: &str| -> bool {
            let none = list.iter().all(|a| why(a).is_some()) && !selected.as_ref().is_some_and(|s| list.contains(s));
            if none {
                unusable += 1;
                if !show_unusable {
                    hidden.push(title.to_string());
                }
            }
            none && !show_unusable
        };

        let grades = div()
            .flex()
            .items_center()
            .gap(px(4.))
            .child(small(tr!("Orb version"), theme::faint()).pr(px(4.)))
            .children(Grade::ALL.map(|g| {
                let label = match g {
                    // Not "Normal": that is a rarity, a few rows down.
                    Grade::Normal => tr!("Regular"),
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
            }));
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
        // The orbs by what they do, each row named.
        let [tra, aug, reg, alc, exa, cha, ann, div_orb, fra, vaal, lock] = orbs(grade);
        let orb_groups: [(SharedString, Vec<Action>); 3] = [
            (tr!("Rarity").into(), vec![tra, aug, reg, alc]),
            (tr!("Modifiers").into(), vec![exa, cha, ann, fra]),
            (tr!("Other").into(), vec![div_orb, vaal, lock]),
        ];
        let mut orb_slots = div().flex().flex_col().gap(px(4.));
        for (label, list) in orb_groups {
            orb_slots = orb_slots.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(small(label, theme::faint()).w(px(74.)).flex_none())
                    .child(slots(list, self, cx)),
            );
        }
        let has_targets = !c.targets.is_empty();
        // The omens that change the currency picked, under its card: the bottom list leaves them out.
        let near = selected.as_ref().and_then(omen_for);
        let near_omens = selected.as_ref().zip(near).map(|(a, on)| {
            let usable = why(a).is_none();
            let toggles: Vec<Stateful<Div>> = Omen::TOGGLES
                .into_iter()
                .filter(|o| o.works_on() == on)
                .map(|o| self.craft_omen(o, omens.contains(&o), usable, currency_pic(pics, o.name()), cx))
                .collect();
            div()
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(small(tr!("Omens for it"), theme::faint()))
                .child(div().flex().flex_wrap().gap(px(4.)).children(toggles))
        });
        let info = match &selected {
            Some(a) => {
                let en = a.item_name(kind);
                let (ten, until) = (a.clone(), a.clone());
                let can_target = adds_modifiers(a);
                // A mark goes on a modifier the player picks: nothing to repeat.
                let repeat = (why(a).is_none() && !matches!(a, Action::Mark(..))).then(|| {
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(4.))
                        .pt(px(2.))
                        .child(small(tr!("Repeat"), theme::faint()).pr(px(2.)))
                        .child(button(
                            "cr-repeat-10",
                            "×10",
                            cx.listener(move |this, _, _, cx| this.craft_repeat(ten.clone(), 10, false, cx)),
                        ))
                        .when(has_targets && can_target, |d| {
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
                            .child(div().text_size(px(12.)).text_color(rgb(theme::text())).child(game_name(&en)))
                            .children(action_note(a).map(|n| small(n, theme::muted())))
                            .children(match a {
                                Action::Rune(name) if action_note(a).is_none() => {
                                    let effect = augment_effect(name, &kind.cls, pt.as_deref()).join(" · ");
                                    (!effect.is_empty()).then(|| small(effect, theme::muted()))
                                }
                                _ => None,
                            })
                            .child(match why(a) {
                                Some(w) => small(w, theme::warn()),
                                None => small(how_to_use(a), theme::faint()),
                            })
                            .children(repeat),
                    )
            }
            None => small(
                tr!("Click a currency for its odds. Double-click it, or drag it onto the item, to use it."),
                theme::faint(),
            ),
        };
        // On an item no orb works on (corrupted), the orb grid and its version fold away with the other sections:
        // the column starts with what can still be used.
        let orbs_dead = dead(&orbs(grade), &tr!("Orbs"));
        let mut p = panel()
            .child(section_title(i18n::game_word("currency")))
            .when(!orbs_dead, |p| p.child(grades).child(orb_slots))
            .child(info)
            .children(near_omens);

        // The sections after the orbs: the line naming those folded away goes over them.
        let mut secs = div().flex().flex_col().gap_2();
        // Folded sections: their titles share one row, so the column stays short.
        let mut shelf: Vec<Stateful<Div>> = Vec::new();
        let crafted: [(Crafted, String, &str); 3] = [
            (Crafted::Essence, i18n::game_word_plural("essence"), "cr-essences"),
            (Crafted::Alloy, tr!("Alloys").to_string(), "cr-alloys"),
            (Crafted::Liquid, tr!("Liquid Emotions").to_string(), "cr-liquids"),
        ];
        for (src, title, id) in crafted {
            let list: Vec<Action> =
                kind.essence_names(item.rarity, src).into_iter().map(|n| Action::Essence(n.to_string())).collect();
            if !list.is_empty() && !dead(&list, &title) {
                let has = picked(&list);
                // Essences of several tiers (a magic item takes Lesser to Greater): a row of each, named, and the
                // slots name the essence's kind.
                let mut tiers: Vec<(EssenceTier, Vec<Action>)> = Vec::new();
                for a in list {
                    let tier = match &a {
                        Action::Essence(n) => EssenceTier::of(n),
                        _ => EssenceTier::Plain,
                    };
                    match tiers.iter_mut().find(|(t, _)| *t == tier) {
                        Some((_, l)) => l.push(a),
                        None => tiers.push((tier, vec![a])),
                    }
                }
                let graded = tiers.iter().any(|(t, _)| matches!(t, EssenceTier::Lesser | EssenceTier::Greater));
                let grid = if tiers.len() > 1 {
                    let mut col = div().flex().flex_col().gap(px(3.));
                    for (tier, list) in tiers {
                        let caption = match tier {
                            EssenceTier::Lesser => tr!("Lesser"),
                            EssenceTier::Greater => tr!("Greater"),
                            EssenceTier::Perfect => tr!("Perfect"),
                            EssenceTier::Plain if graded => tr!("Regular"),
                            EssenceTier::Plain => tr!("Others"),
                        };
                        col = col.child(small(caption, theme::faint())).child(slots(list, self, cx));
                    }
                    col
                } else {
                    slots(tiers.into_iter().flat_map(|(_, l)| l).collect(), self, cx)
                };
                let fold = self.craft_fold(id, has);
                let head = self.craft_fold_head(id, title.into(), None, fold, cx);
                secs = shelve(secs, &mut shelf, head, fold, |d| {
                    d.child(div().id(id).max_h(px(236.)).overflow_y_scroll().child(grid))
                });
            }
        }
        let bone_title = i18n::game_word_plural("abyssal_bone");
        if kind.bone().is_some() && !dead(&Bone::ALL.map(Action::Desecrate), &bone_title) {
            let bones = slots(Bone::ALL.map(Action::Desecrate).to_vec(), self, cx);
            let fold = self.craft_fold("cr-bones", picked(&Bone::ALL.map(Action::Desecrate)));
            let head = self.craft_fold_head("cr-bones", bone_title.into(), None, fold, cx);
            secs = shelve(secs, &mut shelf, head, fold, |d| d.child(bones));
        }
        // Conquerors of Wraeclast: marks on modifiers, then the Reforging Bench.
        let marks = kind.marks();
        let mark_list: Vec<Action> =
            marks.iter().map(|m| Action::Mark(m.clone(), None)).chain([Action::Reforge]).collect();
        if !marks.is_empty() && !dead(&mark_list, &tr!("Conquerors of Wraeclast")) {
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
            let fold = self.craft_fold("cr-marks", picked(&mark_list));
            let note = tr!("marks on modifiers, reforged at the {}", bench).to_string();
            let head = self.craft_fold_head("cr-marks", tr!("Conquerors of Wraeclast").into(), Some(note), fold, cx);
            secs = shelve(secs, &mut shelf, head, fold, |d| d.child(list).child(div().flex().child(reforge)));
        }
        if !dead(&TEMPLE, &tr!("Atziri's Temple")) {
            let temple = slots(TEMPLE.to_vec(), self, cx);
            let fold = self.craft_fold("cr-temple", picked(&TEMPLE));
            let note = tr!("Vaal currency for corrupted items").to_string();
            let head = self.craft_fold_head("cr-temple", tr!("Atziri's Temple").into(), Some(note), fold, cx);
            secs = shelve(secs, &mut shelf, head, fold, |d| d.child(temple));
        }
        if kind.takes_catalysts() && !dead(&Catalyst::ALL.map(Action::Catalyst), &tr!("Catalysts")) {
            let list = slots(Catalyst::ALL.map(Action::Catalyst).to_vec(), self, cx);
            let fold = self.craft_fold("cr-catalysts", picked(&Catalyst::ALL.map(Action::Catalyst)));
            let note = tr!("fill the quality to {}%, not counted", item.catalyst_limit()).to_string();
            let head = self.craft_fold_head("cr-catalysts", tr!("Catalysts").into(), Some(note), fold, cx);
            secs = shelve(secs, &mut shelf, head, fold, |d| d.child(list));
        }
        if !kind.flux.is_empty() && !dead(&Element::ALL.map(Action::Flux), &tr!("Fluxes")) {
            let list = slots(Element::ALL.map(Action::Flux).to_vec(), self, cx);
            let fold = self.craft_fold("cr-fluxes", picked(&Element::ALL.map(Action::Flux)));
            let head = self.craft_fold_head("cr-fluxes", tr!("Fluxes").into(), None, fold, cx);
            secs = shelve(secs, &mut shelf, head, fold, |d| d.child(list));
        }
        let rune_title = i18n::game_word_plural("rune");
        if kind.takes_runes() {
            let mut list = vec![Action::Artificer];
            list.extend(MetaRune::ALL.map(MetaRune::action));
            let others = self.craft_rune_list(&item, &omens, pt.as_deref(), cx);
            if others.is_some() || !dead(&list, &rune_title) {
                let any_rune = matches!(selected, Some(Action::Rune(_)));
                let fold = self.craft_fold("cr-runes", picked(&list) || any_rune);
                let list = slots(list, self, cx);
                let head = self.craft_fold_head("cr-runes", rune_title.into(), None, fold, cx);
                secs = shelve(secs, &mut shelf, head, fold, |d| d.child(list).children(others));
            }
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
        // Whether the currency an omen changes works on the item now (none does on a corrupted item).
        let [_, _, _, _, exa, cha, ann, div_orb, _, _, _] = orbs(grade);
        let works = |on: OmenFor| -> bool {
            match on {
                OmenFor::Exalted => why(&exa).is_none(),
                OmenFor::Chaos => why(&cha).is_none(),
                OmenFor::Annulment => why(&ann).is_none(),
                OmenFor::Divine => why(&div_orb).is_none(),
                OmenFor::Essence => kind
                    .essence_names(item.rarity, Crafted::Essence)
                    .into_iter()
                    .any(|n| why(&Action::Essence(n.to_string())).is_none()),
                OmenFor::Desecration => Bone::ALL.into_iter().any(|b| why(&Action::Desecrate(b)).is_none()),
                OmenFor::Reveal => true,
            }
        };
        let shown_groups: Vec<(OmenFor, String)> = groups
            .into_iter()
            .filter(|(on, _)| !((*on == OmenFor::Desecration && kind.bone().is_none()) || near == Some(*on)))
            .collect();
        // Omens whose orb can't be used now join the sections folded away (unless one of them is on).
        let omen_dead = |on: OmenFor| {
            !show_unusable && !works(on) && !Omen::TOGGLES.iter().any(|o| o.works_on() == on && omens.contains(o))
        };
        let live_groups: Vec<(OmenFor, String)> =
            shown_groups.iter().filter(|(on, _)| !omen_dead(*on)).cloned().collect();
        let omen_title = if near.is_some() { tr!("Other omens").to_string() } else { i18n::game_word_plural("omen") };
        if live_groups.len() < shown_groups.len() {
            unusable += 1;
            hidden.push(if live_groups.is_empty() {
                omen_title.clone()
            } else {
                shown_groups
                    .iter()
                    .filter(|(on, _)| omen_dead(*on))
                    .map(|(_, l)| tr!("omens for {}", l).to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            });
        }
        // The sections folded away, named, with a switch to show them.
        if unusable > 0 {
            let label = if show_unusable { tr!("Hide unusable") } else { tr!("Show") };
            p = p.child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(6.))
                    .child(div().flex_1().min_w(px(0.)).child(small(
                        if show_unusable {
                            tr!("Sections with nothing usable on the item now are shown.").to_string()
                        } else {
                            tr!("Nothing usable on the item now: {}", hidden.join(", ")).to_string()
                        },
                        theme::faint(),
                    )))
                    .child(button(
                        "cr-show-unusable",
                        label,
                        cx.listener(|this, _, _, cx| {
                            let c = &mut this.pages.craft;
                            c.show_unusable = !c.show_unusable;
                            cx.notify();
                        }),
                    )),
            );
        }
        // The omens last: with them folded, their title joins the others'.
        let mut omen_list = None;
        if !live_groups.is_empty() {
            let mut list = div().flex().flex_col().gap(px(5.));
            for (on, label) in live_groups {
                let usable = works(on);
                let toggles: Vec<Stateful<Div>> = Omen::TOGGLES
                    .into_iter()
                    .filter(|o| o.works_on() == on)
                    .map(|o| self.craft_omen(o, omens.contains(&o), usable, currency_pic(pics, o.name()), cx))
                    .collect();
                list = list
                    .child(small(label, theme::faint()))
                    .child(div().flex().flex_wrap().gap(px(4.)).children(toggles));
            }
            let fold = self.craft_fold("cr-omens", false);
            let note = tr!("on until the orb they change is used").to_string();
            let head = self.craft_fold_head("cr-omens", omen_title.into(), Some(note), fold, cx);
            omen_list = Some(shelve(div().flex().flex_col().gap_2(), &mut shelf, head, fold, |d| d.child(list)));
        }
        p = p.child(secs).children(omen_list);
        if !shelf.is_empty() {
            p = p.child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_x(px(12.))
                    .gap_y(px(4.))
                    .pt(px(6.))
                    .border_t_1()
                    .border_color(rgb(theme::border()))
                    .children(shelf),
            );
        }
        p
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
        let mark_count = item.mods.iter().filter(|m| m.mark.is_some()).count();
        let reforge_why = (mark_count > 0).then(|| item.check(&Action::Reforge, &c.omens).err());
        let wearable = pover_core::pob::is_equipment(&kind.cls) && !item.destroyed;
        // A mark picked that can go on one of the modifiers: the rows say so (dashed), and a line above them.
        let marking = match &c.selected {
            Some(Action::Mark(mark, _)) => {
                (0..item.mods.len()).any(|i| item.check(&Action::Mark(*mark, Some(i)), &c.omens).is_ok())
            }
            _ => false,
        };

        let tools = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .when(item.corrupted && !item.twice, |d| d.child(chip(i18n::game_word("corrupted"), CORRUPTED)))
            .when(item.twice, |d| d.child(chip(i18n::game_word("twice_corrupted"), CORRUPTED)))
            .when(item.destroyed, |d| d.child(chip(tr!("Destroyed"), theme::danger())))
            .when(item.sanctified, |d| d.child(chip(tr!("Sanctified"), theme::gold())))
            .when(item.locked.is_some(), |d| d.child(chip(game_name("Hinekora's Lock"), theme::accent())))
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
        // The picture small beside the name, whatever the item has: the card keeps its layout from the first step, and
        // the modifiers (a reveal's choices, an editor opened, a Vaal Orb's result) stay in view.
        let frame = div()
            .size(px(84.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(6.))
            .border_1()
            .border_color(rgb(theme::border()))
            .bg(rgba(theme::with_alpha(theme::bg(), 0.8)))
            .drag_over::<Dragged>(|s, _, _, _| {
                s.border_color(rgb(theme::accent())).bg(rgba(theme::with_alpha(theme::accent(), 0.10)))
            })
            .child(match art {
                Some(f) => img(f).size(px(76.)).object_fit(ObjectFit::ScaleDown).into_any_element(),
                None => small(game_name(&item.base), theme::faint()).into_any_element(),
            });
        let name = div().text_size(px(15.)).font_weight(FontWeight::BOLD).text_color(rgb(color)).child(title);
        // A normal item has no room for modifiers: "0/0" would read as a base that never takes any.
        let normal = item.rarity == Rarity::Normal && item.mods.is_empty();
        let counts = small(
            if normal {
                tr!("{}: {} · Normal: no modifiers", i18n::game_word("item_level"), item.ilvl)
            } else {
                tr!(
                    "{}: {} · Prefixes {}/{} · Suffixes {}/{}",
                    i18n::game_word("item_level"),
                    item.ilvl,
                    item.count(PREFIX),
                    item.max(PREFIX),
                    item.count(SUFFIX),
                    item.max(SUFFIX)
                )
            },
            theme::faint(),
        );
        // The targets picked in the pool, counted where the card starts: the goal of the craft in view.
        let (have, wanted) = item.targets_met(&targets);
        let goal = (wanted > 0).then(|| {
            let done = have == wanted;
            let text = tr!("Targets on the item: {} of {}", have, wanted);
            div().pt(px(2.)).flex().child(if done {
                chip(format!("✓ {text}"), theme::good())
            } else {
                chip(text, theme::gold())
            })
        });
        let head =
            div().flex().items_center().gap(px(10.)).child(frame).child(
                div().flex_1().min_w(px(0.)).flex().flex_col().gap(px(2.)).child(name).child(counts).children(goal),
            );
        let mut card = panel()
            .on_drop(cx.listener(|this, d: &Dragged, _, cx| this.craft_apply(d.0.clone(), cx)))
            .drag_over::<Dragged>(|s, _, _, _| s.border_color(rgb(theme::accent_dim())))
            .child(tools)
            .child(head);
        // The marks and the Reforging Bench at the top of the card: the Conquerors' flow ends there.
        if let Some(why_not) = reforge_why {
            let count =
                if mark_count == 1 { tr!("1 mark").to_string() } else { tr!("{} marks", mark_count).to_string() };
            let note = match why_not {
                Some(why) => why.to_string(),
                None => tr!("Every mark becomes a fractured modifier at the {}.", i18n::game_word("reforging_bench")),
            };
            card = card.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .p(px(6.))
                    .rounded(px(4.))
                    .border_1()
                    .border_color(rgba(theme::with_alpha(MARK, 0.45)))
                    .bg(rgba(theme::with_alpha(MARK, 0.06)))
                    .child(div().flex_none().when(why_not.is_some(), |d| d.opacity(0.45)).child(primary_button(
                        "cr-card-reforge",
                        tr!("Reforge"),
                        cx.listener(|this, _, _, cx| this.craft_apply(Action::Reforge, cx)),
                    )))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(MARK))
                                    .child(count),
                            )
                            .child(small(note, theme::faint())),
                    ),
            );
        }
        card = card.child(self.hand_props(Host::Craft, &item, true, pt, cx));
        if let Some(d) = craft_defences(&item) {
            // Each line's chip is what the item would lose without it; increases multiply each other, so with two
            // or more the chips add up to less than the total: said once, under the totals.
            let gains = (0..item.mods.len())
                .filter(|&i| {
                    item.defence_gain(DefenceSource::Mod(i)).iter().any(|(_, v)| v.abs() >= 0.5)
                        || item.dps_gain(DefenceSource::Mod(i)).abs() >= 0.05
                })
                .count();
            // How each total is made, in numbers that add up exactly: (base + added) x increased x quality.
            // Named only when the item has two defences (armour and evasion): the row above names a single one.
            let steps: Vec<craft::DefenceBreakdown> = item
                .defence_breakdown()
                .into_iter()
                .filter(|b| b.flat.abs() >= 0.5 || b.increased.abs() >= 0.5 || b.quality > 0)
                .collect();
            let named = item.defence_breakdown().len() > 1;
            let sums: Vec<Div> = steps
                .iter()
                .map(|b| {
                    let text = defence_sum(b);
                    let text = if named { format!("{}: {}", i18n::game_word(b.defence.word()), text) } else { text };
                    small(text, theme::faint())
                })
                .collect();
            card = card.child(d.children(sums).when(gains > 1, |d| {
                d.child(
                    small(
                        tr!("A line's green + is what the item would lose without it: increases multiply, so the +s don't add up to the total."),
                        theme::faint(),
                    )
                    .pt(px(2.)),
                )
            }));
        }
        // The item's other properties, each a labelled row under Rarity, Quality and Sockets.
        let mut rows: Vec<Div> = Vec::new();
        if let Some((cat, q)) = item.quality {
            // Below what the item can have (the Essence of the Breach's +20% to Maximum Quality): the most, as a
            // catalyst fills it.
            let most = item.catalyst_limit();
            let text = if q < most {
                tr!("+{}% of {}% · {}", q, most, cat.label())
            } else {
                tr!("+{}% · {}", q, cat.label())
            };
            rows.push(info_row(i18n::game_word("quality"), text_line(text, QUALITY)));
        }
        if item.crafted_count() > 0 || item.crafted_max() > 1 {
            rows.push(info_row(
                tr!("Crafted"),
                text_line(tr!("{} of {} crafted modifiers", item.crafted_count(), item.crafted_max()), ESSENCE),
            ));
        }
        // The base's implicits, with their roll ranges: the simulator doesn't roll them.
        let implicits = item.kind().implicits_of(&item.base);
        if !implicits.is_empty() {
            rows.push(info_row(
                tr!("Implicit"),
                div()
                    .flex()
                    .flex_col()
                    .text_size(px(12.))
                    .text_color(rgb(IMPLICIT))
                    // A range is the base's, not a roll: said so, as every other line shows its rolled value.
                    // A wrapping row: the line wraps inside the column's width, and the tag, one piece that never
                    // breaks, follows it or goes whole to the next line (in one text it split as "not" / "rolled").
                    .children(game_ranged(implicits, pt).into_iter().map(|l| {
                        if !(l.contains('(') && l.contains('-')) {
                            return div().child(l);
                        }
                        div()
                            .flex()
                            .flex_wrap()
                            .items_baseline()
                            .gap_x(px(6.))
                            .child(div().min_w(px(0.)).child(l))
                            .child(
                                div()
                                    .flex_none()
                                    .whitespace_nowrap()
                                    .text_size(px(11.))
                                    .text_color(rgb(theme::faint()))
                                    .child(tr!("not rolled")),
                            )
                    })),
            ));
        }
        if !item.enchants.is_empty() {
            let lines: Vec<String> = item.enchants.iter().flat_map(CraftMod::lines).collect();
            rows.push(info_row(
                tr!("Enchant"),
                div().text_size(px(12.)).text_color(rgb(ENCHANT)).children(game_lines(&lines, pt)),
            ));
        }
        // What the socketed augments add, the same stat added together, and what they add to the defences (as each
        // modifier says it): every source of the total then adds up.
        let augments = item.augment_lines();
        if !augments.is_empty() {
            let mut gains: Vec<(Defence, f64)> = Vec::new();
            for s in 0..item.sockets.len() {
                for (d, v) in item.defence_gain(DefenceSource::Socket(s)) {
                    match gains.iter_mut().find(|(g, _)| *g == d) {
                        Some((_, total)) => *total += v,
                        None => gains.push((d, v)),
                    }
                }
            }
            let gains = gains_text(&gains);
            rows.push(info_row(
                i18n::game_word_plural("rune"),
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(div().text_size(px(12.)).text_color(rgb(RUNE)).children(game_lines(&augments, pt)))
                    .when(!gains.is_empty(), |d| d.child(div().flex().child(chip(gains, theme::good())))),
            ));
        }
        // One "Corrupted" row, the latest corruption last: what the item is now. Red once (the first line); the
        // second corruption's line in the card's text colour, so the card isn't a stack of red.
        if item.vaal.is_some() || item.twice {
            let lines = div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .children(item.vaal.map(|v| text_line(vaal_text(v), CORRUPTED)))
                .when(item.twice, |d| {
                    d.child(text_line(
                        tr!(
                            "{}: twice corrupted, only an Orb of Sacrifice changes it now",
                            game_name("Architect's Orb")
                        ),
                        if item.vaal.is_some() { theme::text() } else { CORRUPTED },
                    ))
                });
            rows.push(info_row(i18n::game_word("corrupted"), lines));
        }
        if !rows.is_empty() {
            card = card.child(div().flex().flex_col().gap(px(4.)).children(rows));
        }
        // With Hinekora's Lock, what the currency picked changes comes before the modifiers.
        if item.locked.is_some() {
            card = card.child(craft_foreseen(&item, foreseen, &targets, pt));
        }
        if item.mods.is_empty() {
            let next = if item.rarity == Rarity::Normal {
                tr!(
                    "Next: an {} makes it magic, an {} rare. Or put a modifier on with + in the pool.",
                    game_name("Orb of Transmutation"),
                    game_name("Orb of Alchemy")
                )
            } else {
                tr!("No modifiers yet: add one with a currency, or with + in the pool.").to_string()
            };
            card = card.child(small(next, theme::muted()).py(px(4.)));
            // A fresh item: the page's flow in three steps.
            if item.rarity == Rarity::Normal && targets.is_empty() && !can_undo {
                let steps = [
                    tr!("Star (☆) the tiers you want in the pool: they become targets."),
                    tr!("Click a currency on the left: the pool shows each modifier's chance."),
                    tr!("Double-click it, or drag it onto the item, to use it. Undo takes the step back."),
                ];
                card = card.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .p(px(8.))
                        .rounded(px(4.))
                        .border_1()
                        .border_color(rgb(theme::border()))
                        .child(section_title(tr!("How it works")))
                        .children(steps.into_iter().enumerate().map(|(i, t)| {
                            div()
                                .flex()
                                .items_start()
                                .gap(px(6.))
                                .child(
                                    div()
                                        .w(px(16.))
                                        .flex_none()
                                        .text_size(px(11.))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(rgb(theme::accent()))
                                        .child(format!("{}", i + 1)),
                                )
                                .child(div().flex_1().min_w(px(0.)).child(small(t, theme::muted())))
                        })),
                );
            }
        }
        if marking {
            card = card.child(small(tr!("Click a modifier to put the mark on it."), theme::accent()));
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
        // How to use a currency is in the Currency column: here only what the card itself does.
        card.child(small(
            tr!("Click a modifier to change it, ✕ removes it. Ctrl+Z undoes a step, Ctrl+Y redoes it."),
            theme::muted(),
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
                    if matches!(d.0, Action::Mark(..)) {
                        s.bg(rgba(theme::with_alpha(theme::accent(), 0.14)))
                    } else {
                        s
                    }
                })
            });
        let tag = div()
            .w(px(16.))
            .flex_none()
            .text_size(px(10.))
            .font_weight(FontWeight::BOLD)
            .text_color(rgb(theme::faint()))
            .child(affix_tag(m.affix));
        if let Some(u) = &m.unrevealed {
            let side = if m.affix == PREFIX {
                tr!("Unrevealed desecrated prefix")
            } else {
                tr!("Unrevealed desecrated suffix")
            };
            // min_w 0: the column wraps its text instead of growing past the card.
            let mut col = div()
                .flex_1()
                .min_w(px(0.))
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(div().text_size(px(12.)).text_color(rgb(desecrated())).child(side));
            col = col.child(small(
                tr!("Pick one (the choices are a guess: the game doesn't publish them)."),
                theme::faint(),
            ));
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
                        .border_color(rgb(theme::border_hi()))
                        .bg(rgb(theme::panel_hi()))
                        .cursor_pointer()
                        .hover(|s| s.border_color(rgb(desecrated())))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        // The lord's name goes under the modifier in small text, so it never squeezes the line.
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .flex()
                                .flex_col()
                                .child(div().text_size(px(12.)).children(game_ranged(&d.text, pt)))
                                .when(!lord.is_empty(), |c| {
                                    c.child(div().text_size(px(10.)).text_color(rgb(desecrated())).child(lord))
                                }),
                        )
                        .when(targets.contains(&id), |r| r.child(chip("★", theme::gold()).flex_none()))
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
            // Dashed in the accent: a modifier the mark can go on (red reads as "something is wrong").
            Some(action) => row
                .cursor_pointer()
                .border_dashed()
                .border_color(rgba(theme::with_alpha(theme::accent(), 0.7)))
                .hover(|s| s.bg(rgba(theme::with_alpha(theme::accent(), 0.14))))
                .on_click(cx.listener(move |this, _, _, cx| this.craft_apply(action.clone(), cx))),
            None if m.def.is_some() => row
                .cursor_pointer()
                .when(editing, |d| {
                    d.border_color(rgb(theme::accent_dim())).bg(rgba(theme::with_alpha(theme::accent(), 0.08)))
                })
                .hover(|s| s.bg(rgba(theme::with_alpha(theme::panel_hi(), 0.8))))
                .on_click(cx.listener(move |this, _, _, cx| this.hand_toggle_editor(host, i, cx))),
            None => row,
        };
        let def = m.def();
        let tier = m.def.and_then(|d| kind.tier(d));
        let target = m.def.is_some_and(|d| targets.contains(&d));
        let color = if m.fractured {
            FRACTURED
        } else if m.desecrated {
            desecrated()
        } else if def.is_some_and(|d| d.essence) {
            ESSENCE
        } else {
            theme::text()
        };
        // An essence's modifier has no tier: its badge says where it came from instead.
        let essence_badge = tier.is_none() && m.mark.is_none() && def.is_some_and(|d| d.essence);
        let tier_chip = match tier {
            Some((t, _)) => chip(format!("T{t}"), tier_color(t)),
            None if m.mark.is_some() => chip("◆", MARK),
            None if essence_badge => chip(tr!("Ess"), ESSENCE),
            None => chip("—", theme::faint()),
        };
        let mut marks: Vec<(String, u32)> = Vec::new();
        if m.fractured {
            marks.push((i18n::game_word("fractured"), FRACTURED));
        }
        if m.desecrated {
            marks.push((i18n::game_word("desecrated"), desecrated()));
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
            marks.push((tr!("target").to_string(), theme::gold()));
        }
        // How much it adds to the item's own defences.
        for (d, v) in item.defence_gain(DefenceSource::Mod(i)) {
            marks.push((gain_text(d, v), if v < 0.0 { theme::warn() } else { theme::good() }));
        }
        // And to a weapon's damage per second.
        let dps = item.dps_gain(DefenceSource::Mod(i));
        if dps.abs() >= 0.05 {
            let sign = if dps < 0.0 { "−" } else { "+" };
            let text = tr!("{}{} DPS", sign, i18n::decimal(&format!("{:.1}", dps.abs()))).to_string();
            marks.push((text, if dps < 0.0 { theme::warn() } else { theme::good() }));
        }
        // A Forgemark or Bloodmark in place of a modifier: what the Forgemaster's Bench makes of it.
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
        // With catalyst quality, the range the quality makes (the value is boosted too), the base one under it.
        let boosted = item.boosted_text(m).map(|t| game_ranged(&t, pt));
        let base_range = boosted.as_ref().and(def).map(|d| game_ranged(&d.text, pt));
        let range = boosted.or_else(|| def.map(|d| game_ranged(&d.text, pt)));
        row.flex()
            .items_start()
            .gap(px(6.))
            .child(tag.pt(px(2.)))
            .child(div().w(px(30.)).flex_none().whitespace_nowrap().child(tier_chip))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .flex_col()
                    .child(div().text_size(px(12.)).text_color(rgb(color)).children(lines))
                    .when_some(range, |d, r| {
                        d.child(div().text_size(px(11.)).text_color(rgb(theme::muted())).child(hybrid(r)))
                    })
                    .when_some(base_range, |d, r| {
                        d.child(small(tr!("without quality: {}", r.join(" / ")), theme::muted()))
                    })
                    .when_some(note, |d, n| d.child(small(n, theme::muted())))
                    .when(def.is_none() && m.mark.is_none(), |d| {
                        d.child(small(tr!("Not in the modifier list"), theme::muted()))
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
            .border_color(rgb(theme::accent_dim()))
            .bg(rgba(theme::with_alpha(theme::accent(), 0.05)));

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
                    .border_color(rgb(if on { theme::accent() } else { theme::border() }))
                    .when(on, |d| d.bg(rgba(theme::with_alpha(theme::accent(), 0.14))))
                    .text_size(px(11.))
                    .text_color(rgb(tier_color(tier)))
                    .when(mods[tid].lvl > item.ilvl, |d| d.opacity(0.5))
                    .cursor_pointer()
                    .hover(|d| d.border_color(rgb(theme::border_hi())))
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
                    .gap(px(6.))
                    .child(div().w(px(54.)).flex_none().child(input))
                    // In brackets, apart from the field: it never reads as part of the typed value.
                    .child(small(format!("({})", range_text(r)), theme::faint()))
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
                        .child(small(tr!("Enter takes the values typed."), theme::faint())),
                ),
            ));
        }

        // Fractured or desecrated, where the item allows it: the Abyssal Lords' own are always desecrated,
        // Bloodforged ones always fractured.
        let lords = kind.desecrated.contains(&id);
        let blood = !d.blood.is_empty();
        let (fractured, desecrated) = (m.fractured, m.desecrated);
        // One of Plain / Fractured / Desecrated, as the pool's "Add as" row: the one the modifier has is lit.
        let mut states = div().flex().flex_wrap().gap(px(4.));
        if !blood && !lords {
            let mut options = vec![
                ("cr-ed-plain", tr!("Plain").to_string(), !fractured && !desecrated, (false, false)),
                ("cr-ed-fractured", i18n::game_word("fractured"), fractured && !desecrated, (true, false)),
            ];
            if item.can_desecrate(id) || desecrated {
                options.push(("cr-ed-desecrated", i18n::game_word("desecrated"), desecrated, (false, true)));
            }
            for (key, label, on, (f, d)) in options {
                states = states.child(choice(
                    key,
                    label,
                    on,
                    cx.listener(move |this, _, _, cx| {
                        this.hand_edit(host, |it, _| it.with_marks(at, f, d), cx);
                    }),
                ));
            }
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
            div().flex().flex_col().gap(px(3.)).child(states).children(fixed.map(|f| small(f, theme::faint()))),
        ));
        // On the Crafting page an editor that opens past the window's edge scrolls into view once drawn (the page
        // scrolls as a whole; the 36 px leave room for the bottom fade).
        if host == Host::Craft {
            let reveal = self.pages.craft.hand.reveal.clone();
            let scroll = self.pages.craft.scroll.clone();
            body = body.relative().child(
                gpui::canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        if !reveal.replace(false) {
                            return;
                        }
                        let view = scroll.bounds();
                        let over = bounds.bottom() + px(36.) - view.bottom();
                        if over > px(0.) {
                            let off = scroll.offset();
                            scroll.set_offset(gpui::point(off.x, off.y - over));
                            window.refresh();
                        }
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            );
        }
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
            // The rarity's own colour, not the theme's accent (an orange accent reads as unique).
            .when(on, |d| {
                let c = rarity_color(r.name());
                d.text_color(rgb(c)).border_color(rgb(c)).bg(rgba(theme::with_alpha(c, 0.12)))
            })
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
                        .text_color(rgb(theme::text()))
                        .child(format!("{q}%")),
                )
                .child(step_button("cr-q-up", "+", q < limit, set(q + 1, cx)))
                // The range's ends, a click away, as small text actions apart from the stepper: the value between −
                // and + is the only quality shown (the end it is at, greyed).
                .child(div().w(px(10.)))
                .child(end_action("cr-q-none", tr!("Set to 0%").to_string(), q > 0, set(0, cx)))
                .child(div().text_size(px(11.)).text_color(rgb(theme::faint())).child("·"))
                .child(end_action("cr-q-max", tr!("Set to max ({}%)", limit), q < limit, set(limit, cx)));
            let col = div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(row)
                .when(!gains.is_empty(), |d| d.child(small(gains, theme::good())));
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
                // The count alone between − and +, the most it can take after them: "3/4" read as "3 of 4 filled".
                .child(div().w(px(24.)).flex().justify_center().text_size(px(12.)).child(format!("{n}")))
                .child(step_button("cr-sock-up", "+", n < most, count(n + 1, cx)))
                .child(
                    div().pr(px(4.)).text_size(px(11.)).text_color(rgb(theme::faint())).child(tr!("up to {}", most)),
                );
            let mut picker: Option<Div> = None;
            for s in 0..n {
                let aug = item.sockets[s].and_then(|a| augment::all().get(a));
                let (name, color) = match aug {
                    Some(a) => (game_name(&a.name), augment_color(&a.kind)),
                    None => (tr!("Empty").to_string(), theme::faint()),
                };
                let mut lines: Vec<SharedString> = vec![name.clone().into()];
                lines.extend(game_lines(&item.socket_lines(s), pt).into_iter().map(SharedString::from));
                let gains = gains_text(&item.defence_gain(DefenceSource::Socket(s)));
                if !gains.is_empty() {
                    lines.push(gains.into());
                }
                lines.push(tr!("Click to change it.").into());
                let on = open == Some(s);
                // The open socket's augment list opens under the sockets row, inside the item's column, its top
                // edge in the chip's accent: it covers neither the item's totals nor the modifier pool beside it.
                if on {
                    let list = self.hand_augment_list(host, item, s, pt, cx);
                    picker = Some(
                        div()
                            .mt(px(4.))
                            .p(px(4.))
                            .rounded(px(4.))
                            .border_1()
                            .border_t_2()
                            .border_color(rgb(theme::accent_dim()))
                            .bg(rgb(theme::panel_hi()))
                            .on_mouse_down_out(cx.listener(move |this, _, _, cx| this.hand_close_socket(host, cx)))
                            .child(list),
                    );
                }
                let chip = div()
                    .id(ElementId::Name(format!("cr-sock:{s}").into()))
                    .max_w(px(150.))
                    .h(px(20.))
                    .px(px(6.))
                    .flex()
                    .items_center()
                    .rounded(px(3.))
                    .border_1()
                    .border_color(rgb(if on { theme::accent() } else { theme::border_hi() }))
                    .bg(rgb(if on { theme::panel_hi() } else { theme::panel() }))
                    .text_size(px(11.))
                    .text_color(rgb(color))
                    .cursor_pointer()
                    .hover(|d| d.border_color(rgb(theme::accent_dim())))
                    .child(div().truncate().child(name))
                    .when(on, |d| {
                        d.child(div().pl(px(4.)).text_size(px(9.)).text_color(rgb(theme::accent())).child("▾"))
                    })
                    .tooltip(tip(lines))
                    .on_click(cx.listener(move |this, _, _, cx| this.hand_toggle_socket(host, s, cx)));
                row = row.child(chip);
            }
            props = props.child(prop_row(tr!("Sockets"), div().flex().flex_col().child(row).children(picker)));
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
        let key = if host == Host::Craft { "craft-aug" } else { "hand-aug" };
        let search = self.search_input(key, tr!("Find an augment…"), cx);
        let query = self.query(key, cx).trim().to_lowercase();
        let entry = |key: String,
                     name: String,
                     color: u32,
                     effect: String,
                     gain: String,
                     pick: Option<usize>,
                     cx: &mut Context<Self>| {
            let on = current == pick;
            let lines: Vec<SharedString> = [name.clone(), effect.clone(), gain.clone()]
                .into_iter()
                .filter(|l| !l.is_empty())
                .map(SharedString::from)
                .collect();
            // The name, then what it adds below it: rune names run long ("Craiceann's Rune of Recovery").
            div()
                .id(ElementId::Name(key.into()))
                .flex()
                .flex_col()
                .px(px(5.))
                .py(px(2.))
                .rounded(px(3.))
                .cursor_pointer()
                .when(on, |d| d.bg(rgba(theme::with_alpha(theme::accent(), 0.1))))
                .hover(|d| d.bg(rgb(theme::panel_hi())))
                // What it adds to the item's defences in a right-aligned column, so the tiers compare at a glance.
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(div().flex_1().min_w(px(0.)).text_size(px(11.)).text_color(rgb(color)).child(name))
                        .when(!gain.is_empty(), |d| {
                            d.child(
                                div()
                                    .flex_none()
                                    .font_family(theme::FONT_MONO)
                                    .text_size(px(11.))
                                    .text_color(rgb(theme::good()))
                                    .child(gain.clone()),
                            )
                        }),
                )
                // The list is narrow: the three defences in one shorter phrase, so "Shield" never wraps alone
                // (the tooltip keeps the game's full wording).
                .when(!effect.is_empty(), |d| {
                    let short = effect
                        .replace("Armour, Evasion and Energy Shield", "Armour, Evasion and ES")
                        .replace("Armadura, Evasão e Escudo de Energia", "Armadura, Evasão e ES");
                    d.child(small(short, theme::muted()))
                })
                .tooltip(tip(lines))
                .on_click(cx.listener(move |this, _, _, cx| this.hand_set_augment(host, socket, pick, cx)))
        };
        let mut list: Vec<AnyElement> = Vec::new();
        if query.is_empty() {
            list.push(
                entry(
                    "cr-aug:none".into(),
                    tr!("Empty socket").into(),
                    theme::faint(),
                    String::new(),
                    String::new(),
                    None,
                    cx,
                )
                .into_any_element(),
            );
        }
        // Under headings: first the ones that raise this item's defences in the socket, then the runes by family
        // (Lesser → Perfect), the Ancient, Warding and named runes apart, then the other kinds, the strongest
        // first. Typed words keep the ones whose name or effect has them.
        let mut choices = item.augment_choices();
        sort_augments(&mut choices);
        let mut rows: Vec<(AugmentSection, String, u8, usize, usize, String, String, String)> = Vec::new();
        for (order, a) in choices.into_iter().enumerate() {
            let x = &augment::all()[a];
            let name = game_name(&x.name);
            let lines: Vec<String> =
                augment::lines_on(x, cls).into_iter().filter(|l| !l.contains('[')).map(str::to_string).collect();
            let effect = game_lines(&lines, pt).join(" · ");
            if !query.is_empty()
                && !name.to_lowercase().contains(&query)
                && !x.name.to_lowercase().contains(&query)
                && !effect.to_lowercase().contains(&query)
            {
                continue;
            }
            // What it adds to the item's defences in this socket ("+28 Armour").
            let gain = item
                .with_augment(socket, Some(a))
                .map(|with| gains_text(&with.defence_gain(DefenceSource::Socket(socket))))
                .unwrap_or_default();
            let (section, family, tier) = augment_section(&x.kind, &x.name, !gain.is_empty());
            rows.push((section, family, tier, order, a, name, effect, gain));
        }
        rows.sort_by(|p, q| (&p.0, &p.1, p.2, p.3).cmp(&(&q.0, &q.1, q.2, q.3)));
        let mut last: Option<AugmentSection> = None;
        for (section, _, _, _, a, name, effect, gain) in rows {
            let x = &augment::all()[a];
            if last.as_ref() != Some(&section) {
                list.push(
                    div()
                        .px(px(5.))
                        .pt(px(4.))
                        .text_size(px(10.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(theme::muted()))
                        .child(section.label().to_uppercase())
                        .into_any_element(),
                );
                last = Some(section);
            }
            list.push(
                entry(format!("cr-aug:{a}"), name, augment_color(&x.kind), effect, gain, Some(a), cx)
                    .into_any_element(),
            );
        }
        if list.is_empty() {
            list.push(small(tr!("No augment matches."), theme::muted()).px(px(5.)).into_any_element());
        }
        div().id("cr-aug-box").flex().flex_col().gap(px(3.)).child(search).child(
            div()
                .id("cr-aug-list")
                .max_h(px(260.))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .p(px(3.))
                .rounded(px(4.))
                .border_1()
                .border_color(rgb(theme::border_hi()))
                .bg(rgb(theme::bg()))
                .children(list),
        )
    }

    /// What the steps used up, and what it would have cost at poe.ninja's prices.
    fn craft_spent(&mut self, pics: &Pics, cx: &mut Context<Self>) -> Option<Div> {
        let s = self.pages.craft.session.as_ref()?;
        if s.steps() == 0 {
            return None;
        }
        let spent = s.spent.clone();
        let free = s.free.clone();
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
                    .child(match value {
                        Some(v) => small(cost(v, st.market.rates), theme::muted()),
                        None => small(tr!("no price"), theme::faint()),
                    })
            })
            .collect();
        // The steps that used nothing with a price, under them: every step is a row, so the count above matches.
        let free_rows = free.iter().map(|(f, n)| {
            let (pic, label, note) = match f {
                FreeStep::Catalyst(name) => {
                    (Some(icon(currency_pic(pics, name), name, 20.)), game_name(name), tr!("quality, not counted"))
                }
                FreeStep::Reveal => (None, tr!("Desecrated modifier revealed").to_string(), tr!("free")),
                FreeStep::Reforge => (None, i18n::game_word("reforging_bench"), tr!("free")),
                FreeStep::Hand => (None, tr!("Changed by hand").to_string(), tr!("free")),
            };
            let glyph = || {
                div()
                    .size(px(20.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(12.))
                    .text_color(rgb(theme::muted()))
                    .child("✎")
                    .into_any_element()
            };
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .text_color(rgb(theme::muted()))
                .child(
                    div()
                        .w(px(30.))
                        .flex_none()
                        .font_family(theme::FONT_MONO)
                        .text_size(px(12.))
                        .child(format!("{n}×")),
                )
                .child(pic.unwrap_or_else(glyph))
                .child(div().flex_1().text_size(px(12.)).child(label))
                .child(small(note, theme::faint()))
        });
        let rows: Vec<Div> = rows.into_iter().chain(free_rows).collect();
        let rates = st.market.rates;
        let loading = !st.market.tables_loading.is_empty();
        let steps = if steps == 1 { tr!("1 step").to_string() } else { tr!("{} steps", steps) };
        // No price at all: still loading, or poe.ninja's tables aren't there (prices off, or no connection).
        let enabled = st.config.trade.enabled;
        let none = (total <= 0.0 && !spent.is_empty()).then(|| {
            if !enabled {
                tr!("prices are off in Settings")
            } else if loading {
                tr!("loading prices…")
            } else {
                tr!("poe.ninja prices not loaded")
            }
        });
        Some(
            panel()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(section_title(tr!("Used so far")))
                        .child(small(steps, theme::faint()))
                        .child(div().flex_1())
                        .when(total > 0.0, |d| {
                            d.child(
                                div()
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(theme::gold()))
                                    .child(if priced {
                                        tr!("≈ {}", cost(total, rates))
                                    } else {
                                        tr!("≥ {}", cost(total, rates))
                                    }),
                            )
                        })
                        .children(none.map(|n| small(n, theme::faint()))),
                )
                .children(rows)
                // The total's line: what it counts, so "≥" reads right.
                .when(total > 0.0, |d| {
                    d.child(small(
                        if priced {
                            tr!("Total at poe.ninja's prices")
                        } else {
                            tr!("Total of the currencies with a poe.ninja price")
                        },
                        theme::faint(),
                    ))
                }),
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
        // Hinekora's Lock: the picked currency's result, fixed, leads the panel.
        let foreseen =
            item.locked.and(c.selected.clone()).filter(|a| *a != Action::Lock).map(|a| foreseen_lead(&item, &a));
        // Nothing of the list can change the item (corrupted, sanctified...): no odds to pick at all.
        let any_usable = choices.iter().any(|o| usable(*o));
        // A corrupted item: the Architect's Orb and the Orb of Sacrifice, the one picked (or the first usable)
        // showing what it does, instead of odds.
        let temple: Vec<(Action, bool)> = TEMPLE.iter().map(|a| (a.clone(), item.check(a, &c.omens).is_ok())).collect();
        let temple_shown: Option<Action> = c
            .selected
            .clone()
            .filter(|s| temple.iter().any(|(a, ok)| a == s && *ok))
            .or_else(|| (!any_usable).then(|| temple.iter().find(|(_, ok)| *ok).map(|(a, _)| a.clone())).flatten());
        let greyed = any_usable && choices.iter().any(|o| !usable(*o));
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
        // Counted odds carry the sampling's noise: whole percents (25%, not 24.1% and 25.8% for equal chances).
        let odds = c.odds.as_ref().and_then(|(_, o)| o.clone()).map(|mut o| {
            if !o.exact {
                let round = |p: f64| if p >= 0.01 { (p * 100.0).round() / 100.0 } else { p };
                o.any = round(o.any);
                for p in o.per_mod.values_mut() {
                    *p = round(*p);
                }
            }
            o
        });
        let targets = c.targets.clone();
        let open = c.hand.open.clone();
        let grade = c.grade;
        let omens = c.omens.clone();
        let counted = craft::omens_used(&action, &omens, &item);
        // A try's price: the orb and the omens it uses up (None for an omen poe.ninja has no price for).
        let (price, omen_price, rates) = {
            let st = self.state.read(cx);
            let omen_price: Option<f64> = counted.iter().map(|o| st.market.divine_by_name(o.name())).sum();
            (st.market.divine_by_name(&action.item_name(kind)), omen_price, st.market.rates)
        };
        let (have, wanted) = item.targets_met(&targets);
        let all_on = wanted > 0 && have == wanted;
        // The choices in fixed rows (rarity orbs, modifier orbs, bones, the bench): each stays where it is from item
        // to item, whichever of them the item takes.
        let mut rows: Vec<Vec<OddsFor>> = vec![Vec::new(); 4];
        for &o in &choices {
            let row = match o {
                OddsFor::Transmutation | OddsFor::Augmentation | OddsFor::Regal | OddsFor::Alchemy => 0,
                OddsFor::Exalted | OddsFor::Chaos => 1,
                OddsFor::Bone(_) => 2,
                OddsFor::Reforge => 3,
            };
            rows[row].push(o);
        }
        let chip_of = |o: OddsFor, cx: &mut Context<Self>| {
            let ok = item.check(&o.action(grade), &omens).is_ok();
            choice(
                ElementId::Name(format!("cr-odds:{o:?}").into()),
                action_label(&o.action(grade), kind),
                o == odds_for,
                // One choice for both: the currency on the left is picked too (ready to use).
                cx.listener(move |this, _, _, cx| {
                    let c = &mut this.pages.craft;
                    c.odds_for = Some(o);
                    c.selected = Some(o.action(c.grade));
                    cx.notify();
                }),
            )
            .when(!ok, |d| d.opacity(0.6).line_through())
            .when_some(item.check(&o.action(grade), &omens).err(), |d, why| {
                d.tooltip(tip(vec![action_label(&o.action(grade), kind).into(), why.into()]))
            })
        };
        // The ones the item can't take are counted on one "+N not usable" link (a click shows them, struck out), so
        // the chips the player can use and the answer under them stay at the top.
        let show_all = c.show_unusable_odds;
        let not_usable = choices.iter().filter(|o| !usable(**o)).count();
        let rows: Vec<Vec<OddsFor>> = rows
            .into_iter()
            .map(|r| r.into_iter().filter(|o| show_all || usable(*o) || *o == odds_for).collect::<Vec<_>>())
            .filter(|r| !r.is_empty())
            .collect();
        let toggle = (not_usable > 0).then(|| {
            let label =
                if show_all { tr!("Hide the {} not usable", not_usable) } else { tr!("+{} not usable", not_usable) };
            div()
                .id("cr-odds-unusable")
                .px(px(6.))
                .py(px(2.))
                .rounded(px(4.))
                .border_1()
                .border_dashed()
                .border_color(rgb(theme::border_hi()))
                .text_size(px(11.))
                .text_color(rgb(theme::muted()))
                .cursor_pointer()
                .hover(|s| s.text_color(rgb(theme::text())))
                .child(label)
                .on_click(cx.listener(|this, _, _, cx| {
                    let c = &mut this.pages.craft;
                    c.show_unusable_odds = !c.show_unusable_odds;
                    cx.notify();
                }))
        });
        let mut lines = div().flex_1().min_w(px(0.)).flex().flex_col().gap(px(4.));
        let last = rows.len().saturating_sub(1);
        let mut toggle = toggle;
        for (i, row) in rows.into_iter().enumerate() {
            let chips: Vec<Stateful<Div>> = row.into_iter().map(|o| chip_of(o, cx)).collect();
            let mut line = div().flex().flex_wrap().gap(px(4.)).children(chips);
            if i == last {
                line = line.children(toggle.take());
            }
            lines = lines.child(line);
        }
        let greyed = greyed && show_all;
        let chooser = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(6.))
                    .child(small(tr!("Odds for"), theme::faint()).w(px(68.)).flex_none().pt(px(4.)))
                    .child(lines),
            )
            // The omens the odds count (only those this currency uses), on their own line.
            .when(!counted.is_empty(), |d| {
                d.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(4.))
                        .pl(px(74.))
                        .child(small(tr!("with"), theme::faint()))
                        .children(counted.iter().map(|o| chip(game_name(o.name()), theme::info()))),
                )
            })
            // Why the struck-out ones can't be used is on each chip's tooltip: one short line says so, so the
            // answer stays right under the chips.
            .when(greyed, |d| {
                d.child(
                    small(tr!("Struck out: can't be used on the item now (hover one for why)."), theme::muted())
                        .pl(px(74.)),
                )
            });
        let orb_name = action_label(&action, kind);
        let gold = |text: String| {
            div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(theme::gold())).child(text)
        };
        let summary = match (&odds, targets.is_empty()) {
            // Why not, in the item's words ("Omen of Sinistral Exaltation: no room for a prefix").
            (None, _) => match item.check(&action, &omens) {
                // The omens in play are named: one of them may be why ("no room for a prefix" with Sinistral).
                Err(why) if !counted.is_empty() => {
                    let names: Vec<String> = counted.iter().map(|o| game_name(o.name())).collect();
                    small(
                        tr!(
                            "{} can't be used on the item now: {} (with {})",
                            orb_name,
                            lower_first(&why),
                            names.join(", ")
                        ),
                        theme::warn(),
                    )
                }
                Err(why) => {
                    small(tr!("{} can't be used on the item now: {}", orb_name, lower_first(&why)), theme::warn())
                }
                Ok(()) => small(tr!("No odds to show for {} on this item.", orb_name), theme::muted()),
            },
            (Some(_), true) => {
                small(tr!("Click a tier's ☆ to make it a target, with the better tiers of its group."), theme::muted())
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
                        theme::muted(),
                    )
                })),
            // Marks take currency each: no tries to count.
            (Some(o), false) if reforge => gold(tr!("{}: {} to make a target", orb_name, chance_text(o.any))),
            // Every target is on the item already: what the orb risks, and the chance it adds another.
            (Some(o), false) if all_on => {
                let risk = if o.lost > 0.0 {
                    tr!(
                        "{}: {} to remove a target, {} to add another target",
                        orb_name,
                        chance_text(o.lost),
                        chance_text(o.any)
                    )
                } else {
                    tr!("{}: {} to add another target", orb_name, chance_text(o.any))
                };
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(theme::good()))
                            .child(tr!("All targets on the item")),
                    )
                    .child(small(risk, theme::muted()))
            }
            (Some(o), false) => {
                let tries = (o.any > 0.0).then(|| (1.0 / o.any).round().max(1.0));
                // Each try uses up the omens too: in the cost when poe.ninja prices them, else the cost says so.
                let line = tries.map(|n| match (price, omen_price) {
                    (Some(p), _) if counted.is_empty() => {
                        tr!("About 1 in {} tries from this item (≈ {})", format_number(n), cost(p * n, rates))
                    }
                    (Some(p), Some(q)) => tr!(
                        "About 1 in {} tries from this item (≈ {} with the omens)",
                        format_number(n),
                        cost((p + q) * n, rates)
                    ),
                    (Some(p), None) => tr!(
                        "About 1 in {} tries from this item (≈ {}, orbs only)",
                        format_number(n),
                        cost(p * n, rates)
                    ),
                    (None, _) => tr!("About 1 in {} tries from this item", format_number(n)),
                });
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(gold(tr!("{}: {} to add a target", orb_name, chance_text(o.any))))
                    .children(line.map(|l| small(l, theme::muted())))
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
            sections.push((tr!("Desecrated modifiers").into(), lords, Some(desecrated())));
        }
        if !kind.bloodmarks.is_empty() {
            let blood = [of(PREFIX, false, true), of(SUFFIX, false, true)].concat();
            let title = tr!("{} modifiers", i18n::game_word_plural("bloodforged"));
            sections.push((title, blood, Some(MARK)));
        }
        let mut list = div().flex().flex_col().gap(px(1.));
        // While filtering, the sections with no match say so in one line, not as empty headings.
        let empty: Vec<String> = if query.is_empty() {
            Vec::new()
        } else {
            sections.iter().filter(|(_, groups, _)| groups.is_empty()).map(|(t, _, _)| t.clone()).collect()
        };
        if !empty.is_empty() {
            list = list.child(small(tr!("No match in: {}", empty.join(", ")), theme::faint()).pt(px(6.)));
        }
        for (title, groups, special) in sections {
            if !query.is_empty() && groups.is_empty() {
                continue;
            }
            // The columns of an opened group's tiers: share of the group's weight, then chance; the + under none.
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .pt(px(6.))
                    .child(section_title(title))
                    .child(small(groups.len().to_string(), theme::faint()))
                    .child(div().flex_1())
                    // A group's row shows its tier range there; "share" heads the opened group's tiers.
                    .child(small(tr!("tiers"), theme::muted()).w(px(44.)).flex_none().flex().justify_end())
                    .child(small(tr!("chance"), theme::muted()).w(px(56.)).flex_none().flex().justify_end())
                    .child(div().w(px(18.)).flex_none()),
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
                let text = hybrid(game_ranged(&mods[best].text, pt));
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
                    .hover(|d| d.bg(rgba(theme::with_alpha(theme::panel_hi(), 0.8))))
                    .child(small(if is_open { "▾" } else { "▸" }, theme::faint()).w(px(10.)).flex_none())
                    .when(special.is_some(), |d| {
                        d.child(small(affix_tag(group.affix), theme::faint()).w(px(10.)).flex_none())
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .text_size(px(12.))
                            .text_color(rgb(if rollable.is_empty() || on_item {
                                theme::muted()
                            } else {
                                special.unwrap_or(theme::text())
                            }))
                            .child(text),
                    )
                    .when_some(target_tier, |d, t| d.child(chip(format!("★ T{}+", t + 1), theme::gold())))
                    .when(!lord.is_empty(), |d| d.child(chip(lord, desecrated())))
                    .when_some(vial, |d, v| d.child(chip(v, MARK)))
                    .when(on_item, |d| {
                        let exact = group.tiers.iter().any(|(id, _)| item.mods.iter().any(|m| m.def == Some(*id)));
                        d.child(taken_chip(format!("cr-taken:{g}"), exact))
                    })
                    .child(small(span, theme::muted()).flex_none())
                    .child(
                        div()
                            .w(px(56.))
                            .flex_none()
                            .flex()
                            .justify_end()
                            .font_family(theme::FONT_MONO)
                            .text_size(px(11.))
                            .text_color(rgb(if chance > 0.0 { theme::accent_hi() } else { theme::faint() }))
                            .child(column_percent(chance)),
                    )
                    .child(div().w(px(18.)).flex_none())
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
                    // The columns named over the tiers: a long group (13 life tiers) keeps them in view.
                    list = list.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .pl(px(16.))
                            .min_h(px(16.))
                            .text_size(px(11.))
                            .text_color(rgb(theme::muted()))
                            .child(div().w(px(14.)).flex_none())
                            .child(div().w(px(24.)).flex_none().child(tr!("tier")))
                            .child(div().w(px(46.)).flex_none().child(tr!("level")))
                            .child(div().flex_1().min_w(px(0.)).child(tr!("modifier")))
                            .child(
                                div()
                                    .id(ElementId::Name(format!("cr-share-head:{g}").into()))
                                    .w(px(44.))
                                    .flex_none()
                                    .flex()
                                    .justify_end()
                                    .child(tr!("share"))
                                    .tooltip(tip(vec![
                                        tr!("Share of the group's weight: how often this tier is the one that rolls when the group does.")
                                            .into(),
                                    ])),
                            )
                            .child(div().w(px(56.)).flex_none().flex().justify_end().child(tr!("chance")))
                            .child(div().w(px(18.)).flex_none()),
                    );
                    for (t, &(id, w)) in group.tiers.iter().enumerate() {
                        let d = &mods[id];
                        let can = d.lvl <= item.ilvl;
                        let star = targets.contains(&id);
                        let p = odds.as_ref().and_then(|o| o.per_mod.get(&id)).copied().unwrap_or(0.0);
                        // The tier the item has now: tinted, and named.
                        let here = item.mods.iter().any(|m| m.def == Some(id));
                        list = list.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .pl(px(16.))
                                .min_h(px(20.))
                                .rounded(px(3.))
                                .when(here, |d| d.bg(rgba(theme::with_alpha(theme::accent(), 0.12))))
                                .text_size(px(11.5))
                                .text_color(rgb(if can { theme::muted() } else { theme::faint() }))
                                .child(
                                    div()
                                        .id(ElementId::Name(format!("cr-star:{id}").into()))
                                        .w(px(14.))
                                        .flex_none()
                                        .cursor_pointer()
                                        .text_color(rgb(if star { theme::gold() } else { theme::faint() }))
                                        .hover(|s| s.text_color(rgb(theme::gold())))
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
                                .child(div().w(px(46.)).flex_none().child(d.lvl.to_string()))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.))
                                        .flex()
                                        .items_center()
                                        .gap(px(6.))
                                        .child(
                                            div()
                                                .min_w(px(0.))
                                                .text_size(px(12.))
                                                .text_color(rgb(if can { theme::text() } else { theme::faint() }))
                                                .child(hybrid(game_ranged(&d.text, pt))),
                                        )
                                        .when(here, |c| c.child(chip(tr!("on item"), theme::accent_hi()))),
                                )
                                .child(
                                    div()
                                        .w(px(44.))
                                        .flex_none()
                                        .flex()
                                        .justify_end()
                                        .font_family(theme::FONT_MONO)
                                        .child(if can && total > 0 {
                                            column_percent(f64::from(w) / f64::from(total))
                                        } else {
                                            "—".into()
                                        }),
                                )
                                .child(
                                    div()
                                        .w(px(56.))
                                        .flex_none()
                                        .flex()
                                        .justify_end()
                                        .font_family(theme::FONT_MONO)
                                        .text_color(rgb(if p > 0.0 { theme::accent_hi() } else { theme::faint() }))
                                        .child(column_percent(p)),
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
                    .child(small(crafted.len().to_string(), theme::faint()))
                    .child(small(tr!("from essences, alloys and Liquid Emotions"), theme::faint())),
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
                        .hover(|d| d.bg(rgba(theme::with_alpha(theme::panel_hi(), 0.8))))
                        .child(small(affix_tag(d.affix), theme::faint()).w(px(10.)).flex_none())
                        // The source on a line of its own under the modifier: whole names, never cut.
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(rgb(if on_item { theme::faint() } else { ESSENCE }))
                                        .child(hybrid(game_ranged(&d.text, pt))),
                                )
                                .when(!from.is_empty(), |c| c.child(small(from, theme::faint()))),
                        )
                        .when(on_item, |r| {
                            let exact = item.mods.iter().any(|m| m.def == Some(id));
                            r.child(taken_chip(format!("cr-crafted-taken:{id}"), exact))
                        })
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
            tr!("Estimated from 40,000 simulated reforges.")
        } else {
            tr!("Estimated from 4000 simulated tries.")
        };
        let temple_odds = temple_shown.map(|shown| {
            let mut chips = div().flex().flex_wrap().gap(px(4.));
            for (a, ok) in temple {
                let pick = a.clone();
                chips = chips.child(
                    choice(
                        ElementId::Name(format!("cr-odds:{a:?}").into()),
                        action_label(&a, kind),
                        a == shown,
                        cx.listener(move |this, _, _, cx| {
                            this.pages.craft.selected = Some(pick.clone());
                            cx.notify();
                        }),
                    )
                    // Struck out as the other currencies the item can't take, why on its tooltip.
                    .when(!ok, |d| d.opacity(0.6).line_through())
                    .when_some(item.check(&a, &omens).err(), |d, why| {
                        d.tooltip(tip(vec![action_label(&a, kind).into(), why.into()]))
                    }),
                );
            }
            let row = div()
                .flex()
                .items_start()
                .gap(px(6.))
                .child(small(tr!("Odds for"), theme::faint()).w(px(68.)).flex_none().pt(px(4.)))
                .child(chips);
            let body = if shown == Action::Sacrifice {
                sacrifice_odds(&item, &targets, pt)
            } else {
                architect_odds(&item, &targets)
            };
            (row, body)
        });
        panel()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(section_title(tr!("Modifier pool")))
                    .child(small(game_name(&item.base), theme::faint()))
                    .child(div().flex_1())
                    .child(div().w(px(200.)).child(filter)),
            )
            .children(foreseen)
            .map(|d| {
                if let Some((chips, body)) = temple_odds {
                    d.child(chips).child(body)
                } else if any_usable {
                    d.child(chooser).child(summary)
                } else {
                    let why = item.check(&action, &omens).err().unwrap_or_default();
                    // The + of each tier still puts it on by hand (the simulator's own edit, not a currency).
                    d.child(small(
                        tr!("No odds to show here: {} The + still puts a modifier on by hand.", lower_first(&why)),
                        theme::muted(),
                    ))
                }
            })
            .when(sampled && any_usable, |d| d.child(small(sampled_note, theme::muted())))
            .child(small(note, theme::muted()))
            .child(add_row)
            .child(list)
    }
}

/// A pool modifier's +: puts it on the item, as "Add as" says.
/// Why a pool row is greyed: "on item" when the item has this very modifier, "family taken" when another modifier of
/// its family is there (the item can't have both).
fn taken_chip(key: String, exact: bool) -> Stateful<Div> {
    let (label, why) = if exact {
        (tr!("on item"), tr!("The item has this modifier."))
    } else {
        (tr!("family taken"), tr!("Another modifier of the same family is on the item: an item can't have both."))
    };
    div().id(ElementId::Name(key.into())).flex_none().child(chip(label, theme::muted())).tooltip(tip(vec![why.into()]))
}

pub(crate) fn add_button(host: Host, id: usize, cx: &mut Context<MainWindow>) -> Stateful<Div> {
    step_button(
        ElementId::Name(format!("cr-add:{id}").into()),
        "+",
        true,
        cx.listener(move |this, _, _, cx| this.hand_add(host, id, cx)),
    )
    .size(px(18.))
    .text_color(rgb(theme::accent()))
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

/// One row of the item's numbers: its name, the item's value (lit when it isn't the base's) and the base's.
fn stat_row(label: String, value: String, base: Option<String>, changed: bool) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .child(div().flex_1().text_size(px(12.)).text_color(rgb(theme::muted())).child(label))
        .child(
            div()
                .font_family(theme::FONT_MONO)
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(if changed { theme::accent_hi() } else { theme::text() }))
                .child(value),
        )
        .child(
            small(base.map(|b| tr!("base {}", b).to_string()).unwrap_or_default(), theme::faint())
                .w(px(72.))
                .flex_none()
                .flex()
                .justify_end(),
        )
}

/// A weapon's numbers: damage by type, attacks per second, critical hit chance, then its damage per second.
fn weapon_rows(item: &CraftItem) -> Vec<Div> {
    let (Some(w), Some(b)) = (item.weapon(), item.weapon_base()) else { return Vec::new() };
    let range = |d: [f64; 2]| i18n::decimal(&format!("{}–{}", format_number(d[0]), format_number(d[1])));
    let fixed = |v: f64| i18n::decimal(&format!("{v:.2}"));
    let one = |v: f64| i18n::decimal(&format!("{v:.1}"));
    let mut rows = Vec::new();
    for (label, now, was) in [
        (tr!("Physical Damage"), w.phys, b.phys),
        (tr!("Elemental Damage"), w.ele, b.ele),
        (tr!("Chaos Damage"), w.chaos, b.chaos),
    ] {
        if now[1] > 0.0 {
            let base = (was[1] > 0.0).then(|| range(was));
            rows.push(stat_row(label.to_string(), range(now), base, now != was));
        }
    }
    rows.push(stat_row(tr!("Attacks per Second").to_string(), fixed(w.aps), Some(fixed(b.aps)), w.aps != b.aps));
    rows.push(stat_row(
        tr!("Critical Hit Chance").to_string(),
        format!("{}%", fixed(w.crit)),
        Some(format!("{}%", fixed(b.crit))),
        w.crit != b.crit,
    ));
    // Damage per second, by type when there is more than one, then the total.
    let parts: Vec<String> = [(w.pdps(), tr!("physical")), (w.edps(), tr!("elemental")), (w.cdps(), tr!("chaos"))]
        .into_iter()
        .filter(|(v, _)| *v > 0.0)
        .map(|(v, name)| format!("{} {name}", one(v)))
        .collect();
    let total = stat_row(tr!("DPS").to_string(), one(w.dps()), Some(one(b.dps())), (w.dps() - b.dps()).abs() >= 0.05);
    rows.push(
        div()
            .pt(px(2.))
            .mt(px(2.))
            .border_t_1()
            .border_color(rgb(theme::border()))
            .child(total)
            .when(parts.len() > 1, |d| {
                d.child(div().flex().justify_end().child(small(parts.join(" + "), theme::faint())))
            }),
    );
    rows
}

/// The item's own defences (those its base has), or a weapon's damage: the base's value and the item's, with its
/// modifiers, augments and quality. `None` for items without any (jewellery).
/// "Armour: (45 base + 14 added) × (1 + 142% increased) × (1 + 20% quality) = 171", in the game's own words, leaving
/// out the steps the item doesn't have.
fn defence_sum(b: &craft::DefenceBreakdown) -> String {
    let mut s = if b.flat.abs() >= 0.5 {
        tr!("({} base + {} added)", b.base.round(), b.flat.round()).to_string()
    } else {
        tr!("{} base", b.base.round()).to_string()
    };
    if b.increased.abs() >= 0.5 {
        s = tr!("{} × (1 + {}% increased)", s, b.increased.round()).to_string();
    }
    if b.quality > 0 {
        s = tr!("{} × (1 + {}% quality)", s, b.quality).to_string();
    }
    format!("{} = {}", s, b.value.round())
}

pub(crate) fn craft_defences(item: &CraftItem) -> Option<Div> {
    let values = item.defences();
    let weapon = weapon_rows(item);
    if values.is_empty() && weapon.is_empty() {
        return None;
    }
    let rows = values
        .into_iter()
        .map(|v| {
            let changed = (v.value - v.base).abs() >= 0.5;
            stat_row(
                i18n::game_word(v.defence.word()),
                defence_text(v.defence, v.value),
                Some(defence_text(v.defence, v.base)),
                changed,
            )
        })
        .chain(weapon);
    Some(
        div()
            .flex()
            .flex_col()
            .gap(px(1.))
            .px(px(6.))
            .py(px(4.))
            .rounded(px(4.))
            .bg(rgba(theme::with_alpha(theme::bg(), 0.6)))
            .children(rows),
    )
}

/// What Hinekora's Lock shows: the item after the currency picked, its new modifiers marked.
/// An Orb of Sacrifice's odds: one upgradable enchantment and one removable modifier, each picked evenly.
fn sacrifice_odds(item: &CraftItem, targets: &BTreeSet<usize>, pt: Option<&PtDicts>) -> Div {
    let (up, remove) = item.sacrifice_choices();
    let is_target = |i: usize| item.mods[i].def.is_some_and(|d| targets.contains(&d));
    let hit = remove.iter().filter(|&&i| is_target(i)).count();
    let name = game_name(item.kind().sacrifice_name());
    let one_in = |n: usize| if n == 1 { tr!("certain").to_string() } else { tr!("1 in {}", n).to_string() };
    let line = |lines: Vec<String>, color: u32| {
        div().flex_1().min_w(px(0.)).text_size(px(12.)).text_color(rgb(color)).child(lines.join(" / "))
    };
    let effect = tr!("{}: upgrades one enchantment and removes one modifier", name).to_string();
    let headline = |text: String| {
        div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(theme::gold())).child(text)
    };
    // With a target on the item, the answer leads (the chance the modifier it takes is a target), what the orb does
    // under it; with none, what it does is the headline.
    let mut out = div().flex().flex_col().gap(px(3.));
    if hit > 0 {
        let lost = hit as f64 / remove.len() as f64;
        out = out
            .child(headline(tr!("{} to remove a target", chance_text(lost)).to_string()))
            .child(small(effect, theme::muted()));
    } else {
        out = out.child(headline(effect));
    }
    out = out.child(small(tr!("Upgraded, each {}", one_in(up.len())), theme::faint()).pt(px(2.)));
    let kind = item.kind();
    for i in up {
        // What it would become: the upgrade's range.
        let to = item.enchants[i]
            .def
            .and_then(|d| kind.upgrade_of(d))
            .map(|u| game_ranged(&craft::data().mods[u].text, pt).join(" / "));
        out = out.child(
            div()
                .flex()
                .flex_col()
                .pl(px(8.))
                .child(div().flex().child(line(game_lines(&item.enchants[i].lines(), pt), ENCHANT)))
                .children(to.map(|t| small(tr!("→ becomes {}", t), theme::muted()).pl(px(10.)))),
        );
    }
    if remove.is_empty() {
        out = out.child(small(tr!("No modifier it can remove (fractured and marked ones stay)."), theme::muted()));
    } else {
        out = out.child(small(tr!("Removed, each {}", one_in(remove.len())), theme::faint()).pt(px(2.)));
        for i in remove {
            let m = &item.mods[i];
            out = out.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .pl(px(8.))
                    .child(small(affix_tag(m.affix), theme::faint()).w(px(12.)).flex_none())
                    // The line takes only its own width, so a "target" tag sits right after it.
                    .child(
                        div()
                            .flex_initial()
                            .min_w(px(0.))
                            .text_size(px(12.))
                            .text_color(rgb(theme::text()))
                            .child(game_lines(&item.lines_of(m), pt).join(" / ")),
                    )
                    .when(is_target(i), |d| d.child(chip(tr!("target"), theme::gold()).flex_none())),
            );
        }
    }
    out
}

/// An Architect's Orb's odds on a corrupted item: destroyed or corrupted again, half and half.
fn architect_odds(item: &CraftItem, targets: &BTreeSet<usize>) -> Div {
    let name = game_name(&Action::Architect.item_name(item.kind()));
    let (have, _) = item.targets_met(targets);
    div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(
            div()
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(theme::gold()))
                .child(tr!("{}: {} destroyed, {} corrupted again", name, chance_text(0.5), chance_text(0.5))),
        )
        // Destroyed takes every target with it.
        .when(have > 0, |d| {
            d.child(small(tr!("{} to lose every target with the item", chance_text(0.5)), theme::warn()))
        })
        .child(small(
            tr!(
                "Corrupted again: one more corruption enchantment, of another kind than the item's. Half and half is a community estimate: the game doesn't publish the odds."
            ),
            theme::muted(),
        ))
}

/// Hinekora's Lock in the odds panel: one line pointing to the result on the card (shown there, once).
fn foreseen_lead(item: &CraftItem, action: &Action) -> Div {
    let name = game_name(&action.item_name(item.kind()));
    small(
        tr!(
            "{}: the card shows what {} does. The odds below are for when the Lock is used up.",
            game_name("Hinekora's Lock"),
            name
        ),
        theme::accent(),
    )
}

/// Hinekora's Lock on the card: what the currency picked changes (the modifiers it takes off struck through, the
/// new ones in green), shown once; the modifiers it keeps are the card's own rows under it.
fn craft_foreseen(
    item: &CraftItem,
    foreseen: Option<(Action, Result<craft::Outcome, &'static str>)>,
    targets: &BTreeSet<usize>,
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
        .border_color(rgb(theme::accent_dim()))
        .bg(rgba(theme::with_alpha(theme::accent(), 0.06)));
    let Some((action, out)) = foreseen else {
        return frame.child(small(
            tr!("{}: pick a currency to see its result before you use it.", game_name("Hinekora's Lock")),
            theme::muted(),
        ));
    };
    let name = game_name(&action.item_name(kind));
    let out = match out {
        Ok(o) => o.item,
        Err(why) => return frame.child(small(tr!("Foreseen with {}: {}", name, why), theme::warn())),
    };
    let (before, _) = item.targets_met(targets);
    let (after, wanted) = out.targets_met(targets);
    let target = (wanted > 0).then(|| {
        if after > before {
            (tr!("a new target").to_string(), theme::good())
        } else {
            (tr!("no new target").to_string(), theme::faint())
        }
    });
    let mut frame = frame.child(
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(small(tr!("Foreseen with {}:", name), theme::accent()))
            .children(target.map(|(t, c)| small(t, c))),
    );
    let order: Vec<usize> = (0..out.mods.len())
        .filter(|&i| out.mods[i].affix == PREFIX)
        .chain((0..out.mods.len()).filter(|&i| out.mods[i].affix == SUFFIX))
        .filter(|&i| !item.mods.contains(&out.mods[i]))
        .collect();
    let same = order.is_empty() && item.mods.iter().all(|m| out.mods.contains(m));
    // The modifiers it takes off, struck through, then the new ones.
    for m in item.mods.iter().filter(|m| !out.mods.contains(m)) {
        let lines = if m.unrevealed.is_some() {
            vec![tr!("Unrevealed desecrated modifier").to_string()]
        } else {
            game_lines(&item.lines_of(m), pt)
        };
        frame = frame.child(
            div()
                .flex()
                .gap(px(6.))
                .child(small("−", theme::danger()).w(px(8.)).flex_none())
                .child(small(affix_tag(m.affix), theme::faint()).w(px(12.)).flex_none())
                .child(
                    div().flex_1().text_size(px(12.)).text_color(rgb(theme::muted())).line_through().children(lines),
                ),
        );
    }
    for i in order {
        let m = &out.mods[i];
        let lines = if m.unrevealed.is_some() {
            vec![tr!("Unrevealed desecrated modifier").to_string()]
        } else {
            game_lines(&out.lines_of(m), pt)
        };
        frame = frame.child(
            div()
                .flex()
                .gap(px(6.))
                .child(small("+", theme::good()).w(px(8.)).flex_none())
                .child(small(affix_tag(m.affix), theme::faint()).w(px(12.)).flex_none())
                .child(div().flex_1().text_size(px(12.)).text_color(rgb(theme::good())).children(lines)),
        );
    }
    if same {
        frame = frame.child(small(tr!("The modifiers stay as they are."), theme::muted()));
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
