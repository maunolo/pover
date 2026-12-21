//! Small building blocks shared by the windows: buttons, chips, toggles, section titles.

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, AnyView, App, AppContext, ClickEvent, Context, Div, ElementId, FontWeight, HighlightStyle,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString, Stateful, StatefulInteractiveElement, Styled,
    StyledText, Window, div, px, rgb, rgba, svg,
};
use pover_core::data::StepKind;
use pover_core::level::LevelState;
use pover_core::rewards::{RewardIcon, RewardItem};
use pover_core::tr;

use crate::theme;

/// Plain text button.
pub fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    div()
        .id(id.into())
        .px_2()
        .h(px(26.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(4.))
        .border_1()
        .border_color(rgb(theme::border()))
        .bg(rgb(theme::panel_hi()))
        .text_color(rgb(theme::text()))
        .text_size(px(12.))
        .cursor_pointer()
        .hover(|s| s.border_color(rgb(theme::border_hi())).bg(rgb(theme::raised())))
        .active(|s| s.bg(rgb(theme::bg())))
        .child(label.into())
        .on_click(on_click)
}

/// Button that stands out (main action of a panel).
pub fn primary_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id.into())
        .px_3()
        .h(px(26.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(4.))
        .bg(rgb(theme::accent()))
        .text_color(rgb(theme::accent_ink()))
        .text_size(px(12.))
        .font_weight(FontWeight::SEMIBOLD)
        .cursor_pointer()
        .hover(|s| s.bg(rgb(theme::accent_hi())))
        .child(label.into())
        .on_click(on_click)
}

/// Small square icon-like button with a text glyph.
pub fn icon_button(
    id: impl Into<ElementId>,
    glyph: &'static str,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id.into())
        .size(px(22.))
        .flex()
        .items_center()
        .justify_center()
        .rounded_sm()
        .text_color(rgb(theme::muted()))
        .text_size(px(12.))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(theme::panel_hi())).text_color(rgb(theme::text())))
        .child(glyph)
        .on_click(on_click)
}

/// On/off switch with a label.
pub fn toggle(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    toggle_idle(id, label, on, false, on_click)
}

/// A switch whose setting is kept but doesn't apply now (the feature it belongs to is off): a dimmed copy of its
/// real state (on: a faded accent track, knob right; off: grey, knob left), so what applies once the feature is
/// back on stays readable. Still clickable.
pub fn toggle_idle(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on: bool,
    idle: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let (track_bg, knob) = match (on, idle) {
        (true, false) => (theme::accent(), 0xffffff),
        (true, true) => (theme::mix(theme::raised(), theme::accent(), 0.5), theme::mix(theme::raised(), 0xffffff, 0.7)),
        (false, _) => (theme::raised(), if idle { theme::faint() } else { theme::muted() }),
    };
    let track = div()
        .w(px(28.))
        .h(px(16.))
        .flex_none()
        .rounded_full()
        .p(px(2.))
        .flex()
        .when(on, |d| d.justify_end())
        .bg(rgb(track_bg))
        .when(idle && !on, |d| d.border_1().border_color(rgb(theme::border_hi())).p(px(1.)))
        .child(div().size(px(12.)).rounded_full().bg(rgb(knob)));
    div()
        .id(id.into())
        .flex()
        .items_center()
        .gap_2()
        .py_1()
        .cursor_pointer()
        .text_size(px(13.))
        .text_color(rgb(if idle { theme::muted() } else { theme::text() }))
        .child(track)
        .child(label.into())
        .on_click(on_click)
}

