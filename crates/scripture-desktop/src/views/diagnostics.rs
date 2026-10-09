//! The diagnostics panel and its status-bar summary
//! (`scripture/desktop/diagnostics-panel.md`).

use eframe::egui::{self, RichText, Sense, Ui};
use scripture_core::{Diagnostic, Severity};

use super::Action;
use crate::links;
use crate::state::{SeverityFilter, Snapshot};
use crate::theme;

/// Diagnostics passing the severity filter, in snapshot (path, line, code) order.
pub fn filtered<'a>(snap: &'a Snapshot, filter: &SeverityFilter) -> Vec<&'a Diagnostic> {
    snap.diagnostics
        .iter()
        .filter(|d| filter.allows(d.severity))
        .collect()
}

/// Where clicking a diagnostic goes: its entity, and the section containing its line.
pub fn target(
    snap: &Snapshot,
    d: &Diagnostic,
) -> Option<(scripture_core::EntityId, Option<String>)> {
    let id = snap.diagnostic_entity(d)?;
    let anchor = d.line.and_then(|line| {
        snap.ws
            .get(id.as_str())
            .and_then(|e| links::section_anchor_for_line(e, line))
    });
    Some((id, anchor))
}

/// The status-bar summary button. Returns true when clicked.
pub fn summary_button(ui: &mut Ui, snap: &Snapshot, open: bool) -> bool {
    let c = snap.counts;
    let dark = ui.visuals().dark_mode;
    let label = format!(
        "{} error{} · {} warning{} · {} info{}",
        c.errors,
        if c.errors == 1 { "" } else { "s" },
        c.warnings,
        if c.warnings == 1 { "" } else { "s" },
        c.infos,
        if c.infos == 1 { "" } else { "s" },
    );
    let resp = ui
        .scope_builder(egui::UiBuilder::new().sense(Sense::click()), |ui| {
            // Selectable labels would swallow the click.
            ui.style_mut().interaction.selectable_labels = false;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                for (sev, n) in [
                    (Severity::Error, c.errors),
                    (Severity::Warning, c.warnings),
                    (Severity::Info, c.infos),
                ] {
                    let col = theme::severity_color(sev, dark);
                    super::dot(
                        ui,
                        if n == 0 {
                            col.gamma_multiply(0.35)
                        } else {
                            col
                        },
                        4.0,
                    );
                    ui.label(RichText::new(n.to_string()).small().strong());
                    ui.add_space(4.0);
                }
            });
        })
        .response;
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, open, &label));
    let resp = resp
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(format!(
            "{label}\nClick to {} the diagnostics panel",
            if open { "hide" } else { "show" }
        ));
    if resp.hovered() {
        ui.painter().rect_stroke(
            resp.rect.expand(2.0),
            egui::CornerRadius::same(4),
            ui.visuals().widgets.hovered.bg_stroke,
            egui::StrokeKind::Outside,
        );
    }
    resp.clicked()
}

/// The panel body: severity toggles and the list.
pub fn panel(ui: &mut Ui, snap: &Snapshot, filter: &mut SeverityFilter, actions: &mut Vec<Action>) {
    let dark = ui.visuals().dark_mode;
    ui.horizontal(|ui| {
        ui.strong("Diagnostics");
        ui.add_space(12.0);
        let c = snap.counts;
        ui.toggle_value(&mut filter.errors, format!("Errors ({})", c.errors));
        ui.toggle_value(&mut filter.warnings, format!("Warnings ({})", c.warnings));
        ui.toggle_value(&mut filter.infos, format!("Infos ({})", c.infos));
    });
    ui.separator();
    let rows = filtered(snap, filter);
    if rows.is_empty() {
        ui.weak(if snap.diagnostics.is_empty() {
            "No problems found."
        } else {
            "Nothing matches the filter."
        });
        return;
    }
    let row_h = ui.text_style_height(&egui::TextStyle::Body) + 6.0;
    egui::ScrollArea::vertical()
        .id_salt("diagnostics")
        .auto_shrink([false, false])
        .show_rows(ui, row_h, rows.len(), |ui, range| {
            for d in &rows[range] {
                let resp = ui
                    .scope_builder(egui::UiBuilder::new().sense(Sense::click()), |ui| {
                        ui.style_mut().interaction.selectable_labels = false;
                        ui.set_min_height(row_h);
                        ui.horizontal(|ui| {
                            super::dot(ui, theme::severity_color(d.severity, dark), 4.0);
                            ui.label(
                                RichText::new(format!("{} {}", d.code, d.name))
                                    .monospace()
                                    .weak(),
                            );
                            let loc = match (&d.path, d.line) {
                                (Some(p), Some(l)) => format!("{p}:{l}"),
                                (Some(p), None) => p.clone(),
                                _ => String::new(),
                            };
                            let mut msg = d.message.clone();
                            if let Some(h) = &d.hint {
                                msg.push_str(&format!(" ({h})"));
                            }
                            ui.add(egui::Label::new(msg).truncate());
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(RichText::new(loc).monospace().small().weak());
                                },
                            );
                        });
                    })
                    .response;
                let label = format!(
                    "{} {} {}",
                    super::severity_name(d.severity),
                    d.code,
                    d.message
                );
                resp.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &label)
                });
                if resp
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                    && let Some((id, anchor)) = target(snap, d)
                {
                    actions.push(Action::Navigate(id, anchor));
                }
            }
        });
}
