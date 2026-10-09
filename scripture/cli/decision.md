---
kind: utility
implements: [sync-model]
uses: [core/status, core/git, cli/forge]
code: [crates/scripture-cli/src/reconcile/decide.rs, crates/scripture-cli/src/reconcile/observe.rs, crates/scripture-cli/src/reconcile/marker.rs]
---

# Decision

The deterministic per-group reconcile decision ([sync model §8.2–8.3](../sync-model.md)).
The implement and publish phases both run it, each on observations it gathered itself.

## Functions

```rust
pub struct Observation { pub group: String, pub desired: BTreeMap<String, Option<String>>, pub blocked: BTreeSet<String>,
                         pub branch_tip: Option<String>, pub ahead: bool, pub human: bool,
                         pub open_pr: Option<PullRequest>, pub closed: Vec<PullRequest>,   // merged flag + head SHA
                         pub marker: Option<Marker>, pub conflicts: bool, pub retry: bool }
pub enum Decision { Nothing(String), Hold(String), Refresh, Close, DeleteBranch, OpenPr, Regenerate { cause: Cause, archive: bool } }
pub fn decide(o: &Observation, max_regenerations: u32) -> Decision;
pub fn observe(git: &Git, forge: &dyn Forge, base: &BaseState, remote: &str, group: &str,
               bot_email: &str, retry: bool) -> anyhow::Result<(Observation, Option<String>)>;
pub fn from_body(body: &str) -> Option<Marker>;        // last marker only; strict; ≤ 16 KB
pub fn from_message(msg: &str) -> Option<Marker>;      // the Scripture-State trailer
```

## Acceptance criteria

- [ ] A table-driven test covers every branch of the sync model §8.3 pseudocode.
- [ ] The same observation always yields the same decision.
- [ ] Hold is never decided without an open PR (exhaustive test over observation flags).
- [ ] A branch whose tip is a merged PR's head is consumed: deleted when nothing is
      pending, regenerated (without archiving) otherwise.
- [ ] Without a PR, unmerged human commits are archived, then the group regenerates.
- [ ] Markers of other groups are ignored, including in rejection memory.
