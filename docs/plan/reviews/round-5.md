# Plan review: round 5 (change sets and stacking)

The redesign in [ADR-0013](../decisions/0013-change-sets-and-stacking.md) (change sets
that stack onto open PRs, and a reconcile that doesn't care who reviews) had an
adversarial staff-level review of its implementation. The reviewer reproduced each
main finding against the fake forge before reporting it. The result was **2 blockers,
5 majors and 10 minors**: the safety design held, but stacked failures and stacked
validation were measured against the wrong baseline.

Every finding below was resolved in the contract ([sync model](../../../scripture/sync-model.md)
§2, §8.1–8.6) and the code. Where noted, a regression test covers it.

| # | Severity | Finding | Resolution | Test |
|---|----------|---------|------------|------|
| 1 | Blocker | A failed stack (agent, staging, credential, merge error) published the base's tree, reverting the whole PR, and its marker then said "up to date" | A stacked `agent_failed` report is never validated or used: failure memory keeps the tip's tree (`-p <tip>`), for implement errors and publish rejections alike | `a_failed_stack_keeps_the_prs_content` |
| 2 | Blocker | A hostile stacked carrier could revert the branch to the base: validation compared it with the base, and a path equal to the base's content counted as "arrived with the merge" | Publish computes `M` (the branch with the base merged in) itself and validates the attempt relative to it. A carrier that reverts a path someone else changed on the branch is rejected | `a_stacked_carrier_that_reverts_others_work_is_rejected` |
| 3 | Major | The lock predicate used the base's lock, so legitimate stacks (agent failures, skips, moved hint files, reverted marker ids, non-canonical merges, `no_changes`) were rejected and remembered as rejections | For a stack the predicate uses `L_M` and the set's changes pending against it. `M`'s lock is always the canonical result of the single lock rule | `stacking_works_across_the_two_jobs`, `spec_changes_stack_onto_the_open_pr_and_keep_reviewer_commits` |
| 4 | Major | Absorption ran unconditionally: a held, deferred or failed survivor still closed the absorbed PR and deleted its branch | Absorbed sets are executed last, and only once the survivor implements the whole component in this run (or its up-to-date marker covers it). The close comment says others' commits are archived | `an_absorbed_pr_waits_until_the_survivor_implements_it` |
| 5 | Major | Sibling sets that add lock entries conflict in `scripture.lock` once one merges; up-to-date PRs then regenerated or sat unmergeable | New decision **MergeBase**: an up-to-date PR whose only conflict with the base is in the lock gets `M` committed on top (no agent) | `lock_only_conflicts_are_resolved_without_an_agent` |
| 6 | Major | Rejection memory was lost when a set's key had been inherited from an open PR | Reviewer-rejected sets keep their key: without an open set, the most recently rejected set in a component lends its key, and its pending ids are linked | `rejection_memory_survives_a_set_that_grew_by_stacking`, `a_rejected_set_keeps_its_key` |
| 7 | Major | The large-change guard and the diff-size cap counted the whole set for a stack | The guard counts a stack's delta; the size cap measures the diff from `M` | — |
| 8 | Minor | Stacked tips as bundle prerequisites made one missing branch drop every carrier | Only the bases are prerequisites; stacked commits travel in the bundle | `stacking_works_across_the_two_jobs` |
| 9 | Minor | Implement and publish could disagree on a set's membership | Plan entries record `desired`; publish requires its own `D_s` to match | — |
| 10 | Minor | Windows walked back to file creation when the locked content entered through a merge commit, or digests differed only by CRLF | The walk stops before an update that produced the locked content, and compares normalised digests | `an_update_that_produced_the_locked_content_is_not_in_the_window` |
| 11 | Minor | Renamed or moved docs fell out of their set | Windows follow renames backwards (`git log -M`) | `renames_are_followed_back_to_the_update_that_created_the_doc` |
| 12 | Minor | Formatting sweeps and cosmetic changes bridged unrelated sets | Updates that only reformat a doc don't link it; cosmetic changes attach to one set and never bridge | `formatting_only_updates_dont_link_sets` |
| 13 | Minor | PR-body markers (editable by anyone with write access) could add ids to a set and absorb or close other PRs | Set membership and the decision's marker come from the newest Scripture commit's trailer in `B..br`; the body is used only when the branch has none | — |
| 14 | Minor | Others' edits to `scripture.lock` counted as stackable | Others' commits that change spec files, the lock or protected paths make a set unstackable (for merges, only what differs from the clean merge) | `a_branch_that_edits_the_spec_is_held_not_stacked` |
| 15 | Minor | Stacked failure-memory commits keep the branch's older spec, contradicting I1 | I1 amended for failure-memory and rejection commits on stacked branches | — |
| 16 | Minor | `publish` and `sets` accepted shallow clones and old git, but keys depend on full history | Both refuse them, like `reconcile` | `shallow_clones_are_refused` |
| 17 | Minor | `scripture sets` used unhardened git and leaked a temp directory per call (now polled by the desktop app) | Hardened git; the temp directory is removed. Reconcile and publish clean up theirs too | `sets_shows_merge_status` |

The reviewer also listed missing tests; the ones above cover failed and hostile stacks,
lock-only conflicts, gated absorption, two-phase stacking, rejection after stacking,
and the window rules. The exhaustive decision test now also varies absorption, the
rebuild label and lock-only conflicts.
