//! Pending changes against the lock (`scripture/desktop/changes-view.md`), grouped by
//! change set with each set's merge status when `scripture sets` is available.

use std::collections::HashMap;
use std::sync::Arc;

use eframe::egui::{self, Align2, FontId, RichText, Sense, Ui, vec2};
use scripture_core::diff::{EntityDiff, FieldChangeKind, SectionChangeKind, diff_texts};
use scripture_core::status::{Change, ChangeKind, is_report_only};
use scripture_core::{Digest, EntityId};

use super::Action;
use crate::sets::{self, ChangeSet, Grouping, SetGroup, SetsStatus};
use crate::state::{BlobState, Mode, Snapshot};
use crate::theme;

/// The heading of the group for pending changes that no change set names.
pub const UNGROUPED_TITLE: &str = "Not yet in a change set (uncommitted or unmerged edits)";
/// Spec updates listed per set before "+n more".
const MAX_UPDATES: usize = 5;
/// Characters of an update's subject shown in the list.
const SUBJECT_CHARS: usize = 44;

type DiffKey = (Option<Digest>, Option<Digest>);

/// Per-view cache: computed diffs keyed by (old digest, new digest).
#[derive(Default)]
pub struct ChangesState {
    diffs: HashMap<EntityId, (DiffKey, Arc<EntityDiff>)>,
}

/// Display order of change groups.
pub fn group_rank(kind: &ChangeKind) -> u8 {
    match kind {
        ChangeKind::Added => 0,
        ChangeKind::Modified => 1,
        ChangeKind::Renamed { .. } => 2,
        ChangeKind::Removed => 3,
    }
}

pub fn group_title(kind: &ChangeKind) -> &'static str {
    match kind {
        ChangeKind::Added => "Added",
        ChangeKind::Modified => "Modified",
        ChangeKind::Renamed { .. } => "Renamed",
        ChangeKind::Removed => "Removed",
    }
}

/// Changes in display order: grouped by kind, then by id.
pub fn ordered(snap: &Snapshot) -> Vec<&Change> {
    let mut v: Vec<&Change> = snap.status.changes.iter().collect();
    v.sort_by(|a, b| (group_rank(&a.kind), &a.id).cmp(&(group_rank(&b.kind), &b.id)));
    v
}

#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut Ui,
    snap: &Snapshot,
    selected: Option<&EntityId>,
    blobs: &HashMap<Digest, BlobState>,
    sets: &SetsStatus,
    st: &mut ChangesState,
    actions: &mut Vec<Action>,
    blob_requests: &mut Vec<Digest>,
) {
    if let Some(err) = &snap.lock_error {
        ui.add_space(24.0);
        ui.vertical_centered(|ui| {
            ui.label(RichText::new("The lock file could not be read").strong());
            ui.weak(err);
        });
        return;
    }
    let changes = ordered(snap);
    if changes.is_empty() {
        empty_state(ui, snap);
        return;
    }
    let grouping = match sets {
        SetsStatus::Ready(list) => Some(sets::group(&changes, list)),
        _ => None,
    };
    let first = grouping
        .as_ref()
        .and_then(Grouping::first)
        .unwrap_or(changes[0]);
    let selected = selected
        .and_then(|s| changes.iter().find(|c| &c.id == s).copied())
        .unwrap_or(first);
    egui::Panel::left("changes-list")
        .resizable(true)
        .default_size(320.0)
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("changes-list-scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    match (&grouping, sets) {
                        (Some(g), _) => grouped_list(ui, snap, g, &selected.id, actions),
                        (None, status) => {
                            ui.add_space(6.0);
                            status_line(ui, status);
                            flat_list(ui, snap, &changes, &selected.id, actions);
                        }
                    }
                    ui.add_space(8.0);
                });
        });
    egui::CentralPanel::default().show(ui, |ui| {
        detail(ui, snap, selected, blobs, st, actions, blob_requests)
    });
}

/// Today's list: grouped by kind, then by id.
fn flat_list(
    ui: &mut Ui,
    snap: &Snapshot,
    changes: &[&Change],
    selected: &EntityId,
    actions: &mut Vec<Action>,
) {
    let mut last_group = None;
    for c in changes {
        let rank = group_rank(&c.kind);
        if last_group != Some(rank) {
            last_group = Some(rank);
            ui.add_space(8.0);
            let n = changes
                .iter()
                .filter(|x| group_rank(&x.kind) == rank)
                .count();
            super::section_label(ui, &format!("{} ({n})", group_title(&c.kind)));
        }
        list_row(ui, snap, c, &c.id == selected, actions);
    }
}

