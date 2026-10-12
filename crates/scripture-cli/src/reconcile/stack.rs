//! Stacking (sync model §8.5, ADR-0013): the one definition of "the PR's branch with the
//! base merged in" that implement builds on and publish validates against.

use std::collections::BTreeSet;

use scripture_core::git::Git;
use scripture_core::lock::Lockfile;

use super::observe::is_human;

/// The branch `tip` with the base merged in: the tree and lock a stacked agent run starts
/// from (`M`).
#[derive(Debug, Clone)]
pub struct StackBase {
    pub tip: String,
    pub merge_base: String,
    /// `T_M`: the merge of base and tip, with the lock replaced by [`StackBase::lock`].
    pub tree: String,
    /// `L_M`: the base's lock plus the entries the branch itself changed.
    pub lock: Lockfile,
}

/// The lock rule for merging a set's branch with the base: start from the base's lock
/// and apply every entry the branch changed relative to the merge base.
pub fn merge_locks(on_base: &Lockfile, at_merge_base: &Lockfile, on_branch: &Lockfile) -> Lockfile {
    let mut merged = on_base.clone();
    let ids: BTreeSet<&String> = at_merge_base
        .entries
        .keys()
        .chain(on_branch.entries.keys())
        .collect();
    for id in ids {
        let (before, after) = (at_merge_base.get(id), on_branch.get(id));
        if before != after {
            match after {
                Some(e) => merged.set(id, e.clone()),
                None => {
                    merged.remove(id);
                }
            }
        }
    }
    merged
}

fn read_lock(git: &Git, rev: &str, lock_path: &str) -> anyhow::Result<Lockfile> {
    Ok(match git.show_file(rev, lock_path)? {
        Some(t) if !t.trim().is_empty() => Lockfile::parse(&t)?,
        _ => Lockfile::default(),
    })
}

/// Computes `M` for `tip` and `base_sha`. Conflicts are allowed only in the lock (they
/// are resolved by [`merge_locks`]); anything else is an error.
pub fn stack_base(
    git: &Git,
    tip: &str,
    base_sha: &str,
    lock_path: &str,
) -> anyhow::Result<StackBase> {
    let merge_base = git
        .merge_base(base_sha, tip)?
        .ok_or_else(|| anyhow::anyhow!("the branch shares no history with the base"))?;
    let lock = merge_locks(
        &read_lock(git, base_sha, lock_path)?,
        &read_lock(git, &merge_base, lock_path)?,
        &read_lock(git, tip, lock_path)?,
    );
    let (merged, conflicts) = git.merge_tree_full(base_sha, tip)?;
    let real: Vec<&String> = conflicts.iter().filter(|c| *c != lock_path).collect();
    anyhow::ensure!(
        real.is_empty(),
        "merging the base into the branch conflicts in {}",
        real.iter()
            .map(|s| s.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    );
    // Always the canonical merged lock, whether or not git could merge it textually.
    let blob = git.write_blob(lock.to_canonical_string().as_bytes())?;
    let tree = git.replace_in_tree(&merged, lock_path, &blob)?;
    Ok(StackBase {
        tip: tip.to_string(),
        merge_base,
        tree,
        lock,
    })
}

/// Paths changed by commits in `base..tip` that Scripture didn't make (a person's or
/// another agent's). For a merge commit, only what differs from the clean merge of its
/// parents counts.
pub fn others_paths(
    git: &Git,
    base_sha: &str,
    tip: &str,
    bot_email: &str,
) -> anyhow::Result<BTreeSet<String>> {
    let mut out = BTreeSet::new();
    for c in git.log_commits(&format!("{base_sha}..{tip}"))? {
        if !is_human(git, &c, bot_email) {
            continue;
        }
        let from = match c.parents.as_slice() {
            [] => "4b825dc642cb6eb9a060e54bf8d69288fbee4904".to_string(),
            [p] => git.tree_of(p)?,
            [a, b, ..] => git.merge_tree_full(a, b)?.0,
        };
        for ch in git.diff_tree(&from, &c.tree, super::publish::MAX_CHANGED_FILES)? {
            out.insert(ch.path);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use scripture_core::lock::LockEntry;

    fn entry(d: char) -> LockEntry {
        LockEntry {
            digest: d.to_string().repeat(40).parse().unwrap(),
            path: format!("{d}.md"),
            code: Vec::new(),
        }
    }

    #[test]
    fn the_branch_contributes_only_its_own_lock_changes() {
        let mut mb = Lockfile::default();
        mb.set("a", entry('a'));
        let mut base = mb.clone();
        base.set("b", entry('b')); // another set merged on the base
        let mut branch = mb.clone();
        branch.set("c", entry('c')); // this set implemented c
        branch.remove("a"); // and removed a
        let merged = merge_locks(&base, &mb, &branch);
        assert!(merged.get("b").is_some() && merged.get("c").is_some());
        assert!(merged.get("a").is_none());
    }
}
