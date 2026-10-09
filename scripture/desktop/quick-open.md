---
kind: class
implements: [ux]
uses: [app-state, navigator]
code: [crates/scripture-desktop/src/views/quick_open.rs]
---

# Quick open

A modal fuzzy finder over entities (⌘P / Ctrl+P).

## Responsibilities

- Fuzzy-find entities by id and title, and navigate on selection.

## Behavior

- Scoring: subsequence match over `id` and `title`. Bonuses for word-boundary and
  consecutive matches, and a penalty for length. Results are sorted by score, then
  id. At most 50 are shown.
- Keyboard: ↑/↓ to move, Enter to open, Esc to close. The mouse works too.
- Opening navigates (and pushes history).

## Acceptance criteria

- [ ] "binv" ranks `billing/invoice` first in the `basic` fixture.
