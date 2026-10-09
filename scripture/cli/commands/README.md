---
kind: module
code: [crates/scripture-cli/src/commands/**]
---

# Commands

The command surface of `scripture`. Each command is its own entity in this folder.

| Command | Summary |
|---------|---------|
| `init` | Create a workspace (optionally the workflow templates) |
| `new` | Scaffold an entity from a kind template |
| `check` | Validate the workspace |
| `ls` / `show` / `graph` | Inspect entities and relationships |
| `status` | Pending changes against the lock; `--check [--since <rev>]` CI gate |
| `diff` | Semantic + textual diff of pending changes |
| `lock` | Record entities as implemented |
| `plan` | Render the agent prompt without running an agent |
| `apply` | Implement pending changes with an agent (local) |
| `reconcile` | Converge implementation PRs on the spec (CI implement phase, or all-in-one) |
| `publish` | Validate and publish a reconcile plan (CI publish phase) |
| `gui` | Launch the desktop app |

Conventions:

- Inspection commands accept `--format text|json`. `check` also accepts `github`.
- Entity arguments accept ids or spec paths.
- Writes follow invariant I8 ([sync model §2](../../sync-model.md)).
