---
kind: system
uses: [core]
code: [crates/scripture-desktop/**]
---

# Desktop app

`scripture-desktop`: a native egui viewer for rendering and navigating Scripture
workspaces. The UX is specified in [UX contract](../desktop/ux.md).

## Purpose

Give engineers a fast, pleasant way to read the spec graph: follow links, see
relationships and backlinks, inspect diagnostics, and review pending changes. No
browser, no webview.

## Responsibilities

- Load workspaces off the UI thread and keep them live as files change.
- Render entities with in-app navigation and history.
- Visualise relationships (graph) and pending changes (diffs).
- Stay **read-only** with respect to the repository.


## Invariants

- The UI thread never performs blocking IO.
- The app writes nothing to the repository (persistence goes to the platform app-data
  directory via eframe storage).

## Acceptance criteria

- [ ] `scripture-desktop scripture/` in this repository opens the root entity in < 300 ms.
- [ ] Idle CPU ≈ 0% (no continuous repaint when nothing changes).
