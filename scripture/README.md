---
kind: system
owners: ["@sghmk12"]
code: [Cargo.toml, crates/**]
---

# Scripture

Specification-first engineering: engineers maintain an object-oriented graph of
Markdown specs beside the code, and agents turn committed spec changes into reviewed
implementation pull requests.

## Purpose

Make the durable, reviewable artifact of software work the **specification**, not the
prompt. Code becomes a derived artifact that agents produce and your reviewers (people,
agents or both) review; Scripture tracks each change set's merge status. See the
[implementation plan](../docs/plan/README.md) for vision, workflows and rationale.

## Responsibilities

- Define and validate the spec format ([spec format](./spec-format.md)).
- Track which spec content the code implements, and compute pending changes
  ([sync model](./sync-model.md)).
- Prepare precise, bounded work for coding agents, run them under guardrails, verify
  the result, and publish it as pull requests.
- Render and navigate the spec graph on the desktop.

## Components

| Entity | Role |
|--------|------|
| [Core library](./core/README.md) | The spec model, shared by every binary |
| [CLI](./cli/README.md) | The `scripture` binary: inspection, sync, agents, forge |
| [Desktop app](./desktop/README.md) | The `scripture-desktop` native viewer |
| [GitHub Action](./action/README.md) | CI packaging of `reconcile`, `publish` and `check` |
| [Spec format](./spec-format.md) | Normative file format |
| [Sync model](./sync-model.md) | Normative sync semantics |
| [Examples](./examples.md) | Sample repositories used by tests and guides |

## Invariants

The invariants I1–I9 in [sync model §2](./sync-model.md) hold for the system as a whole.

## Acceptance criteria

- [ ] `scripture check` passes on this workspace.
- [ ] Every component entity links to the code that implements it via `code:`.
