//! The Build page's stats, always on the left: the main skill against the boss picked and on maps, its speed and
//! crits, and the defences. What is tried in the workspace (an upgrade found, the item copied in game) shows in
//! them as a change: the old value struck through, the new one, and how much it moved.

use gpui::prelude::FluentBuilder;
use gpui::{
    App, ClickEvent, Div, FontWeight, InteractiveElement, ParentElement, SharedString, StatefulInteractiveElement,
    Styled, Window, div, px, rgb, rgba,
};
use pover_core::pob::{self, BeforeAfter, Stats, Summary};
use pover_core::tr;

use crate::theme;
use crate::ui::build::{boss_label, delta, speed_label};
use crate::ui::widgets::{button, section_title, tip};

/// The width of the stats column.
pub const WIDTH: f32 = 280.;

/// Something tried, shown in the stats as a change: what it is ("Trying in your gloves"), its name, and the
/// build's numbers before and after.
/// The words of a title, a gem's level numeral kept with its name ("Chain III" never splits over two lines).
pub(crate) fn keep_numerals(title: &str) -> Vec<String> {
    let numeral = |w: &str| !w.is_empty() && w.chars().all(|c| matches!(c, 'I' | 'V' | 'X'));
    let mut out: Vec<String> = Vec::new();
    for w in title.split(' ').filter(|w| !w.is_empty()) {
        match out.last_mut() {
            Some(prev) if numeral(w.trim_end_matches([',', '.', ')'])) => {
                prev.push(' ');
                prev.push_str(w);
            }
            _ => out.push(w.to_string()),
        }
    }
    out
}

pub(crate) struct Preview {
    /// What is tried ("Trying in Ring 1"); empty: no strip (the gem changes, which their bar explains).
    pub kind: String,
    pub title: String,
    pub title_color: u32,
    pub map: BeforeAfter,
    pub boss: BeforeAfter,
}

/// One context's numbers: as calculated now, and before the change tried (none when nothing is tried).
#[derive(Clone, Copy)]
struct Numbers<'a> {
    now: &'a Stats,
    was: Option<&'a Stats>,
}

impl Numbers<'_> {
    fn get(&self, key: &str) -> (Option<f64>, Option<f64>) {
        (self.was.and_then(|w| w.get(key)), self.now.get(key))
    }

    fn trying(&self) -> bool {
        self.was.is_some()
    }
}

/// How a change is told: in percent of the old value ("+18.2%"), or as the difference itself, signed ("+62",
/// "+5%").
#[derive(Clone, Copy)]
enum Change {
    Ratio,
    /// In percent like the cards above ("-8.8%"), or as the difference when there was none before (0 to 47 Armour).
    RatioOr(fn(f64) -> String),
    Plain(fn(f64) -> String),
    /// A percentage stat: the percentage points added ("+19.9 pts").
    Points,
}

fn change(was: Option<f64>, now: Option<f64>, how: Change, show: fn(f64) -> String) -> Option<(String, u32)> {
    let (w, n) = (was?, now?);
    if show(w) == show(n) {
        return None;
    }
    match how {
        Change::Ratio => delta(was, now),
        Change::RatioOr(diff) => delta(was, now).or_else(|| {
            (w == 0.).then(|| (diff(n - w), if n > w { theme::good() } else { theme::danger() }))
        }),
        Change::Plain(diff) => Some((diff(n - w), if n > w { theme::good() } else { theme::danger() })),
        // From the values as shown: "+170%" to "+212%" says "+42.0 pts", not the "+41.5" of the unrounded numbers.
        Change::Points => {
            let d = shown_number(&show(n)).zip(shown_number(&show(w))).map_or(n - w, |(a, b)| a - b);
            Some((pts(d), if n > w { theme::good() } else { theme::danger() }))
        }
    }
}

/// The number a value shows ("+170%", "28,3%", "−5%"), as read.
fn shown_number(text: &str) -> Option<f64> {
    let t: String = text
        .chars()
        .filter_map(|c| match c {
            '0'..='9' | '.' | '-' => Some(c),
            ',' => Some('.'),
            '\u{2212}' => Some('-'),
            _ => None,
        })
        .collect();
    t.parse().ok()
}

fn small(text: impl Into<SharedString>, color: u32) -> Div {
    div().text_size(px(11.)).text_color(rgb(color)).child(text.into())
}

