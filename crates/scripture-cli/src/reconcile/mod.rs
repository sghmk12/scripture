//! `scripture reconcile`: the implement phase, and the all-in-one mode (sync model §8).

pub mod body;
pub mod decide;
pub mod marker;
pub mod observe;
pub mod plan_file;
pub mod publish;
pub mod sets;

use std::collections::BTreeSet;
use std::io::Write as _;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::Context as _;
use scripture_core::git::Git;
use scripture_core::lock::{LOCK_FILE, Lockfile};
use scripture_core::status::{Change, pending};

use self::decide::{Observation, decide};
use self::observe::{BaseState, TempWorktree, branch_groups, fetch, observe, open_sets};
use self::plan_file::{
    BUNDLE_FILE, CARRIER_REF, Deferred, PLAN_FILE, PlanFile, PlanGroup, Started,
};
use crate::agent::runner_for;
use crate::cli::{Phase, ReconcileArgs};
use crate::ctx::{Ctx, load_at};
use crate::exit::{FORGE, OK, USAGE, WithCode, fail};
use crate::forge::{Forge, forge_from_env};
use crate::output::{BOLD, DIM, paint};
use crate::rundir::{RunDir, new_run_id, rfc3339_now};
use crate::sanitize::{contains_secret, md_cell, tree_leak};
use crate::transaction::{self, Outcome, RunReport, TxInput};

/// The bot identity (name, email), from the configuration at the base so both phases
/// agree (sync model §8.2). `github.bot_login` (e.g. `my-app[bot]`) is resolved
/// through the forge to `<id>+<login>@users.noreply.github.com`; failing to resolve it
/// is a configuration error, never a silent fallback.
pub fn bot_identity(
    cfg: &scripture_core::Config,
    forge: &dyn Forge,
) -> anyhow::Result<(String, String)> {
    let login = cfg.github.bot_login.trim();
    if login.is_empty() {
        return Ok((cfg.github.bot_name.clone(), cfg.github.bot_email.clone()));
    }
    match forge.user_id(login) {
        Ok(Some(id)) => Ok((
            login.to_string(),
            format!("{id}+{login}@users.noreply.github.com"),
        )),
        Ok(None) => Err(fail(
            USAGE,
            format!("github.bot_login `{login}` doesn't exist"),
        )),
        Err(e) => Err(fail(
            USAGE,
            format!("could not resolve github.bot_login `{login}`: {e:#}"),
        )),
    }
}

/// Parses `90s`, `45m`, `2h`, `1h30m`.
pub fn parse_duration(s: &str) -> anyhow::Result<Duration> {
    let mut total = 0u64;
    let mut num = String::new();
    for c in s.trim().chars() {
        if c.is_ascii_digit() {
            num.push(c);
            continue;
        }
        let n: u64 = num
            .parse()
            .map_err(|_| fail(USAGE, format!("invalid duration {s:?}")))?;
        num.clear();
        total += match c {
            's' => n,
            'm' => n * 60,
            'h' => n * 3600,
            _ => {
                return Err(fail(
                    USAGE,
                    format!("invalid duration {s:?} (use s, m or h)"),
                ));
            }
        };
    }
    if !num.is_empty() {
        total += num
            .parse::<u64>()
            .map_err(|_| fail(USAGE, format!("invalid duration {s:?}")))?
            * 60;
    }
    Ok(Duration::from_secs(total))
}

pub fn temp_root() -> PathBuf {
    std::env::var_os("RUNNER_TEMP")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("scripture-{}", new_run_id()))
}

/// One row of the run table.
pub struct Row {
    pub group: String,
    pub decision: String,
    pub detail: String,
}

