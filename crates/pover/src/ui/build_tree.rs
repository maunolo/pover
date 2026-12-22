//! The Build page's Passive tree tab: PoB's passive tree, to plan or refund passives, drawn with PoB's pictures
//! (icons, frames, jewels: `pob/art.rs`) at any zoom, and with simple shapes until they're read. It follows the weapon set
//! picked in the toolbar: that set's weapon set passives count, the other set's are faded. The passive under the
//! mouse shows what it gives and what planning or refunding it would change; drag to move, the wheel to zoom.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, Bounds, ContentMask, Context, Corners, Div, FontWeight, InteractiveElement, IntoElement,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, PathBuilder, Pixels, Point,
    ScrollWheelEvent, StatefulInteractiveElement, Styled, TextRun, Window, canvas, div, fill, point, px, rgb, rgba,
    size,
};
use pover_core::pob::{Attribute, NodeKind, PassiveTry, Summary, TreeNode};
use pover_core::tr;

use crate::pob::art::Art;
use crate::pob::tree::{Drawing, Now, attribute_name};
use crate::theme;
use crate::ui::build::{small, text};
use crate::ui::main_window::MainWindow;
use crate::ui::widgets::{segmented, tip};

/// Allocated with the tree's points.
pub(crate) const OWN: u32 = 0xc8a75a;

/// A weapon set's passives: each set in its colour (not Path of Building's red and green, which are refunded and
/// planned here).
pub(crate) fn set_color(set: u8) -> u32 {
    match set {
        2 => 0xb18cf2,
        3 => 0xe58ac2,
        _ => 0x6fa8ef,
    }
}

/// `color` taken `t` of the way from the backdrop: a disc's fill (0.2), a faded ring (0.45).
fn toward(color: u32, t: f32) -> u32 {
    mix(BACKDROP, color, t)
}

/// `color` lightened for a name on the tree.
fn lighter(color: u32) -> u32 {
    mix(color, 0xffffff, 0.35)
}

fn mix(a: u32, b: u32, t: f32) -> u32 {
    let ch = |c: u32, shift: u32| ((c >> shift) & 0xff) as f32;
    [16, 8, 0].iter().fold(0, |out, &s| out | (((ch(a, s) + (ch(b, s) - ch(a, s)) * t).round() as u32) << s))
}

pub(crate) fn planned() -> u32 {
    theme::good()
}

/// A passive taken at a guide's step: green with the tree's points, else its weapon set's colour.
pub(crate) fn planned_in(set: u8) -> u32 {
    if set > 0 { set_color(set) } else { planned() }
}
pub(crate) fn refunded() -> u32 {
    theme::danger()
}
const IDLE_FILL: u32 = 0x15171b;
const IDLE_RING: u32 = 0x4a505a;
const IDLE_LINE: u32 = 0x2a2e35;
const BACKDROP: u32 = 0x0b0c0e;
/// How close the view can get (pixels per tree unit).
const MAX_ZOOM: f32 = 1.2;

/// Where the view looks: the tree point in its middle, and how many pixels a tree unit takes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub x: f32,
    pub y: f32,
    pub zoom: f32,
}

impl Place {
    /// The view fitting a box of the tree in `w` × `h` pixels, with some room around.
    fn fit(min: (f32, f32), max: (f32, f32), w: f32, h: f32) -> Place {
        let (bw, bh) = ((max.0 - min.0).max(400.) * 1.15, (max.1 - min.1).max(400.) * 1.15);
        Place { x: (min.0 + max.0) / 2., y: (min.1 + max.1) / 2., zoom: (w / bw).min(h / bh).min(MAX_ZOOM) }
    }

    fn screen(&self, b: &Bounds<Pixels>, x: f32, y: f32) -> Point<Pixels> {
        let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
        point(b.origin.x + px(w / 2. + (x - self.x) * self.zoom), b.origin.y + px(h / 2. + (y - self.y) * self.zoom))
    }

    fn tree(&self, b: &Bounds<Pixels>, p: Point<Pixels>) -> (f32, f32) {
        let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
        let (sx, sy) = (f32::from(p.x - b.origin.x), f32::from(p.y - b.origin.y));
        (self.x + (sx - w / 2.) / self.zoom, self.y + (sy - h / 2.) / self.zoom)
    }

    /// `zoom` times closer (or further), the tree point at `at` (in the view) staying where it is.
    fn zoomed(&self, factor: f32, at: (f32, f32), min: f32) -> Place {
        let zoom = (self.zoom * factor).clamp(min, MAX_ZOOM);
        let k = self.zoom / zoom;
        Place { x: at.0 + (self.x - at.0) * k, y: at.1 + (self.y - at.1) * k, zoom }
    }

    /// The same drawing on screen once the view's middle moved by `by` pixels.
    fn moved(&self, by: (f32, f32)) -> Place {
        Place { x: self.x + by.0 / self.zoom, y: self.y + by.1 / self.zoom, zoom: self.zoom }
    }
}

/// The Passive tree tab's view.
#[derive(Default)]
pub struct TreeView {
    place: Option<Place>,
    /// How far the view's middle moved in the page since `place` was set (the changes bar showing above pushes it
    /// down and shortens it): the drawing stays where it was, under the mouse.
    moved: Rc<Cell<(f32, f32)>>,
    /// Where the tree was laid out last in the page (not on screen: scrolling the page moves the drawing along).
    laid: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// The build and tree version the view was placed for: another is placed again.
    placed_for: Option<(String, String)>,
    /// A drag under way: where the mouse went down and the view then; whether it moved far enough to be a drag.
    drag: Option<(Point<Pixels>, Place)>,
    dragged: bool,
    /// Where the tree was drawn on screen last, and its size in the page.
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    size: (f32, f32),
}

impl TreeView {
    /// Where the view looks now.
    fn place(&self) -> Option<Place> {
        Some(self.place?.moved(self.moved.get()))
    }

    fn set_place(&mut self, place: Option<Place>) {
        self.place = place;
        self.moved.set((0., 0.));
    }
}

/// How a passive looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Look {
    Idle,
    /// Allocated in the build, with its points (0: the tree's, else the weapon set's).
    Own(u8),
    /// A weapon set passive of another set (its number): allocated, but not counted.
    OtherSet(u8),
    /// Planned on the Build page (0); taken at a guide's step, with its points (0: the tree's, else the weapon set's
    /// it's drawn in).
    Planned(u8),
    Refunded,
    /// Allocated by an item (an amulet's anointment), not the tree: drawn allocated, its lines not (as PoB does).
    Granted,
}

impl Look {
    fn allocated(self) -> bool {
        matches!(self, Look::Own(_) | Look::OtherSet(_) | Look::Planned(_))
    }

    /// The weapon set whose colour it's drawn in (0: none).
    fn set(self) -> u8 {
        match self {
            Look::Own(m) | Look::OtherSet(m) | Look::Planned(m) => m,
            _ => 0,
        }
    }
}

/// How passive `id` looks with weapon set `set` in use; `set` 0 for a guide's step, where every set's passives count,
/// each in its colour (the new ones too).
fn look(now: &Now, id: u32, set: u8) -> Look {
    match (now.alloc.get(&id), now.own_mode(id)) {
        (Some(&m), Some(_)) if m > 0 && set > 0 && m != set => Look::OtherSet(m),
        (Some(&m), Some(_)) => Look::Own(m),
        (Some(&m), None) => Look::Planned(if set == 0 { m } else { 0 }),
        (None, Some(_)) => Look::Refunded,
        (None, None) if now.granted.contains(&id) => Look::Granted,
        (None, None) => Look::Idle,
    }
}

/// A passive's size: its radius in tree units, and the least it takes on screen.
fn radius(kind: NodeKind) -> (f32, f32) {
    match kind {
        NodeKind::Normal => (24., 1.8),
        NodeKind::Notable => (38., 3.),
        NodeKind::Keystone => (54., 4.5),
        NodeKind::Socket => (36., 3.),
        NodeKind::Class => (80., 5.),
        NodeKind::AscendancyStart => (30., 2.5),
    }
}

fn radius_px(kind: NodeKind, zoom: f32) -> f32 {
    let (r, min) = radius(kind);
    (r * zoom).max(min)
}

/// A passive drawn with PoB's pictures: it has some.
fn pictured(n: &TreeNode) -> bool {
    n.frames.is_some()
}

/// The zoom a passive's pictures are drawn at: the view's, or more far away, so its frame is never smaller than its
/// disc would be.
fn art_zoom(n: &TreeNode, zoom: f32) -> f32 {
    let r = n.frame_size.max(n.size);
    if r > 0. { zoom.max(radius(n.kind).1 / r) } else { zoom }
}

