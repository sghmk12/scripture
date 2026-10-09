use std::io::{IsTerminal, Write};

use scripture_core::status::{Change, pending};
use scripture_core::validate::{ValidateOptions, validate};
use scripture_core::{Code, Severity};

use crate::agent::runner_for;
use crate::cli::ApplyArgs;
use crate::ctx::{Ctx, Loaded};
use crate::exit::{AGENT, FORGE, OK, USAGE, VERIFY, WithCode, fail};
use crate::output::{BOLD, CYAN, DIM, GREEN, RED, YELLOW, paint};
use crate::rundir::RunDir;
use crate::transaction::{self, Outcome, TxInput};

/// Selected changes for a run.
pub(crate) struct Selection {
    pub actionable: Vec<Change>,
    pub cosmetic: Vec<Change>,
}

/// Selects pending changes for `ids` (all when empty), refusing blocked changes and
/// enforcing the large-change guard (sync model §6, §7 step 1).
pub(crate) fn select(
    loaded: &Loaded,
    ids: &[String],
    allow_noop: bool,
    allow_large: bool,
) -> anyhow::Result<Selection> {
    let ws = &loaded.ws;
    let cfg = &ws.config;
    let filter = super::resolve_ids(loaded, ids)?;
    let report = pending(ws, &loaded.lock, loaded.blobs());
    for f in &filter {
        if !report.changes.iter().any(|c| c.id.as_str() == f) && !allow_noop {
            return Err(fail(
                USAGE,
                format!("`{f}` has nothing pending (pass --allow-noop to ignore)"),
            ));
        }
    }
    let wanted = |c: &&Change| filter.is_empty() || filter.iter().any(|f| f == c.id.as_str());
    let actionable: Vec<Change> = report
        .actionable(cfg)
        .into_iter()
        .filter(wanted)
        .cloned()
        .collect();
    let cosmetic: Vec<Change> = report
        .auto_lockable(cfg)
        .into_iter()
        .filter(wanted)
        .cloned()
        .collect();
    let diags = validate(
        ws,
        &loaded.graph,
        &ValidateOptions {
            lock: Some(&loaded.lock),
            ..Default::default()
        },
    );
    let blocked: Vec<String> = actionable
        .iter()
        .filter_map(|c| {
            let errs: Vec<Code> = diags
                .iter()
                .filter(|d| d.severity == Severity::Error && d.entity.as_ref() == Some(&c.id))
                .map(|d| d.code)
                .collect();
            (!errs.is_empty()).then(|| {
                format!(
                    "{} ({})",
                    c.id,
                    errs.iter()
                        .map(|c| c.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            })
        })
        .collect();
    if !blocked.is_empty() {
        return Err(fail(
            USAGE,
            format!(
                "these changes have validation errors (run `scripture check`): {}",
                blocked.join("; ")
            ),
        ));
    }
    if actionable.len() > cfg.sync.max_changes && !allow_large {
        return Err(fail(
            USAGE,
            format!(
                "{} changes are pending, more than sync.max_changes = {}. If you are onboarding an existing codebase, run `scripture lock --all` to record it as implemented; otherwise name entities or pass --allow-large",
                actionable.len(),
                cfg.sync.max_changes
            ),
        ));
    }
    Ok(Selection {
        actionable,
        cosmetic,
    })
}

pub fn run(ctx: &Ctx, args: ApplyArgs) -> anyhow::Result<u8> {
    let loaded = ctx.load()?;
    loaded.require_valid_lock()?;
    let git = loaded.require_git()?.clone();
    let cfg = &loaded.ws.config;
    let sel = select(&loaded, &args.ids, args.allow_noop, args.allow_large)?;
    if sel.actionable.is_empty() && sel.cosmetic.is_empty() {
        anstream::println!("{} nothing to apply", paint(GREEN, "✓"));
        return Ok(OK);
    }
    let kind = args.runner.map(Into::into).unwrap_or(cfg.agent.runner);
    let runner = runner_for(&cfg.agent, kind);
    if !sel.actionable.is_empty() {
        runner.preflight()?;
    }

    if !ctx.quiet {
        anstream::eprintln!(
            "{} {} change(s) with the {} runner",
            paint(BOLD, "Implementing"),
            sel.actionable.len(),
            paint(CYAN, runner.name())
        );
        for c in &sel.actionable {
            anstream::eprintln!("  {} {}", c.kind.label(), c.id);
        }
        if !sel.cosmetic.is_empty() {
            anstream::eprintln!(
                "  {}",
                paint(
                    DIM,
                    format!(
                        "+ {} cosmetic change(s) to lock without an agent",
                        sel.cosmetic.len()
                    )
                )
            );
        }
        if !cfg.verify.commands.is_empty() && !args.no_verify {
            anstream::eprintln!("  verify: {}", cfg.verify.commands.join(" && "));
        }
    }
    if !args.yes
        && kind != scripture_core::config::RunnerKind::Print
        && !sel.actionable.is_empty()
        && std::io::stdin().is_terminal()
    {
        eprint!("Proceed? [y/N] ");
        let _ = std::io::stderr().flush();
        let mut answer = String::new();
        std::io::stdin().read_line(&mut answer)?;
        if !matches!(answer.trim(), "y" | "Y" | "yes") {
            return Ok(OK);
        }
    }

    // Committing happens with hardened git (no global config, hooks or signing), so the
    // identity is read now, before any agent runs.
    let identity = if args.commit || args.pr {
        let get = |key: &str| {
            git.run(&["config", "--get", key])
                .ok()
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
        };
        match (get("user.name"), get("user.email")) {
            (Some(n), Some(e)) => Some((n, e)),
            _ => {
                return Err(fail(
                    USAGE,
                    "--commit/--pr need git user.name and user.email to be configured",
                ));
            }
        }
    } else {
        None
    };

    let branch = if args.pr || args.branch.is_some() {
        let name = args.branch.clone().unwrap_or_else(|| {
            let first = sel
                .actionable
                .first()
                .or(sel.cosmetic.first())
                .map(|c| c.id.to_string())
                .unwrap_or_default();
            let slug: String = first
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() {
                        c.to_ascii_lowercase()
                    } else {
                        '-'
                    }
                })
                .collect();
            format!(
                "{}apply/{}",
                cfg.github.branch_prefix,
                slug.trim_matches('-')
            )
        });
        git.switch_new(&name, "HEAD").code(FORGE)?;
        Some(name)
    } else {
        None
    };

    let run = RunDir::create(git.root())?;
    let tx = transaction::run(TxInput {
        loaded: &loaded,
        git: &git,
        changes: sel.actionable.clone(),
        cosmetic: sel.cosmetic.clone(),
        runner,
        runner_kind: kind,
        run: &run,
        verify: !args.no_verify,
        allow_dirty: args.allow_dirty,
        base_rev: git
            .head()
            .ok()
            .flatten()
            .map(|h| h[..12.min(h.len())].to_string()),
        quiet: ctx.quiet,
        verbose: ctx.verbose,
        deadline: None,
    })?;
    let r = &tx.report;

    // Summary.
    let (label, style) = match r.outcome {
        Outcome::Implemented => ("implemented", GREEN),
        Outcome::NoChanges => ("no code changes were necessary", GREEN),
        Outcome::VerifyFailed => ("implemented, but verification failed", YELLOW),
        Outcome::AgentFailed => ("agent failed", RED),
        Outcome::Printed => ("printed the plan (no changes made)", GREEN),
    };
    anstream::eprintln!("\n{} {label}", paint(style, "●"));
    if let Some(e) = &r.error {
        anstream::eprintln!("  {}", paint(RED, e));
    }
    for f in &r.changed_files {
        anstream::eprintln!("  changed {f}");
    }
    for (id, s) in &r.entities {
        if !matches!(s, crate::agent::report::EntityStatus::Implemented) {
            anstream::eprintln!("  {} {id}: {s:?}", paint(YELLOW, "!"));
        }
    }
    for v in &r.violations {
        anstream::eprintln!("  {} agent {}", paint(YELLOW, "guard:"), v.describe());
    }
    for c in &r.verification {
        anstream::eprintln!(
            "  verify {} {}",
            if c.success {
                paint(GREEN, "✓")
            } else {
                paint(RED, "✗")
            },
            c.command
        );
    }
    if r.cost_usd > 0.0 {
        anstream::eprintln!(
            "  {}",
            paint(DIM, format!("{} turns · ${:.2}", r.turns, r.cost_usd))
        );
    }
    anstream::eprintln!("  {}", paint(DIM, format!("run: {}", run.path.display())));
    if tx.lock_written {
        anstream::eprintln!("  {}", paint(DIM, "scripture.lock updated"));
    }

    let committable = matches!(
        r.outcome,
        Outcome::Implemented | Outcome::NoChanges | Outcome::VerifyFailed
    );
    if (args.commit || args.pr) && committable {
        let hardened = git.hardened(&run.path.join("empty-hooks"));
        let start = hardened
            .head()
            .code(FORGE)?
            .ok_or_else(|| fail(USAGE, "--commit/--pr need at least one commit"))?;
        let lock_rel = loaded.ws.repo_path(scripture_core::lock::LOCK_FILE);
        transaction::stage(&hardened, &tx, &loaded, &lock_rel)?;
        let all: Vec<Change> = sel
            .actionable
            .iter()
            .chain(sel.cosmetic.iter())
            .cloned()
            .collect();
        let (name, email) = identity.as_ref().expect("read above");
        let sha = hardened
            .commit(
                &transaction::commit_message(&all, &run.id),
                Some((name, email)),
                false,
            )
            .code(FORGE)?;
        anstream::eprintln!(
            "{} {}",
            paint(GREEN, "committed"),
            &sha[..12.min(sha.len())]
        );
        if let Some(branch) = &branch
            && args.pr
        {
            let url = crate::forge::open_apply_pr(&hardened, &loaded, branch, &start, &all, r)
                .code(FORGE)?;
            anstream::eprintln!("{} {url}", paint(GREEN, "opened"));
        }
    }

    Ok(match r.outcome {
        Outcome::AgentFailed => {
            if crate::process::interrupted() {
                crate::process::interrupt_code()
            } else {
                AGENT
            }
        }
        Outcome::VerifyFailed => VERIFY,
        _ => OK,
    })
}
