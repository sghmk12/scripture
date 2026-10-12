//! Change sets (sync model §8.1): which pending changes are implemented, reviewed and
//! merged together, as one branch and one pull request.
//!
//! With `group_by = "update"` (the default), a **spec update** is a first-parent commit
//! on the base branch that changes spec files. A pending change's *window* is the run of
//! updates that touched its file since the spec last matched the lock. Changes whose
//! windows share an update belong together, and so do the changes an open set's PR
//! already covers: each connected component is one change set. A component holding
//! several open sets keeps the oldest PR and absorbs the others.

use std::collections::{BTreeMap, BTreeSet};

use scripture_core::config::GroupBy;
use scripture_core::git::{Git, HistoryCommit};
use scripture_core::status::Change;

/// How far back the base's history is read to find spec updates.
pub const MAX_HISTORY: usize = 2000;

/// A spec update: a first-parent commit on the base that changed spec files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Update {
    pub sha: String,
    pub subject: String,
    /// Ids of this set whose window includes the update.
    pub ids: BTreeSet<String>,
}

/// A change set whose pull request is open, as its state marker records it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenSet {
    pub key: String,
    pub pr: u64,
    pub ids: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeSet {
    pub key: String,
    /// Ids of the pending changes in the set, plus those its open PR already covers.
    pub ids: BTreeSet<String>,
    /// The spec updates behind the set, oldest first.
    pub updates: Vec<Update>,
    /// The open set this one continues (its PR survives), if any.
    pub open: Option<OpenSet>,
    /// Other open sets combined into this one; their PRs are closed.
    pub absorbed: Vec<OpenSet>,
}

/// Splits `changes` (all pending changes at `base_sha`) into change sets.
pub fn compute(
    git: &Git,
    base_sha: &str,
    spec_prefix: &str,
    mode: GroupBy,
    changes: &[Change],
    open: &[OpenSet],
) -> anyhow::Result<Vec<ChangeSet>> {
    let (history, windows) = windows(git, base_sha, spec_prefix, changes)?;
    let mut dsu = Dsu::default();
    for c in changes {
        dsu.add(c.id.as_str());
    }
    match mode {
        GroupBy::Update => {
            for set in open {
                let mut ids = set.ids.iter();
                if let Some(first) = ids.next() {
                    dsu.add(first);
                    for id in ids {
                        dsu.union(first, id);
                    }
                }
            }
            let mut by_commit: BTreeMap<usize, Vec<&str>> = BTreeMap::new();
            for (id, w) in &windows {
                for &i in w {
                    by_commit.entry(i).or_default().push(id.as_str());
                }
            }
            for ids in by_commit.values() {
                for pair in ids.windows(2) {
                    dsu.union(pair[0], pair[1]);
                }
            }
        }
        GroupBy::System => {
            let mut first_of: BTreeMap<&str, &str> = BTreeMap::new();
            for c in changes {
                let first = *first_of.entry(c.group.as_str()).or_insert(c.id.as_str());
                dsu.union(first, c.id.as_str());
            }
        }
        GroupBy::Single => {
            if let Some(first) = changes.first() {
                for c in changes {
                    dsu.union(first.id.as_str(), c.id.as_str());
                }
            }
        }
    }

    let mut components: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for id in dsu.ids() {
        components.entry(dsu.find(&id)).or_default().insert(id);
    }
    let group_of: BTreeMap<&str, &str> = changes
        .iter()
        .map(|c| (c.id.as_str(), c.group.as_str()))
        .collect();
    let mut sets = Vec::new();
    for ids in components.into_values() {
        let mut opens: Vec<OpenSet> = open
            .iter()
            .filter(|s| mode == GroupBy::Update && s.ids.iter().any(|i| ids.contains(i)))
            .cloned()
            .collect();
        opens.sort_by_key(|s| s.pr);
        let survivor = (!opens.is_empty()).then(|| opens.remove(0));
        // Oldest first: history is newest first, so a larger index is older.
        let mut used: BTreeSet<usize> = BTreeSet::new();
        for id in &ids {
            used.extend(windows.get(id).into_iter().flatten().copied());
        }
        let updates: Vec<Update> = used
            .iter()
            .rev()
            .map(|&i| Update {
                sha: history[i].sha.clone(),
                subject: history[i].subject.clone(),
                ids: ids
                    .iter()
                    .filter(|id| windows.get(*id).is_some_and(|w| w.contains(&i)))
                    .cloned()
                    .collect(),
            })
            .collect();
        let key = match (&survivor, mode) {
            (Some(s), _) => s.key.clone(),
            (None, GroupBy::Single) => "all".to_string(),
            (None, GroupBy::System) => ids
                .iter()
                .find_map(|id| group_of.get(id.as_str()))
                .map(|g| g.to_string())
                .unwrap_or_else(|| "root".into()),
            (None, GroupBy::Update) => match updates.first() {
                Some(u) => u.sha[..12.min(u.sha.len())].to_string(),
                // No update in reach (history cut off): a stable key from the ids.
                None => {
                    let joined: Vec<&str> = ids.iter().map(String::as_str).collect();
                    let h = scripture_core::hash::blob_digest_bytes(joined.join("\n").as_bytes())
                        .to_string();
                    format!("s{}", &h[..11])
                }
            },
        };
        sets.push(ChangeSet {
            key,
            ids,
            updates,
            open: survivor,
            absorbed: opens,
        });
    }
    sets.sort_by(|a, b| a.key.cmp(&b.key));
    Ok(sets)
}

