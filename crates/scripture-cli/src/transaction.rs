//! The apply transaction (sync model §7), shared by `apply` and `reconcile`.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write as _;
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::Context as _;
use scripture_core::config::RunnerKind;
use scripture_core::git::Git;
use scripture_core::lock::Lockfile;
use scripture_core::plan::{self, PlanContext};
use scripture_core::status::{Change, record};
use serde::{Deserialize, Serialize};

use crate::agent::report::EntityStatus;
use crate::agent::{AgentEvent, AgentRequest, AgentRunner};
use crate::ctx::Loaded;
use crate::env;
use crate::guard::{self, Violation};
use crate::output::{DIM, paint};
use crate::rundir::RunDir;
use crate::verify::{self, CommandResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Implemented,
    VerifyFailed,
    AgentFailed,
    NoChanges,
    Printed,
}

impl Outcome {
    pub fn as_str(&self) -> &'static str {
        match self {
            Outcome::Implemented => "implemented",
            Outcome::VerifyFailed => "verify_failed",
            Outcome::AgentFailed => "agent_failed",
            Outcome::NoChanges => "no_changes",
            Outcome::Printed => "printed",
        }
    }
}

/// The machine-readable outcome of one transaction (summary.json, PR bodies).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct RunReport {
    pub schema: String,
    pub run_id: String,
    pub runner: String,
    pub outcome: Outcome,
    pub changes: Vec<ChangeSummary>,
    /// Per-entity status as reported by the agent (`partial` when unreported).
    pub entities: BTreeMap<String, EntityStatus>,
    pub summary: String,
    pub notes: BTreeMap<String, String>,
    pub verification: Vec<CommandResult>,
    pub verification_configured: bool,
    pub violations: Vec<Violation>,
    pub error: Option<String>,
    pub turns: u32,
    pub cost_usd: f64,
    pub duration_ms: u64,
    pub env_names: Vec<String>,
    pub changed_files: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChangeSummary {
    pub id: String,
    pub kind: String,
    pub from: Option<String>,
    pub cosmetic: bool,
}

impl ChangeSummary {
    pub fn of(c: &Change) -> Self {
        ChangeSummary {
            id: c.id.to_string(),
            kind: c.kind.label().to_string(),
            from: match &c.kind {
                scripture_core::status::ChangeKind::Renamed { from } => Some(from.to_string()),
                _ => None,
            },
            cosmetic: c.cosmetic,
        }
    }
}

pub struct TxInput<'a> {
    pub loaded: &'a Loaded,
    pub git: &'a Git,
    pub changes: Vec<Change>,
    pub cosmetic: Vec<Change>,
    pub runner: Box<dyn AgentRunner>,
    pub runner_kind: RunnerKind,
    pub run: &'a RunDir,
    pub verify: bool,
    pub allow_dirty: bool,
    pub base_rev: Option<String>,
    pub quiet: bool,
    pub verbose: u8,
    /// Time after which no new agent invocation (incl. fix attempts) may start.
    pub deadline: Option<Instant>,
}

pub struct TxResult {
    pub report: RunReport,
    /// Repo-relative paths the agent changed outside the spec root.
    pub changed: BTreeSet<String>,
    /// Spec paths that were already dirty before the run (the author's edits).
    pub pre_dirty_spec: Vec<String>,
    pub lock_written: bool,
}

/// Reads the trusted repository instructions (sync model / prompt contract §7).
fn instructions(loaded: &Loaded) -> String {
    let ws = &loaded.ws;
    let cfg = &ws.config.agent;
    let mut parts = Vec::new();
    if !cfg.instructions.trim().is_empty() {
        parts.push(cfg.instructions.trim().to_string());
    }
    if !cfg.instructions_file.is_empty()
        && let Ok(t) = std::fs::read_to_string(ws.roots.spec_root.join(&cfg.instructions_file))
    {
        parts.push(t.trim().to_string());
    }
    for name in ["CLAUDE.md", "AGENTS.md"] {
        if let Ok(t) = std::fs::read_to_string(ws.roots.repo_root.join(name)) {
            parts.push(format!("From `{name}`:\n\n{}", t.trim()));
        }
    }
    parts.join("\n\n")
}

