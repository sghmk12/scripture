//! Pending changes between a workspace and its lock (sync model §1–4).

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::Serialize;

use crate::config::{Config, Cosmetic, Removals};
use crate::diff::is_cosmetic;
use crate::hash::Digest;
use crate::lock::{LockEntry, Lockfile};
use crate::model::{Entity, EntityId, LinkTarget, group_of};
use crate::workspace::Workspace;

/// Reads old spec content by digest.
pub trait BlobSource {
    fn read_blob(&self, digest: &Digest) -> Option<String>;
    /// Hint that these digests will be read soon (lets git batch them).
    fn prefetch(&self, _digests: &[Digest]) {}
}

/// A blob source with no history (non-git contexts, tests).
pub struct NoBlobs;

impl BlobSource for NoBlobs {
    fn read_blob(&self, _: &Digest) -> Option<String> {
        None
    }
}

/// An in-memory blob source.
#[derive(Default)]
pub struct MapBlobs(pub HashMap<Digest, String>);

impl MapBlobs {
    pub fn add(&mut self, text: &str) -> Digest {
        let d = crate::hash::blob_digest(text);
        self.0
            .insert(d, crate::hash::normalize_newlines(text).into_owned());
        d
    }
}

impl BlobSource for MapBlobs {
    fn read_blob(&self, digest: &Digest) -> Option<String> {
        self.0.get(digest).cloned()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ChangeKind {
    Added,
    Modified,
    Removed,
    Renamed { from: EntityId },
}

impl ChangeKind {
    pub fn label(&self) -> &'static str {
        match self {
            ChangeKind::Added => "added",
            ChangeKind::Modified => "modified",
            ChangeKind::Removed => "removed",
            ChangeKind::Renamed { .. } => "renamed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Change {
    pub id: EntityId,
    #[serde(flatten)]
    pub kind: ChangeKind,
    pub cosmetic: bool,
    pub group: String,
    /// Current spec path (None for removals).
    pub path: Option<String>,
    /// Current digest (None for removals).
    pub digest: Option<Digest>,
    /// The previous lock entry (for renames, the `from` entry).
    pub locked: Option<LockEntry>,
    /// Whether the previous content could be read (always true for additions).
    pub previous_available: bool,
    /// A removal held because a load error may be hiding the entity's id.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub held: bool,
}

impl Change {
    pub fn is_removal(&self) -> bool {
        matches!(self.kind, ChangeKind::Removed)
    }

    /// The spec path to show for this change (current, else last locked).
    pub fn display_path(&self) -> &str {
        self.path
            .as_deref()
            .or(self.locked.as_ref().map(|l| l.path.as_str()))
            .unwrap_or("")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FrozenReason {
    Draft,
    LoadError,
    Duplicate,
    Ignored,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct StatusReport {
    pub changes: Vec<Change>,
    pub frozen: Vec<(EntityId, FrozenReason)>,
    pub in_sync: usize,
}

impl StatusReport {
    /// Changes an agent should implement: excludes cosmetic changes (when auto-locked)
    /// and report-only removals.
    pub fn actionable(&self, cfg: &Config) -> Vec<&Change> {
        self.changes
            .iter()
            .filter(|c| is_actionable(c, cfg))
            .collect()
    }

    /// Cosmetic changes that are locked without an agent run.
    pub fn auto_lockable(&self, cfg: &Config) -> Vec<&Change> {
        self.changes
            .iter()
            .filter(|c| c.cosmetic && cfg.sync.cosmetic == Cosmetic::AutoLock)
            .collect()
    }

    /// Removals that are reported but never sent to an agent.
    pub fn report_only(&self, cfg: &Config) -> Vec<&Change> {
        self.changes
            .iter()
            .filter(|c| is_report_only(c, cfg))
            .collect()
    }

    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }
}

pub fn is_report_only(c: &Change, cfg: &Config) -> bool {
    c.is_removal() && (cfg.sync.removals == Removals::Report || !c.previous_available || c.held)
}

pub fn is_actionable(c: &Change, cfg: &Config) -> bool {
    !(c.cosmetic && cfg.sync.cosmetic == Cosmetic::AutoLock) && !is_report_only(c, cfg)
}

/// Computes pending changes. See the sync model for the normative definition.
pub fn pending(ws: &Workspace, lock: &Lockfile, blobs: &dyn BlobSource) -> StatusReport {
    let mut report = StatusReport::default();
    let syncable: Vec<&Entity> = ws.syncable().collect();
    let syncable_ids: HashSet<&str> = syncable.iter().map(|e| e.id.as_str()).collect();

    let mut added: Vec<&Entity> = Vec::new();
    let mut modified: Vec<(&Entity, &LockEntry)> = Vec::new();
    for e in &syncable {
        match lock.get(e.id.as_str()) {
            None => added.push(e),
            Some(l) if l.digest != e.digest || l.path != e.path => modified.push((e, l)),
            Some(_) => report.in_sync += 1,
        }
    }

    // Lock entries without a syncable entity of the same id: frozen, same-path renames
    // (pinned id changed), or removal candidates.
    let mut removed: Vec<(&String, &LockEntry)> = Vec::new();
    let mut renames: Vec<(&Entity, &String, &LockEntry)> = Vec::new();
    let mut paired_added: HashSet<&str> = HashSet::new();
    for (id, entry) in &lock.entries {
        if syncable_ids.contains(id.as_str()) {
            continue;
        }
        if let Some(e) = ws.get(id) {
            report.frozen.push((e.id.clone(), frozen_reason(ws, e)));
            continue;
        }
        if ws.is_ignored(&entry.path) {
            report
                .frozen
                .push((EntityId::new(id.clone()), FrozenReason::Ignored));
            continue;
        }
        if ws.has_file(&entry.path) {
            match ws.by_path(&entry.path) {
                Some(e) if ws.is_syncable(e) && added.iter().any(|a| a.id == e.id) => {
                    // Same path, new id (a pinned id changed): a rename.
                    renames.push((e, id, entry));
                    paired_added.insert(e.id.as_str());
                }
                // The path now belongs to another, already-locked entity: this id is gone.
                Some(e) if ws.is_syncable(e) => removed.push((id, entry)),
                Some(e) => report
                    .frozen
                    .push((EntityId::new(id.clone()), frozen_reason(ws, e))),
                None => report
                    .frozen
                    .push((EntityId::new(id.clone()), FrozenReason::LoadError)),
            }
            continue;
        }
        removed.push((id, entry));
    }

    // Exact renames: one-to-one within each digest class.
    let mut by_digest_removed: BTreeMap<Digest, Vec<usize>> = BTreeMap::new();
    for (i, (_, entry)) in removed.iter().enumerate() {
        by_digest_removed.entry(entry.digest).or_default().push(i);
    }
    let mut by_digest_added: BTreeMap<Digest, Vec<&Entity>> = BTreeMap::new();
    for a in &added {
        if !paired_added.contains(a.id.as_str()) {
            by_digest_added.entry(a.digest).or_default().push(a);
        }
    }
    let mut paired_removed: HashSet<usize> = HashSet::new();
    for (digest, rs) in &by_digest_removed {
        if let Some(adds) = by_digest_added.get(digest)
            && rs.len() == 1
            && adds.len() == 1
        {
            let (id, entry) = removed[rs[0]];
            renames.push((adds[0], id, entry));
            paired_added.insert(adds[0].id.as_str());
            paired_removed.insert(rs[0]);
        }
    }

    // Old content for cosmetic checks and for flagging unavailable history.
    let mut wanted: Vec<Digest> = modified.iter().map(|(_, l)| l.digest).collect();
    wanted.extend(renames.iter().map(|(_, _, l)| l.digest));
    wanted.extend(removed.iter().map(|(_, l)| l.digest));
    blobs.prefetch(&wanted);

    for e in added {
        if paired_added.contains(e.id.as_str()) {
            continue;
        }
        report.changes.push(Change {
            id: e.id.clone(),
            kind: ChangeKind::Added,
            cosmetic: false,
            group: group_of(e.id.as_str(), &e.path),
            path: Some(e.path.clone()),
            digest: Some(e.digest),
            locked: None,
            previous_available: true,
            held: false,
        });
    }
    for (e, l) in modified {
        let old = blobs.read_blob(&l.digest);
        let cosmetic = old.as_deref().is_some_and(|old| {
            is_cosmetic(old, &e.source, true)
                && (l.path == e.path
                    || (same_dir(&l.path, &e.path) && targets_equal(ws, &l.path, old, e)))
        });
        report.changes.push(Change {
            id: e.id.clone(),
            kind: ChangeKind::Modified,
            cosmetic,
            group: group_of(e.id.as_str(), &e.path),
            path: Some(e.path.clone()),
            digest: Some(e.digest),
            locked: Some(l.clone()),
            previous_available: old.is_some(),
            held: false,
        });
    }
    for (e, from, l) in renames {
        let old = blobs.read_blob(&l.digest);
        let cosmetic = old.as_deref().is_some_and(|old| {
            is_cosmetic(old, &e.source, false)
                && same_dir(&l.path, &e.path)
                && targets_equal(ws, &l.path, old, e)
        });
        report.changes.push(Change {
            id: e.id.clone(),
            kind: ChangeKind::Renamed {
                from: EntityId::new(from.clone()),
            },
            cosmetic,
            group: group_of(e.id.as_str(), &e.path),
            path: Some(e.path.clone()),
            digest: Some(e.digest),
            locked: Some(l.clone()),
            previous_available: old.is_some(),
            held: false,
        });
    }
    let hidden = ws.ids_may_be_hidden();
    for (i, (id, l)) in removed.iter().enumerate() {
        if paired_removed.contains(&i) {
            continue;
        }
        let available = blobs.read_blob(&l.digest).is_some();
        report.changes.push(Change {
            id: EntityId::new((*id).clone()),
            kind: ChangeKind::Removed,
            cosmetic: false,
            group: group_of(id, &l.path),
            path: None,
            digest: None,
            locked: Some((*l).clone()),
            previous_available: available,
            held: hidden,
        });
    }
    report.changes.sort_by(|a, b| a.id.cmp(&b.id));
    report.frozen.sort_by(|a, b| a.0.cmp(&b.0));
    report.frozen.dedup_by(|a, b| a.0 == b.0);
    report
}

fn same_dir(a: &str, b: &str) -> bool {
    let dir = |p: &str| {
        p.rsplit_once('/')
            .map(|(d, _)| d.to_string())
            .unwrap_or_default()
    };
    dir(a) == dir(b)
}

fn frozen_reason(ws: &Workspace, e: &Entity) -> FrozenReason {
    if ws.excluded_ids().contains(&e.id) {
        FrozenReason::Duplicate
    } else if ws.has_load_error(e) {
        FrozenReason::LoadError
    } else {
        FrozenReason::Draft
    }
}

/// True when the old content, resolved as if it still lived at `old_path`, points at the
/// same targets as the current entity does.
fn targets_equal(ws: &Workspace, old_path: &str, old_text: &str, e: &Entity) -> bool {
    let normalize = |links: Vec<LinkTarget>| -> Vec<LinkTarget> {
        links
            .into_iter()
            .map(|t| match t {
                LinkTarget::File { repo_path, .. } => LinkTarget::File {
                    repo_path,
                    exists: false,
                },
                other => other,
            })
            .collect()
    };
    let (old_rels, old_links) = ws.resolve_as(old_path, old_text);
    let (new_rels, new_links) = ws.resolve_as(&e.path, &e.source);
    old_rels == new_rels && normalize(old_links) == normalize(new_links)
}

/// The lock entry recording `e` as implemented, keeping previous code hints.
pub fn lock_entry_for(e: &Entity, previous: Option<&LockEntry>) -> LockEntry {
    LockEntry {
        digest: e.digest,
        path: e.path.clone(),
        code: previous.map(|p| p.code.clone()).unwrap_or_default(),
    }
}

/// The most code hints a lock entry keeps (the publisher enforces the same cap).
pub const MAX_CODE_HINTS: usize = 100;

/// Applies one change to the lock (sync model I3). `code` hints, if any, are merged.
pub fn record(lock: &mut Lockfile, ws: &Workspace, change: &Change, code: &[String]) {
    match &change.kind {
        ChangeKind::Removed => {
            lock.remove(change.id.as_str());
        }
        kind => {
            if let ChangeKind::Renamed { from } = kind {
                lock.remove(from.as_str());
            }
            if let Some(e) = ws.get(change.id.as_str()) {
                let mut entry = lock_entry_for(e, change.locked.as_ref());
                for c in code {
                    if !entry.code.contains(c) {
                        entry.code.push(c.clone());
                    }
                }
                entry.code.sort();
                entry.code.dedup();
                entry.code.truncate(MAX_CODE_HINTS);
                lock.set(change.id.as_str(), entry);
            }
        }
    }
}

/// The lock that records every syncable entity as implemented (`scripture lock --all`
/// from an empty lock).
pub fn lock_all(ws: &Workspace, previous: &Lockfile) -> Lockfile {
    let mut lock = previous.clone();
    let report = pending(ws, previous, &NoBlobs);
    for c in &report.changes {
        record(&mut lock, ws, c, &[]);
    }
    lock
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::workspace::tests::{mem, mem_with};

    fn kinds(r: &StatusReport) -> Vec<(String, &'static str, bool)> {
        r.changes
            .iter()
            .map(|c| (c.id.to_string(), c.kind.label(), c.cosmetic))
            .collect()
    }

    fn locked(ws: &Workspace) -> Lockfile {
        lock_all(ws, &Lockfile::default())
    }

    #[test]
    fn empty_lock_means_everything_added_and_lock_all_settles() {
        let ws = mem(&[
            ("a.md", "# A\n"),
            ("b.md", "---\nstatus: draft\n---\n# B\n"),
        ]);
        let r = pending(&ws, &Lockfile::default(), &NoBlobs);
        assert_eq!(kinds(&r), [("a".into(), "added", false)]);
        let lock = locked(&ws);
        assert!(pending(&ws, &lock, &NoBlobs).is_empty());
        assert!(lock.get("b").is_none());
    }

    #[test]
    fn modifications_and_cosmetic_rewraps() {
        let mut blobs = MapBlobs::default();
        let v1 = "# A\n\nsome long\nparagraph.\n";
        blobs.add(v1);
        let lock = locked(&mem(&[("a.md", v1)]));
        let rewrap = mem(&[("a.md", "# A\n\nsome\nlong paragraph.\n")]);
        assert_eq!(
            kinds(&pending(&rewrap, &lock, &blobs)),
            [("a".into(), "modified", true)]
        );
        let edit = mem(&[("a.md", "# A\n\nsome short paragraph.\n")]);
        assert_eq!(
            kinds(&pending(&edit, &lock, &blobs)),
            [("a".into(), "modified", false)]
        );
        // Without history, nothing is cosmetic.
        let r = pending(&rewrap, &lock, &NoBlobs);
        assert!(!r.changes[0].cosmetic && !r.changes[0].previous_available);
    }

    #[test]
    fn load_errors_and_drafts_freeze_instead_of_removing() {
        let lock = locked(&mem(&[
            ("a.md", "---\nid: pinned\n---\n# A\n"),
            ("b.md", "# B\n"),
        ]));
        // YAML typo loses the pinned id; the derived id `a` must not be "added" and
        // `pinned` must not be "removed".
        let ws = mem(&[
            ("a.md", "---\nid: pinned\nuses: [x\n---\n# A\n"),
            ("b.md", "---\nstatus: draft\n---\n# B\n"),
        ]);
        let r = pending(&ws, &lock, &NoBlobs);
        assert!(r.changes.is_empty(), "{:?}", kinds(&r));
        let frozen: Vec<_> = r.frozen.iter().map(|(i, f)| (i.as_str(), *f)).collect();
        assert_eq!(
            frozen,
            [
                ("b", FrozenReason::Draft),
                ("pinned", FrozenReason::LoadError)
            ]
        );
    }

    #[test]
    fn duplicate_index_does_not_remove_the_system() {
        let lock = locked(&mem(&[("billing/README.md", "# Billing\n")]));
        let ws = mem(&[
            ("billing/README.md", "# Billing\n"),
            ("billing/index.md", "# Docs index\n"),
        ]);
        let r = pending(&ws, &lock, &NoBlobs);
        assert!(r.changes.is_empty());
        assert_eq!(r.frozen[0].1, FrozenReason::Duplicate);
    }

    #[test]
    fn ignored_entities_are_frozen() {
        let lock = locked(&mem(&[("archive/x.md", "# X\n")]));
        let mut cfg = Config::default();
        cfg.ignore = vec!["archive/**".into()];
        let ws = mem_with(cfg, &[("archive/x.md", "# X\n")]);
        let r = pending(&ws, &lock, &NoBlobs);
        assert!(r.changes.is_empty());
        assert_eq!(
            r.frozen,
            vec![(EntityId::new("archive/x"), FrozenReason::Ignored)]
        );
    }

    #[test]
    fn exact_renames_pair_one_to_one() {
        let mut blobs = MapBlobs::default();
        let text = "# Tax\n\nComputes tax.\n";
        blobs.add(text);
        let lock = locked(&mem(&[("billing/tax.md", text)]));
        let moved = mem(&[("finance/tax.md", text)]);
        let r = pending(&moved, &lock, &blobs);
        assert_eq!(r.changes.len(), 1);
        assert_eq!(
            r.changes[0].kind,
            ChangeKind::Renamed {
                from: "billing/tax".into()
            }
        );
        // Moving into another folder changes the container: never cosmetic.
        assert!(!r.changes[0].cosmetic);
        assert_eq!(r.changes[0].group, "finance");
        // A rename within the same folder with identical content is cosmetic.
        let same_dir = mem(&[("billing/taxes.md", text)]);
        let r = pending(&same_dir, &lock, &blobs);
        assert!(r.changes[0].cosmetic);
        // Two identical copies: ambiguous, so no pairing.
        let copies = mem(&[("finance/tax.md", text), ("ops/tax.md", text)]);
        let r = pending(&copies, &lock, &blobs);
        assert_eq!(
            kinds(&r),
            [
                ("billing/tax".into(), "removed", false),
                ("finance/tax".into(), "added", false),
                ("ops/tax".into(), "added", false)
            ]
        );
    }

    #[test]
    fn moves_that_change_link_targets_are_not_cosmetic() {
        let mut blobs = MapBlobs::default();
        let text = "---\nuses: store\n---\n# Svc\n";
        blobs.add(text);
        let before = mem(&[
            ("billing/svc.md", text),
            ("billing/store.md", "# S1\n"),
            ("payments/store.md", "# S2\n"),
        ]);
        let lock = locked(&before);
        let after = mem(&[
            ("payments/svc.md", text),
            ("billing/store.md", "# S1\n"),
            ("payments/store.md", "# S2\n"),
        ]);
        let r = pending(&after, &lock, &blobs);
        let rename = r
            .changes
            .iter()
            .find(|c| c.id.as_str() == "payments/svc")
            .unwrap();
        assert!(matches!(rename.kind, ChangeKind::Renamed { .. }));
        assert!(
            !rename.cosmetic,
            "`uses: store` now resolves to payments/store"
        );
    }

    #[test]
    fn pinned_id_change_at_same_path_is_a_rename() {
        let lock = locked(&mem(&[("a.md", "---\nid: old\n---\n# A\n")]));
        let ws = mem(&[("a.md", "---\nid: new\n---\n# A\n")]);
        let r = pending(&ws, &lock, &NoBlobs);
        assert_eq!(r.changes.len(), 1);
        assert_eq!(
            r.changes[0].kind,
            ChangeKind::Renamed { from: "old".into() }
        );
    }

    #[test]
    fn removals_respect_history_and_config() {
        let mut blobs = MapBlobs::default();
        blobs.add("# Gone\n");
        let lock = locked(&mem(&[("gone.md", "# Gone\n")]));
        let ws = mem(&[]);
        let r = pending(&ws, &lock, &blobs);
        assert_eq!(kinds(&r), [("gone".into(), "removed", false)]);
        assert_eq!(r.actionable(&Config::default()).len(), 1);
        let mut report = Config::default();
        report.sync.removals = Removals::Report;
        assert!(r.actionable(&report).is_empty());
        // No history: report-only regardless of config.
        let r = pending(&ws, &lock, &NoBlobs);
        assert!(r.actionable(&Config::default()).is_empty());
        assert_eq!(r.report_only(&Config::default()).len(), 1);
    }

    #[test]
    fn hidden_ids_hold_removals() {
        let mut blobs = MapBlobs::default();
        blobs.add("---\nid: keep\n---\n# K\n");
        let lock = locked(&mem(&[("a.md", "---\nid: keep\n---\n# K\n")]));
        // The file moved and its YAML broke in the same commit.
        let ws = mem(&[("b.md", "---\nid: keep\nuses: [x\n---\n# K\n")]);
        let r = pending(&ws, &lock, &blobs);
        let removal = r.changes.iter().find(|c| c.id.as_str() == "keep").unwrap();
        assert!(removal.held);
        assert!(r.actionable(&Config::default()).is_empty());
    }

    #[test]
    fn ignore_by_glob_freezes_even_if_deleted() {
        let lock = locked(&mem(&[("archive/x.md", "# X\n")]));
        let mut cfg = Config::default();
        cfg.ignore = vec!["archive/**".into()];
        let ws = mem_with(cfg, &[]);
        let r = pending(&ws, &lock, &NoBlobs);
        assert!(r.changes.is_empty());
    }

    #[test]
    fn record_applies_changes() {
        let mut blobs = MapBlobs::default();
        let text = "# T\n";
        blobs.add(text);
        let mut lock = locked(&mem(&[("old.md", text), ("gone.md", "# G\n")]));
        lock.entries.get_mut("old").unwrap().code = vec!["src/t.rs".into()];
        let ws = mem(&[("new.md", text), ("added.md", "# N\n")]);
        let r = pending(&ws, &lock, &blobs);
        for c in &r.changes {
            record(&mut lock, &ws, c, &["src/extra.rs".to_string()]);
        }
        assert!(pending(&ws, &lock, &blobs).is_empty());
        assert_eq!(
            lock.get("new").unwrap().code,
            vec!["src/extra.rs", "src/t.rs"]
        );
        assert!(lock.get("old").is_none() && lock.get("gone").is_none());
    }

    #[test]
    fn record_caps_merged_code_hints() {
        let mut lock = locked(&mem(&[(
            "a.md", "# A
",
        )]));
        lock.entries.get_mut("a").unwrap().code =
            (0..80).map(|i| format!("src/old{i:03}.rs")).collect();
        let ws = mem(&[("a.md", "# A, edited\n")]);
        let r = pending(&ws, &lock, &NoBlobs);
        let new: Vec<String> = (0..80).map(|i| format!("src/new{i:03}.rs")).collect();
        for c in &r.changes {
            record(&mut lock, &ws, c, &new);
        }
        let code = &lock.get("a").unwrap().code;
        assert_eq!(code.len(), MAX_CODE_HINTS);
        assert!(
            code.windows(2).all(|w| w[0] < w[1]),
            "sorted and deduplicated"
        );
    }
}
