//! The Build page's Passive tree tab: PoB's passive tree, drawn by Pover, with passives planned or refunded and what
//! the one under the mouse would change. Like the gem changes, the passive changes are a list sent whole to the
//! worker every time, and they are kept only as a build code or as a new tree in the build's file. A change shows on
//! the tree at once (as Pover guesses it, then as PoB makes it); only the numbers wait for PoB's calculation.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use gpui::Context;
use pover_core::pob::{Attribute, NodeKind, PassiveEdit, PassiveTry, Request, Summary, TreeData, TreeNode, TreeState};
use pover_core::tr;

use crate::pob::art;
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
    /// The passives allocated and the points each takes (0: the tree's, 1 to 3: a weapon set's).
    pub alloc: HashMap<u32, u8>,
    /// Passives an item allocates (not the tree).
    pub granted: HashSet<u32>,
    /// The build's own, while passives are changed in Pover.
    pub own: Option<HashMap<u32, u8>>,
    /// The way to each passive that can be allocated: the next passive on it (0: it touches the tree).
    pub next: HashMap<u32, u32>,
    /// The passives only an allocated one connects.
    pub depends: HashMap<u32, Vec<u32>>,
    /// Attribute passives' attribute: name and what it gives.
    pub attributes: HashMap<u32, (String, Vec<String>)>,
    pub sockets: HashMap<u32, String>,
    /// Pictures other than the tree's: an attribute passive's icon (the attribute picked), a socket's jewel.
    pub icons: HashMap<u32, String>,
    pub jewels: HashMap<u32, String>,
}

impl Now {
    pub fn new(state: TreeState) -> Self {
        Now {
            alloc: state.alloc.iter().copied().collect(),
            granted: state.granted.iter().copied().collect(),
            own: state.own.as_ref().map(|o| o.iter().copied().collect()),
            next: state.paths.iter().copied().collect(),
            depends: state.depends.iter().filter_map(|d| Some((*d.first()?, d[1..].to_vec()))).collect(),
            attributes: state.attributes.iter().map(|(id, name, stats)| (*id, (name.clone(), stats.clone()))).collect(),
            sockets: state.sockets.iter().cloned().collect(),
            icons: state.icons.iter().cloned().collect(),
            jewels: state.jewels.iter().cloned().collect(),
            state,
        }
    }

    /// The passives allocating `id` takes (it and the way to it), or, allocated, those refunding it gives back.
    pub fn path(&self, id: u32) -> Vec<u32> {
        if self.granted.contains(&id) && !self.alloc.contains_key(&id) {
            return Vec::new();
        }
        if self.alloc.contains_key(&id) {
            let mut out = vec![id];
            out.extend(self.depends.get(&id).into_iter().flatten().copied());
            return out;
        }
        let mut out = Vec::new();
        let mut at = id;
        // Up to the tree (a guess can have allocated passives on a way PoB found before).
        while at != 0 && self.next.contains_key(&at) && !self.alloc.contains_key(&at) && !out.contains(&at) {
            out.push(at);
            at = self.next[&at];
        }
        out
    }

