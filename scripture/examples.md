---
kind: module
code: [examples/**]
---

# Examples

`examples/`: small, realistic sample repositories with Scripture sidecars. The
integration tests, the guides and the nightly real-agent run all use them.

## Purpose

Show what good specs look like at the right granularity, and give the end-to-end tests
a known codebase whose expected changes are known.

## Members

- `examples/todo-service/`: a small Python service, with entities spanning a `system`,
  a `class`, an `interface` and its implementation, a `utility`, and `data`. Locked at
  baseline.
- `examples/todo-service/changes/*.patch`: pre-written spec diffs (add a field, change
  a method contract, deprecate a utility, remove an entity). The nightly agent run
  applies each one and checks verification.

## Acceptance criteria

- [ ] `scripture check --strict` passes in each example.
- [ ] `scripture status` is empty in each example at baseline.