pub fn print_table(rows: &[Row], title: &str) {
    anstream::eprintln!("\n{}", paint(BOLD, title));
    for r in rows {
        anstream::eprintln!(
            "  {:<20} {}  {}",
            r.group,
            r.decision,
            paint(DIM, &r.detail)
        );
    }
    if let Some(path) = std::env::var_os("GITHUB_STEP_SUMMARY")
        && let Ok(mut f) = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(path)
    {
        let _ = writeln!(
            f,
            "### {title}\n\n| Group | Decision | Detail |\n|---|---|---|"
        );
        for r in rows {
            let _ = writeln!(
                f,
                "| {} | {} | {} |",
                md_cell(&r.group),
                md_cell(&r.decision),
                md_cell(&r.detail)
            );
        }
        let _ = writeln!(f);
    }
}

pub fn run(ctx: &Ctx, args: ReconcileArgs) -> anyhow::Result<u8> {
    let local = ctx.load()?;
    let tmp = temp_root();
    std::fs::create_dir_all(tmp.join("empty-hooks"))?;
    // Agents run in worktrees of this repository, so every git call is hardened.
    let git = local.require_git()?.hardened(&tmp.join("empty-hooks"));
    let cfg = local.ws.config.clone();
    let prefix = cfg.github.branch_prefix.clone();
    if prefix.trim().is_empty() {
        return Err(fail(USAGE, "github.branch_prefix must not be empty"));
    }
    if git.is_shallow().unwrap_or(false) {
        return Err(fail(
            USAGE,
            "reconcile needs full history (actions/checkout with fetch-depth: 0)",
        ));
    }
    let (maj, min) = Git::version().unwrap_or((0, 0));
    if (maj, min) < (2, 38) {
        return Err(fail(
            USAGE,
            format!("git ≥ 2.38 is required (found {maj}.{min})"),
        ));
    }
    let forge = forge_from_env(&git).code(FORGE)?;
    let base = match args
        .base
        .clone()
        .or_else(|| Some(cfg.github.base.clone()).filter(|b| !b.is_empty()))
    {
        Some(b) => b,
        None => forge.default_branch().code(FORGE)?,
    };
    fetch(&git, forge.as_ref(), &args.remote, &base, &prefix).code(FORGE)?;
    let b_sha = git
        .rev_parse(&format!("refs/remotes/{}/{base}", args.remote))?
        .ok_or_else(|| fail(FORGE, format!("{}/{base} not found", args.remote)))?;
    let spec_prefix = local.ws.roots.spec_prefix.clone();
    let mut base_state = BaseState::load(&git, &b_sha, &spec_prefix, &tmp, "base")?;
    let bcfg = base_state.config().clone();
    let (bot_name, bot_email) = bot_identity(&bcfg, forge.as_ref())?;
    let branches = branch_groups(&git, &args.remote, &prefix)?;
    let open = open_sets(&git, forge.as_ref(), &branches, &args.remote, &bot_email).code(FORGE)?;
    base_state.assign(&git, &open)?;
    let kind = args.runner.map(Into::into).unwrap_or(bcfg.agent.runner);
    if kind == scripture_core::config::RunnerKind::Print && !args.dry_run {
        return Err(fail(
            USAGE,
            "reconcile can't use the print runner (it implements nothing); use `scripture plan` to see the prompts",
        ));
    }

    let mut groups: BTreeSet<String> = base_state.keys();
    groups.extend(branches.into_keys());
    if !args.groups.is_empty() {
        groups.retain(|g| args.groups.contains(g));
    }
    let retry: BTreeSet<String> = args
        .retry
        .iter()
        .filter(|r| !r.is_empty())
        .cloned()
        .collect();

    // Observe everything first, then order (sync model §8.3).
    let mut observed: Vec<Observation> = Vec::new();
    for g in &groups {
        let (o, _) = observe(
            &git,
            forge.as_ref(),
            &base_state,
            &args.remote,
            g,
            &bot_email,
            retry.contains(g),
        )
        .code(FORGE)?;
        observed.push(o);
    }
    observed.sort_by(|a, b| {
        let key = |o: &Observation| {
            (
                o.open_pr.is_some(),
                o.marker
                    .as_ref()
                    .map(|m| m.attempted_at.clone())
                    .unwrap_or_default(),
                o.group.clone(),
            )
        };
        key(a).cmp(&key(b))
    });

    let deadline = args
        .deadline
        .as_deref()
        .map(parse_duration)
        .transpose()?
        .map(|d| Instant::now() + d);
    let worst_case = Duration::from_secs(bcfg.agent.timeout_secs + bcfg.verify.timeout_secs);
    let mut plan = PlanFile::new();
    plan.base_sha = Some(b_sha.clone());
    let mut runner_checked = false;
    let forge_secrets = forge.secrets();
    let mut rows = Vec::new();
    let mut agent_groups = 0u32;
    let mut spent = 0.0f64;
    let mut changes_started = 0usize;
    let out_dir = args.out.clone().unwrap_or_else(default_out);
    for o in &observed {
        let decision = decide(o, bcfg.github.max_regenerations);
        if !decision.needs_agent() {
            rows.push(Row {
                group: o.group.clone(),
                decision: decision.label(),
                detail: String::new(),
            });
            continue;
        }
        if args.dry_run {
            rows.push(Row {
                group: o.group.clone(),
                decision: format!("would {}", decision.label()),
                detail: format!("{} change(s)", o.desired.len()),
            });
            continue;
        }
        let over_deadline = deadline.is_some_and(|d| Instant::now() + worst_case > d);
        let n = base_state.actionable(&o.group).len();
        let deferral = if agent_groups >= bcfg.github.max_groups_per_run
            || over_deadline
            || spent >= bcfg.agent.max_run_budget_usd
            || crate::process::interrupted()
        {
            Some("run limits reached; picked up next run".to_string())
        } else if changes_started + n > bcfg.sync.max_changes && !args.allow_large {
            // Large-change guard (sync model §6): counts only work that would start now.
            Some(format!(
                "large-change guard: {n} change(s) would exceed sync.max_changes = {}; split the group, or dispatch the workflow with allow-large{}",
                bcfg.sync.max_changes,
                if base_state.loaded.lock.entries.is_empty() {
                    " (onboarding an existing codebase? `scripture lock --all` records it as implemented)"
                } else {
                    ""
                }
            ))
        } else {
            None
        };
        if let Some(reason) = deferral {
            rows.push(Row {
                group: o.group.clone(),
                decision: "deferred".into(),
                detail: reason.clone(),
            });
            plan.deferred.push(Deferred {
                group: o.group.clone(),
                reason,
            });
            continue;
        }
        if !runner_checked {
            // Environment problems fail the whole run before any group is started.
            runner_for(&bcfg.agent, kind).preflight()?;
            runner_checked = true;
        }
        changes_started += n;
        agent_groups += 1;
        // Recorded before the agent runs: a group that dies mid-run still leaves
        // failure memory for publish (sync model §8.5).
        plan.started.push(Started {
            group: o.group.clone(),
            base_sha: base_state.sha.clone(),
            started_at: rfc3339_now(),
        });
        if args.phase == Phase::Implement {
            write_plan(&git, &plan, &out_dir)?;
        }
        let identity = (bot_name.as_str(), bot_email.as_str());
        let stack_on = match decision {
            decide::Decision::Stack => o.branch_tip.clone(),
            _ => None,
        };
        let entry = match regenerate(
            &git,
            &base_state,
            &o.group,
            &tmp,
            kind,
            identity,
            deadline,
            &forge_secrets,
            stack_on.as_deref(),
            ctx,
        ) {
            Ok(entry) => entry,
            Err(e) => {
                anstream::eprintln!("  {} {}: {e:#}", paint(BOLD, "error"), o.group);
                match failed_entry(
                    &git,
                    &base_state,
                    &o.group,
                    identity,
                    "",
                    stack_on.as_deref(),
                    format!("Scripture failed while implementing this change set: {e:#}"),
                ) {
                    Ok(entry) => entry,
                    Err(e2) => {
                        rows.push(Row {
                            group: o.group.clone(),
                            decision: format!("FAILED: {}", decision.label()),
                            detail: format!("{e2:#}"),
                        });
                        continue;
                    }
                }
            }
        };
        spent += entry
            .report
            .get("cost_usd")
            .and_then(|c| c.as_f64())
            .unwrap_or(0.0);
        let outcome = entry
            .report
            .get("outcome")
            .and_then(|v| v.as_str())
            .unwrap_or("?")
            .to_string();
        rows.push(Row {
            group: o.group.clone(),
            decision: decision.label(),
            detail: format!("outcome {outcome}"),
        });
        plan.groups.push(entry);
        if args.phase == Phase::Implement {
            // Persist after every group so a timeout still publishes finished work.
            write_plan(&git, &plan, &out_dir)?;
        }
    }

    match args.phase {
        Phase::Implement => {
            let out = out_dir;
            write_plan(&git, &plan, &out)?;
            print_table(&rows, "Scripture reconcile (implement)");
            anstream::eprintln!(
                "  {}",
                paint(DIM, format!("plan written to {}", out.display()))
            );
            Ok(OK)
        }
        Phase::All => {
            print_table(&rows, "Scripture reconcile (implement)");
            if args.dry_run {
                return Ok(OK);
            }
            drop(base_state);
            publish::publish(
                ctx,
                &git,
                forge.as_ref(),
                &publish::Input {
                    plan: &plan,
                    implement_ran: true,
                    from_bundle: false,
                    unimportable: BTreeSet::new(),
                },
                &args.remote,
                &base,
                &retry,
                false,
            )
        }
    }
}