/// How big a passive is on screen (its radius, in pixels): its icon (or frame, without one) when drawn with PoB's
/// pictures (`art`: they're in), else its disc.
fn size_px(n: &TreeNode, zoom: f32, art: bool) -> f32 {
    if art && pictured(n) {
        let r = if n.icon.is_some() && n.size > 0. { n.size } else { n.frame_size.max(n.size) * 0.8 };
        r * art_zoom(n, zoom)
    } else {
        radius_px(n.kind, zoom)
    }
}

/// A ring of radius `r` around `at`.
fn ring(at: Point<Pixels>, r: f32, width: f32, color: u32) -> gpui::PaintQuad {
    let disc = Bounds::new(point(at.x - px(r), at.y - px(r)), size(px(2. * r), px(2. * r)));
    fill(disc, rgba(0)).corner_radii(px(r)).border_widths(px(width)).border_color(rgba(color))
}

/// A passive drawn with PoB's pictures: its icon (lit when allocated, dimmed when not) in its frame (allocated, on the
/// way to the passive under the mouse, or not), a socket's jewel, then Pover's rings (planned, refunded, weapon set,
/// found, under the mouse). False when its frame isn't read (yet): it's drawn plain.
fn picture(scene: &Scene, n: &TreeNode, l: Look, at: Point<Pixels>, window: &mut Window) -> bool {
    let Some(frames) = &n.frames else { return false };
    let zoom = art_zoom(n, scene.place.zoom);
    let previewed = scene.preview.contains(&n.id);
    let taken = matches!(l, Look::Own(_) | Look::Planned(_) | Look::Granted);
    let state = if taken || scene.hover == Some(n.id) {
        2
    } else if previewed && !scene.refund {
        1
    } else {
        0
    };
    let Some(frame) = scene.art.get(&frames[state]) else { return false };
    let square = |r: f32| Bounds::new(point(at.x - px(r), at.y - px(r)), size(px(2. * r), px(2. * r)));
    let frame_r = n.frame_size.max(n.size) * zoom;
    let icon_name = scene.now.icons.get(&n.id).or(n.icon.as_ref());
    let icon_r = n.size * zoom;
    if let Some(icon) = icon_name.and_then(|name| scene.art.get(name)) {
        let _ = window.paint_image(square(icon_r), Corners::all(px(icon_r)), icon.clone(), 0, false);
        // Not allocated: dimmed, as Path of Building draws it.
        if !taken {
            window.paint_quad(fill(square(icon_r), rgba(0x0000_0080)).corner_radii(px(icon_r)));
        }
    }
    let _ = window.paint_image(square(frame_r), Corners::default(), frame.clone(), 0, false);
    if n.kind == NodeKind::Socket
        && taken
        && let Some(jewel) = scene.now.jewels.get(&n.id).and_then(|name| scene.art.get(name))
    {
        let _ = window.paint_image(square(frame_r), Corners::default(), jewel.clone(), 0, false);
    }
    // Pover's marks, just round the icon (or inside the frame, without one).
    let mark_r = if icon_name.is_some() && icon_r > 0. { icon_r + 1. } else { frame_r * 0.8 };
    let width = (frame_r * 0.08).clamp(1.5, 3.);
    let mark = match l {
        _ if previewed && scene.refund => Some(theme::with_alpha(refunded(), 1.)),
        _ if previewed => Some(theme::with_alpha(planned(), 0.9)),
        Look::Planned(m) => Some(theme::with_alpha(planned_in(m), 1.)),
        Look::Refunded => Some(theme::with_alpha(refunded(), 1.)),
        Look::Own(m) if m > 0 => Some(theme::with_alpha(set_color(m), 1.)),
        Look::OtherSet(m) => Some(theme::with_alpha(set_color(m), 0.45)),
        _ => None,
    };
    if let Some(color) = mark {
        window.paint_quad(ring(at, mark_r, width, color));
    }
    // A passive planned or refunded glows: at the default zoom a passive is a few pixels wide, and the change is
    // what the player looks for.
    if let Some(c) = match l {
        Look::Planned(m) => Some(planned_in(m)),
        Look::Refunded => Some(refunded()),
        _ => None,
    } {
        halo(window, at, frame_r, c);
    }
    if scene.found.contains(&n.id) {
        window.paint_quad(ring(at, frame_r + 3., 2., theme::with_alpha(theme::warn(), 1.)));
    }
    if scene.hover == Some(n.id) {
        window.paint_quad(ring(at, frame_r + 1.5, 1.5, theme::with_alpha(theme::text(), 0.7)));
    }
    true
}

/// A soft glow round a passive, never smaller than a few pixels on screen.
fn halo(window: &mut Window, at: Point<Pixels>, r: f32, color: u32) {
    let r = (r + 3.).max(8.);
    window.paint_quad(ring(at, r, 3., theme::with_alpha(color, 0.45)));
    window.paint_quad(ring(at, r + 3., 3., theme::with_alpha(color, 0.18)));
}

/// The passives drawn: the tree's, and the ascendancy's of the tree shown (each ascendancy has its own place around
/// the tree; the others are left out).
fn shown(node: &TreeNode, now: &Now) -> bool {
    match &node.ascendancy {
        None => true,
        Some(a) => now.state.ascendancy.as_ref() == Some(a) || now.state.secondary.as_ref() == Some(a),
    }
}

/// The box the passives in `ids` fit in.
fn extent(drawing: &Drawing, ids: impl Iterator<Item = u32>) -> Option<((f32, f32), (f32, f32))> {
    let mut b: Option<((f32, f32), (f32, f32))> = None;
    for n in ids.filter_map(|id| drawing.node(id)) {
        let ((x0, y0), (x1, y1)) = b.unwrap_or(((n.x, n.y), (n.x, n.y)));
        b = Some(((x0.min(n.x), y0.min(n.y)), (x1.max(n.x), y1.max(n.y))));
    }
    b
}

/// Views worth a button: the build's tree (its passives outside the ascendancy), its ascendancy, the whole tree, the
/// passives planned (a guide's step: those it takes).
#[derive(Clone, Copy)]
pub(crate) enum Frame {
    Yours,
    Ascendancy,
    Whole,
    Planned,
}

fn frame(drawing: &Drawing, now: &Now, frame: Frame, w: f32, h: f32) -> Option<Place> {
    let nodes = drawing.data.nodes.iter();
    let ext = match frame {
        Frame::Yours => extent(
            drawing,
            nodes
                .filter(|n| n.ascendancy.is_none() && n.kind != NodeKind::Class && now.alloc.contains_key(&n.id))
                .map(|n| n.id),
        ),
        Frame::Ascendancy => extent(drawing, nodes.filter(|n| n.ascendancy.is_some() && shown(n, now)).map(|n| n.id)),
        Frame::Whole => extent(drawing, nodes.filter(|n| n.ascendancy.is_none()).map(|n| n.id)),
        Frame::Planned => {
            let (added, _) = now.planned();
            let added: HashSet<u32> = added.into_iter().collect();
            extent(
                drawing,
                nodes
                    .filter(|n| n.ascendancy.is_none() && n.kind != NodeKind::Class && added.contains(&n.id))
                    .map(|n| n.id),
            )
        }
    }?;
    Some(Place::fit(ext.0, ext.1, w, h))
}

/// The least zoom: the whole tree in the view, with room.
fn min_zoom(drawing: &Drawing, now: &Now, w: f32, h: f32) -> f32 {
    frame(drawing, now, Frame::Whole, w, h).map_or(0.01, |p| p.zoom * 0.7)
}

/// "+4.1%" in green, "−2.0%" in red, a dash when it doesn't change.
fn change(before: Option<f64>, after: Option<f64>) -> (String, u32) {
    match (before, after) {
        (Some(b), Some(a)) if b > 0. => {
            let v = (a / b - 1.) * 100.;
            // No change: said so, not left blank.
            if v.abs() < 0.05 {
                ("0%".into(), theme::faint())
            } else {
                (format!("{v:+.1}%"), if v > 0. { theme::good() } else { theme::danger() })
            }
        }
        _ => ("—".into(), theme::faint()),
    }
}

fn roman(set: u8) -> &'static str {
    match set {
        2 => "II",
        3 => "III",
        _ => "I",
    }
}

/// What the canvas draws.
struct Scene {
    drawing: Arc<Drawing>,
    now: Arc<Now>,
    place: Place,
    /// The weapon set in use (its passives count, the others' are faded); 0 for a guide's step, every set's in its
    /// colour.
    set: u8,
    hover: Option<u32>,
    /// The passives the one under the mouse would take (allocate) or give back (refund).
    preview: HashSet<u32>,
    refund: bool,
    found: HashSet<u32>,
    class: Option<String>,
    /// The other classes' start rings drawn too (the Build page's whole tree); the guide's small tree shows only
    /// the player's, the one its legend names.
    other_starts: bool,
    /// PoB's pictures read so far.
    art: Arc<Art>,
}