/// A line with a box to tick (a bonus received, an optional done). `size` is the text size; ticked lines fade.
pub fn check_line(
    id: impl Into<ElementId>,
    checked: bool,
    text: impl Into<SharedString>,
    color: u32,
    size: f32,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let line = size * 1.34;
    let side = (size * 0.85).round();
    let boxed = div()
        .flex_none()
        .mt(px(((line - side) / 2.).floor()))
        .size(px(side))
        .rounded(px(2.))
        .border_1()
        .border_color(rgb(if checked { theme::good() } else { theme::faint() }))
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(side * 0.85))
        .line_height(px(side))
        .font_weight(FontWeight::BOLD)
        .text_color(rgb(theme::bg()))
        .when(checked, |d| d.bg(rgb(theme::good())).child("✓"));
    div()
        .id(id.into())
        .flex()
        .items_start()
        .gap(px((size * 0.5).round()))
        .rounded(px(3.))
        .cursor_pointer()
        .text_size(px(size))
        .line_height(px(line))
        .hover(|d| d.bg(rgba(theme::with_alpha(theme::panel_hi(), 0.7))))
        .child(boxed)
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .text_color(rgb(if checked { theme::faint() } else { color }))
                .when(checked, |d| d.line_through())
                .child(text.into()),
        )
        .on_click(on_click)
}

/// A chip that can be picked (filters, profiles, options).
pub fn choice(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    // The picked one says so with a ✓ as well as its colour: in themes whose accent sits near a game colour
    // (Ember's copper, a custom accent) the shape still tells picked from not.
    choice_frame(id, on, on_click)
        .gap(px(4.))
        .when(on, |d| {
            d.child(
                div().font_family(theme::FONT_SYMBOL).text_size(px(10.)).text_color(rgb(theme::accent())).child("✓"),
            )
        })
        .child(label.into())
}

fn choice_frame(
    id: impl Into<ElementId>,
    on: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    div()
        .id(id.into())
        .group(CHOICE_GROUP)
        .h(px(22.))
        .px(px(8.))
        .flex()
        .flex_none()
        .items_center()
        .rounded(px(3.))
        .border_1()
        .border_color(rgb(if on { theme::accent() } else { theme::border() }))
        .bg(if on {
            // A fill strong enough to tell on blue (Frost) and violet (Twilight) surfaces too, not only the border.
            rgba(theme::with_alpha(theme::accent(), 0.32))
        } else {
            rgba(theme::with_alpha(theme::panel(), 1.0))
        })
        .when(on, |d| d.font_weight(FontWeight::SEMIBOLD))
        .text_color(rgb(if on { theme::accent_hi() } else { theme::muted() }))
        .text_size(px(12.))
        .cursor_pointer()
        .hover(|d| d.border_color(rgb(theme::border_hi())).text_color(rgb(theme::text())))
        .on_click(on_click)
}

/// Hover group of a choice chip, so its icon lights up with its label.
const CHOICE_GROUP: &str = "choice";

/// A select box: what is picked, a faint line under it, and a chevron; lit while its menu is open.
pub fn select_box(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    sub: Option<SharedString>,
    open: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    picture_select_box(id, None, title, sub, open, on_click)
}

/// A [`select_box`] with a picture or icon before what is picked.
pub fn picture_select_box(
    id: impl Into<ElementId>,
    lead: Option<AnyElement>,
    title: impl Into<SharedString>,
    sub: Option<SharedString>,
    open: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let tall = sub.is_some();
    div()
        .id(id.into())
        .h(px(if tall { 40. } else { 28. }))
        .pl(px(if lead.is_some() { 8. } else { 10. }))
        .pr(px(10.))
        .flex()
        .flex_none()
        .items_center()
        .gap(px(8.))
        .rounded(px(5.))
        .border_1()
        .border_color(rgb(if open { theme::accent() } else { theme::border_hi() }))
        .bg(rgb(theme::panel_hi()))
        .cursor_pointer()
        .hover(|d| d.border_color(rgb(if open { theme::accent() } else { theme::muted() })))
        .children(lead)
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
                        .text_color(rgb(theme::text()))
                        .child(title.into()),
                )
                .children(sub.map(|s| div().truncate().text_size(px(11.)).text_color(rgb(theme::faint())).child(s))),
        )
        .child(div().flex_none().text_size(px(10.)).text_color(rgb(theme::muted())).child(if open {
            "▲"
        } else {
            "▼"
        }))
        .on_click(on_click)
}

