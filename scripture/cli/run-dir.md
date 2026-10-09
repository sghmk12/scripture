---
kind: utility
implements: [sync-model]
code: [crates/scripture-cli/src/rundir.rs]
---

# Run directory

Per-run artefact directory outside the working tree
([sync model §7.2](../sync-model.md)).

## Functions

```rust
pub struct RunDir { pub id: String, pub path: PathBuf }
impl RunDir {
    pub fn create(repo_root: &Path) -> io::Result<RunDir>;   // $RUNNER_TEMP or state dir; mode 0700
    pub fn create_file(&self, name: &str) -> io::Result<File>;   // O_CREAT|O_EXCL; no-follow
    pub fn write_new(&self, name: &str, bytes: &[u8]) -> io::Result<PathBuf>;
    pub fn reverted_dir(&self) -> PathBuf;
}
pub fn new_run_id() -> String;   // YYYYMMDDTHHMMSSZ-<8 hex>
```

## Acceptance criteria

- [ ] `create_file` on an existing name or symlink fails.
