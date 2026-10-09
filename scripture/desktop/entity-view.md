---
kind: class
implements: [ux]
uses: [app-state, navigator, core/graph]
code: [crates/scripture-desktop/src/views/entity.rs, crates/scripture-desktop/src/links.rs]
---

# Entity view

The Docs-mode page for one entity.

## Responsibilities

- **Header card:** kind badge, status, id, spec path (open in editor), typed relations
  as clickable chips (unresolved shown struck-through in the error colour), code hints
  (declared and from lock) opening in the editor, owners and tags.
- **Body:** the Markdown body (frontmatter stripped) rendered with `egui_commonmark`.
- **Footer:** inheritance chain (ancestors › this › direct descendants), children,
  and backlinks grouped by edge kind, all clickable.

## Behavior

- **Navigation through link hooks.** For each displayed entity, the app calls
  `link_hooks_clear()`, then `add_link_hook(dest)` for the **raw destination** of every
  entity, file or broken link that the core resolved. After rendering, a hook that
  fired is mapped back to its resolved target: navigate, open, or (for a broken
  link) a toast with the reason. Broken links render struck through with the reason
  as a tooltip. External URLs are left to egui.
- **Anchors.** Heading lines in the rendered copy get `{#<github-slug>}` attributes
  from the core slugger, so `enable_scroll_to_heading` scrolls to them.
- **Images.** Relative image destinations are rewritten to `file://` URIs under the
  entity's directory.
- The prepared source is cached per `(id, digest)`. The content column is capped at
  820 px and centred.

## Acceptance criteria

- [ ] Clicking a relative link to another entity navigates in-app and pushes history.
- [ ] Clicking a code link opens the file with the OS handler; clicking a broken link only shows its reason.
