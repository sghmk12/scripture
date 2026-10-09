# ADR-0003: Committed lock of git blob digests; level-triggered reconciliation

**Status:** Accepted · 2026-10-08

## Context

Scripture must know which spec changes have already been implemented. CI events can be
missed, retried, batched (several merges before a run) or reordered. Implementation
PRs can be closed, edited or left open while the spec keeps changing. Engineers can
also implement changes by hand.

## Decision

- Track implementation state in a committed file, `scripture/scripture.lock`, mapping
  entity id → git blob digest of the spec content the code corresponds to (plus path
  and code hints).
- **Pending work is `pending(spec, lock)`**: a pure function of repository state, not of
  events.
- Implementation PRs update the lock alongside code, so merging a PR is what records
  the implementation.
- `reconcile` is level-triggered: on any trigger, it computes pending work per group
  and converges the group's single stable PR branch on it.
- Digests are git blob ids, so previous spec content is always retrievable from
  history (`git cat-file`) without storing copies.

## Consequences

- Idempotent by construction. Running reconcile twice, or after missed events, is
  safe.
- Manual implementation is first-class (`scripture lock <id>`).
- The lock is a merge hotspot. This is mitigated by canonical one-line-per-entity
  formatting, group-contiguous key ranges and a mechanical resolver
  ([sync model §8](../../../scripture/sync-model.md)).
- CI needs full history (`fetch-depth: 0`) to diff against old blobs. Without it,
  Scripture degrades gracefully to full-spec prompts.

## Alternatives considered

- **Edge-triggered (diff `before..after` of each push):** simple, but loses work on
  missed events, double-applies on retries, and can't model "implemented by hand" or
  "PR closed".
- **State in commit trailers only:** no lock file, but answering "what's pending"
  requires walking history, and there are no clear semantics for squash merges.
- **State outside the repo (a service):** violates the "no hosted service" non-goal.
- **Per-entity lock files:** no merge conflicts, but clutters the spec tree with
  hundreds of machine files.
