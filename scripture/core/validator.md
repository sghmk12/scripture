---
kind: utility
implements: [spec-format]
uses: [workspace, graph, diagnostic, lockfile]
code: [crates/scripture-core/src/validate.rs]
---

# Validator

Runs every rule over a workspace and its graph, and returns [diagnostics](./diagnostic.md)
sorted by path, line and code.

## Functions

```rust
pub struct ValidateOptions<'a> { pub lock: Option<&'a Lockfile>, pub lock_error: Option<String>, pub code_probe: Option<&'a dyn GlobProbe> }
pub fn validate(ws: &Workspace, graph: &Graph, opts: &ValidateOptions) -> Vec<Diagnostic>;
pub fn summarize(diags: &[Diagnostic]) -> Summary;   // counts by severity
```

## Behavior

Rules (one function each, individually unit-tested):

1. Load diagnostics from the [workspace](./workspace.md) (S001, S003, S009, S013, S016, S017).
2. Kinds: S002 against the registry. S008 required sections (H2, case-insensitive).
3. Title: S007.
4. Relations: S004 unresolved, S012 self, S011 kind mismatch (`extends` across kinds;
   `implements` a non-implementable kind), S019 active → draft.
5. Cycles: S006 for each `extends` cycle, reported on the smallest id in it.
6. Links: S005 broken entity or file links (severity per config and pending state),
   S015 escaping links.
7. Code globs: S014 invalid syntax. S010 unmatched, only when a `GlobProbe` is given
   (the CLI passes one; the desktop passes one built from a cached file list).
8. Frontmatter keys: S018 via Damerau-Levenshtein ≤ 2 to known keys.
9. Lock: S020 when `lock_error` is set.

## Acceptance criteria

- [ ] The `broken` fixture yields exactly the expected multiset of codes with the correct lines.
- [ ] The validator never reports a diagnostic twice for the same (code, path, line, message).