pub fn default_out() -> PathBuf {
    match std::env::var_os("RUNNER_TEMP").filter(|v| !v.is_empty()) {
        Some(t) => PathBuf::from(t).join("scripture-plan"),
        None => PathBuf::from("scripture-plan"),
    }
}

fn carrier_ref(group: &str) -> String {
    format!(
        "{CARRIER_REF}{}",
        observe::branch_name("", group).trim_start_matches("sync/")
    )
}

/// A plan entry recording that nothing from this attempt may be published: an empty
/// carrier on the base and an `agent_failed` report whose only text is `error`
/// (Scripture's own words). Publish turns it into failure memory.
pub fn failed_entry(
    git: &Git,
    base: &BaseState,
    group: &str,
    identity: (&str, &str),
    runner: &str,
    stacked_on: Option<&str>,
    error: String,
) -> anyhow::Result<PlanGroup> {
    let tree = git.tree_of(&base.sha)?;
    let carrier = git.commit_tree(
        &tree,
        &base.sha,
        "scripture carrier (nothing published)",
        identity,
        None,
    )?;
    git.run(&["update-ref", &carrier_ref(group), &carrier])?;
    let report = RunReport {
        run_id: new_run_id(),
        runner: runner.to_string(),
        outcome: Outcome::AgentFailed,
        error: Some(error),
        ..Default::default()
    };
    Ok(PlanGroup {
        group: group.to_string(),
        base_sha: base.sha.clone(),
        carrier,
        stacked_on: stacked_on.map(str::to_string),
        report: serde_json::to_value(&report)?,
    })
}

