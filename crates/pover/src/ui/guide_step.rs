//! The Guide page's step, under its header: the skill gems (each skill with its supports, the new ones marked, the
//! gems leaving), the passive tree (Path of Building's drawing: the step's passives over the earlier steps'), the gear
//! in the game's inventory (the pieces that change marked, one open in its card), then the author's note for the step,
//! the build's whole notes in a drawer, and the next step.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, AppContext, Context, Div, FontWeight, HighlightStyle, InteractiveElement, InteractiveText, IntoElement,
    ObjectFit, ParentElement, SharedString, StatefulInteractiveElement, Styled, StyledImage, StyledText, div, img, px,
    rgb, rgba,
};
use pover_core::build_guide::notes::{self, NoteLine, Run};
use pover_core::build_guide::{self as bg, Guide, Rarity, Site, Step, StepGem, StepItem, StepTree};
use pover_core::inventory::{self, HEIGHT, Layout, Place, WIDTH};
use pover_core::pob::{ItemLine, NodeKind, TreeState, WornItem};
use pover_core::tr;

use crate::build_guide::GuideTree;
use crate::images::Picture;
use crate::pob::tree::{Drawing, Now};
use crate::theme;
use crate::ui::build::{BuildView, small, text};
use crate::ui::build_tree::{self, OWN, dot_label, planned, planned_in, set_color};
use crate::ui::guide::{TreeRoom, count, new_tag};
use crate::ui::inventory::{ItemTip, art, item_card, slot_box};
use crate::ui::main_window::{MainWindow, Tab};
use crate::ui::widgets::{button, icon_button, section_title};
use crate::win32::window::open_external;

pub(crate) type Pics = HashMap<Picture, PathBuf>;

/// The gems' column and the gear's; the tree takes what is left, at least `TREE_MIN`.
pub(crate) const GEMS_W: f32 = 250.;
pub(crate) const GEAR_W: f32 = 352.;
pub(crate) const TREE_MIN: f32 = 240.;
/// An ascendancy's passives (their chips).
pub(crate) const ASCENDANCY: u32 = 0xb79cff;
/// The most lines of a step's note under its columns (the rest is in All notes).
const NOTE_LINES: usize = 4;

/// A gem's picture in a small frame (the frame alone until the picture is in).
pub(crate) fn gem_icon(name: &str, size: f32, pics: &Pics) -> Div {
    let file = inventory::gem_art(name).and_then(|a| pics.get(&Picture::Art(a.to_string()))).cloned();
    let frame = div()
        .size(px(size))
        .flex_none()
        .rounded(px(size * 0.22))
        .border_1()
        .border_color(rgb(theme::border_hi()))
        .bg(rgb(theme::bg()));
    match file {
        Some(f) => frame.child(img(f).size_full().rounded(px(size * 0.22)).object_fit(ObjectFit::Cover)),
        // No picture for this gem: a gem mark, not an empty box (it read as a checkbox).
        None => frame
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(size * 0.55))
            .text_color(rgb(theme::muted()))
            .child("◆"),
    }
}

/// The gap between the tree and its notables' chips, and a row of chips.
const CHIPS_GAP: f32 = 8.;
const CHIPS_ROW: f32 = 26.;

/// An empty element the size of its parent that keeps that height in the room's field, and draws the window again
/// when it changed.
fn measure(room: &std::rc::Rc<std::cell::RefCell<TreeRoom>>, field: fn(&mut TreeRoom) -> &mut f32) -> gpui::Canvas<()> {
    let room = room.clone();
    gpui::canvas(
        move |bounds, window, _| {
            let v = f32::from(bounds.size.height);
            let mut r = room.borrow_mut();
            let at = field(&mut r);
            if (*at - v).abs() > 1. {
                *at = v;
                window.refresh();
            }
        },
        |_, _, _, _| {},
    )
}

/// A gem's level at the right of its row, in a column of its own width (empty for a support), so the NEW tags
/// before it line up.
fn level_slot(level: Option<u32>) -> Div {
    div()
        .w(px(34.))
        .flex_none()
        .flex()
        .justify_end()
        .children(level.map(|l| small(tr!("lv {}", l), theme::faint()).font_family(theme::FONT_MONO)))
}

/// A column of the step: its title (and a note on the right), its body, and a bar of actions under it.
fn column(title: String, right: Option<String>, body: impl IntoElement, footer: Option<Div>, width: f32) -> Div {
    div()
        .w(px(width))
        .flex_none()
        .min_w(px(0.))
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_x(px(8.))
                .gap_y(px(2.))
                .px(px(12.))
                .pt(px(10.))
                .pb(px(8.))
                .child(section_title(title))
                .children(right.map(|r| small(r, theme::muted()).font_family(theme::FONT_MONO))),
        )
        .child(div().flex_1().flex().flex_col().px(px(12.)).pb(px(10.)).child(body))
        .children(footer.map(|f| {
            div()
                .min_h(px(42.))
                .flex()
                .items_center()
                .px(px(12.))
                .py(px(7.))
                .border_t_1()
                .border_color(rgb(theme::border()))
                .child(f.flex_1().min_w(px(0.)))
        }))
}

/// The pictures of the gems a step shows: its own, those leaving, the next step's new ones.
pub(crate) fn gem_pictures(steps: &[Step], i: usize) -> Vec<Picture> {
    let mut names: HashSet<&str> = steps[i].skills.iter().flat_map(|g| &g.gems).map(|g| g.name.as_str()).collect();
    if let Some(before) = i.checked_sub(1).map(|p| &steps[p]) {
        names.extend(before.skills.iter().flat_map(|g| &g.gems).map(|g| g.name.as_str()));
    }
    if let Some(next) = steps.get(i + 1) {
        names.extend(next.skills.iter().flat_map(|g| &g.gems).map(|g| g.name.as_str()));
    }
    names.into_iter().filter_map(inventory::gem_art).map(|a| Picture::Art(a.to_string())).collect()
}

/// The step's tree on the drawing: its passives allocated, the step before's as the build's own (so the passives it
/// adds are planned, those it gives back refunded), each with its points (a weapon set's or the tree's). The
/// ascendancy is the one the guide names, else its passives'.
fn step_now(drawing: &Drawing, g: &Guide, i: usize, t: &StepTree) -> Now {
    let data = &drawing.data;
    let named = if !t.ascendancy.is_empty() {
        data.ascendancies.iter().find(|a| a.internal == t.ascendancy || a.key == t.ascendancy || a.name == t.ascendancy)
    } else if t.ascendancy_id > 0 {
        data.ascendancies.iter().find(|a| a.class_id == t.class_id && a.id == t.ascendancy_id)
    } else {
        None
    };
    let key =
        named.map(|a| a.key.clone()).or_else(|| t.nodes.iter().find_map(|id| drawing.node(*id)?.ascendancy.clone()));
    let class = key
        .as_ref()
        .and_then(|k| data.ascendancies.iter().find(|a| &a.key == k))
        .map(|a| a.class.clone())
        .or_else(|| {
            (t.class_id > 0)
                .then(|| data.ascendancies.iter().find(|a| a.class_id == t.class_id).map(|a| a.class.clone()))
                .flatten()
        })
        .or_else(|| g.class.clone());
    let before = i
        .checked_sub(1)
        .and_then(|p| g.steps[p].tree.as_ref())
        .map(|b| b.nodes.iter().map(|&n| (n, b.set_of(n))).collect())
        .unwrap_or_default();
    Now::new(TreeState {
        version: data.version.clone(),
        title: g.steps[i].title.clone(),
        class,
        ascendancy: key,
        alloc: t.nodes.iter().map(|&n| (n, t.set_of(n))).collect(),
        own: Some(before),
        ..Default::default()
    })
}

