//! Main window: campaign guide and timer, rewards, run history, waystones and maps, regex searches, chat macros
//! and settings. Pages other than the campaign live in their own files.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, AppContext, ClickEvent, Context, Div, ElementId, Entity, FocusHandle, Focusable, FontWeight,
    InteractiveElement, IntoElement, KeyDownEvent, KeyUpEvent, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Window, WindowControlArea, div, px, rgb, rgba,
};
use pover_core::config::{ChatMacro, Config};
use pover_core::data::{CAMPAIGN_ACTS, MapModType, StepKind};
use pover_core::level::LevelState;
use pover_core::mod_regex::ModKind;
use pover_core::progress::{bonus_key, optional_key};
use pover_core::rewards::{bonuses_of, rewards_of};
use pover_core::search_share;
use pover_core::timer::{TimerStatus, format_seconds};
use pover_core::tr;

use crate::state::Pover;
use crate::theme;
use crate::ui::build::{BuildMenu, BuildView};
use crate::ui::builder::BuilderState;
use crate::ui::craft::CraftState;
use crate::ui::economy::EcoSort;
use crate::ui::hud::bonus_color;
use crate::ui::mod_regex::ModRegexState;
use crate::ui::text_input::{InputEvent, TextInput};
use crate::ui::widgets::{
    button, check_line, chip, highlighted, icon_choice, kind_tag, level_color, link, one_line, panel, primary_button,
    reward_chip, section_title, tip, title_target, toggle,
};
use crate::update::UpdateStatus;

/// The sidebar's width with its border, the same in every language: pages that size themselves to the window take it off.
pub(crate) const SIDEBAR_W: f32 = 173.;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Campaign,
    Rewards,
    Runs,
    Maps,
    Regex,
    /// The loot filter: imported, its tiers edited, saved for the game.
    Loot,
    /// Crafting simulator.
    Craft,
    /// The player's Path of Building build.
    Build,
    /// A build guide followed while levelling.
    Guide,
    Macros,
    Economy,
    /// Price checks done.
    History,
    Help,
    Settings,
}

impl Tab {
    /// The page's sidebar glyph (Segoe UI Symbol), also beside its name on the Help page.
    pub fn glyph(self) -> &'static str {
        match self {
            Tab::Campaign => "▦",
            Tab::Rewards => "◆",
            Tab::Runs => "◷",
            Tab::Maps => "◎",
            Tab::Regex => "✱",
            Tab::Loot => "▽",
            Tab::Craft => "⚒",
            Tab::Build => "⚔",
            Tab::Guide => "⚑",
            Tab::Macros => "⌨",
            Tab::Economy => "¤",
            Tab::History => "☰",
            Tab::Help => "?",
            Tab::Settings => "⚙",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapsTab {
    Profiles,
    Search,
    Runs,
}

/// Inline form of a profile bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileForm {
    New,
    Import,
    Rename,
}

/// Tab of the Regex page: the library of saved searches, then a builder for each kind of search.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum RegexView {
    Library,
    /// Item modifiers at vendors and in the stash, for many item types at once.
    Vendor,
    Waystones,
    Tablets,
    Relics,
    /// An item class, its bases, rarity and modifiers.
    Bases,
}

impl RegexView {
    pub const ALL: [RegexView; 6] = [
        RegexView::Library,
        RegexView::Vendor,
        RegexView::Waystones,
        RegexView::Tablets,
        RegexView::Relics,
        RegexView::Bases,
    ];

    pub fn label(self) -> &'static str {
        match self {
            RegexView::Library => tr!("Library"),
            RegexView::Vendor => tr!("Vendor"),
            RegexView::Waystones => tr!("Waystones"),
            RegexView::Tablets => tr!("Tablets"),
            RegexView::Relics => tr!("Relics"),
            RegexView::Bases => tr!("Item bases"),
        }
    }

    /// The icon on its tab.
    pub fn icon(self) -> Option<&'static str> {
        crate::ui::icons::icon(match self {
            RegexView::Library => "library",
            RegexView::Vendor => "vendor",
            RegexView::Waystones => "waystones",
            RegexView::Tablets => "tablets",
            RegexView::Relics => "relics",
            RegexView::Bases => "item-bases",
        })
    }

    /// The item base, tablet and relic builders' kind.
    pub fn mod_kind(self) -> Option<ModKind> {
        match self {
            RegexView::Tablets => Some(ModKind::Tablet),
            RegexView::Relics => Some(ModKind::Relic),
            RegexView::Bases => Some(ModKind::Base),
            _ => None,
        }
    }

    pub fn of_kind(kind: ModKind) -> Self {
        match kind {
            ModKind::Tablet => RegexView::Tablets,
            ModKind::Relic => RegexView::Relics,
            ModKind::Base => RegexView::Bases,
        }
    }
}

/// Which saved searches the library shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibFilter {
    All,
    Favorites,
    /// Copies of the ready-made searches.
    Ready,
    /// Those made in a builder (`Library`: typed by hand, imported or ready-made).
    Of(RegexView),
}

/// What the pages remember while the window lives (filters, open sections). Not saved.
pub(crate) struct Pages {
    /// Rewards: act chip (0 = all), status chip (0 all, 1 should have, 2 still to get), open rows, closed acts.
    pub rw_act: u32,
    pub rw_status: u8,
    /// Rewards page: the kind a summary card filters on (0 every kind, 1 passive points, 2 Spirit, 3 the rest).
    pub rw_kind: u8,
    pub rw_open: HashSet<usize>,
    pub rw_closed: HashSet<u32>,
    pub maps_tab: MapsTab,
    /// Add picker of a column: `Some(true)` = avoid, `Some(false)` = find.
    pub picker: Option<bool>,
    pub catalog_open: bool,
    pub catalog_kind: Option<MapModType>,
    pub catalog_legacy: bool,
    /// Open profile form: (risk column, form).
    pub profile_form: Option<(bool, ProfileForm)>,
    pub farm_template: usize,
    pub show_search: bool,
    pub atlas_pick: Option<String>,
    pub atlas_follow: bool,
    pub atlas_level: u32,
    pub regex_view: RegexView,
    pub lib_filter: LibFilter,
    /// Library: the search typed by hand that is open for editing.
    pub regex_edit: Option<String>,
    /// Waystone builder: the saved search opened there (Update replaces it).
    pub waystone_editing: Option<String>,
    pub builder: BuilderState,
    /// Item base, tablet and relic builders.
    pub mod_regex: ModRegexState,
    /// Library: the import box is open.
    pub regex_import: bool,
    /// Destructive button waiting for its second click.
    pub confirm: Option<String>,
    /// Economy: category chip (a poe.ninja type, or favorites), picked item, sort.
    pub eco_cat: String,
    pub eco_pick: Option<String>,
    pub eco_sort: EcoSort,
    /// Converter: what the typed amount is in ("divine", "exalted", "chaos" or a poe.ninja item id).
    pub eco_unit: String,
    /// Price checks page: rows showing their searched lines.
    pub history_open: HashSet<i64>,
    /// History's quick filter: 0 every check, 1 items, 2 bulk, 3 with a price.
    pub history_kind: u8,
    /// History sorted by value (else newest first).
    pub history_by_value: bool,
    pub craft: CraftState,
    /// Build page: the menu open in its toolbar, and the one closed last (a click on its box then doesn't open
    /// it again).
    pub pob_menu: Option<BuildMenu>,
    pub pob_menu_closed: Option<(BuildMenu, std::time::Instant)>,
    /// The build menu lists the account's characters.
    pub pob_characters: bool,
    /// What the workspace beside the stats shows.
    pub pob_view: BuildView,
    /// The item clicked in the inventory (its PoB slot): its card is open.
    pub pob_item: Option<String>,
    /// The item changed by hand (Equipment's Change by hand).
    pub pob_hand: crate::ui::build_hand::BuildHand,
    /// What the stats show as a change: an upgrade found (its listing id), or a slot of the item compared.
    pub pob_preview: Option<String>,
    /// The mods the upgrade search asked for are listed.
    pub pob_up_mods: bool,
    /// The slot whose every change is listed.
    pub pob_changes: Option<String>,
    /// Every support that could go in the socket picked is listed, not only the best.
    pub pob_skill_all: bool,
    /// Saving the changes in the build waits for "Save anyway" (Path of Building may have the build open), or is
    /// under way.
    pub pob_save_confirm: bool,
    pub pob_saving: bool,
    /// The Passive tree tab's view: where it looks and how close, the passive searched.
    pub pob_tree: crate::ui::build_tree::TreeView,
    /// The Build page's scroll: the passive tree goes along with it, but keeps its place when the page above it
    /// changes.
    pub pob_scroll: gpui::ScrollHandle,
    /// Settings: the hotkey being recorded (its row), with the modifiers held so far.
    pub hk_recording: Option<(&'static str, gpui::Modifiers)>,
    /// Loot filter: the tier list shown, the base picked to move (its list, the base, its tier), the tier whose
    /// look is being changed, the list of filters to import is open, the list of edits is open.
    pub loot_list: Option<String>,
    /// The tier lists' scroll, and the list it was last brought into view for.
    pub loot_scroll: gpui::ScrollHandle,
    /// The skill menu's list, and whether it still has to bring the main skill into view (once per opening).
    pub pob_skill_scroll: gpui::ScrollHandle,
    pub pob_skill_scroll_due: bool,
    pub loot_scrolled: Option<String>,
    /// The Settings page's scroll, moved by its index.
    pub settings_scroll: gpui::ScrollHandle,
    /// Help page scroll (the bench shows its end: the pages and the links).
    pub help_scroll: gpui::ScrollHandle,
    /// The Campaign step list's scroll, and the step it was last brought into view for: the current step is in view
    /// when the page opens and when the guide moves on, even far down an act.
    pub steps_scroll: gpui::ScrollHandle,
    pub steps_scrolled: Option<String>,
    /// Macros: the last one deleted and its place, for Undo.
    pub mc_undo: Option<(usize, ChatMacro)>,
    /// Settings: the index entry last picked (drawn as the current one).
    pub settings_section: Option<usize>,
    /// The build menu's scroll, moved down to the characters when they open or arrive (what it was moved for).
    pub pob_menu_scroll: gpui::ScrollHandle,
    pub pob_menu_scrolled: Option<(bool, usize, bool)>,
    /// The Build page's setup box got the folder set in the settings.
    pub pob_dir_filled: bool,
    pub loot_pick: Option<(String, String, String)>,
    pub loot_look: Option<String>,
    pub loot_import: bool,
    pub loot_edits: bool,
    pub guide: crate::ui::guide::GuidePage,
}

impl Default for Pages {
    fn default() -> Self {
        Self {
            rw_act: 0,
            rw_status: 0,
            rw_kind: 0,
            rw_open: HashSet::new(),
            rw_closed: HashSet::new(),
            maps_tab: MapsTab::Profiles,
            picker: None,
            // Closed: the profile cards come first, the full list on demand.
            catalog_open: false,
            catalog_kind: None,
            catalog_legacy: false,
            profile_form: None,
            farm_template: 0,
            show_search: true,
            atlas_pick: None,
            atlas_follow: true,
            atlas_level: 0,
            regex_view: RegexView::Library,
            lib_filter: LibFilter::All,
            regex_edit: None,
            waystone_editing: None,
            builder: BuilderState::default(),
            mod_regex: ModRegexState::default(),
            regex_import: false,
            confirm: None,
            eco_cat: "Currency".into(),
            eco_pick: None,
            eco_sort: EcoSort::Value,
            eco_unit: "divine".into(),
            history_open: HashSet::new(),
            history_kind: 0,
            history_by_value: false,
            craft: CraftState::default(),
            pob_menu: None,
            pob_menu_closed: None,
            pob_characters: false,
            pob_view: BuildView::Equipment,
            pob_item: None,
            pob_hand: Default::default(),
            pob_preview: None,
            pob_up_mods: false,
            pob_changes: None,
            pob_skill_all: false,
            pob_save_confirm: false,
            pob_saving: false,
            pob_tree: Default::default(),
            pob_scroll: Default::default(),
            loot_scroll: Default::default(),
            pob_skill_scroll: Default::default(),
            pob_skill_scroll_due: false,
            settings_scroll: Default::default(),
            help_scroll: Default::default(),
            steps_scroll: Default::default(),
            steps_scrolled: None,
            mc_undo: None,
            settings_section: None,
            loot_scrolled: None,
            pob_menu_scroll: Default::default(),
            pob_menu_scrolled: None,
            pob_dir_filled: false,
            hk_recording: None,
            loot_list: None,
            loot_pick: None,
            loot_look: None,
            loot_import: false,
            loot_edits: false,
            guide: Default::default(),
        }
    }
}

pub struct MainWindow {
    pub(crate) state: Entity<Pover>,
    pub(crate) focus: FocusHandle,
    /// Settings: the box of the hotkey being recorded has it, so the keys pressed go there.
    pub(crate) key_focus: FocusHandle,
    pub(crate) tab: Tab,
    /// Act shown in the step list; `None` follows the current step.
    pub(crate) act_filter: Option<u32>,
    inputs: HashMap<String, Entity<TextInput>>,
    /// Placeholder each input was last asked for, so a language switch reaches the inputs already made.
    hints: HashMap<String, String>,
    pub(crate) show_log_candidates: bool,
    pub(crate) pages: Pages,
    /// Short message at the bottom (copied, saved...), with its color.
    toast: Option<(SharedString, u32)>,
    toast_gen: u64,
    _observe: Subscription,
    _key_blur: Subscription,
    _resized: Subscription,
}

/// Writes an input's text into the state.
pub(crate) type Apply = Box<dyn Fn(&mut Pover, &str) + 'static>;

/// The window's size when not maximized, in logical pixels.
fn window_size(window: &Window) -> (u32, u32) {
    let size = window.window_bounds().get_bounds().size;
    (f32::from(size.width).round() as u32, f32::from(size.height).round() as u32)
}

impl MainWindow {
    /// `opened`: the size the window was asked to open at (logical pixels).
    pub fn new(state: Entity<Pover>, opened: (u32, u32), window: &mut Window, cx: &mut Context<Self>) -> Self {
        let observe = cx.observe(&state, |_, _, cx| cx.notify());
        let focus = cx.focus_handle();
        window.focus(&focus);
        let key_focus = cx.focus_handle();
        // A click anywhere else stops recording a hotkey.
        let key_blur = cx.on_blur(&key_focus, window, |this, _, cx| {
            if this.pages.hk_recording.take().is_some() {
                cx.notify();
            }
        });
        // The size the player leaves the window at is the one it opens at next time. While maximized GPUI gives
        // the size it restores to, and nothing comes while minimized; moving alone keeps the size. Counted from
        // the size asked for: a window opened hidden has a stand-in size until it is first shown.
        let mut last = opened;
        let resized = cx.observe_window_bounds(window, move |this, window, cx| {
            let (w, h) = window_size(window);
            if (w, h) == last {
                return;
            }
            last = (w, h);
            let (min_w, min_h) = crate::app::MAIN_MIN;
            if (w as f32) < min_w || (h as f32) < min_h {
                return;
            }
            this.state.update(cx, |s, _| {
                // Bench captures size the window themselves.
                if !s.demo && s.config.window.size != Some((w, h)) {
                    s.config.window.size = Some((w, h));
                    s.mark_config_dirty();
                }
            });
        });
        Self {
            state,
            focus,
            key_focus,
            tab: Tab::Campaign,
            act_filter: None,
            inputs: HashMap::new(),
            hints: HashMap::new(),
            show_log_candidates: false,
            pages: Pages::default(),
            toast: None,
            toast_gen: 0,
            _observe: observe,
            _key_blur: key_blur,
            _resized: resized,
        }
    }

