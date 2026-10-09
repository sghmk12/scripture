# ADR-0007: Shell out to `git` instead of linking a git library

**Status:** Accepted · 2026-10-08

## Context

Scripture needs a small set of git operations: repository discovery, reading blobs,
status, branch, commit, merge, push and fetch. Pushing and fetching must respect the
user's credentials, hooks, signing and config.

## Decision

Invoke the `git` CLI through one typed wrapper (`scripture_core::git::Git`), using
porcelain v1 `-z` / plumbing formats for machine-readable output and
`cat-file --batch` for bulk blob reads. Git ≥ 2.34 is required and checked once.

## Consequences

- It uses the user's exact git behaviour (credential helpers, SSH config, signing,
  hooks, `safe.directory`). That matters in CI and enterprise setups.
- Smaller binaries and faster builds than linking `libgit2` or `gix`.
- Subprocess overhead (~1–3 ms per call) is avoided on hot paths by batching
  (`cat-file --batch`).
- `git` must be installed. It always is where Scripture is useful.

## Alternatives considered

- **gix (gitoxide):** pure Rust and fast, but a large dependency tree, and
  push/credential support still trails the CLI.
- **git2 (libgit2):** C dependency, cross-compilation friction, and divergent
  behaviour from the CLI around credentials and config.
