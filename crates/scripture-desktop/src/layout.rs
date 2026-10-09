//! Deterministic force-directed layout (`scripture/desktop/graph-view.md`).
//!
//! Fruchterman–Reingold with initial positions derived from a stable hash of each id,
//! a uniform grid for repulsion (O(n) average neighbour queries), kind-dependent
//! spring lengths and linear cooling over [`ITERATIONS`] iterations. Accumulation
//! order is fixed (node order, then a fixed cell scan), so identical inputs produce
//! bit-identical layouts.

use std::collections::HashMap;

use eframe::egui::{Rect, Vec2, vec2};
use scripture_core::EntityId;
use scripture_core::graph::EdgeKind;

use crate::theme::stable_hash;

/// Total cooling iterations for a fresh layout.
pub const ITERATIONS: usize = 300;
/// Iterations run per frame while unsettled.
pub const MAX_PER_FRAME: usize = 8;
/// Ideal distance between nodes (world units ≈ points at zoom 1).
pub const K: f32 = 110.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayoutEdge {
    pub from: usize,
    pub to: usize,
    pub kind: EdgeKind,
}

#[derive(Debug, Clone)]
pub struct Layout {
    ids: Vec<EntityId>,
    index: HashMap<EntityId, usize>,
    pos: Vec<Vec2>,
    pinned: Vec<bool>,
    edges: Vec<LayoutEdge>,
    iteration: usize,
}

fn spring(kind: EdgeKind) -> (f32, f32) {
    // (ideal length factor, weight): containment is longer and weaker.
    match kind {
        EdgeKind::Contains => (1.6, 0.35),
        EdgeKind::Extends => (1.0, 1.0),
        EdgeKind::Implements => (1.1, 0.8),
        EdgeKind::Uses => (1.3, 0.5),
        EdgeKind::References => (1.5, 0.2),
    }
}

/// Deterministic initial position for an id in a graph of `n` nodes.
pub fn seed_position(id: &str, n: usize) -> Vec2 {
    let h = stable_hash(id);
    let angle = ((h & 0xFFFF) as f32 / 65536.0) * std::f32::consts::TAU;
    let radius = (((h >> 16) & 0xFFFF) as f32 / 65536.0).sqrt() * K * (n as f32).sqrt() * 0.9 + 1.0;
    vec2(angle.cos() * radius, angle.sin() * radius)
}

impl Layout {
    /// `ids` must be unique; edges referring to unknown ids are ignored.
    pub fn new(ids: Vec<EntityId>, edges: &[(EntityId, EntityId, EdgeKind)]) -> Layout {
        let n = ids.len();
        let pos = ids.iter().map(|id| seed_position(id.as_str(), n)).collect();
        let mut l = Layout {
            index: ids
                .iter()
                .cloned()
                .enumerate()
                .map(|(i, id)| (id, i))
                .collect(),
            pinned: vec![false; n],
            ids,
            pos,
            edges: Vec::new(),
            iteration: 0,
        };
        l.set_edges(edges);
        l
    }

    fn set_edges(&mut self, edges: &[(EntityId, EntityId, EdgeKind)]) {
        self.edges = edges
            .iter()
            .filter_map(|(a, b, kind)| {
                let (from, to) = (*self.index.get(a)?, *self.index.get(b)?);
                (from != to).then_some(LayoutEdge {
                    from,
                    to,
                    kind: *kind,
                })
            })
            .collect();
    }

    /// Re-targets the layout at a new node/edge set (after a reload). Existing nodes
    /// keep their positions; only new nodes are seeded, and the layout re-runs
    /// a short, cooler schedule when anything changed.
    pub fn update(&mut self, ids: Vec<EntityId>, edges: &[(EntityId, EntityId, EdgeKind)]) {
        let old_edges: Vec<(EntityId, EntityId, EdgeKind)> = self
            .edges
            .iter()
            .map(|e| (self.ids[e.from].clone(), self.ids[e.to].clone(), e.kind))
            .collect();
        if ids == self.ids && old_edges == edges {
            return;
        }
        let n = ids.len();
        let mut new_nodes = false;
        let pos: Vec<Vec2> = ids
            .iter()
            .map(|id| match self.index.get(id) {
                Some(&i) => self.pos[i],
                None => {
                    new_nodes = true;
                    seed_position(id.as_str(), n)
                }
            })
            .collect();
        let pinned = ids
            .iter()
            .map(|id| self.index.get(id).is_some_and(|&i| self.pinned[i]))
            .collect();
        self.index = ids
            .iter()
            .cloned()
            .enumerate()
            .map(|(i, id)| (id, i))
            .collect();
        self.ids = ids;
        self.pos = pos;
        self.pinned = pinned;
        self.set_edges(edges);
        // Restart cooler so existing nodes move little.
        self.iteration = if new_nodes {
            ITERATIONS / 2
        } else {
            ITERATIONS * 3 / 4
        };
    }

