---
kind: service
implements: [ux]
uses: [core/workspace, core/graph, core/validator, core/status, core/git]
code: [crates/scripture-desktop/src/loader.rs]
---

# Watcher

Background loading and live reload: the loader thread and the file-watcher thread.

## Responsibilities

- **Loader thread:** receives `Request::{Open(path), Reload, Blob(Digest)}`, replies
  with `Response::{Snapshot(Arc<Snapshot>), LoadFailed(String), Blob(Digest,
  Option<Arc<str>>)}`. After sending, it calls `ctx.request_repaint()`.
- **Watcher thread:** `notify::recommended_watcher` on the spec root (recursive). On
  relevant events (`*.md`, `scripture.toml`, `scripture.lock`, excluding `.git/`),
  sends `Reload` with a 150 ms trailing debounce.

## Behavior

- A snapshot build is `Workspace::load → Graph::build → validate → status::pending`,
  using `Git` (if available) as the blob source.
- Reload requests that arrive mid-build coalesce into a single follow-up build.
- If the watcher can't start (e.g. inotify limits), the app shows a toast and offers a
  manual ⟳ reload button. Nothing else degrades.
- Workspace switch (Open) drops the old watcher and starts a new one.

## Acceptance criteria

- [ ] Saving a file 10 times within 100 ms triggers exactly one rebuild.
