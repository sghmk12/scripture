# ADR-0012: Normative contracts live in the spec graph

**Status:** Accepted · 2026-10-08

## Context

The first draft kept the normative format and sync semantics in `docs/plan/04` and
`05`, which entities only linked to as files. Editing them changed no entity digest,
so the sync loop was blind to the most important documents. "Scripture is specified
in Scripture" was only half true.

## Decision

- The normative contracts are entities of a project kind, `contract` (implementable).
  They are [`scripture/spec-format.md`](../../../scripture/spec-format.md),
  [`scripture/sync-model.md`](../../../scripture/sync-model.md) and
  [`scripture/desktop/ux.md`](../../../scripture/desktop/ux.md).
- The components that realise them declare `implements:`, so a contract edit raises
  impact on exactly those components.
- `docs/plan` keeps rationale, alternatives and history only. Interface code blocks
  are removed from the plan documents, so nothing is stated twice.

## Consequences

- A change to a rule is a spec change, with a reviewed implementation PR, like any
  other.
- The `contract` kind demonstrates project-defined kinds.
