---
kind: command
implements: [sync-model]
uses: [core/status, core/git]
code: [crates/scripture-cli/src/commands/status.rs]
---

# status

Shows pending changes between the spec and the lock ([sync model §3](../../sync-model.md)).

## Usage

```
scripture status [--format text|json] [--check]
```

## Behavior

1. Load the workspace and lock. Use [Git](../../core/git.md) as the blob source when
   inside a repository.
2. Print changes grouped by kind (`added`, `modified`, `renamed`, `removed`), marking
   cosmetic ones `(cosmetic, auto-lock)` and report-only removals `(report)`. Then a
   footer with counts of drafts and in-sync entities.
3. `--check`: exit 1 if any actionable change exists. Useful as a CI gate when a team
   requires spec and code to land together.

## Exit codes

| Code | Meaning |
|------|---------|
| 0 | Printed (or nothing pending with `--check`) |
| 1 | `--check` and actionable changes exist |

## Acceptance criteria

- [ ] JSON output schema `scripture.status/v1` lists `changes[]` with `id`, `kind`, `cosmetic`, `from?`, `path?`, `digest?`, `locked_digest?`.
