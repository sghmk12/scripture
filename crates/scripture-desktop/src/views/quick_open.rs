//! A modal fuzzy finder over entities (`scripture/desktop/quick-open.md`).

use eframe::egui::{self, Key, Modifiers, RichText};
use scripture_core::{EntityId, Workspace};

use super::Action;
use crate::state::QuickOpenState;

/// Maximum number of results shown.
pub const MAX_RESULTS: usize = 50;

const MATCH: i32 = 16;
const CONSECUTIVE: i32 = 12;
const BOUNDARY: i32 = 9;
const CAMEL: i32 = 6;
const GAP_START: i32 = -3;
const GAP_EXTEND: i32 = -1;
const NEG: i32 = i32::MIN / 4;

fn boundary_bonus(chars: &[char], j: usize) -> i32 {
    if j == 0 {
        return BOUNDARY;
    }
    let prev = chars[j - 1];
    let cur = chars[j];
    if matches!(prev, '/' | '-' | '_' | ' ' | '.' | ':') {
        BOUNDARY
    } else if prev.is_lowercase() && cur.is_uppercase() {
        CAMEL
    } else {
        0
    }
}

/// Scores `pattern` as a case-insensitive subsequence of `candidate`. `None` when it
/// is not a subsequence. Higher is better: matches at word boundaries and
/// consecutive runs score more; gaps and extra length cost.
pub fn score(pattern: &str, candidate: &str) -> Option<i32> {
    let p: Vec<char> = pattern
        .chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect();
    if p.is_empty() {
        return Some(0);
    }
    let orig: Vec<char> = candidate.chars().collect();
    let c: Vec<char> = orig
        .iter()
        .map(|ch| ch.to_lowercase().next().unwrap_or(*ch))
        .collect();
    let (m, n) = (p.len(), c.len());
    if m > n {
        return None;
    }
    let bonus: Vec<i32> = (0..n).map(|j| boundary_bonus(&orig, j)).collect();
    // prev[j]: best score with p[..=i-1] matched and p[i-1] at j.
    let mut prev: Vec<i32> = (0..n)
        .map(|j| {
            if c[j] == p[0] {
                MATCH + bonus[j] * 2
            } else {
                NEG
            }
        })
        .collect();
    for pi in &p[1..] {
        let mut cur = vec![NEG; n];
        // run: best prev[k] for k <= j-2, adjusted by the gap penalty up to j.
        let mut run = NEG;
        for j in 1..n {
            if j >= 2 {
                run = (run + GAP_EXTEND).max(prev[j - 2] + GAP_START);
            }
            if c[j] != *pi {
                continue;
            }
            let consecutive = if prev[j - 1] > NEG {
                prev[j - 1] + CONSECUTIVE
            } else {
                NEG
            };
            let best = consecutive.max(run);
            if best > NEG {
                cur[j] = best + MATCH + bonus[j];
            }
        }
        prev = cur;
    }
    let best = prev.into_iter().max().filter(|&s| s > NEG)?;
    Some(best - (n - m) as i32 / 2)
}

/// Results for a query: `(score, id)`, best first, then by id; at most `limit`.
pub fn search(ws: &Workspace, query: &str, limit: usize) -> Vec<(i32, EntityId)> {
    let mut out: Vec<(i32, EntityId)> = ws
        .entities()
        .iter()
        .filter_map(|e| {
            let by_id = score(query, e.id.as_str());
            let by_title = score(query, &e.title).map(|s| s - 2);
            by_id.max(by_title).map(|s| (s, e.id.clone()))
        })
        .collect();
    out.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    out.dedup_by(|a, b| a.1 == b.1);
    out.truncate(limit);
    out
}

