# Plan review: round 2

Two independent staff-level reviews of revision 2:

| Lens | Verdict |
|------|---------|
| **C**: correctness of the sync model, plus security/operations | NEEDS WORK (2 blockers) |
| **P**: product, developer experience, feasibility and consistency | PASS WITH MINOR FIXES (no blockers) |

Revision 3 resolves them as follows.

## Blockers (C)

| # | Finding | Resolution |
|---|---------|------------|
| C-N1 | Publish *replayed* the untrusted plan: leases, bases, labels, comments, deletions and commit metadata all came from the implement job | Publish **re-derives everything**. It observes remote state itself and re-runs the deterministic [decision](../../../scripture/cli/decision.md). Plan entries carry only `{group, base_sha, carrier, report}`. `base_sha` must be an ancestor of the observed base with an unchanged desired state. Publish validates the carrier **tree**, builds its own commit with `git commit-tree`, pushes with leases on SHAs it observed, and renders all PR text from its own templates ([sync model §8.5–8.7](../../../scripture/sync-model.md), [ADR-0010](../decisions/0010-two-phase-reconcile.md)) |
| C-N2 / P3 | PR mode: a spend loop, the workflow taken from the PR, and label approval not bound to a SHA | **Deferred to v0.2**, with its required constraints listed in [ADR-0009](../decisions/0009-trigger-after-merge-with-opt-in-pr-mode.md). Local `apply` gives spec + code in one PR today |

## Major

| # | Finding | Resolution |
|---|---------|------------|
| C-N3 | The lock "recomputation" was impossible (agent-chosen code hints), and benign skips failed it | Replaced with a lock **predicate**: `L1[e] ∈ {L0[e], I3(e)}`; code hints ⊆ parent ∪ files the carrier added or modified; canonical bytes; every other entry unchanged (§8.6) |
| C-N4 | "Present by path" contradicted same-path renames; a load error plus a move still removed code | Presence redefined (a syncable entity with a different id at the path doesn't count). Same-path renames are paired first. **While any S001/S017 error could hide an id, every removal is report-only.** Ignore is decided by glob match (§1, §3) |
| C-N5 | `P_g` shrinking when a change became blocked was read as "superseded" or "changed" | **Hold** when `M.desired` covers blocked or load-frozen ids. `D_g` counts only non-cosmetic actionable changes (§8.1, §8.3) |
| C-N6 | Convergence holes: stale body marker, merged-then-reverted branches, budget bypass, a silent dead end | The marker is read from the bot tip commit first. Leftover bot-only branches are deleted. Crash recovery requires `B..br` to be non-empty. Every Regenerate counts against budget, deadline and `max_groups_per_run`. Exhausted regenerations lead to Hold + needs-attention |
| C-N7 | `--retry` and `scripture:regenerate` were dead in the common case | Both **force** regeneration (archiving human commits). The label is removed after use (§8.2–8.3) |
| C-N8 | The publish job ran repository-controlled build inputs | Publish builds from the action tree with `RUSTUP_TOOLCHAIN` pinned, an isolated `CARGO_HOME` and no cache. Added protected paths: `**/scripture.toml`, `rust-toolchain*`, `.cargo/**`. Templates pin the exact release tag |
| P1 | Dogfood bootstrap: an empty lock and everything active | At the end of the initial implementation, built components are locked and unbuilt ones marked `draft`. CI gates are phased (12 M0/M3) |
| P2 | The `status --check` gate blocked spec-only PRs | Diff-scoped gate: `status --check --since <base>` fails only when a PR changes spec **and** code without locking ([GOVERNANCE](../../../GOVERNANCE.md)) |
| P4 | CI onboarding was heavy, and evaluation mode wasn't delivered | `init --github --mode eval` writes a single-job template with the required repository setting called out. The secure template has a toolchain-setup placeholder and covers the GitHub Free/environments caveat. The CI guide is planned per plan tier |
| P5 | The template floated `@v0` | `init` pins `sghmk12/scripture@v<exact version>`. The guide says to bump it together with `requires` |
| P6 | Normative agent contracts still lived in `docs/plan` | New contract entity [`scripture/cli/agent/prompt.md`](../../../scripture/cli/agent/prompt.md), implemented by change-plan and the runners. [`scripture/cli`](../../../scripture/cli/README.md) holds the single exit-code table |
| P7 | v0.1 scope was too large | PR mode moved to v0.2. M4 split into M4a/M4b. `apply --pr` moved to M4a. The graph and changes views became M5 stretch |

## Minor

| # | Finding | Resolution |
|---|---------|------------|
| C-N9 | Claude runner gaps | `extra_args` allowlist. `permission_mode` validated. Structured-output retry failure means `partial`. The sandbox key is documented in §7.1. Env inheritance by agent-run commands is documented honestly |
| C-N10 | Worktree and global git config hardening | `GIT_CONFIG_GLOBAL=/dev/null`, `GIT_CONFIG_NOSYSTEM=1`, `commit.gpgsign=false`. Bundle import uses fsck, refs restriction, a size cap and tree-name checks. The contract states plainly that isolation inside a job isn't a boundary |
| C-N11 | Cosmetic edge cases | Moves across directories are never cosmetic. Unknown keys count for semantic equality. Cosmetic changes don't regenerate |
| C-N12 / P9–P12 | Internal consistency and broken references | Per-group `base_sha`. `attempted_at` added to the marker. Closed PRs listed by `closed_at`. Trailer example corrected. `branch_prefix` must be non-empty. Anchors fixed. Round-2 log added |
| P8 | `init` left work pending | `init` locks the root entity it writes |
| P13 (round 1) | `{{title}}` misuse in the template | Uses `{{name}}` |
