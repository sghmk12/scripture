# ADR-0013: Change sets that stack onto open PRs; reviewer-agnostic reconcile

**Status:** Accepted · 2026-10-12 · Supersedes [ADR-0011](0011-regenerate-only-bot-branches.md)

## Context

v0.1 grouped pending work by top-level system and rebuilt a group's PR branch from the
base whenever its spec moved (ADR-0011). It also held any branch a human had
committed to. Two things made that a poor fit:

- **Who reviews is not Scripture's business.** Implementation PRs are often reviewed,
  fixed up and merged by agents, with people involved only for sensitive changes.
  Treating "human commits" specially (holding the PR) and talking about "human review"
  baked in a workflow Scripture shouldn't assume. What the user needs from Scripture
  is the **merge status of each set of doc updates**.
- **Regeneration wastes work.** A follow-up spec edit to docs whose PR hasn't merged
  yet cost a full agent run, discarded review comments and any reviewer fix-ups, and
  force-pushed a branch people may have been looking at. The natural behaviour is to
  **stack** the follow-up onto the existing PR and merge the bigger set in one go.

## Decision

1. **Change sets** replace folder groups by default (`sync.group_by = "update"`). A
   spec update is a first-parent commit on the base touching the spec. Pending docs
   changed by the same update belong to one set, and so do the docs an open PR already
   covers (sync model §8.1). Updates that touch no pending doc start a new set (and
   PR); an update that touches docs from two open sets combines them into the older PR,
   and the newer PR is closed with a pointer. `system` and `single` remain available.
2. **Stacking.** When new changes join an open set, implement merges the base into the
   PR branch, gives the agent only what the branch doesn't implement yet (pending
   against the branch's own lock), and publish pushes the result as a fast-forward.
   Failure memory for a stack keeps the branch's content.
3. **Reviewer-agnostic.** Commits anyone else pushes are kept and stacked on. Scripture
   holds only when it can't stack: the branch changes spec or protected files, or
   merging the base conflicts outside `scripture.lock`. Rebuilding from the base is an
   explicit request (`scripture:regenerate`), with others' commits archived first.
4. **Status.** `scripture sets` shows every set's documents, spec updates, PR and merge
   state; PR bodies list the set's spec updates.

ADR-0011 rejected an incremental design for three reasons. This one avoids each:

| ADR-0011 blocker | Here |
|---|---|
| Lock entries outside the group read as removals | The delta is computed against the merged lock but filtered to the set's ids, so other entries are never treated as changes |
| The delta was computed before the merge | The worktree merges the branch into the base first, then loads spec and lock from the result |
| Two divergent merge algorithms; merge-driver sides flip under rebase | One function computes `M`, the branch with the base merged in (`merge-tree --write-tree` plus a single lock rule: the base's lock with the branch's own entry changes applied). Implement builds on `M`; publish recomputes `M` itself and validates the carrier relative to it (the lock predicate against `L_M`, others' changes must survive). No rebase, no merge driver |

## Consequences

- Follow-up edits cost an agent run proportional to the delta, and PR history,
  review threads and reviewers' commits survive.
- Publish's tree validation covers the whole set against the base, so reviewers'
  commits that change spec or protected files make a set unstackable (held, with an
  explanation) rather than silently accepted.
- Branch names are set keys (`scripture/sync/<12 hex>`), less readable than folder
  names; PR titles name the set's first document instead.
- Set membership depends on the base's history (which update changed which docs), so
  both phases recompute it from `B`; history beyond 2,000 spec updates is not read.
- Absorbing an open set re-implements its changes in the surviving PR rather than
  merging the two branches, and the absorbed PR closes only once the survivor
  implements them.
- Sibling sets that each add lock entries conflict in `scripture.lock` once one
  merges; Scripture resolves that by merging the base in (no agent run).
- A failed stack never changes the PR's content; it is recorded as failure memory.

## Alternatives considered

- **Keep folder groups, stack within them.** Simpler, but couples unrelated changes
  that happen to share a folder, and splits related changes across folders.
- **One stack for everything.** At most one implementation PR at a time; simple, but
  every unrelated edit waits for the slowest review.
- **GitHub stacked PRs (a new PR based on the previous PR's branch).** Merging still
  takes one action per PR, and reviewers see partial states; the request was one
  merge for the whole set.
