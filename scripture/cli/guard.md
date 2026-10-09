---
kind: utility
implements: [sync-model]
uses: [core/git, core/blob-hash]
code: [crates/scripture-cli/src/guard.rs]
---

# Guard

Enforces, regardless of agent behaviour, the invariants that can be checked on the
working tree: spec immutability (I1), lock ownership (I2), protected paths, and no VCS
side effects ([sync model §7](../sync-model.md)).

## Functions

```rust
pub fn preflight(git: &Git, spec_prefix: &str, allow_dirty: bool) -> Result<Preflight, PreflightError>;   // records the "before" status set
pub struct Snapshot { /* spec root + protected paths: path → bytes (lstat; symlinks recorded as such) ; .git/config, hooks/, HEAD, branch */ }
pub fn snapshot(repo: &Path, spec_prefix: &str, protected: &GlobSet, git: &Git) -> io::Result<Snapshot>;
pub fn restore(repo: &Path, snap: &Snapshot, reverted_dir: &Path) -> io::Result<Vec<Violation>>;
pub fn changed_paths(git: &Git, before: &Preflight) -> Result<BTreeSet<String>>;   // agent change set
pub enum Violation { SpecModified(String), SpecCreated(String), SpecDeleted(String), LockModified, ProtectedModified(String), GitConfigModified, HooksModified, HeadMoved { from: String, to: String }, BranchSwitched { from: String, to: String } }
```

## Behavior

- **Preflight** fails in any of these cases:
  - not in a repository;
  - an operation (merge, rebase, …) is in progress;
  - the object format isn't SHA-1;
  - git is older than 2.38;
  - unless `allow_dirty`: any status entry lies outside the spec prefix.
- **Restore** works in four steps:
  1. Walk the spec root and protected paths with `lstat`, never following links.
  2. Copy current content that differs from the snapshot into
     `<run dir>/reverted/<path>`.
  3. Unlink created files and symlinks (a symlinked directory is removed as a link).
     Recreate any parent directory that was replaced by a link.
  4. Rewrite modified and deleted files from the snapshot.
  The comparison is byte-exact. It also restores `.git/config` and `hooks/`.
- **HEAD/branch:** a branch switch is undone (switch back). A HEAD movement in either
  direction is undone with `git reset --soft <original>`. Both are reported.

## Acceptance criteria

- [ ] After restore, the spec root and protected paths are byte-identical to the snapshot, for every fake agent in [10 §2](../../docs/plan/10-testing.md).
- [ ] A spec directory replaced by a symlink to `../src` is unlinked; nothing in `src/` is deleted.