/// Shows the modal. Returns false when it should close.
pub fn show(
    ctx: &egui::Context,
    ws: &Workspace,
    st: &mut QuickOpenState,
    actions: &mut Vec<Action>,
) -> bool {
    let results = search(ws, &st.query, MAX_RESULTS);
    // Keys are consumed before the text field sees them.
    let (up, down, enter) = ctx.input_mut(|i| {
        (
            i.consume_key(Modifiers::NONE, Key::ArrowUp),
            i.consume_key(Modifiers::NONE, Key::ArrowDown),
            i.consume_key(Modifiers::NONE, Key::Enter),
        )
    });
    if !results.is_empty() {
        if down {
            st.selected = (st.selected + 1).min(results.len() - 1);
        }
        if up {
            st.selected = st.selected.saturating_sub(1);
        }
    }
    st.selected = st.selected.min(results.len().saturating_sub(1));
    let mut open: Option<EntityId> = None;
    if enter && let Some((_, id)) = results.get(st.selected) {
        open = Some(id.clone());
    }
    let modal = egui::Modal::new(egui::Id::new("quick-open")).show(ctx, |ui| {
        ui.set_width(520.0);
        let edit = ui.add(
            egui::TextEdit::singleline(&mut st.query)
                .hint_text("Go to entity…")
                .desired_width(f32::INFINITY)
                .font(egui::TextStyle::Body),
        );
        edit.request_focus();
        if edit.changed() {
            st.selected = 0;
        }
        ui.add_space(6.0);
        egui::ScrollArea::vertical()
            .max_height(360.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                if results.is_empty() {
                    ui.weak("No matching entities");
                }
                for (i, (_, id)) in results.iter().enumerate() {
                    let Some(e) = ws.get(id.as_str()) else {
                        continue;
                    };
                    let selected = i == st.selected;
                    let resp = ui
                        .horizontal(|ui| {
                            super::kind_badge(ui, &e.kind, 16.0);
                            let w = ui.available_width();
                            ui.add(
                                egui::Button::selectable(selected, RichText::new(&e.title))
                                    .right_text(RichText::new(e.id.as_str()).weak().monospace())
                                    .min_size(egui::vec2(w, 0.0)),
                            )
                        })
                        .inner;
                    if selected && (up || down) {
                        resp.scroll_to_me(None);
                    }
                    if resp.clicked() {
                        open = Some(id.clone());
                    }
                }
            });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.weak("Up/Down to move · Enter to open · Esc to close");
        });
    });
    if let Some(id) = open {
        actions.push(Action::Navigate(id, None));
        return false;
    }
    !modal.should_close()
}

#[cfg(test)]
mod tests {
    use super::*;
    use scripture_core::config::Config;
    use scripture_core::resolve::SetProbe;
    use scripture_core::workspace::Roots;

    fn basic() -> Workspace {
        let files = [
            ("README.md", "# Root\n"),
            ("billing/README.md", "# Billing\n"),
            ("billing/invoice.md", "# Invoice\n"),
            ("billing/payment-intent.md", "# Payment intent\n"),
            ("inventory/README.md", "# Inventory\n"),
            ("inventory/bin.md", "# Bin\n"),
            ("subscription/billing-interval.md", "# Billing interval\n"),
            ("core/abstract-invariant.md", "# Abstract invariant\n"),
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

    #[test]
    fn binv_ranks_billing_invoice_first() {
        let ws = basic();
        let r = search(&ws, "binv", 10);
        assert_eq!(r[0].1.as_str(), "billing/invoice", "{r:?}");
        assert!(
            r.iter()
                .any(|(_, id)| id.as_str() == "subscription/billing-interval")
        );
    }

    #[test]
    fn subsequence_required() {
        assert!(score("xyz", "billing/invoice").is_none());
        assert!(score("bi", "billing").is_some());
        assert!(score("toolong", "short").is_none());
        assert_eq!(score("", "anything"), Some(0));
    }

    #[test]
    fn boundaries_and_runs_beat_scattered_matches() {
        let a = score("inv", "billing/invoice").unwrap();
        let b = score("inv", "billing/ingest-value").unwrap();
        assert!(a > b, "{a} vs {b}");
        // Shorter candidates win ties.
        assert!(score("core", "core").unwrap() > score("core", "core/entity").unwrap());
        // Case-insensitive, with camelCase boundaries.
        assert!(score("ev", "EntityView").unwrap() > score("ev", "eleven").unwrap());
    }

    #[test]
    fn results_sort_by_score_then_id_and_cap() {
        let ws = basic();
        let all = search(&ws, "", 3);
        assert_eq!(all.len(), 3);
        let ids: Vec<&str> = all.iter().map(|(_, i)| i.as_str()).collect();
        assert_eq!(
            ids,
            ["billing", "billing/invoice", "billing/payment-intent"]
        );
    }
}
