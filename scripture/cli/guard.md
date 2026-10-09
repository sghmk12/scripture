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
pub const PROTECTED: &[&str];                                   // sync model §7.3, repo-relative globs
pub fn protected_globs(cfg: &Config) -> anyhow::Result<GlobSet>; // case-insensitive
pub fn preflight(git: &Git, spec_prefix: &str, allow_dirty: bool) -> anyhow::Result<Preflight>;   // records the "before" status set
pub struct Snapshot { /* spec root + protected paths (path → file bytes and mode, or link target), git internal files,
                         hooks, every ref (direct or symbolic), HEAD and branch */ }
pub fn snapshot(git: &Git, spec_prefix: &str, globs: &GlobSet) -> anyhow::Result<Snapshot>;
pub fn restore(git: &Git, snap: &Snapshot, globs: &GlobSet, reverted: &Path) -> anyhow::Result<Vec<Violation>>;
pub fn changed_paths(git: &Git, pre: &Preflight, spec_prefix: &str) -> anyhow::Result<BTreeSet<String>>;
pub fn in_prefix(path: &str, prefix: &str) -> bool;             // case-insensitive
pub enum Violation { SpecCreated, SpecModified, SpecDeleted, LockModified, ProtectedCreated, ProtectedModified,
                     ProtectedDeleted, GitFileModified, HeadMoved, BranchSwitched, RefCreated, RefModified,
                     RefDeleted, DirReplaced }                  // each carries the path or ref
```

## Behavior

- **Preflight** fails in any of these cases:
  - not in a repository;
  - an operation (merge, rebase, …) is in progress;
  - the object format isn't SHA-1;
  - git is older than 2.38;
  - unless `allow_dirty`: any status entry lies outside the spec prefix.
- **Snapshot** refuses a spec root that lies beyond a symlink or a file (restore
  would otherwise replace the user's link). Paths are handled as OS paths, never
  lossily converted. Protected files are found through `git ls-files` (tracked and
  untracked, non-ignored), full walks of `.github/`, `.claude/` and `.cargo/`, and a
  direct check of each literal protected name, so a `.gitignore` entry can't hide a
  planted `CLAUDE.md`.
- **Restore** is best-effort and ordered: git internals, then refs and HEAD, then the
  spec root, then protected paths. Every step is attempted; if any fails, restore
  returns one error listing every problem, after doing everything it could.
  1. **Git internals:** `config`, `config.worktree`, `info/attributes`,
     `info/exclude`, `objects/info/alternates`, `commondir`, a linked worktree's `.git`
     file, and the hooks directory. A file that became a symlink counts as modified
     and is unlinked before being rewritten. A hooks directory replaced by a link is
     replaced by a real directory. If a *parent* of a git internal file was replaced
     by a link, restore refuses and fails closed rather than replace it (replacing
     `objects/` would destroy the repository).
  2. **Refs and HEAD:** created refs are deleted first, then moved or deleted refs are
     restored (`update-ref --no-deref` / `symbolic-ref`). A detached snapshot is
     re-detached; an attached one is switched back; then HEAD is moved back
     (`reset --soft` when attached).
  3. **Spec root and protected paths:** ancestors are made real directories without
     following links; nothing is read or removed through a symlinked ancestor; files
     are opened with `O_NOFOLLOW`. Differing current content is copied to
     `<run dir>/reverted/<path>`. Created entries are unlinked (a symlinked directory
     as a link), modified and deleted ones rewritten (unlink, then create exclusively).
  The comparison is byte-exact.
- **Change set:** `changed_paths` lists status entries outside the spec prefix that
  weren't dirty at preflight. A non-UTF-8 path makes it fail; it never drops a path.

## Acceptance criteria

- [ ] After restore, the spec root and protected paths are byte-identical to the snapshot, for every fake agent in [10 §2](../../docs/plan/10-testing.md).
- [ ] A spec directory replaced by a symlink to `../src` is unlinked; nothing in `src/` is deleted.
- [ ] With a nested spec root, a symlinked ancestor is never followed.
- [ ] A symlinked `.git/config` or hooks directory is never written through.
- [ ] One untracked non-UTF-8 file name doesn't stop git internals being restored.
- [ ] Restore continues past a failing step and reports every problem.
- [ ] A detached snapshot whose HEAD the agent attached and committed on is restored, and created refs are deleted.
- [ ] A `CLAUDE.md` hidden by a planted `.gitignore` entry is still removed.