/// Merges the set's branch (`tip`) into the worktree at the base, committing the merge
/// as the bot. Conflicts in the lock are resolved: the base's lock plus the entries the
/// branch itself changed. Any other conflict is an error (decide holds such sets).
fn merge_branch_into(
    wt: &Git,
    base_sha: &str,
    tip: &str,
    lock_path: &str,
    identity: (&str, &str),
) -> anyhow::Result<()> {
    let merge = wt.run_env(
        &["merge", "--no-ff", "--no-commit", "--no-edit", tip],
        &[
            ("GIT_AUTHOR_NAME".into(), identity.0.into()),
            ("GIT_AUTHOR_EMAIL".into(), identity.1.into()),
            ("GIT_COMMITTER_NAME".into(), identity.0.into()),
            ("GIT_COMMITTER_EMAIL".into(), identity.1.into()),
        ],
    );
    if merge.is_err() {
        let conflicted = wt.run(&["diff", "--name-only", "--diff-filter=U", "-z"])?;
        let conflicted: Vec<&str> = conflicted.split('\0').filter(|p| !p.is_empty()).collect();
        if conflicted.is_empty() || conflicted.iter().any(|p| *p != lock_path) {
            let _ = wt.run(&["merge", "--abort"]);
            anyhow::bail!(
                "merging the base into the set's branch conflicts in {}",
                conflicted.join(", ")
            );
        }
        let read = |rev: &str| -> anyhow::Result<Lockfile> {
            Ok(match wt.show_file(rev, lock_path)? {
                Some(t) if !t.trim().is_empty() => Lockfile::parse(&t)?,
                _ => Lockfile::default(),
            })
        };
        let mb = wt
            .merge_base(base_sha, tip)?
            .ok_or_else(|| anyhow::anyhow!("no merge base"))?;
        let (on_base, at_mb, on_branch) = (read(base_sha)?, read(&mb)?, read(tip)?);
        let mut merged = on_base;
        let ids: BTreeSet<String> = at_mb
            .entries
            .keys()
            .chain(on_branch.entries.keys())
            .cloned()
            .collect();
        for id in ids {
            let (before, after) = (at_mb.get(&id), on_branch.get(&id));
            if before != after {
                match after {
                    Some(e) => merged.set(&id, e.clone()),
                    None => {
                        merged.remove(&id);
                    }
                }
            }
        }
        std::fs::write(wt.root().join(lock_path), merged.to_canonical_string())?;
        wt.add_paths(&[lock_path.to_string()])?;
    }
    if wt.rev_parse("MERGE_HEAD")?.is_some() {
        wt.commit(
            "Merge the base into the change set's branch",
            Some(identity),
            false,
        )?;
    }
    Ok(())
}

