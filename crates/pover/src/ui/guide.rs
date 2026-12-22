//! Guide page: a build guide followed while levelling. The first time, an import box (a link or a Path of Building
//! code, or one of the player's own builds); then the guide's steps on the left, the character's step marked, and the
//! step picked on the right. The build's name opens a menu with the other guides, the import box and Update.

use std::time::{Duration, Instant};

use gpui::prelude::FluentBuilder;
use gpui::{
    Context, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString, Stateful,
    StatefulInteractiveElement, Styled, Window, div, px, rgb, rgba,
};
use pover_core::build_guide::link::{self, Target};
use pover_core::build_guide::{self as bg, Guide, GuideChanges, Site, Step};
use pover_core::tr;

use crate::build_guide::GuideMessage;
use crate::state::now_ms;
use crate::theme;
use crate::ui::build::{dropdown, saved_at, small, text};
use crate::ui::main_window::MainWindow;
use crate::ui::widgets::{button, chip, icon_button, menu_panel, menu_row, primary_button, section_title, tip};

/// The import box's input.
const LINK_KEY: &str = "guide-link";
/// The filter of the list of Path of Building builds.
const FILES_KEY: &str = "guide-files";

/// What the Guide page remembers while the window lives.
#[derive(Default)]
pub(crate) struct GuidePage {
    /// The step picked (`None` follows the character's level).
    pub step: Option<usize>,
    /// The build's menu is open; when it closed last (a click on the build then doesn't open it again).
    pub menu: bool,
    pub menu_closed: Option<Instant>,
    /// The list of the player's Path of Building builds is open.
    pub files: bool,
    /// The import box's text as last recognized, and what it is.
    pub hint: Option<(String, Target)>,
    /// An import was started from the box: its text goes once the guide is kept.
    pub sent: bool,
    /// The step's passive tree.
    pub tree: crate::ui::build_tree::StillView,
    /// The item picked in the step's gear: its step and slot.
    pub item: Option<(usize, String)>,
    /// The All notes drawer is open, and where it is scrolled.
    pub notes: bool,
    pub notes_scroll: gpui::ScrollHandle,
    /// The step the drawer was scrolled to (its part of the notes); another step scrolls it again.
    pub notes_for: Option<usize>,
    /// The room the tree's column has under it, measured as it is drawn: the tree grows into it.
    pub room: std::rc::Rc<std::cell::RefCell<TreeRoom>>,
}

/// The room the tree has in its column, for the step, window and item picked it was measured for: the height of the
/// column's body and of the notables' chips under the tree (0 until measured).
#[derive(Default)]
pub(crate) struct TreeRoom {
    pub key: String,
    pub body: f32,
    pub chips: f32,
}

fn site_color(site: Site) -> u32 {
    match site {
        // Red stays for danger ("Remove this guide"): the sites in neutral blue, Path of Building in green.
        Site::Code | Site::PobFile => theme::good(),
        _ => theme::info(),
    }
}

/// Where a guide came from, as its tag says it.
fn site_tag(site: Site) -> Div {
    let label = match site {
        Site::Code | Site::PobFile => "POB".to_string(),
        s => s.label().to_uppercase(),
    };
    chip(label, site_color(site)).flex_none().font_family(theme::FONT_MONO).text_size(px(9.5))
}

/// The class's first letters in a circle ("Am" for an Amazon).
pub(crate) fn class_badge(g: &Guide, size: f32) -> Div {
    let who = g.ascendancy.as_deref().or(g.class.as_deref()).unwrap_or(&g.name);
    let letters: String = who.chars().filter(|c| c.is_alphanumeric()).take(2).collect();
    div()
        .size(px(size))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .border_1()
        .border_color(rgb(theme::accent_dim()))
        .bg(rgba(theme::with_alpha(theme::accent(), 0.12)))
        .text_size(px(size * 0.4))
        .font_weight(FontWeight::BOLD)
        .text_color(rgb(theme::accent_hi()))
        .child(letters)
}

/// "imported today", "imported yesterday", "imported 09/12".
fn imported_when(ms: u64) -> String {
    use crate::win32::shell::local_time;
    let day = |ms: u64| local_time(ms).map(|(y, mo, d, _, _)| (y, mo, d));
    let now = now_ms();
    match day(ms) {
        Some(d) if Some(d) == day(now) => tr!("imported today").to_string(),
        Some(d) if Some(d) == day(now.saturating_sub(86_400_000)) => tr!("imported yesterday").to_string(),
        Some((_, mo, d)) => tr!("imported {}", format!("{d:02}/{mo:02}")),
        None => String::new(),
    }
}

/// "checked today", "checked yesterday", "checked 09/12".
fn checked_when(ms: u64) -> String {
    use crate::win32::shell::local_time;
    let day = |ms: u64| local_time(ms).map(|(y, mo, d, _, _)| (y, mo, d));
    let now = now_ms();
    match day(ms) {
        Some(d) if Some(d) == day(now) => tr!("checked today").to_string(),
        Some(d) if Some(d) == day(now.saturating_sub(86_400_000)) => tr!("checked yesterday").to_string(),
        Some((_, mo, d)) => tr!("checked {}", format!("{d:02}/{mo:02}")),
        None => String::new(),
    }
}

/// What checking a guide for a new version does: read its build file again, or download it again from its link.
/// `None` for a pasted code (nowhere to look).
fn update_label(g: &Guide) -> Option<String> {
    if g.source.file.is_some() {
        Some(tr!("Read this build again from Path of Building").to_string())
    } else if g.source.link.is_some() {
        Some(tr!("Check {} for a new version", g.source.site.label()))
    } else {
        None
    }
}

/// A step's levels: "24–35", "65+", or "?" when it has none.
pub(crate) fn level_range(steps: &[Step], i: usize) -> String {
    let Some(start) = steps[i].start() else { return "?".into() };
    // The author's own end when the title gives one, so the range reads as the title does.
    match bg::title_end(&steps[i]).or_else(|| bg::step_end(steps, i)) {
        Some(end) if end > start => format!("{start}–{end}"),
        Some(_) => start.to_string(),
        None => format!("{start}+"),
    }
}

/// A step by its number and its author's name, the same on the page, the card and the notices: "Step 3 · Act 3" (the
/// guide's level band, never read as the game's act).
pub(crate) fn step_name(g: &Guide, i: usize) -> String {
    tr!("Step {} · {}", i + 1, bg::short_title(&g.steps[i].title))
}

pub(crate) fn count(n: usize, one: &'static str, many: String) -> String {
    if n == 1 { one.to_string() } else { many }
}

/// What a step adds, in the same words on every row: "+3 gems · −2 gems · +6 points · 2 new items" (the first step
/// adds all it has).
fn step_summary(steps: &[Step], i: usize, passives: Option<String>) -> String {
    let step = &steps[i];
    let mut parts = Vec::new();
    if i == 0 {
        let mut seen = std::collections::HashSet::new();
        let gems = step.gem_names().into_iter().filter(|n| seen.insert(*n)).count();
        if gems > 0 {
            parts.push(count(gems, tr!("+1 gem"), tr!("+{} gems", gems)));
        }
        if let Some(text) = passives {
            parts.push(text);
        }
        if !step.items.is_empty() {
            parts.push(count(step.items.len(), tr!("1 new item"), tr!("{} new items", step.items.len())));
        }
    } else {
        let ch = bg::changes(steps.get(i - 1), step);
        if !ch.new_gems.is_empty() {
            parts.push(count(ch.new_gems.len(), tr!("+1 gem"), tr!("+{} gems", ch.new_gems.len())));
        }
        if !ch.gone_gems.is_empty() {
            parts.push(count(ch.gone_gems.len(), tr!("−1 gem"), tr!("−{} gems", ch.gone_gems.len())));
        }
        if let Some(text) = passives {
            parts.push(text);
        }
        if !ch.items.is_empty() {
            parts.push(count(ch.items.len(), tr!("1 new item"), tr!("{} new items", ch.items.len())));
        }
    }
    if parts.is_empty() { tr!("No change").to_string() } else { parts.join(" · ") }
}

