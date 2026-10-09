---
kind: class
implements: [ux]
uses: [app-state, core/graph]
code: [crates/scripture-desktop/src/views/sidebar.rs]
---

# Sidebar

The containment tree of the workspace, with filtering.

## Responsibilities

- Render the tree from `Graph::roots()` / `children()`, with the root entity first.
- Show per-row: kind glyph (colour by kind), title (id on hover), status styling,
  pending marker ⟳, and a diagnostic dot (red error / amber warning).
- Filter: case-insensitive substring over id, title and tags. Matching rows show
  together with their ancestors, which are auto-expanded.

## Behavior

- Clicking a row navigates. The selected row is highlighted and scrolled into view on
  navigation.
- Folder rows have a disclosure triangle. Expansion state persists per workspace.

## Acceptance criteria

- [ ] Filtering "invoice" shows `billing` (expanded) › `invoice`.