/// Permission-rule paths the agent must not edit.
fn deny_write(repo: &Path, spec_prefix: &str) -> Vec<String> {
    // Claude Code permission paths: `//abs/path` is absolute from the filesystem root.
    let abs = |p: &str| format!("/{}", repo.join(p).display());
    let mut out = vec![format!("{}/**", abs(spec_prefix.trim_end_matches('/')))];
    for p in guard::PROTECTED {
        if p.starts_with("**/") {
            out.push((*p).to_string());
        } else {
            out.push(abs(p));
        }
    }
    out
}

fn progress(quiet: bool, verbose: u8) -> impl FnMut(AgentEvent) {
    move |e| match e {
        AgentEvent::ToolUse { name, summary } if !quiet => {
            let _ = writeln!(
                anstream::stderr(),
                "  {} {name} {}",
                paint(DIM, "▸"),
                summary
            );
        }
        AgentEvent::Text(t) if verbose > 0 && !quiet => {
            let _ = writeln!(anstream::stderr(), "  {}", paint(DIM, t));
        }
        _ => {}
    }
}

/// Runs the transaction. The caller has already selected changes and checked guards
/// such as the large-change limit.
pub fn run(input: TxInput<'_>) -> anyhow::Result<TxResult> {
    let started = Instant::now();
    let loaded = input.loaded;
    let ws = &loaded.ws;
    let cfg = &ws.config;
    let spec_prefix = ws.roots.spec_prefix.clone();
    let git = input.git;
    let pre = guard::preflight(git, &spec_prefix, input.allow_dirty)?;
    let pre_dirty_spec: Vec<String> = pre
        .before
        .iter()
        .filter(|p| p.starts_with(spec_prefix.as_str()))
        .cloned()
        .collect();
    let globs = guard::protected_globs(cfg)?;
    let snap = guard::snapshot(git, &spec_prefix, &globs)?;
    let hooks_dir = input.run.path.join("empty-hooks");
    std::fs::create_dir_all(&hooks_dir)?;
    let hardened = git.hardened(&hooks_dir);
    let reverted = input.run.reverted_dir();

    let refs: Vec<&Change> = input.changes.iter().collect();
    let ctx = PlanContext {
        verify_commands: if input.verify {
            cfg.verify.commands.clone()
        } else {
            Vec::new()
        },
        instructions: instructions(loaded),
        base_rev: input.base_rev.clone(),
    };
    let full_plan = plan::build(ws, &loaded.graph, &refs, loaded.blobs(), ctx);
    let rules = plan::render_rules(&full_plan);
    let mut agent_env = env::agent_env(&cfg.agent);
    agent_env.set("SCRIPTURE_RUN_ID", input.run.id.clone());
    agent_env.set(
        "SCRIPTURE_SPEC_ROOT",
        ws.roots.spec_root.display().to_string(),
    );
    let verify_env = env::verification_env(&cfg.agent);
    let timeout = Duration::from_secs(cfg.agent.timeout_secs);
    let verify_timeout = Duration::from_secs(cfg.verify.timeout_secs);
    let deny = deny_write(&ws.roots.repo_root, &spec_prefix);
    let mut events = progress(input.quiet, input.verbose);

    let mut report = RunReport {
        schema: "scripture.run/v1".into(),
        run_id: input.run.id.clone(),
        runner: input.runner.name().to_string(),
        outcome: Outcome::Implemented,
        changes: input
            .changes
            .iter()
            .chain(input.cosmetic.iter())
            .map(ChangeSummary::of)
            .collect(),
        entities: BTreeMap::new(),
        summary: String::new(),
        notes: BTreeMap::new(),
        verification: Vec::new(),
        verification_configured: !cfg.verify.commands.is_empty() && input.verify,
        violations: Vec::new(),
        error: None,
        turns: 0,
        cost_usd: 0.0,
        duration_ms: 0,
        env_names: agent_env.names(),
        changed_files: Vec::new(),
    };
    let mut verify_log = input.run.create_file("verify.log")?;
    let mut attempt = 0u32;
    let mut agent_failed = false;
    let mut last_verify_ok = true;
    let mut reports: Vec<crate::agent::AgentReport> = Vec::new();
    let mut no_report = false;

    let batches = if input.changes.is_empty() {
        Vec::new()
    } else {
        let hint = input.runner.report_hint(input.run, 1);
        plan::batches(&full_plan, &hint, cfg.agent.max_prompt_bytes)
    };
    // Paths the agent changed, recorded after every invocation (before verification can
    // touch anything), so outputs of verification commands are never committed.
    let mut agent_changed: BTreeSet<String> = BTreeSet::new();
    let bounded = |t: Duration| match input.deadline {
        Some(d) => t.min(d.saturating_duration_since(Instant::now())),
        None => t,
    };
    let invoke = |prompt: String,
                  attempt: u32,
                  events: &mut dyn FnMut(AgentEvent),
                  report: &mut RunReport,
                  agent_changed: &mut BTreeSet<String>|
     -> anyhow::Result<crate::agent::AgentOutcome> {
        let req = AgentRequest {
            workdir: ws.roots.code_root.clone(),
            prompt,
            rules: rules.clone(),
            run: input.run,
            attempt,
            env: agent_env.clone(),
            timeout: bounded(timeout),
            verify_commands: if input.verify {
                cfg.verify.commands.clone()
            } else {
                Vec::new()
            },
            deny_write: deny.clone(),
        };
        let outcome = input.runner.run(&req, events)?;
        report
            .violations
            .extend(guard::restore(&hardened, &snap, &globs, &reverted)?);
        agent_changed.extend(guard::changed_paths(&hardened, &pre, &spec_prefix)?);
        report.turns += outcome.turns.unwrap_or(0);
        report.cost_usd += outcome.cost_usd.unwrap_or(0.0);
        Ok(outcome)
    };

    'batches: for batch in &batches {
        if crate::process::interrupted() {
            agent_failed = true;
            report.error = Some("interrupted".into());
            break;
        }
        if input.deadline.is_some_and(|d| Instant::now() >= d) {
            agent_failed = true;
            report.error = Some("deadline reached before all batches ran".into());
            break;
        }
        attempt += 1;
        let hint = input.runner.report_hint(input.run, attempt);
        let prompt = plan::render_prompt(batch, &hint);
        let outcome = invoke(
            prompt,
            attempt,
            &mut events,
            &mut report,
            &mut agent_changed,
        )?;
        if !outcome.success {
            agent_failed = true;
            report.error = outcome.error.clone();
            if let Some(s) = outcome.summary {
                report.summary = s;
            }
            break;
        }
        match outcome.report {
            Some(r) => reports.push(r),
            None => no_report = true,
        }
        if let Some(s) = outcome.summary.filter(|s| !s.is_empty()) {
            if !report.summary.is_empty() {
                report.summary.push_str("\n\n");
            }
            report.summary.push_str(&s);
        }
        if !input.verify || input.runner_kind == RunnerKind::Print || cfg.verify.commands.is_empty()
        {
            continue;
        }
        let mut fixes_left = cfg.agent.fix_attempts;
        loop {
            let v = verify::run(
                &cfg.verify.commands,
                &ws.roots.code_root,
                &verify_env,
                bounded(verify_timeout),
                &mut verify_log,
            );
            report
                .violations
                .extend(guard::restore(&hardened, &snap, &globs, &reverted)?);
            last_verify_ok = v.passed();
            let failure = v.first_failure().cloned();
            report.verification = v.results;
            let Some(failure) = failure else { break };
            if fixes_left == 0
                || input.deadline.is_some_and(|d| Instant::now() >= d)
                || crate::process::interrupted()
            {
                break;
            }
            fixes_left -= 1;
            attempt += 1;
            if !input.quiet {
                crate::output::note(
                    false,
                    paint(
                        DIM,
                        format!(
                            "verification failed ({}); asking the agent to fix it",
                            failure.command
                        ),
                    ),
                );
            }
            let hint = input.runner.report_hint(input.run, attempt);
            let prompt =
                plan::render_fix_prompt(batch, &hint, &failure.command, &failure.output_tail);
            let outcome = invoke(
                prompt,
                attempt,
                &mut events,
                &mut report,
                &mut agent_changed,
            )?;
            if !outcome.success {
                agent_failed = true;
                report.error = outcome.error.clone();
                break 'batches;
            }
            if let Some(r) = outcome.report {
                reports.push(r);
            }
        }
    }

    // Merge per-batch reports; later reports win per entity.
    for r in &reports {
        for (id, e) in &r.entities {
            report.entities.insert(id.clone(), e.status);
            if !e.notes.is_empty() {
                report.notes.insert(id.clone(), e.notes.clone());
            }
        }
    }
    for c in &input.changes {
        report
            .entities
            .entry(c.id.to_string())
            .or_insert(EntityStatus::Partial);
    }
    let _ = no_report;

    // What still differs, restricted to what the agent changed, never protected paths.
    let changed: BTreeSet<String> = guard::changed_paths(&hardened, &pre, &spec_prefix)?
        .into_iter()
        .filter(|p| agent_changed.contains(p) && !globs.is_match(p))
        .collect();
    report.changed_files = changed.iter().cloned().collect();
    report.outcome = if input.runner_kind == RunnerKind::Print {
        Outcome::Printed
    } else if agent_failed {
        Outcome::AgentFailed
    } else if !last_verify_ok {
        Outcome::VerifyFailed
    } else if changed.is_empty() {
        Outcome::NoChanges
    } else {
        Outcome::Implemented
    };

    // Record the lock (I3) unless nothing was implemented.
    let mut lock_written = false;
    if !matches!(report.outcome, Outcome::AgentFailed | Outcome::Printed) {
        let mut lock: Lockfile = loaded.lock.clone();
        let code_prefix = ws.roots.code_prefix.clone();
        for c in &input.changes {
            if report.entities.get(c.id.as_str()) == Some(&EntityStatus::Skipped) {
                continue;
            }
            let hints = code_hints(
                &reports,
                c.id.as_str(),
                &changed,
                &code_prefix,
                &spec_prefix,
                &ws.roots.repo_root,
            );
            record(&mut lock, ws, c, &hints);
        }
        for c in &input.cosmetic {
            record(&mut lock, ws, c, &[]);
        }
        if lock != loaded.lock {
            lock.write(&ws.lock_path())
                .context("could not write scripture.lock")?;
            lock_written = true;
        }
    }
    report.duration_ms = started.elapsed().as_millis() as u64;
    let _ = input.run.write_new(
        "summary.json",
        serde_json::to_string_pretty(&report)?.as_bytes(),
    );
    Ok(TxResult {
        report,
        changed,
        pre_dirty_spec,
        lock_written,
    })
}

