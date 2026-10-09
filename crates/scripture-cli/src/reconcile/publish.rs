//! The publish phase (sync model §8.5–8.7, scripture/cli/publisher.md): re-observe,
//! re-decide, validate carrier trees, create our own commits, push with leases, and
//! render every piece of PR text ourselves.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::Context as _;
use scripture_core::git::Git;
use scripture_core::lock::{LOCK_FILE, LockEntry, Lockfile};
use scripture_core::status::{Change, ChangeKind};

use super::body;
use super::decide::{
    Cause, Decision, LABEL_ATTENTION, LABEL_FAILED, LABEL_REGENERATE, LABEL_REMOVAL, decide,
};
use super::marker::{self, Marker};
use super::observe::{BaseState, archive_name, branch_groups, fetch, observe};
use super::plan_file::{CARRIER_REF, INCOMING_REF, PlanFile, PlanGroup};
use super::{Row, bot_identity, print_table, temp_root};
use crate::cli::PublishArgs;
use crate::ctx::Ctx;
use crate::exit::{AGENT, FORGE, OK, USAGE, VERIFY, WithCode, fail};
use crate::forge::{Forge, NewPullRequest, forge_from_env};
use crate::guard;
use crate::sanitize::contains_secret;
use crate::transaction::{Outcome, RunReport};

pub const MAX_CHANGED_FILES: usize = 5000;

pub fn run_command(ctx: &Ctx, args: PublishArgs) -> anyhow::Result<u8> {
    let local = ctx.load()?;
    let git = local.require_git()?.clone();
    let cfg = &local.ws.config;
    let forge = forge_from_env(&git).code(FORGE)?;
    let base = if cfg.github.base.is_empty() {
        forge.default_branch().code(FORGE)?
    } else {
        cfg.github.base.clone()
    };
    let dir = args.dir.clone().unwrap_or_else(super::default_out);
    let plan = if dir.join(super::plan_file::PLAN_FILE).exists() {
        PlanFile::load(&dir).code(USAGE)?
    } else {
        PlanFile {
            schema: super::plan_file::SCHEMA.into(),
            groups: Vec::new(),
        }
    };
    let bundle = dir.join(super::plan_file::BUNDLE_FILE);
    if bundle.exists() && !plan.groups.is_empty() {
        import_bundle(&git, &bundle, cfg.github.max_diff_bytes).code(USAGE)?;
    }
    let retry: BTreeSet<String> = args
        .retry
        .iter()
        .filter(|r| !r.is_empty())
        .cloned()
        .collect();
    let from_bundle = bundle.exists() && !plan.groups.is_empty();
    publish(
        ctx,
        &git,
        forge.as_ref(),
        &plan,
        &args.remote,
        &base,
        &retry,
        args.dry_run,
        from_bundle,
    )
}

/// Imports carriers from an untrusted bundle into `refs/scripture/incoming/*`.
fn import_bundle(git: &Git, bundle: &std::path::Path, max_bytes: u64) -> anyhow::Result<()> {
    let meta = std::fs::symlink_metadata(bundle)?;
    anyhow::ensure!(meta.is_file(), "bundle is not a regular file");
    anyhow::ensure!(
        meta.len() <= max_bytes.saturating_mul(2),
        "bundle exceeds the size cap"
    );
    let path = bundle.display().to_string();
    git.run(&["bundle", "verify", "--quiet", &path])
        .context("bundle verification failed")?;
    let refspec = format!("{CARRIER_REF}*:{INCOMING_REF}*");
    git.run(&[
        "-c",
        "transfer.fsckObjects=true",
        "-c",
        "fetch.fsckObjects=true",
        "fetch",
        "--quiet",
        "--no-tags",
        &path,
        &refspec,
    ])
    .context("could not import the bundle")?;
    Ok(())
}

fn carrier_ref_name(group: &str) -> String {
    super::observe::branch_name("", group)
        .trim_start_matches("sync/")
        .to_string()
}

