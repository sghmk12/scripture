//! The Docs-mode page for one entity (`scripture/desktop/entity-view.md`).

use std::collections::HashMap;
use std::sync::Arc;

use eframe::egui::{self, RichText, Ui};
use egui_commonmark::{CommonMarkCache, CommonMarkViewer};
use scripture_core::graph::EdgeKind;
use scripture_core::model::{Entity, RelationKind, Status};
use scripture_core::{Digest, EntityId};

use super::Action;
use crate::links::{self, LinkAction, PreparedBody};
use crate::nav::Location;
use crate::state::{ScrollRequest, Snapshot, ToastKind};
use crate::theme;

/// Per-view caches for Docs mode.
#[derive(Default)]
pub struct DocsState {
    pub md_cache: CommonMarkCache,
    prepared: HashMap<EntityId, (Digest, Arc<PreparedBody>)>,
    /// Anchor scroll still being applied (re-applied for a few frames so layout
    /// passes that are discarded don't lose it).
    pending_anchor: Option<(String, u8)>,
    /// Scroll to the top on the next frame.
    pending_top: bool,
}

impl DocsState {
    /// The prepared body for an entity, cached per `(id, digest)`.
    pub fn prepared(&mut self, snap: &Snapshot, e: &Entity) -> Arc<PreparedBody> {
        if let Some((digest, p)) = self.prepared.get(&e.id)
            && *digest == e.digest
        {
            return p.clone();
        }
        let p = Arc::new(links::prepare(
            e,
            &snap.ws.roots.repo_root,
            &snap.ws.roots.spec_root,
        ));
        self.prepared.insert(e.id.clone(), (e.digest, p.clone()));
        p
    }

    /// Drops cached bodies whose entity changed or disappeared.
    pub fn retain_current(&mut self, snap: &Snapshot) {
        self.prepared.retain(|id, (digest, _)| {
            snap.ws
                .get(id.as_str())
                .is_some_and(|e| e.digest == *digest)
        });
    }

    pub fn request_scroll(&mut self, req: ScrollRequest) {
        match req {
            ScrollRequest::Top => {
                self.pending_top = true;
                self.pending_anchor = None;
            }
            ScrollRequest::Anchor(a) => {
                self.pending_top = false;
                self.pending_anchor = Some((a, 3));
            }
        }
    }
}

pub fn show(
    ui: &mut Ui,
    snap: &Snapshot,
    loc: &Location,
    docs: &mut DocsState,
    actions: &mut Vec<Action>,
) {
    let Some(e) = snap.ws.get(loc.id.as_str()) else {
        ui.centered_and_justified(|ui| ui.weak(format!("`{}` is not in the workspace", loc.id)));
        return;
    };
    let prepared = docs.prepared(snap, e);
    let mut area = egui::ScrollArea::vertical()
        .id_salt(("docs", e.id.as_str()))
        .auto_shrink([false, false]);
    if std::mem::take(&mut docs.pending_top) {
        area = area.vertical_scroll_offset(0.0);
    }
    area.show(ui, |ui| {
        centered_column(ui, theme::CONTENT_MAX_WIDTH, |ui| {
            ui.add_space(18.0);
            header_card(ui, snap, e, actions);
            ui.add_space(10.0);
            if e.title_line.is_none() {
                ui.heading(RichText::new(&e.title).strong());
            }
            body(ui, docs, &prepared, actions);
            ui.add_space(24.0);
            footer(ui, snap, e, actions);
            ui.add_space(32.0);
        });
    });
}

/// Lays out `add` in a column of at most `max_width`, centred horizontally.
fn centered_column(ui: &mut Ui, max_width: f32, add: impl FnOnce(&mut Ui)) {
    let avail = ui.available_width();
    let width = avail.min(max_width) - 32.0;
    let pad = ((avail - width) / 2.0).max(16.0);
    ui.horizontal(|ui| {
        ui.add_space(pad);
        ui.vertical(|ui| {
            ui.set_width(width.max(100.0));
            add(ui);
        });
    });
}

fn body(ui: &mut Ui, docs: &mut DocsState, prepared: &PreparedBody, actions: &mut Vec<Action>) {
    let cache = &mut docs.md_cache;
    if let Some((anchor, frames)) = docs.pending_anchor.as_mut() {
        *cache.scroll_to_id_target_mut() = Some(anchor.clone());
        *frames -= 1;
        if *frames == 0 {
            docs.pending_anchor = None;
        } else {
            ui.ctx().request_repaint();
        }
    }
    cache.link_hooks_clear();
    for dest in prepared.hooks.keys() {
        cache.add_link_hook(dest.clone());
    }
    let max_w = ui.available_width() as usize;
    CommonMarkViewer::new()
        .enable_scroll_to_heading(true)
        .default_implicit_uri_scheme(prepared.image_base.clone())
        .max_image_width(Some(max_w))
        .show(ui, cache, &prepared.text);
    for (dest, action) in &prepared.hooks {
        if cache.get_link_hook(dest) == Some(true) {
            actions.push(match action {
                LinkAction::Navigate(l) => Action::Navigate(l.id.clone(), l.anchor.clone()),
                LinkAction::OpenFile { repo_path, line } => Action::OpenRepoPath {
                    repo_path: repo_path.clone(),
                    line: *line,
                },
                LinkAction::Broken(reason) => {
                    Action::Toast(ToastKind::Warning, format!("Broken link: {reason}"))
                }
            });
        }
    }
    // An in-page anchor link was clicked: egui_commonmark scrolls on the next pass.
    if cache.scroll_to_id_target().is_some() {
        ui.ctx().request_repaint();
    }
}

