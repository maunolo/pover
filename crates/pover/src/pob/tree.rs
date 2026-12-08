//! The Build page's Passive tree tab: PoB's passive tree, drawn by Pover, with passives planned or refunded and what
//! the one under the mouse would change. Like the gem changes, the passive changes are a list sent whole to the
//! worker every time, and they are kept only as a build code or as a new tree in the build's file.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use gpui::Context;
use pover_core::pob::{Attribute, NodeKind, PassiveEdit, PassiveTry, Request, TreeData, TreeNode, TreeState};
use pover_core::tr;

use crate::state::Pover;

/// How long the mouse rests on a passive before PoB is asked what it would change.
const HOVER_WAIT: Duration = Duration::from_millis(120);

/// A passive change in, and how the changes bar names it.
#[derive(Debug, Clone, PartialEq)]
pub struct Edit {
    pub edit: PassiveEdit,
    pub label: String,
}

/// The tree's drawing with its passives found by id, and each line as points in tree space.
pub struct Drawing {
    pub data: TreeData,
    pub index: HashMap<u32, usize>,
    pub lines: Vec<Line>,
}

/// A line between two passives: the points it goes through (an arc, sampled), and the box it fits in.
pub struct Line {
    pub a: u32,
    pub b: u32,
    pub points: Vec<(f32, f32)>,
    pub min: (f32, f32),
    pub max: (f32, f32),
}

/// The points of a line between `a` and `b`: an arc of radius `r` bending to the side of `side` (as PoB draws them:
/// the shorter way round), or straight when there is no such arc.
fn line_points(a: (f32, f32), b: (f32, f32), r: Option<f32>, side: f32) -> Vec<(f32, f32)> {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let dist = (dx * dx + dy * dy).sqrt();
    let Some(r) = r.filter(|r| *r > 0. && dist > 0. && dist < 2. * r) else { return vec![a, b] };
    let perp = (r * r - dist * dist / 4.).sqrt() * side;
    let (cx, cy) = (a.0 + dx / 2. + perp * (dy / dist), a.1 + dy / 2. - perp * (dx / dist));
    let start = (a.1 - cy).atan2(a.0 - cx);
    let mut sweep = (b.1 - cy).atan2(b.0 - cx) - start;
    while sweep > std::f32::consts::PI {
        sweep -= std::f32::consts::TAU;
    }
    while sweep < -std::f32::consts::PI {
        sweep += std::f32::consts::TAU;
    }
    let steps = ((sweep.abs() / (std::f32::consts::PI / 36.)).ceil() as usize).clamp(2, 48);
    (0..=steps)
        .map(|i| {
            let t = start + sweep * i as f32 / steps as f32;
            (cx + r * t.cos(), cy + r * t.sin())
        })
        .collect()
}

impl Drawing {
    pub fn new(data: TreeData) -> Self {
        let index: HashMap<u32, usize> = data.nodes.iter().enumerate().map(|(i, n)| (n.id, i)).collect();
        let at = |id: u32| index.get(&id).map(|&i| (data.nodes[i].x, data.nodes[i].y));
        let lines = data
            .edges
            .iter()
            .filter_map(|&(a, b, orbit)| {
                let (pa, pb) = (at(a)?, at(b)?);
                let radius =
                    usize::try_from(orbit.unsigned_abs()).ok().filter(|o| *o > 0).and_then(|o| data.radii.get(o));
                let points = line_points(pa, pb, radius.copied(), if orbit > 0 { 1. } else { -1. });
                let min = points.iter().fold((f32::MAX, f32::MAX), |m, p| (m.0.min(p.0), m.1.min(p.1)));
                let max = points.iter().fold((f32::MIN, f32::MIN), |m, p| (m.0.max(p.0), m.1.max(p.1)));
                Some(Line { a, b, points, min, max })
            })
            .collect();
        Drawing { data, index, lines }
    }

    pub fn node(&self, id: u32) -> Option<&TreeNode> {
        self.index.get(&id).map(|&i| &self.data.nodes[i])
    }
}