/// A line's look.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Wire {
    Idle,
    Own,
    /// To a weapon set's passive (the set's number), counted or not.
    Set(u8),
    OtherSet(u8),
    /// Planned, or taken at a guide's step (with a weapon set's points: its number).
    Planned(u8),
    Refunded,
    Take,
    GiveBack,
}

impl Wire {
    fn style(self) -> (u32, f32, f32) {
        // Colour, alpha, width in tree units (with its least on screen).
        match self {
            Wire::Idle => (IDLE_LINE, 1., 9.),
            Wire::Own => (OWN, 1., 14.),
            Wire::Set(m) => (set_color(m), 1., 14.),
            Wire::OtherSet(m) => (set_color(m), 0.35, 12.),
            Wire::Planned(m) => (planned_in(m), 1., 14.),
            Wire::Refunded => (refunded(), 0.8, 12.),
            Wire::Take => (planned(), 0.6, 14.),
            Wire::GiveBack => (refunded(), 0.7, 14.),
        }
    }

    /// Drawn in this order, the plain ones first.
    fn layer(self) -> (u8, u8) {
        match self {
            Wire::Idle => (0, 0),
            Wire::OtherSet(m) => (1, m),
            Wire::Refunded => (2, 0),
            Wire::Own => (3, 0),
            Wire::Set(m) => (4, m),
            Wire::Planned(m) => (5, m),
            Wire::Take => (6, 0),
            Wire::GiveBack => (7, 0),
        }
    }
}

fn wire(scene: &Scene, a: u32, b: u32) -> Wire {
    let (la, lb) = (look(&scene.now, a, scene.set), look(&scene.now, b, scene.set));
    let (pa, pb) = (scene.preview.contains(&a), scene.preview.contains(&b));
    if scene.refund && (pa && (pb || lb.allocated()) || pb && la.allocated()) {
        return Wire::GiveBack;
    }
    if !scene.refund && (pa || pb) && (pa || la.allocated()) && (pb || lb.allocated()) {
        return Wire::Take;
    }
    // A line to a weapon set's passive takes its colour, as Path of Building draws it.
    let set = la.set().max(lb.set());
    match (la, lb) {
        (x, y) if x.allocated() && y.allocated() => {
            if matches!(x, Look::Planned(_)) || matches!(y, Look::Planned(_)) {
                Wire::Planned(set)
            } else if matches!(x, Look::OtherSet(_)) || matches!(y, Look::OtherSet(_)) {
                Wire::OtherSet(set)
            } else if set > 0 {
                Wire::Set(set)
            } else {
                Wire::Own
            }
        }
        (Look::Refunded, y) | (y, Look::Refunded) if y.allocated() || y == Look::Refunded => Wire::Refunded,
        _ => Wire::Idle,
    }
}

/// An arc's points after the first, about [`ARC_STEP`] pixels apart on screen at `zoom` (the last one always): a far
/// zoom needs few. Each point is a dozen of the GPU's vertices, and GPUI keeps its vertex buffer as big as its
/// biggest frame: the whole tree with every point took about 95 MB.
fn on_screen(pts: &[(f32, f32)], zoom: f32) -> impl Iterator<Item = &(f32, f32)> {
    let step = pts.get(1).map_or(1., |p| ((p.0 - pts[0].0).powi(2) + (p.1 - pts[0].1).powi(2)).sqrt() * zoom);
    let stride = ((ARC_STEP / step.max(0.01)) as usize).clamp(1, pts.len().max(2) - 1);
    let last = pts.len() - 1;
    pts.iter().enumerate().skip(1).filter(move |(k, _)| k % stride == 0 || *k == last).map(|(_, p)| p)
}

/// The distance between an arc's points on screen, in pixels: below it, the bend isn't seen.
const ARC_STEP: f32 = 5.;

