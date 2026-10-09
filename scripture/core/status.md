---
kind: utility
implements: [sync-model]
uses: [workspace, lockfile, differ, git]
code: [crates/scripture-core/src/status.rs]
---

# Status

Computes **pending changes** between a workspace and its lock, exactly as the
[sync model §1–4](../sync-model.md) specifies. Every other sync behaviour is defined in
terms of this function.

## Functions

```rust
pub trait BlobSource { fn read_blob(&self, d: &Digest) -> Option<String>; fn prefetch(&self, ds: &[Digest]) {} }
pub struct NoBlobs;

pub enum ChangeKind { Added, Modified, Removed, Renamed { from: EntityId } }
pub struct Change {
    pub id: EntityId,
    pub kind: ChangeKind,
    pub cosmetic: bool,
    pub group: String,                 // sync-model group()
    pub path: Option<String>,          // current spec path (None for Removed)
    pub digest: Option<Digest>,        // current digest (None for Removed)
    pub locked: Option<LockEntry>,     // previous entry (for Renamed: the `from` entry)
    pub previous_available: bool,      // old blob readable (always true for Added)
}
pub struct StatusReport { pub changes: Vec<Change>, pub frozen: Vec<(EntityId, FrozenReason)>, pub in_sync: usize }
pub enum FrozenReason { Draft, LoadError, Duplicate, Ignored }

pub fn pending(ws: &Workspace, lock: &Lockfile, blobs: &dyn BlobSource) -> StatusReport;
pub fn lock_entry_for(e: &Entity, previous: Option<&LockEntry>) -> LockEntry;   // keeps code hints
pub fn group_of(id: &str, path: &str) -> String;
impl StatusReport {
    pub fn actionable(&self, cfg: &Config) -> Vec<&Change>;    // excludes cosmetic (auto-lock) and report-only removals
    pub fn cosmetic(&self) -> Vec<&Change>;
}
```

## Behavior

- **Present / frozen.** A lock id is present if any loaded entity has that id (in any
  state), or a file exists at its locked path, or its path is ignored. Present but
  non-syncable entries are reported in `frozen` and never become changes.
- **Cosmetic detection** reads old content through `BlobSource` (prefetched in one
  batch). It compares the normalised Markdown event stream from the
  [differ](./differ.md) and the semantic frontmatter, ignoring `id` when the effective
  id is unchanged. For moves and renames it also compares resolved link targets. When
  the old content is unavailable, the change is not cosmetic and
  `previous_available = false`.
- **Renames** are exact only: same path, then one-to-one by digest.
- Output is sorted by id.

## Acceptance criteria

- [ ] `pending(ws, lock_all(ws))` is empty for every fixture (property test).
- [ ] A YAML error in a locked entity yields a `frozen` entry, not a removal.
- [ ] Merging two paragraphs is not cosmetic; re-wrapping one is.
- [ ] Two identical added copies of a removed file are not paired.