/// The passives a step takes on its tree: the points they take (as Path of Building counts them: a weapon set's
/// passives take the most used set's), the ascendancy's (the class's starts left out), each weapon set's, the
/// notables and keystones among them (id, name, of the ascendancy: the tree's first, by name), and whether it refunds
/// any.
pub(crate) struct StepPassives {
    pub points: usize,
    pub ascendancy: usize,
    /// Weapon set I's, II's and III's passives.
    pub sets: [usize; 3],
    pub picks: Vec<(u32, String, bool)>,
    pub refunded: bool,
}

/// What step `i` takes on Path of Building's drawing of its tree, and the tree as drawn for it.
pub(crate) fn step_passives(drawing: &Drawing, g: &Guide, i: usize) -> Option<(Now, StepPassives)> {
    let t = g.steps.get(i)?.tree.as_ref()?;
    let now = step_now(drawing, g, i, t);
    let (added, removed) = now.planned();
    let mut out =
        StepPassives { points: 0, ascendancy: 0, sets: [0; 3], picks: Vec::new(), refunded: !removed.is_empty() };
    for id in &added {
        let Some(n) = drawing.node(*id) else { continue };
        let big = matches!(n.kind, NodeKind::Notable | NodeKind::Keystone);
        match (&n.ascendancy, n.kind) {
            (_, NodeKind::Class | NodeKind::AscendancyStart) => {}
            (None, _) => {
                match now.alloc.get(id).copied().unwrap_or(0) {
                    m @ 1..=3 => out.sets[m as usize - 1] += 1,
                    _ => out.points += 1,
                }
                if big {
                    out.picks.push((n.id, n.name.clone(), false));
                }
            }
            (Some(_), _) => {
                out.ascendancy += 1;
                if big {
                    out.picks.push((n.id, n.name.clone(), true));
                }
            }
        }
    }
    // A weapon set point is spent once for a passive of every set: the most used set's count.
    out.points += out.sets.iter().max().copied().unwrap_or(0);
    out.picks.sort_by(|a, b| a.2.cmp(&b.2).then_with(|| a.1.cmp(&b.1)));
    Some((now, out))
}

/// "+11 points · +2 ascendancy", with the weapon sets' passives among the points: "+125 points · weapon sets I +12 /
/// II +12 · +8 ascendancy".
pub(crate) fn points_text(p: &StepPassives) -> String {
    let mut r = count(p.points, tr!("+1 point"), tr!("+{} points", p.points));
    let sets: Vec<String> = (1..=3u8)
        .zip(p.sets)
        .filter(|(_, n)| *n > 0)
        .map(|(set, n)| format!("{} +{n}", ["I", "II", "III"][set as usize - 1]))
        .collect();
    if !sets.is_empty() {
        r.push_str(" · ");
        r.push_str(&if sets.len() == 1 {
            tr!("weapon set {}", sets[0])
        } else {
            tr!("weapon sets {}", sets.join(" / "))
        });
    }
    if p.ascendancy > 0 {
        r.push_str(" · ");
        r.push_str(&count(p.ascendancy, tr!("+1 ascendancy"), tr!("+{} ascendancy", p.ascendancy)));
    }
    r
}

/// A guide's item as the inventory draws it.
pub(crate) fn worn(item: &StepItem) -> WornItem {
    let name = [&item.name, &item.base].into_iter().find(|t| !t.is_empty()).cloned();
    let rarity = match item.rarity {
        Rarity::Normal => "NORMAL",
        Rarity::Magic => "MAGIC",
        Rarity::Rare => "RARE",
        Rarity::Unique => "UNIQUE",
    };
    WornItem {
        slot: item.slot.clone(),
        name,
        base: (!item.base.is_empty()).then(|| item.base.clone()),
        rarity: Some(rarity.to_string()),
        lines: item
            .implicits
            .iter()
            .map(|t| ItemLine { text: t.clone(), kind: "implicit".into(), ..Default::default() })
            .chain(item.mods.iter().map(|t| ItemLine {
                text: t.clone(),
                kind: "explicit".into(),
                explicit: true,
                ..Default::default()
            }))
            .collect(),
        active: true,
        ..Default::default()
    }
}

/// The links in a line of notes: where each is, and where it goes.
fn links(text: &str) -> Vec<(Range<usize>, String)> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(at) = text[from..].find("http").map(|a| a + from) {
        let rest = &text[at..];
        if !(rest.starts_with("https://") || rest.starts_with("http://")) {
            from = at + 4;
            continue;
        }
        let len = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let link = rest[..len].trim_end_matches(['.', ',', ';', ':', ')', ']', '!', '?']);
        out.push((at..at + link.len(), link.to_string()));
        from = at + len.max(1);
    }
    out
}

/// The colour gem names are picked out in, in notes the author left plain: the game's gem teal (#1ba29b), a step
/// lighter for the dark page. Blue is the magic modifiers' colour on the gear card beside the notes.
const GEM_NAME: u32 = 0x3fc2b8;

/// The names of the guide's gems to pick out in its notes, the longest first: each as the guide has it, and without
/// its tier ("Chain I" is "Chain" in the author's words).
pub(crate) fn gem_names(g: &Guide) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for gem in g.steps.iter().flat_map(|s| &s.skills).flat_map(|k| &k.gems) {
        let name = gem.name.trim();
        let bare = name.trim_end_matches([' ', 'I', 'V', 'X']).trim_end();
        let bare = if bare.len() < name.len() && name[bare.len()..].starts_with(' ') { bare } else { name };
        for n in [name, bare] {
            if n.len() >= 4 && !out.iter().any(|o| o == n) {
                out.push(n.to_string());
            }
        }
    }
    out.sort_by_key(|n| std::cmp::Reverse(n.len()));
    out
}

/// A roman tier numeral ("I", "II", "IV").
fn is_tier(w: &str) -> bool {
    !w.is_empty() && w.chars().all(|c| matches!(c, 'I' | 'V' | 'X'))
}

/// The author's words with a support's tier put back where they named it without one: in 1.0 a support is "Chain I",
/// "Chain II"..., so "Chain" alone is no gem's name. Only when this guide has exactly one gem of that name (the one
/// the page shows), and never inside a longer name ("Chain Lightning") or a link.
fn with_tiers(text: &str, gems: &[String]) -> String {
    if text.contains("://") {
        return text.to_string();
    }
    let mut out = text.to_string();
    for bare in gems.iter().filter(|g| !g.split(' ').next_back().is_some_and(is_tier)) {
        let mut tiered = gems
            .iter()
            .filter(|g| g.strip_prefix(bare.as_str()).and_then(|t| t.strip_prefix(' ')).is_some_and(is_tier));
        let (Some(full), None) = (tiered.next(), tiered.next()) else { continue };
        let mut from = 0;
        while let Some(at) = out[from..].find(bare.as_str()).map(|a| a + from) {
            let end = at + bare.len();
            let before = out[..at].chars().next_back();
            let after = &out[end..];
            let next_word =
                after.strip_prefix(' ').map(|a| a.split([' ', ',', '.', ';', ':', ')']).next().unwrap_or(""));
            let whole =
                !before.is_some_and(char::is_alphanumeric) && !after.chars().next().is_some_and(char::is_alphanumeric);
            // Already tiered, or the start of a longer name: left as written.
            let longer = next_word.is_some_and(|w| w.chars().next().is_some_and(char::is_uppercase));
            if whole && !longer {
                out.replace_range(at..end, full);
                from = at + full.len();
            } else {
                from = end;
            }
        }
    }
    out
}