fn paint(scene: &Scene, b: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    let place = scene.place;
    let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
    let margin = 120. / place.zoom;
    let (x0, y0) = (place.x - w / 2. / place.zoom - margin, place.y - h / 2. / place.zoom - margin);
    let (x1, y1) = (place.x + w / 2. / place.zoom + margin, place.y + h / 2. / place.zoom + margin);
    let drawing = &scene.drawing;
    let now = &scene.now;
    window.with_content_mask(Some(ContentMask { bounds: b }), |window| {
        window.paint_quad(fill(b, rgb(BACKDROP)));
        // Lines, grouped by look, the plain ones first.
        let mut wires: HashMap<Wire, Vec<usize>> = HashMap::new();
        for (i, line) in drawing.lines.iter().enumerate() {
            if line.max.0 < x0 || line.min.0 > x1 || line.max.1 < y0 || line.min.1 > y1 {
                continue;
            }
            let (Some(na), Some(nb)) = (drawing.node(line.a), drawing.node(line.b)) else { continue };
            if !shown(na, now) || !shown(nb, now) {
                continue;
            }
            wires.entry(wire(scene, line.a, line.b)).or_default().push(i);
        }
        let mut order: Vec<Wire> = wires.keys().copied().collect();
        order.sort_by_key(|w| w.layer());
        for kind in order {
            let Some(list) = wires.get(&kind) else { continue };
            let (color, alpha, width) = kind.style();
            let width = (width * place.zoom).clamp(if kind == Wire::Idle { 0.8 } else { 1.4 }, 6.);
            // A path takes at most 65,535 points: a few hundred lines each.
            for chunk in list.chunks(400) {
                let mut path = PathBuilder::stroke(px(width));
                for &i in chunk {
                    let pts = &drawing.lines[i].points;
                    path.move_to(place.screen(&b, pts[0].0, pts[0].1));
                    for p in on_screen(pts, place.zoom) {
                        path.line_to(place.screen(&b, p.0, p.1));
                    }
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, rgba(theme::with_alpha(color, alpha)));
                }
            }
        }
        // Passives: plain ones first, then the others over them.
        let mut later = Vec::new();
        for n in &drawing.data.nodes {
            if n.x < x0 || n.x > x1 || n.y < y0 || n.y > y1 || !shown(n, now) {
                continue;
            }
            let l = look(now, n.id, scene.set);
            let lit = l != Look::Idle
                || scene.preview.contains(&n.id)
                || scene.found.contains(&n.id)
                || scene.hover == Some(n.id);
            if lit {
                later.push(n);
            } else {
                node(scene, n, l, b, window);
            }
        }
        // Far away, a passive is a few pixels wide: the build's own ones get a lit dot on top, so its path reads as a
        // chain of passives, not a few long lines across the tree.
        let far = radius_px(NodeKind::Normal, place.zoom) < 5.;
        for n in later {
            let l = look(now, n.id, scene.set);
            node(scene, n, l, b, window);
            let lit = match l {
                Look::Own(0) | Look::Granted => Some(OWN),
                Look::Own(m) => Some(set_color(m)),
                _ => None,
            };
            if let Some(color) = lit.filter(|_| far && n.kind != NodeKind::Class) {
                let at = place.screen(&b, n.x, n.y);
                let r = if matches!(n.kind, NodeKind::Notable | NodeKind::Keystone) { 4. } else { 3. };
                window.paint_quad(
                    fill(Bounds::new(point(at.x - px(r), at.y - px(r)), size(px(2. * r), px(2. * r))), rgb(color))
                        .corner_radii(px(r))
                        .border_widths(px(1.))
                        .border_color(rgb(BACKDROP)),
                );
            }
        }
        // Names of notables and keystones, close enough to read.
        if radius_px(NodeKind::Notable, place.zoom) >= 9. {
            let font = window.text_style().font();
            let mut drawn = 0;
            for n in &drawing.data.nodes {
                if !matches!(n.kind, NodeKind::Notable | NodeKind::Keystone)
                    || n.x < x0
                    || n.x > x1
                    || n.y < y0
                    || n.y > y1
                    || !shown(n, now)
                    || drawn > 250
                {
                    continue;
                }
                drawn += 1;
                let color = match look(now, n.id, scene.set) {
                    Look::Own(0) | Look::Granted => 0xd9c48f,
                    Look::Own(m) | Look::Planned(m) if m > 0 => lighter(set_color(m)),
                    Look::Planned(_) => 0x86efac,
                    Look::Refunded => 0xfca5a5,
                    _ => 0x7d838e,
                };
                let name: gpui::SharedString = n.name.clone().into();
                let run = TextRun {
                    len: name.len(),
                    font: font.clone(),
                    color: rgb(color).into(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let line = window.text_system().shape_line(name, px(11.), &[run], None);
                let at = place.screen(&b, n.x, n.y);
                let art = !scene.art.is_empty();
                // Under the node's whole frame, on a dark backing: the name never runs into node art or lines.
                let r = if art && pictured(n) {
                    n.frame_size.max(n.size) * art_zoom(n, place.zoom)
                } else {
                    radius_px(n.kind, place.zoom)
                };
                let origin = point(at.x - line.width / 2., at.y + px(r + 3.));
                // A name the canvas's edge would cut ("Dis…") isn't drawn: whole names only.
                if origin.x - px(3.) < b.left()
                    || origin.x + line.width + px(3.) > b.right()
                    || origin.y + px(14.) > b.bottom()
                {
                    continue;
                }
                window.paint_quad(fill(
                    Bounds::new(point(origin.x - px(3.), origin.y), gpui::size(line.width + px(6.), px(14.))),
                    rgba(theme::with_alpha(BACKDROP, 0.82)),
                ));
                let _ = line.paint(origin, px(14.), window, cx);
            }
        }
    });
}

fn node(scene: &Scene, n: &TreeNode, l: Look, b: Bounds<Pixels>, window: &mut Window) {
    let at = scene.place.screen(&b, n.x, n.y);
    if !scene.art.is_empty() && pictured(n) && picture(scene, n, l, at, window) {
        return;
    }
    let r = radius_px(n.kind, scene.place.zoom);
    match l {
        Look::Planned(m) => halo(window, at, r, planned_in(m)),
        Look::Refunded => halo(window, at, r, refunded()),
        _ => {}
    }
    let previewed = scene.preview.contains(&n.id);
    let (fill_color, ring) = match l {
        _ if previewed && scene.refund => (0x3a1717, refunded()),
        _ if previewed => (0x123a25, planned()),
        Look::Own(0) | Look::Granted => (0x3b3220, OWN),
        Look::Own(m) => (toward(set_color(m), 0.2), set_color(m)),
        Look::OtherSet(m) => (IDLE_FILL, toward(set_color(m), 0.45)),
        Look::Planned(0) => (0x123a25, planned()),
        Look::Planned(m) => (toward(set_color(m), 0.2), set_color(m)),
        Look::Refunded => (0x3a1717, refunded()),
        Look::Idle if n.kind == NodeKind::Notable || n.kind == NodeKind::Keystone => (IDLE_FILL, 0x6b6250),
        // Small ones far away: a plain dot.
        Look::Idle if r < 4. => (0x3a3f48, 0x3a3f48),
        Look::Idle => (IDLE_FILL, IDLE_RING),
    };
    let disc = |r: f32| Bounds::new(point(at.x - px(r), at.y - px(r)), size(px(2. * r), px(2. * r)));
    let ring_at = |r: f32, width: f32, color: u32| {
        fill(disc(r), rgba(0)).corner_radii(px(r)).border_widths(px(width)).border_color(rgba(color))
    };
    let border = (r * 0.22).clamp(1., 3.);
    match n.kind {
        NodeKind::Class => {
            let here = scene.class.as_ref().is_some_and(|c| n.classes.contains(c));
            if !here && !scene.other_starts {
                return;
            }
            let color = if here { theme::with_alpha(OWN, 0.7) } else { theme::with_alpha(IDLE_RING, 0.6) };
            window.paint_quad(ring_at(r, 2., color));
            return;
        }
        NodeKind::Socket => window.paint_quad(
            fill(disc(r), rgb(fill_color)).corner_radii(px(r * 0.3)).border_widths(px(border)).border_color(rgb(ring)),
        ),
        _ => {
            window.paint_quad(
                fill(disc(r), rgb(fill_color)).corner_radii(px(r)).border_widths(px(border)).border_color(rgb(ring)),
            );
            if n.kind == NodeKind::Keystone && r > 6. {
                window.paint_quad(ring_at(r * 0.55, 1., theme::with_alpha(ring, 0.6)));
            }
        }
    }
    if scene.found.contains(&n.id) {
        window.paint_quad(ring_at(r + 4., 2., theme::with_alpha(theme::warn(), 1.)));
    }
    if scene.hover == Some(n.id) {
        window.paint_quad(ring_at(r + 3., 1.5, theme::with_alpha(theme::text(), 0.7)));
    }
}

impl MainWindow {
    /// The Passive tree tab: the header's controls (search, whose points passives planned take, what attribute
    /// passives give), and the tree, `width` × `height` pixels.
    pub(crate) fn pob_tree_view(
        &mut self,
        summary: &Summary,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> (Vec<AnyElement>, Div) {
        let search = self.search_input("pob-tree", tr!("Find a passive…"), cx);
        let query = self.query("pob-tree", cx).trim().to_lowercase();
        let set = summary.weapon_set.unwrap_or(1);
        let s = self.state.read(cx);
        let t = &s.pob.tree;
        let build = s.pob.build_name.clone().unwrap_or_default();
        let (weapon_set, attribute) = (t.weapon_set, t.attribute);
        let (drawing, now, error) = (t.drawing.clone(), t.now.clone(), t.error.clone());
        let (hover, tried) = (t.hover, t.tried.clone());
        let art = t.drawing.as_ref().map(|d| s.pob.art.get(&d.data.version)).unwrap_or_default();
        let points = segmented(
            "pob-tree-points",
            vec![
                (
                    tr!("Tree points").into(),
                    !weapon_set,
                    Box::new(cx.listener(|this, _, _, cx| this.state.update(cx, |s, cx| s.pob_tree_points(false, cx)))),
                ),
                (
                    tr!("Weapon set {}", roman(set)).into(),
                    weapon_set,
                    Box::new(cx.listener(|this, _, _, cx| this.state.update(cx, |s, cx| s.pob_tree_points(true, cx)))),
                ),
            ],
        );
        let attr = |a: Attribute, label: String| -> (gpui::SharedString, bool, crate::ui::widgets::OnClick) {
            (
                label.into(),
                attribute == a,
                Box::new(cx.listener(move |this, _, _, cx| this.state.update(cx, |s, cx| s.pob_tree_attribute(a, cx)))),
            )
        };
        let attributes = segmented(
            "pob-tree-attribute",
            vec![
                attr(Attribute::Str, tr!("Str").to_string()),
                attr(Attribute::Dex, tr!("Dex").to_string()),
                attr(Attribute::Int, tr!("Int").to_string()),
            ],
        );
        let controls = vec![div().w(px(190.)).child(search).into_any_element()];
        // Over the tree, top right: whose points passives planned take, what attribute passives give.
        // Each with what it sets, in words: "Planned passives use" and "Attribute passives give".
        let labelled = |label: &str| {
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .px(px(6.))
                .py(px(3.))
                .rounded(px(6.))
                // Solid: the faded nodes under it don't show through.
                .bg(rgb(theme::panel()))
                .border_1()
                .border_color(rgb(theme::border()))
                .child(div().text_size(px(11.)).text_color(rgb(theme::muted())).child(label.to_string()))
        };
        let options = div()
            .id("pob-tree-options")
            .absolute()
            .top(px(8.))
            .right(px(10.))
            .flex()
            .gap(px(8.))
            .child(
                div()
                    .id("pob-tree-points-tip")
                    .tooltip(tip(vec![
                        tr!("The points the passives you plan take: the tree's, or the weapon set's.").into(),
                        tr!("Weapon set passives count only with their weapon set, picked in the bar above.").into(),
                    ]))
                    .child(labelled(tr!("Planned passives use")).child(points)),
            )
            .child(
                div()
                    .id("pob-tree-attribute-tip")
                    .tooltip(tip(vec![
                        tr!("What the attribute passives you plan give (right-click one you have to switch it).")
                            .into(),
                        tr!("It starts on the attribute your build's own attribute passives give most.").into(),
                    ]))
                    .child(labelled(tr!("Attribute passives give")).child(attributes)),
            );
        let options = shield(options, cx);
        let (Some(drawing), Some(now)) = (drawing, now) else {
            let note = match &error {
                Some(e) => text(e.clone(), theme::danger()),
                None => text(tr!("Drawing the passive tree…"), theme::muted()),
            };
            return (controls, div().p(px(12.)).child(note));
        };
        // The points and colours get a strip of their own under the tree: they never cover a node.
        const KEY_H: f32 = 58.;
        let (w, h) = (width.max(320.), height.max(360.) - KEY_H);
        // Placed on the build's own passives, once per build and tree version.
        let key = (build, drawing.data.version.clone());
        let view = &mut self.pages.pob_tree;
        view.size = (w, h);
        if view.place.is_none() || view.placed_for.as_ref() != Some(&key) {
            // Fitted under the options bar at the top (it never covers the build's passives when it opens).
            const BAR: f32 = 40.;
            view.set_place(
                frame(&drawing, &now, Frame::Yours, w, h - BAR)
                    .map(|p| Place { y: p.y - BAR / 2. / p.zoom, ..p })
                    .or_else(|| frame(&drawing, &now, Frame::Whole, w, h)),
            );
            view.placed_for = Some(key);
            view.laid.set(None);
        } else {
            view.set_place(view.place());
        }
        let Some(place) = view.place else {
            return (controls, div().p(px(12.)).child(text(tr!("This tree has no passives to draw."), theme::muted())));
        };
        let found: HashSet<u32> = if query.chars().count() >= 2 {
            drawing
                .data
                .nodes
                .iter()
                .filter(|n| shown(n, &now) && !matches!(n.kind, NodeKind::Class | NodeKind::AscendancyStart))
                .filter(|n| {
                    n.name.to_lowercase().contains(&query) || n.stats.iter().any(|l| l.to_lowercase().contains(&query))
                })
                .map(|n| n.id)
                .collect()
        } else {
            HashSet::new()
        };
        let refund = hover.is_some_and(|id| now.alloc.contains_key(&id));
        let preview: HashSet<u32> = match (hover, &tried) {
            // PoB's own path once it answered (it knows weapon set paths); Pover's until then.
            (Some(id), Some((tid, Ok(t)))) if *tid == id => t.nodes.iter().copied().collect(),
            (Some(id), _) => now.path(id).into_iter().collect(),
            _ => HashSet::new(),
        };
        let scene = Scene {
            drawing: drawing.clone(),
            now: now.clone(),
            place,
            set,
            hover,
            preview,
            refund,
            found: found.clone(),
            class: now.state.class.clone(),
            other_starts: true,
            art: art.clone(),
        };
        let v = &self.pages.pob_tree;
        let (cell, laid, moved) = (v.bounds.clone(), v.laid.clone(), v.moved.clone());
        let scroll = self.pages.pob_scroll.clone();
        let canvas = canvas(
            move |bounds, _, _| {
                cell.set(Some(bounds));
                // Laid out elsewhere in the page (the changes bar showed or went, the toolbar wrapped): the drawing
                // keeps its place. Scrolled with the page, it goes along.
                let here = Bounds { origin: bounds.origin - scroll.offset(), size: bounds.size };
                if let Some(old) = laid.replace(Some(here))
                    && old != here
                {
                    let (c, o) = (here.center(), old.center());
                    let (mx, my) = moved.get();
                    moved.set((mx + f32::from(c.x - o.x), my + f32::from(c.y - o.y)));
                }
                moved.get()
            },
            move |bounds, by, window, cx| {
                let mut scene = scene;
                scene.place = scene.place.moved(by);
                paint(&scene, bounds, window, cx)
            },
        )
        .size_full();

        let tooltip = hover.and_then(|id| {
            let n = drawing.node(id)?;
            let at = (w / 2. + (n.x - place.x) * place.zoom, h / 2. + (n.y - place.y) * place.zoom);
            let r = size_px(n, place.zoom, !art.is_empty());
            Some(self.pob_tree_tip(
                n,
                &now,
                set,
                attribute,
                tried.as_ref().filter(|(t, _)| *t == id).map(|(_, r)| r),
                at,
                r,
                (w, h),
            ))
        });

        let p = &now.state.points;
        // Spent against what a level 100 character gets: the limits are the endgame's, not the build's level's,
        // so they read "max" ("Points 20 (max 123)") rather than "20/123", which looks like a level-35 build had them.
        let max = |n: i64| tr!("max {}", n);
        // Said in words for the main points: the max is a level 100 character's, whatever the build's level.
        let mut tally = format!("{} {} ({})", tr!("Points"), p.used, tr!("max {} at level 100", p.max));
        if p.set_max > 0 || p.set1 > 0 || p.set2 > 0 || p.set3 > 0 {
            // Set III's only when the build has it.
            let sets = if p.set3 > 0 || summary.weapon_sets >= 3 { 3 } else { 2 };
            // Each set named: "I 14 · II 14 (max 24 each)".
            let each: Vec<String> = [p.set1, p.set2, p.set3]
                .iter()
                .take(sets)
                .enumerate()
                .map(|(k, n)| format!("{} {n}", roman(k as u8 + 1)))
                .collect();
            tally.push_str(&format!(
                "  ·  {} {} ({})",
                tr!("Weapon sets"),
                each.join(" · "),
                tr!("max {} each", p.set_max)
            ));
        }
        if p.ascendancy_max > 0 {
            tally.push_str(&format!("  ·  {} {} ({})", tr!("Ascendancy"), p.ascendancy, max(p.ascendancy_max)));
        }
        let over = p.used > p.max || p.ascendancy > p.ascendancy_max;
        let (added, removed) = now.planned();
        let found_note = (!query.is_empty())
            .then(|| if found.is_empty() { tr!("Nothing found").to_string() } else { tr!("{} found", found.len()) });
        let legend = div()
            .flex()
            .flex_wrap()
            .gap(px(10.))
            .text_size(px(11.))
            .text_color(rgb(theme::faint()))
            // Allocated passives show the game's own lit icons (some pink or blue): named here so they don't read as a mark.
            .child(dot_label(OWN, tr!("Allocated (gold path, lit icons)").into()))
            .child(dot_label(set_color(set), tr!("Weapon set {}", roman(set))))
            .child(dot_label(
                planned(),
                if added.is_empty() { tr!("Planned").into() } else { tr!("Planned: {}", added.len()) },
            ))
            .child(dot_label(
                refunded(),
                if removed.is_empty() { tr!("Refunded").into() } else { tr!("Refunded: {}", removed.len()) },
            ));
        // Under the tree: the points used, then what the colours mean.
        let key = div()
            .w_full()
            .h(px(KEY_H))
            .flex()
            .flex_col()
            .justify_center()
            .gap(px(4.))
            .px(px(10.))
            .rounded_b(px(6.))
            .bg(rgb(theme::panel()))
            .border_t_1()
            .border_color(rgb(theme::border()))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(10.))
                    .child(
                        div()
                            .text_size(px(11.))
                            .font_family(theme::FONT_MONO)
                            .text_color(rgb(if over { theme::danger() } else { theme::muted() }))
                            .child(tally),
                    )
                    .children(found_note.map(|n| small(n, theme::warn()))),
            )
            .child(legend);
        let zoom =
            |id: &'static str, glyph: &'static str, hint: String, f: fn(&mut MainWindow, &mut Context<MainWindow>)| {
                div()
                    .id(id)
                    .size(px(26.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(4.))
                    .border_1()
                    .border_color(rgb(theme::border_hi()))
                    .bg(rgb(theme::panel()))
                    .text_size(px(13.))
                    .text_color(rgb(theme::muted()))
                    .cursor_pointer()
                    .hover(|d| d.text_color(rgb(theme::text())))
                    .tooltip(tip(vec![hint.into()]))
                    .on_click(cx.listener(move |this, _, _, cx| f(this, cx)))
                    .child(glyph)
            };
        let buttons = div()
            .id("pob-tree-buttons")
            .absolute()
            .right(px(10.))
            .bottom(px(8.))
            .flex()
            .gap(px(4.))
            .child(zoom("pob-tree-in", "+", tr!("Closer").into(), |this, cx| this.pob_tree_zoom(1.5, cx)))
            .child(zoom("pob-tree-out", "−", tr!("Further").into(), |this, cx| this.pob_tree_zoom(1. / 1.5, cx)))
            .child(zoom("pob-tree-yours", "◎", tr!("Your tree").into(), |this, cx| {
                this.pob_tree_frame(Frame::Yours, cx)
            }))
            .child(zoom("pob-tree-asc", "✦", tr!("Your ascendancy").into(), |this, cx| {
                this.pob_tree_frame(Frame::Ascendancy, cx)
            }))
            .child(zoom("pob-tree-whole", "⤢", tr!("The whole tree").into(), |this, cx| {
                this.pob_tree_frame(Frame::Whole, cx)
            }));
        let buttons = shield(buttons, cx);

        let body = div()
            .id("pob-tree")
            .relative()
            .w_full()
            .h(px(h))
            .overflow_hidden()
            .bg(rgb(BACKDROP))
            .cursor(if self.pages.pob_tree.dragged { gpui::CursorStyle::ClosedHand } else { gpui::CursorStyle::Arrow })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, _, _| {
                    if let Some(place) = this.pages.pob_tree.place() {
                        this.pages.pob_tree.drag = Some((e.position, place));
                        this.pages.pob_tree.dragged = false;
                    }
                }),
            )
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| this.pob_tree_mouse_move(e, cx)))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, e: &MouseUpEvent, _, cx| {
                    let v = &mut this.pages.pob_tree;
                    let dragged = v.dragged;
                    v.drag = None;
                    v.dragged = false;
                    if dragged {
                        cx.notify();
                    } else if let Some(id) = this.pob_tree_hit(e.position, cx) {
                        this.state.update(cx, |s, cx| s.pob_tree_click(id, cx));
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, e: &MouseDownEvent, _, cx| {
                    if let Some(id) = this.pob_tree_hit(e.position, cx) {
                        this.state.update(cx, |s, cx| s.pob_tree_switch(id, cx));
                    }
                }),
            )
            .on_scroll_wheel(cx.listener(|this, e: &ScrollWheelEvent, _, cx| {
                let dy = f32::from(e.delta.pixel_delta(px(18.)).y);
                if dy != 0. {
                    this.pob_tree_zoom_at(e.position, (dy * 0.004).exp(), cx);
                }
                cx.stop_propagation();
            }))
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if !*hovered {
                    this.state.update(cx, |s, cx| s.pob_tree_hover(None, cx));
                }
            }))
            .child(canvas)
            .children(tooltip)
            .child(options)
            .child(buttons);
        (controls, div().child(body).child(key))
    }

    fn pob_tree_mouse_move(&mut self, e: &MouseMoveEvent, cx: &mut Context<Self>) {
        let v = &mut self.pages.pob_tree;
        if let Some((start, place)) = v.drag {
            if e.pressed_button == Some(MouseButton::Left) {
                let (dx, dy) = (f32::from(e.position.x - start.x), f32::from(e.position.y - start.y));
                if v.dragged || dx.abs() + dy.abs() > 4. {
                    v.dragged = true;
                    v.set_place(Some(place.moved((-dx, -dy))));
                    self.state.update(cx, |s, cx| s.pob_tree_hover(None, cx));
                    cx.notify();
                }
                return;
            }
            v.drag = None;
            v.dragged = false;
        }
        let hit = self.pob_tree_hit(e.position, cx);
        self.state.update(cx, |s, cx| s.pob_tree_hover(hit, cx));
    }

    /// The passive drawn under `at` (window coordinates).
    fn pob_tree_hit(&self, at: Point<Pixels>, cx: &App) -> Option<u32> {
        let v = &self.pages.pob_tree;
        let (b, place) = (v.bounds.get()?, v.place()?);
        if !b.contains(&at) {
            return None;
        }
        let s = self.state.read(cx);
        let t = &s.pob.tree;
        let (drawing, now) = (t.drawing.as_ref()?, t.now.as_ref()?);
        let (x, y) = place.tree(&b, at);
        let art = !s.pob.art.get(&drawing.data.version).is_empty();
        let mut best: Option<(f32, u32)> = None;
        for n in &drawing.data.nodes {
            if matches!(n.kind, NodeKind::Class) || !shown(n, now) {
                continue;
            }
            let d = ((n.x - x).powi(2) + (n.y - y).powi(2)).sqrt() * place.zoom;
            if d <= size_px(n, place.zoom, art) + 4. && best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, n.id));
            }
        }
        best.map(|(_, id)| id)
    }

    fn pob_tree_zoom(&mut self, factor: f32, cx: &mut Context<Self>) {
        let Some(place) = self.pages.pob_tree.place() else { return };
        let min = self.pob_tree_min_zoom(cx);
        self.pages.pob_tree.set_place(Some(place.zoomed(factor, (place.x, place.y), min)));
        cx.notify();
    }

    fn pob_tree_zoom_at(&mut self, at: Point<Pixels>, factor: f32, cx: &mut Context<Self>) {
        let v = &self.pages.pob_tree;
        let (Some(b), Some(place)) = (v.bounds.get(), v.place()) else { return };
        let min = self.pob_tree_min_zoom(cx);
        self.pages.pob_tree.set_place(Some(place.zoomed(factor, place.tree(&b, at), min)));
        cx.notify();
    }

    fn pob_tree_min_zoom(&self, cx: &App) -> f32 {
        let t = &self.state.read(cx).pob.tree;
        let (w, h) = self.pages.pob_tree.size;
        match (&t.drawing, &t.now) {
            (Some(d), Some(n)) => min_zoom(d, n, w, h),
            _ => 0.01,
        }
    }

    fn pob_tree_frame(&mut self, which: Frame, cx: &mut Context<Self>) {
        let t = &self.state.read(cx).pob.tree;
        let (w, h) = self.pages.pob_tree.size;
        if let (Some(d), Some(n)) = (&t.drawing, &t.now)
            && let Some(place) = frame(d, n, which, w, h)
        {
            self.pages.pob_tree.set_place(Some(place));
        }
        cx.notify();
    }

    /// The card of the passive under the mouse: what it gives, and what planning or refunding it would change.
    #[allow(clippy::too_many_arguments)]
    fn pob_tree_tip(
        &self,
        n: &TreeNode,
        now: &Now,
        set: u8,
        attribute: Attribute,
        tried: Option<&Result<PassiveTry, String>>,
        at: (f32, f32),
        r: f32,
        view: (f32, f32),
    ) -> Div {
        const WIDTH: f32 = 280.;
        let l = look(now, n.id, set);
        let allocated = now.alloc.contains_key(&n.id);
        let path = now.path(n.id);
        let kind = kind_name(n);
        let status = match l {
            Look::Own(0) => tr!("Allocated").to_string(),
            Look::Own(m) => tr!("Weapon set {} passive", roman(m)),
            Look::OtherSet(m) => tr!("Weapon set {} passive: counts with that set only", roman(m)),
            Look::Planned(_) => tr!("Planned").to_string(),
            Look::Refunded => tr!("Refunded").to_string(),
            Look::Granted => tr!("Allocated by an item").to_string(),
            Look::Idle if path.len() > 1 => tr!("Not allocated · {} points with the way to it", path.len()),
            Look::Idle if path.len() == 1 => tr!("Not allocated · 1 point").to_string(),
            Look::Idle => tr!("Not allocated · not reachable from your tree").to_string(),
        };
        let name_color = name_color(n);
        let (name, stats) = match now.attributes.get(&n.id) {
            Some((name, stats)) if allocated => (name.clone(), stats.clone()),
            _ => (n.name.clone(), n.stats.clone()),
        };
        let mut lines = div().flex().flex_col().gap(px(2.)).px(px(10.)).py(px(6.));
        for line in &stats {
            lines = lines.child(div().text_size(px(12.)).text_color(rgb(0x8fb3ff)).child(line.clone()));
        }
        if n.attribute && !allocated {
            lines = lines.child(small(tr!("Planned, it gives {}", attribute_name(attribute)), theme::faint()));
        }
        if let Some(jewel) = now.sockets.get(&n.id) {
            lines = lines.child(small(jewel.clone(), theme::muted()));
        }
        let gains = match tried {
            None if matches!(n.kind, NodeKind::Class | NodeKind::AscendancyStart) => None,
            None if !allocated && path.is_empty() && l != Look::Granted => None,
            None => Some(div().px(px(10.)).py(px(6.)).child(small(tr!("Calculating…"), theme::warn()))),
            Some(Err(e)) => Some(div().px(px(10.)).py(px(6.)).child(small(e.clone(), theme::danger()))),
            Some(Ok(t))
                if [
                    (t.compare.boss.before.dps(), t.compare.boss.after.dps()),
                    (t.compare.map.before.dps(), t.compare.map.after.dps()),
                    (t.compare.boss.before.get("TotalEHP"), t.compare.boss.after.get("TotalEHP")),
                ]
                .into_iter()
                .all(|(b, a)| change(b, a).0 == "0%") =>
            {
                // Nothing moves: one line, as the changes bar says it, not three "0%" tiles.
                Some(
                    div()
                        .px(px(10.))
                        .py(px(6.))
                        .border_t_1()
                        .border_color(rgb(theme::border()))
                        .child(small(tr!("No change to boss DPS, map DPS or effective HP"), theme::faint())),
                )
            }
            Some(Ok(t)) => {
                let c = &t.compare;
                let cell = |label: String, (v, color): (String, u32), first: bool| {
                    // Padded, its label centred and wrapped: a long one ("Boss damage per use") keeps off the borders.
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .py(px(6.))
                        .px(px(6.))
                        .flex()
                        .flex_col()
                        .items_center()
                        .text_center()
                        .when(!first, |d| d.border_l_1().border_color(rgb(theme::border())))
                        .child(
                            div()
                                .text_size(px(13.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .font_family(theme::FONT_MONO)
                                .text_color(rgb(color))
                                .child(v),
                        )
                        .child(small(label, theme::faint()))
                };
                Some(
                    div()
                        .flex()
                        .border_t_1()
                        .border_color(rgb(theme::border()))
                        .child(cell(
                            crate::ui::build::boss_dps_label().into(),
                            change(c.boss.before.dps(), c.boss.after.dps()),
                            true,
                        ))
                        .child(cell(tr!("Map DPS").into(), change(c.map.before.dps(), c.map.after.dps()), false))
                        .child(cell(
                            tr!("Effective HP").into(),
                            change(c.boss.before.get("TotalEHP"), c.boss.after.get("TotalEHP")),
                            false,
                        )),
                )
            }
        };
        let hint = match () {
            _ if matches!(n.kind, NodeKind::Class | NodeKind::AscendancyStart) => None,
            _ if l == Look::Granted => Some(tr!("An item gives it: the numbers are without it").to_string()),
            _ if allocated && n.attribute => {
                Some(tr!("Click to refund it · right-click to switch its attribute").to_string())
            }
            _ if allocated && path.len() > 1 => {
                Some(tr!("Click to refund it with the {} passives it connects", path.len() - 1))
            }
            _ if allocated => Some(tr!("Click to refund it").to_string()),
            _ if path.is_empty() => None,
            _ if path.len() == 2 => Some(tr!("Click to plan it with the passive on the way").to_string()),
            _ if path.len() > 2 => Some(tr!("Click to plan it with the {} passives on the way", path.len() - 1)),
            _ => Some(tr!("Click to plan it").to_string()),
        };
        // Beside the passive, on the side with room, kept inside the view.
        let left = if at.0 + r + 14. + WIDTH < view.0 { at.0 + r + 14. } else { (at.0 - r - 14. - WIDTH).max(4.) };
        let top = (at.1 - 30.).clamp(4., (view.1 - 190.).max(4.));
        div()
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(WIDTH))
            .rounded(px(6.))
            .border_1()
            .border_color(rgb(theme::border_hi()))
            .bg(rgb(theme::panel()))
            .shadow_lg()
            .flex()
            .flex_col()
            .child(
                div()
                    .px(px(10.))
                    .py(px(6.))
                    .border_b_1()
                    .border_color(rgb(theme::border()))
                    .bg(rgba(theme::with_alpha(0xc8a75a, 0.1)))
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(name_color))
                            .child(name),
                    )
                    .child(small(format!("{kind} · {status}"), theme::muted())),
            )
            .child(lines)
            .children(gains)
            .children(hint.map(|h| {
                div()
                    .px(px(10.))
                    .py(px(5.))
                    .border_t_1()
                    .border_color(rgb(theme::border()))
                    .child(small(h, theme::faint()))
            }))
    }
}