/// Code hints for `id` from the agent reports, validated (prompt contract): regular files
/// in the change set, under the code root, outside the spec root; code-root-relative;
/// at most 100.
fn code_hints(
    reports: &[crate::agent::AgentReport],
    id: &str,
    changed: &BTreeSet<String>,
    code_prefix: &str,
    spec_prefix: &str,
    repo: &Path,
) -> Vec<String> {
    let mut out = BTreeSet::new();
    for r in reports {
        let Some(e) = r.entities.get(id) else {
            continue;
        };
        for f in &e.files {
            let f = f.trim().trim_start_matches("./");
            if f.chars().any(|c| c.is_control()) {
                continue;
            }
            // Accept repo-relative or code-root-relative paths.
            let repo_rel = if changed.contains(f) {
                f.to_string()
            } else {
                format!("{code_prefix}{f}")
            };
            if !changed.contains(&repo_rel)
                || repo_rel.starts_with(spec_prefix)
                || !repo_rel.starts_with(code_prefix)
            {
                continue;
            }
            let is_file = std::fs::symlink_metadata(repo.join(&repo_rel))
                .map(|m| m.is_file())
                .unwrap_or(false);
            if is_file {
                out.insert(repo_rel[code_prefix.len()..].to_string());
            }
        }
    }
    out.into_iter().take(100).collect()
}

