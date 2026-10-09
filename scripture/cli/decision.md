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
pub struct Observation { pub group: String, pub base: String, pub changes: Vec<Change>, pub desired: Desired, pub blocked_ids: BTreeSet<EntityId>,
                         pub branch_tip: Option<String>, pub branch_commits: Vec<CommitInfo>, pub mechanical: BTreeSet<String>,
                         pub open_pr: Option<PullRequest>, pub closed_prs: Vec<PullRequest>, pub retry: bool }
pub enum Decision { Nothing, Hold { reason: String }, Refresh, Close, DeleteBranch, OpenPr, Regenerate { cause: Cause, archive: Option<String> } }
pub fn decide(o: &Observation, cfg: &GithubConfig, bot_email: &str) -> Decision;
pub fn parse_marker(text: &str) -> Option<Marker>;     // last marker only; strict; ≤ 16 KB
pub fn render_marker(m: &Marker) -> String;
```

## Acceptance criteria

- [ ] A table-driven test covers every branch of the sync model §8.3 pseudocode.
- [ ] The same observation always yields the same decision.