    /// The tree once `edit` is in, as Pover guesses it while PoB makes it (PoB's own comes right after): the
    /// passives taken or given back, the points, and the ways to them. None when nothing drawn changes.
    pub fn guess(&self, edit: &PassiveEdit, drawing: &Drawing) -> Option<Now> {
        let (ids, add, mode) = match *edit {
            PassiveEdit::Alloc { node, mode, .. } if !self.alloc.contains_key(&node) => (self.path(node), true, mode),
            PassiveEdit::Refund { node } if self.alloc.contains_key(&node) => (self.path(node), false, 0),
            _ => return None,
        };
        if ids.is_empty() {
            return None;
        }
        let mut now = Now {
            state: self.state.clone(),
            alloc: self.alloc.clone(),
            granted: self.granted.clone(),
            own: Some(self.own.clone().unwrap_or_else(|| self.alloc.clone())),
            next: self.next.clone(),
            depends: self.depends.clone(),
            attributes: self.attributes.clone(),
            sockets: self.sockets.clone(),
            icons: self.icons.clone(),
            jewels: self.jewels.clone(),
        };
        // PoB's count: every passive but the class and ascendancy starts, weapon set ones too, less those every set
        // shares (ascendancy passives apart).
        let p = &mut now.state.points;
        let mut used = p.used + p.shared();
        for &id in &ids {
            let Some(n) = drawing.node(id) else { continue };
            let m = match add {
                // Keystones, jewel sockets and ascendancy passives only take the tree's points.
                true if n.ascendancy.is_some() || matches!(n.kind, NodeKind::Keystone | NodeKind::Socket) => 0,
                true => mode,
                false => now.alloc.get(&id).copied().unwrap_or(0),
            };
            let changed = if add { now.alloc.insert(id, m).is_none() } else { now.alloc.remove(&id).is_some() };
            if !changed || matches!(n.kind, NodeKind::Class | NodeKind::AscendancyStart) {
                continue;
            }
            let d = if add { 1 } else { -1 };
            if n.ascendancy.is_some() {
                p.ascendancy += d;
                continue;
            }
            used += d;
            match m {
                1 => p.set1 += d,
                2 => p.set2 += d,
                3 => p.set3 += d,
                _ => {}
            }
        }
        p.used = used - p.shared();
        if add {
            // The way runs from the passive to the tree: each one taken holds those past it.
            for (k, id) in ids.iter().enumerate() {
                now.next.remove(id);
                now.depends.insert(*id, ids[..k].to_vec());
            }
        } else {
            for id in &ids {
                now.depends.remove(id);
            }
            now.next.extend(way_back(&ids, &now.alloc, drawing));
        }
        now.state.alloc = now.alloc.iter().map(|(&id, &m)| (id, m)).collect();
        Some(now)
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

/// The ways back to the tree of passives just given back, so they can be planned again before PoB's tree comes: they
/// connected to it through those next to it, so outwards from there along the drawing's lines.
fn way_back(ids: &[u32], alloc: &HashMap<u32, u8>, drawing: &Drawing) -> Vec<(u32, u32)> {
    let given: HashSet<u32> = ids.iter().copied().collect();
    let mut near: HashMap<u32, Vec<u32>> = HashMap::new();
    for l in drawing.lines.iter().filter(|l| given.contains(&l.a) || given.contains(&l.b)) {
        near.entry(l.a).or_default().push(l.b);
        near.entry(l.b).or_default().push(l.a);
    }
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut queue = VecDeque::new();
    for &id in ids {
        if near.get(&id).is_some_and(|n| n.iter().any(|x| alloc.contains_key(x))) {
            out.push((id, 0));
            seen.insert(id);
            queue.push_back(id);
        }
    }
    while let Some(at) = queue.pop_front() {
        for &n in near.get(&at).into_iter().flatten() {
            if given.contains(&n) && seen.insert(n) {
                out.push((n, at));
                queue.push_back(n);
            }
        }
    }
    out
}

#[derive(Default)]
pub struct Tree {
    /// The Passive tree tab is shown: the tree is asked for again after every calculation.
    pub open: bool,
    /// The drawing of the tree version shown, kept for the next build of the same version.
    pub drawing: Option<Arc<Drawing>>,
    pub now: Option<Arc<Now>>,
    pub error: Option<String>,
    pub(crate) loading: bool,
    /// The passive changes in, in order: shown at once, even before PoB has them.
    pub edits: Vec<Edit>,
    /// The changes PoB has: what it keeps when the next ones fail.
    pub(super) sent: Vec<Edit>,
    /// Changes made while PoB was calculating: sent once it's done (only the last list).
    pub waiting: bool,
    /// Passives planned take the weapon set's points (the toolbar's weapon set), not the tree's.
    pub weapon_set: bool,
    /// What attribute passives planned give.
    pub attribute: Attribute,
    /// The attribute was picked by hand: it stays. Until then it follows the build's own attribute passives.
    pub attribute_picked: bool,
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

    /// The tree as PoB has it now; the attribute planned passives give follows the build's, unless picked by hand.
    fn set_now(&mut self, now: Now) {
        if !self.attribute_picked
            && let Some(a) = main_attribute(&now)
        {
            self.attribute = a;
        }
        self.now = Some(Arc::new(now));
    }
}

/// The attribute the build's own attribute passives give most (none when it has none).
fn main_attribute(now: &Now) -> Option<Attribute> {
    let mut count = [0usize; 3];
    for (name, _) in now.attributes.values() {
        let n = name.to_lowercase();
        let i = if n.contains("str") {
            0
        } else if n.contains("dex") {
            1
        } else if n.contains("int") {
            2
        } else {
            continue;
        };
        count[i] += 1;
    }
    let (i, most) = count.iter().enumerate().max_by_key(|(i, c)| (**c, std::cmp::Reverse(*i)))?;
    (*most > 0).then_some([Attribute::Str, Attribute::Dex, Attribute::Int][i])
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
                        t.set_now(Now::new(state));
                        t.error = None;
                        s.pob_tree_art(cx);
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

    /// Reads the pictures the tree shown needs and doesn't have yet (the passives' icons and frames, the jewels), in
    /// the background, from PoB's folder; the tree redraws once they're in.
    fn pob_tree_art(&mut self, cx: &mut Context<Self>) {
        let t = &mut self.pob.tree;
        let (Some(drawing), Some(now)) = (t.drawing.clone(), t.now.clone()) else { return };
        // The tree's passives and the ascendancy's of the tree (not the other ascendancies').
        let shown = |a: &Option<String>| a.is_none() || *a == now.state.ascendancy || *a == now.state.secondary;
        let mut names: HashSet<String> = HashSet::new();
        for n in drawing.data.nodes.iter().filter(|n| shown(&n.ascendancy)) {
            names.extend(n.icon.iter().cloned());
            names.extend(n.frames.iter().flatten().cloned());
        }
        names.extend(drawing.data.more_icons.iter().cloned());
        names.extend(now.icons.values().cloned());
        names.extend(now.jewels.values().cloned());
        self.tree_art_want(drawing, names, cx);
    }

    /// Reads the pictures `names` of a drawing's tree version not asked for yet, in the background, into the store
    /// both pages draw from; they redraw once the pictures are in.
    pub(crate) fn tree_art_want(&mut self, drawing: Arc<Drawing>, names: HashSet<String>, cx: &mut Context<Self>) {
        let Some(dir) = self.pob.install.as_ref().map(|i| i.dir.clone()) else { return };
        let version = drawing.data.version.clone();
        let names = self.pob.art.ask(&version, names);
        if names.is_empty() {
            return;
        }
        let folder = dir.join(&drawing.data.folder);
        cx.spawn(async move |this, cx| {
            let read = cx.background_executor().spawn(async move { art::load(&folder, &drawing.data.sheets, &names) });
            let more = read.await;
            let _ = this.update(cx, |s, cx| {
                s.pob.art.add(&version, more);
                cx.notify();
            });
        })
        .detach();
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
        // An item's passive isn't the tree's to plan or refund.
        if matches!(node.kind, NodeKind::Class | NodeKind::AscendancyStart)
            || (now.granted.contains(&id) && !now.alloc.contains_key(&id))
        {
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
        // On the tree at once, as Pover guesses it.
        let t = &mut self.pob.tree;
        if let (Some(now), Some(drawing)) = (&t.now, &t.drawing)
            && let Some(guess) = now.guess(&edit.edit, drawing)
        {
            t.now = Some(Arc::new(guess));
        }
        let mut edits = t.edits.clone();
        edits.push(edit);
        self.pob.changes.push(super::changes::Change::Passive);
        self.pob_tree_send(edits, cx);
    }

    /// These passive changes in: in the changes bar at once, and sent to PoB now, or once the calculation under way
    /// is done.
    pub(crate) fn pob_tree_send(&mut self, edits: Vec<Edit>, cx: &mut Context<Self>) {
        if self.pob.client.is_none() || self.pob.summary.is_none() {
            self.pob_fix_changes();
            return;
        }
        self.pob.tree.edits = edits;
        self.pob.tree.tried = None;
        if self.pob.busy {
            self.pob.tree.waiting = true;
            cx.notify();
            return;
        }
        self.pob_tree_push(cx);
    }

    /// Sends PoB the passive changes in: it answers the tree with them at once, then calculates the build. When it
    /// can't make them, the changes it had stay (those made meanwhile go too).
    pub(crate) fn pob_tree_push(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.pob.client.clone() else { return };
        let t = &mut self.pob.tree;
        t.waiting = false;
        let (edits, before) = (t.edits.clone(), t.sent.clone());
        self.pob.generation += 1;
        let generation = self.pob.generation;
        self.pob.busy = true;
        // The item compared was calculated against the old tree: compare it again.
        let item = self.pob.compare.is_some().then(|| self.pob.compare_item.clone()).flatten();
        let list = |e: &[Edit]| e.iter().map(|x| x.edit.clone()).collect::<Vec<_>>();
        let (now, then) = (list(&edits), list(&before));
        cx.spawn(async move |this, cx| {
            let (tree, failed) = match client.get::<TreeState>(Request::PlanPassives { edits: now }).await {
                Ok(tree) => (Ok(tree), None),
                // PoB is back to the tree's own passives: the changes before go in again.
                Err(e) => (client.get::<TreeState>(Request::PlanPassives { edits: then }).await, Some(e)),
            };
            let _ = this.update(cx, |s, cx| {
                if s.pob.generation != generation {
                    return;
                }
                let t = &mut s.pob.tree;
                if failed.is_some() {
                    t.edits = before;
                    t.waiting = false;
                } else {
                    t.sent = edits;
                }
                // PoB's tree, unless changes made meanwhile show on Pover's guess (they go next).
                if let Ok(tree) = tree
                    && !t.waiting
                {
                    t.set_now(Now::new(tree));
                }
                s.pob_fix_changes();
                cx.notify();
            });
            let answer = client.get::<Summary>(Request::Summary).await;
            let _ = this.update(cx, |s, cx| {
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
    /// Changes made meanwhile go to PoB first.
    pub(crate) fn pob_tree_recalculated(&mut self, cx: &mut Context<Self>) {
        self.pob.tree.tried = None;
        if self.pob.tree.waiting {
            return;
        }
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
            // A pick by hand stays; else the next build's tree sets it again.
            attribute: t.attribute,
            attribute_picked: t.attribute_picked,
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
        self.pob.tree.attribute_picked = true;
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
            .filter(|n| {
                n.kind == NodeKind::Notable
                    && n.ascendancy.is_none()
                    && !now.alloc.contains_key(&n.id)
                    && !now.path(n.id).is_empty()
            })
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
    use pover_core::pob::TreePoints;

    use super::*;

    /// Weapon set III with the Path of Building installed (0.25 or later): a Master at Arms build gets it with
    /// Manifold Master, not before; Pover switches to it and plans a passive with its points (prints counts only):
    /// `POVER_WORKER_EXE=<abs path>/target/debug/pover.exe cargo test -p pover third_weapon_set -- --ignored
    /// --nocapture`
    #[test]
    #[ignore]
    fn third_weapon_set() {
        use pover_core::pob::{Request, Selection, Summary};
        const MANIFOLD_MASTER: u32 = 50042;
        const XML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<PathOfBuilding2>
  <Build level="90" className="Duelist" ascendClassName="Master at Arms" mainSocketGroup="1" targetVersion="0_1"/>
  <Tree activeSpec="1"><Spec title="Test" treeVersion="1_0" classId="3" ascendClassId="1" nodes=""/></Tree>
  <Items activeItemSet="1"><ItemSet id="1"/></Items>
  <Skills activeSkillSet="1"><SkillSet id="1"/></Skills>
</PathOfBuilding2>"#;
        let install = pover_core::pob::find_install(None).expect("Path of Building installed");
        let client = crate::pob::Pob::new(install.dir.clone(), crate::win32::shell::documents());
        futures::executor::block_on(async {
            let own: Summary =
                client.get(Request::Load { xml: XML.into(), name: "test".into(), boss: None }).await.unwrap();
            println!("loaded: weapon set {:?} of {}", own.weapon_set, own.weapon_sets);
            assert_eq!((own.ascendancy.as_deref(), own.weapon_sets), (Some("Master at Arms"), 1));
            // Set III can't be picked yet.
            let pick = Selection { weapon_set: Some(3), ..Default::default() };
            let not_yet: Summary = client.get(Request::Set(pick.clone())).await.unwrap();
            assert_eq!(not_yet.weapon_set, Some(1));

            let edits = vec![PassiveEdit::Alloc { node: MANIFOLD_MASTER, mode: 0, attribute: Attribute::Str }];
            let with: Summary = client.get(Request::Passives { edits: edits.clone() }).await.unwrap();
            println!("with Manifold Master: weapon set {:?} of {}", with.weapon_set, with.weapon_sets);
            assert_eq!(with.weapon_sets, 3);
            let third: Summary = client.get(Request::Set(pick)).await.unwrap();
            assert_eq!(third.weapon_set, Some(3));

            // A passive next to the class start, planned with set III's points.
            let drawing: TreeData = client.get(Request::Tree).await.unwrap();
            let state: TreeState = client.get(Request::TreeState).await.unwrap();
            let near = state
                .paths
                .iter()
                .filter(|(_, next)| *next == 0)
                .map(|(id, _)| *id)
                .find(|id| {
                    drawing.nodes.iter().any(|n| n.id == *id && n.kind == NodeKind::Normal && n.ascendancy.is_none())
                })
                .expect("a passive next to the tree");
            let mut more = edits;
            more.push(PassiveEdit::Alloc { node: near, mode: 3, attribute: Attribute::Str });
            let planned: TreeState = client.get(Request::PlanPassives { edits: more }).await.unwrap();
            let p = &planned.points;
            println!("planned: used {}/{}, sets {} {} {} of {}", p.used, p.max, p.set1, p.set2, p.set3, p.set_max);
            assert!(planned.alloc.contains(&(near, 3)));
            assert_eq!((p.set1, p.set2, p.set3), (0, 0, 1));
            assert!(p.set_max >= 6, "Manifold Master's 6 weapon set points");
        });
    }

    #[test]
    fn an_items_passive_is_not_the_trees_to_plan() {
        // 7 is an amulet's anointment: reachable from the tree, but planning it takes nothing.
        let now =
            Now::new(TreeState { alloc: vec![(1, 0)], granted: vec![7], paths: vec![(7, 0)], ..Default::default() });
        assert!(now.granted.contains(&7) && !now.alloc.contains_key(&7));
        assert!(now.path(7).is_empty());
        let plan = PassiveEdit::Alloc { node: 7, mode: 0, attribute: Attribute::Str };
        assert!(now.guess(&plan, &Drawing::new(TreeData::default())).is_none());
    }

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
    fn a_change_shows_before_pob_answers() {
        // A row: the class start 1, then 2 (allocated), 3, the notable 4 and the keystone 5.
        let node = |id: u32, kind: NodeKind| TreeNode {
            id,
            x: id as f32 * 100.,
            y: 0.,
            kind,
            name: String::new(),
            stats: Vec::new(),
            ascendancy: None,
            attribute: false,
            classes: Vec::new(),
            icon: None,
            frames: None,
            size: 0.,
            frame_size: 0.,
        };
        let drawing = Drawing::new(TreeData {
            nodes: vec![
                node(1, NodeKind::Class),
                node(2, NodeKind::Normal),
                node(3, NodeKind::Normal),
                node(4, NodeKind::Notable),
                node(5, NodeKind::Keystone),
            ],
            edges: vec![(1, 2, 0), (2, 3, 0), (3, 4, 0), (4, 5, 0)],
            ..Default::default()
        });
        let now = Now::new(TreeState {
            alloc: vec![(1, 0), (2, 0)],
            paths: vec![(3, 0), (4, 3), (5, 4)],
            points: TreePoints { used: 1, ..Default::default() },
            ..Default::default()
        });
        // Planned with weapon set I's points: the way to it takes them too, the keystone the tree's.
        let plan = now.guess(&PassiveEdit::Alloc { node: 5, mode: 1, attribute: Attribute::Str }, &drawing).unwrap();
        assert_eq!((plan.alloc.get(&3), plan.alloc.get(&4), plan.alloc.get(&5)), (Some(&1), Some(&1), Some(&0)));
        assert_eq!((plan.state.points.used, plan.state.points.set1), (4, 2));
        let (mut added, removed) = plan.planned();
        added.sort();
        assert_eq!((added, removed), (vec![3, 4, 5], vec![]));
        // Refunding the notable gives back the keystone past it, which can be planned again at once.
        assert_eq!(plan.path(4), vec![4, 5]);
        let refund = plan.guess(&PassiveEdit::Refund { node: 4 }, &drawing).unwrap();
        assert!(refund.alloc.contains_key(&3) && !refund.alloc.contains_key(&4) && !refund.alloc.contains_key(&5));
        assert_eq!((refund.state.points.used, refund.state.points.set1), (2, 1));
        assert_eq!(refund.path(5), vec![5, 4]);
        // With weapon set III's points (the Master at Arms' third set) the same way.
        let third = now.guess(&PassiveEdit::Alloc { node: 4, mode: 3, attribute: Attribute::Str }, &drawing).unwrap();
        assert_eq!((third.alloc.get(&3), third.alloc.get(&4)), (Some(&3), Some(&3)));
        assert_eq!((third.state.points.used, third.state.points.set3, third.state.points.set1), (3, 2, 0));
        // Nothing drawn changes: no guess.
        assert!(now.guess(&PassiveEdit::Refund { node: 4 }, &drawing).is_none());
        assert!(now.guess(&PassiveEdit::Attribute { node: 2, attribute: Attribute::Dex }, &drawing).is_none());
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

    #[test]
    fn planned_attribute_follows_the_build() {
        let attr = |id: u32, name: &str| (id, name.to_string(), vec![]);
        let state = TreeState {
            attributes: vec![attr(1, "Dexterity"), attr(2, "Intelligence"), attr(3, "Dexterity")],
            ..Default::default()
        };
        let mut tree = Tree::default();
        tree.set_now(Now::new(state.clone()));
        assert_eq!(tree.attribute, Attribute::Dex);
        // Picked by hand: it stays.
        tree.attribute = Attribute::Int;
        tree.attribute_picked = true;
        tree.set_now(Now::new(state));
        assert_eq!(tree.attribute, Attribute::Int);
        // No attribute passive: unchanged.
        let mut tree = Tree::default();
        tree.set_now(Now::new(TreeState::default()));
        assert_eq!(tree.attribute, Attribute::Str);
    }
}
