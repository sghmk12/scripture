# 05 — Sync model (rationale)

> **The normative sync semantics live in the spec graph:
> [`scripture/sync-model.md`](../../scripture/sync-model.md)** (kind `contract`), which
> covers invariants I1–I9, pending computation, `apply`, reconcile, publish and failure
> modes. This page explains the shape of the design.

## The core idea

Scripture keeps a committed **lock** that maps entity id → git blob digest of the spec
content the code implements. Pending work is a pure function of repository state:

```
pending = f(spec at revision, lock at revision)
```

Everything else follows from this:

- **Implementation PRs carry their own bookkeeping.** An implementation PR changes code
  *and* the lock. Merging it is what records the implementation.
- **Reconcile is level-triggered.** Missed, duplicated or reordered CI events are
  harmless, because each run recomputes the difference
  ([ADR-0003](decisions/0003-lock-file-reconciliation.md)).
- **Manual implementation is first-class.** Write the code yourself, run `scripture
  lock <id>`, and commit.
- **Old spec content is always one `git cat-file` away**, because digests are blob ids.

## Why v0.1 regenerates bot branches instead of updating them

The first draft updated open implementation PRs incrementally, and the round-1 review
found three blockers in it: lock entries outside the group read as removals, deltas
were computed before the merge, and two lock-merge algorithms diverged. v0.1 first
answered that by regenerating a branch from the base on every spec change
([ADR-0011](decisions/0011-regenerate-only-bot-branches.md)), which cost agent time,
review history and anyone's commits on the branch.

The current design **stacks** instead ([ADR-0013](decisions/0013-change-sets-and-stacking.md)),
and avoids each blocker by construction. Pending work is split into **change sets**:
docs changed by the same spec update belong together, and later updates that overlap
an open set join it. A stack merges the base into the PR branch first, computes the
delta against the branch's own lock filtered to the set's ids, and uses a single lock
rule for the merge. Publish never merges: it validates the resulting tree against the
base exactly as it would a regeneration, and records the merge only as commit
parents. Scripture also stops caring who reviews: commits others push are kept and
stacked on, and `scripture sets` reports each set's merge status.

## Why reconcile runs in two phases

An agent that can run code can reach every credential in its job: the checkout's
persisted git credential, `/proc/*/environ`, runner memory. So the job that runs the
agent holds **only** the model key and a read-only token. A second job, with the write
token, runs no agent and no repository code. It treats the first job's output (a git
bundle + an action plan) as untrusted, and re-verifies every invariant on the actual
commits before pushing ([ADR-0010](decisions/0010-two-phase-reconcile.md)).

## Why "frozen" exists

Treating a lock entry as removed whenever its entity failed to load would let a YAML
typo, a stray `index.md` beside a `README.md`, or a non-UTF-8 save produce a PR that
deletes working code. An entry is removed only when nothing on disk could still be
that entity. Anything uncertain is frozen and reported.

## Why the agent sees diffs, not documents

The prompt contains the semantic + unified diff and the full current text of each
changed entity, plus **paths** of related and impacted entities. The agent runs in the
repository and reads what it needs. This keeps prompts small (typically < 20 KB),
diff-shaped and reviewable. The prompt is literally the spec change.

## Deferred to v0.2+

- Incremental (merge-based) updates of bot branches.
- Similarity-based rename pairing. v0.1 pairs exact renames and pinned-id moves.
- A git merge driver for the lock. The canonical group-separated layout makes lock
  conflicts between groups impossible except when a group is created or removed.
- Recording resolved relation targets in the lock to detect rebinding. v0.1 warns
  instead (S023).