/// Runs the apply transaction for `group` in a fresh worktree of the base, and commits
/// a tree carrier. Output that fails staging validation or contains a credential is
/// replaced by a [`failed_entry`].
#[allow(clippy::too_many_arguments)]
fn regenerate(
    git: &Git,
    base: &BaseState,
    group: &str,
    tmp: &std::path::Path,
    kind: scripture_core::config::RunnerKind,
    identity: (&str, &str),
    deadline: Option<Instant>,
    forge_secrets: &[String],
    stack_on: Option<&str>,
    ctx: &Ctx,
) -> anyhow::Result<PlanGroup> {
    let wt = TempWorktree::create(
        git,
        &base.sha,
        tmp,
        &format!("wt-{}", observe::branch_name("", group).replace('/', "-")),
    )?;
    let spec_prefix = base.loaded.ws.roots.spec_prefix.clone();
    if let Some(tip) = stack_on {
        // Stacking: start from the set's branch with the base merged in, so the agent
        // builds on the PR's code (and anyone's commits there) instead of from scratch.
        let lock_path = format!("{spec_prefix}{LOCK_FILE}");
        let hardened = wt.git.hardened(&tmp.join("empty-hooks"));
        merge_branch_into(&hardened, &base.sha, tip, &lock_path, identity)?;
    }
    let loaded = load_at(&wt.path.join(spec_prefix.trim_end_matches('/')))?;
    let wt_git = wt.git.clone();
    let cfg = &loaded.ws.config;
    let runner = runner_for(&cfg.agent, kind);
    let runner_name = runner.name();
    let (actionable, cosmetic) = match stack_on {
        None => (base.actionable(group), base.cosmetic(group)),
        Some(_) => {
            // What the branch doesn't implement yet: pending against the branch's lock.
            let ids = base
                .sets
                .get(group)
                .map(|s| s.ids.clone())
                .unwrap_or_default();
            let report = pending(&loaded.ws, &loaded.lock, loaded.blobs());
            let ours = |c: &&Change| ids.contains(c.id.as_str()) && !base.is_blocked(c.id.as_str());
            (
                report
                    .actionable(cfg)
                    .into_iter()
                    .filter(ours)
                    .cloned()
                    .collect(),
                report
                    .auto_lockable(cfg)
                    .into_iter()
                    .filter(ours)
                    .cloned()
                    .collect(),
            )
        }
    };
    if !actionable.is_empty() {
        runner.preflight()?;
    }
    let mut secrets = crate::env::secret_values(&cfg.agent);
    secrets.extend(forge_secrets.iter().cloned());
    let run = RunDir::create(git.root())?;
    anstream::eprintln!(
        "{} {group}: {} change(s)",
        paint(BOLD, "implementing"),
        actionable.len()
    );
    let tx = transaction::run(TxInput {
        loaded: &loaded,
        git: &wt_git,
        changes: actionable.clone(),
        cosmetic: cosmetic.clone(),
        runner,
        runner_kind: kind,
        run: &run,
        verify: true,
        allow_dirty: false,
        base_rev: Some(base.sha[..12].to_string()),
        quiet: ctx.quiet,
        verbose: ctx.verbose,
        deadline,
    })?;
    let hooks = run.path.join("empty-hooks");
    let hardened = wt_git.hardened(&hooks);
    let discard =
        |why: String| failed_entry(git, base, group, identity, runner_name, stack_on, why);
    if let Err(e) = transaction::stage(
        &hardened,
        &tx,
        &loaded,
        &loaded.ws.repo_path(scripture_core::lock::LOCK_FILE),
    ) {
        return discard(format!("{e:#}. Nothing from this attempt was published."));
    }
    let carrier = hardened
        .commit("scripture carrier", Some(identity), true)
        .context("could not commit the carrier")?;
    // Nothing leaves this job (plan artefact, bundle) without a credential scan.
    let leaked = if contains_secret(&serde_json::to_string(&tx.report)?, &secrets) {
        Some("the run report".to_string())
    } else {
        tree_leak(
            &hardened,
            &git.tree_of(&base.sha)?,
            &hardened.tree_of(&carrier)?,
            &secrets,
            publish::MAX_CHANGED_FILES,
        )
        .context("could not scan the carrier for credentials")?
        .map(|_| "a changed file".to_string())
    };
    if let Some(what) = leaked {
        return discard(format!(
            "the agent's output contained a credential value (in {what}); it was discarded and nothing was published. Rotate the credential if it is real"
        ));
    }
    git.run(&["update-ref", &carrier_ref(group), &carrier])?;
    Ok(PlanGroup {
        group: group.to_string(),
        base_sha: base.sha.clone(),
        carrier,
        stacked_on: stack_on.map(str::to_string),
        report: serde_json::to_value(&tx.report)?,
    })
}