    /// A text input for a page filter (search boxes, forms): its text stays in the window, nothing is saved.
    pub(crate) fn search_input(&mut self, key: &str, placeholder: &str, cx: &mut Context<Self>) -> Entity<TextInput> {
        let key = format!("q:{key}");
        if let Some(input) = self.kept_input(&key, placeholder, cx) {
            return input;
        }
        self.hints.insert(key.clone(), placeholder.to_string());
        let input = cx.new(|cx| TextInput::new(cx, SharedString::from(placeholder.to_string()), ""));
        let name = key.trim_start_matches("q:").to_string();
        cx.subscribe(&input, move |this, _, event: &InputEvent, cx| match event {
            InputEvent::Changed => cx.notify(),
            InputEvent::Submit => {
                this.craft_search_submitted(&name, cx);
                this.guide_search_submitted(&name, cx);
            }
        })
        .detach();
        self.inputs.insert(key, input.clone());
        input
    }

    /// Text of a [`Self::search_input`].
    pub(crate) fn query(&self, key: &str, cx: &App) -> String {
        self.inputs.get(&format!("q:{key}")).map(|i| i.read(cx).text().to_string()).unwrap_or_default()
    }

    pub(crate) fn set_query(&mut self, key: &str, text: &str, cx: &mut Context<Self>) {
        self.set_input_text(&format!("q:{key}"), text, cx);
    }

    /// The input already made for `key`, with `placeholder` when it was asked for another one before (the text
    /// of a placeholder changes with the language).
    fn kept_input(&mut self, key: &str, placeholder: &str, cx: &mut Context<Self>) -> Option<Entity<TextInput>> {
        let input = self.inputs.get(key)?.clone();
        if let Some(hint) = self.hints.get_mut(key)
            && hint != placeholder
        {
            *hint = placeholder.to_string();
            input.update(cx, |i, cx| i.set_placeholder(placeholder.to_string(), cx));
        }
        Some(input)
    }

    /// Forgets inputs bound to values that just changed underneath them (a profile switch).
    pub(crate) fn drop_inputs(&mut self, prefix: &str) {
        self.inputs.retain(|k, _| !k.starts_with(prefix));
        self.hints.retain(|k, _| !k.starts_with(prefix));
    }

    /// Shows a short message for a moment.
    pub(crate) fn toast(&mut self, text: impl Into<SharedString>, color: u32, cx: &mut Context<Self>) {
        self.toast_gen += 1;
        let generation = self.toast_gen;
        self.toast = Some((text.into(), color));
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(2600)).await;
            let _ = this.update(cx, |this, cx| {
                if this.toast_gen == generation {
                    this.toast = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Copies a search for the game and says how to use it.
    pub(crate) fn copy_search(&mut self, text: String, cx: &mut Context<Self>) {
        self.state.update(cx, |s, _| s.copy_text(text));
        self.toast(tr!("Copied! In game: Ctrl+F then Ctrl+V."), theme::good(), cx);
    }

    /// Two-click guard for destructive buttons: the first click arms `key`, the second returns true.
    pub(crate) fn confirmed(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        cx.notify();
        if self.pages.confirm.as_deref() == Some(key) {
            self.pages.confirm = None;
            true
        } else {
            self.pages.confirm = Some(key.to_string());
            false
        }
    }

    pub(crate) fn armed(&self, key: &str) -> bool {
        self.pages.confirm.as_deref() == Some(key)
    }

    pub(crate) fn go_to_step(&mut self, id: &str, cx: &mut Context<Self>) {
        self.state.update(cx, |s, cx| s.guide_go_to(id, cx));
        self.act_filter = None;
        self.tab = Tab::Campaign;
        cx.notify();
    }

    /// A text input bound to a value: created once per key, then kept. Edits go through `apply`.
    pub(crate) fn input(
        &mut self,
        key: impl Into<String>,
        placeholder: &str,
        initial: &str,
        apply: Apply,
        cx: &mut Context<Self>,
    ) -> Entity<TextInput> {
        let key = key.into();
        if let Some(input) = self.kept_input(&key, placeholder, cx) {
            return input;
        }
        self.hints.insert(key.clone(), placeholder.to_string());
        let placeholder = SharedString::from(placeholder.to_string());
        let initial = SharedString::from(initial.to_string());
        let input = cx.new(|cx| TextInput::new(cx, placeholder, initial));
        let state = self.state.clone();
        cx.subscribe(&input, move |_, input, event: &InputEvent, cx| {
            if let InputEvent::Changed = event {
                let text = input.read(cx).text().to_string();
                state.update(cx, |s, cx| {
                    apply(s, &text);
                    s.config_changed(cx);
                });
            }
        })
        .detach();
        self.inputs.insert(key, input.clone());
        input
    }

    /// Switches page (debug demo): "regex", "library", "rewards", "runs", "maps", "maps-search", "maps-runs"...
    #[cfg(debug_assertions)]
    pub fn demo_page(&mut self, page: &str, cx: &mut Context<Self>) {
        self.tab = match page {
            "rewards" => Tab::Rewards,
            "runs" | "runs-history" => Tab::Runs,
            "maps" | "maps-search" | "maps-runs" | "maps-catalog" => Tab::Maps,
            "regex"
            | "regex-import"
            | "library"
            | "builder"
            | "builder-joined"
            | "builder-traps"
            | "builder-edit"
            | "regex-built"
            | "builder-bases"
            | "builder-tablets"
            | "builder-presets"
            | "builder-relics"
            | "builder-waystones"
            | "builder-edit-tablets"
            | "builder-edit-waystones" => Tab::Regex,
            "macros" => Tab::Macros,
            "loot" | "loot-imported" | "loot-pick" | "loot-look" | "loot-edits" => Tab::Loot,
            "economy" => Tab::Economy,
            "history" | "history-open" => Tab::History,
            "craft" | "craft-reveal" | "craft-bone" | "craft-lock" | "craft-vaal" | "craft-temple" | "craft-forge"
            | "craft-empty" | "craft-type" | "craft-base" | "craft-base-search" => Tab::Craft,
            "craft-edit" | "craft-sockets" | "craft-runes" | "craft-try" | "craft-breach" | "craft-breach-full" => {
                Tab::Craft
            }
            "help" | "help-end" => Tab::Help,
            "settings" | "settings-hud" | "settings-price" => Tab::Settings,
            "build"
            | "build-compare"
            | "build-missing"
            | "build-upgrades"
            | "build-upgrades-weapon"
            | "build-upgrades-search"
            | "build-upgrades-open"
            | "build-characters"
            | "build-menu"
            | "build-skill"
            | "build-item"
            | "build-hand"
            | "build-hand-edit"
            | "build-skills"
            | "build-skills-pick"
            | "build-skills-try"
            | "build-skills-edited"
            | "build-tree"
            | "build-tree-hover"
            | "build-tree-plan"
            | "build-update-character" => Tab::Build,
            "guide" | "guide-empty" | "guide-menu" | "guide-notes" | "guide-unique" | "guide-open" | "guide-new" => {
                Tab::Guide
            }
            _ => Tab::Campaign,
        };
        if self.tab == Tab::Economy {
            self.state.update(cx, |s, cx| s.economy_open(cx));
        }
        // The lower sections of Settings, as its index scrolls to them.
        match page {
            // After the page's first layout: the scroll needs its own place on screen to aim right.
            "help-end" => {
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(std::time::Duration::from_millis(400)).await;
                    let _ = this.update(cx, |this, cx| {
                        this.pages.help_scroll.scroll_to_bottom();
                        cx.notify();
                    });
                })
                .detach();
            }
            "settings-hud" | "settings-price" => {
                use crate::ui::settings::section;
                let k = if page == "settings-hud" { section::HUD } else { section::PRICE };
                self.pages.settings_section = Some(k);
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(std::time::Duration::from_millis(400)).await;
                    let _ = this.update(cx, |this, cx| {
                        this.pages.settings_scroll.scroll_to_top_of_item(k);
                        cx.notify();
                    });
                })
                .detach();
            }
            _ => {}
        }
        // Three finished runs (the second the record) and one paused in Act 3, its guide 6 steps into Act 3.
        if page == "runs-history" {
            self.state.update(cx, |s, cx| {
                use pover_core::timer::TimerRun;
                let day = 86_400_000u64;
                let now = 1_797_500_000_000u64;
                let run = |n: u64, acts: [f64; 6], finished: bool| TimerRun {
                    id: format!("bench-{n}"),
                    started_at: now - n * day,
                    acts: acts.to_vec(),
                    finished,
                    character: Some("BenchRanger".into()),
                    last_act: finished.then_some(6),
                };
                s.timer.state.history = vec![
                    run(2, [1490., 1985., 1620., 2105., 1760., 1210.], true),
                    run(5, [1405., 1890., 1575., 2010., 1690., 1150.], true),
                    run(9, [1630., 2210., 1800., 2340., 1955., 1395.], true),
                ];
                s.timer.state.run = Some(run(0, [1380., 1935., 640., 0., 0., 0.], false));
                s.timer.state.current_act = 3;
                s.timer.state.manual_pause = true;
                if let Some(id) = s.data.steps.iter().filter(|st| st.act == 3).nth(6).map(|st| st.id.clone()) {
                    s.guide_go_to(&id, cx);
                }
                cx.notify();
            });
        }
        if self.tab == Tab::Build {
            self.build_demo(page, cx);
        }
        if self.tab == Tab::Loot {
            self.loot_demo(page, cx);
        }
        if self.tab == Tab::Guide {
            self.guide_demo(page, cx);
        }
        if matches!(
            page,
            "craft"
                | "craft-reveal"
                | "craft-bone"
                | "craft-lock"
                | "craft-vaal"
                | "craft-temple"
                | "craft-forge"
                | "craft-type"
                | "craft-base"
                | "craft-base-search"
                | "craft-edit"
                | "craft-sockets"
                | "craft-runes"
                | "craft-try"
                | "craft-breach"
                | "craft-breach-full"
        ) {
            self.craft_demo(page, cx);
        }
        if page == "history-open"
            && let Some(r) = self.state.read(cx).price_log.get(2)
        {
            self.pages.history_open.insert(r.id);
        }
        self.pages.regex_view = match page {
            "builder" | "builder-joined" | "builder-traps" | "builder-edit" => RegexView::Vendor,
            "builder-bases" => RegexView::Bases,
            "builder-tablets" | "builder-presets" => RegexView::Tablets,
            "builder-relics" => RegexView::Relics,
            "builder-waystones" => RegexView::Waystones,
            _ => RegexView::Library,
        };
        self.pages.regex_import = page == "regex-import";
        let kind = match page {
            "builder-bases" => Some(pover_core::mod_regex::ModKind::Base),
            "builder-tablets" => Some(pover_core::mod_regex::ModKind::Tablet),
            "builder-relics" => Some(pover_core::mod_regex::ModKind::Relic),
            _ => None,
        };
        if matches!(page, "builder-presets" | "builder-tablets") {
            // Set for the whole demo later: the sample tablet prices, not the site's.
            self.state.update(cx, |s, _| s.demo = true);
        }
        if page == "builder-presets" {
            self.mr_preset(&pover_core::mod_regex::TABLET_PRESETS[1], cx);
        } else if let Some(kind) = kind {
            self.mod_regex_demo(kind, cx);
        } else if page.starts_with("builder") && !page.starts_with("builder-edit-") {
            self.builder_demo(page == "builder-joined", cx);
        }
        // A tablet and a waystone search saved, then listed ("regex-built") or opened again with Edit.
        if matches!(page, "regex-built" | "builder-edit-tablets" | "builder-edit-waystones") {
            self.mod_regex_demo(pover_core::mod_regex::ModKind::Tablet, cx);
            self.mr_save(pover_core::mod_regex::ModKind::Tablet, false, cx);
            self.waystone_save(false, cx);
            let saved = &self.state.read(cx).config.regex.saved;
            let id = |i: usize| saved.get(i).map(|s| s.id.clone()).unwrap_or_default();
            let (waystone, tablet) = (id(0), id(1));
            match page {
                "builder-edit-tablets" => self.builder_open(&tablet, cx),
                "builder-edit-waystones" => self.builder_open(&waystone, cx),
                _ => {}
            }
        }
        // A search saved from the builder, listed in the library ("regex-built") or opened again ("builder-edit").
        if page == "builder-edit" || page == "regex-built" {
            self.builder_demo(true, cx);
            self.set_query("builder-name", "Boots and rings", cx);
            self.builder_save(false, cx);
            self.pages.builder = Default::default();
            for key in ["bld-ilvl", "bld-req", "builder-name"] {
                self.set_query(key, "", cx);
            }
            if page == "builder-edit" {
                let id = self.state.read(cx).config.regex.saved[0].id.clone();
                self.builder_open(&id, cx);
            } else {
                self.pages.regex_view = RegexView::Library;
            }
        }
        if page == "builder-traps" {
            let b = &mut self.pages.builder;
            b.toggle_type("traps");
            b.toggle_mod("traps", "+# to Level of all Trap Skills");
            b.toggle_mod("traps", "+# to Trap Limit");
        }
        self.pages.catalog_open = page == "maps-catalog";
        self.pages.maps_tab = match page {
            "maps-search" => MapsTab::Search,
            "maps-runs" => MapsTab::Runs,
            _ => MapsTab::Profiles,
        };
        cx.notify();
    }