/// What kind of passive it is, as its card says.
fn kind_name(n: &TreeNode) -> &'static str {
    match n.kind {
        _ if n.attribute => tr!("Attribute passive"),
        NodeKind::Notable => tr!("Notable"),
        NodeKind::Keystone => tr!("Keystone"),
        NodeKind::Socket => tr!("Jewel socket"),
        NodeKind::Class => tr!("Class start"),
        NodeKind::AscendancyStart => tr!("Ascendancy start"),
        NodeKind::Normal => tr!("Passive"),
    }
}

fn name_color(n: &TreeNode) -> u32 {
    match n.kind {
        NodeKind::Keystone => 0xe8b04a,
        NodeKind::Notable => 0xe8cf8a,
        _ => theme::text(),
    }
}

/// A guide step's passive tree on the Guide page, drawn as the Build page draws a tree but only to look at: the
/// step's passives in green over the earlier steps' in gold, those it gives back in red. Drag to move, the wheel to
/// zoom; the passive under the mouse shows what it gives.
#[derive(Default)]
pub(crate) struct StillView {
    place: Option<Place>,
    /// The guide, step and tree version the view was placed for: another is placed again.
    placed_for: Option<String>,
    drag: Option<(Point<Pixels>, Place)>,
    dragged: bool,
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    size: (f32, f32),
    hover: Option<u32>,
    /// A passive picked under the tree: ringed, the view on it.
    picked: Option<u32>,
    /// What is drawn (for the mouse): the drawing, the passives, whether PoB's pictures are in.
    shown: Option<(Arc<Drawing>, Arc<Now>, bool)>,
}

