//! The containment tree with filtering (`scripture/desktop/sidebar.md`).

use std::collections::{BTreeSet, HashSet};

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Shape, Stroke, Ui,
    WidgetInfo, WidgetType, pos2, vec2,
};
use scripture_core::model::Status;
use scripture_core::{EntityId, Graph, Severity, Workspace};

use super::Action;
use crate::state::{SidebarState, Snapshot};
use crate::theme;

/// One visible row of the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub id: EntityId,
    pub depth: usize,
    pub has_children: bool,
    pub expanded: bool,
    /// True when the row itself matches the filter (false for ancestors shown for context).
    pub matched: bool,
}

/// Case-insensitive substring match over id, title and tags.
pub fn matches_filter(ws: &Workspace, id: &EntityId, needle_lower: &str) -> bool {
    let Some(e) = ws.get(id.as_str()) else {
        return false;
    };
    e.id.as_str().to_lowercase().contains(needle_lower)
        || e.title.to_lowercase().contains(needle_lower)
        || e.tags
            .iter()
            .any(|t| t.to_lowercase().contains(needle_lower))
}

/// The visible rows: roots (root entity first) and their children, recursing into
/// expanded nodes. With a filter, only matching rows and their ancestors are shown,
/// and the ancestors are expanded.
pub fn build_rows(
    graph: &Graph,
    ws: &Workspace,
    filter: &str,
    expanded: &BTreeSet<EntityId>,
) -> Vec<Row> {
    let needle = filter.trim().to_lowercase();
    let mut rows = Vec::new();
    if needle.is_empty() {
        for root in graph.roots() {
            push_tree(graph, &root, 0, expanded, None, &mut rows);
        }
        return rows;
    }
    let matched: HashSet<EntityId> = graph
        .nodes()
        .iter()
        .filter(|id| matches_filter(ws, id, &needle))
        .cloned()
        .collect();
    let mut visible: HashSet<EntityId> = matched.clone();
    for id in &matched {
        let mut cur = graph.parent(id.as_str());
        while let Some(p) = cur {
            if !visible.insert(p.clone()) {
                break;
            }
            cur = graph.parent(p.as_str());
        }
    }
    let filtered = Filtered {
        matched: &matched,
        visible: &visible,
    };
    for root in graph.roots() {
        if visible.contains(&root) {
            push_tree(graph, &root, 0, expanded, Some(&filtered), &mut rows);
        }
    }
    rows
}

struct Filtered<'a> {
    matched: &'a HashSet<EntityId>,
    visible: &'a HashSet<EntityId>,
}

fn push_tree(
    graph: &Graph,
    id: &EntityId,
    depth: usize,
    expanded: &BTreeSet<EntityId>,
    filter: Option<&Filtered<'_>>,
    rows: &mut Vec<Row>,
) {
    let children = graph.children(id.as_str());
    let (is_expanded, matched) = match filter {
        // Ancestors of matches are expanded; matched leaves show collapsed.
        Some(f) => (
            children.iter().any(|c| f.visible.contains(c)),
            f.matched.contains(id),
        ),
        None => (expanded.contains(id), true),
    };
    rows.push(Row {
        id: id.clone(),
        depth,
        has_children: !children.is_empty(),
        expanded: is_expanded,
        matched,
    });
    if is_expanded {
        for c in children {
            if filter.is_none_or(|f| f.visible.contains(c)) {
                push_tree(graph, c, depth + 1, expanded, filter, rows);
            }
        }
    }
}

/// Expands every containment ancestor of `id` so its row is visible.
pub fn reveal(graph: &Graph, id: &EntityId, expanded: &mut BTreeSet<EntityId>) {
    let mut cur = graph.parent(id.as_str());
    while let Some(p) = cur {
        expanded.insert(p.clone());
        cur = graph.parent(p.as_str());
    }
}

const ROW_H: f32 = 24.0;
const INDENT: f32 = 14.0;