/// Id → indices (into the history) of the updates in its window.
type Windows = BTreeMap<String, Vec<usize>>;

/// The base's spec history (newest first) and every change's window.
fn windows(
    git: &Git,
    base_sha: &str,
    spec_prefix: &str,
    changes: &[Change],
) -> anyhow::Result<(Vec<HistoryCommit>, Windows)> {
    let history = git.first_parent_changes(base_sha, spec_prefix, MAX_HISTORY)?;
    // For each change: its paths, the locked digest, and the updates touching a path.
    struct Probe<'a> {
        id: &'a str,
        paths: Vec<String>,
        digest: Option<String>,
        candidates: Vec<usize>,
    }
    let mut probes = Vec::new();
    for c in changes {
        let mut paths: Vec<String> = Vec::new();
        if let Some(p) = &c.path {
            paths.push(format!("{spec_prefix}{p}"));
        }
        if let Some(l) = &c.locked {
            let p = format!("{spec_prefix}{}", l.path);
            if !paths.contains(&p) {
                paths.push(p);
            }
        }
        let candidates = history
            .iter()
            .enumerate()
            .filter(|(_, h)| h.paths.iter().any(|p| paths.contains(p)))
            .map(|(i, _)| i)
            .collect();
        probes.push(Probe {
            id: c.id.as_str(),
            paths,
            digest: c.locked.as_ref().map(|l| l.digest.to_string()),
            candidates,
        });
    }
    // What each path held just before each candidate update, in one git process.
    let mut names = Vec::new();
    for p in &probes {
        for &i in &p.candidates {
            for path in &p.paths {
                names.push(format!("{}^1:{path}", history[i].sha));
            }
        }
    }
    let ids = git.object_ids(&names)?;
    let mut answers = ids.into_iter();
    let mut out = BTreeMap::new();
    for p in probes {
        let mut window = Vec::new();
        let mut stopped = false;
        for &i in &p.candidates {
            let before: Vec<Option<String>> =
                p.paths.iter().map(|_| answers.next().flatten()).collect();
            if stopped {
                continue; // still consume this candidate's answers
            }
            window.push(i);
            // The window starts at the update that moved the spec away from the lock,
            // or that created the file.
            let was_locked = p.digest.is_some() && before.contains(&p.digest);
            let was_absent = before.iter().all(Option::is_none);
            if was_locked || was_absent {
                stopped = true;
            }
        }
        out.insert(p.id.to_string(), window);
    }
    Ok((history, out))
}

#[derive(Default)]
struct Dsu {
    parent: BTreeMap<String, String>,
}

impl Dsu {
    fn add(&mut self, id: &str) {
        self.parent
            .entry(id.to_string())
            .or_insert_with(|| id.to_string());
    }

    fn find(&mut self, id: &str) -> String {
        self.add(id);
        let mut root = id.to_string();
        while self.parent[&root] != root {
            root = self.parent[&root].clone();
        }
        // Path compression.
        let mut cur = id.to_string();
        while self.parent[&cur] != root {
            let next = self.parent[&cur].clone();
            self.parent.insert(cur, root.clone());
            cur = next;
        }
        root
    }

    fn union(&mut self, a: &str, b: &str) {
        let (ra, rb) = (self.find(a), self.find(b));
        if ra != rb {
            // Deterministic: the smaller id is the root.
            let (keep, other) = if ra < rb { (ra, rb) } else { (rb, ra) };
            self.parent.insert(other, keep);
        }
    }