fn push(
    git: &Git,
    forge: &dyn Forge,
    remote: &str,
    local: &str,
    branch: &str,
    lease: Option<&str>,
    prefix: &str,
) -> anyhow::Result<()> {
    anyhow::ensure!(
        branch.starts_with(&format!("{prefix}sync/"))
            || branch.starts_with(&format!("{prefix}archive/")),
        "refusing to push outside {prefix}sync/ and {prefix}archive/ (I5)"
    );
    let lease_arg = format!(
        "--force-with-lease=refs/heads/{branch}:{}",
        lease.unwrap_or("")
    );
    let refspec = format!("{local}:refs/heads/{branch}");
    git.run_env(
        &[
            "push",
            "--quiet",
            "--no-verify",
            &lease_arg,
            remote,
            &refspec,
        ],
        &forge.git_auth_env(),
    )
    .with_context(|| format!("push to {branch} failed"))?;
    Ok(())
}

fn delete_branch(
    git: &Git,
    forge: &dyn Forge,
    remote: &str,
    branch: &str,
    tip: &str,
    prefix: &str,
) -> anyhow::Result<()> {
    anyhow::ensure!(
        branch.starts_with(&format!("{prefix}sync/")),
        "refusing to delete outside {prefix}sync/"
    );
    let lease_arg = format!("--force-with-lease=refs/heads/{branch}:{tip}");
    git.run_env(
        &[
            "push",
            "--quiet",
            "--no-verify",
            &lease_arg,
            remote,
            &format!(":refs/heads/{branch}"),
        ],
        &forge.git_auth_env(),
    )
    .with_context(|| format!("deleting {branch} failed"))?;
    Ok(())
}

/// The I3 lock entry expected for each id touched by the group's changes
/// (`None` = the entry must be absent).
fn expected_entries(changes: &[Change]) -> BTreeMap<String, Option<(String, String)>> {
    let mut out = BTreeMap::new();
    for c in changes {
        match &c.kind {
            ChangeKind::Removed => {
                out.insert(c.id.to_string(), None);
            }
            kind => {
                if let ChangeKind::Renamed { from } = kind {
                    out.insert(from.to_string(), None);
                }
                if let (Some(d), Some(p)) = (c.digest, &c.path) {
                    out.insert(c.id.to_string(), Some((d.to_string(), p.clone())));
                }
            }
        }
    }
    out
}