impl StillView {
    /// The passive drawn under `at` (window coordinates).
    fn hit(&self, at: Point<Pixels>) -> Option<u32> {
        let (b, place) = (self.bounds.get()?, self.place?);
        if !b.contains(&at) {
            return None;
        }
        let (drawing, now, art) = self.shown.as_ref()?;
        let (x, y) = place.tree(&b, at);
        let mut best: Option<(f32, u32)> = None;
        for n in &drawing.data.nodes {
            if matches!(n.kind, NodeKind::Class) || !shown(n, now) {
                continue;
            }
            let d = ((n.x - x).powi(2) + (n.y - y).powi(2)).sqrt() * place.zoom;
            if d <= size_px(n, place.zoom, *art) + 4. && best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, n.id));
            }
        }
        best.map(|(_, id)| id)
    }

    /// `factor` times closer, round the point `at` (the middle without one).
    fn zoom(&mut self, factor: f32, at: Option<Point<Pixels>>) {
        let (Some(place), Some((drawing, now, _))) = (self.place, self.shown.as_ref()) else { return };
        let (w, h) = self.size;
        let min = min_zoom(drawing, now, w, h);
        let round = match (at, self.bounds.get()) {
            (Some(at), Some(b)) => place.tree(&b, at),
            _ => (place.x, place.y),
        };
        self.place = Some(place.zoomed(factor, round, min));
    }

    fn show(&mut self, which: Frame) {
        let Some((drawing, now, _)) = self.shown.as_ref() else { return };
        let (w, h) = self.size;
        if let Some(place) = frame(drawing, now, which, w, h) {
            self.place = Some(place);
        }
    }

    /// A passive picked under the tree: the view goes to it, close enough to read its name.
    pub(crate) fn pick(&mut self, id: u32) {
        let Some((drawing, _, _)) = self.shown.as_ref() else { return };
        let (Some(n), Some(place)) = (drawing.node(id), self.place) else { return };
        self.picked = Some(id);
        self.place = Some(Place { x: n.x, y: n.y, zoom: place.zoom.clamp(0.3, MAX_ZOOM) });
    }
}

