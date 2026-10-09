---
kind: system
uses: [core]
code: [crates/scripture-cli/**]
---

# CLI

The `scripture` binary: the portable dev dependency teams install into any
repository. It wraps the [core library](../core/README.md) with commands, runs
[agents](./agent/README.md) under [guardrails](./guard.md), [verifies](./verifier.md)
their output, and talks to the [forge](./forge/README.md).

## Purpose

One fast, dependency-free executable that does everything except render the GUI.

## Responsibilities

- Parse arguments (clap, derive API), resolve the workspace, dispatch to
  [commands](./commands/README.md).
- Own the stable **exit codes** and the `--format json` schemas
  ([03 §Cross-cutting](../../docs/plan/03-architecture.md#cross-cutting-concerns)).
- Own every side effect on the repository and the forge.

## Global options

| Option | Env | Meaning |
|--------|-----|---------|
| `-C <dir>` | | Run as if started in `<dir>` |
| `--root <dir>` | `SCRIPTURE_ROOT` | Spec root (skips discovery) |
| `--color <auto\|always\|never>` | `NO_COLOR` | Colour output |
| `-q`, `-v`, `-vv` | `SCRIPTURE_LOG` | Verbosity |

## Exit codes

| Code | Meaning |
|------|---------|
| 0 | Success |
| 1 | Ran, found problems (`check` errors; `--check` modes with pending changes) |
| 2 | Usage, configuration or environment error (including preflight, a missing tool, `requires` mismatch) |
| 3 | Agent failed |
| 4 | Verification failed |
| 5 | Git or forge failure |
| 130 / 143 | Interrupted (SIGINT / SIGTERM) |

This table is the single source of exit codes.

## Acceptance criteria

- [ ] `scripture --help` lists every command with a one-line summary.
- [ ] Every error path maps to one of the exit codes above (integration-tested).
