---
kind: class
implements: [spec-format]
uses: [workspace, entity]
code: [crates/scripture-core/src/graph.rs]
---

# Graph

Typed, indexed relationships over a [workspace](./workspace.md): containment,
`extends`, `implements`, `uses` and body references. It answers navigation queries for
the CLI and desktop, and impact queries for [change plans](./change-plan.md).

## Responsibilities

- Index containment, typed relations and references in O(V + E).
- Answer navigation queries (parent, children, backlinks, inheritance) and impact queries.

## Interface

```rust
pub enum EdgeKind { Contains, Extends, Implements, Uses, References }
pub struct Edge { pub from: EntityId, pub to: EntityId, pub kind: EdgeKind }

impl Graph {
    pub fn build(ws: &Workspace) -> Graph;
    pub fn parent(&self, id: &str) -> Option<&EntityId>;
    pub fn children(&self, id: &str) -> &[EntityId];                 // sorted
    pub fn outgoing(&self, id: &str) -> &[Edge];                     // excludes Contains
    pub fn incoming(&self, id: &str) -> &[Edge];                     // backlinks, excludes Contains
    pub fn ancestors(&self, id: &str) -> Vec<EntityId>;              // extends chain, nearest first, cycle-safe
    pub fn descendants(&self, id: &str) -> Vec<EntityId>;            // transitive reverse-extends, BFS order
    pub fn implementors(&self, id: &str) -> Vec<EntityId>;
    pub fn dependents(&self, id: &str) -> Vec<EntityId>;             // direct reverse-uses
    pub fn extends_cycles(&self) -> Vec<Vec<EntityId>>;              // each cycle once, rotated to min id
    pub fn impact(&self, changed: &[(EntityId, bool /*cosmetic*/)]) -> Vec<Impact>;
    pub fn roots(&self) -> Vec<EntityId>;                            // entities with no parent
    pub fn edges(&self) -> impl Iterator<Item = &Edge>;
}

pub struct Impact { pub id: EntityId, pub because_of: EntityId, pub reason: ImpactReason }
pub enum ImpactReason { InheritsFrom, Implements, DependsOn }
```

## Behavior

- Containment follows [spec format §5.1](../spec-format.md).
- Edges to unresolved targets are omitted (the validator reports them). Edges to
  self are omitted (S012).
- `References` edges are deduplicated per (from, to).
- Impact follows [sync model §5](../sync-model.md). Results
  exclude changed entities, are deduplicated by id (keeping the first reason by rule
  order), and are sorted by id.

## Invariants

- Every query is O(degree) or O(reachable subgraph). The graph is built in O(V + E).
- All returned lists are deterministically ordered.

## Acceptance criteria

- [ ] An extends cycle A→B→A is reported once as `[A, B]`.
- [ ] Impact of changing interface I includes all implementors with reason `Implements`.
- [ ] A cosmetic change to a `uses` target yields no `DependsOn` impact.
