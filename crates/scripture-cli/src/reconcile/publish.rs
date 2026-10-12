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
use super::observe::{BaseState, archive_name, branch_groups, fetch, observe, open_sets};
use super::plan_file::{BUNDLE_FILE, CARRIER_REF, INCOMING_REF, PLAN_FILE, PlanFile, PlanGroup};
use super::{Row, bot_identity, print_table, temp_root};
use crate::cli::PublishArgs;
use crate::ctx::Ctx;
use crate::exit::{AGENT, FORGE, OK, PROBLEMS, USAGE, VERIFY, WithCode, fail};
use crate::forge::{Forge, NewPullRequest, Scanning, forge_from_env};
use crate::guard;
use crate::sanitize::{contains_secret, tree_leak};
use crate::transaction::{Outcome, RunReport};

pub const MAX_CHANGED_FILES: usize = 5000;

/// What the implement phase handed over.
pub struct Input<'a> {
    pub plan: &'a PlanFile,
    /// An implement phase ran for this publish (a plan directory existed, or all-in-one).
    pub implement_ran: bool,
    /// Carriers come from an imported bundle (`refs/scripture/incoming/*`).
    pub from_bundle: bool,
    /// Groups with plan entries whose carriers couldn't be imported.
    pub unimportable: BTreeSet<String>,
}

/// A warning or error that should stand out in CI logs.
pub fn annotate(level: &str, message: &str) {
    let one_line = message.replace(['\r', '\n'], " ");
    if std::env::var_os("GITHUB_ACTIONS").is_some() {
        anstream::eprintln!("::{level}::{one_line}");
    } else {
        anstream::eprintln!("{level}: {one_line}");
    }
}