/// The one muted line above the flat list while merge status is unknown.
fn status_line(ui: &mut Ui, status: &SetsStatus) {
    let text = match status {
        // Static text: a spinner would repaint continuously.
        SetsStatus::Checking => "Checking merge status…".to_string(),
        SetsStatus::Unavailable(u) => u.message(),
        SetsStatus::Ready(_) => return,
    };
    let resp = ui.label(RichText::new(text).small().weak());
    if let SetsStatus::Unavailable(u) = status
        && let Some(detail) = u.detail()
    {
        resp.on_hover_text(detail.to_string());
    }
}

/// Pending changes under one header per change set, then the ones no set names.
fn grouped_list(
    ui: &mut Ui,
    snap: &Snapshot,
    g: &Grouping<'_>,
    selected: &EntityId,
    actions: &mut Vec<Action>,
) {
    if g.sets.is_empty() {
        ui.add_space(6.0);
        ui.label(
            RichText::new("No change sets on the base branch yet.")
                .small()
                .weak(),
        );
    }
    for set in &g.sets {
        ui.add_space(8.0);
        set_group(ui, snap, set, selected, actions);
    }
    if !g.ungrouped.is_empty() {
        ui.add_space(10.0);
        super::section_label(ui, &format!("{UNGROUPED_TITLE} ({})", g.ungrouped.len()));
        for c in &g.ungrouped {
            list_row(ui, snap, c, &c.id == selected, actions);
        }
    }
}

fn set_group(
    ui: &mut Ui,
    snap: &Snapshot,
    g: &SetGroup<'_>,
    selected: &EntityId,
    actions: &mut Vec<Action>,
) {
    let set = g.set;
    let dark = ui.visuals().dark_mode;
    egui::Frame::new()
        .fill(ui.visuals().faint_bg_color)
        .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
        .corner_radius(egui::CornerRadius::same(6))
        .inner_margin(egui::Margin::same(6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(set.short_key()).monospace().strong())
                    .on_hover_text(format!("Change set {}\nBranch {}", set.set, set.branch));
                if let Some(pr) = &set.pr {
                    let label = format!("#{}", pr.number);
                    match pr.web_url() {
                        // An external link: egui asks the platform to open the browser.
                        Some(url) => {
                            ui.hyperlink_to(label, url);
                        }
                        None => {
                            ui.label(label);
                        }
                    }
                }
                let n = set.documents.len();
                ui.weak(RichText::new(format!("{n} doc{}", if n == 1 { "" } else { "s" })).small());
            });
            if !set.status.is_empty() {
                ui.label(RichText::new(&set.status).color(status_color(ui, set, dark)));
            }
            for u in set.updates.iter().take(MAX_UPDATES) {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(u.short_sha()).monospace().small().weak())
                        .on_hover_text(&u.sha);
                    ui.label(RichText::new(sets::truncate(&u.subject, SUBJECT_CHARS)).small())
                        .on_hover_text(&u.subject);
                });
            }
            if set.updates.len() > MAX_UPDATES {
                ui.weak(
                    RichText::new(format!(
                        "+{} more spec updates",
                        set.updates.len() - MAX_UPDATES
                    ))
                    .small(),
                );
            }
            if !g.elsewhere.is_empty() {
                ui.label(
                    RichText::new(format!(
                        "Not pending in this checkout: {}",
                        g.elsewhere.join(", ")
                    ))
                    .small()
                    .weak(),
                );
            }
            if !g.changes.is_empty() {
                ui.add_space(4.0);
                for c in &g.changes {
                    list_row(ui, snap, c, &c.id == selected, actions);
                }
            }
        });
}

/// Colours a set's status line (display only): ready in green, held or failing in amber.
fn status_color(ui: &Ui, set: &ChangeSet, dark: bool) -> egui::Color32 {
    let s = set.status.as_str();
    if s.starts_with("open: ready") {
        theme::added_color(dark)
    } else if s.starts_with("held")
        || s.contains("conflict")
        || s.contains("failing")
        || s.contains("failed")
    {
        theme::warning_color(dark)
    } else {
        ui.visuals().text_color()
    }
}

fn empty_state(ui: &mut Ui, snap: &Snapshot) {
    ui.add_space(48.0);
    ui.vertical_centered(|ui| {
        ui.set_max_width(520.0);
        ui.label(RichText::new("No pending changes").heading());
        ui.add_space(8.0);
        ui.label(
            "Pending changes are spec edits that the code doesn't implement yet: the difference \
             between the entities on disk and what scripture.lock records as implemented.",
        );
        ui.add_space(6.0);
        ui.label(format!("{} entities are in sync.", snap.status.in_sync));
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.weak("After editing specs, run");
            ui.code("scripture apply");
            ui.weak("to implement them.");
        });
    });
}

