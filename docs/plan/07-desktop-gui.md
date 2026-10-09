# 07 — Desktop GUI (rationale)

> The normative UX contract is the entity
> [`scripture/desktop/ux.md`](../../scripture/desktop/ux.md), and component specs live
> under [`scripture/desktop`](../../scripture/desktop/README.md). This page records the
> technology choice, known limitations and the M5 entry gate.

## Why native egui

The owner's efficiency requirement rules out a webview
([ADR-0005](decisions/0005-native-egui-desktop.md)). `eframe` gives a single native
binary that starts quickly and, with reactive repaint, uses no idle CPU.
`egui_commonmark` renders GFM using the same `pulldown-cmark` parser as the core, so
what the CLI validates is what the app renders.

## How navigation works (verified against `egui_commonmark` 0.25)

- **Link hooks match the raw destination string exactly.** For each entity, the app
  calls `link_hooks_clear()` and then `add_link_hook(dest)` for every link destination
  the core resolved (entity, file and broken links). After rendering, it checks which
  hook fired and acts on the resolved target. No Markdown rewriting is needed.
  External URLs are left to egui, which opens them.
- **Scrolling to headings** works only for headings with an explicit `{#id}` attribute.
  Before rendering, the app injects `{#<github-slug>}` into the heading lines of its
  in-memory copy, using the core's slugger. Cross-entity anchors therefore navigate
  and then scroll, and the diagnostics panel scrolls to the section containing a
  diagnostic's line.
- **Images.** Relative image paths are rewritten to `file://` URIs under the entity's
  directory. Images load through `egui_extras` loaders (PNG, JPEG, GIF, SVG).

## Known limitations (documented in the guide)

- Raw HTML blocks render as text. Mermaid blocks render as code. A link wrapped around
  an image is not clickable.
- The default fonts have no CJK coverage. v0.1 loads a system CJK font when one is
  found (macOS PingFang, Windows YaHei, Noto CJK on Linux) and otherwise falls back to
  tofu. UI glyphs use only characters covered by the bundled fonts.
- "Open in editor" uses the configurable editor template in Settings (default: `code -g
  {path}:{line}` when `code` is on `PATH`, otherwise the OS handler). GUI apps launched
  from a dock don't inherit `$EDITOR`.

## M5 entry gate (spike, 2–3 days)

The viewer is built only after a spike demonstrates all of the following, each with a
pass/fail check:

1. In-app navigation through raw-destination hooks across 3 entities, with back and
   forward.
2. Cross-entity anchor scrolling through injected slugs.
3. A relative PNG renders.
4. A CJK heading renders with the system fallback font on macOS.
5. A 200 KB entity renders at under 16 ms per frame once cached.
6. Idle CPU is about 0%: the repaint counter shows 0 over 2 s.

## Packaging

v0.1 ships the bare binary in release archives. M6 adds a macOS `.app`, a Windows
`.msi` and a Linux `.desktop` entry.