pub fn run_command(ctx: &Ctx, args: PublishArgs) -> anyhow::Result<u8> {
    let local = ctx.load()?;
    let git = local.require_git()?.clone();
    // Change sets come from the base's history: a shallow clone would compute others.
    super::require_full_history(&git)?;
    let cfg = &local.ws.config;
    let forge = forge_from_env(&git).code(FORGE)?;
    let base = if cfg.github.base.is_empty() {
        forge.default_branch().code(FORGE)?
    } else {
        cfg.github.base.clone()
    };
    let dir = args.dir.clone().unwrap_or_else(super::default_out);
    // The artefacts are untrusted. A bad one degrades to "no carriers", never to a
    // publish that can't close, hold or clean up other groups (sync model §8.5).
    let mut problems = Vec::new();
    let implement_ran = dir.join(PLAN_FILE).exists();
    let mut plan = if implement_ran {
        match PlanFile::load(&dir) {
            Ok((plan, warnings)) => {
                for w in warnings {
                    annotate("warning", &format!("plan.json: {w}"));
                }
                plan
            }
            Err(e) => {
                problems.push(format!(
                    "plan.json is unusable ({e:#}); publishing without it"
                ));
                PlanFile::new()
            }
        }
    } else {
        PlanFile::new()
    };
    let from_bundle = !plan.groups.is_empty();
    let mut unimportable = BTreeSet::new();
    if from_bundle {
        // The bundle's prerequisites (bases, stacked branch tips) must be present first.
        let prefix = cfg.github.branch_prefix.clone();
        fetch(&git, forge.as_ref(), &args.remote, &base, &prefix).code(FORGE)?;
        let bundle = dir.join(BUNDLE_FILE);
        let imported = if bundle.exists() {
            import_bundle(&git, &bundle, cfg.github.max_diff_bytes)
        } else {
            Err(anyhow::anyhow!("bundle.git is missing"))
        };
        if let Err(e) = imported {
            problems.push(format!(
                "the carrier bundle can't be imported ({e:#}); its groups are skipped"
            ));
            unimportable = plan.groups.iter().map(|g| g.group.clone()).collect();
            plan.groups.clear();
        }
    }
    for p in &problems {
        annotate("error", p);
    }
    let retry: BTreeSet<String> = args
        .retry
        .iter()
        .filter(|r| !r.is_empty())
        .cloned()
        .collect();
    let code = publish(
        ctx,
        &git,
        forge.as_ref(),
        &Input {
            plan: &plan,
            implement_ran,
            from_bundle,
            unimportable,
        },
        &args.remote,
        &base,
        &retry,
        args.dry_run,
    )?;
    Ok(if problems.is_empty() {
        code
    } else {
        code.max(FORGE)
    })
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
    // Forced: incoming refs are Scripture's own staging area, replaced on every import.
    let refspec = format!("+{CARRIER_REF}*:{INCOMING_REF}*");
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

/// What a stacked carrier is validated against (sync model §8.6): `M`, the set's branch
/// with the base merged in, and the work the stacked run was asked to do.
pub struct StackCtx {
    pub base: super::stack::StackBase,
    /// The set's changes pending against `M`'s lock.
    pub changes: Vec<Change>,
    /// Paths changed on the branch by commits Scripture didn't make.
    pub others: BTreeSet<String>,
}

/// Validates a carrier tree against `base_at` (sync model §8.6). `cfg` is the
/// configuration at the observed base (never the plan's base). Structural rules cover
/// the whole tree against the base; for a stack, sizes, `no_changes` and the lock
/// predicate are measured against `M` instead, and others' changes on the branch must
/// survive.
pub fn validate_carrier(
    git: &Git,
    base_at: &BaseState,
    cfg: &scripture_core::Config,
    group: &str,
    carrier_tree: &str,
    outcome: Outcome,
    stack: Option<&StackCtx>,
) -> Result<(), String> {
    let e = |e: anyhow::Error| format!("{e:#}");
    let ws = &base_at.loaded.ws;
    let spec_prefix = ws.roots.spec_prefix.clone();
    let code_prefix = ws.roots.code_prefix.clone();
    let lock_path = format!("{spec_prefix}{LOCK_FILE}");
    let base_tree = git.tree_of(&base_at.sha).map_err(|x| x.to_string())?;
    let diff = git
        .diff_tree(&base_tree, carrier_tree, MAX_CHANGED_FILES)
        .map_err(|x| x.to_string())?;
    let globs = guard::protected_globs(cfg).map_err(e)?;
    for ch in &diff {
        if ch.path.contains('\u{FFFD}') {
            return Err(format!("{} is not valid UTF-8", ch.path));
        }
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
        // Only the exact lock path is exempt; a case variant of it is a spec edit.
        if guard::in_prefix(&ch.path, &spec_prefix) && ch.path != lock_path {
            return Err(format!("the carrier modifies the spec ({})", ch.path));
        }
        if globs.is_match(&ch.path) {
            return Err(format!(
                "the carrier modifies a protected path ({})",
                ch.path
            ));
        }
    }
    // What this attempt changed: against the base, or against M for a stack.
    let delta = match stack {
        None => diff.clone(),
        Some(st) => git
            .diff_tree(&st.base.tree, carrier_tree, MAX_CHANGED_FILES)
            .map_err(|x| x.to_string())?,
    };
    let mut sizes = Vec::new();
    let mut regular_changed: BTreeSet<String> = BTreeSet::new();
    let mut code_changed = false;
    for ch in &delta {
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
    let total = git.object_sizes(&sizes).map_err(|x| x.to_string())?;
    if total > cfg.github.max_diff_bytes {
        return Err(format!(
            "the carrier adds {total} bytes (limit {})",
            cfg.github.max_diff_bytes
        ));
    }
    // No two paths in the carrier may collide on case-insensitive file systems.
    let paths = git
        .tree_paths(carrier_tree, 200_000)
        .map_err(|x| x.to_string())?;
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
    // Others' work on a stacked branch must survive: a carrier may change those files,
    // but not quietly put them back the way they were before the branch.
    if let Some(st) = stack {
        let others: Vec<&String> = st.others.iter().collect();
        let mut names = Vec::new();
        for p in &others {
            names.push(format!("{carrier_tree}:{p}"));
            names.push(format!("{}:{p}", st.base.merge_base));
            names.push(format!("{}:{p}", st.base.tip));
        }
        let ids = git.object_ids(&names).map_err(|x| x.to_string())?;
        for (p, v) in others.iter().zip(ids.chunks(3)) {
            let (now, before_branch, on_branch) = (&v[0], &v[1], &v[2]);
            if now == before_branch && on_branch != before_branch {
                return Err(format!(
                    "the carrier reverts changes someone else made on the branch ({p})"
                ));
            }
        }
    }

    // Lock predicate: against the base's lock, or M's for a stack.
    let (l0, l0_text) = match stack {
        Some(st) => (st.base.lock.clone(), st.base.lock.to_canonical_string()),
        None => {
            let text = git
                .show_file(&base_at.sha, &lock_path)
                .map_err(|x| x.to_string())?
                .unwrap_or_default();
            let lock = if text.is_empty() {
                Lockfile::default()
            } else {
                Lockfile::parse(&text).map_err(|x| x.to_string())?
            };
            (lock, text)
        }
    };
    let l1_text = git
        .show_file(carrier_tree, &lock_path)
        .map_err(|x| x.to_string())?
        .unwrap_or_default();
    if l1_text == l0_text {
        return Ok(()); // nothing recorded (e.g. all skipped, or the agent failed)
    }
    if outcome == Outcome::AgentFailed {
        return Err("outcome agent_failed, but the carrier changes the lock".into());
    }
    let l1 = Lockfile::parse(&l1_text).map_err(|x| format!("invalid lock in carrier: {x}"))?;
    if l1.to_canonical_string() != l1_text {
        return Err("the carrier's lock is not in canonical form".into());
    }
    let changes: Vec<Change> = match stack {
        Some(st) => st.changes.clone(),
        None => {
            let mut c = base_at.actionable(group);
            c.extend(base_at.cosmetic(group));
            c
        }
    };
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
    // Renames are atomic (sync model §8.6): both entries untouched, or the new id
    // recorded and the old one gone.
    for c in &changes {
        if let ChangeKind::Renamed { from } = &c.kind {
            let (from, to) = (from.as_str(), c.id.as_str());
            let untouched = l0.get(from) == l1.get(from) && l0.get(to) == l1.get(to);
            let done = l1.get(from).is_none() && l1.get(to).is_some();
            if !untouched && !done {
                return Err(format!(
                    "the lock records the rename {from} → {to} only partially"
                ));
            }
        }
    }
    Ok(())
}

/// `scripture: implement billing/invoice (+2 more)`, named after the set's first change.
fn headline(changes: &[Change]) -> String {
    let first = changes
        .iter()
        .find(|c| !c.cosmetic)
        .or(changes.first())
        .map(|c| c.id.to_string())
        .unwrap_or_else(|| "spec changes".into());
    match changes.len() {
        0 | 1 => format!("scripture: implement {first}"),
        n => format!("scripture: implement {first} (+{} more)", n - 1),
    }
}

fn title(changes: &[Change], outcome: Outcome) -> String {
    let prefix = match outcome {
        Outcome::AgentFailed => "[agent failed] ",
        Outcome::VerifyFailed => "[verification failed] ",
        _ => "",
    };
    format!("{prefix}{}", headline(changes))
}

fn commit_message(changes: &[Change], m: &Marker) -> String {
    let mut msg = format!("{}\n\n", headline(changes));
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

/// How a group ended up after publish (sync model I9).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tracked {
    /// An open PR, held PR, failure or rejection memory, or nothing pending.
    Yes,
    /// Not converged this run (skipped, deferred, failed).
    No,
}

#[allow(clippy::too_many_arguments)]
pub fn publish(
    ctx: &Ctx,
    git: &Git,
    forge: &dyn Forge,
    input: &Input<'_>,
    remote: &str,
    base: &str,
    retry: &BTreeSet<String>,
    dry_run: bool,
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
    let mut base_state = BaseState::load(&git, &b_sha, &spec_prefix, &tmp, "publish-base")?;
    let cfg = base_state.config().clone();
    // Every write goes through the scanner: titles, bodies and comments carrying a
    // credential (the forge's own, or one this process holds) are refused.
    let forge = Scanning::new(forge, crate::env::secret_values(&cfg.agent));
    let forge = &forge;
    let (bot_name, bot_email) = bot_identity(&cfg, forge)?;
    let identity = (bot_name.as_str(), bot_email.as_str());
    let plan = input.plan;

    // Only change sets publish computed itself: plan-supplied names can't steer it.
    let branches = branch_groups(&git, remote, &prefix)?;
    let open = open_sets(&git, forge, &branches, remote, &b_sha, &bot_email).code(FORGE)?;
    base_state.assign(&git, &open)?;
    let mut groups: BTreeSet<String> = base_state.keys();
    groups.extend(branches.into_keys());
    let mut rows = Vec::new();
    let mut worst = OK;
    for g in plan.groups.iter().map(|g| &g.group) {
        if !groups.contains(g) {
            rows.push(Row {
                group: g.clone(),
                decision: "ignored".into(),
                detail: "the plan names a group publish didn't observe".into(),
            });
        }
    }
    let mut untracked: Vec<String> = Vec::new();
    // Observe and decide everything first. Absorbed sets go last: each one closes only
    // once the surviving PR implements its changes.
    let mut planned = Vec::new();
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
        planned.push((g.clone(), o, decision));
    }
    planned.sort_by_key(|(_, _, d)| matches!(d, Decision::Absorbed { .. }));
    let lock_path = format!("{spec_prefix}{LOCK_FILE}");
    let mut covered: BTreeSet<String> = BTreeSet::new();
    for (g, o, decision) in &planned {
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
        let result: anyhow::Result<(String, u8, Tracked)> =
            (|| -> anyhow::Result<(String, u8, Tracked)> {
                match &decision {
                    Decision::Nothing(_) => Ok((String::new(), OK, Tracked::Yes)),
                    Decision::Refresh => {
                        if let Some(pr) = &o.open_pr
                            && pr.labels.iter().any(|l| l == LABEL_ATTENTION)
                        {
                            forge.remove_label(pr.number, LABEL_ATTENTION)?;
                        }
                        Ok((String::new(), OK, Tracked::Yes))
                    }
                    Decision::Hold(reason) => {
                        let pr = o.open_pr.as_ref().expect("decide holds only with a PR");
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
                                "Scripture is holding this PR: {reason}. Resolve it, or add the `{LABEL_REGENERATE}` label to rebuild the branch from the base (commits Scripture didn't make are archived first)."
                            ),
                        )?;
                        Ok((reason.clone(), OK, Tracked::Yes))
                    }
                    Decision::Close => {
                        let pr = o.open_pr.as_ref().expect("close needs a PR");
                        close_by_scripture(
                            forge,
                            pr,
                            g,
                            &format!(
                                "Superseded: nothing in this change set is pending on `{base}` any more."
                            ),
                        )?;
                        if let Some(tip) = &o.branch_tip
                            && !o.human
                        {
                            delete_branch(&git, forge, remote, &branch, tip, &prefix)?;
                        }
                        Ok((format!("closed #{}", pr.number), OK, Tracked::Yes))
                    }
                    Decision::MergeBase => {
                        let pr = o.open_pr.as_ref().expect("merge-base needs a PR");
                        let tip = o.branch_tip.as_deref().expect("merge-base needs a branch");
                        let sb = super::stack::stack_base(&git, tip, &base_state.sha, &lock_path)?;
                        let mut m = o.marker.clone().expect("merge-base needs a marker");
                        m.attempted_at = crate::rundir::rfc3339_now();
                        let message = format!(
                            "Merge `{base}` into this change set\n\nResolves conflicts in scripture.lock; no code changes.\n\n{}\n",
                            m.trailer()
                        );
                        let commit = git.commit_tree_with_parents(
                            &sb.tree,
                            &[tip, base_state.sha.as_str()],
                            &message,
                            identity,
                            None,
                        )?;
                        push(&git, forge, remote, &commit, &branch, Some(tip), &prefix)?;
                        comment_once(
                            forge,
                            pr.number,
                            &format!("merge-base:{}", &base_state.sha[..12]),
                            &format!(
                                "Merged `{base}` into this branch to resolve conflicts in `scripture.lock`. No code changed."
                            ),
                        )?;
                        Ok((
                            "merged the base (lock conflicts resolved)".into(),
                            OK,
                            Tracked::Yes,
                        ))
                    }
                    Decision::Absorbed {
                        into: survivor,
                        pr: into,
                    } => {
                        let pr = o.open_pr.as_ref().expect("absorbed needs a PR");
                        if !covered.contains(survivor) {
                            return Ok((
                                format!(
                                    "waiting: combined into #{into} once it implements these changes"
                                ),
                                OK,
                                Tracked::Yes,
                            ));
                        }
                        if let Some(tip) = &o.branch_tip {
                            // Others' commits are archived; Scripture's are in the PR.
                            if o.human {
                                let archive_branch = archive_name(&prefix, g, tip);
                                push(&git, forge, remote, tip, &archive_branch, Some(""), &prefix)?;
                            }
                        }
                        close_by_scripture(
                            forge,
                            pr,
                            g,
                            &format!(
                                "Combined into #{into}: a spec update changed documents in both change sets, so #{into} now implements them all and merging it lands them together.{}",
                                if o.human {
                                    " Commits on this branch that Scripture didn't make are kept on its archive branch."
                                } else {
                                    ""
                                }
                            ),
                        )?;
                        if let Some(tip) = &o.branch_tip {
                            delete_branch(&git, forge, remote, &branch, tip, &prefix)?;
                        }
                        Ok((
                            format!("closed #{}, combined into #{into}", pr.number),
                            OK,
                            Tracked::Yes,
                        ))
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
                        Ok(("deleted".into(), OK, Tracked::Yes))
                    }
                    Decision::OpenPr => {
                        let m = o.marker.clone().expect("open needs a marker");
                        let pr = forge.create_pr(&NewPullRequest {
                            title: title(&base_state.actionable(g), Outcome::Implemented),
                            head: branch.clone(),
                            base: base.to_string(),
                            body: body::render_recovered(g, &m),
                        })?;
                        forge.add_labels(pr.number, &cfg.github.labels)?;
                        Ok((format!("opened #{}", pr.number), OK, Tracked::Yes))
                    }
                    Decision::Stack | Decision::Regenerate { .. } => {
                        let (cause, archive, stack_on) = match &decision {
                            Decision::Regenerate { cause, archive } => (*cause, *archive, None),
                            _ => (Cause::SpecChanged, false, o.branch_tip.clone()),
                        };
                        let source = if input.unimportable.contains(g) {
                            return Ok((
                                "FAILED: the plan's carrier for this group couldn't be imported"
                                    .into(),
                                FORGE,
                                Tracked::No,
                            ));
                        } else if let Some(entry) = plan.entry(g) {
                            // Implement must have built on exactly the state publish sees.
                            if entry.stacked_on != stack_on {
                                return Ok((
                                    "skipped: implement built on a different branch state (picked up next run)".into(),
                                    OK,
                                    Tracked::No,
                                ));
                            }
                            Source::Carrier(entry)
                        } else if plan
                            .started(g)
                            .is_some_and(|s| s.base_sha == base_state.sha)
                        {
                            Source::Unfinished
                        } else if let Some(d) = plan.deferred(g) {
                            return Ok((format!("deferred: {}", d.reason), OK, Tracked::No));
                        } else if input.implement_ran
                            && plan.base_sha.as_deref() == Some(base_state.sha.as_str())
                        {
                            annotate(
                                "warning",
                                &format!(
                                    "implement and publish decided differently for `{g}` at the same base (did its PR change between the jobs?); picked up next run"
                                ),
                            );
                            return Ok((
                                "skipped: implement didn't attempt this group".into(),
                                OK,
                                Tracked::No,
                            ));
                        } else {
                            return Ok((
                                "skipped: no carrier in the plan (picked up next run)".into(),
                                OK,
                                Tracked::No,
                            ));
                        };
                        regenerate(
                            &git,
                            forge,
                            remote,
                            base,
                            &prefix,
                            &base_state,
                            o,
                            source,
                            cause,
                            archive,
                            stack_on.as_deref(),
                            identity,
                            &tmp,
                            input.from_bundle,
                        )
                    }
                }
            })();
        // A survivor that now implements its whole set lets absorbed sets close.
        if let Ok((_, code, Tracked::Yes)) = &result {
            let fine =
                |outcome: &str| matches!(outcome, "implemented" | "no_changes" | "verify_failed");
            let implements_all = match decision {
                Decision::Stack | Decision::Regenerate { .. } => *code == OK || *code == VERIFY,
                Decision::Refresh | Decision::MergeBase => o
                    .marker
                    .as_ref()
                    .is_some_and(|m| m.desired == o.desired && fine(&m.outcome)),
                _ => false,
            };
            if implements_all {
                covered.insert(g.clone());
            }
        }
        match result {
            Ok((detail, code, tracked)) => {
                worst = worst.max(code);
                if tracked == Tracked::No && !o.desired.is_empty() {
                    untracked.push(g.clone());
                }
                rows.push(Row {
                    group: g.clone(),
                    decision: label,
                    detail,
                });
            }
            Err(e) => {
                worst = worst.max(FORGE);
                if !o.desired.is_empty() {
                    untracked.push(g.clone());
                }
                rows.push(Row {
                    group: g.clone(),
                    decision: format!("FAILED: {label}"),
                    detail: format!("{e:#}"),
                });
            }
        }
    }
    // I9 (liveness): pending work must not sit untracked indefinitely with exit 0.
    if !dry_run && cfg.github.stale_after_hours > 0 {
        for g in &untracked {
            if let Some(age) = pending_age_hours(&git, &base_state, g)
                && age >= u64::from(cfg.github.stale_after_hours)
            {
                annotate(
                    "error",
                    &format!(
                        "`{g}` has had pending spec changes for {age} h without a tracked pull request (sync model I9). See the run table for why."
                    ),
                );
                worst = worst.max(PROBLEMS);
            }
        }
    }
    print_table(&rows, "Scripture publish");
    drop(base_state);
    let _ = std::fs::remove_dir_all(&tmp);
    Ok(worst)
}