    pub fn ids(&self) -> &[EntityId] {
        &self.ids
    }

    pub fn edges(&self) -> &[LayoutEdge] {
        &self.edges
    }

    pub fn len(&self) -> usize {
        self.ids.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    pub fn index_of(&self, id: &str) -> Option<usize> {
        self.index.get(id).copied()
    }

    pub fn position(&self, i: usize) -> Vec2 {
        self.pos[i]
    }

    pub fn positions(&self) -> &[Vec2] {
        &self.pos
    }

    /// Moves a node and pins it there (dragging).
    pub fn pin(&mut self, i: usize, at: Vec2) {
        self.pos[i] = at;
        self.pinned[i] = true;
    }

    pub fn is_settled(&self) -> bool {
        self.iteration >= ITERATIONS
    }

    pub fn iteration(&self) -> usize {
        self.iteration
    }

    /// Bounding box of the given nodes (all when `None`), in world coordinates.
    pub fn bounds(&self, subset: Option<&[usize]>) -> Option<Rect> {
        let mut it: Box<dyn Iterator<Item = Vec2>> = match subset {
            Some(s) => Box::new(s.iter().map(|&i| self.pos[i])),
            None => Box::new(self.pos.iter().copied()),
        };
        let first = it.next()?;
        let mut r = Rect::from_min_max(first.to_pos2(), first.to_pos2());
        for p in it {
            r.extend_with(p.to_pos2());
        }
        Some(r)
    }

    /// Runs up to `max` iterations. Returns true while the layout is still unsettled.
    pub fn step(&mut self, max: usize) -> bool {
        for _ in 0..max {
            if self.is_settled() {
                break;
            }
            self.iterate();
        }
        !self.is_settled()
    }

    fn iterate(&mut self) {
        let n = self.pos.len();
        if n == 0 {
            self.iteration = ITERATIONS;
            return;
        }
        let k = K;
        let cell = 2.0 * k;
        let mut grid: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
        let key = |p: Vec2| ((p.x / cell).floor() as i32, (p.y / cell).floor() as i32);
        for (i, p) in self.pos.iter().enumerate() {
            grid.entry(key(*p)).or_default().push(i);
        }
        let mut disp = vec![Vec2::ZERO; n];
        for (i, d_i) in disp.iter_mut().enumerate() {
            let pi = self.pos[i];
            let (cx, cy) = key(pi);
            for dx in -1..=1 {
                for dy in -1..=1 {
                    let Some(cell_nodes) = grid.get(&(cx + dx, cy + dy)) else {
                        continue;
                    };
                    for &j in cell_nodes {
                        if j == i {
                            continue;
                        }
                        let mut d = pi - self.pos[j];
                        let mut dist = d.length();
                        if dist < 0.01 {
                            // Coincident: separate deterministically by index.
                            let a = (i as f32 * 2.399_963) % std::f32::consts::TAU;
                            d = vec2(a.cos(), a.sin()) * 0.01;
                            dist = 0.01;
                        }
                        if dist < cell {
                            *d_i += d / dist * (k * k / dist);
                        }
                    }
                }
            }
        }
        for e in &self.edges {
            let (len, weight) = spring(e.kind);
            let ideal = len * k;
            let d = self.pos[e.from] - self.pos[e.to];
            let dist = d.length().max(0.01);
            let f = d / dist * (weight * dist * dist / ideal);
            disp[e.from] -= f;
            disp[e.to] += f;
        }
        let t0 = 2.0 * k;
        let temp = t0 * (1.0 - self.iteration as f32 / ITERATIONS as f32).max(0.0) + 0.5;
        for ((p, d), pinned) in self.pos.iter_mut().zip(&disp).zip(&self.pinned) {
            if *pinned {
                continue;
            }
            let d = *d - *p * 0.02;
            let len = d.length();
            if len > 0.0 {
                *p += d / len * len.min(temp);
            }
        }
        self.iteration += 1;
    }
}

/// Screen ↔ world transform for the graph canvas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    /// World point shown at the canvas centre.
    pub center: Vec2,
    pub zoom: f32,
}

impl Default for View {
    fn default() -> Self {
        View {
            center: Vec2::ZERO,
            zoom: 1.0,
        }
    }
}

impl View {
    pub fn to_screen(&self, canvas: Rect, world: Vec2) -> eframe::egui::Pos2 {
        canvas.center() + (world - self.center) * self.zoom
    }

    pub fn to_world(&self, canvas: Rect, screen: eframe::egui::Pos2) -> Vec2 {
        (screen - canvas.center()) / self.zoom + self.center
    }