/// Where the gem names `gems` stand in `text` as whole words, outside `taken`.
fn gem_spans(text: &str, gems: &[String], taken: &[Range<usize>]) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = Vec::new();
    let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric());
    for name in gems {
        let mut from = 0;
        while let Some(at) = text[from..].find(name.as_str()).map(|a| a + from) {
            let r = at..at + name.len();
            from = r.end;
            let whole = !word(text[..r.start].chars().next_back()) && !word(text[r.end..].chars().next());
            let clear = taken.iter().chain(out.iter()).all(|t| t.end <= r.start || t.start >= r.end);
            if whole && clear {
                out.push(r);
            }
        }
    }
    out
}

/// A line of the author's notes in their colours (a heading bolder), its links opening in the browser, and the
/// guide's gem names (`gems`) picked out where the author left them plain.
pub(crate) fn note_line(id: (&'static str, usize), line: &NoteLine, gems: &[String]) -> AnyElement {
    let tiered = NoteLine {
        runs: line.runs.iter().map(|r| Run { text: with_tiers(&r.text, gems), color: r.color }).collect(),
        heading: line.heading,
    };
    let line = &tiered;
    let text = line.text();
    if text.trim().is_empty() {
        return div().h(px(8.)).into_any_element();
    }
    let mut highlights: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
    let mut at = 0;
    for r in &line.runs {
        let end = at + r.text.len();
        if let Some(c) = r.color {
            // A gem's name the author coloured (a guide site's link blue) takes the gem colour too, so a gem reads
            // the same in every note; the author's other colours stay.
            let gem = gems.iter().any(|g| g.eq_ignore_ascii_case(r.text.trim()));
            let c = if gem { GEM_NAME } else { c };
            highlights.push((at..end, HighlightStyle { color: Some(rgb(c).into()), ..Default::default() }));
        }
        at = end;
    }
    let found = links(&text);
    if !line.heading {
        let taken: Vec<Range<usize>> =
            highlights.iter().map(|(r, _)| r.clone()).chain(found.iter().map(|(r, _)| r.clone())).collect();
        for r in gem_spans(&text, gems, &taken) {
            highlights.push((r, HighlightStyle { color: Some(rgb(GEM_NAME).into()), ..Default::default() }));
        }
    }
    for (range, _) in &found {
        // Over the author's colour: a link looks like one.
        highlights.retain(|(r, _)| r.end <= range.start || r.start >= range.end);
        highlights.push((
            range.clone(),
            HighlightStyle {
                color: Some(rgb(theme::accent()).into()),
                underline: Some(gpui::UnderlineStyle { thickness: px(1.), ..Default::default() }),
                ..Default::default()
            },
        ));
    }
    highlights.sort_by_key(|(r, _)| r.start);
    let styled = StyledText::new(SharedString::from(text)).with_highlights(highlights);
    let body: AnyElement = if found.is_empty() {
        styled.into_any_element()
    } else {
        let (ranges, urls): (Vec<Range<usize>>, Vec<String>) = found.into_iter().unzip();
        InteractiveText::new(id, styled)
            .on_click(ranges, move |ix, _, _| {
                if let Some(url) = urls.get(ix) {
                    open_external(url);
                }
            })
            .into_any_element()
    };
    // A whole number of pixels to a line: the step's part, tinted line by line, shows no seams.
    div()
        .text_size(px(12.5))
        .line_height(px(19.))
        .text_color(rgb(theme::text()))
        .when(line.heading, |d| d.pt(px(4.)).font_weight(FontWeight::BOLD).text_color(rgb(0xe8cf8a)))
        .child(body)
        .into_any_element()
}

/// The step's own notes (a planner's), else the part of the build's notes under the heading naming the step.
pub(crate) fn step_note(g: &Guide, i: usize) -> Vec<NoteLine> {
    let step = &g.steps[i];
    if !step.notes.trim().is_empty() {
        return notes::parse(&step.notes);
    }
    let lines = notes::parse(&g.notes);
    let Some((start, end)) = notes::step_part(&lines, &step.title) else { return Vec::new() };
    let mut part: Vec<NoteLine> = lines[start + 1..end].to_vec();
    while part.last().is_some_and(NoteLine::is_blank) {
        part.pop();
    }
    while part.first().is_some_and(NoteLine::is_blank) {
        part.remove(0);
    }
    part
}

/// For a step the notes have no part for, before the first step they do: the author's general levelling part
/// ("Levelling", "Leveling tips"), with its heading. Step 1 is when a new player needs the author's opening advice.
pub(crate) fn levelling_note(g: &Guide, i: usize) -> Option<(String, Vec<NoteLine>)> {
    let lines = notes::parse(&g.notes);
    let has_part =
        |k: usize| !g.steps[k].notes.trim().is_empty() || notes::step_part(&lines, &g.steps[k].title).is_some();
    if has_part(i) || (0..i).any(has_part) {
        return None;
    }
    let heads = notes::headings(&lines);
    let at = heads.iter().position(|(_, h)| {
        let h = h.to_lowercase();
        h.starts_with("levelling") || h.starts_with("leveling")
    })?;
    let (start, title) = heads[at].clone();
    let end = heads.get(at + 1).map_or(lines.len(), |(k, _)| *k);
    let mut part: Vec<NoteLine> = lines[start + 1..end].to_vec();
    part.retain(|l| !l.is_blank());
    (!part.is_empty()).then_some((title, part))
}

impl MainWindow {
    /// The step's columns, its note and the next step. `width` is the room inside the step's panel, `tree_h` the
    /// tree's height. A narrow page puts the gear under the gems and the tree.
    pub(crate) fn guide_step_body(
        &mut self,
        g: &Guide,
        i: usize,
        width: f32,
        tree_h: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let steps = &g.steps;
        let has_gems = steps.iter().any(|s| !s.skills.is_empty());
        let has_tree = steps.iter().any(|s| s.tree.is_some());
        let has_gear = steps.iter().any(|s| !s.items.is_empty());
        let wide = width >= GEMS_W + TREE_MIN + GEAR_W;
        let mut tree_w = width;
        if has_gems {
            tree_w -= GEMS_W;
        }
        if has_gear && wide {
            tree_w -= GEAR_W;
        }
        let wanted = gem_pictures(steps, i);
        let pics = self.state.update(cx, |s, cx| s.small_pictures(&wanted, cx));
        let gems = has_gems.then(|| self.guide_gems(steps, i, &pics, cx));
        // The tree takes the room its column has (measured as it is drawn: see `guide_tree`), measured again for
        // another step, window size or item picked.
        let key = format!("{}:{i}:{width}:{tree_h}:{:?}", g.id, self.pages.guide.item);
        {
            let mut room = self.pages.guide.room.borrow_mut();
            if room.key != key {
                *room = TreeRoom { key, ..TreeRoom::default() };
            }
        }
        let tree = has_tree.then(|| self.guide_tree(g, i, tree_w.max(TREE_MIN), tree_h, cx));
        let mut gear = has_gear.then(|| self.guide_gear(g, i, if wide { None } else { Some(width) }, cx));
        let below = if wide { None } else { gear.take() };
        let note = self.guide_note(g, i, cx);
        let level = self.state.read(cx).game.char_level;
        let next = self.guide_next(g, i, level, &pics, cx);
        let sep = || div().w(px(1.)).flex_none().bg(rgb(theme::border()));
        let mut row = div().flex().flex_1().w_full();
        let mut first = true;
        for col in [gems, tree, gear].into_iter().flatten() {
            if !first {
                row = row.child(sep());
            }
            row = row.child(col);
            first = false;
        }
        div()
            .flex()
            .flex_col()
            .child(row)
            .children(below.map(|b| div().border_t_1().border_color(rgb(theme::border())).child(b)))
            .children(note.map(|n| div().border_t_1().border_color(rgb(theme::border())).child(n)))
            .child(div().border_t_1().border_color(rgb(theme::border())).child(next))
    }

    /// The gems: each skill with its supports, the new ones marked; those the step leaves; a stash search for the new
    /// ones.
    fn guide_gems(&mut self, steps: &[Step], i: usize, pics: &Pics, cx: &mut Context<Self>) -> Div {
        let step = &steps[i];
        let before = i.checked_sub(1).map(|p| &steps[p]);
        let ch = bg::changes(before, step);
        // The first step brings every gem it has: all marked NEW, as its summary ("+5 gems") and the page's promise
        // ("the gems a step adds marked NEW") say.
        let new: HashSet<&str> = if before.is_some() {
            ch.new_gems.iter().map(String::as_str).collect()
        } else {
            step.gem_names().into_iter().collect()
        };
        let mut list = div().flex().flex_col().gap(px(8.));
        for group in &step.skills {
            let gems: Vec<&StepGem> = group.gems.iter().filter(|x| x.enabled).collect();
            if gems.is_empty() {
                continue;
            }
            let fresh = gems.iter().any(|x| !x.support && new.contains(x.name.as_str()));
            let mut card = div()
                .flex()
                .flex_col()
                .rounded(px(5.))
                .border_1()
                .border_color(rgba(if fresh {
                    theme::with_alpha(theme::good(), 0.45)
                } else {
                    theme::with_alpha(theme::border_hi(), 1.)
                }))
                .bg(rgb(theme::panel_hi()))
                .when(!group.enabled, |d| d.opacity(0.55));
            for gem in gems.iter().filter(|x| !x.support) {
                card = card.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .px(px(8.))
                        .py(px(6.))
                        .child(gem_icon(&gem.name, 24., pics))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .truncate()
                                .text_size(px(13.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(gem.name.clone()),
                        )
                        // NEW, then the level, in the same places on every row (a support has no level).
                        .when(new.contains(gem.name.as_str()), |d| d.child(new_tag()))
                        .child(level_slot((gem.level > 0).then_some(gem.level))),
                );
            }
            let supports: Vec<&&StepGem> = gems.iter().filter(|x| x.support).collect();
            if !supports.is_empty() {
                let only = gems.iter().all(|x| x.support);
                let mut list = div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .pl(px(if only { 8. } else { 22. }))
                    .pr(px(8.))
                    .py(px(6.))
                    .when(!only, |d| d.border_t_1().border_color(rgb(theme::border())));
                for gem in supports {
                    list = list.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(gem_icon(&gem.name, 16., pics))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .truncate()
                                    .text_size(px(12.))
                                    .text_color(rgb(theme::muted()))
                                    .child(gem.name.clone()),
                            )
                            .when(new.contains(gem.name.as_str()), |d| d.child(new_tag()))
                            .child(level_slot(None)),
                    );
                }
                card = card.child(list);
            }
            list = list.child(card);
        }
        if before.is_some() && !ch.gone_gems.is_empty() {
            let mut gone = div().flex().flex_wrap().gap(px(5.));
            for name in &ch.gone_gems {
                gone = gone.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .px(px(6.))
                        .py(px(2.))
                        .rounded(px(4.))
                        .border_1()
                        .border_dashed()
                        .border_color(rgb(theme::border_hi()))
                        // Neutral, not red (red stays for what can't be undone), and readable: a "−" before the
                        // name says it leaves, as in the notices in game.
                        .child(div().text_size(px(12.)).text_color(rgb(theme::muted())).child("−"))
                        .child(gem_icon(name, 14., pics).opacity(0.75))
                        .child(div().text_size(px(12.)).text_color(rgb(theme::text())).child(name.clone())),
                );
            }
            list = list.child(
                div().flex().flex_col().gap(px(5.)).pt(px(4.)).child(section_title(tr!("Stop using"))).child(gone),
            );
        }
        if step.skills.iter().all(|g| g.gems.iter().all(|x| !x.enabled)) {
            list = list.child(text(tr!("This step has no gems."), theme::muted()));
        }
        // The gems to pick up: the new ones (the first step's all).
        let names: Vec<String> = if before.is_some() {
            ch.new_gems.clone()
        } else {
            let mut seen = HashSet::new();
            step.gem_names().into_iter().filter(|n| seen.insert(*n)).map(String::from).collect()
        };
        let (search, n) = bg::gem_search(&names);
        // Right under the gems it finds (not at the column's foot, with room between).
        if n > 0 {
            let label = if before.is_some() {
                count(n, tr!("for the new gem"), tr!("for the {} new gems", n))
            } else {
                count(n, tr!("for the step's gem"), tr!("for the step's {} gems", n))
            };
            // The button, and what it copies on a line under it (never a word left alone on a wrapped line).
            list = list.child(
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(px(3.))
                    .pt(px(4.))
                    .child(button(
                        "guide-gem-search",
                        tr!("Copy a stash search"),
                        cx.listener(move |this, _, _, cx| this.copy_search(search.clone(), cx)),
                    ))
                    .child(small(label, theme::muted())),
            );
        }
        column(tr!("Skill gems").into(), None, list, None, GEMS_W)
    }

    /// The passive tree: Path of Building's drawing (asked of it once per tree version), the step's passives in green
    /// over the earlier steps' (a weapon set's in its colour); the notables it takes; Open in Build.
    fn guide_tree(&mut self, g: &Guide, i: usize, w: f32, h: f32, cx: &mut Context<Self>) -> Div {
        let step = &g.steps[i];
        let Some(t) = step.tree.as_ref() else {
            return column(
                tr!("Passive tree").into(),
                None,
                text(tr!("This step has no passive tree."), theme::muted()),
                None,
                w,
            );
        };
        let version = t.version.clone();
        if !self.state.read(cx).guides.trees.contains_key(&version) {
            self.state.update(cx, |s, cx| s.guide_tree_want(&version, cx));
        }
        let s = self.state.read(cx);
        let entry = match s.guides.trees.get(&version) {
            Some(GuideTree::Ready(drawing)) => Ok((drawing.clone(), s.pob.art.get(&version))),
            Some(GuideTree::Failed(e)) => Err(Some(e.clone())),
            _ => Err(None),
        };
        let inner = w - 24.;
        let mut right = None;
        let mut refunded = false;
        // The weapon sets the step's passives take points of, for the legend.
        let sets: std::collections::BTreeSet<u8> = t.weapon_sets.values().copied().collect();
        // The tree's height: the room measured in its column less the chips under it, at least `h`.
        let room = self.pages.guide.room.clone();
        let base = h;
        let (h, chips_h) = {
            let r = room.borrow();
            let h = if r.body > 0. { (r.body - CHIPS_GAP - r.chips).floor().max(base) } else { base };
            (h, if r.chips > 0. { r.chips } else { CHIPS_ROW })
        };
        let body = match entry {
            Err(None) => div()
                .h(px(h))
                .flex()
                .items_center()
                .justify_center()
                .child(text(tr!("Path of Building is drawing the passive tree…"), theme::muted())),
            Err(Some(e)) => {
                let v = version.clone();
                div()
                    .h(px(h))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(8.))
                    .px(px(10.))
                    .child(text(e, theme::warn()).text_center())
                    .child(button(
                        "guide-tree-retry",
                        tr!("Try again"),
                        cx.listener(move |this, _, _, cx| {
                            let v = v.clone();
                            this.state.update(cx, |s, cx| s.guide_tree_retry(&v, cx));
                        }),
                    ))
            }
            Ok((drawing, art)) => {
                let (now, passives) = step_passives(&drawing, g, i).unwrap_or_else(|| {
                    let empty =
                        StepPassives { points: 0, ascendancy: 0, sets: [0; 3], picks: Vec::new(), refunded: false };
                    (step_now(&drawing, g, i, t), empty)
                });
                refunded = passives.refunded;
                right = Some(points_text(&passives));
                let picks = passives.picks;
                // Framed again when the tree grows into its column.
                let key = format!("{}:{i}:{}:{}", g.id, drawing.data.version, h.round());
                self.pages.guide.tree.place_for_step(&key, &drawing, &now, inner, h);
                let canvas = self.guide_tree_canvas(key, drawing, Arc::new(now), art, inner, h, cx);
                let mut chips = div().flex().flex_wrap().gap(px(5.));
                for (id, name, asc) in picks {
                    // A weapon set's notable in its set's colour, as on the tree.
                    let (label, color) = if asc {
                        (tr!("{} · ascendancy", name), ASCENDANCY)
                    } else {
                        (name, planned_in(t.set_of(id)))
                    };
                    chips = chips.child(
                        div()
                            .id(("guide-tree-pick", id as usize))
                            .px(px(7.))
                            .py(px(2.))
                            .rounded(px(4.))
                            .border_1()
                            .border_color(rgba(theme::with_alpha(color, 0.4)))
                            .bg(rgba(theme::with_alpha(color, 0.08)))
                            .text_size(px(11.5))
                            .text_color(rgb(color))
                            .cursor_pointer()
                            .hover(|d| d.bg(rgba(theme::with_alpha(color, 0.16))))
                            // What a click does, said on hover: the chips read as plain labels otherwise.
                            .tooltip(crate::ui::widgets::tip(vec![tr!("Click to find it on the tree").into()]))
                            .child(label)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.pages.guide.tree.pick(id);
                                cx.notify();
                            })),
                    );
                }
                let chips = div()
                    .relative()
                    .child(chips)
                    .child(measure(&room, |r| &mut r.chips).absolute().top(px(0.)).left(px(0.)).size_full());
                div().flex().flex_col().gap(px(CHIPS_GAP)).child(canvas).child(chips)
            }
        };
        // The column's body is as tall as the row (the tallest column, or the panel): the tree sits in it out of the
        // layout's flow, so the room it has is measured without the tree changing it, and the tree takes it next frame.
        let body = div()
            .relative()
            .flex_1()
            .min_h(px(base + CHIPS_GAP + chips_h))
            .child(measure(&room, |r| &mut r.body).absolute().top(px(0.)).left(px(0.)).size_full())
            .child(div().absolute().top(px(0.)).left(px(0.)).right(px(0.)).child(body));
        let open = g.source.code.is_some() || g.source.file.as_ref().is_some_and(|f| std::path::Path::new(f).is_file());
        let id = g.id.clone();
        // The legend, then "Open in Build" on a row of its own (between the legend's lines it read as one of them).
        // At the step summaries' size and grey: these lines explain the colours.
        let footer = div()
            .flex_1()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(6.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_x(px(10.))
                    .gap_y(px(3.))
                    .text_size(px(12.))
                    .text_color(rgb(theme::muted()))
                    // The first step has no earlier steps to tell apart.
                    .when(i > 0, |d| d.child(dot_label(OWN, tr!("earlier steps").into())))
                    .child(dot_label(planned(), tr!("this step").into()))
                    // The weapon sets' passives, each set in its colour (this step's glow).
                    .children(sets.into_iter().map(|set| {
                        dot_label(set_color(set), tr!("weapon set {}", ["I", "II", "III"][set as usize - 1]))
                    }))
                    .when(refunded, |d| d.child(dot_label(build_tree::refunded(), tr!("refunded").into())))
                    // The gold ring on the tree: where the class starts.
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .child(
                                div()
                                    .size(px(9.))
                                    .rounded_full()
                                    .border_1()
                                    .border_color(rgba(theme::with_alpha(OWN, 0.8))),
                            )
                            .child(tr!("class start (the path begins here)")),
                    ),
            )
            .when(open, |d| {
                d.child(
                    button(
                        "guide-open-build",
                        tr!("Open in Build"),
                        cx.listener(move |this, _, _, cx| {
                            let opened = this.state.update(cx, |s, cx| s.guide_open_in_build(&id, i, cx));
                            if opened {
                                this.tab = Tab::Build;
                                this.pages.pob_view = BuildView::Tree;
                                cx.notify();
                            }
                        }),
                    )
                    .flex_none()
                    .tooltip(crate::ui::widgets::tip(vec![
                        tr!("Loads this build on the Build page, with this step's tree, skills and items picked.")
                            .into(),
                    ])),
                )
            });
        column(tr!("Passive tree").into(), right, body, Some(footer), w)
    }

    /// The gear: the step's item set in the game's inventory, the pieces it changes marked, the one picked in its card.
    /// `below` is the width the gear has under the other columns (a narrow page), the inventory and the card side by
    /// side; `None` for its own column.
    fn guide_gear(&mut self, g: &Guide, i: usize, below: Option<f32>, cx: &mut Context<Self>) -> Div {
        let step = &g.steps[i];
        let before = i.checked_sub(1).map(|p| &g.steps[p]);
        // The first step's gear is all new: marked as every other step marks what it brings.
        let changed: HashSet<String> = if before.is_some() {
            bg::changes(before, step).items.into_iter().collect()
        } else {
            step.items.iter().map(|it| it.slot.clone()).collect()
        };
        let items: Vec<WornItem> = step.items.iter().map(worn).collect();
        let wanted: Vec<Picture> = items.iter().filter_map(art).map(|a| Picture::Art(a.to_string())).collect();
        let pics = self.state.update(cx, |s, cx| s.pictures(&wanted, cx));
        let two_charm_rows = items.iter().any(|w| matches!(w.slot.as_str(), "Charm 4" | "Charm 5" | "Charm 6"));
        let layout = Layout { weapon_set: 1, two_charm_rows };
        // The item picked: the player's, else the first new one (the first step's first item).
        let picked = match &self.pages.guide.item {
            Some((s, slot)) if *s == i => Some(slot.clone()),
            _ => step
                .items
                .iter()
                .find(|it| changed.contains(&it.slot))
                .or_else(|| step.items.first().filter(|_| before.is_none()))
                .map(|it| it.slot.clone()),
        };
        let cell = match below {
            // Less the column's padding and the picked slot's ring.
            None => (GEAR_W - 28.) / WIDTH,
            Some(w) => ((w * 0.5 - 28.) / WIDTH).clamp(22., 40.),
        };
        let by_slot: HashMap<&str, &WornItem> = items.iter().map(|w| (w.slot.as_str(), w)).collect();
        // The other weapon set's small slots only when the step fills them: empty, they read as cut-off boxes.
        let mut boxes: Vec<(String, Place)> = inventory::always(layout)
            .filter(|(s, _)| inventory::weapon_set_of(s).is_none_or(|n| n == 1) || by_slot.contains_key(s))
            .map(|(s, p)| (s.to_string(), p))
            .collect();
        for w in &items {
            if let Some(p) = inventory::place(&w.slot, layout)
                && !boxes.iter().any(|(s, _)| *s == w.slot)
            {
                boxes.push((w.slot.clone(), p));
            }
        }
        // The first step has nothing before it: none of its gear is "kept", so none is dimmed.
        let has_before = before.is_some();
        // An empty weapon slot says so as the others do: the off hand "two-handed" when the weapon takes both hands.
        let two_handed =
            by_slot.get("Weapon 1").and_then(|w| inventory::base_class(w.base.as_deref()?)).is_some_and(|c| {
                c.starts_with("Two Hand") || matches!(c, "Crossbows" | "Quarterstaves" | "Staves" | "Warstaves")
            });
        let empty_weapon = |slot: &str, w: f32, h: f32| {
            let off = slot.starts_with("Weapon 2");
            // Empty slots are told by their faint outline alone, the small ones as the big: only a two-handed
            // weapon's off hand says why it's empty.
            let (icon, word) = if off && two_handed {
                (None, Some(tr!("two-handed")))
            } else {
                (crate::ui::icons::icon(if off { "Shields" } else { "One Hand Swords" }), None)
            };
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(3.))
                .children(icon.filter(|_| w.min(h) >= 40.).map(|p| {
                    gpui::svg()
                        .path(p)
                        .size(px(w.min(h) * 0.5))
                        .text_color(rgba(theme::with_alpha(theme::border_hi(), 0.6)))
                }))
                .when_some(word.filter(|_| w.min(h) >= 40.), |d, word| {
                    d.child(div().text_size(px(9.5)).text_color(rgb(theme::faint())).text_center().child(word))
                })
        };
        let slot_view = |k: usize, id: &'static str, slot: &str, w: f32, h: f32, cx: &mut Context<Self>| {
            let found = by_slot.get(slot).copied();
            let on = picked.as_deref() == Some(slot);
            let fresh = changed.contains(slot);
            // The slot picked keeps its new/kept look; a light ring around it says it's the one in the card.
            let b = slot_box((id, k), slot, w, h, found, &pics, false)
                .relative()
                // A new piece: a thick green frame, seen at a glance even on the small slots.
                .when(fresh, |d| d.border_2().border_color(rgb(theme::good())))
                // The slot in the card: a white frame (the legend's "selected"), drawn over the green one; a new
                // piece keeps its green dot. (A ring drawn as a shadow didn't show.)
                .when(on, |d| {
                    d.bg(rgba(theme::with_alpha(theme::text(), 0.08))).border_2().border_color(rgb(theme::text()))
                })
                // Kept gear steps back, still readable, so the new pieces stand out (as the legend says).
                // In a neutral frame: a magic belt's blue (its rarity) read as a fourth colour the legend lacks. The
                // rarity is in the item's card and tooltip.
                .when(has_before && !fresh && !on && found.is_some(), |d| {
                    d.opacity(0.5).border_color(rgb(theme::border_hi()))
                })
                // A new piece: its green border and a dot in its corner, inside the slot (a tag on these small
                // pictures covered the art or spilled over the next slot).
                .when(fresh, |d| {
                    d.child(
                        div()
                            .absolute()
                            .top(px(3.))
                            .right(px(3.))
                            .size(px(8.))
                            .rounded_full()
                            .border_1()
                            .border_color(rgb(theme::bg()))
                            .bg(rgb(theme::good())),
                    )
                });
            match found {
                Some(item) => {
                    let tip_item = item.clone();
                    let slot = slot.to_string();
                    b.when(!on, |b| b.tooltip(move |_, cx| cx.new(|_| ItemTip(tip_item.clone())).into())).on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.pages.guide.item = Some((i, slot.clone()));
                            cx.notify();
                        }),
                    )
                }
                // Empty: what the slot is, on hover (the small flask and charm boxes look alike).
                None => {
                    let said = tr!("{}: nothing at this step", slot);
                    let b = b.tooltip(crate::ui::widgets::tip(vec![said.into()]));
                    if slot.starts_with("Weapon") { b.child(empty_weapon(slot, w, h)) } else { b }
                }
            }
        };
        let mut doll = div().relative().flex_none().w(px(WIDTH * cell)).h(px(HEIGHT * cell));
        for (k, (slot, p)) in boxes.iter().enumerate() {
            let b = slot_view(k, "guide-inv", slot, p.w * cell, p.h * cell, cx);
            doll = doll.child(b.absolute().left(px(p.x * cell)).top(px(p.y * cell)));
        }
        // Jewels, and what the game's panel has no place for, in a row under it.
        let rest: Vec<&WornItem> = items.iter().filter(|w| inventory::place(&w.slot, layout).is_none()).collect();
        let mut extra = div().flex().flex_wrap().justify_center().gap(px(5.));
        for (k, w) in rest.iter().enumerate() {
            extra = extra.child(slot_view(k, "guide-inv-more", &w.slot, cell * 1.2, cell * 1.2, cx));
        }
        // Kept gear is drawn dimmed: a grey dot, never the accent. The first step keeps nothing: only "new".
        let legend = (!changed.is_empty()).then(|| {
            div()
                .flex()
                .flex_wrap()
                .justify_center()
                .gap_x(px(12.))
                .gap_y(px(3.))
                .text_size(px(12.))
                .text_color(rgb(theme::muted()))
                .child(dot_label(theme::good(), tr!("new at this step").into()))
                .when(has_before, |d| d.child(dot_label(theme::faint(), tr!("kept (dimmed)").into())))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .child(div().size(px(9.)).rounded_full().border_2().border_color(rgb(theme::text())))
                        .child(tr!("selected")),
                )
        });
        let inventory = div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(8.))
            .child(doll)
            .when(!rest.is_empty(), |d| d.child(extra))
            .children(legend);
        let open = picked.as_deref().and_then(|s| step.items.iter().find(|it| it.slot == s));
        let card = open.map(|it| item_box(it, changed.contains(&it.slot)));
        let body = match below {
            None => div().flex().flex_col().gap(px(10.)).child(inventory).children(card),
            Some(_) => div()
                .flex()
                .items_start()
                .gap(px(14.))
                .child(inventory)
                .child(div().flex_1().min_w(px(0.)).max_w(px(380.)).children(card)),
        };
        let right = if has_before {
            tr!("{} new · {} kept", changed.len(), step.items.len().saturating_sub(changed.len()))
        } else {
            count(step.items.len(), tr!("1 new"), tr!("{} new", step.items.len()))
        };
        let footer = open.map(|it| {
            let text = it.to_text();
            let unique =
                (it.rarity == Rarity::Unique && !it.name.is_empty()).then(|| (it.name.clone(), it.base.clone()));
            // A rare, magic or normal item: its base on trade, any mods (the guide's are one roll of many).
            let base = (unique.is_none() && !it.base.is_empty()).then(|| it.base.clone());
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .when_some(unique, |d, (name, base)| {
                    d.child(button(
                        "guide-item-trade",
                        tr!("Search on trade"),
                        cx.listener(move |this, _, _, cx| {
                            let league = this.state.read(cx).league();
                            let mut query = serde_json::json!({ "status": { "option": "online" }, "name": name });
                            if !base.is_empty() {
                                query["type"] = serde_json::Value::String(base.clone());
                            }
                            let body = serde_json::json!({ "query": query, "sort": { "price": "asc" } });
                            open_external(&pover_core::trade::search_link(&league, &body));
                        }),
                    ))
                })
                .when_some(base, |d, base| {
                    d.child(
                        button(
                            "guide-item-trade",
                            tr!("Search on trade"),
                            cx.listener(move |this, _, _, cx| {
                                let league = this.state.read(cx).league();
                                let query = serde_json::json!({
                                    "status": { "option": "online" },
                                    "type": base,
                                    "filters": { "type_filters": { "filters": { "rarity": { "option": "nonunique" } } } },
                                });
                                let body = serde_json::json!({ "query": query, "sort": { "price": "asc" } });
                                open_external(&pover_core::trade::search_link(&league, &body));
                            }),
                        )
                        .tooltip(crate::ui::widgets::tip(vec![
                            tr!("Opens the trade site on this base, any mods: add the stats you want there.").into(),
                        ])),
                    )
                })
                .child(button(
                    "guide-item-copy",
                    tr!("Copy item"),
                    cx.listener(move |this, _, _, cx| {
                        this.state.update(cx, |s, _| s.copy_text(text.clone()));
                        this.toast(tr!("Item copied."), theme::good(), cx);
                    }),
                ))
        });
        match below {
            // Its own column: the buttons right under the card they act on, not at the column's foot.
            None => column(tr!("Gear").into(), Some(right), body.children(footer), None, GEAR_W),
            Some(w) => column(tr!("Gear").into(), Some(right), body, footer, w),
        }
    }
}