/// The card of a passive of a guide's step: what it gives, and whether the step takes it.
fn still_tip(n: &TreeNode, now: &Now, at: (f32, f32), r: f32, view: (f32, f32)) -> Div {
    const WIDTH: f32 = 250.;
    let l = look(now, n.id, 0);
    let (status, color) = match l {
        Look::Planned(_) => (tr!("Taken at this step"), planned()),
        Look::Own(_) | Look::OtherSet(_) | Look::Granted => (tr!("Taken at an earlier step"), OWN),
        Look::Refunded => (tr!("Refunded at this step"), refunded()),
        Look::Idle => (tr!("Not taken"), theme::faint()),
    };
    // Taken with a weapon set's points: which set, in its colour.
    let set = (l.set() > 0).then(|| small(tr!("Weapon set {} passive", roman(l.set())), set_color(l.set())));
    let mut lines = div().flex().flex_col().gap(px(2.)).px(px(10.)).py(px(6.));
    for line in &n.stats {
        lines = lines.child(div().text_size(px(12.)).text_color(rgb(0x8fb3ff)).child(line.clone()));
    }
    let left = if at.0 + r + 12. + WIDTH < view.0 { at.0 + r + 12. } else { (at.0 - r - 12. - WIDTH).max(4.) };
    let top = (at.1 - 30.).clamp(4., (view.1 - 150.).max(4.));
    div()
        .absolute()
        .left(px(left))
        .top(px(top))
        .w(px(WIDTH))
        .rounded(px(6.))
        .border_1()
        .border_color(rgb(theme::border_hi()))
        .bg(rgb(theme::panel()))
        .shadow_lg()
        .flex()
        .flex_col()
        .child(
            div()
                .px(px(10.))
                .py(px(6.))
                .border_b_1()
                .border_color(rgb(theme::border()))
                .bg(rgba(theme::with_alpha(0xc8a75a, 0.1)))
                .child(
                    div()
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(name_color(n)))
                        .child(n.name.clone()),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_x(px(6.))
                        .child(small(kind_name(n), theme::muted()))
                        .child(small(status, color))
                        .children(set),
                ),
        )
        .when(!n.stats.is_empty(), |d| d.child(lines))
}

