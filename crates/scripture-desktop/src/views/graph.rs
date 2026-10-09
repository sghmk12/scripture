//! An interactive, force-directed picture of entities and their relationships
//! (`scripture/desktop/graph-view.md`).

use std::collections::BTreeSet;

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Shape, Stroke,
    StrokeKind, Ui, vec2,
};
use scripture_core::EntityId;
use scripture_core::graph::EdgeKind;

use super::Action;
use crate::layout::{Layout, MAX_PER_FRAME, View};
use crate::state::Snapshot;
use crate::theme;

const EDGE_KINDS: [EdgeKind; 5] = [
    EdgeKind::Contains,
    EdgeKind::Extends,
    EdgeKind::Implements,
    EdgeKind::Uses,
    EdgeKind::References,
];

pub struct GraphState {
    layout: Option<Layout>,
    generation: u64,
    view: View,
    /// Keep fitting the view while the layout animates, until the user pans/zooms.
    auto_fit: bool,
    pub selected: Option<EntityId>,
    pub focus: bool,
    pub depth: usize,
    /// Visible edge kinds, in `EDGE_KINDS` order.
    pub show_edges: [bool; 5],
    drag_node: Option<usize>,
    /// Screen rectangles of the nodes drawn last frame (for hit tests and tooling).
    last_rects: Vec<(EntityId, Rect)>,
}

impl Default for GraphState {
    fn default() -> Self {
        GraphState {
            layout: None,
            generation: 0,
            view: View::default(),
            auto_fit: true,
            selected: None,
            focus: false,
            depth: 2,
            show_edges: [true, true, true, true, false],
            drag_node: None,
            last_rects: Vec::new(),
        }
    }
}

/// Layout input for a snapshot: sorted node ids, containment edges then typed edges.
pub fn layout_input(snap: &Snapshot) -> (Vec<EntityId>, Vec<(EntityId, EntityId, EdgeKind)>) {
    let ids: Vec<EntityId> = snap.graph.nodes().to_vec();
    let mut edges: Vec<(EntityId, EntityId, EdgeKind)> = ids
        .iter()
        .filter_map(|id| {
            snap.graph
                .parent(id.as_str())
                .map(|p| (p.clone(), id.clone(), EdgeKind::Contains))
        })
        .collect();
    edges.extend(
        snap.graph
            .edges()
            .iter()
            .map(|e| (e.from.clone(), e.to.clone(), e.kind)),
    );
    (ids, edges)
}

impl GraphState {
    fn sync(&mut self, snap: &Snapshot) {
        if self.layout.is_some() && self.generation == snap.generation {
            return;
        }
        let (ids, edges) = layout_input(snap);
        match &mut self.layout {
            Some(l) if self.generation != 0 => l.update(ids, &edges),
            _ => self.layout = Some(Layout::new(ids, &edges)),
        }
        self.generation = snap.generation;
        if let Some(sel) = &self.selected
            && snap.ws.get(sel.as_str()).is_none()
        {
            self.selected = None;
        }
    }

    /// Whether the layout still animates (for tests and repaint decisions).
    pub fn is_animating(&self) -> bool {
        self.layout.as_ref().is_some_and(|l| !l.is_settled())
    }

    /// Where a node was drawn in the last frame (screen coordinates).
    pub fn node_rect(&self, id: &str) -> Option<Rect> {
        self.last_rects
            .iter()
            .find(|(i, _)| i.as_str() == id)
            .map(|(_, r)| *r)
    }

    pub fn reset_workspace(&mut self) {
        *self = GraphState {
            show_edges: self.show_edges,
            depth: self.depth,
            ..Default::default()
        };
    }
}

fn edge_label(k: EdgeKind) -> &'static str {
    match k {
        EdgeKind::Contains => "contains",
        EdgeKind::Extends => "extends",
        EdgeKind::Implements => "implements",
        EdgeKind::Uses => "uses",
        EdgeKind::References => "references",
    }
}

fn edge_stroke(k: EdgeKind, base: Color32, zoom: f32) -> Stroke {
    let w = zoom.clamp(0.4, 1.6);
    match k {
        EdgeKind::Contains => Stroke::new(1.0 * w, base.gamma_multiply(0.25)),
        EdgeKind::Extends => Stroke::new(1.8 * w, base.gamma_multiply(0.85)),
        EdgeKind::Implements => Stroke::new(1.5 * w, base.gamma_multiply(0.8)),
        EdgeKind::Uses => Stroke::new(1.4 * w, base.gamma_multiply(0.7)),
        EdgeKind::References => Stroke::new(1.0 * w, base.gamma_multiply(0.35)),
    }
}

