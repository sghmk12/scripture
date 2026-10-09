---
kind: utility
implements: [spec-format]
uses: [entity]
code: [crates/scripture-core/src/resolve.rs]
---

# Link resolver

Resolves relation refs ([spec format §5.2](../spec-format.md)) and link destinations
(§6) into typed targets.

## Functions

```rust
pub struct RefResolution { pub target: Option<EntityId>, pub shadowed: Vec<EntityId> }
pub fn resolve_ref(from_path: &str, raw: &str, ctx: &ResolveCtx) -> RefResolution;
pub fn resolve_link(from_path: &str, dest: &str, ctx: &ResolveCtx) -> LinkTarget;
pub fn normalize_path(base_dir: &str, rel: &str) -> Option<String>;   // None if it escapes
pub fn slugify(heading: &str) -> String;                              // GitHub-compatible
pub struct Slugger { /* dedup counters */ }                           // "-1", "-2" suffixes
```

`ResolveCtx` bundles three things:

- the id/path index;
- the spec prefix;
- a `FileProbe`, which answers from the in-memory spec file set for paths inside the
  spec root and checks case-exactly on disk for code paths.

## Behavior

- **Path refs:** `./`, `../`, `/`, `*.md`, `*/`.
- **Absolute ids:** any ref containing `/`, and `root`.
- **Bare names:** lexical lookup from the declaring file's directory outward. Outer
  candidates are returned as `shadowed`.
- **Links:** schemes are external, `#x` is an anchor, and everything else resolves to
  a repository path. The path is then classified as entity, folder entity or file, or
  as escaping the repository.

## Acceptance criteria

- [ ] `slugify("Methods: `finalize()`!")` = `methods-finalize`.
- [ ] Every row of the spec format's link table has a test.
