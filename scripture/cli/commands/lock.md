---
kind: command
implements: [sync-model]
uses: [core/lockfile, core/status]
code: [crates/scripture-cli/src/commands/lock.rs]
---

# lock

Records entities as implemented at their current spec content. (To check lock state, use `scripture status --check`.)

## Usage

```
scripture lock <id>... | --all
```

## Behavior

- **Record:** for each selected pending change (the given ids, or every actionable
  and cosmetic change with `--all`):
  - `added`, `modified` and `renamed` set the entry to the current digest and path,
    keeping existing code hints;
  - `renamed` also removes `from`;
  - `removed` deletes the entry.

  Frozen entities (drafts, load errors, duplicates) and blocked changes are refused,
  with a reason. Writes the canonical lock and prints what changed.

## Acceptance criteria

- [ ] `lock --all` followed by `status` shows nothing pending.
- [ ] `lock <id>` for an in-sync id is a no-op that exits 0.
