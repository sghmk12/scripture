//! Gathering observations (sync model §8.2): base state, branches, PRs.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::Context as _;
use scripture_core::config::Config;
use scripture_core::git::{CommitInfo, Git, MergeCheck};
use scripture_core::status::{Change, FrozenReason, StatusReport, is_actionable, pending};
use scripture_core::validate::{ValidateOptions, validate};
use scripture_core::{Severity, lock::LOCK_FILE};

use super::decide::Observation;
use super::marker::{self, Marker};
use super::sets::{self, ChangeSet, OpenSet};
use crate::ctx::{Loaded, load_at};
use crate::forge::Forge;

/// A detached worktree removed on drop.
pub struct TempWorktree {
    main: Git,
    pub path: PathBuf,
    pub git: Git,
}

impl TempWorktree {
    pub fn create(
        main: &Git,
        rev: &str,
        parent: &Path,
        name: &str,
    ) -> anyhow::Result<TempWorktree> {
        std::fs::create_dir_all(parent)?;
        let path = parent.join(name);
        let _ = main.worktree_remove(&path);
        let git = main
            .worktree_add(&path, rev)
            .with_context(|| format!("could not create a worktree at {rev}"))?;
        Ok(TempWorktree {
            main: main.clone(),
            path,
            git,
        })
    }
}