impl MainWindow {
    /// A guide step's passive tree, `w` × `h` pixels (`key` names the guide, step and tree: the view is placed again
    /// for another), with buttons to zoom and to look at the step's new passives, the ascendancy or the whole tree.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn guide_tree_canvas(
        &mut self,
        key: String,
        drawing: Arc<Drawing>,
        now: Arc<Now>,
        art: Arc<Art>,
        w: f32,
        h: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        // The buttons sit on a strip under the drawing (over it they hid passives): the drawing gives up its height.
        const STRIP: f32 = 34.;
        let h = (h - STRIP).max(80.);
        let v = &mut self.pages.guide.tree;
        v.size = (w, h);
        v.shown = Some((drawing.clone(), now.clone(), !art.is_empty()));
        if v.place.is_none() || v.placed_for.as_deref() != Some(key.as_str()) {
            // The step's passives with the tree round them: an early step's few aren't drawn up close.
            v.place = frame(&drawing, &now, Frame::Yours, w, h)
                .map(|p| Place { zoom: p.zoom.min(w.min(h) / 1300.), ..p })
                .or_else(|| frame(&drawing, &now, Frame::Whole, w, h));
            v.placed_for = Some(key);
            v.hover = None;
            v.picked = None;
            v.drag = None;
            v.dragged = false;
        }
        let Some(place) = v.place else {
            return div().p(px(12.)).child(text(tr!("This tree has no passives to draw."), theme::muted()));
        };
        let (hover, dragged) = (v.hover, v.dragged);
        let scene = Scene {
            drawing: drawing.clone(),
            now: now.clone(),
            place,
            // Every weapon set's passives, each in its colour.
            set: 0,
            hover,
            preview: HashSet::new(),
            refund: false,
            found: v.picked.into_iter().collect(),
            class: now.state.class.clone(),
            other_starts: false,
            art: art.clone(),
        };
        let cell = v.bounds.clone();
        let canvas = canvas(
            move |bounds, _, _| cell.set(Some(bounds)),
            move |bounds, _, window, cx| paint(&scene, bounds, window, cx),
        )
        .size_full();
        let tooltip = hover.and_then(|id| {
            let n = drawing.node(id)?;
            let at = (w / 2. + (n.x - place.x) * place.zoom, h / 2. + (n.y - place.y) * place.zoom);
            Some(still_tip(n, &now, at, size_px(n, place.zoom, !art.is_empty()), (w, h)))
        });
        let button = |id: &'static str, glyph: &'static str, hint: String, f: fn(&mut StillView)| {
            div()
                .id(id)
                .size(px(24.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(4.))
                .border_1()
                .border_color(rgb(theme::border_hi()))
                .bg(rgb(theme::panel()))
                .text_size(px(12.))
                .text_color(rgb(theme::muted()))
                .cursor_pointer()
                .hover(|d| d.text_color(rgb(theme::text())))
                .tooltip(tip(vec![hint.into()]))
                .on_click(cx.listener(move |this, _, _, cx| {
                    f(&mut this.pages.guide.tree);
                    cx.notify();
                }))
                .child(glyph)
        };
        let buttons = div()
            .id("guide-tree-buttons")
            .h(px(STRIP))
            .flex()
            .items_center()
            .justify_end()
            .gap(px(4.))
            .child(button("guide-tree-in", "+", tr!("Closer").into(), |v| v.zoom(1.5, None)))
            .child(button("guide-tree-out", "−", tr!("Further").into(), |v| v.zoom(1. / 1.5, None)))
            .child(button("guide-tree-new", "◎", tr!("This step's passives").into(), |v| v.show(Frame::Planned)))
            .child(button("guide-tree-asc", "✦", tr!("The ascendancy").into(), |v| v.show(Frame::Ascendancy)))
            .child(button("guide-tree-all", "⤢", tr!("The whole tree").into(), |v| v.show(Frame::Whole)))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_move(cx.listener(|this, _: &MouseMoveEvent, _, cx| {
                cx.stop_propagation();
                if this.pages.guide.tree.hover.take().is_some() {
                    cx.notify();
                }
            }));
        // Its own width: a share of a column sized by its content can come out as nothing.
        let body = div()
            .id("guide-tree")
            .relative()
            .w(px(w))
            .h(px(h))
            .overflow_hidden()
            .rounded(px(5.))
            .bg(rgb(BACKDROP))
            .cursor(if dragged { gpui::CursorStyle::ClosedHand } else { gpui::CursorStyle::Arrow })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, _, _| {
                    let v = &mut this.pages.guide.tree;
                    if let Some(place) = v.place {
                        v.drag = Some((e.position, place));
                        v.dragged = false;
                    }
                }),
            )
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                let v = &mut this.pages.guide.tree;
                if let Some((start, place)) = v.drag {
                    if e.pressed_button == Some(MouseButton::Left) {
                        let (dx, dy) = (f32::from(e.position.x - start.x), f32::from(e.position.y - start.y));
                        if v.dragged || dx.abs() + dy.abs() > 4. {
                            v.dragged = true;
                            v.place = Some(place.moved((-dx, -dy)));
                            v.hover = None;
                            cx.notify();
                        }
                        return;
                    }
                    v.drag = None;
                    v.dragged = false;
                }
                let hit = v.hit(e.position);
                if hit != v.hover {
                    v.hover = hit;
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    let v = &mut this.pages.guide.tree;
                    v.drag = None;
                    if std::mem::take(&mut v.dragged) {
                        cx.notify();
                    }
                }),
            )
            .on_scroll_wheel(cx.listener(|this, e: &ScrollWheelEvent, _, cx| {
                let dy = f32::from(e.delta.pixel_delta(px(18.)).y);
                if dy != 0. {
                    this.pages.guide.tree.zoom((dy * 0.004).exp(), Some(e.position));
                    cx.notify();
                }
                cx.stop_propagation();
            }))
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if !*hovered && this.pages.guide.tree.hover.take().is_some() {
                    cx.notify();
                }
            }))
            .child(canvas)
            .children(tooltip);
        div().w(px(w)).flex().flex_col().child(body).child(buttons)
    }
}

pub(crate) fn dot_label(color: u32, label: String) -> Div {
    div().flex().items_center().gap(px(5.)).child(div().size(px(9.)).rounded_full().bg(rgb(color))).child(label)
}

/// Controls over the tree: the mouse on them doesn't reach the tree (no drag, no click on a passive under them).
fn shield(d: gpui::Stateful<Div>, cx: &mut Context<MainWindow>) -> gpui::Stateful<Div> {
    d.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .on_mouse_move(cx.listener(|this, _: &MouseMoveEvent, _, cx| {
            cx.stop_propagation();
            this.state.update(cx, |s, cx| s.pob_tree_hover(None, cx));
        }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_arc_keeps_the_points_the_screen_shows() {
        // 49 points a unit apart.
        let pts: Vec<(f32, f32)> = (0..49).map(|i| (i as f32, 0.)).collect();
        // Close: every point.
        assert_eq!(on_screen(&pts, 10.).count(), 48);
        // Far: 5 units to a stride of 5 pixels at zoom 1, the last point kept.
        let far: Vec<_> = on_screen(&pts, 1.).collect();
        assert_eq!(far.first(), Some(&&(5., 0.)));
        assert_eq!(far.last(), Some(&&(48., 0.)));
        assert_eq!(far.len(), 10);
        // The whole tree on screen: the ends only.
        assert_eq!(on_screen(&pts, 0.01).collect::<Vec<_>>(), vec![&(48., 0.)]);
        // A straight line: its end.
        assert_eq!(on_screen(&[(0., 0.), (100., 0.)], 0.01).count(), 1);
    }
}

impl StillView {
    /// A guide step's view, placed for `key` before its canvas draws: the passives taken so far (outside the
    /// ascendancy) with room at the sides for their names, and under them for the names and the zoom buttons.
    pub(crate) fn place_for_step(&mut self, key: &str, drawing: &Drawing, now: &Now, w: f32, h: f32) {
        if self.place.is_some() && self.placed_for.as_deref() == Some(key) {
            return;
        }
        // Pixels kept clear: a notable's name is centred under it (half of a long one at the sides), and the
        // buttons sit in the bottom right corner.
        const SIDE: f32 = 80.;
        const TOP: f32 = 28.;
        const BOTTOM: f32 = 64.;
        let ids = drawing
            .data
            .nodes
            .iter()
            .filter(|n| n.ascendancy.is_none() && n.kind != NodeKind::Class && now.alloc.contains_key(&n.id))
            .map(|n| n.id);
        self.place = extent(drawing, ids)
            .map(|(min, max)| {
                let (iw, ih) = ((w - 2. * SIDE).max(80.), (h - TOP - BOTTOM).max(80.));
                let (bw, bh) = ((max.0 - min.0).max(400.), (max.1 - min.1).max(400.));
                // An early step's few passives aren't drawn up close: the tree round them shows where they lead.
                let zoom = (iw / bw).min(ih / bh).min(MAX_ZOOM).min(w.min(h) / 1100.);
                // The box's middle sits in the middle of the room left, a little above the view's.
                Place { x: (min.0 + max.0) / 2., y: (min.1 + max.1) / 2. + (BOTTOM - TOP) / 2. / zoom, zoom }
            })
            .or_else(|| frame(drawing, now, Frame::Whole, w, h));
        self.placed_for = Some(key.to_string());
        self.hover = None;
        self.picked = None;
        self.drag = None;
        self.dragged = false;
    }
}
