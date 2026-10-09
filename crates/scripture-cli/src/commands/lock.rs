use scripture_core::status::{FrozenReason, pending, record};

use crate::cli::LockArgs;
use crate::ctx::Ctx;
use crate::exit::{OK, USAGE, fail};
use crate::output::{DIM, GREEN, paint};

pub fn run(ctx: &Ctx, args: LockArgs) -> anyhow::Result<u8> {
    let loaded = ctx.load()?;
    loaded.require_valid_lock()?;
    if args.ids.is_empty() && !args.all {
        return Err(fail(USAGE, "name entities to lock, or pass --all"));
    }
    let ws = &loaded.ws;
    let ids = super::resolve_ids(&loaded, &args.ids)?;
    let report = pending(ws, &loaded.lock, loaded.blobs());
    let diags = scripture_core::validate::validate(ws, &loaded.graph, &Default::default());
    let mut lock = loaded.lock.clone();
    let mut recorded = Vec::new();
    for id in &ids {
        if let Some((_, reason)) = report.frozen.iter().find(|(f, _)| f.as_str() == id) {
            let why = match reason {
                FrozenReason::Draft => "it is a draft",
                FrozenReason::LoadError => "it has load errors (see `scripture check`)",
                FrozenReason::Duplicate => "its id is duplicated",
                FrozenReason::Ignored => "it is excluded by `ignore`",
            };
            return Err(fail(USAGE, format!("cannot lock `{id}`: {why}")));
        }
    }
    for c in &report.changes {
        let selected = args.all || ids.iter().any(|i| i == c.id.as_str());
        if !selected {
            continue;
        }
        let blocked: Vec<_> = diags
            .iter()
            .filter(|d| {
                d.severity == scripture_core::Severity::Error && d.entity.as_ref() == Some(&c.id)
            })
            .collect();
        if !blocked.is_empty() {
            return Err(fail(
                USAGE,
                format!(
                    "cannot lock `{}`: it has {} error(s); run `scripture check`",
                    c.id,
                    blocked.len()
                ),
            ));
        }
        record(&mut lock, ws, c, &[]);
        recorded.push(format!("{} {}", c.kind.label(), c.id));
    }
    for id in &ids {
        if !report.changes.iter().any(|c| c.id.as_str() == id) {
            crate::output::note(ctx.quiet, paint(DIM, format!("{id}: already in sync")));
        }
    }
    if recorded.is_empty() {
        return Ok(OK);
    }
    lock.write(&ws.lock_path())?;
    for r in &recorded {
        anstream::println!("{} {r}", paint(GREEN, "locked"));
    }
    Ok(OK)
}