impl Drop for TempWorktree {
    fn drop(&mut self) {
        let _ = self.main.worktree_remove(&self.path);
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// The spec as of a base commit, split into change sets.
pub struct BaseState {
    pub sha: String,
    /// Kept alive so the worktree is removed when the state is dropped.
    _wt: TempWorktree,
    pub loaded: Loaded,
    pub report: StatusReport,
    /// Ids whose changes are blocked or whose lock entries are load-frozen.
    pub blocked: BTreeSet<String>,
    /// Change sets by key, once [`BaseState::assign`] ran.
    pub sets: BTreeMap<String, ChangeSet>,
    /// Id → change set key.
    set_of: BTreeMap<String, String>,
}

impl BaseState {
    pub fn load(
        main: &Git,
        sha: &str,
        spec_prefix: &str,
        tmp: &Path,
        name: &str,
    ) -> anyhow::Result<BaseState> {
        let wt = TempWorktree::create(main, sha, tmp, name)?;
        let loaded = load_at(&wt.path.join(spec_prefix.trim_end_matches('/')))?;
        loaded.require_valid_lock()?;
        let report = pending(&loaded.ws, &loaded.lock, loaded.blobs());
        let diags = validate(
            &loaded.ws,
            &loaded.graph,
            &ValidateOptions {
                lock: Some(&loaded.lock),
                ..Default::default()
            },
        );
        let mut blocked: BTreeSet<String> = BTreeSet::new();
        for c in &report.changes {
            // Transient reasons a change can't be implemented now: validation errors, or a
            // removal held because a load error may be hiding the entity's id.
            if c.held
                || diags
                    .iter()
                    .any(|d| d.severity == Severity::Error && d.entity.as_ref() == Some(&c.id))
            {
                blocked.insert(c.id.to_string());
            }
        }
        for (id, reason) in &report.frozen {
            if matches!(reason, FrozenReason::LoadError | FrozenReason::Duplicate)
                && loaded.lock.get(id.as_str()).is_some()
            {
                blocked.insert(id.to_string());
            }
        }
        Ok(BaseState {
            sha: sha.to_string(),
            _wt: wt,
            loaded,
            report,
            blocked,
            sets: BTreeMap::new(),
            set_of: BTreeMap::new(),
        })
    }

    /// Splits the pending changes into change sets (sync model §8.1), given the sets
    /// whose PRs are open.
    pub fn assign(
        &mut self,
        git: &Git,
        (open, rejected): &(Vec<OpenSet>, Vec<OpenSet>),
    ) -> anyhow::Result<()> {
        let mode = self.config().sync.group_by;
        let spec_prefix = self.loaded.ws.roots.spec_prefix.clone();
        let computed = sets::compute(
            git,
            &self.sha,
            &spec_prefix,
            mode,
            &self.report.changes,
            open,
            rejected,
        )?;
        self.adopt(computed);
        Ok(())
    }

    /// Uses another base's change sets (a plan's base: same sets, older commit).
    pub fn assign_like(&mut self, other: &BaseState) {
        self.adopt(other.sets.values().cloned().collect());
    }

    fn adopt(&mut self, computed: Vec<ChangeSet>) {
        self.set_of.clear();
        self.sets.clear();
        for set in computed {
            for id in &set.ids {
                self.set_of.insert(id.clone(), set.key.clone());
            }
            self.sets.insert(set.key.clone(), set);
        }
    }

    /// The change set key of an id, if it has pending work.
    pub fn set_of(&self, id: &str) -> Option<&str> {
        self.set_of.get(id).map(String::as_str)
    }

    fn in_set(&self, c: &Change, key: &str) -> bool {
        self.set_of(c.id.as_str()) == Some(key)
    }

    /// Blocked ids of a change set.
    pub fn blocked_in(&self, key: &str) -> BTreeSet<String> {
        self.sets
            .get(key)
            .map(|s| s.ids.intersection(&self.blocked).cloned().collect())
            .unwrap_or_default()
    }

    pub fn config(&self) -> &Config {
        &self.loaded.ws.config
    }

    pub fn is_blocked(&self, id: &str) -> bool {
        self.blocked.contains(id)
    }

    /// Actionable, non-blocked changes of the change set `key`.
    pub fn actionable(&self, key: &str) -> Vec<Change> {
        let cfg = self.config();
        self.report
            .changes
            .iter()
            .filter(|c| {
                self.in_set(c, key) && is_actionable(c, cfg) && !self.is_blocked(c.id.as_str())
            })
            .cloned()
            .collect()
    }

    /// Cosmetic changes of the change set `key` (auto-locked with its next commit).
    pub fn cosmetic(&self, key: &str) -> Vec<Change> {
        self.report
            .auto_lockable(self.config())
            .into_iter()
            .filter(|c| self.in_set(c, key))
            .cloned()
            .collect()
    }

    /// D_s: non-cosmetic, actionable, non-blocked changes → digest (None for removals).
    pub fn desired(&self, key: &str) -> BTreeMap<String, Option<String>> {
        self.actionable(key)
            .into_iter()
            .map(|c| (c.id.to_string(), c.digest.map(|d| d.to_string())))
            .collect()
    }

    /// Keys of every change set with pending changes.
    pub fn keys(&self) -> BTreeSet<String> {
        self.sets.keys().cloned().collect()
    }
}

/// The marker of the newest Scripture commit in `commits` (`base..tip`, oldest first)
/// for set `key`. Only these trailers are trusted for set membership: PR bodies can be
/// edited by anyone with write access.
pub fn last_bot_marker(
    git: &Git,
    commits: &[CommitInfo],
    bot_email: &str,
    key: &str,
) -> Option<Marker> {
    commits
        .iter()
        .rev()
        .filter(|c| is_bot(c, bot_email))
        .find_map(|c| {
            marker::from_message(
                &git.run(&["log", "-1", "--format=%B", &c.sha])
                    .unwrap_or_default(),
            )
            .filter(|m| m.group == key)
        })
}

/// Change sets with a branch: those whose PR is open (with the ids their newest bot
/// trailer covers), and those whose last PR a reviewer closed unmerged (with the ids
/// its marker covered), which keep their keys so rejection memory is found again.
pub fn open_sets(
    git: &Git,
    forge: &dyn Forge,
    branches: &BTreeMap<String, String>,
    remote: &str,
    base_sha: &str,
    bot_email: &str,
) -> anyhow::Result<(Vec<OpenSet>, Vec<OpenSet>)> {
    let mut open = Vec::new();
    let mut rejected = Vec::new();
    for (key, branch) in branches {
        let tip = git.rev_parse(&format!("refs/remotes/{remote}/{branch}"))?;
        if let Some(pr) = forge.find_open_pr(branch)? {
            let commits = match &tip {
                Some(t) => git.log_commits(&format!("{base_sha}..{t}"))?,
                None => Vec::new(),
            };
            open.push(OpenSet {
                key: key.clone(),
                pr: pr.number,
                ids: last_bot_marker(git, &commits, bot_email, key)
                    .map(|m| m.desired.into_keys().collect())
                    .unwrap_or_default(),
            });
            continue;
        }
        let closed = forge.closed_prs(branch)?;
        if let Some((pr, m)) = closed.iter().find_map(|p| {
            let m =
                marker::from_body(&p.body).filter(|m| &m.group == key && m.closed_by.is_none())?;
            (!p.merged).then_some((p, m))
        }) {
            rejected.push(OpenSet {
                key: key.clone(),
                pr: pr.number,
                ids: m.desired.into_keys().collect(),
            });
        }
    }
    Ok((open, rejected))
}

/// `<prefix>sync/<g'>` (sync model §8.1).
pub fn branch_name(prefix: &str, group: &str) -> String {
    let mut s: String = group
        .to_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '-'
            }
        })
        .collect();
    s = s.trim_matches('-').to_string();
    if s != group || s.is_empty() {
        let h = scripture_core::hash::blob_digest_bytes(group.as_bytes()).to_string();
        s = format!("{}{}{}", s, if s.is_empty() { "" } else { "-" }, &h[..6]);
    }
    format!("{prefix}sync/{s}")
}

