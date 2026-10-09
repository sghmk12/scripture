# ADR-0005: Native egui/eframe desktop viewer

**Status:** Accepted · 2026-10-08

## Context

The desktop app renders and navigates Markdown entities, a relationship graph, and
diffs. The efficiency requirement (ADR-0001) favours native rendering over a webview.
The GUI must share `scripture-core` directly.

## Decision

Use `eframe` (egui) with `egui_commonmark` for Markdown (pulldown-cmark based, syntax
highlighting via syntect). Custom painting for the graph view. `notify` for watching,
`rfd` for dialogs.

## Consequences

- Single native binary, fast startup, and idle CPU ≈ 0% thanks to reactive repainting.
  No JS toolchain anywhere in the project.
- Immediate-mode UI is simple to reason about and test (`egui_kittest`).
- Rich-text fidelity is below a browser's (e.g. no HTML blocks inside Markdown). This
  is acceptable for specs, which are GFM. HTML blocks render as code.
- In-app link navigation requires link rewriting + hooks (07 §4) instead of DOM events.

## Alternatives considered

- **Tauri + web frontend:** best rendering fidelity, but a webview and a JS toolchain.
- **iced:** elegant architecture, but a smaller ecosystem for Markdown/graph widgets.
- **gpui (Zed):** high performance, but limited platform support and documentation for
  third parties.
- **Slint:** good native widgets, but weaker rich-text/Markdown story.