fn write_plan(git: &Git, plan: &PlanFile, out: &std::path::Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(out)?;
    std::fs::write(out.join(PLAN_FILE), serde_json::to_string_pretty(plan)?)?;
    if plan.groups.is_empty() {
        let _ = std::fs::remove_file(out.join(BUNDLE_FILE));
        return Ok(());
    }
    let bundle = out.join(BUNDLE_FILE);
    let mut args: Vec<String> = vec![
        "bundle".into(),
        "create".into(),
        bundle.display().to_string(),
    ];
    for g in &plan.groups {
        args.push(carrier_ref(&g.group));
    }
    // Prerequisites the publisher already has: the bases, and stacked branches' tips.
    for have in plan
        .groups
        .iter()
        .flat_map(|g| std::iter::once(g.base_sha.clone()).chain(g.stacked_on.clone()))
        .collect::<BTreeSet<_>>()
    {
        args.push(format!("^{have}"));
    }
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    git.run(&refs).context("git bundle create failed")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations() {
        assert_eq!(parse_duration("90s").unwrap(), Duration::from_secs(90));
        assert_eq!(parse_duration("2h").unwrap(), Duration::from_secs(7200));
        assert_eq!(parse_duration("1h30m").unwrap(), Duration::from_secs(5400));
        assert_eq!(parse_duration("45").unwrap(), Duration::from_secs(2700));
        assert!(parse_duration("1d").is_err());
    }
}
