# ADR-0001: Rust workspace for core, CLI and desktop

**Status:** Accepted · 2026-10-08

## Context

Scripture must run in any repository regardless of language ("portable dev
dependency"), must never affect builds, and should be fast enough to run on every
keystroke-adjacent action (editor save → GUI reload, pre-commit `check`). The project
owner set an explicit requirement: **Rust, for maximal efficiency.** An earlier draft
considered a TypeScript monorepo (Node CLI + Tauri/React GUI). This ADR supersedes
that draft.

## Decision

One Cargo workspace with three crates: `scripture-core` (library), `scripture-cli`
(binary `scripture`) and `scripture-desktop` (binary `scripture-desktop`). Edition 2024.
No async runtime: the workload is small, file-bound, and subprocess-bound, and threads
plus channels suffice.

## Consequences

- A single native binary per platform with no runtime dependencies except `git`.
  It is trivially wrapped for npm/PyPI/Homebrew.
- Core logic is shared by CLI and desktop through a normal crate dependency, so there
  is no IPC or serialization boundary.
- The Rust toolchain is required to contribute. CONTRIBUTING documents
  `rustup` setup. The workspace builds with stable Rust only.
- Integrating the Claude Agent SDK in-process isn't possible (it is TS/Python). This
  is accepted: agents are subprocesses anyway (ADR-0004).

## Alternatives considered

- **TypeScript + Node CLI + Tauri/React.** Fastest to build a rich UI, but it requires
  a Node runtime in every consuming repository, has a heavier GUI (webview) and a
  slower CLI. It was rejected by the efficiency requirement.
- **Go.** Comparable portability, but a weaker native GUI story and no
  `pulldown-cmark`-class Markdown tooling with source offsets.