/// A line of news in a tinted box (what the import did).
fn note_box(text: impl Into<SharedString>, color: u32) -> Div {
    div()
        .px(px(10.))
        .py(px(7.))
        .rounded(px(5.))
        .border_1()
        .border_color(rgba(theme::with_alpha(color, 0.35)))
        .bg(rgba(theme::with_alpha(color, 0.07)))
        .text_size(px(12.))
        .text_color(rgb(color))
        .child(text.into())
}

fn message_text(m: &GuideMessage) -> (String, u32) {
    match m {
        GuideMessage::Imported { name, steps, missing, changes } => {
            let mut t = match changes {
                None => tr!("Added {}: {} steps.", name, steps),
                Some(c) if c.is_empty() => tr!("{} is up to date: nothing changed since it was imported.", name),
                Some(c) => tr!("Updated {}: {}. The levels you set are kept.", name, changes_text(c)),
            };
            match missing {
                0 => {}
                1 => {
                    t.push(' ');
                    t.push_str(tr!("1 step has no level: set it in the step."));
                }
                n => {
                    t.push(' ');
                    t.push_str(&tr!("{} steps have no level: set them in their steps.", n));
                }
            }
            (t, if *missing > 0 { theme::warn() } else { theme::good() })
        }
        GuideMessage::Failed(e) => (e.clone(), theme::warn()),
    }
}

/// What an update changed: "2 steps changed, 1 new step, the notes".
fn changes_text(c: &GuideChanges) -> String {
    let mut parts = Vec::new();
    if !c.changed.is_empty() {
        parts.push(count(c.changed.len(), tr!("1 step changed"), tr!("{} steps changed", c.changed.len())));
    }
    if !c.added.is_empty() {
        parts.push(count(c.added.len(), tr!("1 new step"), tr!("{} new steps", c.added.len())));
    }
    if !c.removed.is_empty() {
        parts.push(count(c.removed.len(), tr!("1 step gone"), tr!("{} steps gone", c.removed.len())));
    }
    if c.notes {
        parts.push(tr!("new notes").to_string());
    }
    parts.join(", ")
}

/// What a pasted text is, before it is imported (nothing is downloaded for this).
fn hint_box(target: &Target) -> Option<Div> {
    let (site, title, body): (Site, String, &str) = match target {
        Target::Code(_) => (
            Site::Code,
            tr!("Path of Building code").to_string(),
            tr!("Pover reads its skill sets, passive trees and item sets, paired by name into steps."),
        ),
        Target::Raw { site, .. } => (
            *site,
            tr!("Path of Building build on {}", site.label()),
            tr!(
                "Pover downloads it when you click Import, and pairs its skill sets, passive trees and item sets by name into steps."
            ),
        ),
        Target::MaxrollGuide { .. } => (
            Site::Maxroll,
            tr!("Maxroll build guide").to_string(),
            tr!("Pover reads the guide's planner: gems, passives, gear and notes for each step."),
        ),
        Target::MaxrollPlanner { .. } => (
            Site::Maxroll,
            tr!("Maxroll planner").to_string(),
            tr!("Pover reads the planner: gems, passives, gear and notes for each step."),
        ),
        Target::Blocked(site) => {
            return Some(note_box(
                tr!(
                    "{} asks for a browser check, so Pover can't read the page. Open it in your browser, use its Path of Building export and paste that code here.",
                    site.label()
                ),
                theme::warn(),
            ));
        }
        Target::Unknown => return None,
    };
    Some(
        div()
            .flex()
            .items_start()
            .gap(px(10.))
            .px(px(10.))
            .py(px(8.))
            .rounded(px(5.))
            .border_1()
            .border_color(rgb(theme::accent_dim()))
            .bg(rgba(theme::with_alpha(theme::accent(), 0.05)))
            .child(site_tag(site).mt(px(1.)))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(title))
                    .child(small(body, theme::muted())),
            ),
    )
}

/// The levels of a step on a bar, the character on it: a mark at their level (at the edge when outside the
/// step's levels), and under the bar what that means ("you: 17 · 16 levels below this step"). `None` when the step has no end.
fn level_bar(start: u32, end: Option<u32>, level: Option<u32>) -> Option<Div> {
    let end = end.filter(|&e| e >= start)?;
    const BAR_W: f32 = 150.;
    let span = (end - start + 1) as f32;
    let pos = level.map(|l| ((l as f32 - start as f32 + 0.5) / span).clamp(0., 1.));
    let (color, said) = match level {
        Some(l) if l < start => {
            let n = start - l;
            (
                theme::warn(),
                Some(format!(
                    "{} · {}",
                    tr!("you: {}", l),
                    count(n as usize, tr!("1 level below this step"), tr!("{} levels below this step", n))
                )),
            )
        }
        Some(l) if l > end => (theme::muted(), Some(format!("{} · {}", tr!("you: {}", l), tr!("past this step")))),
        Some(l) => (theme::accent(), Some(tr!("you: {}", l))),
        None => (theme::faint(), None),
    };
    let inside = level.is_some_and(|l| (start..=end).contains(&l));
    let track =
        div()
            .relative()
            .w(px(BAR_W))
            .h(px(10.))
            .flex()
            .items_center()
            .child(div().w_full().h(px(4.)).rounded(px(2.)).bg(rgb(theme::raised())).children(
                pos.filter(|_| inside).map(|p| {
                    div().h_full().rounded(px(2.)).w(gpui::relative(p)).bg(rgba(theme::with_alpha(color, 0.6)))
                }),
            ))
            // The mark only inside the step: pinned to an end it would read as that level.
            .children(pos.filter(|_| inside).map(|p| {
                div()
                    .absolute()
                    .top(px(0.))
                    .left(px((p * BAR_W - 5.).clamp(0., BAR_W - 10.)))
                    .size(px(10.))
                    .rounded_full()
                    .border_2()
                    .border_color(rgb(theme::panel()))
                    .bg(rgb(color))
            }));
    Some(
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(3.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .font_family(theme::FONT_MONO)
                    .text_size(px(11.))
                    .text_color(rgb(theme::faint()))
                    .child(start.to_string())
                    .child(track)
                    .child(end.to_string()),
            )
            // In the header's own font: only the bar's level numbers are figures.
            .children(said.map(|t| small(t, color))),
    )
}

/// The first time, under the import: what following a guide gives, page and game, in three cards.
fn what_you_get() -> Div {
    let card = |glyph: &'static str, color: u32, title: &'static str, body: &'static str| {
        div()
            .flex_1()
            .min_w(px(0.))
            .flex()
            .flex_col()
            .gap(px(6.))
            .p(px(12.))
            .rounded(px(6.))
            .border_1()
            .border_color(rgb(theme::border()))
            .bg(rgb(theme::panel()))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().text_size(px(15.)).text_color(rgb(color)).child(glyph))
                    .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(title)),
            )
            .child(small(body, theme::muted()))
    };
    div().flex().flex_col().gap(px(8.)).pt(px(14.)).child(section_title(tr!("What you get"))).child(
        div()
            .flex()
            .gap(px(10.))
            .child(card(
                "◆",
                theme::good(),
                tr!("Each step's gems"),
                tr!("The gems a step adds marked NEW, the ones it drops, and a stash search that finds the new ones."),
            ))
            .child(card(
                "✦",
                theme::gold(),
                tr!("Its tree and gear"),
                tr!(
                    "The passives it takes on Path of Building's tree, its items in the inventory, the author's notes."
                ),
            ))
            .child(card(
                "▣",
                theme::accent(),
                tr!("In game"),
                tr!("A notice when your level reaches a new step, and the step's card on a key (Alt+B by default)."),
            )),
    )
}

