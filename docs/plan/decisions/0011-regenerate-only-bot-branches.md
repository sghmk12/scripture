# ADR-0011: v0.1 regenerates bot branches instead of updating them

**Status:** Superseded by [ADR-0013](0013-change-sets-and-stacking.md) · 2026-10-08

## Context

The first draft updated open implementation PRs incrementally: merge the base in,
compute the branch's remaining delta against its own lock, run the agent on that
delta, and resolve lock conflicts mechanically. Review found three blockers in it:

- lock entries outside the group read as removals;
- the delta was computed before the merge;
- two divergent merge algorithms existed, and merge driver sides flip under rebase.

Every fix added state.

## Decision

In v0.1, a group's bot branch is always **`base + one Scripture transaction`**. When
the group's desired state differs from the PR's marker, or the branch conflicts with
the base, and the branch has no human commits, Scripture **regenerates** it. It builds
a fresh worktree from the base, runs the agent on all of the group's pending changes,
and force-pushes with a lease. Human commits are archived first when a human hands
the branch back (`scripture:regenerate`). Regeneration because of conflicts is capped
by `max_regenerations`.

Also deferred: similarity-based rename pairing (exact renames and pinned-id moves
remain), and the lock merge driver. The canonical layout separates groups by blank
lines, so lock conflicts between groups can't happen except when a group appears or
disappears.

## Consequences

- Simple to validate. The publisher checks one shape of commit.
- Extra agent time on repeated spec edits, and reviewers lose incremental history on
  bot branches (comments link old runs).
- v0.2 can add incremental updates on top of the same validator.