fn paint_edge(shapes: &mut Vec<Shape>, k: EdgeKind, a: Pos2, b: Pos2, stroke: Stroke, zoom: f32) {
    match k {
        EdgeKind::Implements => shapes.extend(Shape::dashed_line(
            &[a, b],
            stroke,
            7.0 * zoom.max(0.5),
            4.0 * zoom.max(0.5),
        )),
        EdgeKind::Uses => shapes.extend(Shape::dotted_line(
            &[a, b],
            stroke.color,
            5.0 * zoom.max(0.5),
            stroke.width * 0.75,
        )),
        _ => shapes.push(Shape::line_segment([a, b], stroke)),
    }
    if k != EdgeKind::Contains {
        let dir = (b - a).normalized();
        let size = 7.0 * zoom.clamp(0.5, 1.5);
        let left = b - dir * size + dir.rot90() * size * 0.5;
        let right = b - dir * size - dir.rot90() * size * 0.5;
        shapes.push(Shape::convex_polygon(
            vec![b, left, right],
            stroke.color,
            Stroke::NONE,
        ));
    }
}

/// Where the segment from `inside` (rect centre) towards `outside` leaves `rect`.
fn clip_to_rect(rect: Rect, outside: Pos2) -> Pos2 {
    let c = rect.center();
    let d = outside - c;
    if d.x.abs() < 1e-3 && d.y.abs() < 1e-3 {
        return c;
    }
    let tx = if d.x.abs() > 1e-6 {
        (rect.width() / 2.0) / d.x.abs()
    } else {
        f32::INFINITY
    };
    let ty = if d.y.abs() > 1e-6 {
        (rect.height() / 2.0) / d.y.abs()
    } else {
        f32::INFINITY
    };
    c + d * tx.min(ty).min(1.0)
}

fn short_label(title: &str) -> String {
    let max = 28;
    if title.chars().count() <= max {
        title.to_string()
    } else {
        format!("{}…", title.chars().take(max - 1).collect::<String>())
    }
}

