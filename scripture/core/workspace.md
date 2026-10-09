---
kind: class
implements: [spec-format]
uses: [config, parser, link-resolver, blob-hash, diagnostic, git]
code: [crates/scripture-core/src/workspace.rs]
---

# Workspace

A loaded spec root: config, resolved roots, every entity indexed by id and path, and
the diagnostics produced while loading.

## Responsibilities

- **Discovery** of the spec root ([spec format §1.1](../spec-format.md)).
- **Enumeration** with `git ls-files` inside repositories, or a walk outside them.
  Uses `lstat` and never follows symlinks (S022). Applies the `.`/`_` and `ignore`
  exclusions.
- **Loading**:
  - read files in parallel;
  - strip a BOM for parsing, keeping it for hashing;
  - parse, then derive NFC ids;
  - detect duplicate, case and Unicode collisions, and the reserved `root`;
  - resolve relations and links once every id is known.
- Track which entity paths had **error-level load diagnostics**. Those entities are
  not syncable.
- Track ignored Markdown paths, and every file path seen (including unreadable ones),
  so [status](./status.md) can decide whether a lock entry is present.

## Interface

```rust
pub struct Roots { pub spec_root: PathBuf, pub code_root: PathBuf, pub repo_root: PathBuf, pub spec_prefix: String, pub code_prefix: String }
pub fn discover(start: &Path, explicit: Option<&Path>) -> Result<PathBuf, DiscoverError>;
impl Workspace {
    pub fn load(spec_root: &Path) -> Result<Workspace, LoadError>;
    pub fn from_memory(config: Config, roots: Roots, files: Vec<(String, String)>, probe: &dyn FileProbe) -> Workspace;
    pub fn entities(&self) -> &[Entity];
    pub fn get(&self, id: &str) -> Option<&Entity>;
    pub fn by_path(&self, spec_path: &str) -> Option<&Entity>;
    pub fn lookup(&self, input: &str) -> Option<&Entity>;          // id or spec path
    pub fn suggest(&self, input: &str, max: usize) -> Vec<&EntityId>;
    pub fn load_diagnostics(&self) -> &[Diagnostic];
    pub fn is_syncable(&self, e: &Entity) -> bool;
    pub fn syncable(&self) -> impl Iterator<Item = &Entity>;
    pub fn has_file(&self, spec_path: &str) -> bool;               // any file seen, parsed or not
    pub fn is_ignored(&self, spec_path: &str) -> bool;
    pub fn spec_files(&self) -> &[String];
}
```

## Acceptance criteria

- [ ] Loading this repository's `scripture/` takes < 20 ms in release mode.
- [ ] `from_memory` and `load` give identical entities for the same files.
- [ ] A symlink under the spec root is S022 and is not read.
