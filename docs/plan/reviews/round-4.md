# Plan review: round 4 (sign-off) and implementation review

Two reviews ran against the implemented v0.1 code:

- A final staff-level **sign-off review of the plan** returned **NEEDS WORK**. It found
  no blockers and no flaw in the safety design, but four liveness holes: ordinary use
  could make Scripture quietly stop opening PRs.
- A **trust-boundary code review** of the CLI paths that handle untrusted agent
  output found one high and thirteen medium or low issues, each traced through the
  code.

Every finding below was resolved in the contracts and the code. Where noted, a
regression test covers it.

## Sign-off review (plan)

| # | Finding | Resolution | Test |
|---|---------|------------|------|
| P1 | A squash- or rebase-merged bot branch with a reviewer's commit (or a human-touched PR closed unmerged) left its group on `Hold` forever with no PR to carry the label | A branch whose tip is a merged PR's head is **consumed**: deleted when nothing is pending, regenerated otherwise. Without an open PR, unmerged human commits are archived (§8.4), then the group regenerates. Hold is decided only with an open PR | `a_merged_branch_is_consumed_even_with_human_commits`, `human_work_without_a_pr_is_archived_then_regenerated`, `hold_always_has_a_pr_to_carry_it`, `a_squash_merged_branch_with_human_commits_does_not_block_the_group` |
| P2 | The bot identity wasn't pinned across the two jobs; a missing per-job input made implement treat the App's commits as human and silently stop producing carriers | The identity is configuration at the base (`github.bot_login`, else `bot_name`/`bot_email`), read by both phases. An unresolvable login is exit 2. The per-job `bot-login` input is gone. If publish decides `Regenerate` at the same base implement saw, without an entry, it warns | `bot_login_is_resolved_strictly_from_the_base_config` |
| P3 | A group that died mid-run (timeout, OOM, an internal error) left no failure memory, so it was retried and paid for every run, starving later groups | Implement records `started` in `plan.json` **before** the agent runs. Each group has an error boundary: an internal error becomes an `agent_failed` entry and the loop continues. `--deadline` bounds every agent invocation and verification command. Publish turns `started` without an entry into failure memory | `a_group_that_died_mid_run_gets_failure_memory_not_a_rerun` |
| P4 | No liveness invariant: groups could stay unimplemented indefinitely with exit 0, and the large-change guard advised `lock --all`, which records unimplemented specs as implemented | New invariant **I9**: after publish, each group with pending work is in a tracked state (open PR, held PR, failure or rejection memory); one untracked for `github.stale_after_hours` (24) fails publish with an annotation. Deferrals are recorded in the plan. `lock --all` is suggested only while the lock is empty, and `allow-large` is a dispatch input | `pending_work_that_stays_untracked_fails_publish` |
| N1 | Publish acted on plan-supplied group names; a crafted name could collide with another group's branch suffix | Publish acts only on groups it observed itself (pending at `B` or with a `sync/*` branch); markers of other groups are ignored everywhere, including rejection memory | `hostile_plans_are_rejected_without_blocking_other_groups`, `markers_of_other_groups_are_not_rejection_memory` |
| N2 | `action.yml` installed Claude Code without `--ignore-scripts`, contrary to T13 | `npm install -g --ignore-scripts` | — |
| N3 | T16 (cache poisoning) was promised for M4b but absent from its scope and exit check | M4b's scope and exit check include it; v0.1.0 isn't tagged until it passes | — |
| N4 | `01-vision.md` G4 still promised a labelled-PR mode in v0.1 | G4 says v0.2, per ADR-0009 | — |

