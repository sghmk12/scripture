# Plan review: round 1

Three independent staff-level reviews of plan revision 1 (2026-10-08). Each returned
**NEEDS WORK**. Lenses:

- **A**: architecture and correctness of the data and sync model;
- **S**: security, threat model, CI/GitHub operations, cost;
- **P**: product fit, developer experience, scope and feasibility.

This log records every finding and how revision 2 resolved it. Counterexamples from
the reviews become regression tests ([10](../10-testing.md)).

## Blockers

| # | Finding | Resolution |
|---|---------|------------|
| A1 | Load errors (S001/S003/S017, `ignore`, BOM, invalid status) turned implemented entities into `removed`, and the agent then deleted their code | Added the **present** and **frozen** definitions. Removal requires that nothing on disk could be the entity. Load-errored entities are non-syncable. An invalid status is treated as draft. BOMs are ignored for parsing. Ignored entities are frozen, with S024 ([sync model §1, §3](../../../scripture/sync-model.md), [spec format §1.3, §3.3](../../../scripture/spec-format.md)) |
| A2 | `regenerate` force-pushed over human commits on closed PR branches; superseded close ignored humans | The human check runs on **every** existing bot branch. Archive before overwrite. Superseded close only happens without human commits (§8.2–8.4) |
| A3 | Per-group pending (R) and lock merging defined wrongly (cross-group removals, pre-merge computation, divergent resolvers) | The incremental-update machinery was removed. v0.1 regenerates bot branches from the base ([ADR-0011](../decisions/0011-regenerate-only-bot-branches.md)) |
| S1 | The agent can reach every credential in the reconcile job | **Two-phase reconcile:** an implement job (model key + read-only token) and a publish job (App token, no agent, validates commits) ([ADR-0010](../decisions/0010-two-phase-reconcile.md), [09](../09-security.md)) |
| P1 | v0.1 didn't deliver a portable, pinnable binary; `requires` was missing from the format; "no channel touches build files" was false | Release archives and `install.sh` are in v0.1. `requires` is in the format and `Config`. The canonical path touches no manifest, and wrappers are opt-in. Added invariant **I8 sidecar** with a test ([11](../11-distribution.md)) |

## Major