    pub(crate) fn set_input_text(&mut self, key: &str, text: &str, cx: &mut Context<Self>) {
        if let Some(input) = self.inputs.get(key) {
            input.update(cx, |i, cx| i.set_text(text.to_string(), cx));
        }
    }

    /// ESC closes the window, but only a press that started here, and only once it is released. A key binding
    /// would also fire for the repeats of the ESC still held to open the window, which closed it right away;
    /// closing on release also keeps the rest of the press away from the game.
    fn on_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // ESC closes the crafting page's menu first.
        if ev.keystroke.key == "escape" && self.tab == Tab::Craft && self.pages.craft.menu.is_some() {
            self.craft_close_menu(window, cx);
            return;
        }
        if ev.keystroke.key == "escape" && !ev.keystroke.modifiers.modified() && !ev.is_held {
            self.state.update(cx, |s, _| s.windows.esc_armed = true);
        }
        // Crafting: Ctrl+Z undoes a step, Ctrl+Y (or Ctrl+Shift+Z) takes it again; not while typing.
        let m = &ev.keystroke.modifiers;
        if self.tab == Tab::Craft && m.control && !m.alt && self.focus.is_focused(window) {
            match (ev.keystroke.key.as_str(), m.shift) {
                ("z", false) => self.craft_undo(cx),
                ("y", false) | ("z", true) => self.craft_redo(cx),
                _ => {}
            }
        }
    }

    fn on_key_up(&mut self, ev: &KeyUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if ev.keystroke.key == "escape" {
            self.state.update(cx, |s, cx| {
                if std::mem::take(&mut s.windows.esc_armed) {
                    s.hide_main(true, cx);
                }
            });
        }
    }
}

impl Focusable for MainWindow {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// Click handler that flips a boolean setting.
pub(crate) fn flip(
    state: &Entity<Pover>,
    field: fn(&mut Config) -> &mut bool,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let state = state.clone();
    move |_, _, cx| {
        state.update(cx, |s, cx| {
            let v = field(&mut s.config);
            *v = !*v;
            s.config_changed(cx);
        })
    }
}

impl Render for MainWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.pages.craft.refocus) {
            window.focus(&self.focus);
        }
        let page: AnyElement = match self.tab {
            Tab::Campaign => self.campaign(cx).into_any_element(),
            Tab::Rewards => self.rewards_page(cx).into_any_element(),
            Tab::Runs => self.runs_page(cx).into_any_element(),
            Tab::Maps => self.maps_page(cx).into_any_element(),
            Tab::Regex => self.regex_page(cx).into_any_element(),
            Tab::Loot => self.loot_page(cx).into_any_element(),
            Tab::Craft => self.craft_page(cx).into_any_element(),
            Tab::Build => self.build_page(window, cx).into_any_element(),
            Tab::Guide => self.guide_page(window, cx).into_any_element(),
            Tab::Macros => self.macros_page(cx).into_any_element(),
            Tab::Economy => self.economy_page(cx).into_any_element(),
            Tab::History => self.history_page(cx).into_any_element(),
            Tab::Help => self.help_page(cx).into_any_element(),
            Tab::Settings => self.settings_page(window, cx).into_any_element(),
        };
        let s = self.state.read(cx);
        let trade_on = s.config.trade.enabled;
        let nav = |tab: Tab, _glyph: &'static str, label: &'static str, cx: &mut Context<Self>| {
            let on = self.tab == tab;
            let glyph = tab.glyph();
            div()
                .id(("nav", tab as usize))
                .h(px(28.))
                .px(px(8.))
                .flex()
                .items_center()
                .gap(px(8.))
                .rounded(px(4.))
                .cursor_pointer()
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(if on { theme::text() } else { theme::muted() }))
                .when(on, |d| {
                    d.bg(rgba(theme::with_alpha(theme::accent(), 0.12))).border_l_2().border_color(rgb(theme::accent()))
                })
                .hover(|d| d.text_color(rgb(theme::text())))
                .child(
                    div()
                        .w(px(14.))
                        .flex()
                        .justify_center()
                        .font_family(theme::FONT_SYMBOL)
                        .text_color(rgb(if on { theme::accent() } else { theme::faint() }))
                        .child(glyph),
                )
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.tab = tab;
                    this.pages.confirm = None;
                    this.pages.picker = None;
                    if tab == Tab::Economy {
                        this.state.update(cx, |s, cx| s.economy_open(cx));
                    }
                    if tab == Tab::Regex && this.pages.regex_view == RegexView::Tablets {
                        this.state.update(cx, |s, cx| s.ensure_tablet_prices(cx));
                    }
                    if tab == Tab::Build {
                        this.state.update(cx, |s, cx| s.pob_open(cx));
                    }
                    if tab == Tab::Loot {
                        this.state.update(cx, |s, cx| s.loot_open(cx));
                    }
                    cx.notify();
                }))
        };

        let (log_text, log_color) = match (&s.log_file, &s.log_error) {
            (_, Some(err)) => (err.clone(), theme::danger()),
            (Some(_), None) => (tr!("Client.txt · Following your game").to_string(), theme::good()),
            (None, None) => (tr!("Looking for Client.txt…").to_string(), theme::warn()),
        };
        let (game_text, game_color) = if s.game.elevated {
            (tr!("Game runs as administrator: run Pover as administrator too"), theme::danger())
        } else if s.game.raw_focused || s.game.focused {
            (tr!("Game focused"), theme::good())
        } else if s.game.missing(s.started) {
            (tr!("Game not found"), theme::warn())
        } else {
            (tr!("Game in background"), theme::muted())
        };

        // A newer Pover: one click downloads it and restarts.
        let update = s.update.release.as_ref().map(|r| r.version).and_then(|v| match &s.update.status {
            UpdateStatus::Available => Some((tr!("Update to {}", v), theme::accent(), true)),
            UpdateStatus::InstallFailed(_) => Some((tr!("Update to {} failed · Retry", v), theme::danger(), true)),
            UpdateStatus::Installing => Some((tr!("Updating to {}…", v), theme::faint(), false)),
            _ => None,
        });
        let update = update.map(|(label, color, active)| {
            let st = self.state.clone();
            div()
                .id("update")
                .flex_none()
                .h_full()
                .px(px(6.))
                .flex()
                .items_center()
                .child(
                    div()
                        .h(px(20.))
                        .px(px(8.))
                        .flex()
                        .items_center()
                        .rounded(px(3.))
                        .border_1()
                        .border_color(rgb(color))
                        .bg(rgba(theme::with_alpha(color, 0.14)))
                        .text_size(px(11.))
                        .text_color(rgb(if active { theme::text() } else { theme::faint() }))
                        .child(label),
                )
                .when(active, |d| {
                    d.cursor_pointer().on_click(move |_, _, cx| st.update(cx, |s, cx| s.install_update(cx)))
                })
        });
        let state = self.state.clone();
        let titlebar = div()
            .h(px(32.))
            .flex_none()
            .flex()
            .items_center()
            .border_b_1()
            .border_color(rgb(theme::border()))
            .bg(rgb(theme::side()))
            .child(
                div()
                    .id("drag")
                    .flex_1()
                    .h_full()
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .window_control_area(WindowControlArea::Drag)
                    .child(
                        div()
                            .size(px(16.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(3.))
                            .bg(rgb(theme::accent()))
                            .text_color(rgb(theme::accent_ink()))
                            .font_family(theme::FONT_MONO)
                            .text_size(px(10.))
                            .font_weight(FontWeight::BOLD)
                            .child("P"),
                    )
                    .child(div().text_size(px(13.)).font_weight(FontWeight::BOLD).child("POVER"))
                    .child(
                        div()
                            .font_family(theme::FONT_MONO)
                            .text_size(px(11.))
                            .text_color(rgb(theme::faint()))
                            .child(concat!("v", env!("CARGO_PKG_VERSION"))),
                    ),
            )
            .children(update)
            .child(
                div()
                    .id("min")
                    .w(px(44.))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .font_family(theme::FONT_CAPTION)
                    .text_size(px(10.))
                    .text_color(rgb(theme::muted()))
                    .hover(|d| d.bg(rgb(theme::panel_hi())).text_color(rgb(theme::text())))
                    .child("\u{E921}")
                    .on_click(|_, window, _| window.minimize_window()),
            )
            .child(
                div()
                    .id("close")
                    .w(px(44.))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .font_family(theme::FONT_CAPTION)
                    .text_size(px(10.))
                    .text_color(rgb(theme::muted()))
                    .hover(|d| d.bg(rgb(0xc42b1c)).text_color(rgb(0xffffff)))
                    .child("\u{E8BB}")
                    .on_click(move |_, _, cx| state.update(cx, |s, cx| s.hide_main(true, cx))),
            );

        // One width in every language (the longest label, Portuguese "Checagens de preço", fits): the pages don't
        // move when the language changes.
        let sidebar = div()
            .w(px(SIDEBAR_W - 1.))
            .flex_none()
            .p(px(6.))
            .flex()
            .flex_col()
            .gap(px(2.))
            .bg(rgb(theme::side()))
            .border_r_1()
            .border_color(rgb(theme::border()))
            .child(nav(Tab::Campaign, "▦", tr!("Campaign"), cx))
            .child(nav(Tab::Rewards, "◆", tr!("Rewards"), cx))
            .child(nav(Tab::Runs, "◷", tr!("Runs"), cx))
            .child(nav(Tab::Maps, "◎", tr!("Maps"), cx))
            .child(nav(Tab::Regex, "✱", "Regex", cx))
            .child(nav(Tab::Loot, "▽", tr!("Loot filter"), cx))
            .child(nav(Tab::Craft, "⚒", tr!("Crafting"), cx))
            .child(nav(Tab::Build, "⚔", tr!("Build"), cx))
            .child(nav(Tab::Guide, "⚑", tr!("Guide"), cx))
            .child(nav(Tab::Macros, "⌨", "Macros", cx))
            .when(trade_on, |d| {
                d.child(nav(Tab::Economy, "¤", tr!("Economy"), cx)).child(nav(
                    Tab::History,
                    "☰",
                    tr!("Price checks"),
                    cx,
                ))
            })
            .child(div().flex_1())
            .child(nav(Tab::Help, "?", tr!("Help"), cx))
            .child(nav(Tab::Settings, "⚙", tr!("Settings"), cx));

        let s = self.state.read(cx);
        let status = div()
            .h(px(24.))
            .flex_none()
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(8.))
            .border_t_1()
            .border_color(rgb(theme::border()))
            .bg(rgb(theme::side()))
            .font_family(theme::FONT_MONO)
            .text_size(px(11.))
            .child(div().size(px(6.)).rounded_full().bg(rgb(log_color)))
            .child(div().flex_1().overflow_hidden().text_color(rgb(theme::muted())).child(log_text))
            .when(!s.hotkey_conflicts.is_empty(), |d| {
                d.child(
                    div().text_color(rgb(theme::warn())).child(tr!("Hotkey taken: {}", s.hotkey_conflicts.join(", "))),
                )
            })
            .child(div().text_color(rgb(game_color)).child(format!("◈ {game_text}")));

        div()
            .id("main")
            .key_context("MainWindow")
            .on_key_down(cx.listener(Self::on_key_down))
            .on_key_up(cx.listener(Self::on_key_up))
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(theme::bg()))
            .font_family(theme::FONT_UI)
            .text_color(rgb(theme::text()))
            .text_size(px(13.))
            .child(titlebar)
            // Focus is tracked below the title bar only: a focus click marks the mouse press as handled, and on the
            // title bar that stops Windows from moving the window.
            .child(div().track_focus(&self.focus).flex_1().min_h(px(0.)).flex().child(sidebar).child(
                div().flex_1().min_w(px(0.)).flex().relative().child(page).when_some(
                    self.toast.clone(),
                    |d, (text, color)| {
                        d.child(
                            div().absolute().bottom(px(12.)).left(px(0.)).right(px(0.)).flex().justify_center().child(
                                div()
                                    .px(px(12.))
                                    .py(px(6.))
                                    .rounded(px(5.))
                                    .border_1()
                                    .border_color(rgb(color))
                                    .bg(rgb(theme::panel_hi()))
                                    .text_size(px(12.))
                                    .text_color(rgb(color))
                                    .child(text),
                            ),
                        )
                    },
                ),
            ))
            .child(status)
    }
}