fn list_row(ui: &mut Ui, snap: &Snapshot, c: &Change, selected: bool, actions: &mut Vec<Action>) {
    let dark = ui.visuals().dark_mode;
    let e = snap.ws.get(c.id.as_str());
    let resp = ui
        .horizontal(|ui| {
            match e {
                Some(e) => {
                    super::kind_badge(ui, &e.kind, 16.0);
                }
                None => ui.add_space(16.0),
            }
            let label = e
                .map(|e| e.title.clone())
                .unwrap_or_else(|| c.id.to_string());
            let mut text = RichText::new(label);
            if c.is_removal() {
                text = text.strikethrough();
            }
            let r =
                ui.add(egui::Button::selectable(selected, text).right_text(change_marker(c, dark)));
            if c.cosmetic {
                ui.label(RichText::new("cosmetic").small().weak())
                    .on_hover_text("Formatting-only change");
            }
            if is_report_only(c, &snap.ws.config) {
                ui.label(
                    RichText::new("report-only")
                        .small()
                        .color(theme::warning_color(dark)),
                )
                .on_hover_text("Removals are reported but never sent to an agent");
            }
            r
        })
        .inner;
    if resp.on_hover_text(c.id.as_str()).clicked() {
        actions.push(Action::SelectChange(c.id.clone()));
    }
}

fn change_marker(c: &Change, dark: bool) -> RichText {
    let (s, col) = match c.kind {
        ChangeKind::Added => ("A", theme::added_color(dark)),
        ChangeKind::Modified => ("M", theme::warning_color(dark)),
        ChangeKind::Renamed { .. } => ("R", theme::info_color(dark)),
        ChangeKind::Removed => ("D", theme::error_color(dark)),
    };
    RichText::new(s).monospace().strong().color(col)
}

/// Old content for a change: `Ok(None)` for additions, `Err(state)` while unavailable.
enum Old<'a> {
    None,
    Text(&'a str),
    Loading,
    Unavailable,
}

fn old_text<'a>(
    c: &Change,
    blobs: &'a HashMap<Digest, BlobState>,
    requests: &mut Vec<Digest>,
) -> Old<'a> {
    if matches!(c.kind, ChangeKind::Added) {
        return Old::None;
    }
    let Some(locked) = &c.locked else {
        return Old::None;
    };
    if !c.previous_available {
        return Old::Unavailable;
    }
    match blobs.get(&locked.digest) {
        None => {
            requests.push(locked.digest);
            Old::Loading
        }
        Some(BlobState::Requested) => Old::Loading,
        Some(BlobState::Ready(Some(t))) => Old::Text(t),
        Some(BlobState::Ready(None)) => Old::Unavailable,
    }
}

fn detail(
    ui: &mut Ui,
    snap: &Snapshot,
    c: &Change,
    blobs: &HashMap<Digest, BlobState>,
    st: &mut ChangesState,
    actions: &mut Vec<Action>,
    requests: &mut Vec<Digest>,
) {
    let dark = ui.visuals().dark_mode;
    let current = c
        .path
        .as_deref()
        .and_then(|p| snap.ws.by_path(p))
        .or_else(|| snap.ws.get(c.id.as_str()));
    ui.horizontal(|ui| {
        ui.label(RichText::new(c.id.as_str()).monospace().strong().size(16.0));
        ui.label(change_marker(c, dark));
        ui.weak(c.kind.label());
        if c.cosmetic {
            super::pill(ui, "cosmetic", ui.visuals().weak_text_color());
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if current.is_some() && ui.button("View entity").clicked() {
                actions.push(Action::Navigate(c.id.clone(), None));
                actions.push(Action::SetMode(Mode::Docs));
            }
        });
    });
    ui.horizontal_wrapped(|ui| {
        ui.weak(
            RichText::new(snap.ws.repo_path(c.display_path()))
                .monospace()
                .small(),
        );
        if let ChangeKind::Renamed { from } = &c.kind {
            ui.weak(format!("renamed from `{from}`"));
        }
    });
    ui.separator();
    let old = old_text(c, blobs, requests);
    let old_str = match old {
        Old::Loading => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.weak("Loading the previous version…");
            });
            return;
        }
        Old::Unavailable => {
            ui.label(
                RichText::new("previous version unavailable").color(theme::warning_color(dark)),
            );
            ui.weak("The locked content is not in this repository's git history, so no diff can be shown.");
            return;
        }
        Old::None => None,
        Old::Text(t) => Some(t),
    };
    let key: DiffKey = (
        c.locked
            .as_ref()
            .filter(|_| old_str.is_some())
            .map(|l| l.digest),
        current.map(|e| e.digest),
    );
    let diff = match st.diffs.get(&c.id) {
        Some((k, d)) if *k == key => d.clone(),
        _ => {
            let old_path = c.locked.as_ref().map(|l| l.path.as_str()).unwrap_or("");
            let d = Arc::new(diff_texts(
                old_str.map(|t| (old_path, t)),
                current.map(|e| (e.path.as_str(), &*e.source)),
            ));
            st.diffs.insert(c.id.clone(), (key, d.clone()));
            d
        }
    };
    summary(ui, &diff, dark);
    ui.add_space(6.0);
    unified(ui, &diff.unified, dark);
}