    fn ids(&self) -> Vec<String> {
        self.parent.keys().cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    struct Repo {
        dir: tempfile::TempDir,
    }

    impl Repo {
        fn new() -> Repo {
            let r = Repo {
                dir: tempfile::tempdir().unwrap(),
            };
            r.git(&["init", "-q", "-b", "main"]);
            r.git(&["config", "user.email", "t@example.com"]);
            r.git(&["config", "user.name", "T"]);
            r.commit(&[("scripture/scripture.toml", "version = 1\n")], "init");
            r
        }

        fn git(&self, args: &[&str]) -> String {
            let out = Command::new("git")
                .args(args)
                .current_dir(self.dir.path())
                .output()
                .unwrap();
            assert!(out.status.success(), "{args:?}");
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        }

        fn commit(&self, files: &[(&str, &str)], msg: &str) -> String {
            for (p, t) in files {
                let path = self.dir.path().join(p);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, t).unwrap();
            }
            self.git(&["add", "-A"]);
            self.git(&["commit", "-q", "-m", msg]);
            self.git(&["rev-parse", "HEAD"])
        }

        fn sets(&self, lock_text: &str, open: &[OpenSet]) -> Vec<ChangeSet> {
            let root = self.dir.path().join("scripture");
            std::fs::write(root.join("scripture.lock"), lock_text).unwrap();
            let loaded = crate::ctx::load_at(&root).unwrap();
            let git = Git::discover(self.dir.path()).unwrap().unwrap();
            let report = scripture_core::status::pending(&loaded.ws, &loaded.lock, loaded.blobs());
            let head = self.git(&["rev-parse", "HEAD"]);
            compute(
                &git,
                &head,
                "scripture/",
                GroupBy::Update,
                &report.changes,
                open,
            )
            .unwrap()
        }
    }

    fn ids(set: &ChangeSet) -> Vec<&str> {
        set.ids.iter().map(String::as_str).collect()
    }

    #[test]
    fn updates_that_share_a_doc_form_one_set() {
        let r = Repo::new();
        let u1 = r.commit(
            &[("scripture/a.md", "# A\n"), ("scripture/b.md", "# B\n")],
            "add a and b",
        );
        r.commit(&[("scripture/c.md", "# C\n")], "add c");
        r.commit(&[("scripture/b.md", "# B, edited\n")], "edit b");
        let sets = r.sets("", &[]);
        assert_eq!(sets.len(), 2, "{sets:#?}");
        let ab = sets.iter().find(|s| s.ids.contains("a")).unwrap();
        assert_eq!(ids(ab), ["a", "b"]);
        assert_eq!(ab.key, u1[..12]);
        assert_eq!(ab.updates.len(), 2, "both updates touched the set");
        let c = sets.iter().find(|s| s.ids.contains("c")).unwrap();
        assert_eq!(ids(c), ["c"]);
    }

    #[test]
    fn an_open_set_absorbs_overlapping_updates_and_bridges_combine() {
        let r = Repo::new();
        r.commit(&[("scripture/a.md", "# A\n")], "add a");
        r.commit(&[("scripture/c.md", "# C\n")], "add c");
        r.commit(
            &[("scripture/d.md", "# D\n"), ("scripture/a.md", "# A2\n")],
            "add d, edit a",
        );
        let open = [
            OpenSet {
                key: "aaaa".into(),
                pr: 1,
                ids: ["a".to_string()].into(),
            },
            OpenSet {
                key: "cccc".into(),
                pr: 2,
                ids: ["c".to_string()].into(),
            },
        ];
        let sets = r.sets("", &open);
        assert_eq!(sets.len(), 2, "{sets:#?}");
        let a = sets.iter().find(|s| s.key == "aaaa").unwrap();
        assert_eq!(ids(a), ["a", "d"], "d stacks onto the open set with a");
        assert!(a.absorbed.is_empty());

        // An update touching docs of both open sets combines them into the older PR.
        r.commit(
            &[("scripture/a.md", "# A3\n"), ("scripture/c.md", "# C2\n")],
            "edit a and c",
        );
        let sets = r.sets("", &open);
        assert_eq!(sets.len(), 1, "{sets:#?}");
        assert_eq!(sets[0].key, "aaaa");
        assert_eq!(ids(&sets[0]), ["a", "c", "d"]);
        assert_eq!(sets[0].absorbed.len(), 1);
        assert_eq!(sets[0].absorbed[0].key, "cccc");
    }

    #[test]
    fn a_window_starts_where_the_spec_left_the_lock() {
        let r = Repo::new();
        r.commit(
            &[("scripture/a.md", "# A\n"), ("scripture/b.md", "# B\n")],
            "add a and b together",
        );
        // Lock both as implemented at this state.
        let root = r.dir.path().join("scripture");
        let loaded = crate::ctx::load_at(&root).unwrap();
        let lock = scripture_core::status::lock_all(&loaded.ws, &loaded.lock);
        let lock_text = lock.to_canonical_string();
        // Later, a and b change in separate updates: they are separate sets now.
        r.commit(&[("scripture/a.md", "# A2\n")], "edit a");
        r.commit(&[("scripture/b.md", "# B2\n")], "edit b");
        let sets = r.sets(&lock_text, &[]);
        assert_eq!(sets.len(), 2, "{sets:#?}");
        assert!(sets.iter().all(|s| s.updates.len() == 1));
    }
}