/// The tree now, as the drawing needs it.
#[derive(Default)]
pub struct Now {
    pub state: TreeState,
    /// The passives allocated and the points each takes (0: the tree's, 1 or 2: a weapon set's).
    pub alloc: HashMap<u32, u8>,
    /// The build's own, while passives are changed in Pover.
    pub own: Option<HashMap<u32, u8>>,
    /// The way to each passive that can be allocated: the next passive on it (0: it touches the tree).
    pub next: HashMap<u32, u32>,
    /// The passives only an allocated one connects.
    pub depends: HashMap<u32, Vec<u32>>,
    /// Attribute passives' attribute: name and what it gives.
    pub attributes: HashMap<u32, (String, Vec<String>)>,
    pub sockets: HashMap<u32, String>,
}

impl Now {
    pub fn new(state: TreeState) -> Self {
        Now {
            alloc: state.alloc.iter().copied().collect(),
            own: state.own.as_ref().map(|o| o.iter().copied().collect()),
            next: state.paths.iter().copied().collect(),
            depends: state.depends.iter().filter_map(|d| Some((*d.first()?, d[1..].to_vec()))).collect(),
            attributes: state.attributes.iter().map(|(id, name, stats)| (*id, (name.clone(), stats.clone()))).collect(),
            sockets: state.sockets.iter().cloned().collect(),
            state,
        }
    }

    /// The passives allocating `id` takes (it and the way to it), or, allocated, those refunding it gives back.
    pub fn path(&self, id: u32) -> Vec<u32> {
        if self.alloc.contains_key(&id) {
            let mut out = vec![id];
            out.extend(self.depends.get(&id).into_iter().flatten().copied());
            return out;
        }
        let mut out = Vec::new();
        let mut at = id;
        while at != 0 && self.next.contains_key(&at) && !out.contains(&at) {
            out.push(at);
            at = self.next[&at];
        }
        out
    }

    /// The build's own points of a passive: none when it isn't allocated in the build.
    pub fn own_mode(&self, id: u32) -> Option<u8> {
        match &self.own {
            Some(own) => own.get(&id).copied(),
            None => self.alloc.get(&id).copied(),
        }
    }

    /// Passives Pover's changes allocate, and the build's own they refund.
    pub fn planned(&self) -> (Vec<u32>, Vec<u32>) {
        let Some(own) = &self.own else { return (Vec::new(), Vec::new()) };
        let added = self.alloc.keys().filter(|id| !own.contains_key(id)).copied().collect();
        let removed = own.keys().filter(|id| !self.alloc.contains_key(id)).copied().collect();
        (added, removed)
    }
}

#[derive(Default)]
pub struct Tree {
    /// The Passive tree tab is shown: the tree is asked for again after every calculation.
    pub open: bool,
    /// The drawing of the tree version shown, kept for the next build of the same version.
    pub drawing: Option<Arc<Drawing>>,
    pub now: Option<Arc<Now>>,
    pub error: Option<String>,
    loading: bool,
    /// The passive changes in, in order.
    pub edits: Vec<Edit>,
    /// Passives planned take the weapon set's points (the toolbar's weapon set), not the tree's.
    pub weapon_set: bool,
    /// What attribute passives planned give.
    pub attribute: Attribute,
    /// The passive under the mouse, and PoB's numbers for it.
    pub hover: Option<u32>,
    pub tried: Option<(u32, Result<PassiveTry, String>)>,
    /// Debug demo: what to do once the tree is in ("plan": plan a notable, "hover": point at one).
    #[cfg(debug_assertions)]
    pub demo: Option<&'static str>,
}

impl Tree {
    /// The points passives planned take: 0 for the tree's, else the weapon set's.
    pub fn mode(&self, weapon_set: Option<u8>) -> u8 {
        if self.weapon_set { weapon_set.unwrap_or(1) } else { 0 }
    }
}

/// An attribute's name, as the game words it.
pub fn attribute_name(a: Attribute) -> String {
    match a {
        Attribute::Str => tr!("Strength"),
        Attribute::Dex => tr!("Dexterity"),
        Attribute::Int => tr!("Intelligence"),
    }
    .to_string()
}

