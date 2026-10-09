---
kind: command
uses: [core/change-plan, cli/agent/print-runner]
code: [crates/scripture-cli/src/commands/plan.rs]
---

# plan

Renders the exact prompt `apply` would send, without running an agent.

## Usage

```
scripture plan [<id>...] [--out <file>] [--rules]
```

## Behavior

1. Same selection as [apply](./apply.md) step 1.
2. Build the change plan and print the prompt (or write it to `--out`). `--rules` also
   prints the rules block first.
3. The report file path in the prompt is shown as `<report-file>`.

## Acceptance criteria

- [ ] `plan` output equals the `prompt.md` written by `apply` for the same state (modulo the report path).
