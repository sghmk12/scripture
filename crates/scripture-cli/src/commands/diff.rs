use scripture_core::diff::{FieldChangeKind, SectionChangeKind, diff_texts};
use scripture_core::status::{ChangeKind, pending};
use serde_json::json;

use crate::cli::DiffArgs;
use crate::ctx::Ctx;
use crate::exit::OK;
use crate::output::{BOLD, CYAN, DIM, Format, GREEN, RED, paint};

pub fn run(ctx: &Ctx, args: DiffArgs) -> anyhow::Result<u8> {
    let loaded = ctx.load()?;
    loaded.require_valid_lock()?;
    let ws = &loaded.ws;
    let filter = super::resolve_ids(&loaded, &args.ids)?;
    let report = pending(ws, &loaded.lock, loaded.blobs());
    let changes: Vec<_> = report
        .changes
        .iter()
        .filter(|c| filter.is_empty() || filter.iter().any(|f| f == c.id.as_str()))
        .collect();
    for f in &filter {
        if !changes.iter().any(|c| c.id.as_str() == f) {
            crate::output::note(ctx.quiet, paint(DIM, format!("{f}: nothing pending")));
        }
    }
    let mut json_items = Vec::new();
    for c in changes {
        let blobs = loaded.blobs();
        let old = c
            .locked
            .as_ref()
            .and_then(|l| blobs.read_blob(&l.digest).map(|t| (l.path.clone(), t)));
        let new = c.path.as_ref().and_then(|p| {
            ws.get(c.id.as_str())
                .map(|e| (p.clone(), e.source.to_string()))
        });
        let mut d = diff_texts(
            old.as_ref().map(|(p, t)| (p.as_str(), t.as_str())),
            new.as_ref().map(|(p, t)| (p.as_str(), t.as_str())),
        );
        d.previous_unavailable = c.locked.is_some() && old.is_none();
        if args.format == Format::Json {
            json_items.push(
                json!({"id": c.id, "kind": c.kind.label(), "cosmetic": c.cosmetic, "diff": d}),
            );
            continue;
        }
        let kind = ws
            .get(c.id.as_str())
            .map(|e| e.kind.clone())
            .unwrap_or_default();
        let label = match &c.kind {
            ChangeKind::Renamed { from } => format!("renamed {from} → {}", c.id),
            k => format!("{} {}", k.label(), c.id),
        };
        anstream::println!(
            "{} {}",
            paint(BOLD, label),
            paint(CYAN, format!("({kind})"))
        );
        for s in &d.sections {
            let verb = match s.change {
                SectionChangeKind::Added => "added",
                SectionChangeKind::Removed => "removed",
                SectionChangeKind::Modified => "modified",
            };
            anstream::println!("  section {verb}: {}", s.key);
        }
        for r in &d.relations {
            anstream::println!(
                "  relation {}{} {}",
                if r.added { "+" } else { "-" },
                r.kind.key(),
                r.target
            );
        }
        for f in &d.frontmatter {
            match &f.change {
                FieldChangeKind::Added { value } => {
                    anstream::println!("  frontmatter +{} = {value}", f.key)
                }
                FieldChangeKind::Removed { value } => {
                    anstream::println!("  frontmatter -{} (was {value})", f.key)
                }
                FieldChangeKind::Changed { old, new } => {
                    anstream::println!("  frontmatter {}: {old} → {new}", f.key)
                }
            }
        }
        if d.previous_unavailable {
            anstream::println!(
                "  {}",
                paint(
                    DIM,
                    "previous content unavailable (shallow clone or rewritten history?)"
                )
            );
        }
        if c.cosmetic {
            anstream::println!(
                "  {}",
                paint(DIM, "cosmetic change: no semantic difference")
            );
        }
        if !args.stat && !d.unified.is_empty() {
            for line in d.unified.lines() {
                let styled = if line.starts_with("+++") || line.starts_with("---") {
                    paint(BOLD, line)
                } else if line.starts_with('+') {
                    paint(GREEN, line)
                } else if line.starts_with('-') {
                    paint(RED, line)
                } else if line.starts_with("@@") {
                    paint(CYAN, line)
                } else {
                    line.to_string()
                };
                anstream::println!("{styled}");
            }
        }
        anstream::println!();
    }
    if args.format == Format::Json {
        println!(
            "{}",
            serde_json::to_string_pretty(
                &json!({"schema": "scripture.diff/v1", "changes": json_items})
            )?
        );
    }
    Ok(OK)
}