/// Validates a carrier tree against `base_at` (sync model §8.6). `cfg` is the
/// configuration at the observed base (never the plan's base).
pub fn validate_carrier(
    git: &Git,
    base_at: &BaseState,
    cfg: &scripture_core::Config,
    group: &str,
    carrier_tree: &str,
    outcome: Outcome,
) -> Result<(), String> {
    let ws = &base_at.loaded.ws;
    let spec_prefix = ws.roots.spec_prefix.clone();
    let code_prefix = ws.roots.code_prefix.clone();
    let lock_path = format!("{spec_prefix}{LOCK_FILE}");
    let base_tree = git.tree_of(&base_at.sha).map_err(|e| e.to_string())?;
    let diff = git
        .diff_tree(&base_tree, carrier_tree, MAX_CHANGED_FILES)
        .map_err(|e| e.to_string())?;
    let globs = guard::protected_globs(cfg).map_err(|e| e.to_string())?;
    let mut sizes = Vec::new();
    let mut regular_changed: BTreeSet<String> = BTreeSet::new();
    let mut code_changed = false;
    for ch in &diff {
        if ch.path.len() > 1024 || ch.path.split('/').count() > 64 {
            return Err(format!("path too long or too deep: {}", ch.path));
        }
        if ch.path.split('/').any(|c| {
            let l = c.to_ascii_lowercase();
            c == ".." || c == "." || l == ".git" || l.starts_with(".git~") || l.starts_with("git~")
        }) {
            return Err(format!("forbidden path component in {}", ch.path));
        }
        if ch.new_mode == "120000" || ch.new_mode == "160000" {
            return Err(format!("{} would become a symlink or gitlink", ch.path));
        }
        if guard::in_prefix(&ch.path, &spec_prefix) && !ch.path.eq_ignore_ascii_case(&lock_path) {
            return Err(format!("the carrier modifies the spec ({})", ch.path));
        }
        if globs.is_match(&ch.path) {
            return Err(format!(
                "the carrier modifies a protected path ({})",
                ch.path
            ));
        }
        if ch.path != lock_path {
            code_changed = true;
        }
        if ch.status != 'D' {
            sizes.push(ch.new_sha.clone());
            if (ch.new_mode == "100644" || ch.new_mode == "100755")
                && ch.path.starts_with(&code_prefix)
                && !guard::in_prefix(&ch.path, &spec_prefix)
            {
                regular_changed.insert(ch.path.clone());
            }
        }
    }
    let total = git.object_sizes(&sizes).map_err(|e| e.to_string())?;
    if total > cfg.github.max_diff_bytes {
        return Err(format!(
            "the carrier adds {total} bytes (limit {})",
            cfg.github.max_diff_bytes
        ));
    }
    // No two paths in the carrier may collide on case-insensitive file systems.
    let paths = git
        .tree_paths(carrier_tree, 200_000)
        .map_err(|e| e.to_string())?;
    let mut folded = BTreeSet::new();
    for p in &paths {
        if !folded.insert(p.to_lowercase()) {
            return Err(format!(
                "paths collide on case-insensitive file systems: {p}"
            ));
        }
    }
    if outcome == Outcome::NoChanges && code_changed {
        return Err("outcome no_changes, but the carrier changes code".into());
    }

    // Lock predicate.
    let l0_text = git
        .show_file(&base_at.sha, &lock_path)
        .map_err(|e| e.to_string())?
        .unwrap_or_default();
    let l0 = if l0_text.is_empty() {
        Lockfile::default()
    } else {
        Lockfile::parse(&l0_text).map_err(|e| e.to_string())?
    };
    let l1_text = git
        .show_file(carrier_tree, &lock_path)
        .map_err(|e| e.to_string())?
        .unwrap_or_default();
    if l1_text == l0_text {
        return Ok(()); // nothing recorded (e.g. all skipped, or the agent failed)
    }
    if outcome == Outcome::AgentFailed {
        return Err("outcome agent_failed, but the carrier changes the lock".into());
    }
    let l1 = Lockfile::parse(&l1_text).map_err(|e| format!("invalid lock in carrier: {e}"))?;
    if l1.to_canonical_string() != l1_text {
        return Err("the carrier's lock is not in canonical form".into());
    }
    let mut changes = base_at.actionable(group);
    changes.extend(base_at.cosmetic(group));
    let expected = expected_entries(&changes);
    // For renames, code hints carry over from the `from` entry.
    let baseline: BTreeMap<String, Option<&LockEntry>> = changes
        .iter()
        .map(|c| {
            let prev = match &c.kind {
                ChangeKind::Renamed { from } => l0.get(from.as_str()),
                _ => l0.get(c.id.as_str()),
            };
            (c.id.to_string(), prev)
        })
        .collect();
    let code_ok = |e: &LockEntry, prev: Option<&LockEntry>| -> bool {
        let mut sorted = e.code.clone();
        sorted.sort();
        sorted.dedup();
        sorted == e.code
            && e.code.len() <= 100
            && e.code.iter().all(|c| {
                prev.is_some_and(|p| p.code.contains(c))
                    || regular_changed.contains(&format!("{code_prefix}{c}"))
            })
    };
    let ids: BTreeSet<&String> = l0.entries.keys().chain(l1.entries.keys()).collect();
    for id in ids {
        let (a, b) = (l0.get(id), l1.get(id));
        let ok = match expected.get(id.as_str()) {
            Some(exp) => {
                a == b
                    || match (exp, b) {
                        (Some((d, p)), Some(e)) => {
                            let prev = baseline.get(id.as_str()).copied().flatten();
                            e.digest.to_string() == *d && e.path == *p && code_ok(e, prev)
                        }
                        (None, None) => true,
                        _ => false,
                    }
            }
            None => a == b,
        };
        if !ok {
            return Err(format!(
                "lock entry `{id}` doesn't match the spec at the base"
            ));
        }
    }
    Ok(())
}