/// What a click does.
pub type OnClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

/// One option of a [`segmented`] row: its label, whether it is the one picked, and what a click does.
pub type Segment = (SharedString, bool, OnClick);

/// Options joined in one box, the one picked lit (the weapon set, the boss).
pub fn segmented(id: &'static str, options: Vec<Segment>) -> Div {
    let mut row = div()
        .flex()
        .flex_none()
        .h(px(28.))
        .rounded(px(5.))
        .border_1()
        .border_color(rgb(theme::border_hi()))
        .bg(rgb(theme::panel()))
        .overflow_hidden();
    let last = options.len().saturating_sub(1);
    for (i, (label, on, click)) in options.into_iter().enumerate() {
        row = row.child(
            div()
                .id((id, i))
                .relative()
                .h_full()
                .px(px(10.))
                .flex()
                .items_center()
                .when(i < last, |d| d.border_r_1().border_color(rgb(theme::border_hi())))
                .bg(if on { rgba(theme::with_alpha(theme::accent(), 0.38)) } else { rgba(0) })
                // The picked one also gets an accent bar along its bottom: a fill alone barely shows on the violet
                // (Twilight) and blue (Frost) surfaces.
                .when(on, |d| {
                    d.child(div().absolute().left_0().right_0().bottom_0().h(px(2.)).bg(rgb(theme::accent())))
                })
                .text_size(px(12.))
                // White on the fill (not the accent's light tint): the picked one reads brightest in every theme.
                .text_color(rgb(if on { theme::text() } else { theme::muted() }))
                .when(on, |d| d.font_weight(FontWeight::SEMIBOLD))
                .cursor_pointer()
                .hover(|d| d.text_color(rgb(theme::text())))
                .child(label)
                .on_click(click),
        );
    }
    row
}

/// The box of a menu opened under its select box, drawn over the page.
pub fn menu_panel() -> Div {
    div()
        .p(px(6.))
        .rounded(px(6.))
        .border_1()
        .border_color(rgb(theme::border_hi()))
        .bg(rgb(theme::panel()))
        .shadow_lg()
        .flex()
        .flex_col()
        .gap(px(2.))
}

/// A row of a menu: a label, a faint note on the right, lit when it is the one in use.
pub fn menu_row(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    note: Option<SharedString>,
    on: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    div()
        .id(id.into())
        .min_h(px(26.))
        .px(px(8.))
        .py(px(3.))
        .flex()
        .items_center()
        .gap(px(8.))
        .rounded(px(4.))
        .cursor_pointer()
        .when(on, |d| d.bg(rgba(theme::with_alpha(theme::accent(), 0.12))))
        .hover(|d| d.bg(rgb(theme::panel_hi())))
        // The name keeps its room (up to a point); a long note is what gets cut.
        .child(
            div()
                .flex_shrink_0()
                .max_w(px(240.))
                .truncate()
                .text_size(px(12.))
                .text_color(rgb(if on { theme::accent_hi() } else { theme::text() }))
                .child(label.into()),
        )
        // On the right, cut at its end ("…") when there is no room.
        .child(div().flex_1().min_w(px(0.)).flex().justify_end().children(
            note.map(|n| div().min_w(px(0.)).truncate().text_size(px(11.)).text_color(rgb(theme::faint())).child(n)),
        ))
        .on_click(on_click)
}

/// An icon of `ui::icons` in a colour (its room when there is none, so names stay aligned).
pub fn type_icon(path: Option<&'static str>, size: f32, color: u32) -> AnyElement {
    match path {
        Some(p) => svg().path(p).size(px(size)).flex_none().text_color(rgb(color)).into_any_element(),
        None => div().size(px(size)).flex_none().into_any_element(),
    }
}