/// The commit message for a local apply.
pub fn commit_message(changes: &[Change], run_id: &str) -> String {
    let first = changes
        .first()
        .map(|c| c.id.to_string())
        .unwrap_or_default();
    let more = if changes.len() > 1 {
        format!(" (+{} more)", changes.len() - 1)
    } else {
        String::new()
    };
    let mut msg = format!("scripture: implement {first}{more}\n\n");
    for c in changes {
        msg.push_str(&format!("- {} {}\n", c.kind.label(), c.id));
    }
    msg.push_str(&format!("\nScripture-Run: {run_id}\n"));
    for c in changes {
        if let Some(d) = c.digest {
            msg.push_str(&format!("Scripture-Entity: {} {}\n", c.id, d.short()));
        }
    }
    msg
}

/// Stages the agent's change set, the lock and the author's pre-existing spec edits,
/// then validates the staged tree against HEAD like the publisher validates carriers
/// (sync model §8.6): no protected paths, no spec edits beyond the lock and the
/// author's own, no symlinks, gitlinks or `.git` components. On failure everything is
/// unstaged again. `git` must be hardened.
pub fn stage(
    git: &Git,
    tx: &TxResult,
    loaded: &Loaded,
    lock_repo_path: &str,
) -> anyhow::Result<()> {
    anyhow::ensure!(
        git.is_hardened(),
        "staging after an agent needs a hardened git"
    );
    let mut paths: Vec<String> = tx.changed.iter().cloned().collect();
    paths.push(lock_repo_path.to_string());
    paths.extend(tx.pre_dirty_spec.iter().cloned());
    paths.sort();
    paths.dedup();
    git.add_paths(&paths).context("git add failed")?;
    if let Err(why) = validate_staged(git, tx, loaded, lock_repo_path) {
        let _ = git.run(&["reset", "-q"]);
        return Err(crate::exit::fail(
            crate::exit::AGENT,
            format!("refusing to commit the agent's changes: {why}"),
        ));
    }
    Ok(())
}

