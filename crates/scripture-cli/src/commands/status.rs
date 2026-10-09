use std::collections::BTreeSet;

use scripture_core::status::{
    Change, ChangeKind, FrozenReason, StatusReport, is_report_only, pending,
};
use serde_json::json;

use crate::cli::StatusArgs;
use crate::ctx::{Ctx, Loaded};
use crate::exit::{FORGE, OK, PROBLEMS, WithCode};
use crate::output::{BOLD, DIM, Format, GREEN, RED, YELLOW, paint};

pub fn run(ctx: &Ctx, args: StatusArgs) -> anyhow::Result<u8> {
    let loaded = ctx.load()?;
    loaded.require_valid_lock()?;
    let report = pending(&loaded.ws, &loaded.lock, loaded.blobs());
    let cfg = &loaded.ws.config;
    match args.format {
        Format::Json => print_json(&loaded, &report),
        Format::Text => print_text(&loaded, &report),
    }
    if !args.check {
        return Ok(OK);
    }
    let actionable = report.actionable(cfg);
    let Some(since) = &args.since else {
        return Ok(if actionable.is_empty() { OK } else { PROBLEMS });
    };
    // Diff-scoped gate: only a PR that changes both spec and code must record the lock.
    let git = loaded.require_git()?;
    let range = format!("{since}...HEAD");
    let mut changed: BTreeSet<String> = git
        .run(&["diff", "--name-only", "-z", &range])
        .code(FORGE)?
        .split('\0')
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    changed.extend(git.status().unwrap_or_default().into_iter().map(|e| e.path));
    let prefix = &loaded.ws.roots.spec_prefix;
    let code_touched = changed
        .iter()
        .any(|p| prefix.is_empty() || !p.starts_with(prefix.as_str()));
    let touched: Vec<&Change> = actionable
        .into_iter()
        .filter(|c| {
            changed.contains(&loaded.ws.repo_path(c.display_path()))
                || c.locked
                    .as_ref()
                    .is_some_and(|l| changed.contains(&loaded.ws.repo_path(&l.path)))
        })
        .collect();
    if code_touched && !touched.is_empty() {
        let ids: Vec<&str> = touched.iter().map(|c| c.id.as_str()).collect();
        eprintln!(
            "{} this change edits the spec and code but doesn't record the implementation; run `scripture lock {}`",
            paint(RED, "error:"),
            ids.join(" ")
        );
        return Ok(PROBLEMS);
    }
    Ok(OK)
}

fn print_text(loaded: &Loaded, report: &StatusReport) {
    let cfg = &loaded.ws.config;
    if report.changes.is_empty() {
        anstream::println!(
            "{} spec and code are in sync ({} entities)",
            paint(GREEN, "✓"),
            report.in_sync
        );
    }
    for (label, style) in [
        ("added", GREEN),
        ("modified", YELLOW),
        ("renamed", YELLOW),
        ("removed", RED),
    ] {
        let rows: Vec<&Change> = report
            .changes
            .iter()
            .filter(|c| c.kind.label() == label)
            .collect();
        if rows.is_empty() {
            continue;
        }
        anstream::println!("{}", paint(BOLD, format!("{label} ({})", rows.len())));
        for c in rows {
            let mut notes = Vec::new();
            if c.cosmetic {
                notes.push("cosmetic, auto-lock");
            }
            if is_report_only(c, cfg) {
                notes.push(if c.previous_available {
                    "report only"
                } else {
                    "report only: previous content unavailable"
                });
            } else if !c.previous_available && !matches!(c.kind, ChangeKind::Added) {
                notes.push("previous content unavailable");
            }
            let from = match &c.kind {
                ChangeKind::Renamed { from } => format!(" ← {from}"),
                _ => String::new(),
            };
            let notes = if notes.is_empty() {
                String::new()
            } else {
                paint(DIM, format!("  ({})", notes.join("; ")))
            };
            anstream::println!(
                "  {} {}{from}{notes}",
                paint(style, label.chars().next().unwrap().to_ascii_uppercase()),
                c.id
            );
        }
    }
    let drafts = report
        .frozen
        .iter()
        .filter(|(_, r)| *r == FrozenReason::Draft)
        .count();
    let other = report.frozen.len() - drafts;
    let mut footer = format!("{} in sync", report.in_sync);
    if drafts > 0 {
        footer.push_str(&format!(" · {drafts} draft(s) frozen"));
    }
    if other > 0 {
        footer.push_str(&format!(
            " · {other} frozen by errors/ignore (see `scripture check`)"
        ));
    }
    if !report.changes.is_empty() {
        anstream::println!("{}", paint(DIM, footer));
    }
}

fn print_json(loaded: &Loaded, report: &StatusReport) {
    let cfg = &loaded.ws.config;
    let changes: Vec<_> = report
        .changes
        .iter()
        .map(|c| {
            json!({
                "id": c.id,
                "kind": c.kind.label(),
                "from": match &c.kind { ChangeKind::Renamed { from } => Some(from.clone()), _ => None },
                "cosmetic": c.cosmetic,
                "group": c.group,
                "actionable": scripture_core::status::is_actionable(c, cfg),
                "path": c.path.as_ref().map(|p| loaded.ws.repo_path(p)),
                "digest": c.digest,
                "locked_digest": c.locked.as_ref().map(|l| l.digest),
                "previous_available": c.previous_available,
            })
        })
        .collect();
    let frozen: Vec<_> = report
        .frozen
        .iter()
        .map(|(id, r)| json!({"id": id, "reason": r}))
        .collect();
    let v = json!({"schema": "scripture.status/v1", "changes": changes, "frozen": frozen, "in_sync": report.in_sync});
    println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default());
}