/// The card of a guide's item: its name, base and mods as the game shows them.
fn item_box(item: &StepItem, fresh: bool) -> Div {
    div()
        .p(px(10.))
        .rounded(px(6.))
        .border_1()
        .border_color(rgb(theme::border_hi()))
        .bg(rgb(theme::raised()))
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(
            div()
                .flex()
                .items_start()
                .gap(px(6.))
                .child(div().flex_1().min_w(px(0.)).child(item_card(&worn(item))))
                .when(fresh, |d| d.child(new_tag())),
        )
        .children(base_line(&item.base).map(|t| small(t, theme::muted())))
        .child(small(item.slot.clone(), theme::faint()))
}

/// The base's own numbers, before any modifier ("Base: 20–38 physical · 6% crit · 1.50 APS",
/// "Base: Evasion 49"), as the game's tooltip starts; `None` for a base the data doesn't know.
fn base_line(base: &str) -> Option<String> {
    let b = pover_core::craft::base_stats(base);
    let n = |v: f64| format!("{}", v.round() as i64);
    let mut parts: Vec<String> = Vec::new();
    if b.aps > 0. {
        if b.phys[1] > 0. {
            parts.push(tr!("{}–{} physical", n(b.phys[0]), n(b.phys[1])));
        }
        if b.crit > 0. {
            parts.push(tr!("{}% crit", pover_core::i18n::decimal(&format!("{}", b.crit))));
        }
        // "APS", as players write it: the line keeps to one row in the gear card.
        parts.push(tr!("{} APS", pover_core::i18n::decimal(&format!("{:.2}", b.aps))));
    } else {
        for (v, word) in [(b.armour, tr!("Armour")), (b.evasion, tr!("Evasion")), (b.es, tr!("Energy shield"))] {
            if v > 0. {
                parts.push(format!("{word} {}", n(v)));
            }
        }
        if b.block > 0. {
            parts.push(tr!("{}% block", n(b.block)));
        }
    }
    (!parts.is_empty()).then(|| tr!("Base: {}", parts.join(" · ")))
}