Two observations need the owner's confirmation rather than a fix: agents run only after
spec changes merge (ADR-0009's reading of "any submitted change"), and regenerate-only
bot branches cost a full agent run, and lose inline review history, on every spec edit
to an open group (ADR-0011). T10 (bot PRs run the repository's own workflows with
secrets) remains the largest real-world exposure; the CI guide's advice to gate those
workflows is the mitigation.

## Trust-boundary review (code)

| # | Severity | Finding | Resolution | Test |
|---|----------|---------|------------|------|
| C1 | High | The credential scan ran only in publish, only for its own token, over `git diff` text (binary files skipped, errors treated as clean); implement and `apply --pr` didn't scan at all | Both phases scan for every credential they hold (model credentials and forge tokens). Implement scans the report and the raw bytes of every carrier blob before writing the plan or bundle, and discards a leaking attempt as `agent_failed`. Publish scans raw blobs, the title, and every body and comment through a scanning forge wrapper. `apply --pr` scans before pushing. Scan errors fail closed | `a_credential_in_agent_output_is_never_exported`, `secrets_are_detected_in_raw_and_base64_forms` |
| C2 | Medium | `runner`, `run_id`, verification commands and violation paths from the untrusted report were rendered raw in PR bodies | Runner must be a known name, the run id must have the run-id shape, verification commands are shown only if configured at the base, and violations are fenced | `untrusted_report_fields_are_neutralised` |
| C3 | Medium | An outcome of `printed` produced an unparseable marker and endless regeneration | Publish rejects `printed`; `reconcile` refuses the print runner except with `--dry-run` | `hostile_plans_are_rejected_without_blocking_other_groups` |
| C4 | Medium | A case variant of the lock path bypassed the lock predicate | Only the exact lock path is exempt from the spec check | `hostile_plans_are_rejected_without_blocking_other_groups` |
| C5 | Medium | Restore failed open on non-UTF-8 file names and returned on the first error | Git internals are restored first; restore is best-effort and reports every error; paths are handled as OS paths, never lossily | `a_name_that_is_not_utf8_does_not_stop_the_restore`, `restore_is_best_effort_and_then_fails_closed` |
| C6 | Medium | Restore followed symlinked ancestor directories, `.git/config` and the hooks directory | Ancestors are made real directories without following links; nothing is read or removed through a symlinked ancestor; git internals are unlinked before being rewritten, and a replaced parent of one fails closed | `a_nested_spec_roots_parent_replaced_by_a_link_is_not_followed`, `a_spec_root_beyond_a_link_is_refused_at_snapshot`, `a_symlinked_git_config_or_hooks_dir_is_replaced_not_written_through` |
| C7 | Medium | Git ran unhardened after the agent (local commit, `apply --pr` push, worktree creation, `update-ref`, bundle creation) | Every git call after an agent runs is hardened; `apply` reads the commit identity before the agent runs; pushes use `--no-verify` | `apply_commit_creates_a_commit_with_trailers` |
| C8 | Medium | Local commits could stage protected paths and verification outputs | The change set is recorded after each agent invocation (never after verification), minus protected paths, and the staged tree is validated like a carrier before committing | `apply_commit_leaves_verification_outputs_unstaged`, `apply_commit_refuses_to_commit_a_symlink` |
| C9 | Medium | Merged code hints could exceed the publisher's cap of 100 and get honest carriers rejected | `record` sorts, deduplicates and truncates to 100 | `record_caps_merged_code_hints` |
| C10 | Low–medium | One bad artefact or one failing group aborted the whole phase | Plans load leniently (bad entries dropped), an unusable plan or bundle degrades to "no carriers", and implement has a per-group error boundary (P3) | `malformed_entries_are_dropped_not_fatal`, `hostile_plans_are_rejected_without_blocking_other_groups` |
| C11 | Low | Rename atomicity wasn't enforced by the lock predicate | Both entries untouched, or the new id recorded and `from` removed | — |
| C12 | Low | HEAD/refs restore was incomplete for detached snapshots | Every ref is snapshotted and restored (created ones deleted first); a detached snapshot is re-detached; a linked worktree's `.git` file, `commondir` and `info/exclude` are restored too | `a_detached_head_the_agent_attaches_and_commits_on_is_detached_again`, `refs_the_agent_creates_moves_or_deletes_are_restored`, `a_linked_worktrees_git_file_and_new_branch_are_restored` |
| C13 | Low | Step-summary cells could carry attacker-chosen Markdown and newlines | Every cell is escaped | `table_cells_are_inert` |
| C14 | Low | The process runner busy-looped after its pipes closed and buffered output without bound | It sleeps after the pipes close, reads in chunks with a 1 MiB line cap through a bounded channel, and kills and reaps reparented descendants on Linux. Verification output streams into the log and a 200-line tail instead of being buffered | `closed_pipes_do_not_make_the_wait_loop_spin`, `a_huge_line_is_capped_while_reading`, `a_flood_of_lines_arrives_complete_and_in_order`, `a_setsid_daemon_is_killed_and_reaped` (Linux only) |

Fixing these surfaced one more gap, now closed: a `.gitignore` entry written by the
agent could hide a planted `CLAUDE.md` from the protected-path listing, so literal
protected names are also checked on disk (`an_ignored_planted_claude_md_is_still_removed`).

Writing the regression tests also found a bug that neither review had: a second
publish in the same clone couldn't re-import a bundle, because the import refspec
wasn't forced. Incoming refs are Scripture's own staging area, so they are now
force-updated.