fn header_card(ui: &mut Ui, snap: &Snapshot, e: &Entity, actions: &mut Vec<Action>) {
    let dark = ui.visuals().dark_mode;
    let stroke = ui.visuals().widgets.noninteractive.bg_stroke;
    egui::Frame::new()
        .fill(ui.visuals().faint_bg_color.gamma_multiply(1.0))
        .stroke(stroke)
        .corner_radius(egui::CornerRadius::same(10))
        .inner_margin(egui::Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                super::kind_badge(ui, &e.kind, 20.0);
                super::pill(ui, &e.kind, theme::kind_fg(ui, &e.kind));
                match e.status {
                    Status::Active => {}
                    Status::Draft => {
                        super::pill(ui, "draft", ui.visuals().weak_text_color());
                    }
                    Status::Deprecated => {
                        super::pill(ui, "deprecated", theme::warning_color(dark));
                    }
                }
                if let Some(&i) = snap.pending.get(&e.id) {
                    let c = &snap.status.changes[i];
                    let label = format!(
                        "pending: {}{}",
                        c.kind.label(),
                        if c.cosmetic { " (cosmetic)" } else { "" }
                    );
                    if super::pill(ui, &label, theme::info_color(dark))
                        .interact(egui::Sense::click())
                        .on_hover_text("Show in Changes")
                        .clicked()
                    {
                        actions.push(Action::SelectChange(e.id.clone()));
                    }
                }
                let counts = snap.counts_for(e.id.as_str());
                if counts.total() > 0 {
                    ui.add_space(4.0);
                    super::severity_counts(ui, counts, false);
                }
            });
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(e.id.as_str()).monospace().strong());
                ui.label(RichText::new("·").weak());
                let repo_path = snap.ws.repo_path(&e.path);
                if ui
                    .link(RichText::new(&repo_path).monospace().small())
                    .on_hover_text("Open in editor")
                    .clicked()
                {
                    actions.push(Action::OpenRepoPath {
                        repo_path,
                        line: Some(1),
                    });
                }
            });
            if let Some(summary) = &e.summary
                && e.title_line.is_none()
            {
                ui.label(RichText::new(summary).weak());
            }
            let has_relations = !e.relations.is_empty();
            let lock_code = snap
                .lock
                .as_ref()
                .and_then(|l| l.get(e.id.as_str()))
                .map(|l| &l.code);
            let has_details = has_relations
                || !e.code.is_empty()
                || lock_code.is_some_and(|c| !c.is_empty())
                || !e.owners.is_empty()
                || !e.tags.is_empty();
            if !has_details {
                return;
            }
            ui.add_space(6.0);
            ui.separator();
            egui::Grid::new(("header-grid", e.id.as_str()))
                .num_columns(2)
                .spacing([12.0, 6.0])
                .show(ui, |ui| {
                    for kind in RelationKind::ALL {
                        let rels: Vec<_> = e.relations_of(kind).collect();
                        if rels.is_empty() {
                            continue;
                        }
                        super::section_label(ui, kind.key());
                        ui.horizontal_wrapped(|ui| {
                            for r in rels {
                                match &r.target {
                                    Some(t) => {
                                        let target = snap.ws.get(t.as_str());
                                        let label =
                                            target.map(|x| x.title.as_str()).unwrap_or(t.as_str());
                                        let tip = format!(
                                            "{} `{}` ({})",
                                            kind.key(),
                                            t,
                                            target.map(|x| x.kind.as_str()).unwrap_or("?")
                                        );
                                        if super::entity_chip(
                                            ui,
                                            label,
                                            target.map(|x| x.kind.as_str()),
                                            &tip,
                                            true,
                                        )
                                        .clicked()
                                        {
                                            actions.push(Action::Navigate(t.clone(), None));
                                        }
                                    }
                                    None => {
                                        let tip = format!(
                                            "Unresolved {} reference `{}`",
                                            kind.key(),
                                            r.raw
                                        );
                                        super::entity_chip(ui, &r.raw, None, &tip, false);
                                    }
                                }
                            }
                        });
                        ui.end_row();
                    }
                    if !e.code.is_empty() {
                        super::section_label(ui, "code");
                        ui.horizontal_wrapped(|ui| code_chips(ui, snap, &e.code, actions));
                        ui.end_row();
                    }
                    if let Some(code) = lock_code.filter(|c| !c.is_empty() && **c != e.code) {
                        super::section_label(ui, "locked code");
                        ui.horizontal_wrapped(|ui| code_chips(ui, snap, code, actions));
                        ui.end_row();
                    }
                    if !e.owners.is_empty() {
                        super::section_label(ui, "owners");
                        ui.label(e.owners.join(", "));
                        ui.end_row();
                    }
                    if !e.tags.is_empty() {
                        super::section_label(ui, "tags");
                        ui.horizontal_wrapped(|ui| {
                            for t in &e.tags {
                                super::pill(ui, &format!("#{t}"), ui.visuals().text_color());
                            }
                        });
                        ui.end_row();
                    }
                });
        });
}