impl MainWindow {
    /// The author's note for the step, under the columns, and All notes (the build's whole notes).
    fn guide_note(&mut self, g: &Guide, i: usize, cx: &mut Context<Self>) -> Option<Div> {
        let mut lines = step_note(g, i);
        let all = !g.notes.trim().is_empty();
        if lines.is_empty() && !all {
            return None;
        }
        let gems = gem_names(g);
        let mut body = div().flex_1().min_w(px(0.)).flex().flex_col().gap(px(2.));
        if lines.is_empty() {
            match levelling_note(g, i) {
                // No part of its own: the author's general levelling advice, said to be that.
                Some((title, part)) => {
                    body = body.child(small(tr!("From the author's \"{}\" notes:", title), theme::muted()));
                    lines = part;
                }
                None => body = body.child(small(tr!("No note for this step."), theme::faint())),
            }
        }
        let more = lines.len() > NOTE_LINES;
        for (k, line) in lines.iter().take(NOTE_LINES).enumerate() {
            body = body.child(note_line(("guide-note", k), line, &gems));
        }
        if more {
            body = body.child(small(tr!("More in All notes."), theme::faint()));
        }
        Some(
            div()
                .flex()
                .items_start()
                .gap(px(14.))
                .px(px(14.))
                .py(px(10.))
                .bg(rgba(theme::with_alpha(theme::accent(), 0.04)))
                .child(div().w(px(96.)).flex_none().pt(px(2.)).child(section_title(tr!("Author's note"))))
                .child(body)
                .when(all, |d| {
                    d.child(
                        button(
                            "guide-all-notes",
                            tr!("All notes"),
                            cx.listener(|this, _, _, cx| this.guide_open_notes(cx)),
                        )
                        .flex_none(),
                    )
                }),
        )
    }

