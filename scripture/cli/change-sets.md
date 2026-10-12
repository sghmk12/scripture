---
kind: utility
implements: [sync-model]
uses: [core/status, core/git, core/config]
code: [crates/scripture-cli/src/reconcile/sets.rs, crates/scripture-cli/src/reconcile/stack.rs]
---

# Change sets

Splits pending changes into **change sets**: the units that are implemented, reviewed
and merged together as one PR ([sync model §8.1](../sync-model.md),
[ADR-0013](../../docs/plan/decisions/0013-change-sets-and-stacking.md)).

## Responsibilities

- Read the base's first-parent history of spec updates (at most 2,000 commits) with the
  paths each one changed.
- Compute each pending change's window: the updates that changed its file (following
  renames) since the spec last matched the lock, comparing normalised digests and
  stopping before an update that produced the locked content, or after the one whose
  parent held it or that created the file. Contents come from one batched lookup.
- Union changes whose windows share an update that changed both for real (not
  formatting only), the ids each open set's newest bot trailer covers, and the pending
  ids of each reviewer-rejected set. Cosmetic changes attach to one set and never
  bridge two. Each connected component is a change set.
- Key each set: the surviving open set's key (lowest PR number), else the most
  recently rejected set's key, else the 12-hex short SHA of its oldest update. Other
  open sets in the component are reported as absorbed.
- Support `group_by = "system"` (one set per top-level system) and `"single"`.
- Report each set's spec updates (oldest first) with the documents each one touched.
- Compute `M` for stacking (`stack.rs`): the base merged into a set's branch, with the
  lock rule "base lock + the branch's own entry changes"; and the paths others'
  commits changed on a branch.

## Interface

```rust
pub struct Update { pub sha: String, pub subject: String, pub ids: BTreeSet<String> }
pub struct OpenSet { pub key: String, pub pr: u64, pub ids: BTreeSet<String> }
pub struct ChangeSet { pub key: String, pub ids: BTreeSet<String>, pub updates: Vec<Update>,
                       pub open: Option<OpenSet>, pub absorbed: Vec<OpenSet> }
pub fn compute(git: &Git, base_sha: &str, spec_prefix: &str, mode: GroupBy,
               changes: &[Change], open: &[OpenSet], rejected: &[OpenSet]) -> anyhow::Result<Vec<ChangeSet>>;
```

## Acceptance criteria

- [ ] Docs changed by the same update are one set; an unrelated update is another.
- [ ] An update touching a doc pending in an open set joins that set.
- [ ] An update touching docs of two open sets combines them; the lower PR number survives.
- [ ] A window starts where the spec last matched the lock, so docs implemented together
      and later edited separately are separate sets.
- [ ] Keys are stable across runs while a set's membership doesn't change.
- [ ] Renamed docs keep their link to the update that created them.
- [ ] A formatting sweep across docs doesn't merge their sets.
- [ ] A rejected set keeps its key.