fn code_chips(ui: &mut Ui, snap: &Snapshot, globs: &[String], actions: &mut Vec<Action>) {
    for g in globs {
        let resp = ui.add(
            egui::Button::new(RichText::new(g).monospace().small())
                .corner_radius(egui::CornerRadius::same(6)),
        );
        let base = links::glob_base(g);
        let repo_path = format!("{}{}", snap.ws.roots.code_prefix, base);
        let repo_path = repo_path.trim_end_matches('/').to_string();
        if resp
            .on_hover_text(format!(
                "Open `{}`",
                if repo_path.is_empty() {
                    "."
                } else {
                    &repo_path
                }
            ))
            .clicked()
        {
            actions.push(Action::OpenRepoPath {
                repo_path,
                line: None,
            });
        }
    }
}

fn chips(ui: &mut Ui, snap: &Snapshot, ids: &[EntityId], actions: &mut Vec<Action>) {
    ui.horizontal_wrapped(|ui| {
        for id in ids {
            let target = snap.ws.get(id.as_str());
            let label = target.map(|x| x.title.as_str()).unwrap_or(id.as_str());
            if super::entity_chip(
                ui,
                label,
                target.map(|x| x.kind.as_str()),
                id.as_str(),
                true,
            )
            .clicked()
            {
                actions.push(Action::Navigate(id.clone(), None));
            }
        }
    });
}

fn footer(ui: &mut Ui, snap: &Snapshot, e: &Entity, actions: &mut Vec<Action>) {
    let g = &snap.graph;
    let ancestors = g.ancestors(e.id.as_str());
    let descendants: Vec<EntityId> = g
        .incoming(e.id.as_str())
        .iter()
        .filter(|x| x.kind == EdgeKind::Extends)
        .map(|x| x.from.clone())
        .collect();
    let children = g.children(e.id.as_str());
    let incoming = g.incoming(e.id.as_str());
    if ancestors.is_empty() && descendants.is_empty() && children.is_empty() && incoming.is_empty()
    {
        return;
    }
    ui.separator();
    ui.add_space(6.0);
    egui::Grid::new(("footer-grid", e.id.as_str()))
        .num_columns(2)
        .spacing([12.0, 8.0])
        .show(ui, |ui| {
            if !ancestors.is_empty() || !descendants.is_empty() {
                super::section_label(ui, "inheritance");
                ui.horizontal_wrapped(|ui| {
                    for a in ancestors.iter().rev() {
                        let target = snap.ws.get(a.as_str());
                        let label = target.map(|x| x.title.as_str()).unwrap_or(a.as_str());
                        if super::entity_chip(
                            ui,
                            label,
                            target.map(|x| x.kind.as_str()),
                            a.as_str(),
                            true,
                        )
                        .clicked()
                        {
                            actions.push(Action::Navigate(a.clone(), None));
                        }
                        ui.label(RichText::new("›").weak());
                    }
                    ui.label(RichText::new(&e.title).strong());
                    if !descendants.is_empty() {
                        ui.label(RichText::new("›").weak());
                        for d in &descendants {
                            let target = snap.ws.get(d.as_str());
                            let label = target.map(|x| x.title.as_str()).unwrap_or(d.as_str());
                            if super::entity_chip(
                                ui,
                                label,
                                target.map(|x| x.kind.as_str()),
                                d.as_str(),
                                true,
                            )
                            .clicked()
                            {
                                actions.push(Action::Navigate(d.clone(), None));
                            }
                        }
                    }
                });
                ui.end_row();
            }
            if !children.is_empty() {
                super::section_label(ui, "children");
                chips(ui, snap, children, actions);
                ui.end_row();
            }
            for (kind, label) in [
                (EdgeKind::Extends, "extended by"),
                (EdgeKind::Implements, "implemented by"),
                (EdgeKind::Uses, "used by"),
                (EdgeKind::References, "referenced by"),
            ] {
                let ids: Vec<EntityId> = incoming
                    .iter()
                    .filter(|x| x.kind == kind)
                    .map(|x| x.from.clone())
                    .collect();
                if ids.is_empty() {
                    continue;
                }
                super::section_label(ui, label);
                chips(ui, snap, &ids, actions);
                ui.end_row();
            }
        });
}