    /// Zooms by `factor` keeping the world point under `anchor` fixed.
    pub fn zoom_at(&mut self, canvas: Rect, anchor: eframe::egui::Pos2, factor: f32) {
        let before = self.to_world(canvas, anchor);
        self.zoom = (self.zoom * factor).clamp(0.05, 4.0);
        let after = self.to_world(canvas, anchor);
        self.center += before - after;
    }

    /// Fits `bounds` (world) into `canvas` with a margin.
    pub fn fit(canvas: Rect, bounds: Rect) -> View {
        let b = bounds.expand2(vec2(K * 0.8, K * 0.4));
        let zx = canvas.width() / b.width().max(1.0);
        let zy = canvas.height() / b.height().max(1.0);
        View {
            center: b.center().to_vec2(),
            zoom: zx.min(zy).clamp(0.05, 1.5),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::pos2;

    fn sample() -> (Vec<EntityId>, Vec<(EntityId, EntityId, EdgeKind)>) {
        let ids: Vec<EntityId> = [
            "root",
            "billing",
            "billing/invoice",
            "billing/tax",
            "core",
            "core/entity",
            "ui",
        ]
        .into_iter()
        .map(EntityId::new)
        .collect();
        let e = |a: &str, b: &str, k| (EntityId::new(a), EntityId::new(b), k);
        let edges = vec![
            e("root", "billing", EdgeKind::Contains),
            e("root", "core", EdgeKind::Contains),
            e("root", "ui", EdgeKind::Contains),
            e("billing", "billing/invoice", EdgeKind::Contains),
            e("billing", "billing/tax", EdgeKind::Contains),
            e("core", "core/entity", EdgeKind::Contains),
            e("billing/invoice", "core/entity", EdgeKind::Extends),
            e("billing/tax", "billing/invoice", EdgeKind::Uses),
            e("ui", "billing/invoice", EdgeKind::References),
        ];
        (ids, edges)
    }

    #[test]
    fn layout_is_deterministic() {
        let (ids, edges) = sample();
        let mut a = Layout::new(ids.clone(), &edges);
        let mut b = Layout::new(ids, &edges);
        while a.step(MAX_PER_FRAME) {}
        while b.step(3) {}
        assert!(a.is_settled() && b.is_settled());
        let bits = |l: &Layout| {
            l.positions()
                .iter()
                .map(|p| (p.x.to_bits(), p.y.to_bits()))
                .collect::<Vec<_>>()
        };
        assert_eq!(bits(&a), bits(&b));
        // Positions are finite and spread out.
        for p in a.positions() {
            assert!(p.x.is_finite() && p.y.is_finite());
        }
        let r = a.bounds(None).unwrap();
        assert!(r.width() > K && r.height() > K * 0.5, "{r:?}");
    }

    #[test]
    fn layout_settles_and_stops() {
        let (ids, edges) = sample();
        let mut l = Layout::new(ids, &edges);
        let mut frames = 0;
        while l.step(MAX_PER_FRAME) {
            frames += 1;
        }
        assert_eq!(l.iteration(), ITERATIONS);
        assert!(frames <= ITERATIONS / MAX_PER_FRAME);
        let before = l.positions().to_vec();
        assert!(!l.step(MAX_PER_FRAME));
        assert_eq!(before, l.positions());
    }

    #[test]
    fn update_keeps_existing_positions() {
        let (ids, edges) = sample();
        let mut l = Layout::new(ids.clone(), &edges);
        while l.step(MAX_PER_FRAME) {}
        let invoice = l.position(l.index_of("billing/invoice").unwrap());
        // Same graph: nothing to do.
        l.update(ids.clone(), &edges);
        assert!(l.is_settled());
        let mut ids2 = ids;
        ids2.push(EntityId::new("zz-new"));
        l.update(ids2, &edges);
        assert!(!l.is_settled());
        assert_eq!(l.position(l.index_of("billing/invoice").unwrap()), invoice);
        assert_eq!(
            l.position(l.index_of("zz-new").unwrap()),
            seed_position("zz-new", 8)
        );
    }

    #[test]
    fn view_transform_round_trips_and_zooms_at_anchor() {
        let canvas = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0));
        let mut v = View {
            center: vec2(10.0, -5.0),
            zoom: 1.5,
        };
        let w = vec2(123.0, 45.0);
        let s = v.to_screen(canvas, w);
        assert!((v.to_world(canvas, s) - w).length() < 1e-3);
        let anchor = pos2(100.0, 500.0);
        let before = v.to_world(canvas, anchor);
        v.zoom_at(canvas, anchor, 2.0);
        assert!((v.to_world(canvas, anchor) - before).length() < 1e-3);
    }
}