/// A chip that can be picked, with an icon before its label: item types and tabs of the regex page.
pub fn icon_choice(
    id: impl Into<ElementId>,
    icon: Option<&'static str>,
    label: impl Into<SharedString>,
    on: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let color = if on { theme::accent_hi() } else { theme::muted() };
    let mark = match icon {
        Some(p) => svg()
            .path(p)
            .size(px(16.))
            .flex_none()
            .text_color(rgb(color))
            .group_hover(CHOICE_GROUP, |s| s.text_color(rgb(theme::text())))
            .into_any_element(),
        None => type_icon(None, 16., color),
    };
    choice_frame(id, on, on_click).h(px(26.)).pl(px(7.)).gap(px(6.)).child(mark).child(label.into())
}

/// Big number with a label under it.
pub fn stat_card(value: impl Into<SharedString>, label: impl Into<SharedString>, color: u32) -> Div {
    div()
        .flex_1()
        .min_w(px(0.))
        .px(px(10.))
        .py(px(8.))
        .rounded(px(6.))
        .border_1()
        .border_color(rgb(theme::border()))
        .bg(rgb(theme::panel()))
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(
            div()
                .font_family(theme::FONT_MONO)
                .text_size(px(18.))
                .font_weight(FontWeight::BOLD)
                .text_color(rgb(color))
                .child(value.into()),
        )
        .child(div().text_size(px(11.)).text_color(rgb(theme::faint())).child(label.into()))
}