pub fn show(
    ui: &mut Ui,
    snap: &Snapshot,
    current: Option<&EntityId>,
    st: &mut SidebarState,
    actions: &mut Vec<Action>,
) {
    ui.add_space(6.0);
    let filter_resp = ui.add(
        egui::TextEdit::singleline(&mut st.filter)
            .hint_text("Filter entities")
            .desired_width(f32::INFINITY),
    );
    if filter_resp.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        st.filter.clear();
    }
    ui.add_space(4.0);
    if st.reveal
        && let Some(cur) = current
    {
        reveal(&snap.graph, cur, &mut st.expanded);
    }
    let rows = build_rows(&snap.graph, &snap.ws, &st.filter, &st.expanded);
    let reveal_now = std::mem::take(&mut st.reveal);
    egui::ScrollArea::vertical()
        .id_salt("sidebar")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if rows.is_empty() {
                ui.add_space(8.0);
                ui.weak(if st.filter.is_empty() {
                    "No entities"
                } else {
                    "No matches"
                });
            }
            for row in &rows {
                let selected = current == Some(&row.id);
                let out = row_ui(ui, snap, row, selected);
                if out.toggle {
                    if row.expanded {
                        st.expanded.remove(&row.id);
                    } else {
                        st.expanded.insert(row.id.clone());
                    }
                    if !st.filter.trim().is_empty() {
                        // Toggling while filtering pins the state for when the filter clears.
                        st.expanded.insert(row.id.clone());
                    }
                } else if out.clicked {
                    if row.has_children && !row.expanded {
                        st.expanded.insert(row.id.clone());
                    }
                    actions.push(Action::Navigate(row.id.clone(), None));
                }
                if selected && reveal_now {
                    out.response
                        .scroll_to_me_animation(None, egui::style::ScrollAnimation::none());
                }
            }
            ui.add_space(8.0);
        });
}

struct RowOut {
    response: egui::Response,
    clicked: bool,
    toggle: bool,
}

fn row_ui(ui: &mut Ui, snap: &Snapshot, row: &Row, selected: bool) -> RowOut {
    let e = snap.ws.get(row.id.as_str());
    let title = e
        .map(|e| e.title.clone())
        .unwrap_or_else(|| row.id.to_string());
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
    resp.widget_info(|| WidgetInfo::selected(WidgetType::SelectableLabel, true, selected, &title));
    let visuals = ui.visuals().clone();
    let dark = visuals.dark_mode;
    let painter = ui.painter_at(rect);
    if selected {
        painter.rect_filled(
            rect.shrink2(vec2(2.0, 1.0)),
            CornerRadius::same(5),
            visuals.selection.bg_fill,
        );
    } else if resp.hovered() {
        painter.rect_filled(
            rect.shrink2(vec2(2.0, 1.0)),
            CornerRadius::same(5),
            visuals.widgets.hovered.weak_bg_fill,
        );
    }
    let mut x = rect.left() + 4.0 + row.depth as f32 * INDENT;
    let cy = rect.center().y;
    // Disclosure triangle.
    let tri_rect = Rect::from_center_size(pos2(x + 7.0, cy), vec2(16.0, ROW_H));
    let mut toggle = false;
    if row.has_children {
        let tri = ui.interact(tri_rect, resp.id.with("disclosure"), Sense::click());
        toggle = tri.clicked();
        let c = if tri.hovered() {
            visuals.strong_text_color()
        } else {
            visuals.weak_text_color()
        };
        painter.add(triangle(pos2(x + 7.0, cy), row.expanded, c));
    }
    x += 16.0;
    // Kind badge.
    if let Some(e) = e {
        let badge = Rect::from_center_size(pos2(x + 8.0, cy), vec2(16.0, 16.0));
        super::paint_kind_badge(ui, badge, &e.kind);
    }
    x += 22.0;
    // Right-side markers.
    let mut right = rect.right() - 8.0;
    let counts = snap.counts_for(row.id.as_str());
    if let Some(sev) = counts.worst().filter(|s| *s != Severity::Info) {
        painter.circle_filled(pos2(right - 4.0, cy), 3.5, theme::severity_color(sev, dark));
        right -= 14.0;
    }
    if snap.is_pending(row.id.as_str()) {
        let r = painter.text(
            pos2(right, cy),
            Align2::RIGHT_CENTER,
            "⟳",
            FontId::proportional(13.0),
            theme::info_color(dark),
        );
        right = r.left() - 4.0;
    }
    // Title (elided to fit).
    let status = e.map(|e| e.status).unwrap_or_default();
    let mut text_color = if selected {
        visuals.strong_text_color()
    } else {
        visuals.text_color()
    };
    if !row.matched || status == Status::Draft {
        text_color = visuals.weak_text_color();
    }
    let mut rt = RichText::new(&title).size(13.5).color(text_color);
    if status == Status::Draft {
        rt = rt.italics();
    }
    if status == Status::Deprecated {
        rt = rt.strikethrough();
    }
    let max_w = (right - x - 4.0).max(10.0);
    let galley = egui::WidgetText::from(rt).into_galley(
        ui,
        Some(egui::TextWrapMode::Truncate),
        max_w,
        egui::TextStyle::Body,
    );
    painter.galley(pos2(x, cy - galley.size().y / 2.0), galley, text_color);
    let resp = resp.on_hover_text(hover_text(snap, &row.id));
    let clicked = resp.clicked() && !toggle;
    RowOut {
        response: resp,
        clicked,
        toggle,
    }
}