/// An old value, struck through: at the size of the change next to it and in the muted grey, so it still reads.
fn struck(text: String) -> Div {
    div().font_family(theme::FONT_MONO).text_size(px(11.)).text_color(rgb(theme::muted())).line_through().child(text)
}

fn whole(v: f64) -> String {
    pob::short_number(v)
}

fn signed(d: f64) -> String {
    format!("{:+}", d.round() as i64)
}

/// A difference of a big number, signed and short like the number itself ("+1.2K", "−419").
fn signed_short(d: f64) -> String {
    let sign = if d < 0. { "-" } else { "+" };
    format!("{sign}{}", pob::short_number(d.abs()))
}

/// A change in a percentage stat (crit chance, crit damage, movement speed, block): the percentage points added to
/// it ("+170%" to "+212%" is "+42.0 pts"), always with one decimal, so it never reads as a relative change like the
/// DPS's "+41.3%".
fn pts(d: f64) -> String {
    tr!("{} pts", pover_core::i18n::decimal(&format!("{d:+.1}")))
}

/// A box of the column, with its title (and a faint note on the right).
fn card(title: impl Into<SharedString>, note: Option<&str>) -> Div {
    div()
        .flex_none()
        .px(px(10.))
        .py(px(8.))
        .rounded(px(6.))
        .border_1()
        .border_color(rgb(theme::border()))
        .bg(rgb(theme::panel()))
        .flex()
        .flex_col()
        .gap(px(5.))
        .child(
            div()
                .flex()
                .items_center()
                .child(section_title(title))
                .child(div().flex_1())
                .children(note.map(|n| small(n.to_string(), theme::faint()))),
        )
}

/// A big number (the DPS, the hit) and what it is; when something is tried, the old value and the change under it.
/// `beside_big`: a small figure next to a big one (the boss card) shares its line, so both numbers stand on one
/// baseline: the same line height, and the smaller text lowered by the difference of their ascents.
fn figure(label: &str, n: Numbers, key: &str, big: bool, beside_big: bool) -> Div {
    let (was, now) = n.get(key);
    let moved = change(was, now, Change::Ratio, whole);
    let size = if big { 22. } else { 15. };
    div()
        .flex()
        .flex_col()
        .min_w(px(0.))
        .child(small(label.to_string(), theme::faint()))
        .child(
            div()
                .font_family(theme::FONT_MONO)
                .when(big || beside_big, |d| d.line_height(px(28.)))
                .when(beside_big && !big, |d| d.pt(px(0.36 * (22. - 15.))))
                .text_size(px(size))
                .font_weight(if big { FontWeight::BOLD } else { FontWeight::SEMIBOLD })
                .text_color(rgb(theme::text()))
                .child(now.map(whole).unwrap_or_else(|| "—".into())),
        )
        .when_some(moved.filter(|_| n.trying()), |d, (t, c)| {
            d.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .children(was.map(|w| struck(whole(w))))
                    .child(div().font_family(theme::FONT_MONO).text_size(px(11.)).text_color(rgb(c)).child(t)),
            )
        })
}

