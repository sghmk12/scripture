---
kind: class
implements: [sync-model]
uses: [core/git, core/lockfile, core/status, cli/forge, cli/sanitizer, cli/decision, cli/change-sets]
code: [crates/scripture-cli/src/reconcile/publish.rs, crates/scripture-cli/src/reconcile/plan_file.rs]
---

# Publisher

The only component that holds write credentials in CI. It **re-derives** every action
from its own observations and treats the implement phase's output as untrusted
([sync model §8.5–8.7](../sync-model.md),
[ADR-0010](../../docs/plan/decisions/0010-two-phase-reconcile.md)).

## Responsibilities

- Load `plan.json` leniently (size-capped; malformed entries dropped) and import
  `bundle.git` after fetching its prerequisites:
  - `transfer.fsckObjects=true`;
  - only `refs/scripture/carrier/*` refs are accepted;
  - the size is capped.
- Observe the base branch, the `sync/*` branches and PR state itself, compute the
  [change sets](./change-sets.md) itself, and re-run the [decision](./decision.md) for
  each set.
- For `Stack` and `Regenerate` decisions:
  - require a plan entry whose `base_sha` is on the observed base's first-parent
    chain, with an unchanged desired state, and whose `stacked_on` is the tip it
    observed (for a stack) or absent (for a regeneration);
  - validate the carrier tree against the base, and for a stack against `M`, which it
    computes itself with the same function implement uses: sizes, `no_changes` and
    the lock predicate relative to `M`, and no revert of others' changes on the branch
    (sync model §8.6). A failed stack is never validated or used: failure memory keeps
    the tip's tree;
  - build the commit itself with `git commit-tree` (canonical message, marker and bot
    identity): on the base for a regeneration; on the observed tip, merging the base,
    for a stack;
  - push with a lease on the tip it observed (a fast-forward for a stack), archiving
    others' commits first when a regeneration rewrites them.
- For `MergeBase`, commit `M` on top of the tip and push it (lock-only conflicts, no
  agent). Close absorbed sets only after their survivor implements them this run.
- Execute every other decision (open, refresh, close, absorb, label, comment, delete)
  from its own templates. PR bodies list the set's spec updates; report text appears
  only inside sanitised fences.
- Scan every outgoing title, body and comment, and every blob it pushes, for the
  values of the credentials it holds.

## Interface

```rust
pub struct PlanFile { pub schema: String, pub base_sha: Option<String>, pub started: Vec<Started>,
                      pub deferred: Vec<Deferred>, pub groups: Vec<PlanGroup> }
pub struct PlanGroup { pub group: String, pub base_sha: String, pub carrier: String,
                       pub stacked_on: Option<String>, pub report: serde_json::Value }
pub fn validate_carrier(git: &Git, base_at: &BaseState, cfg: &Config, set: &str, carrier_tree: &str,
                        outcome: Outcome, stacked_on: Option<&str>) -> Result<(), String>;
pub fn publish(ctx: &Ctx, git: &Git, forge: &dyn Forge, input: &Input, remote: &str, base: &str,
               retry: &BTreeSet<String>, dry_run: bool) -> anyhow::Result<u8>;
```

## Acceptance criteria

- [ ] Malicious-plan tests: a fake base, a foreign lease, an extra branch, arbitrary labels and comments, a forged marker, or a body containing a credential are all ignored or rejected.
- [ ] Malicious-bundle tests: spec edits, lock tampering (including non-canonical bytes and foreign code hints), protected paths, symlinks or gitlinks, `.git` path components, and oversized bundles are rejected.