pub(crate) fn you_badge(level: u32) -> Div {
    chip(tr!("YOU · {}", level), theme::accent()).flex_none().font_family(theme::FONT_MONO).text_size(px(10.))
}

pub(crate) fn new_tag() -> Div {
    chip(tr!("NEW"), theme::good()).flex_none().font_family(theme::FONT_MONO).text_size(px(9.5))
}

impl MainWindow {
    pub(crate) fn guide_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.guide_after_import(cx);
        let page = div().id("guide-page").size_full().overflow_y_scroll().p(px(10.)).flex().flex_col().gap(px(8.));
        if self.state.read(cx).guides.list.is_empty() {
            return page.child(self.guide_first(cx)).into_any_element();
        }
        // The step's room: the window less the sidebar, the page's padding, the steps and the
        // step's own padding; the tree takes the height left under the step's header, over its note and the next step.
        let size = window.viewport_size();
        let side = crate::ui::main_window::SIDEBAR_W;
        let width = (f32::from(size.width) - side - 20. - 270. - 10. - 2.).max(500.);
        let tree_h = (f32::from(size.height) - 36. - 24. - 20. - 120. - 160. - 216.).clamp(300., 620.);
        let steps = self.guide_steps(cx);
        let step = self.guide_step_view(width, tree_h, cx);
        // The steps and the step as tall as the page (at least): the step's panel keeps its height from step to step.
        page.child(div().flex().min_h(gpui::relative(1.)).gap(px(10.)).child(steps).child(step)).into_any_element()
    }

    /// On the Build page, over its stats, while it shows a guide's step (Open in Build): which step, and the way back
    /// to it on the Guide page. `None` otherwise.
    pub(crate) fn guide_build_strip(&mut self, cx: &mut Context<Self>) -> Option<Div> {
        let (name, title, i, n, end, range) = self.state.update(cx, |s, _| {
            let (g, i) = s.guide_opened_step()?;
            let end = bg::title_end(&g.steps[i]).or_else(|| bg::step_end(&g.steps, i)).or(g.steps[i].start());
            let range = level_range(&g.steps, i);
            Some((g.name.clone(), bg::short_title(&g.steps[i].title), i, g.steps.len(), end, range))
        })?;
        let mut what = tr!("Guide: {} · step {} of {}", title, i + 1, n);
        // The level its numbers are worked out at: the step's last, said against the levels the Guide page shows.
        if let Some(l) = end {
            let at = if range.contains('–') {
                tr!("calculated at level {} (the end of levels {})", l, range)
            } else {
                tr!("calculated at level {}", l)
            };
            what = format!("{what} · {at}");
        }
        Some(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(10.))
                .py(px(6.))
                .rounded(px(5.))
                .border_1()
                .border_color(rgba(theme::with_alpha(theme::accent(), 0.45)))
                .bg(rgba(theme::with_alpha(theme::accent(), 0.08)))
                .child(div().text_size(px(12.)).text_color(rgb(theme::accent())).child("⚑"))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .flex()
                        .flex_col()
                        .child(div().text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).child(what))
                        .child(small(
                            tr!("{}: these stats, tree and gear are this step's, not your character's.", name),
                            theme::muted(),
                        )),
                )
                .child(crate::ui::widgets::link(
                    "guide-strip-back",
                    tr!("Back to the guide"),
                    cx.listener(move |this, _, _, cx| {
                        this.tab = crate::ui::main_window::Tab::Guide;
                        this.pages.guide.step = Some(i);
                        cx.notify();
                    }),
                )),
        )
    }

    /// Once an import from the box is kept, the box empties and the menu closes.
    fn guide_after_import(&mut self, cx: &mut Context<Self>) {
        let s = self.state.read(cx);
        if !self.pages.guide.sent || s.guides.importing.is_some() {
            return;
        }
        let kept = matches!(s.guides.message, Some(GuideMessage::Imported { .. }));
        self.pages.guide.sent = false;
        if kept {
            self.set_query(LINK_KEY, "", cx);
            self.pages.guide.hint = None;
            self.pages.guide.menu = false;
            self.pages.guide.files = false;
            self.pages.guide.step = None;
        }
    }

    fn guide_import_typed(&mut self, cx: &mut Context<Self>) {
        let typed = self.query(LINK_KEY, cx).trim().to_string();
        if typed.is_empty() {
            return;
        }
        self.pages.guide.sent = true;
        self.state.update(cx, |s, cx| s.guide_import(&typed, cx));
    }

    /// The import box pressed Enter.
    pub(crate) fn guide_search_submitted(&mut self, key: &str, cx: &mut Context<Self>) {
        if key == LINK_KEY {
            self.guide_import_typed(cx);
        }
    }

    /// The import box: the input, what the text is, and what the import did.
    fn guide_import_box(&mut self, cx: &mut Context<Self>) -> Div {
        let input = self.search_input(LINK_KEY, tr!("Paste a build link or a Path of Building code"), cx);
        let typed = self.query(LINK_KEY, cx).trim().to_string();
        if !typed.is_empty() && self.pages.guide.hint.as_ref().is_none_or(|(t, _)| *t != typed) {
            self.pages.guide.hint = Some((typed.clone(), link::recognize(&typed)));
            // A new text: the last import's message is old news.
            self.state.update(cx, |s, cx| s.guide_clear_message(cx));
        }
        let s = self.state.read(cx);
        let importing = s.guides.importing.clone();
        let message = s.guides.message.as_ref().map(message_text);
        // The link of the guide followed: importing it again looks for a new version.
        let again = !typed.is_empty()
            && s.guide_followed().and_then(|g| g.source.link.as_deref()).is_some_and(|l| l.trim() == typed);
        let hint = self
            .pages
            .guide
            .hint
            .as_ref()
            .filter(|(t, _)| !typed.is_empty() && *t == typed)
            .and_then(|(_, t)| hint_box(t));
        let button: gpui::AnyElement = if importing.is_some() {
            button("guide-import", tr!("Importing…"), |_, _, _| {}).text_color(rgb(theme::faint())).into_any_element()
        } else {
            primary_button(
                "guide-import",
                if again { tr!("Import again") } else { tr!("Import") },
                cx.listener(|this, _, _, cx| this.guide_import_typed(cx)),
            )
            .into_any_element()
        };
        let status = match (importing, message) {
            (Some(site), _) => Some(note_box(
                if site.is_empty() {
                    tr!("Reading the build…").to_string()
                } else {
                    tr!("Downloading the build from {}…", site)
                },
                theme::info(),
            )),
            (None, Some((t, color))) => Some(note_box(t, color)),
            (None, None) if again => Some(note_box(
                tr!("This is the guide you follow: importing it again gets its newest version."),
                theme::info(),
            )),
            (None, None) => hint,
        };
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div().flex().items_center().gap(px(6.)).child(div().flex_1().min_w(px(0.)).child(input)).child(button),
            )
            .children(status)
    }

    /// The first time: what the page does, and the import box.
    fn guide_first(&mut self, cx: &mut Context<Self>) -> Div {
        let import = self.guide_import_box(cx);
        let files = self.pages.guide.files.then(|| self.guide_files_list(cx));
        let sites = [
            tr!("Path of Building codes"),
            "pobb.in",
            tr!("poe.ninja PoB links"),
            "Maxroll",
            "poe2db",
            "Pastebin (pastebin.com)",
            "Rentry (rentry.co)",
        ];
        div().w_full().flex().justify_center().pt(px(36.)).child(
            div()
                .w(px(640.))
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(
                    div()
                        .flex()
                        .justify_center()
                        .text_size(px(18.))
                        .font_weight(FontWeight::BOLD)
                        .child(tr!("Follow a build while you level")),
                )
                .child(div().w_full().text_center().text_size(px(12.)).text_color(rgb(theme::muted())).child(
                    tr!(
                        "Paste a link to a build guide or a Path of Building code. Pover reads the build's steps: the gems, passive tree and gear for each level range, and the author's notes. Your step follows your character's level."
                    ),
                ))
                .child(import)
                .child(section_title(tr!("Works with")))
                // The sources a link or code can come from, as a plain line: no box, so none reads as a button.
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(theme::muted()))
                        .child(sites.iter().map(|s| s.to_string()).collect::<Vec<_>>().join(" · ")),
                )
                .child(small(
                    tr!("For Mobalytics and poe.ninja character pages, use their Path of Building export and paste the code."),
                    theme::faint(),
                ))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(div().flex_1().h(px(1.)).bg(rgb(theme::border())))
                        .child(small(tr!("or"), theme::faint()))
                        .child(div().flex_1().h(px(1.)).bg(rgb(theme::border()))),
                )
                .child(div().flex().child(button(
                    "guide-files-open",
                    tr!("Pick one of your Path of Building builds…"),
                    cx.listener(|this, _, _, cx| this.guide_toggle_files(cx)),
                )))
                .children(files)
                .when(!self.pages.guide.files, |d| d.child(what_you_get())),
        )
    }

    fn guide_toggle_files(&mut self, cx: &mut Context<Self>) {
        self.pages.guide.files = !self.pages.guide.files;
        if self.pages.guide.files {
            self.state.update(cx, |s, _| s.pob_list_builds());
        }
        cx.notify();
    }

    /// The player's Path of Building builds: one picked becomes a guide.
    fn guide_files_list(&mut self, cx: &mut Context<Self>) -> Div {
        let filter_input = self.search_input(FILES_KEY, tr!("Filter builds…"), cx);
        let filter = self.query(FILES_KEY, cx).to_lowercase();
        let s = self.state.read(cx);
        let builds = s.pob.builds.clone();
        let dir = s.pob.builds_dir.as_ref().map(|d| d.display().to_string()).unwrap_or_default();
        let mut list = div().flex().flex_col().gap(px(1.));
        let shown = builds
            .iter()
            .enumerate()
            .filter(|(_, b)| {
                filter.is_empty()
                    || b.name.to_lowercase().contains(&filter)
                    || b.folder.to_lowercase().contains(&filter)
            })
            .take(40);
        for (i, b) in shown {
            let what = [
                b.ascendancy.clone().or(b.class.clone()),
                b.level.map(|l| tr!("level {}", l)),
                Some(saved_at(b.modified)).filter(|t| !t.is_empty()),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
            let label = if b.folder.is_empty() { b.name.clone() } else { format!("{} / {}", b.folder, b.name) };
            let path = b.path.clone();
            list = list.child(menu_row(
                ("guide-file", i),
                label,
                Some(what.into()),
                false,
                cx.listener(move |this, _, _, cx| {
                    let path = path.clone();
                    this.pages.guide.files = false;
                    this.pages.guide.menu = false;
                    this.pages.guide.step = None;
                    this.state.update(cx, |s, cx| s.guide_from_file(&path, None, cx));
                }),
            ));
        }
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .p(px(6.))
            .rounded(px(5.))
            .border_1()
            .border_color(rgb(theme::border()))
            .bg(rgb(theme::panel()))
            .child(div().px(px(4.)).child(small(
                tr!("A build with more than one skill set, passive tree or item set gives a step for each."),
                theme::faint(),
            )))
            .when(builds.is_empty(), |d| {
                d.child(
                    div().px(px(4.)).child(text(tr!("No build saved by Path of Building in {}", dir), theme::muted())),
                )
            })
            .when(builds.len() > 8, |d| d.child(filter_input))
            .child(list)
    }

    fn guide_toggle_menu(&mut self, cx: &mut Context<Self>) {
        let just_closed = self.pages.guide.menu_closed.is_some_and(|t| t.elapsed() < Duration::from_millis(300));
        self.pages.guide.menu = !self.pages.guide.menu && !just_closed;
        self.pages.guide.menu_closed = None;
        cx.notify();
    }

    fn guide_close_menu(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.pages.guide.menu) {
            self.pages.guide.menu_closed = Some(Instant::now());
            self.pages.guide.files = false;
        }
        cx.notify();
    }

    /// The build's menu: the guides, the import box, Update, the player's builds, Remove.
    fn guide_menu(&mut self, cx: &mut Context<Self>) -> Div {
        let import = self.guide_import_box(cx);
        let files = self.pages.guide.files.then(|| self.guide_files_list(cx));
        let armed = self.armed("guide-remove");
        let s = self.state.read(cx);
        let followed = s.guide_followed().map(|g| g.id.clone()).unwrap_or_default();
        let mut guides = div().flex().flex_col().gap(px(1.));
        for (i, g) in s.guides.list.iter().enumerate() {
            let on = g.id == followed;
            let from = match g.source.site {
                Site::Code => tr!("Path of Building code").to_string(),
                Site::PobFile => tr!("one of your Path of Building builds").to_string(),
                site => site.label().to_string(),
            };
            let sub = [
                from,
                count(g.steps.len(), tr!("1-step guide"), tr!("{}-step guide", g.steps.len())),
                imported_when(g.imported_ms),
            ]
            .into_iter()
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
            let id = g.id.clone();
            guides = guides.child(
                div()
                    .id(("guide-pick", i))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(8.))
                    .py(px(5.))
                    .rounded(px(4.))
                    .cursor_pointer()
                    .when(on, |d| d.bg(rgba(theme::with_alpha(theme::accent(), 0.12))))
                    .hover(|d| d.bg(rgb(theme::panel_hi())))
                    .child(class_badge(g, 24.))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(if on { theme::accent_hi() } else { theme::text() }))
                                    .child(g.name.clone()),
                            )
                            .child(small(sub, theme::faint()).truncate()),
                    )
                    .child(site_tag(g.source.site))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let id = id.clone();
                        this.pages.guide.step = None;
                        this.guide_close_menu(cx);
                        this.state.update(cx, |s, cx| {
                            s.guides.message = None;
                            s.guide_follow(&id, cx);
                        });
                    })),
            );
        }
        let current = s.guide_followed();
        let update = current.and_then(|g| {
            let label = update_label(g)?;
            let checked = (g.checked_ms > 0).then(|| checked_when(g.checked_ms));
            Some((g.id.clone(), label, checked))
        });
        let remove_id = current.map(|g| g.id.clone()).unwrap_or_default();
        let separator = || div().h(px(1.)).my(px(4.)).bg(rgb(theme::border()));
        let mut menu = menu_panel()
            .w(px(480.))
            .occlude()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| this.guide_close_menu(cx)))
            .child(div().px(px(8.)).pt(px(2.)).child(section_title(tr!("Your guides"))))
            .child(guides)
            .child(separator())
            // Another build: the guide followed is in the list above, its update in the row below.
            .child(div().px(px(8.)).child(section_title(tr!("Import another build: link or code"))))
            .child(div().px(px(8.)).pb(px(4.)).child(import))
            .child(separator());
        if let Some((id, label, checked)) = update {
            menu = menu.child(menu_row(
                "guide-update",
                format!("↻  {label}"),
                checked.map(SharedString::from),
                false,
                cx.listener(move |this, _, _, cx| {
                    let id = id.clone();
                    this.guide_close_menu(cx);
                    this.state.update(cx, |s, cx| s.guide_update(&id, cx));
                }),
            ));
        }
        menu.child(menu_row(
            "guide-files-open",
            tr!("Pick one of your Path of Building builds…"),
            None,
            self.pages.guide.files,
            cx.listener(|this, _, _, cx| this.guide_toggle_files(cx)),
        ))
        .children(files)
        .child(
            div()
                .id("guide-remove")
                .min_h(px(26.))
                .px(px(8.))
                .flex()
                .items_center()
                .rounded(px(4.))
                .cursor_pointer()
                .hover(|d| d.bg(rgb(theme::panel_hi())))
                .text_size(px(12.))
                .text_color(rgb(theme::danger()))
                .when(armed, |d| d.font_weight(FontWeight::SEMIBOLD))
                .child(if armed { tr!("Click again to remove it") } else { tr!("Remove this guide") })
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.confirmed("guide-remove", cx) {
                        let id = remove_id.clone();
                        this.pages.guide.step = None;
                        this.guide_close_menu(cx);
                        this.state.update(cx, |s, cx| s.guide_remove(&id, cx));
                    }
                })),
        )
    }

    /// The build's header and its steps, the character's marked.
    fn guide_steps(&mut self, cx: &mut Context<Self>) -> Div {
        let menu = self.pages.guide.menu.then(|| self.guide_menu(cx));
        let s = self.state.read(cx);
        let Some(g) = s.guide_followed() else { return div() };
        let level = s.game.char_level;
        let now = s.guide_step_now();
        let picked = self.pages.guide.step.filter(|&i| i < g.steps.len()).or(now).unwrap_or(0);
        let open = self.pages.guide.menu;
        let check = update_label(g).map(|l| (g.id.clone(), l));
        // The steps the last update changed or added.
        let updated: Vec<&str> = match &s.guides.message {
            Some(GuideMessage::Imported { changes: Some(c), .. }) => {
                c.changed.iter().chain(&c.added).map(String::as_str).collect()
            }
            _ => Vec::new(),
        };
        let header: Stateful<Div> = div()
            .id("guide-build")
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(10.))
            .py(px(8.))
            .rounded_t(px(6.))
            .cursor_pointer()
            .hover(|d| d.bg(rgb(theme::panel_hi())))
            .child(class_badge(g, 28.))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(div().truncate().text_size(px(14.)).font_weight(FontWeight::BOLD).child(g.name.clone()))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(site_tag(g.source.site))
                            .child(small(imported_when(g.imported_ms), theme::faint())),
                    ),
            )
            .when_some(check.clone(), |d, (id, label)| {
                let busy = s.guides.importing.is_some();
                d.child(div().id("guide-check-tip").tooltip(crate::ui::widgets::tip(vec![label.into()])).child(
                    icon_button(
                        "guide-check",
                        "↻",
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            if !busy {
                                let id = id.clone();
                                this.state.update(cx, |s, cx| s.guide_update(&id, cx));
                            }
                        }),
                    ),
                ))
            })
            .child(div().flex_none().text_size(px(10.)).text_color(rgb(theme::muted())).child(if open {
                "▲"
            } else {
                "▼"
            }))
            .on_click(cx.listener(|this, _, _, cx| this.guide_toggle_menu(cx)));
        // What the import (or Update) is doing, while the menu is closed.
        let status = if open {
            None
        } else if let Some(site) = s.guides.importing.clone() {
            Some(note_box(
                if site.is_empty() {
                    tr!("Reading the build…").to_string()
                } else {
                    tr!("Downloading the build from {}…", site)
                },
                theme::info(),
            ))
        } else if let Some(m) = s.guides.message.as_ref() {
            let (t, c) = message_text(m);
            Some(note_box(t, c))
        } else if crate::state::Pover::guide_file_newer(g) {
            let id = g.id.clone();
            Some(
                note_box(tr!("Path of Building saved this build after Pover read it."), theme::info()).child(
                    crate::ui::widgets::link(
                        "guide-file-again",
                        tr!("Read it again"),
                        cx.listener(move |this, _, _, cx| {
                            let id = id.clone();
                            this.state.update(cx, |s, cx| s.guide_update(&id, cx));
                        }),
                    )
                    .mt(px(3.)),
                ),
            )
        } else {
            None
        };
        // A new character: back to step 1, waiting for it to level up (and undo while it hasn't).
        let start_over = div()
            .px(px(12.))
            .py(px(8.))
            .border_t_1()
            .border_color(rgb(theme::border()))
            .when(s.new_character.is_some(), |d| {
                // The text in the body colour, the box's tint saying it's a notice: all in link blue it read as one big
                // link, and Undo (its one action, a button) didn't stand out.
                d.child(
                    div()
                        .px(px(10.))
                        .py(px(7.))
                        .rounded(px(5.))
                        .border_1()
                        .border_color(rgba(theme::with_alpha(theme::info(), 0.35)))
                        .bg(rgba(theme::with_alpha(theme::info(), 0.07)))
                        .flex()
                        .flex_col()
                        .items_start()
                        .gap(px(6.))
                        .child(text(
                            tr!("Waiting for a new character: the guide is at step 1 and follows the next character to level up."),
                            theme::text(),
                        ))
                        .child(button(
                            "guide-start-over-undo",
                            tr!("Undo"),
                            cx.listener(|this, _, _, cx| {
                                this.pages.guide.step = None;
                                this.state.update(cx, |s, cx| s.guide_start_over_undo(cx));
                            }),
                        )),
                )
            })
            .when(s.new_character.is_none(), |d| {
                d.child(
                    div()
                        .id("guide-start-over-tip")
                        .tooltip(crate::ui::widgets::tip(vec![
                            tr!("Back to step 1 for a new character: Pover stops following the character you play and waits for the next one to level up.").into(),
                        ]))
                        .child(button(
                            "guide-start-over",
                            tr!("↺ Start over for a new character"),
                            cx.listener(|this, _, _, cx| {
                                this.pages.guide.step = None;
                                this.state.update(cx, |s, cx| s.guide_start_over(cx));
                            }),
                        )),
                )
            });
        // In game: the notices, and the key that shows the step.
        let key = s.config.hotkeys.build_step.trim().to_string();
        let in_game = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .px(px(12.))
            .py(px(8.))
            .border_t_1()
            .border_color(rgb(theme::border()))
            .child(crate::ui::widgets::toggle(
                "guide-notices",
                tr!("Notices in game"),
                s.config.build_guide.notices,
                crate::ui::main_window::flip(&self.state, |c| &mut c.build_guide.notices),
            ))
            .when(!key.is_empty(), |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            div()
                                .px(px(5.))
                                .rounded(px(3.))
                                .border_1()
                                .border_color(rgb(theme::border_hi()))
                                .font_family(theme::FONT_MONO)
                                .text_size(px(10.5))
                                .text_color(rgb(theme::text()))
                                .child(key),
                        )
                        .child(small(tr!("shows the step in game"), theme::faint())),
                )
            });
        let mut list = div().flex().flex_col().pb(px(6.));
        let mut group: Option<&str> = None;
        for (i, st) in g.steps.iter().enumerate() {
            // Levels the author's steps skip (Act 4 ends at 47, the maps start at 65): said, so the ranges don't
            // read as a mistake.
            if let Some(prev) = i.checked_sub(1)
                && let (Some(end), Some(start)) = (bg::title_end(&g.steps[prev]), st.start())
                && start > end + 1
            {
                list = list.child(
                    div().px(px(12.)).py(px(3.)).text_size(px(11.)).text_color(rgb(theme::faint())).child(tr!(
                        "Levels {}–{}: no step in this guide",
                        end + 1,
                        start - 1
                    )),
                );
            }
            if !st.group.is_empty() && group != Some(st.group.as_str()) {
                list = list.child(div().px(px(12.)).pt(px(10.)).pb(px(4.)).child(section_title(st.group.clone())));
                group = Some(st.group.as_str());
            }
            let on = i == picked;
            let you = now == Some(i);
            let done = now.is_some_and(|n| bg::step_done(&g.steps, i, n));
            let missing = st.start().is_none();
            let summary = if missing {
                tr!("Level not set: open the step to set it").to_string()
            } else {
                step_summary(&g.steps, i, crate::ui::guide_game::passive_text(s, g, i))
            };
            list = list.child(
                div()
                    .id(("guide-step", i))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(12.))
                    .py(px(7.))
                    .cursor_pointer()
                    .border_l_2()
                    .border_color(rgba(if on { theme::with_alpha(theme::accent(), 1.) } else { 0 }))
                    .when(on, |d| d.bg(rgba(theme::with_alpha(theme::accent(), 0.10))))
                    .hover(|d| d.bg(rgb(theme::panel_hi())))
                    .child(
                        div()
                            .w(px(14.))
                            .flex_none()
                            .font_family(theme::FONT_MONO)
                            .text_size(px(11.))
                            .text_color(rgb(if done { theme::good() } else { theme::faint() }))
                            .child(if done { "✓".to_string() } else { (i + 1).to_string() }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .flex_col()
                            .gap(px(1.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(px(13.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(if done && !on { theme::muted() } else { theme::text() }))
                                            .child(bg::short_title(&st.title)),
                                    )
                                    .when_some(level.filter(|_| you), |d, l| d.child(you_badge(l)))
                                    .when(updated.contains(&st.title.as_str()), |d| {
                                        d.child(
                                            chip(tr!("UPDATED"), theme::info())
                                                .flex_none()
                                                .font_family(theme::FONT_MONO)
                                                .text_size(px(9.5)),
                                        )
                                    }),
                            )
                            // Wraps to a second line rather than losing its last count, and only between counts
                            // ("+2 ascendancy" stays whole); spaced apart, no dot that could end a line.
                            .child({
                                // A level the author left out is no warning (yellow says "under-levelled"): grey.
                                let color = theme::muted();
                                let parts: Vec<String> = if missing {
                                    vec![summary]
                                } else {
                                    summary.split(" · ").map(str::to_string).collect()
                                };
                                div().flex().flex_wrap().gap_x(px(9.)).children(
                                    parts
                                        .into_iter()
                                        .map(move |p| small(p, color).when(!missing, |d| d.whitespace_nowrap())),
                                )
                            }),
                    )
                    // A step with no level: a dash in the level column (its line under the name says why).
                    .child(
                        div()
                            .flex_none()
                            .font_family(theme::FONT_MONO)
                            .text_size(px(11.))
                            .text_color(rgb(if missing { theme::faint() } else { theme::muted() }))
                            .child(if missing { "–".to_string() } else { level_range(&g.steps, i) }),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.pages.guide.step = Some(i);
                        cx.notify();
                    })),
            );
        }
        div()
            .w(px(270.))
            .flex_none()
            .flex()
            .flex_col()
            .rounded(px(6.))
            .border_1()
            .border_color(rgb(theme::border()))
            .bg(rgb(theme::panel()))
            .child(dropdown(header, menu))
            .children(status.map(|b| div().px(px(8.)).pb(px(6.)).child(b)))
            .child(div().h(px(1.)).bg(rgb(theme::border())))
            .child(list)
            .child(start_over)
            .child(in_game)
    }

    /// The step picked: its levels (set by the player when the guide has none), then what it has.
    fn guide_step_view(&mut self, width: f32, tree_h: f32, cx: &mut Context<Self>) -> Div {
        let s = self.state.read(cx);
        let Some(g) = s.guide_followed().cloned() else { return div() };
        let g = &g;
        let level = s.game.char_level;
        let now = s.guide_step_now();
        let n = g.steps.len();
        let i = self.pages.guide.step.filter(|&i| i < n).or(now).unwrap_or(0);
        let Some(step) = g.steps.get(i) else { return div() };
        let id = g.id.clone();
        // The guide's own step, named by its author ("Act 3" is a level band, not the game's act).
        let title = step_name(g, i);
        let mut sub = if step.start().is_some() {
            // The title already says which step ("Step 3 · Act 3"): not again here.
            tr!("Levels {}", level_range(&g.steps, i))
        } else {
            tr!("Step {} of {}", i + 1, n)
        };
        if !step.group.is_empty() {
            sub.push_str(" · ");
            sub.push_str(&step.group);
        }
        let start = step.start();
        let end = bg::title_end(step).or_else(|| bg::step_end(&g.steps, i));
        let (own, theirs) = (step.level_set, step.level);
        let you = now == Some(i);

        // The level it starts at: the guide's (faint in the box), or the player's.
        let key = format!("guide-lv:{id}:{i}");
        let hint = theirs.map(|l| l.to_string()).unwrap_or_else(|| "?".into());
        let state_id = id.clone();
        let input = self.input(
            key.clone(),
            &hint,
            &own.map(|l| l.to_string()).unwrap_or_default(),
            Box::new(move |s, t| s.guide_set_level(&state_id, i, t.trim().parse().ok())),
            cx,
        );
        // Beside the box only when it says something: the guide's own value needs no words (its hover says it).
        let from = match (own, theirs) {
            (Some(_), Some(l)) => Some(small(tr!("yours; the guide says {}", l), theme::faint())),
            (Some(_), None) => Some(small(tr!("yours"), theme::faint())),
            (None, Some(_)) => None,
            (None, None) => {
                Some(small(tr!("The guide doesn't say: type the level this step starts at."), theme::warn()))
            }
        };
        let reset_id = id.clone();
        let reset = own.is_some().then(|| {
            crate::ui::widgets::link(
                "guide-lv-reset",
                tr!("Use the guide's"),
                cx.listener(move |this, _, _, cx| {
                    this.set_input_text(&key, "", cx);
                    this.state.update(cx, |s, cx| {
                        s.guide_set_level(&reset_id, i, None);
                        cx.notify();
                    });
                }),
            )
        });
        let nav = |id: &'static str, glyph: &'static str, to: Option<usize>, cx: &mut Context<Self>| {
            let b = icon_button(
                id,
                glyph,
                cx.listener(move |this, _, _, cx| {
                    if let Some(to) = to {
                        this.pages.guide.step = Some(to);
                        cx.notify();
                    }
                }),
            );
            div()
                .border_1()
                .border_color(rgb(theme::border_hi()))
                .rounded(px(4.))
                .when(to.is_none(), |d| d.opacity(0.4))
                .child(b)
        };
        let bar = start.and_then(|st| level_bar(st, end, level));
        let prev = nav("guide-prev", "‹", i.checked_sub(1), cx);
        let next = nav("guide-next", "›", (i + 1 < n).then_some(i + 1), cx);
        let header = div()
            .flex()
            .items_center()
            .gap(px(14.))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(div().truncate().text_size(px(17.)).font_weight(FontWeight::BOLD).child(title))
                    // The level it starts at, in the step's own line: a small box to change it.
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(6.))
                            .child(small(sub, theme::muted()))
                            // The dot its own piece: the row's gap on both sides of it, never two spaces on one.
                            .child(small("·", theme::faint()))
                            .child(small(tr!("Starts at level"), theme::muted()))
                            // A box to type in, said so (a pencil beside it): it read as a plain value, and it's
                            // what moves the guide on to this step.
                            .child(
                                div()
                                    .id("guide-lv-box")
                                    .flex()
                                    .items_center()
                                    .gap(px(4.))
                                    .tooltip(tip(vec![
                                        tr!("The guide moves on to this step when your character reaches this level. Type yours to change it.")
                                            .into(),
                                    ]))
                                    .child(div().w(px(48.)).child(input))
                                    .child(small("✎", theme::muted())),
                            )
                            .children(from)
                            .children(reset),
                    ),
            )
            // The character on the step's bar; a step with no end has no bar, the badge then.
            .map(|d| match bar {
                Some(b) => d.child(b),
                None => d.when_some(level.filter(|_| you), |d, l| d.child(you_badge(l))),
            })
            // Browsing another step: the way back to the player's.
            .when_some(now.filter(|&k| k != i), |d, k| {
                // Set apart from the bar's yellow line: side by side they read as one sentence.
                d.child(div().ml(px(14.)).pl(px(14.)).border_l_1().border_color(rgb(theme::border())).child(crate::ui::widgets::link(
                    "guide-back",
                    tr!("Back to my step: {}", step_name(g, k)),
                    cx.listener(move |this, _, _, cx| {
                        this.pages.guide.step = Some(k);
                        cx.notify();
                    }),
                )))
            })
            .child(div().flex().gap(px(4.)).child(prev).child(next));
        let body = self.guide_step_body(g, i, width, tree_h, cx);
        let drawer = self.guide_notes_drawer(g, i, cx);
        div()
            .relative()
            .flex_1()
            .min_w(px(0.))
            .flex()
            .flex_col()
            .rounded(px(6.))
            .border_1()
            .border_color(rgb(theme::border()))
            .bg(rgb(theme::panel()))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .px(px(14.))
                    .pt(px(12.))
                    .pb(px(10.))
                    .border_b_1()
                    .border_color(rgb(theme::border()))
                    .child(header),
            )
            .child(body.flex_1())
            .children(drawer)
    }

    /// Debug demo: "guide" shows a made-up build imported, at level 31; "guide-menu" with its menu open and a link
    /// pasted; "guide-empty" the first time, a Maxroll guide link pasted; "guide-new" started over, waiting for a new
    /// character.
    #[cfg(debug_assertions)]
    pub(crate) fn guide_demo(&mut self, page: &str, cx: &mut Context<Self>) {
        self.state.update(cx, |s, cx| {
            s.game.char_level = Some(31);
            if page != "guide-empty" && s.guides.list.is_empty() {
                s.guide_demo(DEMO_BUILD, cx);
            }
        });
        let pasted = match page {
            "guide-empty" => Some("https://maxroll.gg/poe2/build-guides/demo-amazon-leveling-guide"),
            // Another build than the one followed: the menu imports a new guide.
            "guide-menu" => Some("https://pobb.in/Qm7xT2pLk"),
            _ => None,
        };
        if let Some(p) = pasted {
            self.search_input(LINK_KEY, "", cx);
            self.set_query(LINK_KEY, p, cx);
        }
        self.pages.guide.menu = page == "guide-menu";
        self.pages.guide.notes = page == "guide-notes";
        // Act 3 (the game's own level may say another).
        self.pages.guide.step = (page != "guide-empty").then_some(2);
        if page == "guide-new" {
            self.pages.guide.step = None;
            // Once the log is read (as a player presses it): the character left behind is then known by name, and
            // the log's own level-ups of it are ignored.
            let state = self.state.clone();
            cx.spawn(async move |_, cx| {
                cx.background_executor().timer(std::time::Duration::from_millis(1500)).await;
                let _ = state.update(cx, |s, cx| s.guide_start_over(cx));
            })
            .detach();
        }
        if page == "guide-unique" {
            self.pages.guide.item = Some((2, "Boots".into()));
        }
        // Act 3 opened on the Build page, its tree shown.
        if page == "guide-open" {
            let opened = self.state.update(cx, |s, cx| {
                let id = s.guides.list.first().map(|g| g.id.clone()).unwrap_or_default();
                s.guide_open_in_build(&id, 2, cx)
            });
            if opened {
                self.tab = crate::ui::main_window::Tab::Build;
                self.pages.pob_view = crate::ui::build::BuildView::Tree;
            }
        }
    }
}

