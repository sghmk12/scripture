---
kind: command
implements: [spec-format]
uses: [core/validator, core/graph, core/lockfile, core/git]
code: [crates/scripture-cli/src/commands/check.rs]
---

# check

Validates the workspace and reports [diagnostics](../../core/diagnostic.md).

## Usage

```
scripture check [--format text|json|github] [--strict] [--no-code-globs] [--base <rev>]
```

## Behavior

1. Load the workspace, build the graph, and load the lock (a parse failure becomes
   S020).
2. Validate. Unless `--no-code-globs`, use a code-glob probe that honours
   `.gitignore`. Inside git, also run the S026 digest-mismatch check.
3. `--base <rev>`: compare execution-affecting config (`agent.*`, `verify.*`,
   `code_root`) with `<rev>`'s and warn with S028 on any change.
4. Print the diagnostics and a summary. `--strict` turns warnings into failures.

## Exit codes

| Code | Meaning |
|------|---------|
| 0 | No errors (and no warnings with `--strict`) |
| 1 | Problems found |
| 2 | Configuration could not be loaded |

## Acceptance criteria

- [ ] GitHub output encodes `%`, `\r` and `\n` in messages, and `:` and `,` in properties.