fn validate_staged(
    git: &Git,
    tx: &TxResult,
    loaded: &Loaded,
    lock_repo_path: &str,
) -> Result<(), String> {
    let spec_prefix = &loaded.ws.roots.spec_prefix;
    let globs = guard::protected_globs(&loaded.ws.config).map_err(|e| e.to_string())?;
    let index = git.write_tree().map_err(|e| e.to_string())?;
    let head = match git.head().map_err(|e| e.to_string())? {
        Some(_) => git.tree_of("HEAD").map_err(|e| e.to_string())?,
        // An unborn branch: compare against the empty tree.
        None => "4b825dc642cb6eb9a060e54bf8d69288fbee4904".to_string(),
    };
    let diff = git
        .diff_tree(&head, &index, crate::reconcile::publish::MAX_CHANGED_FILES)
        .map_err(|e| e.to_string())?;
    let allowed_spec: BTreeSet<&str> = tx
        .pre_dirty_spec
        .iter()
        .map(String::as_str)
        .chain([lock_repo_path])
        .collect();
    for ch in &diff {
        if ch.path.contains('\u{FFFD}') {
            return Err(format!("{} is not valid UTF-8", ch.path));
        }
        if ch.path.split('/').any(|c| {
            let l = c.to_ascii_lowercase();
            l == ".git" || l.starts_with(".git~") || l.starts_with("git~")
        }) {
            return Err(format!("forbidden path component in {}", ch.path));
        }
        if ch.new_mode == "120000" || ch.new_mode == "160000" {
            return Err(format!("{} would become a symlink or gitlink", ch.path));
        }
        if guard::in_prefix(&ch.path, spec_prefix) && !allowed_spec.contains(ch.path.as_str()) {
            return Err(format!("{} is a spec file", ch.path));
        }
        if globs.is_match(&ch.path) {
            return Err(format!("{} is a protected path", ch.path));
        }
    }
    Ok(())
}

impl Default for RunReport {
    fn default() -> Self {
        RunReport {
            schema: "scripture.run/v1".into(),
            run_id: String::new(),
            runner: String::new(),
            outcome: Outcome::Implemented,
            changes: Vec::new(),
            entities: BTreeMap::new(),
            summary: String::new(),
            notes: BTreeMap::new(),
            verification: Vec::new(),
            verification_configured: false,
            violations: Vec::new(),
            error: None,
            turns: 0,
            cost_usd: 0.0,
            duration_ms: 0,
            env_names: Vec::new(),
            changed_files: Vec::new(),
        }
    }
}

impl RunReport {
    /// Parses an untrusted report (from plan.json); unknown or malformed fields fall
    /// back to defaults. Text is sanitised at render time.
    pub fn from_untrusted(v: &serde_json::Value) -> RunReport {
        serde_json::from_value(v.clone()).unwrap_or_default()
    }
}
