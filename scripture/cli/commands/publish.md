---
kind: command
implements: [sync-model]
uses: [cli/publisher]
code: [crates/scripture-cli/src/commands/publish.rs]
---

# publish

The CI publish phase: re-derives decisions and publishes validated carriers.

## Usage

```
scripture publish [<dir>] [--remote origin] [--retry <g>...] [--dry-run]
```

## Behavior

1. Load the plan from `<dir>` (default `$RUNNER_TEMP/scripture-plan`).
2. Run the [publisher](../publisher.md).
3. Print and write the step summary.

## Exit codes

| Code | Meaning |
|------|---------|
| 0 | All decisions executed (skipped stale groups included) |
| 5 | A validation, push or forge failure in at least one group |

## Acceptance criteria

- [ ] `publish` with an empty or missing plan performs only non-regenerate decisions (close, refresh, label).
- [ ] An unusable plan or bundle degrades to "no carriers" and exits 5; malformed plan entries are dropped individually.
- [ ] A group `started` but missing from `groups` gets failure memory, and the next run doesn't re-run the agent.
- [ ] Plan entries for groups publish didn't observe are ignored.
- [ ] A carrier changing a case variant of the lock path, or reporting `printed`, is rejected.
- [ ] Every outgoing blob, title, body and comment is scanned for credentials; a scan error fails closed.
- [ ] A group untracked for `github.stale_after_hours` makes publish exit 1 (I9).