/// A made-up build for the debug demo (the game's gem and item names).
#[cfg(debug_assertions)]
pub(crate) const DEMO_BUILD: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<PathOfBuilding2>
  <Build level="70" targetVersion="0_1" className="Huntress" ascendClassName="Amazon" mainSocketGroup="1"/>
  <Skills activeSkillSet="3">
    <SkillSet id="1" title="Act 1">
      <Skill enabled="true"><Gem nameSpec="Lightning Spear" skillId="LightningSpearPlayer" gemId="Metadata/Items/Gems/SkillGemLightningSpear" level="3" quality="0" enabled="true"/><Gem nameSpec="Rapid Attacks I" skillId="SupportRapidAttacksPlayer" gemId="Metadata/Items/Gems/SkillGemRapidAttacksSupport" level="1" quality="0" enabled="true"/></Skill>
      <Skill enabled="true"><Gem nameSpec="Twister" skillId="TwisterPlayer" gemId="Metadata/Items/Gems/SkillGemTwister" level="2" quality="0" enabled="true"/><Gem nameSpec="Pierce I" skillId="SupportPiercePlayer" gemId="Metadata/Items/Gems/SkillGemPierceSupport" level="1" quality="0" enabled="true"/></Skill>
      <Skill enabled="true"><Gem nameSpec="Whirling Slash" skillId="WhirlingSlashPlayer" gemId="Metadata/Items/Gems/SkillGemWhirlingSlash" level="2" quality="0" enabled="true"/></Skill>
    </SkillSet>
    <SkillSet id="2" title="Act 2">
      <Skill enabled="true"><Gem nameSpec="Lightning Spear" skillId="LightningSpearPlayer" gemId="Metadata/Items/Gems/SkillGemLightningSpear" level="8" quality="0" enabled="true"/><Gem nameSpec="Rapid Attacks I" skillId="SupportRapidAttacksPlayer" gemId="Metadata/Items/Gems/SkillGemRapidAttacksSupport" level="1" quality="0" enabled="true"/><Gem nameSpec="Elemental Penetration" skillId="SupportElementalPenetrationPlayer" gemId="Metadata/Items/Gems/SkillGemElementalPenetrationSupport" level="1" quality="0" enabled="true"/></Skill>
      <Skill enabled="true"><Gem nameSpec="Twister" skillId="TwisterPlayer" gemId="Metadata/Items/Gems/SkillGemTwister" level="6" quality="0" enabled="true"/><Gem nameSpec="Pierce I" skillId="SupportPiercePlayer" gemId="Metadata/Items/Gems/SkillGemPierceSupport" level="1" quality="0" enabled="true"/></Skill>
      <Skill enabled="true"><Gem nameSpec="Whirling Slash" skillId="WhirlingSlashPlayer" gemId="Metadata/Items/Gems/SkillGemWhirlingSlash" level="6" quality="0" enabled="true"/></Skill>
      <Skill enabled="true"><Gem nameSpec="Herald of Thunder" skillId="HeraldOfThunderPlayer" gemId="Metadata/Items/Gems/SkillGemHeraldOfThunder" level="5" quality="0" enabled="true"/></Skill>
    </SkillSet>
    <SkillSet id="3" title="Act 3">
      <Skill enabled="true"><Gem nameSpec="Lightning Spear" skillId="LightningSpearPlayer" gemId="Metadata/Items/Gems/SkillGemLightningSpear" level="11" quality="0" enabled="true"/><Gem nameSpec="Rapid Attacks I" skillId="SupportRapidAttacksPlayer" gemId="Metadata/Items/Gems/SkillGemRapidAttacksSupport" level="1" quality="0" enabled="true"/><Gem nameSpec="Elemental Penetration" skillId="SupportElementalPenetrationPlayer" gemId="Metadata/Items/Gems/SkillGemElementalPenetrationSupport" level="1" quality="0" enabled="true"/><Gem nameSpec="Chain I" skillId="SupportChainPlayer" gemId="Metadata/Items/Gems/SkillGemChainSupport" level="1" quality="0" enabled="true"/></Skill>
      <Skill enabled="true"><Gem nameSpec="Fangs of Frost" skillId="FangsOfFrostPlayer" gemId="Metadata/Items/Gems/SkillGemFangsOfFrost" level="9" quality="0" enabled="true"/><Gem nameSpec="Momentum" skillId="SupportMomentumPlayer" gemId="Metadata/Items/Gems/SkillGemMomentumSupport" level="1" quality="0" enabled="true"/></Skill>
      <Skill enabled="true"><Gem nameSpec="Herald of Thunder" skillId="HeraldOfThunderPlayer" gemId="Metadata/Items/Gems/SkillGemHeraldOfThunder" level="8" quality="0" enabled="true"/></Skill>
      <Skill enabled="true"><Gem nameSpec="Rake" skillId="RakePlayer" gemId="Metadata/Items/Gems/SkillGemRake" level="6" quality="0" enabled="true"/></Skill>
    </SkillSet>
    <SkillSet id="4" title="Act 4 (lvl 36-47)">
      <Skill enabled="true"><Gem nameSpec="Lightning Spear" skillId="LightningSpearPlayer" gemId="Metadata/Items/Gems/SkillGemLightningSpear" level="14" quality="0" enabled="true"/><Gem nameSpec="Rapid Attacks I" skillId="SupportRapidAttacksPlayer" gemId="Metadata/Items/Gems/SkillGemRapidAttacksSupport" level="1" quality="0" enabled="true"/><Gem nameSpec="Elemental Penetration" skillId="SupportElementalPenetrationPlayer" gemId="Metadata/Items/Gems/SkillGemElementalPenetrationSupport" level="1" quality="0" enabled="true"/><Gem nameSpec="Chain I" skillId="SupportChainPlayer" gemId="Metadata/Items/Gems/SkillGemChainSupport" level="1" quality="0" enabled="true"/></Skill>
      <Skill enabled="true"><Gem nameSpec="Wind Serpent's Fury" skillId="WindSerpentsFuryPlayer" gemId="Metadata/Items/Gems/SkillGemWindSerpentsFury" level="12" quality="0" enabled="true"/><Gem nameSpec="Lightning Exposure" skillId="SupportLightningExposurePlayer" gemId="Metadata/Items/Gems/SkillGemLightningExposureSupport" level="1" quality="0" enabled="true"/></Skill>
      <Skill enabled="true"><Gem nameSpec="Herald of Thunder" skillId="HeraldOfThunderPlayer" gemId="Metadata/Items/Gems/SkillGemHeraldOfThunder" level="11" quality="0" enabled="true"/></Skill>
    </SkillSet>
    <SkillSet id="5" title="Early maps">
      <Skill enabled="true"><Gem nameSpec="Lightning Spear" skillId="LightningSpearPlayer" gemId="Metadata/Items/Gems/SkillGemLightningSpear" level="18" quality="0" enabled="true"/><Gem nameSpec="Elemental Penetration" skillId="SupportElementalPenetrationPlayer" gemId="Metadata/Items/Gems/SkillGemElementalPenetrationSupport" level="1" quality="0" enabled="true"/><Gem nameSpec="Chain I" skillId="SupportChainPlayer" gemId="Metadata/Items/Gems/SkillGemChainSupport" level="1" quality="0" enabled="true"/></Skill>
      <Skill enabled="true"><Gem nameSpec="Wind Serpent's Fury" skillId="WindSerpentsFuryPlayer" gemId="Metadata/Items/Gems/SkillGemWindSerpentsFury" level="16" quality="0" enabled="true"/><Gem nameSpec="Lightning Exposure" skillId="SupportLightningExposurePlayer" gemId="Metadata/Items/Gems/SkillGemLightningExposureSupport" level="1" quality="0" enabled="true"/></Skill>
    </SkillSet>
    <SkillSet id="6" title="Bossing">
      <Skill enabled="true"><Gem nameSpec="Wind Serpent's Fury" skillId="WindSerpentsFuryPlayer" gemId="Metadata/Items/Gems/SkillGemWindSerpentsFury" level="18" quality="0" enabled="true"/><Gem nameSpec="Lightning Exposure" skillId="SupportLightningExposurePlayer" gemId="Metadata/Items/Gems/SkillGemLightningExposureSupport" level="1" quality="0" enabled="true"/></Skill>
    </SkillSet>
  </Skills>
  <Tree activeSpec="3">
    <Spec title="Act 1" treeVersion="0_5" classId="8" ascendClassId="0" nodes="13828,1140,15507,48401,35987,56651,35234,6789,4313,28992"/>
    <Spec title="Act 2" treeVersion="0_5" classId="8" ascendClassId="0" nodes="13828,1140,15507,48401,35987,56651,35234,6789,4313,28992,19470,10053,29582,19104"/>
    <Spec title="Act 3" treeVersion="0_5" classId="8" ascendClassId="1" ascendancyInternalId="Huntress1" nodes="13828,1140,15507,48401,35987,56651,35234,6789,4313,28992,19470,10053,29582,19104,29843,20831,55397,44527,13783,30695,41736,2702,3065"><WeaponSet1 nodes="13783,30695"/><WeaponSet2 nodes="29843,20831"/></Spec>
  </Tree>
  <Notes>