pub fn show(
    ui: &mut Ui,
    snap: &Snapshot,
    current: Option<&EntityId>,
    gs: &mut GraphState,
    actions: &mut Vec<Action>,
) {
    gs.sync(snap);
    if gs.selected.is_none() {
        gs.selected = current.cloned();
    }
    let dark = ui.visuals().dark_mode;
    // Toolbar.
    let mut fit_now = false;
    ui.horizontal_wrapped(|ui| {
        for (i, k) in EDGE_KINDS.iter().enumerate() {
            ui.toggle_value(&mut gs.show_edges[i], edge_label(*k))
                .on_hover_text(match k {
                    EdgeKind::Contains => "Folder containment (faint)",
                    EdgeKind::Extends => "extends: solid",
                    EdgeKind::Implements => "implements: dashed",
                    EdgeKind::Uses => "uses: dotted",
                    EdgeKind::References => "Body links (thin)",
                });
        }
        ui.separator();
        let focus_resp = ui
            .toggle_value(&mut gs.focus, "Focus")
            .on_hover_text("Show only the n-hop neighbourhood of the selection");
        if focus_resp.changed() {
            gs.auto_fit = true;
        }
        if gs.focus {
            let mut d = gs.depth as u32;
            if ui
                .add(egui::DragValue::new(&mut d).range(1..=4).suffix(" hops"))
                .changed()
            {
                gs.depth = d as usize;
                gs.auto_fit = true;
            }
        }
        if ui.button("Fit").clicked() {
            fit_now = true;
        }
        if let Some(l) = &gs.layout
            && !l.is_settled()
        {
            ui.spinner();
            ui.weak("laying out…");
        }
        if let Some(sel) = &gs.selected
            && let Some(e) = snap.ws.get(sel.as_str())
        {
            ui.separator();
            ui.weak("selected:");
            ui.label(RichText::new(&e.title).strong());
            if ui.small_button("Open in Docs").clicked() {
                actions.push(Action::Navigate(e.id.clone(), None));
            }
        }
    });
    ui.separator();

    let Some(layout) = gs.layout.as_mut() else {
        return;
    };
    let (canvas, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Other, true, "Entity graph"));
    let painter = ui.painter_at(canvas);
    painter.rect_filled(canvas, 0.0, theme::content_bg(ui));

    // Advance the layout while unsettled (bounded work per frame), then stop.
    if layout.step(MAX_PER_FRAME) {
        ui.ctx().request_repaint();
    }

    // Visible subset.
    let visible: Option<BTreeSet<usize>> = match (&gs.selected, gs.focus) {
        (Some(sel), true) => Some(
            snap.graph
                .neighbourhood(sel.as_str(), gs.depth)
                .iter()
                .filter_map(|id| layout.index_of(id.as_str()))
                .collect(),
        ),
        _ => None,
    };
    let is_visible = |i: usize| visible.as_ref().is_none_or(|v| v.contains(&i));
    if fit_now || gs.auto_fit {
        let subset: Option<Vec<usize>> = visible.as_ref().map(|v| v.iter().copied().collect());
        if let Some(b) = layout.bounds(subset.as_deref()) {
            gs.view = View::fit(canvas, b);
        }
        if fit_now {
            gs.auto_fit = false;
        }
    }

    // Node rectangles in screen space.
    let zoom = gs.view.zoom;
    let font = FontId::proportional((13.0 * zoom).clamp(6.0, 18.0));
    let compact = zoom < 0.35;
    let text_color = ui.visuals().text_color();
    let mut rects: Vec<Option<Rect>> = vec![None; layout.len()];
    let mut galleys = Vec::with_capacity(layout.len());
    for (i, id) in layout.ids().iter().enumerate() {
        if !is_visible(i) {
            galleys.push(None);
            continue;
        }
        let center = gs.view.to_screen(canvas, layout.position(i));
        if compact {
            rects[i] = Some(Rect::from_center_size(center, vec2(10.0, 10.0)));
            galleys.push(None);
            continue;
        }
        let title = snap
            .ws
            .get(id.as_str())
            .map(|e| e.title.as_str())
            .unwrap_or(id.as_str());
        let g = painter.layout_no_wrap(short_label(title), font.clone(), text_color);
        let size = g.size() + vec2(16.0, 8.0) * zoom.clamp(0.5, 1.2);
        rects[i] = Some(Rect::from_center_size(center, size));
        galleys.push(Some(g));
    }

    gs.last_rects = layout
        .ids()
        .iter()
        .zip(&rects)
        .filter_map(|(id, r)| r.map(|r| (id.clone(), r)))
        .collect();

    // Interaction.
    let pointer = resp.hover_pos();
    let hovered = pointer.and_then(|p| {
        rects
            .iter()
            .enumerate()
            .rev()
            .find(|(_, r)| r.is_some_and(|r| r.contains(p)))
            .map(|(i, _)| i)
    });
    if resp.drag_started() {
        gs.drag_node = hovered;
    }
    if resp.dragged() {
        match gs.drag_node {
            Some(i) => {
                if let Some(p) = resp.interact_pointer_pos() {
                    layout.pin(i, gs.view.to_world(canvas, p));
                }
            }
            None => {
                gs.view.center -= resp.drag_delta() / gs.view.zoom;
                gs.auto_fit = false;
            }
        }
    }
    if resp.drag_stopped() {
        gs.drag_node = None;
    }
    if resp.hovered() {
        let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
        let factor = (scroll * 0.0015).exp() * pinch;
        if (factor - 1.0).abs() > 1e-4
            && let Some(p) = pointer
        {
            gs.view.zoom_at(canvas, p, factor);
            gs.auto_fit = false;
        }
    }
    if resp.clicked()
        && let Some(i) = hovered
    {
        let id = layout.ids()[i].clone();
        actions.push(Action::GraphSelect(id.clone()));
        gs.selected = Some(id);
    }
    if resp.double_clicked()
        && let Some(i) = hovered
    {
        actions.push(Action::Navigate(layout.ids()[i].clone(), None));
    }

    // Emphasis: the selection and its neighbours over the shown edges.
    let sel_idx = gs
        .selected
        .as_ref()
        .and_then(|s| layout.index_of(s.as_str()));
    let shown = |k: EdgeKind| gs.show_edges[EDGE_KINDS.iter().position(|x| *x == k).unwrap_or(0)];
    let mut emphasised: BTreeSet<usize> = BTreeSet::new();
    if let Some(s) = sel_idx {
        emphasised.insert(s);
        for e in layout.edges() {
            if shown(e.kind) {
                if e.from == s {
                    emphasised.insert(e.to);
                } else if e.to == s {
                    emphasised.insert(e.from);
                }
            }
        }
    }
    let dim = |i: usize| sel_idx.is_some() && !emphasised.contains(&i);

    let mut shapes = Vec::new();
    for e in layout.edges() {
        if !shown(e.kind) || !is_visible(e.from) || !is_visible(e.to) {
            continue;
        }
        let (Some(ra), Some(rb)) = (rects[e.from], rects[e.to]) else {
            continue;
        };
        let a = clip_to_rect(ra, rb.center());
        let b = clip_to_rect(rb, ra.center());
        let mut stroke = edge_stroke(e.kind, text_color, zoom);
        let touches_sel = sel_idx.is_some_and(|s| e.from == s || e.to == s);
        if sel_idx.is_some() && !touches_sel {
            stroke.color = stroke.color.gamma_multiply(0.25);
        } else if touches_sel && e.kind != EdgeKind::Contains {
            stroke.color = theme::info_color(dark);
        }
        paint_edge(&mut shapes, e.kind, a, b, stroke, zoom);
    }
    painter.extend(shapes);

    let bg = theme::content_bg(ui);
    for (i, id) in layout.ids().iter().enumerate() {
        let Some(r) = rects[i] else { continue };
        let kind = snap
            .ws
            .get(id.as_str())
            .map(|e| e.kind.as_str())
            .unwrap_or("");
        let kc = theme::kind_color(kind);
        let fg = if dark { kc.dark } else { kc.light };
        let alpha = if dim(i) { 0.3 } else { 1.0 };
        let selected = sel_idx == Some(i);
        let fill = bg.lerp_to_gamma(fg, if dark { 0.18 } else { 0.1 });
        if compact {
            painter.circle_filled(r.center(), 5.0, fg.gamma_multiply(alpha));
            continue;
        }
        painter.rect_filled(
            r,
            CornerRadius::same(6),
            fill.gamma_multiply(alpha.max(0.6)),
        );
        let width = if selected {
            2.5
        } else if hovered == Some(i) {
            1.8
        } else {
            1.0
        };
        painter.rect_stroke(
            r,
            CornerRadius::same(6),
            Stroke::new(width, fg.gamma_multiply(alpha)),
            StrokeKind::Inside,
        );
        if let Some(g) = &galleys[i] {
            let pos = r.center() - g.size() / 2.0;
            painter.galley_with_override_text_color(
                pos,
                g.clone(),
                text_color.gamma_multiply(alpha),
            );
        }
    }
    if let Some(i) = hovered
        && gs.drag_node.is_none()
    {
        let id = &layout.ids()[i];
        if let Some(e) = snap.ws.get(id.as_str()) {
            let title = e.title.clone();
            let summary = e.summary.clone();
            let line = format!("{} · {}", e.id, e.kind);
            resp.on_hover_ui_at_pointer(|ui| {
                ui.set_max_width(320.0);
                ui.strong(title);
                ui.weak(line);
                if let Some(s) = summary {
                    ui.label(s);
                }
                ui.weak("Double-click to open");
            });
        }
    }
    if layout.is_empty() {
        painter.text(
            canvas.center(),
            Align2::CENTER_CENTER,
            "No entities",
            FontId::proportional(14.0),
            text_color,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::pos2;

    #[test]
    fn clipping_hits_the_rect_border() {
        let r = Rect::from_center_size(pos2(0.0, 0.0), vec2(100.0, 20.0));
        let p = clip_to_rect(r, pos2(200.0, 0.0));
        assert!((p.x - 50.0).abs() < 1e-3 && p.y.abs() < 1e-3);
        let p = clip_to_rect(r, pos2(0.0, -100.0));
        assert!((p.y + 10.0).abs() < 1e-3);
    }

    #[test]
    fn labels_are_shortened() {
        assert_eq!(short_label("short"), "short");
        assert_eq!(short_label(&"x".repeat(40)).chars().count(), 28);
    }
}