/// A line of the column: its label, its value and, while something is tried, how much it moved.
fn line(
    label: &str,
    n: Numbers,
    (was, now): (Option<f64>, Option<f64>),
    show: fn(f64) -> String,
    color: u32,
    how: Change,
) -> Option<Div> {
    let now = now?;
    let moved = change(was, Some(now), how, show).filter(|_| n.trying());
    // While something is tried, a value that moved has its old value struck through before it, on the same row: the
    // column keeps its height, so nothing under it is pushed off screen.
    let old = moved.as_ref().and(was).map(show);
    Some(
        div()
            .flex()
            .items_center()
            .gap(px(5.))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .truncate()
                    .text_size(px(12.))
                    .text_color(rgb(theme::muted()))
                    .child(label.to_string()),
            )
            // Fixed, right-aligned columns (old value while something is tried, value, change): the value and its
            // change stay put when the changes appear, the old value takes its room from the label.
            .when(n.trying(), |d| {
                d.child(
                    div()
                        .w(px(36.))
                        .flex_none()
                        .flex()
                        .justify_end()
                        .whitespace_nowrap()
                        .children(old.map(struck)),
                )
            })
            .child(
                div()
                    .w(px(42.))
                    .flex_none()
                    .flex()
                    .justify_end()
                    .whitespace_nowrap()
                    .font_family(theme::FONT_MONO)
                    .text_size(px(12.))
                    .text_color(rgb(color))
                    .child(show(now)),
            )
            // The change column is always there, empty while nothing is tried: values never shift between states.
            // Wide enough for "+19.9 pts" or "−12.5%": a change never runs into its value.
            .child({
                let (text, c) = moved.unwrap_or_default();
                let points = matches!(how, Change::Points);
                div()
                    .id(SharedString::from(format!("pob-change:{label}")))
                    .w(px(58.))
                    .flex_none()
                    .whitespace_nowrap()
                    .flex()
                    .justify_end()
                    .font_family(theme::FONT_MONO)
                    .text_size(px(11.))
                    .text_color(rgb(c))
                    .when(points && !text.is_empty(), |d| {
                        d.tooltip(tip(vec![
                            tr!("Percentage points: what is added to the stat, not a change in percent of it.").into(),
                        ]))
                    })
                    // "pts" smaller than its figure: the figure is what's read, the unit only tells it apart from a %.
                    .map(|d| match text.rsplit_once(' ').filter(|_| points) {
                        Some((figure, unit)) => d
                            .items_baseline()
                            .gap(px(2.))
                            .child(figure.to_string())
                            .child(div().text_size(px(9.5)).child(unit.to_string())),
                        None => d.child(text),
                    })
            }),
    )
}

/// A resistance's colour: plain at its cap, a warning under it, danger below zero.
fn resist_color(v: f64, cap: f64) -> u32 {
    if v >= cap {
        theme::text()
    } else if v >= 0. {
        theme::warn()
    } else {
        theme::danger()
    }
}

/// The four resistances side by side, each with its change while something is tried.
fn resists(n: Numbers, ci: bool) -> Div {
    let mut row = div().flex().gap(px(4.));
    for (label, key, color) in [
        (tr!("Fire"), "FireResist", 0xe8775d),
        (tr!("Cold"), "ColdResist", 0x6fa8ef),
        (tr!("Lightning"), "LightningResist", 0xe6c75a),
        (tr!("Chaos"), "ChaosResist", 0xc77ad8),
    ] {
        let (was, now) = n.get(key);
        let moved = change(was, now, Change::Plain(signed), |v| format!("{}", v.round() as i64));
        // Chaos Inoculation makes chaos damage harmless: its resistance is no warning.
        let immune = ci && key == "ChaosResist";
        // Its cap (75 unless the build raises it): under it, the cap shows beside the value ("70/75").
        let cap = n.now.get(&format!("{key}Max")).unwrap_or(75.);
        // Every resistance with its cap ("75/75", "70/75"): the four read alike, capped or not.
        let under = !immune && now.is_some();
        let dropped =
            n.trying() && !immune && was.zip(now).is_some_and(|(w, v)| v < cap && w.round() > v.round());
        row = row.child(
            div()
                .flex_1()
                .min_w(px(0.))
                .py(px(4.))
                .rounded(px(4.))
                .bg(rgb(theme::panel_hi()))
                .border_1()
                // Outlined in red when the change tried takes it under its cap.
                .border_color(rgb(if dropped { theme::danger() } else { theme::panel_hi() }))
                .flex()
                .flex_col()
                .items_center()
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .child(
                            div()
                                .font_family(theme::FONT_MONO)
                                .text_size(px(14.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(if immune {
                                    theme::muted()
                                } else {
                                    now.map_or(theme::faint(), |v| resist_color(v, cap))
                                }))
                                .child(if immune {
                                    tr!("Immune").to_string()
                                } else {
                                    now.map(|v| format!("{}", v.round() as i64)).unwrap_or_else(|| "—".into())
                                }),
                        )
                        .when(under, |d| {
                            d.child(
                                div()
                                    .font_family(theme::FONT_MONO)
                                    .text_size(px(10.))
                                    .text_color(rgb(theme::faint()))
                                    .child(format!("/{}", cap.round() as i64)),
                            )
                        }),
                )
                .child(div().text_size(px(10.)).text_color(rgb(color)).child(if immune {
                    tr!("Chaos").to_string()
                } else {
                    label.to_string()
                }))
                // The change as the other lines tell it: the old value struck through, then a tinted pill (green or
                // red, never read as the element's own colour above it).
                .when_some(moved.filter(|_| n.trying() && !immune), |d, (t, c)| {
                    d.child(
                        div()
                            .mt(px(2.))
                            .flex()
                            .items_center()
                            .gap(px(3.))
                            .children(was.map(|w| struck(format!("{}", w.round() as i64)).text_size(px(10.))))
                            .child(
                                div()
                                    .px(px(4.))
                                    .rounded(px(3.))
                                    .bg(rgba(theme::with_alpha(c, 0.16)))
                                    .font_family(theme::FONT_MONO)
                                    .text_size(px(10.))
                                    .text_color(rgb(c))
                                    .child(t),
                            ),
                    )
                }),
        );
    }
    row
}

