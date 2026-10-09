use scripture_core::config::RunnerKind;
use scripture_core::plan::{self, PlanContext, ReportHint};

use crate::cli::PlanArgs;
use crate::ctx::Ctx;
use crate::exit::OK;

pub fn run(ctx: &Ctx, args: PlanArgs) -> anyhow::Result<u8> {
    let loaded = ctx.load()?;
    loaded.require_valid_lock()?;
    let sel = super::apply::select(&loaded, &args.ids, false, args.allow_large)?;
    let cfg = &loaded.ws.config;
    let refs: Vec<_> = sel.actionable.iter().collect();
    let base_rev = loaded
        .git
        .as_ref()
        .and_then(|g| g.head().ok().flatten())
        .map(|h| h[..12.min(h.len())].to_string());
    let plan = plan::build(
        &loaded.ws,
        &loaded.graph,
        &refs,
        loaded.blobs(),
        PlanContext {
            verify_commands: cfg.verify.commands.clone(),
            instructions: String::new(),
            base_rev,
        },
    );
    let hint = match cfg.agent.runner {
        RunnerKind::Claude => ReportHint::StructuredOutput,
        RunnerKind::Command => ReportHint::File("<report-file>".into()),
        RunnerKind::Print => ReportHint::None,
    };
    let mut text = String::new();
    if args.rules {
        text.push_str(&plan::render_rules(&plan));
        text.push('\n');
    }
    if plan.changes.is_empty() {
        text.push_str("Nothing to implement: no actionable changes are pending.\n");
    } else {
        text.push_str(&plan::render_prompt(&plan, &hint));
    }
    match &args.out {
        Some(path) => std::fs::write(path, text)?,
        None => print!("{text}"),
    }
    Ok(OK)
}
