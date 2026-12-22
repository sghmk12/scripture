# 12 — Milestones

Each milestone ships on its own and has an **exit check that is a named test or
script**. Sizes: S ≈ days, M ≈ 1–2 weeks, L ≈ 2–4 weeks, for one engineer.

```
M0 ─► M1 (walking skeleton) ─► M2 ─► M3 ─► M4a ─► M4b
                    └──────────► M5 (needs M2; changes view needs M1)
M4b + M5 ─► M6 ─► M7
```

| Milestone | Size | Scope | Exit check |
|-----------|------|-------|------------|
| **M0 Foundations** | S | Cargo workspace (edition 2024, MSRV 1.95, `Cargo.lock`); licence, README, CONTRIBUTING, GOVERNANCE, SECURITY, CODEOWNERS, templates; `ci.yml` (fmt, clippy, test, deny, link check); this plan and the dogfood spec, with the contracts locked and unbuilt components `draft` | `ci.yml` green on `main` |
| **M1 Walking skeleton** | M | Minimal end-to-end: load → `check` → `status` → `lock` → `apply` (command runner, guard v0) → `reconcile` regenerate (one process, fake forge) | `tests/reconcile.rs` passes |
| **M2 Spec model** | M | Every [spec-format](../../scripture/spec-format.md) rule and diagnostic; `init`, `new`, `ls`, `show`, `graph`, `diff`; `examples/` sample repo (non-Rust); guides: getting started, writing specs, glossary | `broken` fixture golden diagnostics; `perf_load_1k`; `init_is_a_sidecar` (I8) |
| **M3 Agent hardening** | L | Claude runner (settings file, structured report, version check); full guard (protected paths, `.git` checks, hardened git, no-follow restore); env allowlist; run directory; verification + fix loop; large-change guard; sanitiser; `apply --commit`. CI adds `check --strict` and `status --check --since` | Fake-agent suite (10 §2) green; `scripts/e2e-agent.sh examples/` with real Claude Code passes verification on ≥ 3 of the 4 example changes |
| **M4a CI core** | L | Decision function; two-phase reconcile; publisher (re-derivation, carrier validation, commit-tree); GitHub forge; markers; `action.yml`; check, secure and eval templates; `apply --pr`; step summary; guide: CI setup | `decide.rs` table tests, `reconcile.rs`, including malicious plans and bundles, and the `forge/github.rs` HTTP tests green |
| **M4b CI polish** | M | Archive + `scripture:regenerate` hand-back, rejection and failure memory polish, deadline and run budget, capability warnings. **T16 closure:** the implement job runs the agent as a separate unprivileged user without sudo (or in a container without the Docker socket) | A live sandbox run opens, then regenerates, a PR. Timed onboarding dry-run (fresh sandbox, App creation included, agent time excluded) ≤ 30 min. A sandbox test shows the agent can't read the runner's Actions token or write the cache (T16) |
| **M5 Desktop** | L | Spike gate ([07](07-desktop-gui.md#m5-entry-gate-spike-23-days)); viewer per the [UX contract](../../scripture/desktop/ux.md): tree, docs, navigation, backlinks, diagnostics, quick open, live reload. **Stretch:** changes view, graph view | `scripture-desktop/tests/ui.rs` (egui_kittest); `--measure-startup` within budget |
| **M6 Distribution** | M | **v0.1 part:** release workflow (matrix, checksums, attestations), `install.sh`/`install.ps1`. **Later:** crates.io, npm/PyPI wrappers, Homebrew, signed installer, fuzzing, app bundles | `install.sh` → `scripture --version` on each target in the release workflow's smoke job |
| **M7 Beyond (v0.2+)** | — | PR mode ([ADR-0009](decisions/0009-trigger-after-merge-with-opt-in-pr-mode.md)), `scripture draft` (spec from code), GUI editing, `scripture lsp`, incremental bot-branch updates, similarity renames, asset digests, more forges, Agent SDK runner, multiple spec roots | — |

**v0.1.0** = M0–M5 (M5 stretch optional) + the v0.1 part of M6. v0.1.0 is not tagged
until M4b's T16 exit check passes.

## Onboarding targets (from [01](01-vision.md))

- With a prebuilt binary, install → first local `apply` takes **< 15 min**.
- Following the CI guide with a GitHub App, it takes **< 30 min** to reach the first
  CI implementation PR.

Both are timed dry-runs and part of the M4 exit.

## Dogfooding as the progress tracker

This repository's own spec doubles as the tracker:

- Entities for functionality not yet built are `status: draft`.
- When a milestone lands, its entities are switched to `active` and locked (`scripture
  lock`) in the same PR.
- `scripture status` and `scripture ls --status draft` show what remains.
