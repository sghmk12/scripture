---
kind: class
implements: [sync-model]
uses: [core/git, core/lockfile, core/status, cli/forge, cli/sanitizer, cli/decision]
code: [crates/scripture-cli/src/reconcile/publish.rs, crates/scripture-cli/src/reconcile/plan_file.rs]
---

# Publisher

The only component that holds write credentials in CI. It **re-derives** every action
from its own observations and treats the implement phase's output as untrusted
([sync model §8.5–8.7](../sync-model.md),
[ADR-0010](../../docs/plan/decisions/0010-two-phase-reconcile.md)).

## Responsibilities

- Load `plan.json` (strict schema, size-capped) and import `bundle.git`:
  - `transfer.fsckObjects=true`;
  - only `refs/scripture/carrier/*` refs are accepted;
  - the size is capped.
- Observe the base branch, the `sync/*` branches and PR state itself. Re-run the
  [decision](./decision.md) for each group.
- For `Regenerate` decisions:
  - require a plan entry whose `base_sha` is an ancestor of the observed base, with an
    unchanged desired state;
  - validate the carrier tree (sync model §8.6);
  - build the commit itself with `git commit-tree` (canonical message, marker and bot
    identity);
  - push with a lease on the tip it observed, archiving human commits first when the
    regeneration is forced.
- Execute every other decision (open, refresh, close, label, comment, delete) from its
  own templates. Report text appears only inside sanitised fences.
- Scan every outgoing body, and the pushed diff, for the values of the credentials it
  holds.

## Interface

```rust
pub struct PlanFile { pub schema: String, pub groups: Vec<PlanGroup> }
pub struct PlanGroup { pub group: String, pub base_sha: String, pub carrier: String, pub report: RunReport }
pub fn validate_carrier(git: &Git, ws_at_base: &Workspace, lock_at_base: &Lockfile, changes: &[Change], base_sha: &str, carrier: &str, cfg: &Config) -> Result<(), ValidationError>;
pub fn publish(git: &Git, forge: &dyn Forge, plan: &PlanFile, opts: &PublishOptions) -> PublishReport;
```

## Acceptance criteria

- [ ] Malicious-plan tests: a fake base, a foreign lease, an extra branch, arbitrary labels and comments, a forged marker, or a body containing a credential are all ignored or rejected.
- [ ] Malicious-bundle tests: spec edits, lock tampering (including non-canonical bytes and foreign code hints), protected paths, symlinks or gitlinks, `.git` path components, and oversized bundles are rejected.
