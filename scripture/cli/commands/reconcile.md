---
kind: command
implements: [sync-model]
uses: [cli/commands/apply, cli/decision, cli/publisher, cli/forge, core/git]
code: [crates/scripture-cli/src/commands/reconcile.rs, crates/scripture-cli/src/reconcile/**]
---

# reconcile

Converges one implementation PR per group on the base branch's spec
([sync model §8](../../sync-model.md)).

## Usage

```
scripture reconcile [--phase all|implement] [--out <dir>] [--base <branch>] [--remote origin]
                    [--group <g>...] [--retry <g>...] [--deadline <dur>] [--allow-large] [--dry-run]
```

## Behavior

1. Resolve the forge, repository and base branch. Refuse a shallow clone (exit 2).
   Fetch `<remote>/<base>` and `<remote>/<prefix>sync/*`.
2. For each group in order, observe and [decide](../decision.md). The large-change
   guard defers groups whose regeneration would exceed `sync.max_changes`. For `Regenerate`, run the apply transaction
   in a fresh worktree of the base and commit a carrier.
3. **`--phase implement`:** write `plan.json` + `bundle.git` to `--out` (default
   `$RUNNER_TEMP/scripture-plan`, else `./scripture-plan`), after every group. Exits 0
   whenever a plan was written, so the publish job always runs.
4. **`--phase all`** (default): hand the plan to the [publisher](../publisher.md)
   in-process.
5. `--dry-run` prints the decisions and writes nothing (no agents, no pushes).
6. Print a per-group table (decision, PR, entities, outcome, cost), and append it to
   `$GITHUB_STEP_SUMMARY` when set. Exit with the numerically highest failure code.

## Exit codes

| Code | Meaning |
|------|---------|
| 0 | Converged, or nothing to do |
| 2 | Shallow clone or configuration error |
| 3 / 4 / 5 | The highest failure code across groups |

## Acceptance criteria

- [ ] The scenarios in [10 §3](../../../docs/plan/10-testing.md) pass against a bare origin and the fake forge.
- [ ] A second run with no changes performs zero writes (I4).
- [ ] `reconcile` refuses the print runner (exit 2) unless `--dry-run`.
- [ ] An error inside one group becomes failure memory for that group; later groups still run.
- [ ] A credential in agent output is never written to the plan or bundle.
- [ ] `github.bot_login` is resolved from the base configuration; an unresolvable login is exit 2.