/// The stats column: what is tried (with a button to stop), the boss and map numbers, offence and defence.
pub(crate) fn stats_column(
    summary: &Summary,
    preview: Option<&Preview>,
    on_clear: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    let boss = Numbers { now: preview.map_or(&summary.boss, |p| &p.boss.after), was: preview.map(|p| &p.boss.before) };
    let map = Numbers { now: preview.map_or(&summary.map, |p| &p.map.after), was: preview.map(|p| &p.map.before) };
    let mut col = div().w(px(WIDTH)).flex_none().flex().flex_col().gap(px(8.));
    if let Some(p) = preview.filter(|p| !p.kind.is_empty()) {
        col = col.child(
            div()
                .px(px(10.))
                .py(px(7.))
                .rounded(px(6.))
                .border_1()
                .border_color(rgb(theme::accent_dim()))
                .bg(rgba(theme::with_alpha(theme::accent(), 0.07)))
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div().flex_1().min_w(px(0.)).flex().flex_col().child(small(p.kind.clone(), theme::muted())).child(
                        // Wraps: the whole change is read here ("Garukhan's Resolve in place of Chain III").
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(p.title_color))
                            .flex()
                            .flex_wrap()
                            .gap_x(px(3.5))
                            .children(keep_numerals(&p.title).into_iter().map(|w| div().whitespace_nowrap().child(w))),
                    ),
                )
                .child(button("pob-preview-clear", tr!("Clear"), on_clear)),
        );
    }
    // A skill that hits once per use (a travel skill): its DPS is the damage of one use times uses per second, and
    // the damage of one use comes second in place of the average hit.
    let (second, second_key) =
        if summary.per_use { (tr!("Damage per use"), "PerUse") } else { (tr!("Average hit"), "Hit") };
    let mut boss_card = card(boss_label(summary.boss_kind), None).child(
        // Top-aligned: the two captions sit on one line, whatever the size of the numbers under them.
        div()
            .flex()
            .items_start()
            .gap(px(14.))
            .child(figure(tr!("DPS"), boss, "Dps", true, false))
            .child(figure(second, boss, second_key, false, true)),
    );
    if summary.per_use {
        boss_card = boss_card.child(small(tr!("Per use: one hit or cast · DPS: non-stop"), theme::faint()));
    }
    col = col.child(boss_card).child(
        card(tr!("Maps"), Some(tr!("normal monsters"))).child(
            div()
                .flex()
                .gap(px(14.))
                // The same order as the boss card above.
                .child(figure(tr!("DPS"), map, "Dps", false, false))
                .child(figure(second, map, second_key, false, false)),
        ),
    );

    // The main skill's speed and crits (lucky crits and the like: the chance that counts, too), and the movement
    // speed.
    // Crits in plain text: yellow stays the colour of a warning (a resistance under its cap).
    const CRIT: u32 = 0xd6c8f0;
    let crit_key =
        if boss.now.get("PreEffectiveCritChance").is_some() { "PreEffectiveCritChance" } else { "CritChance" };
    let crit = boss.get(crit_key);
    let crits = crit.1.is_some_and(|v| v > 0.);
    let effective = boss.get("CritChance");
    let lucky =
        crits && crit_key != "CritChance" && effective.1.zip(crit.1).is_some_and(|(e, c)| (e - c).abs() >= 0.05);
    let speed = boss.get("Speed");
    let offence = card(tr!("Offence"), None)
        .children(speed.1.filter(|v| *v > 0.).and_then(|_| {
            line(
                speed_label(summary.speed_kind.as_deref()),
                boss,
                speed,
                |v| format!("{v:.2}"),
                theme::text(),
                Change::Ratio,
            )
        }))
        .children(
            crits
                .then(|| line(tr!("Crit chance"), boss, crit, |v| format!("{v:.1}%"), CRIT, Change::Points))
                .flatten(),
        )
        .children(
            lucky
                .then(|| {
                    // Above the crit chance: crits are lucky (rolled twice, the better kept). Under it: hits that
                    // miss can't crit. Said under the line, and whole on hover.
                    let higher = effective.1.zip(crit.1).is_some_and(|(e, c)| e > c);
                    let note = if higher {
                        tr!("crit chance rolled twice (lucky) × chance to hit")
                    } else {
                        tr!("crit chance × chance to hit")
                    };
                    line(tr!("Effective crit"), boss, effective, |v| format!("{v:.1}%"), CRIT, Change::Points).map(
                        |l| {
                            div()
                                .id("pob-effective-crit")
                                .flex()
                                .flex_col()
                                .tooltip(tip(vec![
                                    tr!("The chance a hit crits, all counted: crits rolled twice when they are lucky, and hits that miss.").into(),
                                    tr!("Path of Building uses it for the DPS. The crit chance above is the one on your character sheet.").into(),
                                ]))
                                .child(l)
                                .child(small(note.to_string(), theme::faint()).mt(px(-3.)))
                        },
                    )
                })
                .flatten(),
        )
        .children(
            crits
                .then(|| {
                    let (w, n) = boss.get("CritMultiplier");
                    let bonus = |v: f64| (v - 1.) * 100.;
                    line(
                        tr!("Crit damage bonus"),
                        boss,
                        (w.map(bonus), n.map(bonus)),
                        |v| format!("{:+}%", v.round() as i64),
                        CRIT,
                        Change::Points,
                    )
                })
                .flatten(),
        )
        .children({
            let (w, n) = boss.get("EffectiveMovementSpeedMod");
            let pc = |v: f64| (v - 1.) * 100.;
            line(
                tr!("Movement speed"),
                boss,
                (w.map(pc), n.map(pc)),
                |v| format!("{:+}%", v.round() as i64),
                theme::text(),
                Change::Points,
            )
        });

    let plain =
        |label: &str, key: &str, color: u32| line(label, boss, boss.get(key), whole, color, Change::RatioOr(signed_short));
    // Chaos Inoculation leaves 1 life by design: not a danger sign.
    let ci = boss.get("Life").1.is_some_and(|l| l <= 1.) && boss.get("EnergyShield").1.is_some_and(|e| e > 0.);
    // Chaos Inoculation: life is 1 on purpose, so it's grey; the chaos tile says Immune.
    // Named for it, so a bare "1" never reads as a calculation bug.
    let life = if ci {
        plain(tr!("Life (CI)"), "Life", theme::muted())
    } else {
        plain(tr!("Life"), "Life", 0xe05d5d)
    };
    let defence = card(tr!("Defence"), None)
        .children(life)
        // Energy shield a pale cyan, mana a deeper blue: two colours, not one blue twice.
        .children(plain(tr!("Energy shield"), "EnergyShield", 0x8fd3e8))
        .children(plain(tr!("Mana"), "Mana", 0x5b8def))
        .children(plain(tr!("Spirit"), "Spirit", theme::text()))
        // In percent like the other defences and the cards ("-8.8%"): every big number tells its change the same way;
        // the percentage stats (crit, movement, block) in points.
        .children(line(tr!("Effective HP"), boss, boss.get("TotalEHP"), whole, theme::text(), Change::RatioOr(signed_short)))
        .children(
            plain(tr!("Armour"), "Armour", theme::text()).filter(|_| boss.now.get("Armour").is_some_and(|v| v > 0.)),
        )
        .children(
            plain(tr!("Evasion"), "Evasion", theme::text()).filter(|_| boss.now.get("Evasion").is_some_and(|v| v > 0.)),
        )
        .children(
            line(
                tr!("Block"),
                boss,
                boss.get("EffectiveBlockChance"),
                |v| format!("{}%", v.round() as i64),
                theme::text(),
                Change::Points,
            )
            .filter(|_| boss.now.get("EffectiveBlockChance").is_some_and(|v| v > 0.)),
        )
        .child(div().pt(px(3.)).child(resists(boss, ci)));
    col.child(offence).child(defence)
}
