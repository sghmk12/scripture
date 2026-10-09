---
kind: utility
implements: [spec-format]
code: [crates/scripture-core/src/hash.rs]
---

# Blob hash

Computes git-compatible blob digests of spec files, so that lock entries double as
pointers into git history ([ADR-0003](../../docs/plan/decisions/0003-lock-file-reconciliation.md)).

## Functions

```rust
pub struct Digest([u8; 20]);              // Display: 40 lowercase hex; FromStr validates
pub fn normalize_newlines(text: &str) -> Cow<'_, str>;   // CRLF → LF (lone CR untouched)
pub fn blob_digest(text: &str) -> Digest; // sha1("blob {len}\0{normalized bytes}")
impl Digest { pub fn short(&self) -> String /* 7 hex */; }
```

## Invariants

- `blob_digest(x) == git hash-object --stdin` for any LF-normalised UTF-8 `x`
  (tested against the real `git` binary in integration tests).
- `blob_digest(a) == blob_digest(b)` whenever `a` and `b` differ only in CRLF vs LF.

## Acceptance criteria

- [ ] `blob_digest("")` = `e69de29bb2d1d6434b8b29ae775ad8c2e48c5391`.
- [ ] `blob_digest("hello\n")` = `ce013625030ba8dba906f756967f9e9ca394464a`.
