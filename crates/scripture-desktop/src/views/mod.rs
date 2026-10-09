//! The views. Each view renders from the snapshot and reports user intents as
//! [`Action`]s, which the app applies after the frame's UI has been built.

pub mod changes;
pub mod diagnostics;
pub mod entity;
pub mod graph;
pub mod quick_open;
pub mod sidebar;

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Response, RichText, Sense, Stroke, StrokeKind, Ui,
    vec2,
};
use scripture_core::{EntityId, Severity};

use crate::state::{DiagCounts, Mode, ToastKind};
use crate::theme;

/// A user intent produced while rendering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Navigate(EntityId, Option<String>),
    /// Open a repository-relative path (in the editor, else the OS handler).
    OpenRepoPath {
        repo_path: String,
        line: Option<u32>,
    },
    Toast(ToastKind, String),
    Back,
    Forward,
    Reload,
    SetMode(Mode),
    OpenQuick,
    ToggleDiagnostics,
    SelectChange(EntityId),
    /// Select in the graph without leaving it.
    GraphSelect(EntityId),
    OpenWorkspace(std::path::PathBuf),
    PickFolder,
    CloseWorkspace,
}

/// Paints a square kind badge (coloured tile with the kind's letter).
pub fn kind_badge(ui: &mut Ui, kind: &str, size: f32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    paint_kind_badge(ui, rect, kind);
    resp.on_hover_text(kind.to_string())
}

pub fn paint_kind_badge(ui: &Ui, rect: egui::Rect, kind: &str) {
    let fg = theme::kind_fg(ui, kind);
    let dark = ui.visuals().dark_mode;
    let fill = fg.gamma_multiply(if dark { 0.22 } else { 0.13 });
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(4), fill);
    p.rect_stroke(
        rect,
        CornerRadius::same(4),
        Stroke::new(1.0, fg.gamma_multiply(0.6)),
        StrokeKind::Inside,
    );
    let letter = theme::kind_letter(kind);
    let size = if letter.chars().count() > 1 {
        rect.height() * 0.5
    } else {
        rect.height() * 0.62
    };
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        letter,
        FontId::proportional(size),
        fg,
    );
}

/// A rounded "pill" label (kind, status, markers).
pub fn pill(ui: &mut Ui, text: &str, fg: Color32) -> Response {
    let dark = ui.visuals().dark_mode;
    egui::Frame::new()
        .fill(fg.gamma_multiply(if dark { 0.2 } else { 0.1 }))
        .stroke(Stroke::new(1.0, fg.gamma_multiply(0.45)))
        .corner_radius(CornerRadius::same(9))
        .inner_margin(egui::Margin::symmetric(8, 1))
        .show(ui, |ui| ui.label(RichText::new(text).color(fg).size(12.5)))
        .inner
}

/// A clickable chip for an entity reference. Unresolved references are struck
/// through in the error colour and are not clickable.
pub fn entity_chip(
    ui: &mut Ui,
    label: &str,
    kind: Option<&str>,
    tooltip: &str,
    resolved: bool,
) -> Response {
    let dark = ui.visuals().dark_mode;
    let (fg, text) = if resolved {
        let fg = kind
            .map(|k| theme::kind_fg(ui, k))
            .unwrap_or(ui.visuals().hyperlink_color);
        (fg, RichText::new(label).color(fg))
    } else {
        let fg = theme::error_color(dark);
        (fg, RichText::new(label).color(fg).strikethrough())
    };
    let button = egui::Button::new(text.size(13.0))
        .fill(fg.gamma_multiply(if dark { 0.14 } else { 0.07 }))
        .stroke(Stroke::new(1.0, fg.gamma_multiply(0.35)))
        .corner_radius(CornerRadius::same(10))
        .sense(if resolved {
            Sense::click()
        } else {
            Sense::hover()
        });
    let resp = ui.add(button);
    let resp = if resolved {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    };
    resp.on_hover_text(tooltip.to_string())
}

/// A small filled dot.
pub fn dot(ui: &mut Ui, color: Color32, radius: f32) -> Response {
    let (rect, resp) =
        ui.allocate_exact_size(vec2(radius * 2.0 + 2.0, radius * 2.0 + 2.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), radius, color);
    resp
}

/// `● 2  ● 5  ● 1` severity counts (only non-zero ones unless `all`).
pub fn severity_counts(ui: &mut Ui, counts: DiagCounts, all: bool) {
    let dark = ui.visuals().dark_mode;
    for (sev, n) in [
        (Severity::Error, counts.errors),
        (Severity::Warning, counts.warnings),
        (Severity::Info, counts.infos),
    ] {
        if n == 0 && !all {
            continue;
        }
        let c = theme::severity_color(sev, dark);
        dot(ui, if n == 0 { c.gamma_multiply(0.35) } else { c }, 4.0);
        ui.label(RichText::new(n.to_string()).color(if n == 0 {
            ui.visuals().weak_text_color()
        } else {
            c
        }));
    }
}

/// A weak, small caps-like section label.
pub fn section_label(ui: &mut Ui, text: &str) {
    ui.label(
        RichText::new(text)
            .small()
            .strong()
            .color(ui.visuals().weak_text_color()),
    );
}

pub fn severity_name(s: Severity) -> &'static str {
    match s {
        Severity::Error => "error",
        Severity::Warning => "warning",
        Severity::Info => "info",
    }
}
