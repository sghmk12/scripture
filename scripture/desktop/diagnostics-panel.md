---
kind: class
implements: [ux]
uses: [app-state, core/diagnostic]
code: [crates/scripture-desktop/src/views/diagnostics.rs]
---

# Diagnostics panel

A collapsible bottom panel listing [diagnostics](../core/diagnostic.md).

## Responsibilities

- Status-bar summary (`⛔ errors · ⚠ warnings · ℹ infos`) that toggles the panel.
- Rows: severity icon, code + name, message, `path:line`. A severity filter is shown
  as toggles.
- Clicking a row navigates to the entity.

## Acceptance criteria

- [ ] Counts match `scripture check --format json` for the same workspace.
