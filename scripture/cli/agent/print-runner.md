---
kind: class
implements: [agent, prompt]
code: [crates/scripture-cli/src/agent/print.rs]
---

# Print runner

The null agent: emits the prompt and changes nothing
([06 §2](../../../docs/plan/06-agent-integration.md)).

## Responsibilities

- Emit the rules and prompt without running anything.

## Behavior

- Writes the rules and prompt to stdout, or to the file given by the caller.
- Returns `success = true` with `summary = "printed plan; no changes made"`.
- `apply` recognises this runner by name and **does not update the lock**.

## Acceptance criteria

- [ ] `apply --runner print` leaves `git status` unchanged.