/// A button that can't be used now: greyed, with why on hover.
pub fn disabled_button(id: impl Into<ElementId>, label: impl Into<SharedString>, why: SharedString) -> Stateful<Div> {
    div()
        .id(id.into())
        .px_2()
        .h(px(26.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(4.))
        // Dashed and faded: plainly not clickable next to a real button.
        .border_1()
        .border_dashed()
        .border_color(rgb(theme::border_hi()))
        .opacity(0.6)
        .text_color(rgb(theme::faint()))
        .text_size(px(12.))
        .cursor_default()
        .child(label.into())
        .tooltip(tip(vec![why]))
}

/// Text that acts like a link.
pub fn link(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    div()
        .id(id.into())
        .flex_none()
        .text_size(px(12.))
        .text_color(rgb(theme::accent()))
        .cursor_pointer()
        .hover(|d| d.text_color(rgb(theme::accent_hi())).underline())
        .child(label.into())
        .on_click(on_click)
}

/// Thin horizontal bar filled to `pct` (0–100).
pub fn progress_bar(pct: f32, color: u32) -> Div {
    div()
        .h(px(6.))
        .w_full()
        .rounded(px(3.))
        // The empty track stays visible on any panel.
        .bg(rgba(theme::with_alpha(theme::text(), 0.12)))
        .child(div().h_full().rounded(px(3.)).w(gpui::relative(pct.clamp(0., 100.) / 100.)).bg(rgb(color)))
}

/// Rounded label with a colored text and a faint background of the same color.
pub fn chip(text: impl Into<SharedString>, color: u32) -> Div {
    div()
        .px(px(6.))
        .py(px(1.))
        .rounded(px(3.))
        .bg(rgba(theme::with_alpha(color, 0.14)))
        .when(theme::outlines(), |d| d.border_1().border_color(rgba(theme::with_alpha(color, 0.8))))
        .text_color(rgb(color))
        .text_size(px(11.))
        .child(text.into())
}

/// Pieces of a search where a line may break: after a space between quoted terms and after an "or" (`|`) outside
/// brackets. A piece still longer than `MAX` breaks between its words (outside brackets) first, so a long term
/// wraps as text does ("…% increased movement" / "speed$|"), and only a word longer still after its inner `|`.
pub fn regex_pieces(text: &str) -> Vec<String> {
    const MAX: usize = 44;
    /// Cuts after each char `at` says is a break, given the bracket depth.
    fn cut(text: &str, at: impl Fn(char, i32, bool) -> bool) -> Vec<String> {
        let mut out = Vec::new();
        let (mut cur, mut depth, mut quoted) = (String::new(), 0i32, false);
        for c in text.chars() {
            cur.push(c);
            match c {
                '"' => quoted = !quoted,
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth = (depth - 1).max(0),
                _ => {}
            }
            if at(c, depth, quoted) {
                out.push(std::mem::take(&mut cur));
            }
        }
        if !cur.is_empty() {
            out.push(cur);
        }
        out
    }
    let long = |p: &String| p.chars().count() > MAX;
    cut(text, |c, depth, quoted| (c == ' ' && !quoted) || (c == '|' && depth == 0))
        .into_iter()
        .flat_map(|p| if long(&p) { cut(&p, |c, depth, _| c == ' ' && depth == 0) } else { vec![p] })
        .flat_map(|p| if long(&p) { cut(&p, |c, _, _| c == '|') } else { vec![p] })
        .collect()
}

/// A search shown in a box: it wraps only between its terms or "or"s (see `regex_pieces`), never inside one.
pub fn regex_text(text: &str) -> Div {
    div().flex().flex_wrap().children(regex_pieces(text).into_iter().map(|p| div().whitespace_nowrap().child(p)))
}

/// A search shown term by term: each quoted term starts its own line, and a term too long for one line goes on
/// indented, so a line that breaks after an "or" (`|`) reads as the same term going on, not a new one.
pub fn regex_term_lines(text: &str) -> Div {
    div().flex().flex_col().children(crate::ui::library::regex_terms(text).into_iter().map(|term| {
        let pieces = regex_pieces(&term);
        // Hanging indent: the row is indented and its first piece pulled back, so only the lines after it sit in.
        div().flex().flex_wrap().pl(px(14.)).children(
            pieces
                .into_iter()
                .enumerate()
                .map(|(i, p)| div().whitespace_nowrap().when(i == 0, |d| d.ml(px(-14.))).child(p)),
        )
    }))
}

/// One line cut with "…" where it runs out of room. GPUI's `truncate()` measures a no-wrap text once, before its
/// width is known, and keeps that size: in a shrinking flex column the text is then clipped mid-word with no "…".
/// A one-line clamp is measured again at the width it gets, so the "…" shows.
pub fn one_line(d: Div) -> Div {
    d.overflow_hidden().line_clamp(1).text_ellipsis()
}

/// Uppercase section title.
pub fn section_title(text: impl Into<SharedString>) -> Div {
    let text: SharedString = text.into();
    div()
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(theme::faint()))
        .child(SharedString::from(text.to_uppercase()))
}

/// Bordered panel.
pub fn panel() -> Div {
    div()
        .flex_none()
        .p(px(10.))
        .rounded(px(6.))
        .border_1()
        .border_color(rgb(theme::border()))
        .bg(rgb(theme::panel()))
        .flex()
        .flex_col()
        .gap_2()
}

/// Step kind tag: "BOSS", "QUEST", ... in the kind's color.
pub fn kind_tag(kind: &StepKind) -> Div {
    let (label, color) = match kind {
        StepKind::Boss => (tr!("BOSS"), theme::tag_boss()),
        StepKind::Quest => (tr!("QUEST"), theme::tag_quest()),
        StepKind::Travel => (tr!("TRAVEL"), theme::tag_travel()),
        StepKind::Optional => (tr!("OPTIONAL"), theme::muted()),
        StepKind::Town => (tr!("TOWN"), theme::tag_town()),
    };
    chip(label, color).font_weight(FontWeight::SEMIBOLD).text_size(px(10.))
}