^xE8B04ALevelling^7
Start with Twister and Whirling Slash: your spear does the work until ^x7CC4FFLightning Spear^7 at level 8. Pick up every ^x4ADE80movement speed^7 boots you see.

^xE8B04AAct 3^7
Pick up ^x7CC4FFFangs of Frost^7 after the first Act 3 town and use it for the Jungle bosses; Lightning Spear stays your clear skill.
- Link ^x7CC4FFChain I^7 to Lightning Spear as soon as you have it.
- Your first ascendancy points go in ^xB79CFFMystic Harvest^7.
- Cap your ^xFACC15lightning resistance^7 before the Act 3 boss.

^xE8B04AGem links^7
Lightning Spear: Rapid Attacks, Elemental Penetration, Chain.
Wind Serpent's Fury: Lightning Exposure, from Act 4.

^xE8B04AGear priorities^7
- Spear: added lightning damage, attack speed.
- Evasion armour with life; resistances on jewellery.
  </Notes>
  <Items activeItemSet="1">
    <Item id="1">
Rarity: RARE
Dread Shroud
Quilted Vest
Implicits: 0
31% increased Evasion Rating
+64 to maximum Life
+22% to Lightning Resistance
+18% to Cold Resistance
    </Item>
    <Item id="2">
Rarity: MAGIC
Shining Iron Ring of the Fox
Implicits: 1
+15 to maximum Mana
+12 to Dexterity
    </Item>
    <Item id="3">
