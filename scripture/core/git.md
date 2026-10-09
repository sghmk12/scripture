---
kind: class
uses: [blob-hash]
code: [crates/scripture-core/src/git.rs]
---

# Git

A typed wrapper over the `git` CLI, and the only place Scripture spawns git
([ADR-0007](../../docs/plan/decisions/0007-shell-out-to-git.md), as amended by
[ADR-0010](../../docs/plan/decisions/0010-two-phase-reconcile.md)).

## Responsibilities

- Provide machine-readable plumbing:
  - discovery, status (`porcelain=v1 -z`), `ls-files`, the index blob map;
  - batched blob reads (one `cat-file --batch` process);
  - `merge-tree` conflict checks;
  - commit metadata, worktrees, fetch and push.
- Implement `BlobSource` for [status](./status.md), with memoisation.
- Offer **hardened** invocation for anything that runs after an agent: hooks disabled
  (`core.hooksPath` pointing at an empty directory), `core.fsmonitor=false`,
  `GIT_NO_REPLACE_OBJECTS=1`, `--no-verify`.

## Interface

```rust
impl Git {
    pub fn discover(path: &Path) -> Result<Option<Git>>;
    pub fn hardened(&self, hooks_dir: &Path) -> Git;
    pub fn root(&self) -> &Path; pub fn git_dir(&self) -> &Path;
    pub fn version() -> Result<(u32, u32)>;          // ≥ 2.38 required
    pub fn object_format(&self) -> Result<String>; pub fn is_shallow(&self) -> Result<bool>;
    pub fn head(&self) -> Result<Option<String>>; pub fn rev_parse(&self, rev: &str) -> Result<Option<String>>;
    pub fn current_branch(&self) -> Result<Option<String>>;
    pub fn status(&self) -> Result<Vec<StatusEntry>>; pub fn operation_in_progress(&self) -> Option<&'static str>;
    pub fn ls_files(&self, pathspec: &str) -> Result<Vec<String>>;
    pub fn index_blobs(&self, pathspec: &str) -> Result<HashMap<String, String>>;
    pub fn read_blobs(&self, digests: &[Digest]) -> Result<HashMap<Digest, Option<String>>>;
    pub fn show_file(&self, rev: &str, path: &str) -> Result<Option<String>>;
    pub fn add_paths(&self, paths: &[String]) -> Result<()>;
    pub fn commit(&self, msg: &str, identity: Option<(&str, &str)>, allow_empty: bool) -> Result<String>;   // sets author and committer
    pub fn reset_soft(&self, rev: &str) -> Result<()>;
    pub fn fetch(&self, remote: &str, refspecs: &[&str]) -> Result<()>;
    pub fn push(&self, remote: &str, local_ref: &str, branch: &str, lease: Option<&str>) -> Result<()>;
    pub fn merge_check(&self, a: &str, b: &str) -> Result<MergeCheck>;
    pub fn merge_tree(&self, a: &str, b: &str) -> Result<Option<String>>;
    pub fn log_commits(&self, range: &str) -> Result<Vec<CommitInfo>>;   // sha, parents, tree, author/committer email
    pub fn remote_branches(&self, remote: &str, prefix: &str) -> Result<Vec<String>>;
    pub fn worktree_add(&self, path: &Path, rev: &str) -> Result<Git>; pub fn worktree_remove(&self, path: &Path) -> Result<()>;
    pub fn check_ref_format(branch: &str) -> bool;
}
```

## Behavior

- Every invocation sets `GIT_TERMINAL_PROMPT=0` and `LC_ALL=C`, and passes
  `-c core.quotepath=off`. Errors include the arguments (never the environment) and
  stderr.

## Acceptance criteria

- [ ] `read_blobs` of 1,000 digests spawns exactly one process, and missing blobs are `None`.
- [ ] `blob_digest` matches `git hash-object` (test against the real binary).