/// Text with one part in the accent color (the target of a guide step).
pub fn highlighted(text: &str, target: Option<std::ops::Range<usize>>) -> StyledText {
    let styled = StyledText::new(SharedString::from(text.to_string()));
    match target {
        Some(range) if range.end <= text.len() && range.start < range.end => styled.with_highlights([(
            range,
            HighlightStyle {
                color: Some(rgb(theme::accent()).into()),
                font_weight: Some(FontWeight::SEMIBOLD),
                ..Default::default()
            },
        )]),
        _ => styled,
    }
}

/// The verbs that start a step title, in English and in the guide's Portuguese (longer ones first).
const TITLE_VERBS: [&str; 23] = [
    "Abra o portão e derrote",
    "Complete os rituais e derrote",
    "Derrote",
    "Atravesse até",
    "Atravesse",
    "Viaje para",
    "Navegue para",
    "Siga para",
    "Entre no",
    "Entre na",
    "Suba até",
    "Conclua",
    "Open the gate and defeat",
    "Complete the rituals and defeat",
    "Defeat",
    "Cross to",
    "Cross",
    "Travel to",
    "Sail to",
    "Head to",
    "Enter the",
    "Climb to",
    "Complete",
];

/// The part of a step title to highlight: the explicit target, or what follows the verb up to " and ", " to "
/// or " in " (but not " in the ..."); in Portuguese up to " e ", " até ", " para " or " em ".
pub fn title_target(title: &str, target: Option<&str>) -> Option<std::ops::Range<usize>> {
    if let Some(t) = target.filter(|t| !t.is_empty())
        && let Some(i) = title.find(t)
    {
        return Some(i..i + t.len());
    }
    let verb =
        TITLE_VERBS.iter().find(|v| title.starts_with(**v) && title[v.len()..].starts_with(char::is_whitespace))?;
    let start = verb.len() + (title[verb.len()..].len() - title[verb.len()..].trim_start().len());
    let after = &title[start..];
    let mut cut = after.len();
    for pat in [" and ", " to ", " e ", " até ", " para ", " em "] {
        if let Some(i) = after.find(pat) {
            cut = cut.min(i);
        }
    }
    let mut from = 0;
    while let Some(i) = after[from..].find(" in ") {
        let j = from + i;
        if !after[j + 4..].starts_with("the ") {
            cut = cut.min(j);
            break;
        }
        from = j + 4;
    }
    (cut > 0).then(|| start..start + cut)
}

/// Color for a level state.
pub fn level_color(state: &LevelState) -> u32 {
    match state {
        LevelState::None => theme::muted(),
        LevelState::Ok => theme::good(),
        LevelState::Edge => theme::warn(),
        LevelState::Warn => 0xfb923c,
        LevelState::Danger => theme::danger(),
    }
}

/// Short tag and color for a reward kind.
pub fn reward_style(icon: RewardIcon) -> (&'static str, u32) {
    match icon {
        RewardIcon::SkillGem => ("Skill", 0x6fb7d8),
        RewardIcon::SupportGem => ("Support", 0x7fb56a),
        RewardIcon::SpiritGem => ("Spirit", 0xb48ad8),
        RewardIcon::Gold => ("Gold", 0xd8b84a),
        RewardIcon::Book => ("Book", 0xd8a24a),
        RewardIcon::Passive => ("Passive", 0xd2a54f),
        RewardIcon::Charm => ("Charm", 0x8fc7b0),
        RewardIcon::Rune => ("Rune", 0x9ab0c8),
        RewardIcon::Ring => ("Ring", 0xc8a0d8),
        RewardIcon::Amulet => ("Amulet", 0xd8a0a0),
        RewardIcon::Orb => ("Orb", 0xc8c8c8),
        RewardIcon::Waystone => ("Waystone", 0xa0b8d8),
        RewardIcon::Flask => ("Flask", 0xd88a6a),
        RewardIcon::Potion => ("Potion", 0xd86a8a),
        RewardIcon::Relic => ("Relic", 0xd8c86a),
        RewardIcon::Tool => ("Tool", 0xa8a8a8),
    }
}