pub fn archive_name(prefix: &str, group: &str, sha: &str) -> String {
    let b = branch_name(prefix, group);
    let g = b.rsplit('/').next().unwrap_or(group);
    format!("{prefix}archive/{g}/{}", &sha[..7.min(sha.len())])
}

pub fn is_bot(c: &CommitInfo, bot_email: &str) -> bool {
    c.author_email == bot_email && c.committer_email == bot_email
}

/// A commit is human unless both identities are the bot's; clean merges are mechanical.
pub fn is_human(git: &Git, c: &CommitInfo, bot_email: &str) -> bool {
    if c.parents.len() >= 2
        && let Ok(Some(tree)) = git.merge_tree(&c.parents[0], &c.parents[1])
        && tree == c.tree
    {
        return false;
    }
    !is_bot(c, bot_email)
}

/// Fetches the base and every bot branch (pruning deleted ones).
pub fn fetch(
    git: &Git,
    forge: &dyn Forge,
    remote: &str,
    base: &str,
    prefix: &str,
) -> anyhow::Result<()> {
    let base_spec = format!("+refs/heads/{base}:refs/remotes/{remote}/{base}");
    let sync_spec = format!("+refs/heads/{prefix}*:refs/remotes/{remote}/{prefix}*");
    git.run_env(
        &[
            "fetch",
            "--quiet",
            "--prune",
            "--no-tags",
            remote,
            &base_spec,
            &sync_spec,
        ],
        &forge.git_auth_env(),
    )
    .context("git fetch failed")?;
    Ok(())
}