    /// Opens the build's notes (at the step's part).
    fn guide_open_notes(&mut self, cx: &mut Context<Self>) {
        self.pages.guide.notes = true;
        self.pages.guide.notes_for = None;
        cx.notify();
    }

    /// The build's whole notes, over the step's right side: the author's colours and headings, the headings as chips
    /// to go to, the step's part marked.
    pub(crate) fn guide_notes_drawer(
        &mut self,
        g: &Guide,
        i: usize,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Stateful<Div>> {
        if !self.pages.guide.notes {
            return None;
        }
        let lines = notes::parse(&g.notes);
        let gems = gem_names(g);
        let part = g.steps.get(i).and_then(|st| notes::step_part(&lines, &st.title));
        // Opened, or another step picked: at the step's part.
        if self.pages.guide.notes_for != Some(i) {
            self.pages.guide.notes_for = Some(i);
            self.pages.guide.notes_scroll.scroll_to_top_of_item(part.map_or(0, |(a, _)| a));
        }
        let from = match g.source.site {
            Site::Maxroll => tr!("from the Maxroll guide"),
            _ => tr!("from the Path of Building build"),
        };
        let mut chips = div().flex().flex_wrap().gap(px(5.));
        for (at, title) in notes::headings(&lines) {
            let on = part.is_some_and(|(a, _)| a == at);
            chips = chips.child(
                div()
                    .id(("guide-notes-head", at))
                    .px(px(7.))
                    .py(px(2.))
                    .rounded(px(4.))
                    .border_1()
                    .border_color(rgb(if on { theme::accent_dim() } else { theme::border_hi() }))
                    .when(on, |d| d.bg(rgba(theme::with_alpha(theme::accent(), 0.12))))
                    .text_size(px(11.5))
                    .text_color(rgb(if on { theme::accent_hi() } else { theme::muted() }))
                    .cursor_pointer()
                    .hover(|d| d.text_color(rgb(theme::text())))
                    .child(title)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.pages.guide.notes_scroll.scroll_to_top_of_item(at);
                        cx.notify();
                    })),
            );
        }
        let mut body = div()
            .id("guide-notes-body")
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .track_scroll(&self.pages.guide.notes_scroll)
            .px(px(14.))
            .py(px(10.))
            .flex()
            .flex_col();
        for (k, line) in lines.iter().enumerate() {
            let inside = part.is_some_and(|(a, b)| (a..b).contains(&k));
            body = body.child(
                div()
                    .py(px(1.))
                    .when(inside, |d| {
                        d.px(px(10.))
                            .border_l_2()
                            .border_color(rgb(theme::accent_dim()))
                            .bg(rgba(theme::with_alpha(theme::accent(), 0.05)))
                    })
                    .child(note_line(("guide-notes-line", k), line, &gems)),
            );
        }
        let drawer = div()
            .id("guide-notes")
            .absolute()
            .top(px(0.))
            .right(px(0.))
            .bottom(px(0.))
            .w(px(440.))
            .flex()
            .flex_col()
            .rounded_r(px(6.))
            .border_l_1()
            .border_color(rgb(theme::border_hi()))
            .bg(rgb(theme::panel()))
            .shadow_lg()
            .occlude()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(14.))
                    .py(px(10.))
                    .border_b_1()
                    .border_color(rgb(theme::border()))
                    .child(div().text_size(px(14.)).font_weight(FontWeight::BOLD).child(tr!("Author notes")))
                    .child(div().flex_1().child(small(from, theme::faint())))
                    .child(icon_button(
                        "guide-notes-close",
                        "✕",
                        cx.listener(|this, _, _, cx| {
                            this.pages.guide.notes = false;
                            cx.notify();
                        }),
                    )),
            )
            .child(div().px(px(14.)).py(px(8.)).border_b_1().border_color(rgb(theme::border())).child(chips))
            .child(body);
        // The step behind is dimmed, and a click on it closes the drawer.
        let scrim = div()
            .id("guide-notes-scrim")
            .absolute()
            .inset_0()
            .rounded(px(6.))
            .bg(rgba(theme::with_alpha(theme::bg(), 0.6)))
            .on_click(cx.listener(|this, _, _, cx| {
                this.pages.guide.notes = false;
                cx.notify();
            }));
        Some(div().id("guide-notes-layer").absolute().inset_0().child(scrim).child(drawer))
    }

    /// The next step in a line: where it starts, its new gems, passives and items, how many levels away it is.
    fn guide_next(&mut self, g: &Guide, i: usize, level: Option<u32>, pics: &Pics, cx: &mut Context<Self>) -> Div {
        let bar = div().flex().items_center().gap(px(6.)).px(px(14.)).py(px(9.)).text_size(px(12.));
        let Some(next) = g.steps.get(i + 1) else {
            return bar.child(small(tr!("This is the guide's last step."), theme::faint()));
        };
        let ch = bg::changes(g.steps.get(i), next);
        // Spaced apart, no dots: a wrapped line never ends or starts with one.
        let mut row = div()
            .flex_1()
            .min_w(px(0.))
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(10.))
            .gap_y(px(3.))
            .child(small(tr!("Next:"), theme::muted()))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(crate::ui::guide::step_name(g, i + 1)))
            .children(next.start().map(|l| small(tr!("at level {}", l), theme::muted())));
        // A single gem past the third is named, not "+1 more".
        let shown = if ch.new_gems.len() == 4 { 4 } else { 3 };
        for name in ch.new_gems.iter().take(shown) {
            row = row.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(gem_icon(name, 16., pics))
                    .child(div().text_color(rgb(theme::text())).child(name.clone())),
            );
        }
        if ch.new_gems.len() > shown {
            row = row.child(small(tr!("+{} more", ch.new_gems.len() - shown), theme::faint()));
        }
        if let Some(text) = crate::ui::guide_game::passive_text(self.state.read(cx), g, i + 1) {
            row = row.child(small(text, theme::muted()).whitespace_nowrap());
        }
        if !ch.items.is_empty() {
            row = row.child(small(
                count(ch.items.len(), tr!("1 new item"), tr!("{} new items", ch.items.len())),
                theme::muted(),
            ));
        }
        let to_go = match (level, next.start()) {
            (Some(l), Some(s)) if s > l => {
                Some(count((s - l) as usize, tr!("1 level away"), tr!("{} levels away", s - l)))
            }
            _ => None,
        };
        bar.id("guide-next")
            .cursor_pointer()
            .hover(|d| d.bg(rgb(theme::panel_hi())))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.pages.guide.step = Some(i + 1);
                cx.notify();
            }))
            .child(row)
            .children(to_go.map(|t| small(t, theme::faint()).flex_none()))
            .map(|d| div().child(d))
    }
}

#[cfg(test)]
mod tests {
    use super::with_tiers;

    #[test]
    fn a_support_named_without_its_tier_gets_the_guides_tier() {
        let gems: Vec<String> =
            ["Chain I", "Chain", "Rapid Attacks I", "Rapid Attacks II", "Rapid Attacks"].map(String::from).to_vec();
        assert_eq!(
            with_tiers("Lightning Spear: Rapid Attacks, Elemental Penetration, Chain.", &gems),
            "Lightning Spear: Rapid Attacks, Elemental Penetration, Chain I."
        );
        // Already tiered, part of a longer name, or in a link: as written.
        assert_eq!(with_tiers("Link Chain I to it", &gems), "Link Chain I to it");
        assert_eq!(with_tiers("Use Chain Lightning", &gems), "Use Chain Lightning");
        assert_eq!(with_tiers("see https://x.io/Chain", &gems), "see https://x.io/Chain");
    }
}
