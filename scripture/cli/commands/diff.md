---
kind: command
uses: [core/differ, core/status]
code: [crates/scripture-cli/src/commands/diff.rs]
---

# diff

Shows the semantic and textual diff of pending changes.

## Usage

```
scripture diff [<id>...] [--format text|json] [--stat]
```

## Behavior

1. Compute pending changes, restricted to the given ids if any (an id that isn't
   pending is noted and skipped).
2. For each change: a header (`modified billing/invoice (class)`), semantic summary
   lines (sections, relations, frontmatter), then the coloured unified diff.
3. `--stat` prints only headers and summaries.

## Acceptance criteria

- [ ] Output for a removed entity shows its last locked content as deletions.
