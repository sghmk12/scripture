---
kind: class
implements: [ux]
uses: [app-state, core/graph]
code: [crates/scripture-desktop/src/views/graph.rs, crates/scripture-desktop/src/layout.rs]
---

# Graph view

An interactive, force-directed picture of entities and their relationships.

## Responsibilities

- **Layout** (`layout.rs`): Fruchterman–Reingold with deterministic initial positions
  (hash of id → angle/radius). Repulsion uses a uniform grid for O(n) average
  neighbour queries. Spring length depends on edge kind (contains is longer and
  weaker). The layout cools over ~300 iterations, with at most 8 per frame while
  unsettled, then stops. It is re-seeded only for nodes that are new in a reload, so
  existing nodes keep their positions.
- **Rendering:** nodes as rounded labels coloured by kind; edges with style by kind
  (solid extends, dashed implements, dotted uses, faint contains) and arrowheads.
  The selected node and its neighbours are emphasised; everything else is dimmed.
- **Interaction:** drag to pan, scroll/pinch to zoom (cursor-anchored), click to
  select, double-click to open in Docs, drag a node to pin it, hover for title +
  summary. Toolbar toggles: edge kinds, focus mode (n-hop around the selection) and
  "fit".

## Acceptance criteria

- [ ] The same workspace produces identical layouts across launches.
- [ ] 1,000 nodes render at ≥ 60 fps once settled on a laptop.
