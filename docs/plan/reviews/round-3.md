# Plan review: round 3

A focused staff-level review of the redesigned reconcile and publish model (revision 3)
returned **NEEDS WORK**, with one blocker and six majors. It confirmed that the C-N1
architecture holds. Against a fully hostile implement job, publish no longer lets it
choose branches, leases, closes, deletes, comments, commit metadata, or whether human
work gets overwritten.

Every finding below was resolved in the contracts and the code. Where noted, a
regression test covers it.

| # | Finding | Resolution | Test |
|---|---------|------------|------|
| 1 (blocker) | A failed or timed-out implement job skipped publish, so no failure memory was recorded and agents re-ran every time | Implement exits 0 whenever it wrote a plan, and rewrites `plan.json` after every group. The template's publish job runs `if: !cancelled() && needs.implement.result != 'skipped'`. Artefact upload runs `if: always()`. Publish gets a 30-minute timeout | `implement_then_publish_through_a_bundle` |
| 2 | Deterministic publish-side rejections left no memory, so the agent was paid again every run | An **invalid** carrier is recorded: an empty commit on the base, with marker `outcome: "rejected"`, plus a `scripture:failed` PR. It isn't retried until `D_g` changes or `--retry`. **Stale** plans are skipped and are safe to retry | `publish_rejects_a_carrier_that_edits_the_spec` (asserts no new writes on the next run) |
| 3 | `--retry` never reached publish | `scripture publish --retry`. The Action passes the dispatch input to both jobs. It never travels through the plan | — |
| 4 | Held removals weren't covered by Hold | Hold applies to any id in `M.desired` with a transient non-actionable reason (blocked, load-frozen, held) | `blocked_ids_hold` (decision table) |
| 5 | The large-change guard counted work that needed no agent, and aborted the run | It now applies after `decide`, counts only groups about to regenerate, defers the excess with guidance, and still executes every non-agent decision | — |
| 6 | The implement job's agent can poison the Actions cache via the runner token | Documented honestly as residual risk **T16**, with guidance (don't restore caches in other privileged workflows on `main`). Publish never uses the cache. M4b runs the agent as an unprivileged user without sudo | — |
| 7 | Case-variant paths (`.Claude/`, `claude.md`, `Scripture/`) aliased protected and spec paths on case-insensitive file systems | Protected globs and the spec prefix match case-insensitively in the guard and the validator. Carriers with paths that collide on case-insensitive file systems are rejected | `restores_every_kind_of_tampering` (`.Claude/settings.json`) |
| 8 | Validator resource limits; base pinning; carrier provenance | Streaming `diff-tree`, aborted past 5,000 paths. Path length and depth caps. Uncompressed size via `cat-file --batch-check`. `base_sha` must be on `B`'s first-parent chain with no protected or config file changed in between. Configuration is read from the observed `B`. The carrier must be the tip of the imported bundle ref | — |
| 9 | Lock predicate soundness and completeness; `D_g` vs `cosmetic = "implement"` | The predicate ranges only over actionable and auto-locked changes; everything else is byte-identical. Rename hints use `L0[from]`. Byte-identical locks are accepted. Outcome consistency is enforced. `D_g` is defined over actionable, non-blocked changes | — |
| 10 | Symlinked entity paths and other id-hiding errors could still produce removals | Symlinked entity paths count as present. Every load-level error except duplicate-id holds removals | `hidden_ids_hold_removals` |
| 11 | Marker provenance and small I4/I6 gaps | Publish computes `regenerations` and `attempted_at` itself. The tip marker is read only from a bot commit in `B..br` with a matching group. `Forge::delete_branch` was removed (lease-protected pushes only). Close writes `closed_by` in the same PATCH that closes. Refresh never rewrites the body. The hand-back label is consumed before the push. Every `<!-- scripture:` prefix in agent text is neutralised. Report entities are filtered to the group. Oversized markers are refused | `round_trips_and_only_the_last_body_marker_counts`, `reconcile_opens_one_pr_per_group_and_is_idempotent` |

The reviewer judged the design ready to implement once 1–5 were patched. 6–7 were
needed before the first CI release, and the rest could be folded into M4. All are now
in place, except the M4b isolation work for 6.