/// Closes `pr` as Scripture's own decision: its marker gets `closed_by: scripture`, so
/// the close is never read as a reviewer's rejection.
fn close_by_scripture(
    forge: &dyn Forge,
    pr: &crate::forge::PullRequest,
    g: &str,
    comment: &str,
) -> anyhow::Result<()> {
    let mut m = marker::from_body(&pr.body)
        .filter(|m| m.group == g)
        .unwrap_or(Marker {
            v: 1,
            group: g.to_string(),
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
    forge.comment(pr.number, comment)
}

/// Hours since the newest commit on the base touching one of `group`'s pending specs.
fn pending_age_hours(git: &Git, base: &BaseState, group: &str) -> Option<u64> {
    let ws = &base.loaded.ws;
    let mut args: Vec<String> = vec![
        "log".into(),
        "-1".into(),
        "--format=%ct".into(),
        base.sha.clone(),
        "--".into(),
    ];
    for c in base.actionable(group) {
        args.push(ws.repo_path(c.display_path()));
    }
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let at: u64 = git.run(&refs).ok()?.trim().parse().ok()?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    Some(now.saturating_sub(at) / 3600)
}

/// Where a regeneration's tree comes from.
enum Source<'a> {
    /// A carrier produced by the implement phase (untrusted; validated).
    Carrier(&'a PlanGroup),
    /// Implement started the group at this base but never finished it: publish an
    /// empty `agent_failed` commit as failure memory (sync model §8.5).
    Unfinished,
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
    source: Source<'_>,
    cause: Cause,
    archive: bool,
    stack_on: Option<&str>,
    identity: (&str, &str),
    tmp: &std::path::Path,
    from_bundle: bool,
) -> anyhow::Result<(String, u8, Tracked)> {
    let g = &o.group;
    let cfg = base_state.config();
    let desired = base_state.desired(g);
    let separate;
    let (base_at, base_sha, tree, report, outcome, rejection): (
        &BaseState,
        String,
        String,
        RunReport,
        Outcome,
        Option<String>,
    ) = match source {
        Source::Unfinished => {
            let report = RunReport {
                outcome: Outcome::AgentFailed,
                error: Some(format!(
                    "The implement job stopped before it finished this group (a timeout or a lost runner). Nothing from the attempt was published. Add the `{LABEL_REGENERATE}` label or dispatch the workflow with `retry` to try again."
                )),
                ..Default::default()
            };
            // Failure memory leaves a stacked branch's content as it is.
            let kept = match stack_on {
                Some(tip) => git.tree_of(tip)?,
                None => git.tree_of(&base_state.sha)?,
            };
            (
                base_state,
                base_state.sha.clone(),
                kept,
                report,
                Outcome::AgentFailed,
                None,
            )
        }
        Source::Carrier(entry) => {
            // The carrier must be the tip of the ref we imported (bundle) or created
            // (all-in-one).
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
            // The plan's base must be on the base branch's first-parent chain, with the
            // same configuration and protected files as the base we observed.
            if !git.on_first_parent_chain(&entry.base_sha, &base_state.sha, 10_000)? {
                return Ok((
                    "skipped: the plan's base is not on the base branch's first-parent chain"
                        .into(),
                    OK,
                    Tracked::No,
                ));
            }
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
                        "skipped: configuration or protected files changed since the plan ran"
                            .into(),
                        OK,
                        Tracked::No,
                    ));
                }
                separate = {
                    let mut at = BaseState::load(
                        git,
                        &entry.base_sha,
                        &base_state.loaded.ws.roots.spec_prefix,
                        tmp,
                        &format!("plan-base-{name}"),
                    )?;
                    at.assign_like(base_state);
                    at
                };
                &separate
            };
            if base_at.desired(g) != desired {
                return Ok((
                    "skipped: the spec changed after the plan ran (picked up next run)".into(),
                    OK,
                    Tracked::No,
                ));
            }
            // Implement must have worked on the same change set publish computed.
            if entry.desired.as_ref().is_some_and(|d| *d != desired) {
                return Ok((
                    "skipped: implement computed a different change set (picked up next run)"
                        .into(),
                    OK,
                    Tracked::No,
                ));
            }
            let mut report = RunReport::from_untrusted(&entry.report);
            // Only entities of this group may appear in the published report.
            let known: BTreeSet<String> = desired.keys().cloned().collect();
            report.entities.retain(|id, _| known.contains(id));
            report.notes.retain(|id, _| known.contains(id));
            let tree = git.tree_of(&entry.carrier)?;
            // A failed stack publishes failure memory that keeps the PR as it was; the
            // carrier isn't used at all.
            if let Some(tip) = stack_on
                && report.outcome == Outcome::AgentFailed
            {
                let kept = git.tree_of(tip)?;
                return publish_commit(
                    git,
                    forge,
                    remote,
                    base,
                    prefix,
                    base_state,
                    o,
                    base_at,
                    &entry.base_sha,
                    kept,
                    report,
                    Outcome::AgentFailed,
                    None,
                    cause,
                    archive,
                    stack_on,
                    identity,
                );
            }
            let stack_ctx = match stack_on {
                None => None,
                Some(tip) => {
                    let lock_path = format!("{}{LOCK_FILE}", base_at.loaded.ws.roots.spec_prefix);
                    let sb = match super::stack::stack_base(git, tip, &base_at.sha, &lock_path) {
                        Ok(sb) => sb,
                        Err(why) => {
                            return Ok((
                                format!("skipped: can't stack ({why:#}); picked up next run"),
                                OK,
                                Tracked::No,
                            ));
                        }
                    };
                    let ids = base_state
                        .sets
                        .get(g.as_str())
                        .map(|s| s.ids.clone())
                        .unwrap_or_default();
                    let pending_vs_m = scripture_core::status::pending(
                        &base_at.loaded.ws,
                        &sb.lock,
                        base_at.loaded.blobs(),
                    );
                    let ours = |c: &&Change| {
                        ids.contains(c.id.as_str()) && !base_at.is_blocked(c.id.as_str())
                    };
                    let mut changes: Vec<Change> = pending_vs_m
                        .actionable(cfg)
                        .into_iter()
                        .filter(ours)
                        .cloned()
                        .collect();
                    changes.extend(
                        pending_vs_m
                            .auto_lockable(cfg)
                            .into_iter()
                            .filter(ours)
                            .cloned(),
                    );
                    Some(StackCtx {
                        others: super::stack::others_paths(git, &base_at.sha, tip, identity.1)?,
                        base: sb,
                        changes,
                    })
                }
            };
            let validation = if report.outcome == Outcome::Printed {
                Err("the outcome is `printed`; the print runner implements nothing".to_string())
            } else {
                validate_carrier(
                    git,
                    base_at,
                    cfg,
                    g,
                    &tree,
                    report.outcome,
                    stack_ctx.as_ref(),
                )
            };
            match validation {
                Ok(()) => {
                    let outcome = report.outcome;
                    (base_at, entry.base_sha.clone(), tree, report, outcome, None)
                }
                // Remember the rejection durably: an empty commit on the base, marked
                // `rejected`.
                Err(why) => (
                    base_at,
                    entry.base_sha.clone(),
                    match stack_on {
                        Some(tip) => git.tree_of(tip)?,
                        None => git.tree_of(&entry.base_sha)?,
                    },
                    report,
                    Outcome::AgentFailed,
                    Some(why),
                ),
            }
        }
    };
    publish_commit(
        git, forge, remote, base, prefix, base_state, o, base_at, &base_sha, tree, report, outcome,
        rejection, cause, archive, stack_on, identity,
    )
}

