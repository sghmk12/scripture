---
kind: command
implements: [sync-model]
uses: [core/status, core/change-plan, core/lockfile, core/git, cli/agent, cli/guard, cli/verifier, cli/environment, cli/run-dir, cli/forge]
code: [crates/scripture-cli/src/commands/apply.rs, crates/scripture-cli/src/transaction.rs]
---

# apply

Implements pending spec changes with an agent: the local half of the sync loop.

## Usage

```
scripture apply [<id>...] [--runner claude|command|print] [--allow-dirty] [--allow-noop]
                [--allow-large] [--commit] [--pr] [--branch <name>] [--no-verify] [--yes]
```

## Behavior

Runs the transaction of [sync model §7](../../sync-model.md). The transaction
(`transaction.rs`) is shared with [reconcile](./reconcile.md):

1. Select changes, refusing blocked ones and enforcing the large-change guard. Print
   the plan summary (entities, change kinds, runner, verification commands). On a TTY,
   confirm unless `--yes`.
2. Preflight (git ≥ 2.38, SHA-1, no operation in progress, clean outside the spec
   unless `--allow-dirty`).
3. With `--pr`/`--branch`, switch to `scripture/apply/<slug>`.
4. Snapshot → plan → agent → guard → verify (+ fix loop) → guard.
5. Record the lock, unless the agent failed or the runner is `print`.
6. With `--commit`/`--pr`, stage the agent's change set, the lock, and the spec paths
   that were already dirty, then commit with trailers. `--pr` also pushes and opens a
   PR.
7. Print a summary: changes, files touched, files left unstaged, verification,
   violations, run directory, cost.

## Exit codes

| Code | Meaning |
|------|---------|
| 0 | Implemented, or nothing to do |
| 2 | Usage or preflight error, or a requested id isn't pending (without `--allow-noop`) |
| 3 | Agent failed (lock untouched) |
| 4 | Verification failed after fix attempts (lock updated) |
| 5 | Commit, push or PR failed |

## Acceptance criteria

- [ ] spec-editor fake agent: the spec is restored, copies are saved under `reverted/`, and the violation is reported.
- [ ] failing fake agent: the lock is byte-identical to before.
- [ ] `--runner print`: `git status` is unchanged.