fn title(group: &str, n: usize, outcome: Outcome) -> String {
    let prefix = match outcome {
        Outcome::AgentFailed => "[agent failed] ",
        Outcome::VerifyFailed => "[verification failed] ",
        _ => "",
    };
    format!(
        "{prefix}scripture: implement {group} ({n} change{})",
        if n == 1 { "" } else { "s" }
    )
}

fn commit_message(group: &str, changes: &[Change], m: &Marker) -> String {
    let mut msg = format!("scripture: implement {group}\n\n");
    for c in changes {
        msg.push_str(&format!("- {} {}\n", c.kind.label(), c.id));
    }
    msg.push('\n');
    msg.push_str(&m.trailer());
    msg.push('\n');
    msg
}

fn comment_once(forge: &dyn Forge, number: u64, key: &str, text: &str) -> anyhow::Result<()> {
    let marker = format!("<!-- scripture:comment:{key} -->");
    if forge
        .list_comments(number)?
        .iter()
        .any(|c| c.contains(&marker))
    {
        return Ok(());
    }
    forge.comment(number, &format!("{text}\n\n{marker}"))
}

#[allow(clippy::too_many_arguments)]
pub fn publish(
    ctx: &Ctx,
    git: &Git,
    forge: &dyn Forge,
    plan: &PlanFile,
    remote: &str,
    base: &str,
    retry: &BTreeSet<String>,
    dry_run: bool,
    from_bundle: bool,
) -> anyhow::Result<u8> {
    let tmp = temp_root();
    std::fs::create_dir_all(tmp.join("empty-hooks"))?;
    let git = git.hardened(&tmp.join("empty-hooks"));
    let local = ctx.load()?;
    let prefix = local.ws.config.github.branch_prefix.clone();
    if prefix.trim().is_empty() {
        return Err(fail(USAGE, "github.branch_prefix must not be empty"));
    }
    fetch(&git, forge, remote, base, &prefix).code(FORGE)?;
    let b_sha = git
        .rev_parse(&format!("refs/remotes/{remote}/{base}"))?
        .ok_or_else(|| fail(FORGE, "base branch not found"))?;
    let spec_prefix = local.ws.roots.spec_prefix.clone();
    let base_state = BaseState::load(&git, &b_sha, &spec_prefix, &tmp, "publish-base")?;
    let cfg = base_state.config().clone();
    let (bot_name, bot_email) = bot_identity(&cfg, forge);
    let identity = (bot_name.as_str(), bot_email.as_str());

    let mut groups: BTreeSet<String> = base_state.groups();
    groups.extend(branch_groups(&git, remote, &prefix)?.into_keys());
    groups.extend(plan.groups.iter().map(|g| g.group.clone()));
    let mut rows = Vec::new();
    let mut worst = OK;
    for g in &groups {
        // `retry` comes from the publisher's own (trusted) input, never from the plan.
        let (o, _) = observe(
            &git,
            forge,
            &base_state,
            remote,
            g,
            &bot_email,
            retry.contains(g),
        )
        .code(FORGE)?;
        let decision = decide(&o, cfg.github.max_regenerations);
        let branch = super::observe::branch_name(&prefix, g);
        let label = decision.label();
        if dry_run {
            rows.push(Row {
                group: g.clone(),
                decision: format!("would {label}"),
                detail: String::new(),
            });
            continue;
        }
        let result: anyhow::Result<(String, u8)> = (|| -> anyhow::Result<(String, u8)> {
            match &decision {
                Decision::Nothing(_) => Ok((String::new(), OK)),
                Decision::Refresh => {
                    if let Some(pr) = &o.open_pr
                        && pr.labels.iter().any(|l| l == LABEL_ATTENTION)
                    {
                        forge.remove_label(pr.number, LABEL_ATTENTION)?;
                    }
                    Ok((String::new(), OK))
                }
                Decision::Hold(reason) => {
                    if let Some(pr) = &o.open_pr {
                        if !pr.labels.iter().any(|l| l == LABEL_ATTENTION) {
                            forge.add_labels(pr.number, &[LABEL_ATTENTION.to_string()])?;
                        }
                        let key = format!(
                            "hold:{}",
                            &scripture_core::hash::blob_digest_bytes(reason.as_bytes()).to_string()
                                [..8]
                        );
                        comment_once(
                            forge,
                            pr.number,
                            &key,
                            &format!(
                                "Scripture is holding this PR: {reason}. Resolve it, or add the `{LABEL_REGENERATE}` label to hand the branch back (human commits are archived first)."
                            ),
                        )?;
                    }
                    Ok((reason.clone(), OK))
                }
                Decision::Close => {
                    let pr = o.open_pr.as_ref().expect("close needs a PR");
                    let mut m = marker::from_body(&pr.body).unwrap_or(Marker {
                        v: 1,
                        group: g.clone(),
                        desired: BTreeMap::new(),
                        outcome: "implemented".into(),
                        regenerations: 0,
                        attempted_at: crate::rundir::rfc3339_now(),
                        closed_by: None,
                    });
                    m.closed_by = Some("scripture".into());
                    let body = format!(
                        "{}\n\n{}",
                        pr.body
                            .rsplit_once("<!-- scripture:state ")
                            .map(|(h, _)| h)
                            .unwrap_or(&pr.body)
                            .trim_end(),
                        m.body()
                    );
                    forge.update_pr(pr.number, None, Some(&body), true)?;
                    forge.comment(
                        pr.number,
                        &format!("Superseded: nothing is pending for `{g}` on `{base}` any more."),
                    )?;
                    if let Some(tip) = &o.branch_tip
                        && !o.human
                    {
                        delete_branch(&git, forge, remote, &branch, tip, &prefix)?;
                    }
                    Ok((format!("closed #{}", pr.number), OK))
                }
                Decision::DeleteBranch => {
                    delete_branch(
                        &git,
                        forge,
                        remote,
                        &branch,
                        o.branch_tip.as_deref().unwrap_or_default(),
                        &prefix,
                    )?;
                    Ok(("deleted".into(), OK))
                }
                Decision::OpenPr => {
                    let m = o.marker.clone().expect("open needs a marker");
                    let pr = forge.create_pr(&NewPullRequest {
                        title: title(g, m.desired.len(), Outcome::Implemented),
                        head: branch.clone(),
                        base: base.to_string(),
                        body: body::render_recovered(g, &m),
                    })?;
                    forge.add_labels(pr.number, &cfg.github.labels)?;
                    Ok((format!("opened #{}", pr.number), OK))
                }
                Decision::Regenerate { cause, archive } => {
                    let Some(entry) = plan.groups.iter().find(|p| &p.group == g) else {
                        return Ok((
                            "skipped: no carrier in the plan (picked up next run)".into(),
                            OK,
                        ));
                    };
                    regenerate(
                        &git,
                        forge,
                        remote,
                        base,
                        &prefix,
                        &base_state,
                        &o,
                        entry,
                        *cause,
                        *archive,
                        identity,
                        &tmp,
                        from_bundle,
                    )
                }
            }
        })();
        match result {
            Ok((detail, code)) => {
                worst = worst.max(code);
                rows.push(Row {
                    group: g.clone(),
                    decision: label,
                    detail,
                });
            }
            Err(e) => {
                worst = worst.max(FORGE);
                rows.push(Row {
                    group: g.clone(),
                    decision: format!("FAILED: {label}"),
                    detail: format!("{e:#}"),
                });
            }
        }
    }
    print_table(&rows, "Scripture publish");
    Ok(worst)
}