// -------------------------------------------------------------------- campaign

impl MainWindow {
    fn campaign(&mut self, cx: &mut Context<Self>) -> Div {
        let s = self.state.read(cx);
        let view = s.guide.view(s.data, &s.config.guide);
        let current_act = view.current.map(|st| st.act).unwrap_or(1);
        let act = self.act_filter.unwrap_or(current_act);
        // Every act, also those the guide has no steps for yet.
        let last_act = s.data.last_act();
        let with_steps: HashSet<u32> = view.steps.iter().map(|st| st.act).collect();
        let empty_acts: Vec<String> =
            (1..=last_act).filter(|a| !with_steps.contains(a)).map(|a| a.to_string()).collect();
        // Each act's town, as the game names it: the page's subtitle and the act tabs' tooltips.
        let town_of = |a: u32| -> Option<String> {
            s.data.areas.iter().find(|x| x.act == a && x.town).map(|x| s.data.area_name(&x.id).to_string())
        };
        let act_town = town_of(act);

        let acts = div()
            .flex()
            .items_center()
            .gap(px(4.))
            .child(section_title(tr!("Act")))
            .children((1..=last_act).map(|a| {
                let on = a == act;
                let empty = !with_steps.contains(&a);
                div()
                    .id(("act", a as usize))
                    .h(px(22.))
                    .min_w(px(28.))
                    .px(px(6.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(3.))
                    .border_1()
                    .border_color(rgb(if on { theme::accent() } else { theme::border() }))
                    .bg(rgb(if on { theme::accent() } else { theme::panel() }))
                    .text_color(rgb(if on {
                        theme::accent_ink()
                    } else if empty {
                        theme::faint()
                    } else {
                        theme::muted()
                    }))
                    .when(empty && !on, |d| d.border_dashed().bg(rgb(theme::bg())).opacity(0.55))
                    .font_family(theme::FONT_MONO)
                    .text_size(px(11.))
                    .font_weight(FontWeight::BOLD)
                    .cursor_pointer()
                    // "Act" then 1…6: the acts as the timer, Rewards and Runs write them.
                    .child(a.to_string())
                    .tooltip(tip({
                        let mut lines: Vec<SharedString> = vec![match town_of(a) {
                            Some(t) => tr!("Act {} · town: {}", a, t).into(),
                            None => tr!("Act {}", a).into(),
                        }];
                        if partial_act(a) {
                            lines.push(tr!("Partial guide: the main route only, in a few broad steps").into());
                        }
                        lines
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.act_filter = if a == current_act { None } else { Some(a) };
                        cx.notify();
                    }))
            }))
            .when(!empty_acts.is_empty(), |d| {
                d.child(
                    div()
                        .ml(px(4.))
                        .text_size(px(11.))
                        .text_color(rgb(theme::faint()))
                        .child(tr!("Act {}: no guide steps yet (the timer still times them)", empty_acts.join(", "))),
                )
            });

        let in_act: Vec<(usize, &pover_core::data::Step)> =
            view.steps.iter().enumerate().filter(|(_, st)| st.act == act).map(|(i, st)| (i, *st)).collect();
        let done_in_act = in_act.iter().filter(|(i, _)| *i < view.index || view.finished).count();
        // The current step's row in this act's list (none when another act is shown), to bring it into view.
        let current_row = in_act
            .iter()
            .position(|(i, _)| *i == view.index && !view.finished)
            .map(|k| (format!("{act}:{}", in_act[k].1.id), k));
        // The count, then ‹ › to move the guide by hand (as the HUD's keys do).
        let (back_state, on_state) = (self.state.clone(), self.state.clone());
        let step_nav = |id: &'static str, glyph: &'static str, why: SharedString, on: Box<dyn Fn(&mut App)>| {
            div()
                .id(id)
                .size(px(22.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(3.))
                .border_1()
                .border_color(rgb(theme::border()))
                .bg(rgb(theme::panel()))
                .text_color(rgb(theme::text()))
                .text_size(px(13.))
                .cursor_pointer()
                .hover(|d| d.border_color(rgb(theme::border_hi())).bg(rgb(theme::raised())))
                .child(glyph)
                .tooltip(tip(vec![why]))
                .on_click(move |_, _, cx| on(cx))
        };
        // The act's steps as a short strip beside the counter: done, current, still to do.
        let ticks = div().w(px(150.)).flex_none().flex().gap(px(1.)).children(in_act.iter().map(|(i, _)| {
            let color = if *i == view.index && !view.finished {
                theme::accent()
            } else if *i < view.index || view.finished {
                theme::with_alpha(theme::good(), 0.6)
            } else {
                theme::with_alpha(theme::border_hi(), 1.0)
            };
            let color = if *i == view.index && !view.finished { theme::with_alpha(color, 1.0) } else { color };
            div().flex_1().h(px(4.)).rounded(px(1.)).bg(rgba(color))
        }));

        let counter = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(ticks)
            .child(div().font_family(theme::FONT_MONO).text_size(px(11.)).text_color(rgb(theme::muted())).child(
                match in_act.iter().position(|(i, _)| *i == view.index && !view.finished) {
                    Some(k) => tr!("Step {} of {} · {} done", k + 1, in_act.len(), done_in_act.min(in_act.len())),
                    None => tr!("{} of {} steps done", done_in_act.min(in_act.len()), in_act.len()),
                },
            ))
            .child(step_nav(
                "step-back",
                "‹",
                tr!("Previous step (or click any step to make it the current one)").into(),
                Box::new(move |cx| back_state.update(cx, |s, cx| s.guide_prev(cx))),
            ))
            .child(step_nav(
                "step-on",
                "›",
                tr!("Mark this step done and go to the next").into(),
                Box::new(move |cx| on_state.update(cx, |s, cx| s.guide_next(cx))),
            ));

        let rows = in_act.iter().map(|(i, st)| {
            let i = *i;
            let current = i == view.index && !view.finished;
            let done = i < view.index || view.finished;
            let id = st.id.clone();
            let state = self.state.clone();
            // The name only: a Portuguese title's article ("Derrote o Moleiro Inchado") stays out of the highlight.
            let range = title_target(&st.title, st.target.as_deref()).map(|r| {
                let part = &st.title[r.clone()];
                let skip = ["o ", "a ", "os ", "as ", "the ", "The "]
                    .iter()
                    .find(|a| part.starts_with(**a))
                    .map_or(0, |a| a.len());
                if skip < r.len() { r.start + skip..r.end } else { r }
            });
            let area = s.data.area_name(&st.area).to_string();
            // No area beside a title that already names it ("Cross the Grim Tangle", not "· The Grim Tangle").
            let area = {
                let bare = area.trim_start_matches("The ").trim_start_matches("O ").trim_start_matches("A ");
                if !bare.is_empty() && st.title.to_lowercase().contains(&bare.to_lowercase()) {
                    String::new()
                } else {
                    area
                }
            };
            // The accent marks bosses only: a place in a travel step's title stays in the title's own colour.
            let boss = st.kind == StepKind::Boss;
            let show_optionals = s.config.guide.show_optionals;
            let mut row = div()
                .id(("step", i))
                .flex_none()
                .overflow_hidden()
                .px(px(8.))
                .py(px(5.))
                .flex()
                .gap(px(8.))
                .rounded(px(4.))
                .cursor_pointer()
                // Every row has the bar's room, so the current one doesn't shift. Under the mouse a row gets a grey
                // bar in it (a click makes it the current step), not a fill that reads as a second current step.
                .border_l_2()
                .border_color(rgba(0))
                .when(!current, |d| d.hover(|d| d.border_color(rgb(theme::border_hi()))))
                .when(current, |d| {
                    d.bg(rgba(theme::with_alpha(theme::accent(), 0.10))).border_color(rgb(theme::accent()))
                })
                .on_click(move |_, _, cx| state.update(cx, |s, cx| s.guide_go_to(&id, cx)))
                .child(
                    div()
                        .w(px(22.))
                        .flex_none()
                        .font_family(theme::FONT_MONO)
                        .text_size(px(11.))
                        .text_color(rgb(if current {
                            theme::accent()
                        } else if done {
                            theme::good()
                        } else {
                            theme::faint()
                        }))
                        .child(if done { "✓".to_string() } else { format!("{}", i + 1) }),
                )
                // On the page's own colour: the current row's tint would turn the tag's grey.
                .child(
                    div()
                        .w(px(64.))
                        .flex_none()
                        .flex()
                        .items_start()
                        .child(div().rounded(px(3.)).bg(rgb(theme::bg())).child(kind_tag(&st.kind))),
                );
            let mut text = div().flex_1().min_w(px(0.)).flex().flex_col().gap(px(2.)).child(
                div()
                    .flex()
                    .gap(px(6.))
                    .items_baseline()
                    .child(
                        div()
                            .flex_none()
                            .max_w(px(420.))
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(if done { theme::muted() } else { theme::text() }))
                            .child({
                                let title = running_text(&st.title);
                                // The boss to fight, on every step still to do (done ones stay plain): bold, in a
                                // pale tint of the BOSS tag's red. Never the accent, which means a link or a button.
                                match range {
                                    Some(r) if !done && boss && r.end <= title.len() && r.start < r.end => {
                                        gpui::StyledText::new(SharedString::from(title.clone())).with_highlights([(
                                            r,
                                            gpui::HighlightStyle {
                                                color: Some(
                                                    rgb(theme::mix(theme::text(), theme::danger(), 0.35)).into(),
                                                ),
                                                font_weight: Some(FontWeight::BOLD),
                                                ..Default::default()
                                            },
                                        )])
                                    }
                                    _ => highlighted(&title, None),
                                }
                            }),
                    )
                    .child(
                        div()
                            .min_w(px(0.))
                            .flex_1()
                            .truncate()
                            .text_size(px(11.))
                            .text_color(rgb(theme::faint()))
                            .child(area),
                    ),
            );
            // Steps ahead: their first hint on one line, to plan a few steps on.
            if !current
                && !done
                && let Some(n) = st.notes.first()
            {
                text = text.child(one_line(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(theme::muted()))
                        .child(with_menu_key(&running_text(n), &s.config.hotkeys.regex_menu)),
                ));
            }
            if !current {
                let bonuses = bonuses_of(s.data, st);
                // Optional content on the way (a side boss, a chest): what "Show optional steps" adds.
                let optionals = if show_optionals { st.optionals.len() } else { 0 };
                // A chip with a box to tick: the same square box as the current step and the Rewards page, empty until
                // ticked, then filled with a check.
                let tick_chip = |id: (&'static str, usize), key: String, label: String, color: u32| {
                    let checked = s.is_checked(&key);
                    let state = self.state.clone();
                    let color = if checked { theme::faint() } else { color };
                    div()
                        .id(id)
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .px(px(6.))
                        .py(px(1.))
                        .rounded(px(3.))
                        .border_1()
                        .border_color(rgba(theme::with_alpha(color, 0.35)))
                        .bg(rgba(theme::with_alpha(color, 0.12)))
                        .text_size(px(11.))
                        .text_color(rgb(color))
                        .cursor_pointer()
                        .hover(|d| d.border_color(rgb(color)).bg(rgba(theme::with_alpha(color, 0.22))))
                        .child(
                            div()
                                .flex_none()
                                .size(px(10.))
                                .rounded(px(2.))
                                .border_1()
                                .border_color(rgb(if checked { theme::good() } else { color }))
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(8.))
                                .line_height(px(10.))
                                .font_weight(FontWeight::BOLD)
                                .text_color(rgb(theme::bg()))
                                .when(checked, |d| d.bg(rgb(theme::good())).child("✓")),
                        )
                        .child(label)
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            state.update(cx, |s, cx| s.toggle_check(&key, cx))
                        })
                };
                if !bonuses.is_empty() || optionals > 0 {
                    text = text.child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_1()
                            .children(bonuses.into_iter().enumerate().map(|(n, b)| {
                                tick_chip(
                                    ("step-bonus", i * 16 + n),
                                    bonus_key(b),
                                    format!("★ {}", pover_core::i18n::game_text(&b.title)),
                                    bonus_color(&b.cat),
                                )
                                .tooltip(tip(vec![
                                    tr!("A permanent bonus").into(),
                                    tr!("Click to tick it once you have it.").into(),
                                ]))
                            }))
                            // Each optional by name (three at most, then "+N more"), what it gives on hover: the word
                            // "Optional" once before them, and a dashed edge on each (not the word in every chip).
                            .when(optionals > 0, |d| {
                                let d = d.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .text_size(px(11.))
                                        .text_color(rgb(theme::faint()))
                                        .child(tr!("Optional:")),
                                );
                                let shown = st.optionals.iter().take(3).enumerate().map(|(n, o)| {
                                    let gives = o.items.clone().or_else(|| o.reward.as_ref().map(|r| r.items.clone()));
                                    tick_chip(
                                        ("step-opt", i * 16 + n),
                                        optional_key(&st.id, n),
                                        o.text.to_string(),
                                        theme::muted(),
                                    )
                                    .border_dashed()
                                    .tooltip(tip(match gives {
                                        Some(g) => vec![
                                            tr!("Optional · gives {}", g).into(),
                                            tr!("Click to tick it once done.").into(),
                                        ],
                                        None => vec![
                                            tr!("Optional: not needed to go on").into(),
                                            tr!("Click to tick it once done.").into(),
                                        ],
                                    }))
                                });
                                let rest: Vec<SharedString> =
                                    st.optionals.iter().skip(3).map(|o| o.text.clone().into()).collect();
                                d.children(shown).when(!rest.is_empty(), |d| {
                                    d.child(
                                        div()
                                            .id(("step-opt-more", i))
                                            .child(chip(tr!("+{} more optional", rest.len()), theme::muted()))
                                            .tooltip(tip(rest)),
                                    )
                                })
                            }),
                    );
                }
            }
            if current {
                let check = |id: (&'static str, usize), key: String, label: String, color: u32| {
                    let state = self.state.clone();
                    let checked = s.is_checked(&key);
                    check_line(id, checked, label, color, 12., move |_, _, cx| {
                        cx.stop_propagation();
                        state.update(cx, |s, cx| s.toggle_check(&key, cx))
                    })
                };
                for (n, b) in bonuses_of(s.data, st).into_iter().enumerate() {
                    text = text.child(check(
                        ("bonus", n),
                        bonus_key(b),
                        pover_core::i18n::game_text(&b.title),
                        bonus_color(&b.cat),
                    ));
                }
                // A bullet only for a list: one note reads as a sentence, as on the other steps.
                let list = st.notes.len() > 1;
                for n in &st.notes {
                    let n = with_menu_key(&running_text(n), &s.config.hotkeys.regex_menu);
                    let n = if list { format!("· {n}") } else { n };
                    text = text.child(div().text_size(px(12.)).text_color(rgb(theme::muted())).child(n));
                }
                for (n, o) in st.optionals.iter().enumerate().filter(|_| show_optionals) {
                    text = text.child(check(
                        ("optional", n),
                        optional_key(&st.id, n),
                        tr!("(optional) {}", o.text),
                        theme::muted(),
                    ));
                }
                let rewards: Vec<_> = rewards_of(s.data, st).into_iter().flat_map(|r| r.items).collect();
                if !rewards.is_empty() {
                    text = text.child(div().flex().flex_wrap().gap_1().children(rewards.iter().map(reward_chip)));
                }
                if st.kind == StepKind::Town || st.area.to_lowercase().contains("town") {
                    let favs = s.favorite_searches();
                    let key = s.config.hotkeys.regex_menu.clone();
                    text = text.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .text_size(px(12.))
                            .child(div().text_color(rgb(theme::gold())).child(tr!("◆ Vendor")))
                            // The Regex page's own word for the searches F6 pastes.
                            .child(div().text_color(rgb(theme::muted())).child(if favs == 1 {
                                tr!("1 search in the quick menu").to_string()
                            } else {
                                tr!("{} searches in the quick menu", favs)
                            }))
                            .child(link(
                                "vendor-open",
                                tr!("Open with {} →", if key.is_empty() { "F6".to_string() } else { key }),
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.tab = Tab::Regex;
                                    this.pages.regex_view = RegexView::Library;
                                    cx.notify();
                                }),
                            )),
                    );
                }
            }
            row = row.child(text);
            // How a step gets done by hand: the current one has its button; the others say what a click does.
            if current {
                let next = self.state.clone();
                row = row.child(
                    div()
                        .id(("step-done", i))
                        .flex_none()
                        .h(px(22.))
                        .px(px(8.))
                        .flex()
                        .items_center()
                        .rounded(px(3.))
                        .border_1()
                        .border_color(rgb(theme::accent_dim()))
                        .text_size(px(11.))
                        .text_color(rgb(theme::accent_hi()))
                        .cursor_pointer()
                        .hover(|d| d.bg(rgba(theme::with_alpha(theme::accent(), 0.18))))
                        .child(tr!("✓ Done"))
                        .tooltip(tip(vec![tr!("Marks this step done and moves on to the next one.").into()]))
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            next.update(cx, |s, cx| s.guide_next(cx))
                        }),
                );
                row
            } else {
                row.tooltip(tip(vec![if done {
                    tr!("Click: go back to this step").into()
                } else {
                    tr!("Click: make this your step (the ones before count as done)").into()
                }]))
            }
        });

        let list = div()
            .flex_1()
            .min_w(px(0.))
            .flex()
            .flex_col()
            .gap(px(8.))
            // The page's title as the other pages have it, with the act's town beside it.
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(px(8.))
                    .child(div().text_size(px(15.)).font_weight(FontWeight::BOLD).child(tr!("Campaign guide")))
                    .child(div().text_size(px(12.)).text_color(rgb(theme::muted())).child(match &act_town {
                        Some(t) => tr!("Act {} · town: {}", act, t),
                        None => tr!("Act {}", act),
                    })),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(acts)
                    .child(div().flex_1())
                    .when(!in_act.is_empty(), |d| d.child(counter)),
            )
            // An act whose guide is still being written says so, so a thin list doesn't look like a lost track.
            .when(partial_act(act) && !in_act.is_empty(), |d| {
                d.child(
                    div()
                        .px(px(8.))
                        .py(px(4.))
                        .rounded(px(3.))
                        .border_1()
                        .border_color(rgba(theme::with_alpha(theme::warn(), 0.35)))
                        .bg(rgba(theme::with_alpha(theme::warn(), 0.08)))
                        .text_size(px(11.))
                        .text_color(rgb(theme::warn()))
                        .child(tr!(
                            "Partial guide: Act {} has the main route only, in {} broad steps. More detail is coming.",
                            act,
                            in_act.len()
                        )),
                )
            })
            .when(in_act.is_empty(), |d| {
                d.child(
                    div()
                        .px(px(8.))
                        .text_size(px(12.))
                        .text_color(rgb(theme::muted()))
                        .child(tr!("The guide has no steps for this act yet. The timer still times it.")),
                )
            })
            // The list scrolls under a fade at its foot: the act goes on below the window's edge.
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.))
                    .relative()
                    .child(
                        div()
                            .id("steps")
                            .size_full()
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .gap(px(1.))
                            .pb(px(36.))
                            .track_scroll(&self.pages.steps_scroll)
                            .children(rows),
                    )
                    .child(div().absolute().left_0().right_0().bottom_0().h(px(44.)).bg(gpui::linear_gradient(
                        180.,
                        gpui::linear_color_stop(rgba(theme::with_alpha(theme::bg(), 0.0)), 0.),
                        gpui::linear_color_stop(rgb(theme::bg()), 1.),
                    ))),
            );

        // The current step in view, with the step before it above: when the page opens far into an act and when
        // the guide moves on. GPUI scrolls with the rows' places from the frame before, so it waits for a frame
        // that has placed them.
        if let Some((key, k)) = current_row
            && self.pages.steps_scrolled.as_deref() != Some(key.as_str())
        {
            if self.pages.steps_scroll.bounds_for_item(k).is_some() {
                self.pages.steps_scroll.scroll_to_top_of_item(k.saturating_sub(1));
                self.pages.steps_scrolled = Some(key);
            }
            cx.notify();
        }

        let side = div()
            .w(px(230.))
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(self.timer_card(cx))
            .child(self.level_card(cx))
            .child(self.overlay_card(cx))
            .child(self.hud_card(cx));

        div()
            .size_full()
            .p(px(10.))
            .flex()
            .gap(px(10.))
            .child(list)
            // The side cards scroll under the same fade as the steps.
            .child(
                div()
                    .w(px(230.))
                    .flex_none()
                    .relative()
                    .child(div().id("side").size_full().overflow_y_scroll().pb(px(24.)).child(side))
                    .child(div().absolute().left_0().right_0().bottom_0().h(px(28.)).bg(gpui::linear_gradient(
                        180.,
                        gpui::linear_color_stop(rgba(theme::with_alpha(theme::bg(), 0.0)), 0.),
                        gpui::linear_color_stop(rgb(theme::bg()), 1.),
                    ))),
            )
    }

    fn timer_card(&self, cx: &mut Context<Self>) -> Div {
        let s = self.state.read(cx);
        let env = s.timer_env();
        let status = s.timer.status(&s.config.timer, &env);
        let reason = s.timer.pause_reason(&s.config.timer, &env);
        let (label, color) = match (status, reason) {
            (TimerStatus::Running, _) => (tr!("● RUNNING").to_string(), theme::good()),
            (TimerStatus::Paused, Some(r)) => (format!("❚❚ {}", r.label().to_uppercase()), theme::warn()),
            (TimerStatus::Paused, None) => (tr!("❚❚ PAUSED").into(), theme::warn()),
            (TimerStatus::Finished, _) => (tr!("✓ FINISHED").into(), theme::accent()),
            (TimerStatus::Idle, _) => (tr!("NOT STARTED").into(), theme::faint()),
        };
        let last_act = s.data.last_act();
        // The record run's time for each act (the Runs page compares with the same run).
        let best: Vec<Option<f64>> = s
            .timer
            .best_run(last_act)
            .map(|r| (0..CAMPAIGN_ACTS as usize).map(|i| r.acts.get(i).copied().filter(|v| *v > 0.0)).collect())
            .unwrap_or_default();
        let run_acts = s.timer.state.run.as_ref().map(|r| r.acts.clone()).unwrap_or_default();
        let current_act = s.timer.state.current_act;
        let (toggle_state, reset_state) = (self.state.clone(), self.state.clone());
        // Without a record to show beside them, the acts take two columns: the card stays short enough for the
        // column to fit a small window.
        let two = best.iter().all(Option::is_none);
        let splits = div().flex().flex_wrap().gap_y(px(2.)).children((1..=last_act).map(|a| {
            let t = run_acts.get(a as usize - 1).copied().unwrap_or(0.0);
            let b = best.get(a as usize - 1).copied().flatten();
            let on = a == current_act && status != TimerStatus::Finished;
            div()
                .when(two, |d| d.w(px(103.)))
                .when(!two, |d| d.w_full())
                .flex()
                .font_family(theme::FONT_MONO)
                .text_size(px(11.))
                .child(
                    div()
                        .w(px(46.))
                        .text_color(rgb(if on { theme::accent() } else { theme::faint() }))
                        .child(tr!("Act {}", a)),
                )
                .child(
                    div()
                        .flex_1()
                        .text_color(rgb(if t > 0.0 { theme::text() } else { theme::faint() }))
                        .child(if t > 0.0 { format_seconds(t) } else { "—".into() }),
                )
                .child(div().text_color(rgb(theme::faint())).child(b.map(format_seconds).unwrap_or_default()))
        }));
        panel()
            .child(
                div().flex().child(section_title(tr!("Timer"))).child(div().flex_1()).child(
                    div()
                        .font_family(theme::FONT_MONO)
                        .text_size(px(10.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(color))
                        .child(label),
                ),
            )
            .child(
                div()
                    .font_family(theme::FONT_MONO)
                    .text_size(px(34.))
                    .line_height(px(38.))
                    .font_weight(FontWeight::BOLD)
                    .child(format_seconds(s.timer.total_seconds())),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .pt(px(4.))
                    .border_t_1()
                    .border_color(rgb(theme::border()))
                    .child(section_title(tr!("Act {}", s.timer.state.current_act.max(1))))
                    .child(div().flex_1())
                    .child(
                        div()
                            .font_family(theme::FONT_MONO)
                            .text_size(px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format_seconds(s.timer.act_seconds(last_act))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap(px(6.))
                    .child(div().flex_1().child(primary_button(
                        "t-pause",
                        if status == TimerStatus::Running { tr!("❚❚ Pause") } else { tr!("▶ Start") },
                        move |_, _, cx| toggle_state.update(cx, |s, cx| s.timer_toggle(cx)),
                    )))
                    // Only once there is a run to reset.
                    .when(s.timer.state.run.is_some(), |d| {
                        d.child(div().flex_1().child(button("t-reset", tr!("↺ Reset"), move |_, _, cx| {
                            reset_state.update(cx, |s, cx| s.timer_reset(cx))
                        })))
                    }),
            )
            .child(splits)
            .when(!s.config.timer.enabled, |d| {
                d.child(div().text_size(px(11.)).text_color(rgb(theme::warn())).child(tr!("Timer is off in Settings")))
            })
    }

    fn level_card(&self, cx: &mut Context<Self>) -> Div {
        let s = self.state.read(cx);
        let info = s.level_info();
        let color = level_color(&info.state);
        // The levels, then what they mean on a line of its own (the card is narrow).
        let (line, verdict) = match (info.char_level, info.area_level) {
            // "You: level 12 · Area: level 14 (+2)", no "(0)" when they match.
            // Plain numbers: the verdict above says what they mean, once.
            (Some(c), Some(a)) if c == a => (tr!("You: level {} · Area: level {}", c, a), Some(info.state_label())),
            (Some(c), Some(a)) => {
                (tr!("You: level {} · Area: level {} ({})", c, a, info.diff_label()), Some(info.state_label()))
            }
            // In a town or hideout the game gives no area level to compare with.
            (Some(c), None) if s.game.area_id.is_some() => {
                (tr!("Lv. {}", c), Some(tr!("No area level in towns and hideouts")))
            }
            (Some(c), None) => (tr!("Lv. {}", c), None),
            _ => (tr!("Waiting for the game log").to_string(), None),
        };
        // The area's level against yours, from 4 below to 6 above: each box coloured as the verdict for it.
        let above = info.diff.map(|d| -d);
        let scale = div().id("level-scale").flex().gap(px(2.)).children((-4..=6).map(|a: i32| {
            let on = above == Some(a)
                || (a == -4 && above.is_some_and(|x| x < -4))
                || (a == 6 && above.is_some_and(|x| x > 6));
            let char_level = info.char_level.unwrap_or(1);
            // Below level 1 there is no area: a blank box, not a verdict.
            let none = (char_level as i32 + a) < 1;
            let there =
                pover_core::level::LevelInfo::new(Some(char_level), Some((char_level as i32 + a).max(1) as u32));
            let shade = if none { theme::faint() } else { level_color(&there.state) };
            // What this gap means, in words: the colour alone doesn't say it.
            let gap: SharedString = match a {
                _ if none => tr!("No area is {} levels below level {}", -a, char_level),
                0 => tr!("Same level as you: {}", there.state_label()),
                a if a > 0 => tr!("Area {} levels above you: {}", a, there.state_label()),
                a => tr!("Area {} levels below you: {}", -a, there.state_label()),
            }
            .into();
            div()
                .id(("lvl-gap", (a + 4) as usize))
                .tooltip(tip(vec![gap, tr!("Green: full experience, at a good pace.").into()]))
                .flex_1()
                .h(px(20.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(2.))
                .bg(rgba(theme::with_alpha(
                    shade,
                    if on {
                        0.95
                    } else if none {
                        0.12
                    } else {
                        0.30
                    },
                )))
                .when(on, |d| d.border_1().border_color(rgb(theme::text())))
                // High contrast: every cell outlined in its own colour, so the dim fills still read.
                .when(!on && theme::outlines(), |d| d.border_1().border_color(rgb(shade)))
                .font_family(theme::FONT_MONO)
                .text_size(px(11.))
                .font_weight(if on { FontWeight::BOLD } else { FontWeight::NORMAL })
                .text_color(rgb(if on {
                    theme::bg()
                } else if none {
                    theme::faint()
                } else {
                    theme::text()
                }))
                .child(if a > 0 { format!("+{a}") } else { a.to_string() })
        }));
        panel()
            .child(
                div().flex().child(section_title(tr!("Area level"))).child(div().flex_1()).child(
                    div()
                        .font_family(theme::FONT_MONO)
                        .text_size(px(11.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(color))
                        // The verdict once, here: the line under it has the numbers.
                        .children(verdict.filter(|_| info.diff.is_some())),
                ),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(rgb(if info.state == LevelState::None { theme::muted() } else { theme::text() }))
                    .child(line),
            )
            .when(verdict.is_some() && info.diff.is_none(), |d| {
                d.children(verdict.map(|v| div().text_size(px(12.)).text_color(rgb(color)).child(v)))
            })
            // Which area the level is of (its number is in the line above).
            .when_some(s.game.area_id.as_deref().filter(|a| s.data.area(a).is_some()), |d, a| {
                d.child(div().text_size(px(11.)).text_color(rgb(theme::muted())).child(s.data.area_name(a).to_string()))
            })
            .when(info.diff.is_some(), |d| {
                d.child(scale).child(
                    div()
                        .flex()
                        .text_size(px(10.))
                        .text_color(rgb(theme::faint()))
                        .child(tr!("Area below you"))
                        .child(div().flex_1())
                        .child(tr!("Area above you")),
                )
            })
            // Only when it says something new: not the area's own level again.
            .when_some(
                s.game
                    .area_id
                    .as_deref()
                    .and_then(|a| s.data.recommended_level(a))
                    .filter(|r| info.area_level.map(|l| l.to_string()).as_ref() != Some(r)),
                |d, rec| {
                    d.child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(theme::faint()))
                            .child(tr!("Suggested character level: {}", rec)),
                    )
                },
            )
    }

    fn overlay_card(&self, cx: &mut Context<Self>) -> Div {
        let s = self.state.read(cx);
        let c = &s.config;
        let st = &self.state;
        let reset = st.clone();
        panel()
            .child(section_title(tr!("Guide options")))
            .child(toggle(
                "o-auto",
                tr!("Move on when I change area"),
                c.guide.auto_advance,
                flip(st, |c| &mut c.guide.auto_advance),
            ))
            .child(toggle(
                "o-opt",
                tr!("Show optional steps"),
                c.guide.show_optionals,
                flip(st, |c| &mut c.guide.show_optionals),
            ))
            // A quiet link under the toggles, in the danger colour; a second click confirms: it clears the progress.
            .child({
                let armed = self.armed("o-reset");
                div().flex().justify_end().child(
                    div()
                        .id("o-reset")
                        .px(px(6.))
                        .py(px(2.))
                        .rounded(px(3.))
                        .border_1()
                        .border_color(rgba(theme::with_alpha(theme::danger(), if armed { 0.9 } else { 0.0 })))
                        .when(armed, |d| d.bg(rgba(theme::with_alpha(theme::danger(), 0.15))))
                        .text_size(px(11.))
                        .text_color(rgb(if armed { theme::danger() } else { theme::muted() }))
                        .cursor_pointer()
                        .hover(|d| d.text_color(rgb(theme::danger())))
                        .child(if armed {
                            tr!("Restart the guide? Click again")
                        } else {
                            tr!("↺ Restart the guide…")
                        })
                        .tooltip(tip(vec![tr!("Clears the guide's progress: asks once more before it does.").into()]))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if this.confirmed("o-reset", cx) {
                                reset.update(cx, |s, cx| s.guide_reset(cx));
                            }
                        })),
                )
            })
    }

    /// The HUD over the game: its own card, not a guide option.
    fn hud_card(&self, cx: &mut Context<Self>) -> Div {
        let s = self.state.read(cx);
        let st = &self.state;
        let key = s.config.hotkeys.toggle_hud.clone();
        panel()
            .child(section_title(tr!("In game")))
            .child(
                div()
                    .id("o-hud-row")
                    .child(toggle("o-hud", tr!("Campaign HUD"), s.config.hud.enabled, flip(st, |c| &mut c.hud.enabled)))
                    .tooltip(tip(vec![tr!("The current step and the timer in a small window over the game.").into()])),
            )
            // How to show or hide it from the game: the label on its own line (never cut, in any language), then one
            // control when no key is set (a dashed "Set a key" chip), or the key and a "Change" link once one is.
            .child({
                let open = cx.listener(|this, _, _, cx| this.open_hotkey_settings(cx));
                let row = div().flex().items_center().gap(px(6.));
                let control = if key.trim().is_empty() {
                    row.child(
                        div()
                            .id("o-hud-key")
                            .flex_none()
                            .whitespace_nowrap()
                            .px(px(6.))
                            .rounded(px(3.))
                            .border_1()
                            .border_dashed()
                            .border_color(rgb(theme::accent_dim()))
                            .text_color(rgb(theme::accent()))
                            .cursor_pointer()
                            .hover(|d| d.border_color(rgb(theme::accent())).text_color(rgb(theme::accent_hi())))
                            .child(format!("+ {}", tr!("Set a key")))
                            .on_click(open),
                    )
                } else {
                    row.child(
                        div()
                            .flex_none()
                            .whitespace_nowrap()
                            .px(px(5.))
                            .rounded(px(3.))
                            .border_1()
                            .border_color(rgb(theme::border()))
                            .bg(rgb(theme::panel_hi()))
                            .text_color(rgb(theme::text()))
                            .child(key.clone()),
                    )
                    .child(crate::ui::widgets::link("o-hud-key", tr!("Change"), open).whitespace_nowrap())
                };
                div()
                    .pl(px(36.))
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .text_size(px(11.))
                    .child(div().text_color(rgb(theme::muted())).child(tr!("Show / hide from the game:")))
                    .child(control)
            })
    }
}

