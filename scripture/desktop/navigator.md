---
kind: class
implements: [ux]
code: [crates/scripture-desktop/src/nav.rs]
---

# Navigator

Browser-style history of visited entities.

## Responsibilities

- Keep browser-style back/forward history of `(id, anchor)` locations.

## Methods

```rust
pub struct Location { pub id: EntityId, pub anchor: Option<String> }
impl Navigator {
    pub fn new(start: Location) -> Self;
    pub fn current(&self) -> &Location;
    pub fn go(&mut self, to: Location);      // no-op if equal to current; truncates forward history
    pub fn back(&mut self) -> bool;          // false if at start
    pub fn forward(&mut self) -> bool;
    pub fn can_back(&self) -> bool; pub fn can_forward(&self) -> bool;
    pub fn retain(&mut self, exists: impl Fn(&EntityId) -> bool);   // drop vanished entries after reload
}
```

## Invariants

- History is capped at 200 entries (oldest dropped).
- `go(x); back(); forward()` returns to `x`.

## Acceptance criteria

- [ ] Unit tests cover truncation, the cap, and `retain` collapsing adjacent duplicates.