/// Reward as a chip: "Skill · Uncut Skill Gem (Level 3)".
pub fn reward_chip(r: &RewardItem) -> Div {
    let (_, color) = reward_style(r.icon);
    chip(r.label.clone(), color)
}

/// A tooltip of a few lines, the first one brighter.
pub struct Tip(Vec<SharedString>);

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        // Block layout, not a flex column: a column measures a line's height before its width is known, so a line
        // that wraps would run into the next one.
        div()
            .max_w(px(280.))
            .px(px(8.))
            .py(px(5.))
            .rounded(px(4.))
            .border_1()
            .border_color(rgb(theme::border_hi()))
            .bg(rgb(theme::raised()))
            .font_family(theme::FONT_UI)
            .children(self.0.iter().enumerate().map(|(i, line)| {
                div()
                    .when(i > 0, |d| d.mt(px(2.)))
                    .text_size(px(if i == 0 { 12. } else { 11. }))
                    .text_color(rgb(if i == 0 { theme::text() } else { theme::muted() }))
                    .child(line.clone())
            }))
    }
}

pub fn tip(lines: Vec<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    move |_, cx| cx.new(|_| Tip(lines.clone())).into()
}

#[cfg(test)]
mod tests {
    use super::{regex_pieces, title_target};

    #[test]
    fn searches_break_only_between_terms() {
        let p = regex_pieces(r#""s: boo" "(6[6-9]|[7-9]\d)% inc|nt sp""#);
        assert_eq!(p, vec![r#""s: boo" "#, r#""(6[6-9]|[7-9]\d)% inc|"#, r#"nt sp""#]);
        assert_eq!(regex_pieces("").len(), 0);
        assert_eq!(p.concat(), r#""s: boo" "(6[6-9]|[7-9]\d)% inc|nt sp""#);
        // A term too long for a line wraps between its words, never inside its brackets.
        let t = r#""(2[5-9]|[3-9]\d|\d{3})% increased movement speed$|re r""#;
        let p = regex_pieces(t);
        assert_eq!(p[0], r#""(2[5-9]|[3-9]\d|\d{3})% "#);
        assert_eq!(p.concat(), t);
    }

    fn hl(t: &str) -> Option<&str> {
        title_target(t, None).map(|r| &t[r])
    }

    #[test]
    fn finds_the_target_after_the_verb() {
        assert_eq!(hl("Defeat Geonor and take the gem"), Some("Geonor"));
        assert_eq!(hl("Travel to The Grelwood"), Some("The Grelwood"));
        assert_eq!(hl("Enter the Mud Burrow"), Some("Mud Burrow"));
        assert_eq!(hl("Head to Clearfell in the north"), Some("Clearfell in the north"));
        assert_eq!(hl("Head to Clearfell in Ogham"), Some("Clearfell"));
        assert_eq!(hl("Collect the reward"), None);
    }

    #[test]
    fn finds_the_target_in_portuguese() {
        assert_eq!(hl("Derrote Asinia e pegue a primeira chave"), Some("Asinia"));
        assert_eq!(hl("Viaje para Traitor's Passage"), Some("Traitor's Passage"));
        assert_eq!(hl("Atravesse Kedge Bay até Journey's End"), Some("Kedge Bay"));
        assert_eq!(hl("Atravesse até The Bone Pits"), Some("The Bone Pits"));
        assert_eq!(hl("Entre no Mausoleum of the Praetor"), Some("Mausoleum of the Praetor"));
        assert_eq!(hl("Derrote Viper Napuatzi em Utzaal"), Some("Viper Napuatzi"));
        assert_eq!(hl("Complete os rituais e derrote The King in the Mists"), Some("The King in the Mists"));
        assert_eq!(hl("Fale com Una"), None);
    }
}