/// Groups that have a remote bot branch, recovered from tip markers when possible.
pub fn branch_groups(
    git: &Git,
    remote: &str,
    prefix: &str,
) -> anyhow::Result<BTreeMap<String, String>> {
    let mut out = BTreeMap::new();
    for b in git.remote_branches(remote, &format!("{prefix}sync/"))? {
        let tip = format!("refs/remotes/{remote}/{b}");
        let msg = git
            .run(&["log", "-1", "--format=%B", &tip])
            .unwrap_or_default();
        let group = marker::from_message(&msg)
            .map(|m| m.group)
            .unwrap_or_else(|| b.rsplit('/').next().unwrap_or(&b).to_string());
        if branch_name(prefix, &group) == b {
            out.insert(group, b);
        }
    }
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
pub fn observe(
    git: &Git,
    forge: &dyn Forge,
    base: &BaseState,
    remote: &str,
    group: &str,
    bot_email: &str,
    retry: bool,
) -> anyhow::Result<(Observation, Option<String>)> {
    let prefix = &base.config().github.branch_prefix;
    let branch = branch_name(prefix, group);
    let tip = git.rev_parse(&format!("refs/remotes/{remote}/{branch}"))?;
    let commits = match &tip {
        Some(t) => git.log_commits(&format!("{}..{t}", base.sha))?,
        None => Vec::new(),
    };
    let human = commits.iter().any(|c| is_human(git, c, bot_email));
    let open_pr = forge.find_open_pr(&branch)?;
    let closed = if open_pr.is_none() {
        forge.closed_prs(&branch)?
    } else {
        Vec::new()
    };
    // The newest Scripture commit's trailer; the PR body only if the branch has none.
    let marker = last_bot_marker(git, &commits, bot_email, group).or_else(|| {
        if commits.iter().any(|c| is_bot(c, bot_email)) {
            return None;
        }
        open_pr
            .as_ref()
            .and_then(|p| marker::from_body(&p.body))
            .filter(|m| m.group == group)
    });
    let desired = base.desired(group);
    let lock_path = format!("{}{LOCK_FILE}", base.loaded.ws.roots.spec_prefix);
    // Code conflicts with the base, or conflicts confined to the lock (which Scripture
    // resolves itself, without an agent).
    let (conflicts, lock_conflict) = match (&tip, &open_pr) {
        (Some(t), Some(_)) => match git.merge_check(&base.sha, t)? {
            MergeCheck::Clean => (false, false),
            MergeCheck::Conflicts(files) if files.iter().all(|f| *f == lock_path) => (false, true),
            MergeCheck::Conflicts(_) => (true, false),
        },
        _ => (false, false),
    };
    let unstackable = match (&tip, &open_pr) {
        (Some(t), Some(_)) => stack_blocker(git, base, t, bot_email)?,
        _ => None,
    };
    let absorbed_into = base.sets.values().find_map(|s| {
        s.absorbed
            .iter()
            .any(|a| a.key == group)
            .then(|| s.open.as_ref().map(|o| (s.key.clone(), o.pr)))
            .flatten()
    });
    let obs = Observation {
        group: group.to_string(),
        desired,
        blocked: base.blocked_in(group),
        branch_tip: tip,
        ahead: !commits.is_empty(),
        human,
        open_pr,
        closed,
        marker,
        conflicts,
        lock_conflict,
        retry,
        unstackable,
        absorbed_into,
    };
    Ok((obs, Some(branch)))
}

/// Why new changes can't be stacked onto the branch at `tip`, if they can't: someone
/// else's commits there change spec files, the lock or protected paths, or merging the
/// base conflicts outside the lock (lock conflicts are resolved by Scripture).
pub fn stack_blocker(
    git: &Git,
    base: &BaseState,
    tip: &str,
    bot_email: &str,
) -> anyhow::Result<Option<String>> {
    let spec_prefix = &base.loaded.ws.roots.spec_prefix;
    let lock_path = format!("{spec_prefix}{LOCK_FILE}");
    let globs = crate::guard::protected_globs(base.config())?;
    let others = super::stack::others_paths(git, &base.sha, tip, bot_email)?;
    let bad: Vec<&str> = others
        .iter()
        .map(String::as_str)
        .filter(|p| crate::guard::in_prefix(p, spec_prefix) || globs.is_match(p))
        .take(5)
        .collect();
    if !bad.is_empty() {
        return Ok(Some(format!(
            "commits on the branch change spec, lock or protected files ({})",
            bad.join(", ")
        )));
    }
    if let MergeCheck::Conflicts(files) = git.merge_check(&base.sha, tip)? {
        let real: Vec<&str> = files
            .iter()
            .map(String::as_str)
            .filter(|f| *f != lock_path)
            .take(5)
            .collect();
        if !real.is_empty() {
            return Ok(Some(format!(
                "the branch conflicts with the base in {}",
                real.join(", ")
            )));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn branch_names_are_valid_and_stable() {
        assert_eq!(
            branch_name("scripture/", "billing"),
            "scripture/sync/billing"
        );
        assert_eq!(branch_name("scripture/", "root"), "scripture/sync/root");
        let odd = branch_name("scripture/", "Billing_Core");
        assert!(odd.starts_with("scripture/sync/billing-core-"), "{odd}");
        assert_eq!(odd, branch_name("scripture/", "Billing_Core"));
        for g in ["x.lock", "..", "a b", "ünï"] {
            assert!(Git::check_ref_format(&branch_name("scripture/", g)), "{g}");
        }
        assert_eq!(
            archive_name("scripture/", "billing", "abcdef1234"),
            "scripture/archive/billing/abcdef1"
        );
    }
}