#[allow(clippy::too_many_arguments)]
fn regenerate(
    git: &Git,
    forge: &dyn Forge,
    remote: &str,
    base: &str,
    prefix: &str,
    base_state: &BaseState,
    o: &super::decide::Observation,
    entry: &PlanGroup,
    cause: Cause,
    archive: bool,
    identity: (&str, &str),
    tmp: &std::path::Path,
    from_bundle: bool,
) -> anyhow::Result<(String, u8)> {
    let g = &o.group;
    let cfg = base_state.config();
    // The carrier must be the tip of the ref we imported (bundle) or created (all-in-one).
    let name = carrier_ref_name(g);
    let carrier_ref = if from_bundle {
        format!("{INCOMING_REF}{name}")
    } else {
        format!("{CARRIER_REF}{name}")
    };
    let carrier = git
        .rev_parse(&carrier_ref)?
        .ok_or_else(|| anyhow::anyhow!("carrier for {g} not found"))?;
    anyhow::ensure!(
        carrier == entry.carrier,
        "carrier ref doesn't match the plan"
    );
    // The plan's base must be on the base branch's first-parent chain, with the same
    // configuration and protected files as the base we observed.
    if !git.on_first_parent_chain(&entry.base_sha, &base_state.sha, 10_000)? {
        return Ok((
            "skipped: the plan's base is not on the base branch's first-parent chain".into(),
            OK,
        ));
    }
    let separate;
    let base_at: &BaseState = if entry.base_sha == base_state.sha {
        base_state
    } else {
        let changed = git.run(&[
            "diff",
            "--name-only",
            "-z",
            &entry.base_sha,
            &base_state.sha,
        ])?;
        let globs = guard::protected_globs(cfg)?;
        if changed
            .split('\0')
            .filter(|p| !p.is_empty())
            .any(|p| globs.is_match(p))
        {
            return Ok((
                "skipped: configuration or protected files changed since the plan ran".into(),
                OK,
            ));
        }
        separate = BaseState::load(
            git,
            &entry.base_sha,
            &base_state.loaded.ws.roots.spec_prefix,
            tmp,
            &format!("plan-base-{name}"),
        )?;
        &separate
    };
    let desired = base_state.desired(g);
    if base_at.desired(g) != desired {
        return Ok((
            "skipped: the spec changed after the plan ran (picked up next run)".into(),
            OK,
        ));
    }
    let mut report = RunReport::from_untrusted(&entry.report);
    // Only entities of this group may appear in the published report.
    let known: BTreeSet<String> = desired.keys().cloned().collect();
    report.entities.retain(|id, _| known.contains(id));
    report.notes.retain(|id, _| known.contains(id));
    let tree = git.tree_of(&entry.carrier)?;
    let (tree, outcome, rejection) =
        match validate_carrier(git, base_at, cfg, g, &tree, report.outcome) {
            Ok(()) => (tree, report.outcome, None),
            // Remember the rejection durably: an empty commit on the base, marked `rejected`.
            Err(why) => (
                git.tree_of(&entry.base_sha)?,
                Outcome::AgentFailed,
                Some(why),
            ),
        };
    let regenerations = match cause {
        Cause::Conflict => o.marker.as_ref().map(|m| m.regenerations + 1).unwrap_or(1),
        _ => 0,
    };
    let marker = Marker {
        v: 1,
        group: g.clone(),
        desired,
        outcome: if rejection.is_some() {
            "rejected".into()
        } else {
            outcome.as_str().to_string()
        },
        regenerations,
        attempted_at: crate::rundir::rfc3339_now(),
        closed_by: None,
    };
    if marker.body().len() > marker::MAX_MARKER_BYTES {
        return Ok(("REJECTED: too many entities in one group for the state marker; use group_by = \"system\"".into(), FORGE));
    }
    let mut changes = base_at.actionable(g);
    changes.extend(base_at.cosmetic(g));
    let message = commit_message(g, &changes, &marker);
    let commit = git.commit_tree(&tree, &entry.base_sha, &message, identity, None)?;
    let mut shown = report.clone();
    if let Some(why) = &rejection {
        shown.outcome = Outcome::AgentFailed;
        shown.error = Some(format!(
            "Scripture rejected the agent's output: {why}. Nothing from it was published."
        ));
    }
    let pr_body = body::render(
        &base_at.loaded.ws,
        forge,
        &entry.base_sha,
        g,
        &changes,
        &shown,
        Some(&marker),
    );
    let secrets = forge.secrets();
    let diff = git
        .run(&["diff", &entry.base_sha, &commit])
        .unwrap_or_default();
    if contains_secret(&pr_body, &secrets) || contains_secret(&diff, &secrets) {
        return Ok((
            "REJECTED: outgoing content contains a credential".into(),
            FORGE,
        ));
    }
    let branch = super::observe::branch_name(prefix, g);
    // Consume the hand-back label before pushing; a human re-applies it if the push fails.
    if let Some(pr) = &o.open_pr
        && pr.labels.iter().any(|x| x == LABEL_REGENERATE)
    {
        forge.remove_label(pr.number, LABEL_REGENERATE)?;
    }
    if archive && let Some(tip) = &o.branch_tip {
        let archive_branch = archive_name(prefix, g, tip);
        push(git, forge, remote, tip, &archive_branch, Some(""), prefix)?;
    }
    push(
        git,
        forge,
        remote,
        &commit,
        &branch,
        Some(o.branch_tip.as_deref().unwrap_or("")),
        prefix,
    )?;

    let pr_title = title(g, changes.len(), shown.outcome);
    let number = match &o.open_pr {
        Some(pr) => {
            forge.update_pr(pr.number, Some(&pr_title), Some(&pr_body), false)?;
            let why = match cause {
                Cause::SpecChanged => "the spec changed",
                Cause::Forced => "a retry was requested",
                Cause::Conflict => "it conflicted with the base branch",
            };
            forge.comment(
                pr.number,
                &format!(
                    "Regenerated because {why} (base `{}`).",
                    &base_state.sha[..12]
                ),
            )?;
            pr.number
        }
        None => {
            let number = forge
                .create_pr(&NewPullRequest {
                    title: pr_title,
                    head: branch.clone(),
                    base: base.to_string(),
                    body: pr_body,
                })?
                .number;
            if !cfg.github.reviewers.is_empty() {
                let _ = forge.request_reviewers(number, &cfg.github.reviewers);
            }
            number
        }
    };
    let mut labels = cfg.github.labels.clone();
    if changes.iter().any(|c| c.is_removal()) {
        labels.push(LABEL_REMOVAL.into());
    }
    let failed = matches!(shown.outcome, Outcome::AgentFailed | Outcome::VerifyFailed);
    if failed {
        labels.push(LABEL_FAILED.into());
    }
    forge.add_labels(number, &labels)?;
    if let Some(pr) = &o.open_pr {
        if pr.labels.iter().any(|x| x == LABEL_ATTENTION) {
            forge.remove_label(number, LABEL_ATTENTION)?;
        }
        if !failed && pr.labels.iter().any(|x| x == LABEL_FAILED) {
            forge.remove_label(number, LABEL_FAILED)?;
        }
    }
    if let Some(why) = rejection {
        return Ok((format!("#{number} REJECTED carrier: {why}"), FORGE));
    }
    let code = match outcome {
        Outcome::AgentFailed => AGENT,
        Outcome::VerifyFailed => VERIFY,
        _ => OK,
    };
    Ok((format!("#{number} ({})", outcome.as_str()), code))
}
