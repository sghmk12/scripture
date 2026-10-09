---
kind: class
implements: [sync-model, cli/agent/prompt]
uses: [status, differ, graph, config]
code: [crates/scripture-core/src/plan.rs]
---

# Change plan

The complete, deterministic work package for one agent invocation, and its rendering
into the prompt and rules texts defined in
[06 §3](../../docs/plan/06-agent-integration.md#3-prompt-contract).

## Responsibilities

- Assemble the deterministic work package for one agent invocation.
- Render the prompt, rules and fix prompt.
- Split oversized plans into batches under `agent.max_prompt_bytes`.

## Interface

```rust
pub struct PlannedChange {
    pub change: Change,
    pub kind_name: String,                 // entity kind (or last known kind for removals)
    pub title: String,
    pub diff: EntityDiff,
    pub current_text: Option<String>,      // None for removals
    pub previous_text: Option<String>,     // from blob; required for removals when available
    pub code_hints: Vec<CodeHint>,         // declared globs + lock `code`, deduplicated, with source
}
pub struct RelatedEntity { pub id: EntityId, pub relation: String, pub path: String }
pub struct ChangePlan {
    pub changes: Vec<PlannedChange>,
    pub related: Vec<RelatedEntity>,       // 1-hop neighbours of changed entities (parents, extends/implements/uses targets, children)
    pub impacted: Vec<Impact>,
    pub verify_commands: Vec<String>,
    pub instructions: String,              // agent.instructions + instructions_file contents
    pub spec_dir: String, pub code_dir: String,      // repo-relative, for display
    pub base_rev: Option<String>,
    pub report_file: String,
}

pub fn build(ws: &Workspace, graph: &Graph, changes: &[Change], blobs: &dyn BlobSource, ctx: PlanContext) -> ChangePlan;
pub fn render_prompt(plan: &ChangePlan) -> String;
pub fn render_rules(plan: &ChangePlan) -> String;
pub fn render_fix_prompt(plan: &ChangePlan, failed_command: &str, output_tail: &str) -> String;
```

## Behavior

- Changes are ordered: removed, renamed, modified, added (dependencies are usually
  removed or reshaped before new things are built), then by id.
- Full current text is included for added/modified/renamed entities. Previous text is
  included for removals. Related and impacted entities are included by **path only**
  ([06 §3](../../docs/plan/06-agent-integration.md)).
- Code fences inside embedded spec text are guarded by choosing a fence longer than
  any backtick run in the content.

## Invariants

- Rendering is a pure function of the plan (I7). There are no timestamps or absolute
  paths in prompts except `report_file`, which tests pass as a fixed value.

## Acceptance criteria

- [ ] Golden prompts for the `basic`, `oo` and `renames` fixtures match byte-for-byte.
- [ ] An entity containing a ```` ``` ```` fence renders inside a ```` ```` ```` fence.