/// Builds Scripture's own commit for a set (marker, message, parents), renders the PR,
/// scans everything outgoing, pushes with a lease and updates the PR.
#[allow(clippy::too_many_arguments)]
fn publish_commit(
    git: &Git,
    forge: &dyn Forge,
    remote: &str,
    base: &str,
    prefix: &str,
    base_state: &BaseState,
    o: &super::decide::Observation,
    base_at: &BaseState,
    base_sha: &str,
    tree: String,
    report: RunReport,
    outcome: Outcome,
    rejection: Option<String>,
    cause: Cause,
    archive: bool,
    stack_on: Option<&str>,
    identity: (&str, &str),
) -> anyhow::Result<(String, u8, Tracked)> {
    let g = &o.group;
    let cfg = base_state.config();
    let desired = base_state.desired(g);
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
        return Ok((
            "REJECTED: too many entities in one group for the state marker; use group_by = \"system\"".into(),
            FORGE,
            Tracked::No,
        ));
    }
    let mut changes = base_at.actionable(g);
    changes.extend(base_at.cosmetic(g));
    let message = commit_message(&changes, &marker);
    // A regeneration starts from the base. A stack goes on top of the observed tip: as a
    // merge of the base when it carries the agent's work, or (failure memory) a plain
    // commit that changes nothing.
    let parents: Vec<&str> = match stack_on {
        None => vec![base_sha],
        Some(tip) if outcome == Outcome::AgentFailed || git.is_ancestor(base_sha, tip)? => {
            vec![tip]
        }
        Some(tip) => vec![tip, base_sha],
    };
    let commit = git.commit_tree_with_parents(&tree, &parents, &message, identity, None)?;
    let mut shown = report.clone();
    shown.outcome = outcome;
    if let Some(why) = &rejection {
        shown.error = Some(format!(
            "Scripture rejected the agent's output: {why}. Nothing from it was published."
        ));
    }
    let updates = base_state
        .sets
        .get(g.as_str())
        .map(|s| s.updates.as_slice())
        .unwrap_or_default();
    let pr_body = body::render(
        &base_at.loaded.ws,
        forge,
        base_sha,
        g,
        &changes,
        updates,
        &shown,
        Some(&marker),
    );
    let pr_title = title(&changes, shown.outcome);
    // Everything that leaves: the body, the title and every added or changed blob
    // (raw bytes, binary files included). A scan that can't complete fails closed.
    let secrets = forge.secrets();
    let leaked = contains_secret(&pr_body, &secrets)
        || contains_secret(&pr_title, &secrets)
        || tree_leak(
            git,
            // Only what this commit adds: the base, or the branch it stacks on.
            &match stack_on {
                Some(tip) => git.tree_of(tip)?,
                None => git.tree_of(base_sha)?,
            },
            &tree,
            &secrets,
            MAX_CHANGED_FILES,
        )
        .context("could not scan the outgoing commit for credentials")?
        .is_some();
    if leaked {
        return Ok((
            "REJECTED: outgoing content contains a credential".into(),
            FORGE,
            Tracked::No,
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

    let number = match &o.open_pr {
        Some(pr) => {
            forge.update_pr(pr.number, Some(&pr_title), Some(&pr_body), false)?;
            let note = if stack_on.is_some() {
                let before = o.marker.as_ref().map(|m| &m.desired);
                let joined = marker
                    .desired
                    .iter()
                    .filter(|(id, d)| before.and_then(|b| b.get(*id)) != Some(*d))
                    .count();
                if rejection.is_some() || outcome == Outcome::AgentFailed {
                    format!(
                        "{joined} new spec change(s) joined this change set, but implementing them failed (see the description). The branch still implements the earlier changes."
                    )
                } else {
                    format!(
                        "Stacked {joined} new spec change(s) onto this PR (base `{}`). Merging it lands the whole change set.",
                        &base_state.sha[..12]
                    )
                }
            } else {
                let why = match cause {
                    Cause::SpecChanged => "the spec changed",
                    Cause::Forced => "a rebuild was requested",
                    Cause::Conflict => "it conflicted with the base branch",
                };
                format!(
                    "Regenerated from the base because {why} (base `{}`).",
                    &base_state.sha[..12]
                )
            };
            forge.comment(pr.number, &note)?;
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
        return Ok((
            format!("#{number} REJECTED carrier: {why}"),
            FORGE,
            Tracked::Yes,
        ));
    }
    let code = match outcome {
        Outcome::AgentFailed => AGENT,
        Outcome::VerifyFailed => VERIFY,
        _ => OK,
    };
    Ok((
        format!("#{number} ({})", outcome.as_str()),
        code,
        Tracked::Yes,
    ))
}
