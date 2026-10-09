---
kind: module
code: [crates/scripture-core/**]
---

# Core library

`scripture-core`: the spec model. It parses workspaces, builds the relationship
graph, validates, hashes, reads and writes the lock, computes pending changes and
diffs, and renders agent prompts.

## Purpose

Be the single implementation of the [spec format](../spec-format.md)
and [sync semantics](../sync-model.md), shared by the
[CLI](../cli/README.md) and the [desktop app](../desktop/README.md) so they agree by
construction.

## Responsibilities

- Pure, deterministic functions over workspace content (I7).
- File-system loading and `git` plumbing, behind small seams that tests can replace
  with in-memory data.
- No network, no agent execution and no UI. These belong to the binaries.


## Public API shape

`scripture_core::{config, model, parse, resolve, workspace, graph, validate, hash,
lock, status, diff, plan, git}`, with convenience re-exports of `Workspace`, `Graph`,
`Lockfile`, `Diagnostic` and `Config` at the crate root. Errors are typed with
`thiserror`. No module panics on user input.
