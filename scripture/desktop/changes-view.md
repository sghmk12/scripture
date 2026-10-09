---
kind: class
implements: [ux]
uses: [app-state, watcher, core/status, core/differ]
code: [crates/scripture-desktop/src/views/changes.rs]
---

# Changes view

Pending changes against the lock, as `scripture status` / `diff` show them.

## Responsibilities

- **List** (left): changes grouped by kind, with cosmetic and report-only markers and
  counts in the mode tab ("Changes (3)").
- **Detail** (right): semantic summary (sections, relations, frontmatter changes) and
  the unified diff, coloured by line type, in a monospace scroll area. Old content is
  requested from the loader by digest and shows a spinner until it arrives. A missing
  blob shows "previous version unavailable".
- A "View entity" button navigates to Docs mode.

## Behavior

- An empty state explains what pending means and shows `scripture apply` as the next
  step.

## Acceptance criteria

- [ ] Editing a locked entity in an external editor makes it appear here after reload.