// -------------------------------------------------------------------- regex searches

impl MainWindow {
    /// Regex page: the library, and a builder for each kind of search (tabs with their icons).
    fn regex_page(&mut self, cx: &mut Context<Self>) -> Div {
        let view = self.pages.regex_view;
        let tabs = div().flex().flex_wrap().gap(px(4.)).children(RegexView::ALL.map(|v| {
            let id = ElementId::Name(format!("rx-tab:{v:?}").into());
            let click = cx.listener(move |this, _, _, cx| {
                this.pages.regex_view = v;
                if v == RegexView::Tablets {
                    this.state.update(cx, |s, cx| s.ensure_tablet_prices(cx));
                }
                cx.notify();
            });
            icon_choice(id, v.icon(), v.label(), view == v, click)
        }));
        let body = match view {
            RegexView::Library => self.library_view(cx),
            RegexView::Vendor => self.builder_view(cx),
            RegexView::Waystones => self.waystone_view(cx),
            RegexView::Tablets | RegexView::Relics | RegexView::Bases => {
                self.mod_regex_view(view.mod_kind().unwrap_or(ModKind::Base), cx)
            }
        };
        let page = div()
            .id("regex-page")
            .size_full()
            .overflow_y_scroll()
            .p(px(10.))
            .pb(px(28.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(div().text_size(px(15.)).font_weight(FontWeight::BOLD).child(tr!("Regex")))
                    .child(tabs),
            )
            .child(body);
        // A fade over the window's bottom edge: the builders go on below (the page scrolls), and a row cut there
        // reads as cut, not as the whole thing.
        div().relative().size_full().child(page).child(div().absolute().left_0().right_0().bottom_0().h(px(28.)).bg(
            gpui::linear_gradient(
                180.,
                gpui::linear_color_stop(rgba(theme::with_alpha(theme::bg(), 0.0)), 0.),
                gpui::linear_color_stop(rgb(theme::bg()), 1.),
            ),
        ))
    }

    /// Copies every saved search as one line of text, to share.
    pub(crate) fn export_searches(&mut self, cx: &mut Context<Self>) {
        let saved = &self.state.read(cx).config.regex.saved;
        if saved.is_empty() {
            self.toast(tr!("No saved search to export."), theme::muted(), cx);
            return;
        }
        let (n, text) = (saved.len(), search_share::export(saved));
        self.state.update(cx, |s, _| s.copy_text(text));
        let msg = if n == 1 {
            tr!("1 search copied. Paste it wherever you want to share it.").to_string()
        } else {
            tr!("{} searches copied. Paste them wherever you want to share them.", n)
        };
        self.toast(msg, theme::good(), cx);
    }

    /// Adds the searches pasted in the import box (those not saved yet) at the top.
    pub(crate) fn import_searches(&mut self, cx: &mut Context<Self>) {
        let text = self.query("rx-import", cx);
        match search_share::import(&text, &self.state.read(cx).config.regex.saved) {
            Ok(got) => {
                let (n, skipped) = (got.added.len(), got.skipped);
                self.state.update(cx, |s, cx| {
                    for (k, x) in got.added.into_iter().enumerate() {
                        s.config.regex.saved.insert(k, x);
                    }
                    s.config_changed(cx);
                });
                self.pages.regex_import = false;
                let msg = match (n, skipped) {
                    (0, _) => tr!("Those searches are already saved.").to_string(),
                    (1, 0) => tr!("1 search imported.").to_string(),
                    (n, 0) => tr!("{} searches imported.", n),
                    (1, s) => tr!("1 search imported, {} already saved.", s),
                    (n, s) => tr!("{} searches imported, {} already saved.", n, s),
                };
                self.toast(msg, theme::good(), cx);
            }
            Err(err) => self.toast(err, theme::warn(), cx),
        }
        cx.notify();
    }
}

// -------------------------------------------------------------------- chat macros

impl MainWindow {
    fn macros_page(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let s = self.state.read(cx);
        let macros: Vec<ChatMacro> = s.config.macros.clone();
        let hotkey = s.config.hotkeys.macro_menu.clone();
        let hideout = s.config.hotkeys.hideout.clone();
        let st = self.state.clone();

        let mut rows = Vec::new();
        for (n, m) in macros.iter().enumerate() {
            let id = m.id.clone();
            let label = {
                let id = id.clone();
                self.input(
                    format!("mc:{id}:label"),
                    tr!("Label"),
                    &m.label,
                    Box::new(move |s, t| {
                        if let Some(x) = s.config.macros.iter_mut().find(|x| x.id == id) {
                            x.label = t.to_string();
                        }
                    }),
                    cx,
                )
            };
            let command = {
                let id = id.clone();
                self.input(
                    format!("mc:{id}:cmd"),
                    tr!("/command"),
                    &m.command,
                    Box::new(move |s, t| {
                        if let Some(x) = s.config.macros.iter_mut().find(|x| x.id == id) {
                            x.command = t.to_string();
                        }
                    }),
                    cx,
                )
            };
            let del = st.clone();
            // Moving a macro changes its key: the row number is the key in the game's menu.
            let mover = |dir: isize| {
                let st = st.clone();
                move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut App| {
                    st.update(cx, |s, cx| {
                        let to = n as isize + dir;
                        if to >= 0 && (to as usize) < s.config.macros.len() {
                            s.config.macros.swap(n, to as usize);
                            s.config_changed(cx);
                        }
                    })
                }
            };
            let cmd = m.command.trim();
            // Chat lines without a channel or command prefix go to local chat, where everyone near sees them.
            // (what to say, a warning rather than a hint)
            let warning: Option<(String, bool)> = if cmd.is_empty() || cmd == "/" {
                Some((tr!("Empty: the key sends nothing.").into(), true))
            } else if !cmd.starts_with(['/', '@', '#', '$', '%', '&']) {
                Some((tr!("No / or channel prefix: this goes to local chat.").into(), true))
            } else if cmd.eq_ignore_ascii_case("/hideout") && !hideout.trim().is_empty() {
                // The hideout key already does this one.
                Some((tr!("{} does this too: this key could send another command.", hideout), false))
            } else {
                None
            };
            let last = n + 1 == macros.len();
            // A hint (the hideout key's note) is a short "also F5" tag in its own column, its words on hover, so every
            // row keeps one height; a warning stays written under its row.
            let hint = warning.as_ref().filter(|(_, bad)| !bad).map(|(w, _)| w.clone());
            let warning = warning.filter(|(_, bad)| *bad);
            // Bigger targets than the icon buttons, the delete apart from the arrows.
            let ctl = |id: (&'static str, usize), glyph: &'static str, off: bool, danger: bool| {
                div()
                    .id(id)
                    .size(px(26.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(4.))
                    .border_1()
                    .border_color(rgb(theme::border()))
                    .text_size(px(14.))
                    .text_color(rgb(theme::muted()))
                    .when(off, |d| d.opacity(0.3))
                    .when(!off, |d| {
                        d.cursor_pointer().hover(move |d| {
                            d.bg(rgb(theme::panel_hi())).text_color(rgb(if danger {
                                theme::danger()
                            } else {
                                theme::text()
                            }))
                        })
                    })
                    .child(glyph)
            };
            rows.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                div()
                                    .w(px(22.))
                                    .flex_none()
                                    .font_family(theme::FONT_MONO)
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(if n < 9 { theme::accent_hi() } else { theme::faint() }))
                                    .child(if n < 9 { format!("{}", n + 1) } else { "–".into() }),
                            )
                            .child(div().w(px(190.)).flex_none().child(label))
                            .child(div().flex_1().min_w(px(0.)).font_family(theme::FONT_MONO).child(command))
                            .child(match hint {
                                Some(h) => div()
                                    .id(("mc-hint", n))
                                    .w(px(MC_HINT_W))
                                    .flex_none()
                                    .flex()
                                    .justify_center()
                                    .child(
                                        div()
                                            .px(px(5.))
                                            .rounded(px(3.))
                                            .border_1()
                                            .border_color(rgb(theme::accent_dim()))
                                            .text_size(px(10.))
                                            .text_color(rgb(theme::text()))
                                            .whitespace_nowrap()
                                            .child(tr!("also {}", hideout)),
                                    )
                                    .tooltip(tip(vec![h.into()])),
                                None => div().id(("mc-hint", n)).w(px(MC_HINT_W)).flex_none(),
                            })
                            .child(
                                ctl(("mc-up", n), "↑", n == 0, false)
                                    .when(n > 0, |d| d.on_click(mover(-1)))
                                    .tooltip(tip(vec![tr!("Up: a key lower").into()])),
                            )
                            .child(
                                ctl(("mc-down", n), "↓", last, false)
                                    .when(!last, |d| d.on_click(mover(1)))
                                    .tooltip(tip(vec![tr!("Down: a key higher").into()])),
                            )
                            .child(div().w(px(6.)))
                            .child(
                                ctl(("mc-del", n), "✕", false, true)
                                    .tooltip(tip(vec![tr!("Delete (Undo shows below)").into()]))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let gone = del.read(cx).config.macros.iter().position(|x| x.id == id);
                                        if let Some(at) = gone {
                                            this.pages.mc_undo = Some((at, del.read(cx).config.macros[at].clone()));
                                        }
                                        del.update(cx, |s, cx| {
                                            s.config.macros.retain(|x| x.id != id);
                                            s.config_changed(cx);
                                        })
                                    })),
                            ),
                    )
                    .children(
                        warning
                            .map(|(w, _)| div().pl(px(28.)).text_size(px(12.)).text_color(rgb(theme::warn())).child(w)),
                    ),
            );
        }
        let head = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .text_size(px(11.))
            .text_color(rgb(theme::muted()))
            .child(div().w(px(22.)).flex_none().whitespace_nowrap().child(tr!("Key")))
            .child(div().w(px(190.)).flex_none().child(tr!("Name in the menu")))
            .child(div().flex_1().child(tr!("Sent to chat")));
        // The defaults that are missing, one click each.
        let missing: Vec<ChatMacro> = pover_core::config::default_macros()
            .into_iter()
            .filter(|d| !macros.iter().any(|m| m.command.trim() == d.command))
            .collect();
        let presets = (!missing.is_empty()).then(|| {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(4.))
                .child(div().text_size(px(11.)).text_color(rgb(theme::faint())).child(tr!("Add a common one:")))
                .children(missing.into_iter().enumerate().map(|(k, d)| {
                    let st = st.clone();
                    button(("mc-preset", k), d.command.clone(), move |_, _, cx| {
                        let d = ChatMacro { label: d.label.clone(), command: d.command.clone(), ..Default::default() };
                        st.update(cx, |s, cx| {
                            s.config.macros.push(d);
                            s.config_changed(cx);
                        })
                    })
                }))
        });
        // One row for the free keys: a click gives the next one a macro (the one way to add one).
        let first_free = macros.len();
        let free = (macros.len() < 9).then(|| {
            let st = st.clone();
            let k = first_free;
            div()
                .id(("mc-free", k))
                .flex()
                .items_center()
                .gap(px(6.))
                .cursor_pointer()
                .text_color(rgb(theme::muted()))
                .tooltip(tip(vec![tr!("Adds a macro on key {}, the next free one", k + 1).into()]))
                .hover(|d| d.text_color(rgb(theme::accent())))
                .child(
                    div()
                        .w(px(22.))
                        .flex_none()
                        .font_family(theme::FONT_MONO)
                        .text_size(px(12.))
                        .child(format!("{}", k + 1)),
                )
                .child(
                    div()
                        .flex_1()
                        .h(px(28.))
                        .px(px(8.))
                        .flex()
                        .items_center()
                        .rounded(px(4.))
                        .border_1()
                        .border_dashed()
                        .border_color(rgb(theme::border_hi()))
                        .text_size(px(12.))
                        .hover(|d| d.border_color(rgb(theme::accent_dim())))
                        .child(if 9 - k == 1 {
                            tr!("+ Add a macro (1 key free)").to_string()
                        } else {
                            tr!("+ Add a macro ({} keys free)", 9 - k)
                        }),
                )
                // The room of the tag and ↑ ↓ ✕ buttons, so the dashed box ends where the filled rows do.
                .child(div().w(px(MC_HINT_W + 26. * 3. + 6. * 4. + 6.)).flex_none())
                .on_click(move |_, _, cx| {
                    st.update(cx, |s, cx| {
                        if s.config.macros.len() < 9 {
                            s.config.macros.push(ChatMacro {
                                label: tr!("New macro").into(),
                                command: "/".into(),
                                ..Default::default()
                            });
                            s.config_changed(cx);
                        }
                    })
                })
        });
        div()
            .id("macros-page")
            .size_full()
            .overflow_y_scroll()
            .p(px(10.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .items_baseline()
                    .gap(px(10.))
                    .child(div().text_size(px(15.)).font_weight(FontWeight::BOLD).child(tr!("Chat macros")))
                    // The key that opens the menu, and where to change it.
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(theme::muted()))
                            .child(if hotkey.trim().is_empty() {
                                tr!("Menu key: none").to_string()
                            } else {
                                tr!("Menu key: {}", hotkey)
                            }),
                    )
                    .child(link(
                        "mc-keys",
                        // The same words as the F5 row's link.
                        if hotkey.trim().is_empty() { tr!("Set a key") } else { tr!("Change key") },
                        cx.listener(|this, _, _, cx| this.open_hotkey_settings(cx)),
                    ))
                    .child(div().flex_1())
                    // How many of the menu's 9 keys are taken; at 9 a new macro would have no key.
                    .child(
                        div()
                            .pr(px(8.))
                            .text_size(px(12.))
                            .text_color(rgb(if macros.len() >= 9 { theme::warn() } else { theme::muted() }))
                            // Nothing to save by hand: every edit is kept as it is typed.
                            .child(if macros.len() >= 9 {
                                tr!("All 9 keys taken · changes save on their own").to_string()
                            } else {
                                tr!("{} of 9 keys · changes save on their own", macros.len())
                            }),
                    )
            )
            .child(div().text_size(px(12.)).text_color(rgb(theme::muted())).child(tr!(
                "{} in game opens this list; 1–9 sends one command (one key press = one chat message). {} always goes to your hideout.",
                if hotkey.is_empty() { tr!("The macro menu hotkey").to_string() } else { hotkey.clone() },
                if hideout.is_empty() { tr!("The hideout hotkey").to_string() } else { hideout.clone() },
            )))
            // Say when no key opens the menu (the title row has the link to set one).
            .when(hotkey.trim().is_empty(), |d| {
                d.child(
                    div().text_size(px(12.)).text_color(rgb(theme::warn())).child(tr!("No key opens the macro menu yet.")),
                )
            })
            // The list and, beside it, the menu as the game will show it.
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .child(
                                panel()
                                    .gap(px(4.))
                                    .child(head)
                                    .children(rows)
                                    .children(self.pages.mc_undo.as_ref().map(|(_, m)| {
                                        div()
                                            .pl(px(28.))
                                            .flex()
                                            .items_center()
                                            .gap(px(8.))
                                            .text_size(px(12.))
                                            .child(div().text_color(rgb(theme::muted())).child(tr!("“{}” removed", m.label)))
                                            .child(link(
                                                "mc-undo",
                                                tr!("Undo"),
                                                cx.listener(|this, _, _, cx| {
                                                    if let Some((at, m)) = this.pages.mc_undo.take() {
                                                        this.state.update(cx, |s, cx| {
                                                            let at = at.min(s.config.macros.len());
                                                            s.config.macros.insert(at, m);
                                                            s.config_changed(cx);
                                                        });
                                                    }
                                                }),
                                            ))
                                    }))
                                    .children(free)
                                    // The hideout key is a macro of its own, set in Settings: listed here too.
                                    .child(
                                        div()
                                            .mt(px(4.))
                                            .pt(px(6.))
                                            .border_t_1()
                                            .border_color(rgb(theme::border()))
                                            .flex()
                                            .items_center()
                                            .gap(px(6.))
                                            .child(
                                                div()
                                                    .min_w(px(22.))
                                                    .flex_none()
                                                    .font_family(theme::FONT_MONO)
                                                    .text_size(px(12.))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(rgb(if hideout.trim().is_empty() {
                                                        theme::faint()
                                                    } else {
                                                        theme::accent_hi()
                                                    }))
                                                    .child(if hideout.trim().is_empty() {
                                                        "–".to_string()
                                                    } else {
                                                        hideout.clone()
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .w(px(190.))
                                                    .flex_none()
                                                    .px(px(8.))
                                                    .text_size(px(13.))
                                                    .child(tr!("Go to hideout")),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .px(px(8.))
                                                    .font_family(theme::FONT_MONO)
                                                    .text_size(px(13.))
                                                    .text_color(rgb(theme::muted()))
                                                    .child("/hideout"),
                                            )
                                            .child(link(
                                                "mc-hideout-key",
                                                if hideout.trim().is_empty() { tr!("Set a key") } else { tr!("Change key") },
                                                cx.listener(|this, _, _, cx| this.open_hotkey_settings(cx)),
                                            )),
                                    )
                                    .when(macros.len() > 9, |d| {
                                        d.child(div().text_size(px(11.)).text_color(rgb(theme::faint())).child(tr!(
                                            "The menu's keys go up to 9: move a macro up to give it one."
                                        )))
                                    }),
                            )
                            .children(presets),
                    )
                    // The menu's own width in game, all of it inside the window.
                    .child(div().w(px(340.)).flex_none().child(macro_preview(&macros, &hotkey, &hideout))),
            )
    }
}

