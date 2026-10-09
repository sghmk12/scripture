---
kind: class
uses: [navigator, watcher, core/workspace, core/graph, core/status]
code: [crates/scripture-desktop/src/state.rs, crates/scripture-desktop/src/app.rs]
---

# App state

The single owner of everything the UI shows.

## Responsibilities

- Own the current snapshot, mode, navigation and UI state.
- Apply new snapshots atomically, preserving the selection.

## Properties

| Name | Type | Notes |
|------|------|-------|
| `snapshot` | `Option<Arc<Snapshot>>` | Immutable: workspace, graph, diagnostics, status report, per-entity diagnostic counts |
| `mode` | `Mode` | `Docs` \| `Graph` \| `Changes` |
| `nav` | `Navigator` | Current entity + history |
| `sidebar` | `SidebarState` | Filter text, expanded folders |
| `diagnostics_open` | `bool` | Bottom panel visibility |
| `quick_open` | `Option<QuickOpenState>` | Modal finder |
| `toasts` | `Vec<Toast>` | Transient notices (e.g. "entity removed") |
| `loader` | `LoaderHandle` | Request reloads, receive snapshots and blobs |
| `blob_cache` | `HashMap<Digest, Option<Arc<str>>>` | Old content for the changes view |

## Methods

### `apply_snapshot(&mut self, snap: Arc<Snapshot>)`
Swaps the snapshot. Keeps the selection if its id still exists. Otherwise it selects
the nearest existing ancestor id (by path prefix, then `root`) and pushes a toast.

### `navigate(&mut self, id: EntityId, anchor: Option<String>)`
Delegates to the navigator, switches to `Docs` mode, and requests scroll-to-anchor.

## Invariants

- The UI renders only from `snapshot`. A reload is atomic from the user's perspective.

## Acceptance criteria

- [ ] Deleting the selected entity's file selects its parent and shows a toast.
