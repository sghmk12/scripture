---
kind: utility
implements: [sync-model]
code: [crates/scripture-cli/src/sanitize.rs]
---

# Sanitizer

Makes agent-controlled text safe to publish ([sync model §8.7](../sync-model.md)).

## Functions

```rust
pub fn fence(text: &str, max_bytes: usize) -> String;          // fenced block, fence longer than any backtick run; truncated with a marker
pub fn neutralize_markers(text: &str) -> String;               // "scripture:state" → "scripture-state"
pub fn cap_body(body: &str, max_bytes: usize) -> String;       // UTF-8-safe truncation, marker kept last
pub fn contains_secret(haystack: &str, secrets: &[String]) -> bool;   // raw values and base64("x-access-token:<v>")
```

## Acceptance criteria

- [ ] Text containing ```` ``` ```` runs, HTML comments, `@team` and images renders inert inside the fence.
- [ ] A secret embedded in a summary is detected in raw and base64 forms.