/// A passive's name for the changes bar: small passives by what they give.
fn passive_name(node: Option<&TreeNode>) -> String {
    match node {
        Some(n) if n.attribute => tr!("an attribute passive").to_string(),
        Some(n) if n.kind == NodeKind::Normal && n.stats.len() == 1 => n.stats[0].clone(),
        Some(n) => n.name.clone(),
        None => tr!("a passive").to_string(),
    }
}

impl Pover {
    /// The Passive tree tab opened or left.
    pub fn pob_tree_open(&mut self, open: bool, cx: &mut Context<Self>) {
        self.pob.tree.open = open;
        if !open {
            self.pob.tree.hover = None;
            self.pob.tree.tried = None;
        } else if self.pob.tree.now.is_none() && !self.pob.tree.loading {
            self.pob_tree_refresh(cx);
        }
    }

    /// Asks PoB for the tree now (and its drawing, for a tree version not drawn yet).
    pub(crate) fn pob_tree_refresh(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.pob.client.clone() else { return };
        if self.pob.summary.is_none() {
            return;
        }
        let generation = self.pob.generation;
        let drawn = self.pob.tree.drawing.as_ref().map(|d| d.data.version.clone());
        self.pob.tree.loading = true;
        cx.spawn(async move |this, cx| {
            let state = client.get::<TreeState>(Request::TreeState).await;
            let drawing = match &state {
                Ok(s) if drawn.as_ref() != Some(&s.version) => {
                    Some(client.get::<TreeData>(Request::Tree).await.map(|d| Arc::new(Drawing::new(d))))
                }
                _ => None,
            };
            let _ = this.update(cx, |s, cx| {
                if s.pob.generation != generation {
                    return;
                }
                let t = &mut s.pob.tree;
                t.loading = false;
                match (state, drawing) {
                    (Err(e), _) | (_, Some(Err(e))) => t.error = Some(e),
                    (Ok(state), drawing) => {
                        if let Some(Ok(d)) = drawing {
                            t.drawing = Some(d);
                        }
                        t.now = Some(Arc::new(Now::new(state)));
                        t.error = None;
                    }
                }
                #[cfg(debug_assertions)]
                s.pob_tree_demo(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// The mouse is on a passive (or none): after a moment, PoB is asked what planning or refunding it changes.
    pub fn pob_tree_hover(&mut self, node: Option<u32>, cx: &mut Context<Self>) {
        let t = &mut self.pob.tree;
        if t.hover == node {
            return;
        }
        t.hover = node;
        if t.tried.as_ref().is_some_and(|(id, _)| Some(*id) != node) {
            t.tried = None;
        }
        // The card and the way to the passive show at once; what they change, once PoB answers.
        cx.notify();
        let Some(id) = node else { return };
        let Some(client) = self.pob.client.clone() else { return };
        let generation = self.pob.generation;
        let mode = t.mode(self.pob.summary.as_ref().and_then(|s| s.weapon_set));
        let attribute = t.attribute;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(HOVER_WAIT).await;
            let still = this.update(cx, |s, _| s.pob.tree.hover == Some(id) && s.pob.generation == generation);
            if !still.unwrap_or(false) {
                return;
            }
            let answer = client.get::<PassiveTry>(Request::TryPassive { node: id, mode, attribute }).await;
            let _ = this.update(cx, |s, cx| {
                if s.pob.generation != generation || s.pob.tree.hover != Some(id) {
                    return;
                }
                s.pob.tree.tried = Some((id, answer));
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// A click on a passive: planned with the way to it, or, allocated, refunded with those only it connects.
    pub fn pob_tree_click(&mut self, id: u32, cx: &mut Context<Self>) {
        let (Some(drawing), Some(now)) = (self.pob.tree.drawing.clone(), self.pob.tree.now.clone()) else { return };
        let Some(node) = drawing.node(id) else { return };
        if matches!(node.kind, NodeKind::Class | NodeKind::AscendancyStart) {
            return;
        }
        let name = passive_name(Some(node));
        let edit = if now.alloc.contains_key(&id) {
            let n = now.path(id).len();
            let label = if n > 1 { tr!("{} refunded ({} passives)", name, n) } else { tr!("{} refunded", name) };
            Edit { edit: PassiveEdit::Refund { node: id }, label }
        } else {
            if !now.next.contains_key(&id) {
                self.pob.tree.tried = Some((id, Err(tr!("This passive can't be reached from your tree").to_string())));
                cx.notify();
                return;
            }
            let t = &self.pob.tree;
            let mode = t.mode(self.pob.summary.as_ref().and_then(|s| s.weapon_set));
            let n = now.path(id).len();
            let label = if n > 1 { tr!("{} planned ({} passives)", name, n) } else { tr!("{} planned", name) };
            Edit { edit: PassiveEdit::Alloc { node: id, mode, attribute: t.attribute }, label }
        };
        self.pob_tree_edit(edit, cx);
    }

    /// A right click on an allocated attribute passive: its attribute switched to the next one.
    pub fn pob_tree_switch(&mut self, id: u32, cx: &mut Context<Self>) {
        let Some(now) = self.pob.tree.now.clone() else { return };
        if !now.alloc.contains_key(&id) {
            return;
        }
        let Some(drawing) = self.pob.tree.drawing.clone() else { return };
        if !drawing.node(id).is_some_and(|n| n.attribute) {
            return;
        }
        let current = now.attributes.get(&id).map(|(name, _)| name.as_str());
        let next = match current {
            Some("Strength") => Attribute::Dex,
            Some("Dexterity") => Attribute::Int,
            _ => Attribute::Str,
        };
        let label = tr!("Attribute passive switched to {}", attribute_name(next));
        self.pob_tree_edit(Edit { edit: PassiveEdit::Attribute { node: id, attribute: next }, label }, cx);
    }

    fn pob_tree_edit(&mut self, edit: Edit, cx: &mut Context<Self>) {
        let mut edits = self.pob.tree.edits.clone();
        edits.push(edit);
        self.pob.changes.push(super::changes::Change::Passive);
        self.pob_tree_send(edits, cx);
    }

    /// The build calculated with these passive changes. When PoB can't make one, the changes before stay.
    pub(crate) fn pob_tree_send(&mut self, edits: Vec<Edit>, cx: &mut Context<Self>) {
        let Some(client) = self.pob.client.clone() else { return };
        if self.pob.summary.is_none() || self.pob.busy {
            self.pob_fix_changes();
            return;
        }
        let before = std::mem::replace(&mut self.pob.tree.edits, edits.clone());
        self.pob.tree.tried = None;
        self.pob.generation += 1;
        let generation = self.pob.generation;
        self.pob.busy = true;
        // The item compared was calculated against the old tree: compare it again.
        let item = self.pob.compare.is_some().then(|| self.pob.compare_item.clone()).flatten();
        let list = |e: &[Edit]| e.iter().map(|x| x.edit.clone()).collect::<Vec<_>>();
        let (now, then) = (list(&edits), list(&before));
        cx.spawn(async move |this, cx| {
            let (answer, failed) = match client.get(Request::Passives { edits: now }).await {
                Ok(summary) => (Ok(summary), None),
                // PoB is back to the tree's own passives: the changes before go in again.
                Err(e) => (client.get(Request::Passives { edits: then }).await, Some(e)),
            };
            let _ = this.update(cx, |s, cx| {
                if failed.is_some() && generation == s.pob.generation {
                    s.pob.tree.edits = before;
                }
                s.pob_fix_changes();
                s.pob_answer(generation, answer, cx);
                if let Some(e) = failed {
                    s.pob.error = Some(e);
                }
                if let Some(text) = item {
                    s.pob_compare_text(text, cx);
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// A new calculation: the tree is asked for again (when shown), and what the passive under the mouse changes.
    pub(crate) fn pob_tree_recalculated(&mut self, cx: &mut Context<Self>) {
        self.pob.tree.tried = None;
        if self.pob.tree.open {
            self.pob_tree_refresh(cx);
            if let Some(id) = self.pob.tree.hover.take() {
                self.pob_tree_hover(Some(id), cx);
            }
        } else {
            self.pob.tree.now = None;
        }
    }

    /// Another build, or another tree: the changes are gone (the drawing stays for the same tree version).
    pub(crate) fn pob_tree_reset(&mut self) {
        let t = std::mem::take(&mut self.pob.tree);
        self.pob.tree = Tree {
            open: t.open,
            drawing: t.drawing,
            weapon_set: t.weapon_set,
            attribute: t.attribute,
            #[cfg(debug_assertions)]
            demo: t.demo,
            ..Default::default()
        };
        self.pob_fix_changes();
    }

    /// Passives planned take the weapon set's points, or the tree's; and what attribute passives planned give.
    pub fn pob_tree_points(&mut self, weapon_set: bool, cx: &mut Context<Self>) {
        self.pob.tree.weapon_set = weapon_set;
        self.pob.tree.tried = None;
        if let Some(id) = self.pob.tree.hover.take() {
            self.pob_tree_hover(Some(id), cx);
        }
        cx.notify();
    }

    pub fn pob_tree_attribute(&mut self, attribute: Attribute, cx: &mut Context<Self>) {
        self.pob.tree.attribute = attribute;
        self.pob.tree.tried = None;
        if let Some(id) = self.pob.tree.hover.take() {
            self.pob_tree_hover(Some(id), cx);
        }
        cx.notify();
    }

    /// Debug demo: once the tree is in, point at the best notable next to the tree, or plan it.
    #[cfg(debug_assertions)]
    fn pob_tree_demo(&mut self, cx: &mut Context<Self>) {
        let Some(demo) = self.pob.tree.demo else { return };
        let (Some(drawing), Some(now)) = (self.pob.tree.drawing.clone(), self.pob.tree.now.clone()) else { return };
        let near = drawing
            .data
            .nodes
            .iter()
            .filter(|n| n.kind == NodeKind::Notable && n.ascendancy.is_none() && now.next.contains_key(&n.id))
            .min_by_key(|n| (now.path(n.id).len(), n.id));
        let Some(id) = near.map(|n| n.id) else { return };
        self.pob.tree.demo = None;
        match demo {
            "plan" => self.pob_tree_click(id, cx),
            _ => self.pob_tree_hover(Some(id), cx),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_bend_as_pob_draws_them() {
        // A straight line: no arc, or the passives too far apart for one.
        assert_eq!(line_points((0., 0.), (10., 0.), None, 1.), vec![(0., 0.), (10., 0.)]);
        assert_eq!(line_points((0., 0.), (100., 0.), Some(10.), 1.).len(), 2);
        // An arc of radius 10 from (-8, 0) to (8, 0): its centre at (0, -6), the shorter way round, through (0, 4).
        let arc = line_points((-8., 0.), (8., 0.), Some(10.), 1.);
        assert!(arc.len() > 2);
        let (first, last) = (arc[0], arc[arc.len() - 1]);
        assert!((first.0 + 8.).abs() < 0.01 && first.1.abs() < 0.01);
        assert!((last.0 - 8.).abs() < 0.01 && last.1.abs() < 0.01);
        assert!(arc.iter().all(|p| (p.0.hypot(p.1 + 6.) - 10.).abs() < 0.01));
        let mid = arc[arc.len() / 2];
        assert!(mid.0.abs() < 0.01 && (mid.1 - 4.).abs() < 0.01);
        // The other side bends the other way.
        let other = line_points((-8., 0.), (8., 0.), Some(10.), -1.);
        let mid = other[other.len() / 2];
        assert!(mid.0.abs() < 0.01 && (mid.1 + 4.).abs() < 0.01);
    }

    #[test]
    fn paths_and_changes() {
        let state = TreeState {
            alloc: vec![(1, 0), (2, 0), (5, 1)],
            own: Some(vec![(1, 0), (2, 0), (3, 0)]),
            paths: vec![(10, 11), (11, 0)],
            depends: vec![vec![2, 5]],
            ..Default::default()
        };
        let now = Now::new(state);
        assert_eq!(now.path(10), vec![10, 11]);
        assert_eq!(now.path(2), vec![2, 5]);
        assert_eq!(now.path(99), Vec::<u32>::new());
        let (mut added, mut removed) = now.planned();
        added.sort();
        removed.sort();
        assert_eq!((added, removed), (vec![5], vec![3]));
        assert_eq!(now.own_mode(5), None);
        assert_eq!(now.own_mode(3), Some(0));
    }
}
