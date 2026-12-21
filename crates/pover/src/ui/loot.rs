//! Loot filter page: a filter the player already uses (NeverSink's, made on FilterBlade) imported from the game's
//! folder, its tiers edited (a base moved to another tier, a tier shown or hidden, a tier's look), and saved where
//! the game reads filters. The item copied last shows what the filter does with it.

use std::collections::HashMap;
use std::path::PathBuf;

use gpui::prelude::FluentBuilder;
use gpui::{
    Context, Div, ElementId, FontWeight, InteractiveElement, IntoElement, ObjectFit, ParentElement, Rgba, SharedString,
    StatefulInteractiveElement, Styled, StyledImage, div, img, px, rgb, rgba,
};
use pover_core::filter::{self, Change, FilterFile, Style, Tier, TierList, Visibility};
use pover_core::inventory;
use pover_core::tr;

use crate::images::Picture;
use crate::state::Pover;
use crate::theme;
use crate::ui::main_window::MainWindow;
use crate::ui::widgets::{
    button, chip, icon_button, link, menu_row, panel, primary_button, section_title, tip, toggle,
};
use crate::win32::shell::local_time;
use crate::win32::window::open_external;

thread_local! {
    /// The filter card opened past its one line (Import another, the folder, the notes).
    static CARD_OPEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The "made before 1.0" warning put away, for the filter of this name.
    static OLD_DISMISSED: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

fn small(text: impl Into<SharedString>, color: u32) -> Div {
    div().text_size(px(11.)).text_color(rgb(color)).child(text.into())
}

fn note(text: impl Into<SharedString>, color: u32) -> Div {
    div().text_size(px(12.)).text_color(rgb(color)).child(text.into())
}

/// A filter colour on screen.
fn colour(c: [u8; 4]) -> Rgba {
    rgba(u32::from_be_bytes(c))
}

/// An item's label as the game draws it with this look, small. A hidden tier's has a plain outline (the game
/// draws nothing), still readable.
fn label(text: impl Into<SharedString>, style: &Style, hidden: bool) -> Div {
    styled_label(text, style, hidden, false)
}

/// [`label`] for a choice (the tiers to move a base to): a dim look stays readable.
fn readable_label(text: impl Into<SharedString>, style: &Style, hidden: bool) -> Div {
    styled_label(text, style, hidden, true)
}

/// Contrast ratio of two colours (WCAG), the background's alpha ignored.
fn contrast(a: Rgba, b: Rgba) -> f32 {
    let lum = |c: Rgba| {
        let ch = |v: f32| if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        0.2126 * ch(c.r) + 0.7152 * ch(c.g) + 0.0722 * ch(c.b)
    };
    let (x, y) = (lum(a), lum(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

fn styled_label(text: impl Into<SharedString>, style: &Style, hidden: bool, readable: bool) -> Div {
    let size = style.font_size.unwrap_or(32) as f32;
    let bg = style.background.map(colour).unwrap_or(rgba(0x000000b4));
    let mut text_color = style.text.map(colour).unwrap_or(rgba(0xc8c8c8ff));
    // A dim look (dark grey on near black, as "Low supplies" tiers have) stays a hint of dim, but readable: the
    // text lifted towards white and a light outline, so it doesn't read as a disabled button.
    let dim = readable && contrast(text_color, bg) < 3.;
    if dim {
        let lift = |c: f32| c + (1. - c) * 0.4;
        text_color = Rgba { r: lift(text_color.r), g: lift(text_color.g), b: lift(text_color.b), a: 1. };
    }
    let border = match style.border {
        Some(c) if !hidden => colour(c),
        _ if hidden || dim => rgb(theme::border_hi()).into(),
        _ => rgba(0),
    };
    div()
        .flex_none()
        .px(px(6.))
        .py(px(2.))
        .border_1()
        .border_color(border)
        .bg(bg)
        .text_color(text_color)
        .text_size(px((size * 0.42).clamp(12., 19.)))
        .font_weight(FontWeight::SEMIBOLD)
        .when(hidden, |d| d.opacity(0.6))
        .child(text.into())
}

/// The sound, minimap icon and beam of a look. `key` tells apart the sound chips' tooltips.
fn extras(style: &Style, key: &str) -> Vec<gpui::AnyElement> {
    let mut out = Vec::new();
    if let Some((id, volume)) = style.sound.as_ref().filter(|_| style.plays()) {
        // Each chip names its kind: "Alert sound 2", "Map icon: …", "Beam: …".
        let alert = id.chars().all(|c| c.is_ascii_digit());
        let label = if alert { tr!("♪ Alert sound {}", id) } else { tr!("♪ Sound: {}", id) };
        let why = if alert {
            tr!(
                "The game's alert sound {} (of its 16) at volume {} of 300: it plays when such an item drops.",
                id,
                volume
            )
        } else {
            tr!("A sound of the game's: {}, at volume {} of 300.", id, volume)
        };
        out.push(
            chip(label, theme::info())
                .id(ElementId::Name(format!("loot-sound-{key}").into()))
                .tooltip(tip(vec![why.into()]))
                .into_any_element(),
        );
    }
    // The minimap icon and the beam in their colours (and the icon in its shape), as the game draws them.
    let swatch = |glyph: &'static str, color: &str, text: String| {
        chip("", theme::muted())
            .flex()
            .items_center()
            .gap(px(4.))
            .child(div().text_size(px(12.)).text_color(rgb(game_color(color))).child(glyph))
            .child(text)
    };
    if let Some((_, c, shape)) = style.shown_icon() {
        out.push(
            swatch(shape_glyph(&shape.to_string()), &c.to_string(), tr!("Map icon: {} {}", c, shape))
                .into_any_element(),
        );
    }
    if let Some((c, _)) = style.shown_effect() {
        out.push(swatch("┃", &c.to_string(), tr!("Beam: {}", c)).into_any_element());
    }
    out
}

/// A colour of the filter's minimap icons and beams, as the game shows it.
fn game_color(name: &str) -> u32 {
    match name.to_ascii_lowercase().as_str() {
        "red" => 0xE5484D,
        "green" => 0x46A758,
        "blue" => 0x3E7BFA,
        "brown" => 0xA0703C,
        "white" => 0xF2F2F2,
        "yellow" => 0xF5D90A,
        "cyan" => 0x3DD6D0,
        "grey" => 0x9BA1A6,
        "orange" => 0xF76B15,
        "pink" => 0xF07CC1,
        "purple" => 0x9E6AD8,
        _ => theme::muted(),
    }
}

/// A minimap icon shape, drawn with a character.
fn shape_glyph(shape: &str) -> &'static str {
    match shape.to_ascii_lowercase().as_str() {
        "circle" => "●",
        "square" => "■",
        "star" => "★",
        "triangle" => "▲",
        "cross" => "✚",
        "moon" => "☾",
        "hexagon" => "⬢",
        "pentagon" => "⬟",
        _ => "◆",
    }
}

/// A base's picture: its art, or the currency picture of that name.
fn picture(base: &str) -> Picture {
    match inventory::base_art(base) {
        Some(a) => Picture::Art(a.to_string()),
        None => Picture::Currency(base.to_string()),
    }
}

/// A list as the index names it: its group and its own name ("Currency › General").
fn list_heading(list: &str, rows: &[ListRow]) -> String {
    rows.iter()
        .find(|r| r.list == list)
        .map(|r| if r.group.is_empty() { r.name.clone() } else { format!("{} › {}", r.group, r.name) })
        .unwrap_or_else(|| filter::list_label(list))
}

/// What an edit did, in words, always in the same order: the list, then what changed ("Currency › General · tier S:
/// hidden", "Currency › General · Albino Rhoa Feather: S → A").
fn describe(c: &Change, tiers: &[TierList], rows: &[ListRow]) -> String {
    let tier = |list: &str, name: &str| {
        tiers
            .iter()
            .find(|l| l.list == list)
            .and_then(|l| l.tiers.iter().find(|t| t.names.iter().any(|n| n == name)))
            .map(filter::tier_label)
            .unwrap_or_else(|| name.to_uppercase())
    };
    match c {
        Change::Move { list, base, from, to } => {
            tr!("{} · {}: {} → {}", list_heading(list, rows), base, tier(list, from), tier(list, to))
        }
        Change::Show { list, tier: t, show: true } => {
            tr!("{} · tier {}: shown", list_heading(list, rows), tier(list, t))
        }
        Change::Show { list, tier: t, show: false } => {
            tr!("{} · tier {}: hidden", list_heading(list, rows), tier(list, t))
        }
        Change::Style { list, tier: t, .. } => {
            tr!("{} · tier {}: looks different", list_heading(list, rows), tier(list, t))
        }
    }
}

/// The day Path of Exile 2 1.0 came out: a filter its maker last changed before it doesn't know 1.0's items.
const RELEASE_1_0: &str = "2026-12-11";
/// The same day, in milliseconds since 1970 (a file's date).
const RELEASE_1_0_MS: u128 = 1_796_947_200_000;

/// A day with its month in words ("7 April 2025"), so it reads the same day-first or month-first.
fn words(y: u32, m: u32, d: u32) -> String {
    tr!("{} {} {}", d, crate::ui::history::month_name(m), y)
}

/// "2025-04-07" as the page writes dates ("7 April 2025").
fn day(iso: &str) -> String {
    let mut p = iso.splitn(3, '-');
    let n = |t: Option<&str>| t.and_then(|t| t.parse::<u32>().ok());
    match (n(p.next()), n(p.next()), n(p.next())) {
        (Some(y), Some(m), Some(d)) if (1..=12).contains(&m) => words(y, m, d),
        _ => iso.to_string(),
    }
}

/// A moment as the page writes it: "10 April 2025 22:06".
fn when(ms: u64) -> String {
    local_time(ms)
        .map(|(y, mo, d, h, mi)| format!("{} {h:02}:{mi:02}", words(y.into(), mo.into(), d.into())))
        .unwrap_or_default()
}

/// What the page shows, read from the state at once (the listeners need the window's context free).
struct View {
    name: String,
    /// The file it was imported from, without ".filter".
    file: Option<String>,
    version: String,
    /// When the filter's maker last changed it (an online filter's header, "2025-04-07").
    updated: String,
    imported: u64,
    changes: Vec<Change>,
    folder: Option<PathBuf>,
    files: Vec<FilterFile>,
    active: Option<String>,
    failed: Vec<(Change, &'static str)>,
    error: Option<String>,
    newer: Option<FilterFile>,
    has_filter: bool,
    /// The edits are not all in the file saved for the game.
    unsaved: bool,
    /// The tier lists, grouped (by the first word of their `$type`) and sorted.
    lists: Vec<ListRow>,
    /// The list shown.
    list: Option<TierList>,
    check: Option<Check>,
}

/// A tier list in the index on the left.
struct ListRow {
    /// Its `$type`.
    list: String,
    /// Its group's name ("Currency"), empty for the lists alone in theirs (under "Other lists").
    group: String,
    /// Its name in the group.
    name: String,
    matches: bool,
    /// The bases its tiers name, and the player's edits to it (shown beside it in the index).
    bases: usize,
    edits: usize,
}

/// What the filter does with the item copied last.
struct Check {
    name: String,
    base: String,
    visibility: Visibility,
    style: Style,
    /// The deciding block's list and tier, when it is one of a tier list.
    tier: Option<(String, Tier)>,
    /// No block matches: the game shows the item as it is.
    none: bool,
    /// Conditions Pover can't tell from a copy, of blocks before the deciding one.
    unsure: Vec<String>,
    area_level: Option<u32>,
}

impl View {
    fn read(s: &Pover, picked: Option<&str>, query: &str) -> View {
        let w = s.loot.as_ref();
        let loot = &s.config.loot;
        let edited = w.and_then(|w| w.edited.as_ref());
        let all_lists: &[TierList] = w.map(|w| w.lists.as_slice()).unwrap_or_default();
        let matches = |l: &TierList| {
            query.is_empty()
                || filter::list_label(&l.list).to_lowercase().contains(query)
                || l.tiers.iter().any(|t| t.bases.iter().any(|b| b.to_lowercase().contains(query)))
        };
        let head = |list: &str| list.split("->").next().unwrap_or_default().to_string();
        let mut count: HashMap<String, usize> = HashMap::new();
        for l in all_lists {
            *count.entry(head(&l.list)).or_default() += 1;
        }
        let mut lists: Vec<ListRow> = all_lists
            .iter()
            .map(|l| {
                let first = head(&l.list);
                let (group, name) = if count.get(&first).copied().unwrap_or_default() > 1 {
                    let name = match l.list.split_once("->") {
                        Some((_, rest)) => filter::list_label(rest),
                        None => tr!("General").to_string(),
                    };
                    (filter::list_label(&first), name)
                } else {
                    (String::new(), filter::list_label(&l.list))
                };
                let edits = loot
                    .changes
                    .iter()
                    .filter(|c| match c {
                        Change::Move { list, .. } | Change::Show { list, .. } | Change::Style { list, .. } => {
                            *list == l.list
                        }
                    })
                    .count();
                let bases = l.tiers.iter().map(|t| t.bases.len()).sum();
                ListRow { list: l.list.clone(), group, name, matches: matches(l), bases, edits }
            })
            .collect();
        // Groups by name, "Other lists" last; "General" first in its group.
        lists.sort_by(|a, b| {
            (a.group.is_empty(), &a.group, a.list.contains("->"), &a.name).cmp(&(
                b.group.is_empty(),
                &b.group,
                b.list.contains("->"),
                &b.name,
            ))
        });
        // The list picked, unless the search hides it: then the first it shows.
        let find = |list: &str| all_lists.iter().find(|l| l.list == list);
        let list = picked
            .filter(|p| lists.iter().any(|r| r.list == *p && r.matches))
            .or_else(|| lists.iter().find(|r| r.matches).map(|r| r.list.as_str()))
            .and_then(find)
            .cloned();
        let check = edited.zip(s.last_copied.as_ref()).map(|(f, item)| {
            let out = f.check(item, s.game.area_level);
            let tags = out.block.and_then(|b| f.block(b)).map(|b| b.tags.clone()).unwrap_or_default();
            let tier = tags.list.zip(tags.tier).and_then(|(list, name)| {
                let l = all_lists.iter().find(|l| l.list == list)?;
                let t = l.tiers.iter().find(|t| t.names.contains(&name))?;
                Some((list, t.clone()))
            });
            let mut unsure: Vec<String> = out.unsure.iter().flat_map(|(_, k)| k.clone()).collect();
            unsure.sort();
            unsure.dedup();
            Check {
                name: item.name.clone(),
                base: filter::base_type(item).to_string(),
                visibility: out.visibility,
                style: out.style,
                tier,
                none: out.block.is_none(),
                unsure,
                area_level: s.game.area_level,
            }
        });
        View {
            name: loot.name.clone(),
            file: loot.from.as_ref().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().to_string()),
            version: edited.and_then(|f| f.online.as_ref()).map(|h| h.filter_version.clone()).unwrap_or_default(),
            updated: edited
                .and_then(|f| f.online.as_ref())
                .map(|h| h.last_update.chars().take(10).collect())
                .unwrap_or_default(),
            imported: loot.imported,
            changes: loot.changes.clone(),
            folder: w.and_then(|w| w.folder.clone()),
            files: w.map(|w| w.files.clone()).unwrap_or_default(),
            active: w.and_then(|w| w.active.clone()),
            failed: w.map(|w| w.failed.clone()).unwrap_or_default(),
            error: w.and_then(|w| w.error.clone()),
            newer: s.loot_newer(),
            has_filter: edited.is_some(),
            unsaved: w.is_none_or(|w| w.unsaved),
            lists,
            list,
            check,
        }
    }
}

impl MainWindow {
    pub(crate) fn loot_page(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        if self.state.read(cx).loot.is_none() {
            self.state.update(cx, |s, cx| s.loot_open(cx));
        }
        let search = self.search_input("loot", tr!("Find a base or a tier list…"), cx);
        let query = self.query("loot", cx).trim().to_lowercase();
        let v = View::read(self.state.read(cx), self.pages.loot_list.as_deref(), &query);
        let wanted: Vec<Picture> =
            v.list.iter().flat_map(|l| l.tiers.iter().flat_map(|t| t.bases.iter().map(|b| picture(b)))).collect();
        let pics = self.state.update(cx, |s, cx| s.small_pictures(&wanted, cx));

        let header = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(div().text_size(px(15.)).font_weight(FontWeight::BOLD).child(tr!("Loot filter")))
            .child(div().flex_1());
        let mut page = div()
            .id("loot-page")
            .size_full()
            .overflow_y_scroll()
            .p(px(10.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(header);
        if let Some(err) = &v.error {
            page = page.child(note(err.clone(), theme::danger()));
        }
        if !v.has_filter {
            return page.child(self.loot_files(&v, true, cx));
        }
        page = page.child(self.loot_card(&v, cx));
        if self.pages.loot_import {
            page = page.child(self.loot_files(&v, false, cx));
        }
        page.child(self.loot_check(&v, cx)).child(self.loot_tiers(&v, search, &query, &pics, cx))
    }

    /// The filter imported: where it saves, whether the game uses it, the edits made.
    fn loot_card(&mut self, v: &View, cx: &mut Context<Self>) -> Div {
        let file = filter::saved_name(&v.name);
        let stem = file.trim_end_matches(".filter").to_string();
        let saved = v.files.iter().any(|f| !f.online && f.name == stem);
        let in_use = v.active.as_deref() == Some(stem.as_str());
        let (hint, hint_color) = if in_use {
            (tr!("The game uses it. After saving, pick it again in Options → Game → Item Filter so the game reads the changes.").to_string(), theme::good())
        } else if saved {
            (tr!("In game, pick \"{}\" in Options → Game → Item Filter.", stem), theme::warn())
        } else {
            (
                tr!(
                    "Save puts \"{}\" in the game's filter folder; then pick it in Options → Game → Item Filter.",
                    file
                ),
                theme::muted(),
            )
        };
        // Named after its file: an online filter's own name is often FilterBlade's default ("New").
        let title = v.file.clone().unwrap_or_else(|| v.name.clone());
        let mut about = Vec::new();
        if title != v.name && !v.name.is_empty() {
            about.push(tr!("\"{}\" in your account", v.name));
        }
        // One source line, each date said for what it is, as the import list says it: the filter's own version
        // (NeverSink's "0.7.0", not Pover's), the day its maker made it, the file's date, the import.
        if !v.version.is_empty() {
            // NeverSink's filters say their version in their header: named for whose it is, not read as Pover's.
            about.push(tr!("NeverSink filter {}", v.version));
        }
        if !v.updated.is_empty() {
            about.push(tr!("made {}", day(&v.updated)));
        }
        if let Some(f) = v.files.iter().find(|f| Some(&f.name) == v.file.as_ref()) {
            if let Some(ms) = f.modified.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()) {
                let at = when(ms.as_millis() as u64);
                about.push(if f.online { tr!("downloaded {}", at) } else { tr!("file from {}", at) });
            }
        }
        about.push(tr!("imported {}", when(v.imported)));
        // Made before 1.0: the new item classes and currencies aren't in it.
        let old = !v.updated.is_empty() && v.updated.as_str() < RELEASE_1_0;
        let edits = v.changes.len();
        let folder = v.folder.clone();
        let reset_armed = self.armed("loot-reset");
        // One line once imported (the tiers are the page's work): the name, whether the game uses it, the edits and
        // Save; "More" opens the rest.
        let open = CARD_OPEN.with(|c| c.get());
        let dismissed = OLD_DISMISSED.with(|d| d.borrow().as_deref() == Some(title.as_str()));
        let warn_old = old && !dismissed;
        let status = if in_use {
            chip(tr!("the game uses it"), theme::good())
        } else if saved {
            chip(tr!("not picked in game"), theme::warn())
        } else {
            chip(tr!("not saved for the game yet"), theme::muted())
        };
        let line = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .child(div().min_w(px(0.)).truncate().text_size(px(14.)).font_weight(FontWeight::BOLD).child(title.clone()))
            .child(div().id("loot-status").child(status).tooltip(tip(vec![hint.clone().into()])))
            // Made before 1.0, said once: the note under this line while it shows; once put away, this chip (a
            // click brings the note back).
            .when(old && dismissed, |d| {
                d.child(
                    div()
                        .id("loot-old")
                        .cursor_pointer()
                        .child(chip(tr!("⚠ made before 1.0"), theme::warn()))
                        // What can go wrong, then the fix: said on hover, the note a click away.
                        .tooltip(tip(vec![
                            tr!("Made before Path of Exile 2 1.0").into(),
                            tr!("1.0 split shields into Targes, Bucklers and Tower & Crest Shields, and added currencies: an older filter's rules can miss them, so some drops show plain or not at all.").into(),
                            tr!("Fix: get a fresh copy on FilterBlade (Save & Sync), then Look again. Your edits stay. Click for the note.").into(),
                        ]))
                        .on_click(cx.listener(|_, _, _, cx| {
                            OLD_DISMISSED.with(|d| *d.borrow_mut() = None);
                            cx.notify();
                        })),
                )
            })
            // Every filter-level action in this one bar: looking in the folder again too (in the note instead while
            // the 1.0 note shows, as its fix's last step).
            .when(!warn_old, |d| {
                d.child(
                    div()
                        .id("loot-refresh-tip")
                        .tooltip(tip(vec![
                            tr!("Look in the game's filter folder again").into(),
                            tr!("Finds a newer copy of your filter (then Update shows) or filters added since. Your edits stay.")
                                .into(),
                        ]))
                        .child(link(
                            "loot-refresh",
                            tr!("↻ Look again"),
                            cx.listener(|this, _, _, cx| {
                                this.state.update(cx, |s, cx| s.loot_open(cx));
                            }),
                        )),
                )
            })
            .child(div().flex_1())
            // The edits list opens and closes here (Save already says how many).
            .when(edits > 0, |d| {
                let shown = self.pages.loot_edits;
                d.child(
                    link(
                        "loot-edits",
                        if shown { tr!("Hide edits ▴") } else { tr!("See edits ▾") },
                        cx.listener(|this, _, _, cx| {
                            this.pages.loot_edits = !this.pages.loot_edits;
                            cx.notify();
                        }),
                    )
                    .tooltip(tip(vec![tr!("The edits, each with its undo").into()])),
                )
            })
            .when(saved && v.unsaved, |d| d.child(chip(tr!("edits not saved yet"), theme::warn())))
            .child(primary_button(
                "loot-save",
                match edits {
                    _ if !v.unsaved => tr!("Save for the game").to_string(),
                    0 => tr!("Save for the game").to_string(),
                    1 => tr!("Save 1 edit for the game").to_string(),
                    n => tr!("Save {} edits for the game", n),
                },
                cx.listener(|this, _, _, cx| {
                    if let Some(file) = this.state.update(cx, |s, cx| s.loot_save(cx)) {
                        this.toast(tr!("Saved {}", file), theme::good(), cx);
                    }
                }),
            ))
            .child(link(
                "loot-more",
                if open { tr!("Less ▴") } else { tr!("More ▾") },
                cx.listener(|_, _, _, cx| {
                    CARD_OPEN.with(|c| c.set(!c.get()));
                    cx.notify();
                }),
            ));
        let mut card = panel().child(line);
        // Made before 1.0: what can go wrong and the fix, in words, until put away (More has the whole note).
        if warn_old && !open {
            let old_name = title.clone();
            card = card.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(small(
                        tr!("⚠ Made before 1.0: it may miss Targes, Bucklers and 1.0's currencies. Get a fresh copy on FilterBlade, then Look again: your edits stay."),
                        theme::warn(),
                    ).flex_1())
                    // The fix's last step in the note itself.
                    .child(link(
                        "loot-old-look-short",
                        tr!("↻ Look again"),
                        cx.listener(|this, _, _, cx| {
                            this.state.update(cx, |s, cx| s.loot_open(cx));
                        }),
                    ))
                    .child(link(
                        "loot-old-hide-short",
                        tr!("Hide this note"),
                        cx.listener(move |_, _, _, cx| {
                            OLD_DISMISSED.with(|d| *d.borrow_mut() = Some(old_name.clone()));
                            cx.notify();
                        }),
                    )),
            );
        }
        // Edits waiting: what Save does and the step after it, without opening More.
        if !open && edits > 0 && v.unsaved && !in_use {
            card = card.child(note(hint.clone(), hint_color));
        }
        if open {
            let old_name = title.clone();
            card = card
                .child(small(about.join(" · "), theme::faint()))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(6.))
                        .child(button(
                            "loot-import",
                            tr!("Import another"),
                            cx.listener(|this, _, _, cx| {
                                this.pages.loot_import = !this.pages.loot_import;
                                cx.notify();
                            }),
                        ))
                        .when_some(folder, |d, folder| {
                            d.child(button("loot-folder", tr!("Open the folder"), move |_, _, _| {
                                open_external(&folder.to_string_lossy());
                            }))
                        }),
                )
                .child(note(hint, hint_color))
                .when(warn_old, |d| {
                    d.child(
                        div()
                            .flex()
                            .items_start()
                            .gap(px(8.))
                            .child(note(
                                tr!("Made before Path of Exile 2 1.0: it may miss the new items (Targes, Bucklers, the new currencies). Get a fresh copy on FilterBlade (Save & Sync, then start the game once): when it is in the game's folder, an Update button shows here and keeps your edits."),
                                theme::warn(),
                            ).flex_1())
                            // The fix's last step right here: after the fresh copy, look for it.
                            .child(button(
                                "loot-old-look",
                                tr!("↻ Look again"),
                                cx.listener(|this, _, _, cx| {
                                    this.state.update(cx, |s, cx| s.loot_open(cx));
                                }),
                            ))
                            .child(link(
                                "loot-old-hide",
                                tr!("Hide this note"),
                                cx.listener(move |_, _, _, cx| {
                                    OLD_DISMISSED.with(|d| *d.borrow_mut() = Some(old_name.clone()));
                                    cx.notify();
                                }),
                            )),
                    )
                });
        }
        if let Some(newer) = v.newer.clone() {
            card = card.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(note(tr!("A newer copy of this filter is in the game's folder."), theme::info()).flex_1())
                    .child(button(
                        "loot-update",
                        tr!("Update, keeping my edits"),
                        cx.listener(move |this, _, _, cx| {
                            this.state.update(cx, |s, cx| s.loot_import(&newer, cx));
                        }),
                    )),
            );
        }
        if !v.failed.is_empty() {
            card = card.child(note(
                tr!(
                    "{} edits no longer fit this copy of the filter (a tier is gone): they are skipped.",
                    v.failed.len()
                ),
                theme::warn(),
            ));
        }
        if self.pages.loot_edits && edits > 0 {
            let lists = self.state.read(cx).loot.as_ref().map(|w| w.lists.clone()).unwrap_or_default();
            let mut rows = div().flex().flex_col().gap(px(2.));
            for (i, c) in v.changes.iter().enumerate().rev() {
                let skipped = v.failed.iter().any(|(f, _)| f == c);
                rows = rows.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            note(describe(c, &lists, &v.lists), if skipped { theme::faint() } else { theme::text() })
                                .flex_1(),
                        )
                        .when(skipped, |d| d.child(chip(tr!("skipped"), theme::warn())))
                        .child(icon_button(
                            ("loot-undo", i),
                            "✕",
                            cx.listener(move |this, _, _, cx| {
                                this.state.update(cx, |s, cx| s.loot_undo(i, cx));
                            }),
                        )),
                );
            }
            card = card.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .pt(px(4.))
                    .border_t_1()
                    .border_color(rgb(theme::border()))
                    .child(rows)
                    .child(div().flex().child(button(
                        "loot-reset",
                        if reset_armed { tr!("Undo every edit? Click again") } else { tr!("Undo every edit") },
                        cx.listener(|this, _, _, cx| {
                            if this.confirmed("loot-reset", cx) {
                                this.state.update(cx, |s, cx| s.loot_reset(cx));
                            }
                        }),
                    ))),
            );
        }
        card
    }

    /// The filters in the game's folder, to import one.
    fn loot_files(&mut self, v: &View, first: bool, cx: &mut Context<Self>) -> Div {
        let mut box_ = panel().child(section_title(tr!("Import a filter")));
        if first {
            box_ = box_.child(note(
                tr!("Pover edits a copy of a filter you already use: NeverSink's, made on FilterBlade, or any other. Import it, change its tiers here, then save it for the game. The filter you imported stays as it is."),
                theme::muted(),
            ));
        }
        let files: Vec<FilterFile> = v.files.iter().filter(|f| !f.name.starts_with("Pover - ")).cloned().collect();
        let Some(folder) = v.folder.clone() else {
            return box_.child(note(tr!("Windows didn't say where your Documents folder is."), theme::danger()));
        };
        // Where Pover looked, and what to do when the filter wanted isn't there.
        let where_ = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .child(small(tr!("Looked in {}", folder.display()), theme::faint()))
            .child({
                let again = cx.listener(|this, _: &gpui::ClickEvent, _: &mut gpui::Window, cx: &mut Context<Self>| {
                    this.state.update(cx, |s, cx| s.loot_open(cx));
                });
                // Before any import it's the way out when the filter isn't listed: a button.
                if first {
                    button("loot-files-again-first", tr!("↻ Look again"), again).into_any_element()
                } else {
                    link("loot-files-again", tr!("↻ Look again"), again).into_any_element()
                }
            });
        // Not listed: the two ways a FilterBlade filter arrives, each with what to do (the folder link by the one
        // that needs it).
        let option = |text: &'static str| {
            div().flex().items_center().gap(px(6.)).child(note("•", theme::faint())).child(note(text, theme::muted()))
        };
        let missing = div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(note(tr!("Not listed?"), theme::faint()))
            .child(option(tr!("Synced on FilterBlade (\"Save & Sync\"): start the game once, then Look again.")))
            .child(option(tr!("Downloaded a .filter file: put it in the folder, then Look again.")).child(link(
                if first { "loot-files-open-first" } else { "loot-files-open" },
                tr!("Open the folder"),
                {
                    let folder = folder.clone();
                    move |_, _, _| open_external(&folder.to_string_lossy())
                },
            )));
        // Before the first import, what the page does next, in three steps.
        let steps = first.then(|| {
            let step = |n: &'static str, title: &'static str, text: &'static str| {
                div()
                    .flex_1()
                    .min_w(px(160.))
                    .flex()
                    .gap(px(8.))
                    .p(px(8.))
                    .rounded(px(4.))
                    .bg(rgb(theme::panel_hi()))
                    .child(
                        div()
                            .size(px(22.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .bg(rgba(theme::with_alpha(theme::accent(), 0.18)))
                            .text_size(px(12.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(theme::accent_hi()))
                            .child(n),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).child(title))
                            .child(small(text, theme::muted())),
                    )
            };
            div()
                .flex()
                .flex_wrap()
                .gap(px(8.))
                .pt(px(4.))
                .child(step("1", tr!("Import"), tr!("A filter you already use, from the game's folder.")))
                .child(step(
                    "2",
                    tr!("Change its tiers"),
                    tr!("Move a base to another tier, hide a tier, or give it another tier's look, sound or beam."),
                ))
                .child(step(
                    "3",
                    tr!("Save for the game"),
                    tr!("Pover writes a copy beside it; pick it in Options → Game → Item Filter."),
                ))
        });
        if files.is_empty() {
            return box_
                .child(note(tr!("No filter in the game's folder yet."), theme::warn()))
                .child(missing)
                .child(where_)
                .children(steps);
        }
        let mut rows = div().flex().flex_col().gap(px(2.));
        for (i, f) in files.into_iter().enumerate() {
            let in_use = v.active.as_deref().is_some_and(|a| filter::is_active(&f, a));
            let ms = f.modified.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis());
            let when = ms.map(|ms| when(ms as u64)).unwrap_or_default();
            // A file older than 1.0 is said so before it is imported, with what can go wrong.
            let old = ms.is_some_and(|ms| ms < RELEASE_1_0_MS);
            let file = f.clone();
            rows = rows.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(6.))
                    .py(px(4.))
                    .rounded(px(4.))
                    .bg(rgb(theme::panel_hi()))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .flex_col()
                            .child(div().truncate().text_size(px(13.)).child(f.name.clone()))
                            .child(small(
                                // The same words as the imported filter's line.
                                if f.online {
                                    tr!("from your account · downloaded {}", when)
                                } else {
                                    tr!("file from {}", when)
                                },
                                theme::faint(),
                            ))
                            .when(old, |d| {
                                d.child(small(
                                    tr!("Made before 1.0: it may miss Targes, Bucklers and 1.0's currencies. A fresh copy from FilterBlade (Save & Sync) has them."),
                                    theme::warn(),
                                ))
                            }),
                    )
                    .when(in_use, |d| d.child(chip(tr!("in use"), theme::good())))
                    // Made before 1.0: said once, by the warning line under the file's name.
                    .child({
                        let click = cx.listener(move |this, _, _, cx| {
                            this.pages.loot_import = false;
                            this.pages.loot_pick = None;
                            this.pages.loot_look = None;
                            this.state.update(cx, |s, cx| s.loot_import(&file, cx));
                        });
                        // Nothing imported yet: importing is the page's one action, in the accent.
                        if first {
                            primary_button(("loot-import-file", i), tr!("Import"), click).into_any_element()
                        } else {
                            button(("loot-import-file", i), tr!("Import"), click).into_any_element()
                        }
                    }),
            );
        }
        box_.child(rows).child(missing).child(where_).children(steps)
    }

    /// What the filter does with the item copied last.
    fn loot_check(&mut self, v: &View, cx: &mut Context<Self>) -> Div {
        let mut box_ = panel().child(section_title(tr!("Check an item")));
        let Some(c) = &v.check else {
            return box_.child(note(
                tr!("Copy an item in game (Ctrl+C over it, or a price check) and this shows what the filter does with it."),
                theme::muted(),
            ));
        };
        let hidden = c.visibility == Visibility::Hide;
        let mut row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .child(label(c.name.clone(), &c.style, hidden))
            .child(chip(
                if hidden { tr!("hidden") } else { tr!("shown") },
                if hidden { theme::warn() } else { theme::good() },
            ))
            .children(extras(&c.style, "check"));
        let mut lines = Vec::new();
        if c.none {
            lines.push(note(tr!("No rule of the filter picks it: the game shows it as it is."), theme::muted()));
        } else if let Some((list, tier)) = &c.tier {
            let l = list.clone();
            row = row.child(link(
                "loot-check-tier",
                // The list as the index and the tier list's heading name it ("Currency › General › C").
                format!("{} › {}", list_heading(list, &v.lists), filter::tier_label(tier)),
                cx.listener(move |this, _, _, cx| {
                    this.pages.loot_list = Some(l.clone());
                    this.set_query("loot", "", cx);
                    cx.notify();
                }),
            ));
        } else {
            lines.push(note(tr!("A rule outside the tier lists picks it."), theme::muted()));
        }
        if !c.unsure.is_empty() {
            lines.push(note(
                tr!(
                    "Rules before it also hang on what a copy doesn't tell ({}): in game it may look different.",
                    c.unsure.join(", ")
                ),
                theme::faint(),
            ));
        }
        if c.area_level.is_none() {
            lines.push(note(tr!("Outside an area: rules about the area's level are left out."), theme::faint()));
        }
        box_ = box_.child(row).children(lines);
        // The base straight to another tier of its list. Not while a base picked in the tiers is being moved: one
        // move on screen at a time.
        if let Some((list, tier)) = &c.tier
            && tier.bases.contains(&c.base)
            && self.pages.loot_pick.is_none()
        {
            let lists = self.state.read(cx).loot.as_ref().map(|w| w.lists.clone()).unwrap_or_default();
            if let Some(l) = lists.iter().find(|l| l.list == *list) {
                let mut moves = div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(4.))
                    .child(note(tr!("Move {} to:", c.base), theme::muted()));
                for (i, t) in l.tiers.iter().enumerate().filter(|(_, t)| !t.bases.is_empty()) {
                    // Where it is now, in its place among the others: framed, "now" inside the frame.
                    if t.name == tier.name {
                        moves = moves.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .px(px(3.))
                                .py(px(2.))
                                .rounded(px(4.))
                                .border_1()
                                .border_color(rgb(theme::accent()))
                                .child(readable_label(
                                    filter::tier_label(t),
                                    &t.style,
                                    t.visibility == Visibility::Hide,
                                ))
                                .child(small(tr!("now"), theme::accent_hi())),
                        );
                        continue;
                    }
                    let change = Change::Move {
                        list: list.clone(),
                        base: c.base.clone(),
                        from: tier.name.clone(),
                        to: t.name.clone(),
                    };
                    moves = moves.child(
                        div()
                            .id(("loot-check-move", i))
                            .cursor_pointer()
                            // Framed in a light outline: a dim tier's look (dark grey on black) still reads as a
                            // place to click, not a disabled button.
                            .px(px(3.))
                            .py(px(2.))
                            .rounded(px(4.))
                            .border_1()
                            .border_color(rgb(theme::border_hi()))
                            .hover(|d| d.border_color(rgb(theme::accent())))
                            .child(readable_label(filter::tier_label(t), &t.style, t.visibility == Visibility::Hide))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.state.update(cx, |s, cx| s.loot_change(change.clone(), cx));
                            })),
                    );
                }
                box_ = box_.child(moves);
            }
        }
        box_
    }

    /// The tier lists, and the tiers of the one picked.
    fn loot_tiers(
        &mut self,
        v: &View,
        search: gpui::Entity<crate::ui::text_input::TextInput>,
        query: &str,
        pics: &HashMap<Picture, PathBuf>,
        cx: &mut Context<Self>,
    ) -> Div {
        let box_ = panel().child(section_title(tr!("Tiers"))).child(div().flex_none().child(search));
        let shown = v.list.as_ref().map(|l| l.list.clone());
        let mut lists = div()
            .id("loot-lists")
            .track_scroll(&self.pages.loot_scroll)
            .w(px(210.))
            .flex_none()
            .max_h(px(560.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(1.));
        let mut any = false;
        // The rows' places among the column's children (the headings are children too), for the scroll below.
        let mut child = 0;
        let mut shown_at = None;
        let mut group: Option<&str> = None;
        let grouped = v.lists.iter().any(|r| !r.group.is_empty());
        for (i, r) in v.lists.iter().enumerate() {
            if !r.matches {
                continue;
            }
            any = true;
            if grouped && group != Some(r.group.as_str()) {
                group = Some(r.group.as_str());
                let heading = if r.group.is_empty() { tr!("Other lists").to_string() } else { r.group.clone() };
                lists = lists.child(
                    div()
                        .px(px(8.))
                        .pt(px(if child == 0 { 0. } else { 6. }))
                        .pb(px(1.))
                        .text_size(px(10.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(theme::faint()))
                        .child(heading.to_uppercase()),
                );
                child += 1;
            }
            let list = r.list.clone();
            let on = shown.as_deref() == Some(list.as_str());
            if on {
                shown_at = Some(child);
            }
            child += 1;
            lists = lists.child(
                menu_row(
                    ("loot-list", i),
                    r.name.clone(),
                    // How many bases its tiers name, every row alike; its edits after, when it has some.
                    Some(match r.edits {
                        0 => tr!("{} bases", r.bases).into(),
                        1 => tr!("{} bases · 1 edit", r.bases).into(),
                        n => tr!("{} bases · {} edits", r.bases, n).into(),
                    }),
                    on,
                    cx.listener(move |this, _, _, cx| {
                        // Clicked, so already in view: the column stays where it is.
                        this.pages.loot_scrolled = Some(list.clone());
                        this.pages.loot_list = Some(list.clone());
                        this.pages.loot_look = None;
                        cx.notify();
                    }),
                )
                // The open list is marked as the sidebar marks its page.
                .border_l_2()
                .border_color(rgb(if on { theme::accent() } else { theme::panel() })),
            );
        }
        // The list shown is in view, even when it is far down (an item checked from its list).
        if shown != self.pages.loot_scrolled
            && let Some(at) = shown_at
        {
            // At the top of the column: the column can be taller than the part of it the page shows. GPUI scrolls with
            // the column's place from the frame before, so the scroll waits for a frame that has placed the rows.
            if self.pages.loot_scroll.bounds_for_item(at).is_some() {
                self.pages.loot_scroll.scroll_to_top_of_item(at.saturating_sub(1));
                self.pages.loot_scrolled = shown.clone();
            }
            cx.notify();
        }
        if v.lists.is_empty() {
            return box_.child(note(
                tr!("This filter has no tier lists Pover knows: they come with NeverSink's filters (FilterBlade)."),
                theme::muted(),
            ));
        }
        if !any {
            return box_.child(note(tr!("No base or tier list matches."), theme::muted()));
        }
        let Some(list) = &v.list else { return box_ };
        // The list as the index names it: its group and its own name ("Currency › General").
        let heading = v
            .lists
            .iter()
            .find(|r| r.list == list.list)
            .map(|r| if r.group.is_empty() { r.name.clone() } else { format!("{} › {}", r.group, r.name) })
            .unwrap_or_else(|| filter::list_label(&list.list));
        // Which list the tiers are of: its name stays in view even when the list on the left is scrolled.
        let mut tiers = div().flex_1().min_w(px(0.)).flex().flex_col().gap(px(6.)).child(
            div()
                .flex()
                .items_baseline()
                .gap(px(8.))
                .child(div().text_size(px(15.)).font_weight(FontWeight::BOLD).child(heading))
                // Said once here, not on every tier: the name beside a tier is its look in game, on one of its bases
                // (an example, so a move doesn't read as a rename). One text, so the dot has one space each side.
                .child(small(
                    tr!("{} tiers · each tier shown as it looks in game, on one of its bases", list.tiers.len()),
                    theme::faint(),
                )),
        );
        if let Some((l, base, _)) = &self.pages.loot_pick
            && *l == list.list
        {
            tiers = tiers.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(8.))
                    .py(px(4.))
                    .rounded(px(4.))
                    .bg(rgba(theme::with_alpha(theme::accent(), 0.12)))
                    .child(note(tr!("Moving {}: pick its new tier.", base), theme::accent_hi()).flex_1())
                    .child(link(
                        "loot-pick-cancel",
                        tr!("Cancel"),
                        cx.listener(|this, _, _, cx| {
                            this.pages.loot_pick = None;
                            cx.notify();
                        }),
                    )),
            );
        }
        for (i, t) in list.tiers.iter().enumerate() {
            tiers = tiers.child(self.loot_tier(list, i, t, query, pics, cx));
        }
        // The tiers scroll in their own box, as tall as the lists' column: the lists stay beside them, in view.
        let tiers = div().id("loot-tier-cards").flex_1().min_w(px(0.)).max_h(px(560.)).overflow_y_scroll().child(tiers);
        box_.child(div().flex().items_start().gap(px(10.)).child(lists).child(tiers))
    }

    fn loot_tier(
        &mut self,
        list: &TierList,
        i: usize,
        t: &Tier,
        query: &str,
        pics: &HashMap<Picture, PathBuf>,
        cx: &mut Context<Self>,
    ) -> Div {
        let hidden = t.visibility == Visibility::Hide;
        let name = filter::tier_label(t);
        let sample = t.bases.first().cloned().unwrap_or_else(|| name.clone());
        let pick = self.pages.loot_pick.clone().filter(|(l, _, _)| *l == list.list);
        let look_open = self.pages.loot_look.as_deref() == Some(t.name.as_str());
        let id = |what: &str| ElementId::Name(format!("loot-{what}-{i}").into());
        let mut head = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            // The tier first, large; then how its items look in game.
            .child(
                div()
                    .min_w(px(28.))
                    .text_size(px(18.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(if hidden { theme::faint() } else { theme::text() }))
                    .child(name),
            )
            // The tier's look, on one of its bases (the list's heading says so once).
            .child(label(sample, &t.style, hidden))
            .child(small(
                if t.bases.is_empty() { tr!("other items").to_string() } else { tr!("{} bases", t.bases.len()) },
                theme::faint(),
            ))
            .children(extras(&t.style, &i.to_string()))
            // NeverSink's catch-all, loud on purpose so nothing goes unseen: said in words.
            .when(t.names.iter().any(|n| n == "restex"), |d| {
                d.child(small(tr!("catch-all: the items no other tier names"), theme::muted()))
            })
            .child(div().flex_1());
        // The base picked goes here.
        if let Some((l, base, from)) = pick.clone()
            && !t.names.contains(&from)
            && !t.bases.is_empty()
        {
            let change = Change::Move { list: l, base, from, to: t.name.clone() };
            // Outlined in the accent, filled only under the mouse: a column of solid accent buttons flattened the
            // page's one main action (Save for the game).
            // Its own element, not `button()`: GPUI allows one hover style per element, and `button()` sets one.
            head = head.child(
                div()
                    .id(id("move"))
                    .px_2()
                    .h(px(26.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(4.))
                    .border_1()
                    .border_color(rgb(theme::accent_dim()))
                    .bg(rgb(theme::panel_hi()))
                    .text_color(rgb(theme::accent_hi()))
                    .text_size(px(12.))
                    .cursor_pointer()
                    .hover(|s| {
                        s.bg(rgb(theme::accent()))
                            .border_color(rgb(theme::accent()))
                            .text_color(rgb(theme::accent_ink()))
                    })
                    .child(tr!("Move here"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.pages.loot_pick = None;
                        this.state.update(cx, |s, cx| s.loot_change(change.clone(), cx));
                    })),
            );
        }
        // Moving a base: "Move here" takes the place of the tier's controls, so every row keeps one line and nothing
        // jumps while aiming; the tier it comes from says so.
        if let Some((_, _, from)) = &pick {
            if t.names.contains(from) {
                head = head.child(small(tr!("now here"), theme::muted()));
            }
            return self.loot_tier_card(head, list, i, t, query, pics, look_open, cx);
        }
        let mut controls = div().flex().items_center().gap(px(8.));
        if t.visibility == Visibility::Minimal {
            controls = controls.child(chip(tr!("minimal"), theme::muted()));
        } else {
            let change = Change::Show { list: list.list.clone(), tier: t.name.clone(), show: hidden };
            controls = controls.child(toggle(
                id("show"),
                if hidden { tr!("Hidden") } else { tr!("Shown") },
                !hidden,
                cx.listener(move |this, _, _, cx| {
                    this.state.update(cx, |s, cx| s.loot_change(change.clone(), cx));
                }),
            ));
        }
        let tier_name = t.name.clone();
        controls = controls.child(button(
            id("look"),
            if look_open { tr!("Look ▴") } else { tr!("Look ▾") },
            cx.listener(move |this, _, _, cx| {
                this.pages.loot_look = if this.pages.loot_look.as_deref() == Some(tier_name.as_str()) {
                    None
                } else {
                    Some(tier_name.clone())
                };
                cx.notify();
            }),
        ));
        head = head.child(controls);
        self.loot_tier_card(head, list, i, t, query, pics, look_open, cx)
    }

    /// A tier's card: its head line, its look editor when open, and its bases (a click picks one to move).
    #[allow(clippy::too_many_arguments)]
    fn loot_tier_card(
        &mut self,
        head: Div,
        list: &TierList,
        i: usize,
        t: &Tier,
        query: &str,
        pics: &HashMap<Picture, PathBuf>,
        look_open: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let hidden = t.visibility == Visibility::Hide;
        let pick = self.pages.loot_pick.clone().filter(|(l, _, _)| *l == list.list);
        let mut row = div()
            .p(px(8.))
            .rounded(px(5.))
            .border_1()
            .border_color(rgb(if look_open { theme::border_hi() } else { theme::border() }))
            .bg(rgb(theme::bg()))
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(head);
        if look_open {
            row = row.child(self.loot_look(list, i, t, cx));
        }
        if !t.bases.is_empty() {
            let mut bases = div().flex().flex_wrap().gap(px(4.));
            for (j, base) in t.bases.iter().enumerate() {
                let picked = pick.as_ref().is_some_and(|(_, b, from)| b == base && t.names.contains(from));
                let found = !query.is_empty() && base.to_lowercase().contains(query);
                let file = pics.get(&picture(base)).cloned();
                let what = (list.list.clone(), base.clone(), t.name.clone());
                bases = bases.child(
                    div()
                        .id(ElementId::Name(format!("loot-base-{i}-{j}").into()))
                        .h(px(24.))
                        .pl(px(3.))
                        .pr(px(7.))
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .rounded(px(3.))
                        .border_1()
                        .border_color(rgb(if picked || found { theme::accent() } else { theme::border() }))
                        .bg(if picked {
                            rgba(theme::with_alpha(theme::accent(), 0.18))
                        } else {
                            rgb(theme::panel_hi())
                        })
                        .text_size(px(12.))
                        .text_color(rgb(if hidden { theme::faint() } else { theme::text() }))
                        .cursor_pointer()
                        .hover(|d| d.border_color(rgb(theme::border_hi())))
                        .child(match file {
                            Some(f) => {
                                img(f).size(px(18.)).flex_none().object_fit(ObjectFit::Contain).into_any_element()
                            }
                            // No picture for this base (or not yet): a mark, so the slot doesn't look broken.
                            None => div()
                                .size(px(18.))
                                .flex_none()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(10.))
                                .text_color(rgb(theme::faint()))
                                .child("◇")
                                .into_any_element(),
                        })
                        .child(base.clone())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.pages.loot_pick =
                                if this.pages.loot_pick.as_ref() == Some(&what) { None } else { Some(what.clone()) };
                            cx.notify();
                        })),
                );
            }
            row = row.child(bases);
        }
        row
    }

    /// A tier's look: another tier's, or its sound, icon or beam taken away.
    fn loot_look(&mut self, list: &TierList, i: usize, t: &Tier, cx: &mut Context<Self>) -> Div {
        let change = |style: Style| Change::Style { list: list.list.clone(), tier: t.name.clone(), style };
        let mut like =
            div().flex().flex_wrap().items_center().gap(px(4.)).child(note(tr!("Look like:"), theme::muted()));
        // The lettered tiers, then (after a divider) the special looks, each said what it is: the catch-all's loud
        // look and the hidden tier's.
        let special = |o: &Tier| o.names.iter().any(|n| n == "restex") || o.visibility == Visibility::Hide;
        // Said once, before them: the looks of the hidden tiers (taking one doesn't hide this tier: Shown does).
        let caption = |o: &Tier| {
            if o.names.iter().any(|n| n == "restex") { Some(tr!("catch-all")) } else { None }
        };
        let others: Vec<(usize, &Tier)> = list.tiers.iter().enumerate().filter(|(_, o)| o.name != t.name).collect();
        let (specials, plain): (Vec<_>, Vec<_>) = others.into_iter().partition(|(_, o)| special(o));
        // The catch-all stays on the tiers' row (after a divider); the hidden tiers' looks get a row of their own.
        let (hidden, catch_all): (Vec<_>, Vec<_>) =
            specials.into_iter().partition(|(_, o)| o.visibility == Visibility::Hide);
        let n_plain = plain.len();
        let n_shown = n_plain + catch_all.len();
        let any_hidden = !hidden.is_empty();
        let mut hidden_row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(4.))
            .child(note(tr!("Hidden tiers' looks:"), theme::muted()));
        for (k, (j, other)) in plain.into_iter().chain(catch_all).chain(hidden).enumerate() {
            let c = change(Style::whole(&other.style));
            if k == n_plain && k > 0 && k < n_shown {
                like = like.child(div().w(px(1.)).h(px(18.)).mx(px(4.)).bg(rgb(theme::border_hi())));
            }
            let target = if k >= n_shown { &mut hidden_row } else { &mut like };
            *target = std::mem::replace(target, div()).child(
                div()
                    .id(ElementId::Name(format!("loot-like-{i}-{j}").into()))
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .cursor_pointer()
                    // A hidden tier's look shows framed, as in the Move row.
                    .child(label(filter::tier_label(other), &other.style, other.visibility == Visibility::Hide))
                    .children(caption(other).map(|what| small(what, theme::faint())))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.state.update(cx, |s, cx| s.loot_change(c.clone(), cx));
                    })),
            );
        }
        // Its sound, minimap icon and beam, each with its state: on (a click takes it away) or already off.
        let parts: [(&str, bool, &'static str, &'static str, Style); 3] = [
            (
                "mute",
                t.style.plays(),
                tr!("♪ Remove the sound"),
                tr!("No sound"),
                Style { sound: Some(("None".into(), 0)), ..Style::default() },
            ),
            (
                "noicon",
                t.style.shown_icon().is_some(),
                tr!("◆ Remove the minimap icon"),
                tr!("No minimap icon"),
                Style { icon: Some((-1, String::new(), String::new())), ..Style::default() },
            ),
            (
                "nobeam",
                t.style.shown_effect().is_some(),
                tr!("┃ Remove the beam"),
                tr!("No beam"),
                Style { effect: Some(("None".into(), false)), ..Style::default() },
            ),
        ];
        let off = parts.into_iter().map(|(key, on, remove, none, style)| {
            if on {
                let c = change(style);
                button(
                    ElementId::Name(format!("loot-{key}-{i}").into()),
                    remove,
                    cx.listener(move |this, _, _, cx| {
                        this.state.update(cx, |s, cx| s.loot_change(c.clone(), cx));
                    }),
                )
                .into_any_element()
            } else {
                // Already off: said as a state, not a button (the edits list undoes it).
                div()
                    .px(px(8.))
                    .py(px(3.))
                    .rounded(px(4.))
                    .border_1()
                    .border_dashed()
                    .border_color(rgb(theme::border()))
                    .text_size(px(12.))
                    .text_color(rgb(theme::faint()))
                    .child(format!("✓ {none}"))
                    .into_any_element()
            }
        });
        div().flex().flex_col().gap(px(6.)).child(like).when(any_hidden, |d| d.child(hidden_row)).child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(6.))
                .child(note(tr!("Sound, icon, beam:"), theme::muted()))
                .children(off),
        )
    }

    /// Debug demo: "loot" opens the page; the others import the first filter in the game's folder
    /// (`POVER_GAME_FOLDER`), check an Exalted Orb, then pick a base to move ("loot-pick"), open a tier's look
    /// ("loot-look") or make a few edits ("loot-edits").
    #[cfg(debug_assertions)]
    pub fn loot_demo(&mut self, page: &str, cx: &mut Context<Self>) {
        self.state.update(cx, |s, cx| s.loot_open(cx));
        if page == "loot" {
            return;
        }
        let file = self.state.read(cx).loot.as_ref().and_then(|w| w.files.first().cloned());
        let Some(file) = file else { return };
        self.state.update(cx, |s, cx| {
            s.loot_import(&file, cx);
            s.last_copied = pover_core::item::parse_item(
                "Item Class: Stackable Currency
Rarity: Currency
Exalted Orb
--------
Stack Size: 1/20
",
            );
        });
        let lists = self.state.read(cx).loot.as_ref().map(|w| w.lists.clone()).unwrap_or_default();
        let Some(list) = lists.iter().find(|l| l.list == "currency").or(lists.first()) else { return };
        self.pages.loot_list = Some(list.list.clone());
        let tier = list.tiers.iter().find(|t| t.bases.len() > 1);
        match (page, tier) {
            ("loot-pick", Some(t)) => {
                self.pages.loot_pick = Some((list.list.clone(), t.bases[0].clone(), t.name.clone()));
            }
            ("loot-look", Some(t)) => self.pages.loot_look = Some(t.name.clone()),
            ("loot-edits", Some(t)) => {
                let to = list.tiers.iter().find(|o| o.name != t.name && !o.bases.is_empty()).map(|o| o.name.clone());
                let mut changes = vec![Change::Show { list: list.list.clone(), tier: t.name.clone(), show: false }];
                if let Some(to) = to {
                    changes.push(Change::Move {
                        list: list.list.clone(),
                        base: t.bases[0].clone(),
                        from: t.name.clone(),
                        to,
                    });
                }
                self.state.update(cx, |s, cx| {
                    for c in changes {
                        s.loot_change(c, cx);
                    }
                });
                self.pages.loot_edits = true;
            }
            _ => {}
        }
    }
}