| # | Finding | Resolution |
|---|---------|------------|
| A4 | Guard gaps: verification could rewrite the spec; author edits were reverted silently; stray files got committed | Guard after every agent *and* verification run. Reverted content is copied to `reverted/`. Only the agent's change set is staged (§7) |
| A5 | Rejection memory counted Scripture's own superseded closes; picked the wrong PR; had no retry | Markers carry `closed_by: scripture`. PRs are ordered by `closed_at`. Added `--retry` |
| A6 | Failures and `skipped` were retried on every run | Failure PRs record outcome + desired state. No retry without a spec change or `--retry`. A lock-only commit replaces empty retry loops |
| A7 | Groups could starve, and timeouts didn't add up | The budget counts only groups that do agent work. Oldest-attempted groups run first. `--deadline`, per-run budget, revised timeouts |
| A8 | The human-commit heuristic was too strict and too weak, and needs-attention had no exit | Human means author **or** committer differs from the bot. Mechanical merges are exempt. Added the `scripture:regenerate` hand-back; the label is removed once resolved |
| A9 | Cosmetic detection was too coarse; moves could silently rebind | Compare normalised Markdown event streams. Moves are cosmetic only if every link resolves to the same target. Multi-segment refs are absolute. Added S023 for shadowing |
| A10 | Rename pairing holes | v0.1 pairs exact renames only: same path, then one-to-one by digest. Similarity pairing is deferred. Added the large-change guard |
| A11 | Case-insensitive filesystems and Unicode forms broke determinism | Enumerate with `git ls-files`. NFC ids. S021 for case and Unicode collisions. Case-exact code probe |
| A12 | Missing old content degraded unsafely; digest ≠ blob cases | `reconcile` refuses to run on a shallow clone. Removals without prior content are report-only. Added the S026 digest-mismatch check |
| A13 | Group, P_g and marker definitions were too vague | Exact `group()` function. `P_g` = actionable ∪ cosmetic. Strict marker schema with full digests. Branch-name sanitisation. Open-PR discovery via remote refs |
| A14 | Stale base snapshot; cleanup between groups | Re-fetch the base before each group. A fresh worktree per group |
| A15 | Assorted inconsistencies (I1 wording, I3 skipped/partial, exit codes, lexical scope rules, impact for removals) | All restated in the contract entities. Removing referenced entities is blocked by S004 |
| S2 | Claude permissions weren't a boundary; repo files could widen them; `--allowedTools` was comma-joined | Generated `--settings` with deny rules, `--strict-mcp-config`, `--permission-prompts none`, CLAUDE.md discovery off, instructions taken from the trusted revision, minimum CLI version (flags verified against the docs) |
| S3 | Planted hooks/config run during Scripture's later git calls | Hardened git after agent runs. `.git` config, hooks and refs are snapshotted. HEAD and ref changes in either direction are violations |
| S4 | Env scrubbing was a denylist | Allowlist. Model credentials go to the agent only. Verification gets none. Variable names are recorded |
| S5 | Symlinks, and a run directory the agent could write | Symlinks are errors and never followed. No-follow restore. Run directory outside the tree. `O_EXCL` files. Report via structured output |
| S6 | Agent text published unescaped | Fenced, capped and sanitised. Marker parsed last-only. Secret scan. Transcripts opt-in. 7-day retention |
| S7 | CI on bot branches runs agent code with secrets | Protected-path guard (workflows, agent config, CODEOWNERS…). The App lacks Workflows permission. README guidance on gating secret jobs and OIDC (T10) |
| S8 | `scripture.toml` is effectively CI code | CODEOWNERS recommendation. S028 warning on execution-config changes. Unsafe agent settings rejected unless explicitly allowed (T11) |
| S9 | Expensive retry loops after post-agent failures | Failure memory in markers. A branch whose PR creation failed is reused without re-running the agent. Capability warnings. Capped regenerations. Step summary |
| S10 | Time and cost limits didn't fit | Non-zero per-invocation budget. `max_run_budget_usd`. `--deadline`. Prompt cap of about 100k tokens with batching. Always pass `--max-turns`. Signal handling |
| S11 | Agent runs not isolated | Process-group kill after every run, bounded draining, subreaper on Linux, a fresh worktree per group, I1/I5 checked on commits |
| S12 | I6 and identity gaps; a legacy bot email; no committer identity | Human check on every existing branch. Default identity is `github-actions[bot]` (configurable for Apps). Author and committer both set |
| S13 | The install path wasn't a supply-chain control | `version: source` by default (pinned by the action ref). Attestations. Cache saved before agents run. Claude Code pinned and installed with `--ignore-scripts` before secrets exist. Nested actions pinned |
| P2 | "Any submitted change" was reinterpreted as post-merge without sign-off | [ADR-0009](../decisions/0009-trigger-after-merge-with-opt-in-pr-mode.md) records the decision and adds an opt-in, label-gated PR mode for same-repo PRs (W11) |
| P3 | The onboarding flow was broken (`new` creates drafts; `lock --all` skipped them) | W2 uses `new --active`. Added the large-change guard. Incremental-adoption guidance |
| P4 | Normative docs lived outside the spec graph | [ADR-0012](../decisions/0012-normative-contracts-in-the-spec.md): `contract` entities with `implements:` |
| P5 | Plan and entities already disagreed | Interface code blocks removed from the plan. A doc-contract test. A link check in CI |
| P6 | M0–M5 too large; no sizing | Walking-skeleton milestone. T-shirt sizes. Deferrals (incremental updates, merge driver, similarity renames) |
| P7 | egui_commonmark pitfalls | Verified against the source: raw-destination hooks, slug injection for scrolling, image loaders, a font fallback, an editor template. Added the M5 spike gate ([07](../07-desktop-gui.md)) |
| P8 | Under-tested seams | Forge HTTP contract tests, egui_kittest in M5, nightly real-agent quality run, sidecar test, startup measurement |
| P9 | `examples/` and user guides were unplanned | `examples/` and `docs/guide/` are scheduled in M2–M4. Added a glossary |
| P10 | Governance for a spec-first OSS repo not designed | [GOVERNANCE.md](../../../GOVERNANCE.md): spec-first rule, `status --check` gate, sole CODEOWNER, dogfood drafts as tracker, no CLA |
| P11 | Id rules ambiguous; silent rebinding; `root` not reserved | Folder-entity scope defined. Absolute multi-segment refs. S023. `root` reserved (S013) |

## Minor

| # | Finding | Resolution |
|---|---------|------------|
| P12 | Exit criteria not objectively checkable | Each milestone exit is a named test or script ([12](../12-milestones.md)) |
| P13 | The dogfood spec didn't follow its own shapes; template `{{title}}` misuse | Dogfood entities conformed (`check --strict` in CI). Added `{{name}}`. Member tables removed |
| P14 | Small contradictions (metric wording, merge driver, `gui` exit code, cargo-deny cycles, failure-code precedence) | Fixed in 01, 03 and the contracts |
| S14 | Workflow templates: path-filtered required check, App token as a secret, forks, annotation encoding | `check` on every PR. App token minted in-job. Fork guard. Encoded `--format github` output |
| S15 | Forge details (GHES base, token in argv, POST retries, rate limits, closed_at) | All adopted ([08 §4, §6](../08-github-integration.md)) |
