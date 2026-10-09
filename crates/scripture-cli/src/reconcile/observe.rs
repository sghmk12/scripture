//! Gathering observations (sync model §8.2): base state, branches, PRs.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::Context as _;
use scripture_core::config::Config;
use scripture_core::git::{CommitInfo, Git, MergeCheck};
use scripture_core::status::{Change, FrozenReason, StatusReport, is_actionable, pending};
use scripture_core::validate::{ValidateOptions, validate};
use scripture_core::{Severity, model::group_of};

use super::decide::Observation;
use super::marker::{self, Marker};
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

/// The spec as of a base commit.
pub struct BaseState {
    pub sha: String,
    /// Kept alive so the worktree is removed when the state is dropped.
    _wt: TempWorktree,
    pub loaded: Loaded,
    pub report: StatusReport,
    /// Ids (per group) whose changes are blocked or whose lock entries are load-frozen.
    pub blocked: BTreeMap<String, BTreeSet<String>>,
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
        let mut blocked: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for c in &report.changes {
            // Transient reasons a change can't be implemented now: validation errors, or a
            // removal held because a load error may be hiding the entity's id.
            if c.held
                || diags
                    .iter()
                    .any(|d| d.severity == Severity::Error && d.entity.as_ref() == Some(&c.id))
            {
                blocked
                    .entry(c.group.clone())
                    .or_default()
                    .insert(c.id.to_string());
            }
        }
        for (id, reason) in &report.frozen {
            if matches!(reason, FrozenReason::LoadError | FrozenReason::Duplicate)
                && let Some(entry) = loaded.lock.get(id.as_str())
            {
                blocked
                    .entry(group_of(id.as_str(), &entry.path))
                    .or_default()
                    .insert(id.to_string());
            }
        }
        Ok(BaseState {
            sha: sha.to_string(),
            _wt: wt,
            loaded,
            report,
            blocked,
        })
    }

    pub fn config(&self) -> &Config {
        &self.loaded.ws.config
    }

    fn is_blocked(&self, c: &Change) -> bool {
        self.blocked
            .get(&c.group)
            .is_some_and(|b| b.contains(c.id.as_str()))
    }

    /// Actionable, non-blocked changes of `group`.
    pub fn actionable(&self, group: &str) -> Vec<Change> {
        let cfg = self.config();
        self.report
            .changes
            .iter()
            .filter(|c| c.group == group && is_actionable(c, cfg) && !self.is_blocked(c))
            .cloned()
            .collect()
    }

    /// Cosmetic changes of `group` (auto-locked with the group's next commit).
    pub fn cosmetic(&self, group: &str) -> Vec<Change> {
        self.report
            .auto_lockable(self.config())
            .into_iter()
            .filter(|c| c.group == group)
            .cloned()
            .collect()
    }

    /// D_g: non-cosmetic, actionable, non-blocked changes → digest (None for removals).
    pub fn desired(&self, group: &str) -> BTreeMap<String, Option<String>> {
        self.actionable(group)
            .into_iter()
            .map(|c| (c.id.to_string(), c.digest.map(|d| d.to_string())))
            .collect()
    }

    pub fn groups(&self) -> BTreeSet<String> {
        self.report
            .changes
            .iter()
            .map(|c| c.group.clone())
            .collect()
    }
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
    let tip_marker: Option<Marker> = match &tip {
        Some(t) if !commits.is_empty() => {
            let info = git.commit_info(t).ok().flatten();
            if info.is_some_and(|c| is_bot(&c, bot_email)) {
                marker::from_message(
                    &git.run(&["log", "-1", "--format=%B", t])
                        .unwrap_or_default(),
                )
                .filter(|m| m.group == group)
            } else {
                None
            }
        }
        _ => None,
    };
    let marker = tip_marker.or_else(|| {
        open_pr
            .as_ref()
            .and_then(|p| marker::from_body(&p.body))
            .filter(|m| m.group == group)
    });
    let desired = base.desired(group);
    let conflicts = match (&tip, &open_pr) {
        (Some(t), Some(_)) if !human && marker.as_ref().is_some_and(|m| m.desired == desired) => {
            matches!(git.merge_check(&base.sha, t)?, MergeCheck::Conflicts(_))
        }
        _ => false,
    };
    let obs = Observation {
        group: group.to_string(),
        desired,
        blocked: base.blocked.get(group).cloned().unwrap_or_default(),
        branch_tip: tip,
        ahead: !commits.is_empty(),
        human,
        open_pr,
        closed,
        marker,
        conflicts,
        retry,
    };
    Ok((obs, Some(branch)))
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