/// The macro menu as it shows in game, with these macros.
fn macro_preview(macros: &[ChatMacro], key: &str, hideout: &str) -> Div {
    let title = if key.trim().is_empty() { tr!("Macros").to_string() } else { format!("{} · {key}", tr!("Macros")) };
    let rows = macros.iter().take(9).enumerate().map(|(i, m)| {
        div()
            .h(px(26.))
            .px(px(6.))
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded(px(4.))
            .when(i == 0, |d| d.bg(rgba(theme::with_alpha(theme::accent(), 0.14))))
            .child(
                div()
                    .size(px(18.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(3.))
                    .bg(rgb(if i == 0 { theme::accent() } else { theme::raised() }))
                    .text_color(rgb(if i == 0 { theme::accent_ink() } else { theme::muted() }))
                    .font_family(theme::FONT_MONO)
                    .text_size(px(11.))
                    .child(format!("{}", i + 1)),
            )
            .child(
                one_line(div().flex_1().min_w(px(0.)).text_size(px(13.)).font_weight(FontWeight::SEMIBOLD))
                    .child(m.label.clone()),
            )
            .child(
                div()
                    .font_family(theme::FONT_MONO)
                    .text_size(px(11.))
                    .text_color(rgb(theme::muted()))
                    .child(m.command.clone()),
            )
    });
    div().flex().flex_col().gap(px(4.)).child(section_title(tr!("In game"))).child(
        div()
            .w_full()
            .p(px(4.))
            .rounded(px(6.))
            .border_1()
            .border_color(rgb(theme::border_hi()))
            .bg(rgb(theme::bg()))
            .flex()
            .flex_col()
            .gap(px(1.))
            .child(
                div()
                    .h(px(24.))
                    .px(px(6.))
                    .flex()
                    .items_center()
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(theme::muted()))
                    .child(title),
            )
            .children(rows)
            // The menu's own key line: why the first line is lit (it is the one Enter sends).
            .child(
                div()
                    .h(px(22.))
                    .px(px(6.))
                    .flex()
                    .items_center()
                    .text_size(px(11.))
                    .text_color(rgb(theme::faint()))
                    .child(tr!("1–9 send · ↑↓ Enter · Esc close")),
            )
            // The hideout key works without the menu: in the same frame, under a divider, so it reads as part of
            // what the game shows.
            .when(!hideout.trim().is_empty(), |d| {
                d.child(
                    div()
                        .mt(px(2.))
                        .pt(px(4.))
                        .px(px(6.))
                        .border_t_1()
                        .border_color(rgb(theme::border()))
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(div().text_size(px(10.)).text_color(rgb(theme::muted())).child(tr!("Without the menu")))
                        .child(
                            div()
                                .h(px(24.))
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .text_size(px(12.))
                                .child(
                                    div()
                                        .font_family(theme::FONT_MONO)
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(rgb(theme::accent_hi()))
                                        .child(hideout.to_string()),
                                )
                                .child(div().flex_1().text_color(rgb(theme::muted())).child(tr!("Go to hideout")))
                                .child(
                                    div()
                                        .font_family(theme::FONT_MONO)
                                        .text_size(px(11.))
                                        .text_color(rgb(theme::muted()))
                                        .child("/hideout"),
                                ),
                        ),
                )
            }),
    )
}

