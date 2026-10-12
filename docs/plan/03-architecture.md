# 03 — Architecture

## System context

```mermaid
flowchart LR
  author([Spec author]) -- edits --> spec[(scripture/<br/>spec graph)]
  reviewer([Reviewer]) -- reviews --> pr[[Pull requests]]
  subgraph repo[Repository]
    spec
    code[(Code)]
    lock[(scripture.lock)]
  end
  cli[scripture CLI] -- reads --> spec
  cli -- writes --> lock
  cli -- spawns --> agent[[Agent process]]
  agent -- edits --> code
  cli -- REST --> gh[(GitHub)]
  gh --> pr
  desktop[scripture-desktop] -- reads + watches --> spec
```

Scripture owns three components: the **core library**, the **CLI**, and the
**desktop app**. The agent and the forge are external systems behind narrow
interfaces.

## Crates

| Crate | Kind | Responsibility | Spec |
|-------|------|----------------|------|
| `scripture-core` | lib | Spec model: config, parse, resolve, workspace, graph, validate, hash, lock, status, diff, plan, git | [core](../../scripture/core/README.md) |
| `scripture-cli` | bin `scripture` | Commands, agent runners, guards, verification, forge, reconcile, publish | [cli](../../scripture/cli/README.md) |
| `scripture-desktop` | bin `scripture-desktop` | Native egui viewer | [desktop](../../scripture/desktop/README.md) |

Every module's interface is specified in its entity file. This document does not
repeat interfaces, to avoid drift (round-1 review).

### Boundaries

- `scripture-cli → scripture-core` and `scripture-desktop → scripture-core`. Nothing
  depends on the binaries. (Cargo forbids dependency cycles.)
- `scripture-core` has **no network, agent or UI code**. Its side effects are reading
  the workspace, writing the lock (`Lockfile::write`), and invoking `git` through the
  `git` module, which is the only place it spawns a process.
- `scripture-desktop` is **read-only** with respect to the repository.
- The **normative contracts** ([spec format](../../scripture/spec-format.md),
  [sync model](../../scripture/sync-model.md), [desktop UX](../../scripture/desktop/ux.md))
  are entities with kind `contract`. The components that realise them declare
  `implements:`, so a contract edit raises impact on exactly those components
  ([ADR-0012](decisions/0012-normative-contracts-in-the-spec.md)).

## Data flow

**`check`**: discover → load (`git ls-files` + parallel parse) → graph → validate →
render.

**`apply`** (local):

```
load → lock → pending → select (ids, blocked, cosmetic, guard) → preflight → snapshot
→ plan/prompt (run dir outside the tree) → agent → guard → verify ⟲ fix → guard
→ record lock → [commit staged change set] → [push + PR]
```

**`reconcile`** (CI), two phases ([ADR-0010](decisions/0010-two-phase-reconcile.md)):

```
implement (read-only creds): fetch → change sets → per set: observe → decide → [worktree from base (+ PR branch merged in, for a stack) → apply transaction → carrier] → plan.json + bundle
publish (write creds):       fresh clone → observe → decide (again) → validate carrier tree → commit-tree → push --force-with-lease → forge writes
```

Locally, `scripture reconcile` runs both phases in one process. The validator always
runs.

**desktop**: loader thread (discover → load → graph → validate → status) and watcher
thread (notify, 150 ms debounce) → `Arc<Snapshot>` → UI thread.

## Cross-cutting concerns

**Errors.** Core errors are typed (`thiserror`). The binaries use `anyhow` with
context. Messages say what failed, where (file:line when known), and what to do next.

**Exit codes** are specified once, in [`scripture/cli`](../../scripture/cli/README.md#exit-codes).
`reconcile` exits with the numerically highest failure code across change sets.

**Output.** Results go to stdout. Progress and logs go to stderr. Inspection commands
support `--format json`, with a versioned schema (`"schema": "scripture.<cmd>/v1"`).

**Paths.** Spec and code paths are `/`-separated, repo- or root-relative strings, as
git reports them. They become OS paths only at IO boundaries.

**Concurrency.** No async runtime. Parsing runs in parallel with `std::thread::scope`.
Agent and verification output is pumped on threads. The desktop app uses three
threads joined by channels.

## Performance budgets

These are measured on a 1,000-entity generated fixture (~4 MB) on a laptop:

| Operation | Budget | Measured by |
|-----------|--------|-------------|
| Load + parse + graph + validate | < 100 ms | `perf_load_1k` (ignored test, release) |
| `status` beyond load (excluding blob reads) | < 20 ms | `perf_status_1k` |
| Desktop first frame | < 300 ms | `scripture-desktop --measure-startup` |
| Desktop idle repaints | 0 per second | `--measure-startup` repaint counter over 2 s |
| CLI binary size | < 12 MB stripped | release workflow check |

CI fails when a budget is exceeded by more than 3×. That margin catches algorithmic
regressions despite noisy runners.

## Platform support

| Platform | CLI | Desktop |
|----------|-----|---------|
| macOS arm64 / x86_64 | ✅ | ✅ |
| Linux x86_64 / arm64 (glibc) | ✅ | ✅ |
| Linux x86_64 musl (static) | ✅ | — |
| Windows x86_64 | ✅ | ✅ |

Rust edition 2024. The MSRV is 1.95 (eframe's), declared in `Cargo.toml` and tested in
CI. Git ≥ 2.38 is required (`merge-tree --write-tree`) and checked at startup.

## Dependency budget

| Crate | Used by | Why |
|-------|---------|-----|
| `serde`, `serde_json`, `toml` | all | Config, lock, JSON output |
| `serde-saphyr` | core | Panic-free YAML frontmatter ([ADR-0008](decisions/0008-config-and-lock-formats.md)) |
| `pulldown-cmark` | core | CommonMark + GFM with offsets |
| `similar` | core | Unified diffs |
| `sha1` | core | Git blob digests |
| `globset`, `walkdir` | core | Ignore globs; non-git enumeration |
| `unicode-normalization` | core | NFC ids |
| `semver` | core | `requires` ranges |
| `indexmap`, `thiserror` | core | Ordered maps; typed errors |
| `clap`, `anyhow`, `ureq`, `anstream`, `anstyle`, `libc` (unix) | cli | Args, errors, HTTPS (rustls), colour, process groups and signals |
| `ignore` | cli | Code-glob matching that honours `.gitignore` (S010) |
| `eframe`, `egui_commonmark`, `egui_extras`, `image`, `rfd`, `notify`, `open` | desktop | GUI, Markdown, images, dialogs, watching, the OS handler |
| dev: `tempfile`, `insta`, `assert_cmd`, `predicates`, `proptest` | tests | |

`cargo deny` checks advisories, licences and sources in CI.