fn summary(ui: &mut Ui, d: &EntityDiff, dark: bool) {
    let add = theme::added_color(dark);
    let del = theme::error_color(dark);
    let modc = theme::warning_color(dark);
    if d.frontmatter.is_empty() && d.relations.is_empty() && d.sections.is_empty() {
        ui.weak("No semantic changes (text only).");
        return;
    }
    egui::Grid::new("change-summary")
        .num_columns(2)
        .spacing([12.0, 4.0])
        .show(ui, |ui| {
            if !d.relations.is_empty() {
                super::section_label(ui, "relations");
                ui.vertical(|ui| {
                    for r in &d.relations {
                        let (sign, col) = if r.added { ("+", add) } else { ("-", del) };
                        ui.label(
                            RichText::new(format!("{sign} {} {}", r.kind.key(), r.target))
                                .color(col),
                        );
                    }
                });
                ui.end_row();
            }
            if !d.sections.is_empty() {
                super::section_label(ui, "sections");
                ui.vertical(|ui| {
                    for s in &d.sections {
                        let (sign, col) = match s.change {
                            SectionChangeKind::Added => ("+", add),
                            SectionChangeKind::Removed => ("-", del),
                            SectionChangeKind::Modified => ("~", modc),
                        };
                        ui.label(RichText::new(format!("{sign} {}", s.key)).color(col));
                    }
                });
                ui.end_row();
            }
            if !d.frontmatter.is_empty() {
                super::section_label(ui, "frontmatter");
                ui.vertical(|ui| {
                    for f in &d.frontmatter {
                        let (text, col) = match &f.change {
                            FieldChangeKind::Added { value } => {
                                (format!("+ {}: {value}", f.key), add)
                            }
                            FieldChangeKind::Removed { value } => {
                                (format!("- {}: {value}", f.key), del)
                            }
                            FieldChangeKind::Changed { old, new } => {
                                (format!("~ {}: {old} -> {new}", f.key), modc)
                            }
                        };
                        ui.label(RichText::new(text).color(col));
                    }
                });
                ui.end_row();
            }
        });
}

fn unified(ui: &mut Ui, text: &str, dark: bool) {
    let lines: Vec<&str> = text.lines().collect();
    if lines.is_empty() {
        ui.weak("No textual changes.");
        return;
    }
    let font = FontId::monospace(12.5);
    let row_h = ui.fonts_mut(|f| f.row_height(&font)) + 2.0;
    let char_w = ui.fonts_mut(|f| f.glyph_width(&font, 'M'));
    let longest = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0) as f32;
    let text_color = ui.visuals().text_color();
    let weak = ui.visuals().weak_text_color();
    egui::Frame::new()
        .fill(ui.visuals().extreme_bg_color)
        .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
        .corner_radius(egui::CornerRadius::same(6))
        .inner_margin(egui::Margin::same(6))
        .show(ui, |ui| {
            egui::ScrollArea::both()
                .id_salt("unified-diff")
                .auto_shrink([false, false])
                .show_rows(ui, row_h, lines.len(), |ui, range| {
                    let width = (longest * char_w + 24.0).max(ui.available_width());
                    for line in &lines[range] {
                        let (rect, _) = ui.allocate_exact_size(vec2(width, row_h), Sense::hover());
                        let (bg, fg) = if line.starts_with("+++") || line.starts_with("---") {
                            (None, weak)
                        } else if line.starts_with('+') {
                            (Some(theme::diff_bg(true, dark)), theme::added_color(dark))
                        } else if line.starts_with('-') {
                            (Some(theme::diff_bg(false, dark)), theme::error_color(dark))
                        } else if line.starts_with("@@") {
                            (None, theme::info_color(dark))
                        } else {
                            (None, text_color)
                        };
                        if let Some(bg) = bg {
                            ui.painter().rect_filled(rect, 0.0, bg);
                        }
                        ui.painter().text(
                            rect.left_center() + vec2(4.0, 0.0),
                            Align2::LEFT_CENTER,
                            *line,
                            font.clone(),
                            fg,
                        );
                    }
                });
        });
}
