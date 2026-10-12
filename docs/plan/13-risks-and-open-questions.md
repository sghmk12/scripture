# 13 — Risks and open questions

## Risks

| # | Risk | L | I | Mitigation |
|---|------|---|---|------------|
| R1 | **Spec granularity mismatch.** Specs are too vague (agents guess) or too detailed (prose code). | H | H | Kind templates; required sections; the [writing specs](../guide/writing-specs.md) guide with per-kind examples; `examples/`; feedback from the nightly agent run |
| R2 | **Agent output quality varies.** | H | M | Diff-centric prompts; verification + fix loop; impact hints; pluggable runners; nightly quality tracking (verify pass rate, cost); human review |
| R3 | **Cost surprises.** | M | M | Per-invocation and per-run budgets, deadline, large-change guard, failure/rejection memory, cosmetic auto-lock. Cost is shown in every PR and step summary |
| R4 | **CI setup friction** (two jobs, App, environments). | H | M | `init --github` writes the templates; an evaluation-mode single job; a step-by-step [CI guide](../guide/ci-setup.md); a timed onboarding dry-run in the M4 exit |
| R5 | **`GITHUB_TOKEN` PRs don't trigger CI.** | H | M | Guide and runtime warning; App recipe |
| R6 | **Claude Code CLI drift** (flags, stream schema). | M | M | Pinned tested version; minimum-version check; lenient parsing; golden transcripts updated per bump; `command` runner as an escape hatch |
| R7 | **Native GUI fidelity** (HTML, Mermaid, CJK). | M | L | Documented limitations; system CJK fallback; spike gate before M5 |
| R8 | **Spec drift via manual code edits.** | H | M | Cultural contract (behaviour changes start in the spec); `status --check` gate; M7 `scripture draft` |
| R9 | **Stacked PRs grow large** when docs keep changing before a merge. (The earlier risk, regenerate-only branches losing reviewer context, is resolved by stacking: [ADR-0013](decisions/0013-change-sets-and-stacking.md).) | M | M | Each stack is its own commit with a comment; `sync.max_changes` defers oversized sets; `scripture sets` shows what a set covers; `scripture:regenerate` rebuilds a branch from the base |
| R10 | **Security posture depends on users adopting the two-job workflow.** | M | H | Templates default to two jobs; evaluation mode warns loudly; the threat model is in the README |
| R11 | **Large monorepos.** | M | M | Change sets keep unrelated work apart (or `group_by = "system"`); CODEOWNERS per folder; enumeration limited to the spec root; multiple roots in M7 |
| R12 | **Claude Code sandbox unavailable on hosted runners.** | H | L | Not relied on. The two-job split is the boundary. The sandbox is opt-in |

## Open questions

| # | Question | Current answer | Revisit |
|---|----------|----------------|---------|
| Q1 | Wiki links? | No. Relative links render on GitHub | M7 editor |
| Q2 | Render the "effective spec" (inherited sections) for agents? | No. The agent gets parent paths; the GUI shows the chain | After M3 data |
| Q3 | Run agents on spec PRs by default? | No. Post-merge in v0.1; a hardened PR mode is planned for v0.2 ([ADR-0009](decisions/0009-trigger-after-merge-with-opt-in-pr-mode.md)) | After adoption |
| Q4 | Multiple spec roots per repository? | One per invocation | M7 |
| Q5 | Enforce `code:` globs as write boundaries? | No. Hints only. Possible opt-in `strict_code_paths` | After M4 |
| Q6 | Record resolved relation targets in the lock, to detect rebinding? | Not in v0.1; S023 warns | v0.2 |
| Q7 | Registry names (`scripture` on npm is taken)? | `@scripture-dev/cli`, `scripture-cli` (PyPI), `scripture-*` crates | M6 |
| Q8 | Does `--bare` drop project `.claude/settings.json` permission rules? | Unverified in docs. Scripture doesn't depend on it: an explicit `--settings`, deny rules, and the protected-path guard apply regardless | Each CLI bump |