fn hover_text(snap: &Snapshot, id: &EntityId) -> String {
    let Some(e) = snap.ws.get(id.as_str()) else {
        return id.to_string();
    };
    let mut s = format!("{}  ·  {}", e.id, e.kind);
    if e.status != Status::Active {
        s.push_str(&format!("  ·  {}", e.status.as_str()));
    }
    if snap.is_pending(id.as_str()) {
        s.push_str("\npending change");
    }
    let c = snap.counts_for(id.as_str());
    if c.total() > 0 {
        s.push_str(&format!(
            "\n{} errors, {} warnings, {} infos",
            c.errors, c.warnings, c.infos
        ));
    }
    s
}

fn triangle(center: Pos2, expanded: bool, color: Color32) -> Shape {
    let s = 3.5;
    let points = if expanded {
        vec![
            pos2(center.x - s, center.y - s * 0.6),
            pos2(center.x + s, center.y - s * 0.6),
            pos2(center.x, center.y + s * 0.8),
        ]
    } else {
        vec![
            pos2(center.x - s * 0.6, center.y - s),
            pos2(center.x + s * 0.8, center.y),
            pos2(center.x - s * 0.6, center.y + s),
        ]
    };
    Shape::convex_polygon(points, color, Stroke::NONE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use scripture_core::config::Config;
    use scripture_core::resolve::SetProbe;
    use scripture_core::workspace::Roots;

    fn ws() -> Workspace {
        let files = [
            ("README.md", "# Root\n"),
            ("billing/README.md", "# Billing\n"),
            ("billing/invoice.md", "---\ntags: [money]\n---\n# Invoice\n"),
            ("billing/payments/README.md", "# Payments\n"),
            ("billing/payments/refund.md", "# Refund\n"),
            ("core/README.md", "# Core\n"),
            ("core/entity.md", "# Entity\n"),
            ("glossary.md", "# Glossary\n"),
        ];
        let roots = Roots::from_paths("/r".into(), "/r".into(), "/r".into());
        let probe = SetProbe::new(files.iter().map(|(p, _)| p.to_string()));
        Workspace::from_memory(
            Config::default(),
            roots,
            files
                .iter()
                .map(|(p, t)| (p.to_string(), t.to_string()))
                .collect(),
            &probe,
        )
    }

    fn ids(rows: &[Row]) -> Vec<String> {
        rows.iter()
            .map(|r| format!("{}{}", "  ".repeat(r.depth), r.id))
            .collect()
    }

    #[test]
    fn tree_starts_with_root_and_respects_expansion() {
        let ws = ws();
        let g = Graph::build(&ws);
        let mut expanded = BTreeSet::new();
        assert_eq!(ids(&build_rows(&g, &ws, "", &expanded)), ["root"]);
        expanded.insert(EntityId::new("root"));
        assert_eq!(
            ids(&build_rows(&g, &ws, "", &expanded)),
            ["root", "  billing", "  core", "  glossary"]
        );
        expanded.insert(EntityId::new("billing"));
        let rows = build_rows(&g, &ws, "", &expanded);
        assert_eq!(
            ids(&rows),
            [
                "root",
                "  billing",
                "    billing/invoice",
                "    billing/payments",
                "  core",
                "  glossary"
            ]
        );
        let payments = rows
            .iter()
            .find(|r| r.id.as_str() == "billing/payments")
            .unwrap();
        assert!(payments.has_children && !payments.expanded);
        let invoice = rows
            .iter()
            .find(|r| r.id.as_str() == "billing/invoice")
            .unwrap();
        assert!(!invoice.has_children);
    }

    #[test]
    fn filter_invoice_shows_billing_expanded_then_invoice() {
        let ws = ws();
        let g = Graph::build(&ws);
        let rows = build_rows(&g, &ws, "invoice", &BTreeSet::new());
        assert_eq!(ids(&rows), ["root", "  billing", "    billing/invoice"]);
        assert!(rows[1].expanded && !rows[1].matched);
        assert!(rows[2].matched);
    }

    #[test]
    fn filter_is_case_insensitive_and_covers_titles_and_tags() {
        let ws = ws();
        let g = Graph::build(&ws);
        let rows = build_rows(&g, &ws, "MONEY", &BTreeSet::new());
        assert_eq!(rows.last().unwrap().id.as_str(), "billing/invoice");
        let rows = build_rows(&g, &ws, "refund", &BTreeSet::new());
        assert_eq!(
            ids(&rows),
            [
                "root",
                "  billing",
                "    billing/payments",
                "      billing/payments/refund"
            ]
        );
        assert!(build_rows(&g, &ws, "zzz", &BTreeSet::new()).is_empty());
    }

    #[test]
    fn reveal_expands_ancestors() {
        let ws = ws();
        let g = Graph::build(&ws);
        let mut expanded = BTreeSet::new();
        reveal(&g, &EntityId::new("billing/payments/refund"), &mut expanded);
        let got: Vec<&str> = expanded.iter().map(EntityId::as_str).collect();
        assert_eq!(got, ["billing", "billing/payments", "root"]);
    }
}
