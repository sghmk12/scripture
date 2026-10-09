---
kind: contract
---

# Desktop UX

**Normative** UX contract for `scripture-desktop` v0.1. Rationale, limitations and the
spike gate are in [docs/plan/07](../../docs/plan/07-desktop-gui.md).

## Contract

### Principles

- **Read-only.** The app never writes to the repository.
- **Never blocks.** IO runs off the UI thread. The UI renders from an immutable
  snapshot that is swapped atomically.
- **Reactive repaint only.** Nothing repaints without input, a reload, or a running
  layout animation.
- **Same truth as the CLI.** Diagnostics, relations and pending changes all come from
  `scripture-core`.

### Launch

- `scripture-desktop [path]` accepts a spec root, any directory inside a repository
  (discovered per the [spec format](../spec-format.md) §1.1), or nothing. With nothing,
  it shows a start screen with **Open folder…** and **Recent workspaces**.
- `scripture gui [path]` spawns it detached (see the [gui command](../cli/commands/gui.md)).
- `--measure-startup` prints the time to first frame and the repaint count over 2 s,
  then exits.

### Layout

| Region | Content |
|--------|---------|
| Top bar | Back/forward, workspace name, mode tabs `Docs` · `Graph` · `Changes (n)`, quick open, reload |
| Left panel | Containment tree with filter |
| Centre | The current mode's view |
| Bottom bar | Diagnostic counts (toggles the diagnostics panel), pending count, toasts |

### Navigation

History holds `(id, anchor)` locations: back/forward, at most 200 entries. Shortcuts
are ⌘[ / ⌘] (Alt+←/→ elsewhere) and mouse buttons 4/5. ⌘1 / ⌘2 / ⌘3 switch between
Docs, Graph and Changes, and ⌘R or F5 forces a reload.

| Link class | Action |
|------------|--------|
| Entity link | Navigate in-app (push history); scroll to the anchor's heading if present |
| Anchor | Scroll within the entity |
| File link | Open in the configured editor (`{path}`, `{line}` template), else the OS handler |
| External | Open in the default browser |
| Broken | Rendered struck through, with the reason as a tooltip; a click only shows the reason in a toast |

Anchors use the same GitHub-compatible slugs as validation (spec format §3.2).

### Views

- **Docs.**
  - A header card: kind, status, id and path, relation chips (unresolved ones
    struck through), code hints, owners and tags.
  - The rendered body.
  - A footer with the inheritance chain, children, and backlinks grouped by relation.
- **Graph.** A deterministic force-directed layout, with edge style by relation.
  Click selects; double-click opens in Docs. Pan and zoom. A focus mode shows the
  n-hop neighbourhood (default 2).
- **Changes.** Pending changes, with a semantic summary and a coloured unified diff.
  Old content is fetched lazily by digest.
- **Diagnostics panel.** Filterable by severity. Clicking navigates to the entity
  (and to the section containing the line, when known).
- **Quick open** (⌘P / Ctrl+P). Fuzzy search over ids and titles; Enter opens.

### Live reload

The watcher monitors the spec root. Events are debounced at 150 ms, and rebuilds that
arrive mid-build coalesce. The selection is kept by id. If the selected entity
disappears, the app selects its parent and shows a toast.

### Look and feel

The app follows the system light/dark theme. Kind colours meet WCAG AA contrast on
both backgrounds. The content column is capped at 820 px. AccessKit is enabled.

## Acceptance criteria

- [ ] `egui_kittest` tests cover each link class, back/forward, quick open, and reload on file change.
- [ ] `--measure-startup` on this repository: first frame < 300 ms, 0 idle repaints.
