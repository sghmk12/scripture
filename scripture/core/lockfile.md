---
kind: class
implements: [spec-format, sync-model]
uses: [blob-hash]
code: [crates/scripture-core/src/lock.rs]
---

# Lockfile

The in-memory `scripture.lock` ([spec format §7.2](../spec-format.md)).

## Responsibilities

- Parse leniently: any valid TOML with the schema.
- Write canonically and atomically.
- Provide the entry operations that the sync model's I3 is expressed in.

## Interface

```rust
pub const LOCK_FILE: &str = "scripture.lock";
pub struct LockEntry { pub digest: Digest, pub path: String, pub code: Vec<String> }
pub struct Lockfile { pub version: u32, pub entries: BTreeMap<String, LockEntry> }
impl Lockfile {
    pub fn parse(text: &str) -> Result<Lockfile, LockError>;
    pub fn load(path: &Path) -> Result<Lockfile, LockError>;   // missing file ⇒ empty lock
    pub fn to_canonical_string(&self) -> String;
    pub fn write(&self, path: &Path) -> io::Result<()>;        // temp file + rename
    pub fn get(&self, id: &str) -> Option<&LockEntry>;
    pub fn set(&mut self, id: &str, entry: LockEntry);
    pub fn remove(&mut self, id: &str) -> Option<LockEntry>;
}
```

## Behavior

- **Canonical layout:**
  - a header comment, `version = 1`, a blank line, then `[entities]`;
  - one inline table per entity, ordered by (group, id), with a blank line between
    groups;
  - `code` is omitted when empty;
  - strings escape `"`, `\` and control characters, and leave non-ASCII as UTF-8.

## Invariants

- `parse(to_canonical_string(l)) == l`, and canonicalisation is idempotent.
- `write` never leaves a truncated file.

## Acceptance criteria

- [ ] 10,000 entries round-trip exactly.
- [ ] Two PRs that change entries of different groups merge without textual conflict (tested with `git merge-file`).
