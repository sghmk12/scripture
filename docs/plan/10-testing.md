# 10 — Testing

The deterministic core carries most of the risk and gets most of the tests. Agents are
simulated by **fake agents**, scripts driven by the `command` runner. That way the full
apply/reconcile/publish pipeline runs without a model or network. The prompt itself,
the real product, is measured by a budget-capped nightly run against real Claude Code.

## 1. Layers

| Layer | Where | What | Tooling |
|-------|-------|------|---------|
| Unit | `scripture-core/src/**` | Every spec-format and sync-model rule (tests reference the section number) | `cargo test`, `insta` |
| Golden | `scripture-core/tests/golden.rs` | Prompts and diffs for fixtures, byte-exact (I7) | `insta` |
| Property | `scripture-core/tests/props.rs` | Lock round-trip and canonical idempotence; `pending(S, lock_all(S)) = ∅`; pending ignores lock line order; status is invariant under file enumeration order | `proptest` |
| Doc contract | `scripture-core/tests/contracts.rs` | The `scripture.toml` block in [spec format §7.1](../../scripture/spec-format.md) parses; the dogfood workspace has no `check` errors | |
| CLI integration | `scripture-cli/tests/*.rs` | Real git repos in temp dirs; every command's exit codes and JSON; `apply` with fake agents (see §2) | `assert_cmd`, `tempfile` |
| Sidecar (I8) | `scripture-cli/tests/sidecar.rs` | Runs every non-agent command in a temp repo and diffs the tree: writes only under `scripture/` and the run directory | |
| Reconcile | `scripture-cli/tests/reconcile.rs` | A bare repo as `origin`; `FakeForge` (JSON state behind the `Forge` trait, enabled in debug builds by `SCRIPTURE_FORGE=fake:<file>`); the scenarios in §3 | |
| Decision | `scripture-cli/src/reconcile/decide.rs` | Table tests for every branch of sync model §8.3 | |
| Publish validator | `scripture-cli/tests/publish.rs` | **Malicious plans:** fake base, foreign lease, extra branches, arbitrary labels and comments, forged markers, credentials in text. **Malicious bundles:** spec edits, non-canonical or tampered lock, foreign code hints, protected paths, symlinks, gitlinks, `.git` components, oversized | |
| Forge HTTP | `scripture-cli/tests/github_http.rs` | A std `TcpListener` mock server: pagination, label creation on 422, `Retry-After`, no blind retry of POST, GHES base derivation | |
| Desktop logic | `scripture-desktop/src/**` | Navigator, tree, link hooks, slug injection, layout determinism, quick-open scoring | `cargo test` |
| Desktop UI | `scripture-desktop/tests/ui.rs` | Each link class, back/forward, quick open, reload on file change, rendered headless | `egui_kittest` |
| Perf | `*/tests/perf.rs` (ignored) | Budgets in [03](03-architecture.md#performance-budgets) at 3× | release-mode CI job |
| Real agent (nightly) | `.github/workflows/nightly-agent.yml` | `examples/` scenarios with Claude Code; records verify pass rate, turns and cost; budget-capped at $5 per night; skipped when the secret is absent | |

## 2. Fake agents

Shell scripts under `crates/scripture-cli/tests/agents/`:

| Agent | Behaviour |
|-------|-----------|
| good | writes the expected code |
| spec-editor | modifies, creates and deletes spec files |
| lock-editor | edits the lock |
| committer | runs `git commit` |
| hook-planter | writes `.git/hooks/pre-commit` and `core.fsmonitor` |
| protected-writer | edits `.github/workflows/x.yml` and `CLAUDE.md` |
| symlinker | replaces a spec directory with a symlink |
| failing | exits 1 |
| sleeper | ignores SIGTERM (tests timeout and group kill) |
| daemoniser | spawns a `setsid` child that keeps writing |
| skipper | reports one entity `skipped` |
| formatter-verify | a verification command that rewrites spec files |

## 3. Reconcile scenarios

- W4 happy path.
- W5 regenerate on spec change.
- Human commit → needs-attention.
- `scripture:regenerate` → archive + regenerate.
- GitHub "Update branch" merge commit counts as mechanical, not as someone else's commit.
- Change sets: overlapping updates join an open set, unrelated ones get their own PR,
  bridging updates combine sets; stacking keeps reviewers' commits; unstackable
  branches are held.
- Closed PR rejection memory.
- Superseded close (marker `closed_by=scripture`), then revert-of-revert reopens.
- Agent failure → failed PR, no retry, then `--retry`.
- Crash between push and PR creation → PR opened without running the agent.
- Base moves mid-run.
- Starvation: no-op groups don't consume the budget.
- Deadline stops new groups.
- Large-change guard.
- Blocked groups (validation errors) are skipped.
- **Idempotency (I4):** a second run makes zero pushes and zero forge writes.

## 4. Invariant coverage

| Invariant | Tests |
|-----------|-------|
| I1 | spec-editor, formatter-verify, publish validator (spec diff) |
| I2 | lock-editor, publish validator (lock recomputation) |
| I3 | apply (good, skipper, multi-change), property tests |
| I4 | reconcile idempotency |
| I5 | reconcile asserts the bare origin's base ref is unchanged; validator prefix check |
| I6 | `spec_changes_stack_onto_the_open_pr_and_keep_reviewer_commits`, `a_branch_that_edits_the_spec_is_held_not_stacked`, archive scenario |
| I7 | golden prompts identical on the Linux, macOS and Windows CI legs (CRLF + BOM + NFD fixtures) |
| I8 | sidecar test |
| I9 | `hold_always_has_a_pr_to_carry_it` (decision table, exhaustive), `pending_work_that_stays_untracked_fails_publish`, `a_group_that_died_mid_run_gets_failure_memory_not_a_rerun`, `a_squash_merged_branch_with_human_commits_does_not_block_the_group` |

## 5. CI gates (this repository)

`ci.yml` runs on every PR and on `main`:

1. `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings`.
2. `cargo test --workspace --locked` on ubuntu, macOS and windows.
3. MSRV `cargo check`.
4. `cargo deny check`.
5. Desktop build on all three OSes.
6. `scripture check --strict` on this repository's own spec.
7. `scripture status --check --since origin/main`: a PR that changes spec *and* code
   must record the lock ([GOVERNANCE](../../GOVERNANCE.md)). Spec-only PRs pass.
8. An offline link check of `docs/**` and `scripture/**`.
9. Perf guards (release, ignored tests).
