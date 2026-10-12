---
kind: utility
implements: [sync-model]
uses: [core/status, core/git, cli/forge]
code: [crates/scripture-cli/src/reconcile/decide.rs, crates/scripture-cli/src/reconcile/observe.rs, crates/scripture-cli/src/reconcile/marker.rs]
---

# Decision

The deterministic per-change-set reconcile decision
([sync model §8.2–8.3](../sync-model.md)). The implement and publish phases both run
it, each on observations it gathered itself. It doesn't care who reviews or merges a
PR: commits others push are kept, and new changes are stacked on top of them.

## Functions

```rust
pub struct Observation { pub group: String /* set key */, pub desired: BTreeMap<String, Option<String>>,
                         pub blocked: BTreeSet<String>, pub branch_tip: Option<String>, pub ahead: bool,
                         pub human: bool /* others' commits in B..tip */, pub open_pr: Option<PullRequest>,
                         pub closed: Vec<PullRequest>, pub marker: Option<Marker>, pub conflicts: bool,
                         pub lock_conflict: bool, pub retry: bool, pub unstackable: Option<String>,
                         pub absorbed_into: Option<(String, u64)> }
pub enum Decision { Nothing(String), Hold(String), Refresh, Close, DeleteBranch, OpenPr, MergeBase, Stack,
                    Absorbed { into: String, pr: u64 }, Regenerate { cause: Cause, archive: bool } }
pub fn decide(o: &Observation, max_regenerations: u32) -> Decision;
pub fn observe(git: &Git, forge: &dyn Forge, base: &BaseState, remote: &str, set: &str,
               bot_email: &str, retry: bool) -> anyhow::Result<(Observation, Option<String>)>;
pub fn stack_blocker(git: &Git, base: &BaseState, tip: &str, bot_email: &str) -> anyhow::Result<Option<String>>;
pub fn last_bot_marker(git: &Git, commits: &[CommitInfo], bot_email: &str, set: &str) -> Option<Marker>;
pub fn from_body(body: &str) -> Option<Marker>;        // last marker only; strict; ≤ 16 KB
pub fn from_message(msg: &str) -> Option<Marker>;      // the Scripture-State trailer
```

## Acceptance criteria

- [ ] A table-driven test covers every branch of the sync model §8.3 pseudocode.
- [ ] The same observation always yields the same decision.
- [ ] New changes in an open set are stacked, whoever committed to its branch.
- [ ] A set that can't be stacked is held when others' commits are on the branch, and rebuilt when it is bot-only.
- [ ] A set absorbed into another closes its PR.
- [ ] An up-to-date PR that conflicts with the base only in the lock gets MergeBase (no agent).
- [ ] Set membership and the decision's marker come from Scripture's own trailers, not PR bodies.
- [ ] Hold is never decided without an open PR (exhaustive test over observation flags).
- [ ] A branch whose tip is a merged PR's head is consumed: deleted when nothing is
      pending, regenerated (without archiving) otherwise.
- [ ] Without a PR, others' unmerged commits are archived, then the set regenerates.
- [ ] Markers of other sets are ignored, including in rejection memory.
