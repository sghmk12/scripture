---
kind: command
implements: [sync-model]
uses: [cli/commands/apply, cli/decision, cli/publisher, cli/forge, core/git]
code: [crates/scripture-cli/src/commands/reconcile.rs, crates/scripture-cli/src/reconcile/**]
---

# reconcile

Keeps one implementation PR per [change set](../change-sets.md) current with the base
branch's spec ([sync model §8](../../sync-model.md)), whoever reviews and merges it.

## Usage

```
scripture reconcile [--phase all|implement] [--out <dir>] [--base <branch>] [--remote origin]
                    [--group <set>...] [--retry <set>...] [--deadline <dur>] [--allow-large] [--dry-run]
```

## Behavior

1. Resolve the forge, repository and base branch. Refuse a shallow clone (exit 2).
   Fetch `<remote>/<base>` and `<remote>/<prefix>sync/*`.
2. Compute the change sets at the base (open PRs included), then observe and
   [decide](../decision.md) each set in order. The large-change guard defers sets
   whose work would exceed `sync.max_changes`. For `Regenerate`, run the apply
   transaction in a fresh worktree of the base; for `Stack`, in a worktree of the base
   with the PR's branch merged in, on the delta against the branch's lock. Commit a
   carrier either way.
3. **`--phase implement`:** write `plan.json` + `bundle.git` to `--out` (default
   `$RUNNER_TEMP/scripture-plan`, else `./scripture-plan`), after every set. Exits 0
   whenever a plan was written, so the publish job always runs.
4. **`--phase all`** (default): hand the plan to the [publisher](../publisher.md)
   in-process.
5. `--dry-run` prints the decisions and writes nothing (no agents, no pushes).
6. Print a per-set table (decision, PR, entities, outcome, cost), and append it to
   `$GITHUB_STEP_SUMMARY` when set. Exit with the numerically highest failure code.

## Exit codes

| Code | Meaning |
|------|---------|
| 0 | Converged, or nothing to do |
| 2 | Shallow clone or configuration error |
| 3 / 4 / 5 | The highest failure code across sets |

## Acceptance criteria

- [ ] The scenarios in [10 §3](../../../docs/plan/10-testing.md) pass against a bare origin and the fake forge.
- [ ] A second run with no changes performs zero writes (I4).
- [ ] `reconcile` refuses the print runner (exit 2) unless `--dry-run`.
- [ ] An error inside one set becomes failure memory for that set; later sets still run.
- [ ] A spec update to a doc pending in an open PR stacks onto that PR (a fast-forward that keeps others' commits); an unrelated update gets its own PR.
- [ ] A credential in agent output is never written to the plan or bundle.
- [ ] `github.bot_login` is resolved from the base configuration; an unresolvable login is exit 2.