/// The macros' hint column ("also F5").
const MC_HINT_W: f32 = 60.;

/// Acts whose guide covers the main route only (still being written): the Campaign and Runs pages say so.
pub(crate) fn partial_act(act: u32) -> bool {
    act == 6
}

pub(crate) fn chip_ok(ok: bool, text: &str) -> Div {
    chip(text.to_string(), if ok { theme::good() } else { theme::danger() })
}

/// A guide note that names the regex menu, with the menu's key after it ("The regex menu (F6) pastes…"), so the tip
/// says which key to press. Unchanged without a key or without the words.
fn with_menu_key(text: &str, key: &str) -> String {
    let words = tr!("The regex menu");
    if key.trim().is_empty() || !text.contains(words) {
        return text.to_string();
    }
    text.replacen(words, &tr!("The regex menu ({})", key.trim()), 1)
}

/// Guide text as a sentence reads in English: "follow the river to the Red Vale", not "to The Red Vale" (the area's
/// name keeps its capital where it stands alone). Same length, so a highlight's range still fits.
pub(crate) fn running_text(text: &str) -> String {
    if pover_core::i18n::lang() != pover_core::i18n::Lang::En {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find(" The ") {
        let before = rest[..i].chars().last();
        out.push_str(&rest[..i]);
        // Not after a full stop or a colon: there it starts a sentence.
        if before.is_some_and(|c| c.is_alphanumeric() || c == ',') {
            out.push_str(" the ");
        } else {
            out.push_str(" The ");
        }
        rest = &rest[i + 5..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::running_text;

    #[test]
    fn the_in_running_text() {
        assert_eq!(running_text("Follow the river to The Red Vale"), "Follow the river to the Red Vale");
        assert_eq!(running_text("Cross The Grim Tangle, then rest."), "Cross the Grim Tangle, then rest.");
        // A sentence's first word keeps its capital, and the length never changes.
        assert_eq!(running_text("Done. The Rust King waits"), "Done. The Rust King waits");
        assert_eq!(running_text("The Grelwood"), "The Grelwood");
    }
}