Rarity: NORMAL
Hardwood Spear
    </Item>
    <Item id="4">
Rarity: UNIQUE
Wanderlust
Rawhide Boots
Implicits: 0
+5 to Dexterity
+20 to maximum Mana
10% increased Movement Speed
    </Item>
    <Item id="5">
Rarity: MAGIC
Rawhide Belt of the Whelping
Implicits: 1
Flasks gain 0.17 charges per Second
+18 to maximum Life
    </Item>
    <Item id="6">
Rarity: NORMAL
Suede Bracers
    </Item>
    <Item id="7">
Rarity: NORMAL
Shabby Hood
    </Item>
    <Item id="9">
Rarity: RARE
Storm Thirst
Barbed Spear
Implicits: 0
68% increased Physical Damage
Adds 3 to 52 Lightning Damage
+14 to Dexterity
10% increased Attack Speed
    </Item>
    <Item id="8">
Rarity: MAGIC
Crimson Amulet of the Brute
Implicits: 1
2 Life Regeneration per second
+9 to Strength
    </Item>
    <ItemSet id="1" title="Act 1">
      <Slot name="Weapon 1" itemId="3"/>
      <Slot name="Gloves" itemId="6"/>
      <Slot name="Helmet" itemId="7"/>
      <Slot name="Belt" itemId="5"/>
    </ItemSet>
    <ItemSet id="2" title="Act 3">
      <Slot name="Weapon 1" itemId="9"/>
      <Slot name="Gloves" itemId="6"/>
      <Slot name="Helmet" itemId="7"/>
      <Slot name="Belt" itemId="5"/>
      <Slot name="Body Armour" itemId="1"/>
      <Slot name="Ring 1" itemId="2"/>
      <Slot name="Boots" itemId="4"/>
      <Slot name="Amulet" itemId="8"/>
    </ItemSet>
  </Items>
</PathOfBuilding2>"#;
