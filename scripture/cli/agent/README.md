---
kind: interface
code: [crates/scripture-cli/src/agent/mod.rs, crates/scripture-cli/src/agent/report.rs]
---

# Agent runner

The contract between Scripture and any coding agent
([06](../../../docs/plan/06-agent-integration.md)).

## Contract

```rust
pub trait AgentRunner {
    fn name(&self) -> &'static str;
    fn preflight(&self) -> anyhow::Result<()>;
    fn run(&self, req: &AgentRequest, events: &mut dyn FnMut(AgentEvent)) -> anyhow::Result<AgentOutcome>;
}
pub struct AgentRequest {
    pub workdir: PathBuf, pub prompt: String, pub rules: String,
    pub run: RunDir, pub attempt: u32,
    pub env: Env,                         // agent environment (sync model §7.4)
    pub timeout: Duration,
    pub verify_commands: Vec<String>,     // the agent may run these
    pub deny_write: Vec<PathBuf>,         // spec root + protected paths (absolute)
}
pub struct AgentOutcome { pub success: bool, pub summary: Option<String>, pub report: Option<AgentReport>, pub turns: Option<u32>, pub cost_usd: Option<f64>, pub duration: Duration, pub error: Option<String> }
pub fn runner_for(cfg: &AgentConfig, kind: RunnerKind) -> anyhow::Result<Box<dyn AgentRunner>>;
```

Implementations MUST:

1. Run with `req.workdir` as the working directory and **exactly** `req.env` (cleared,
   then populated), through the [process](../process.md) helper.
2. Return `Ok(AgentOutcome { success: false, … })` for agent-level failures. `Err` is
   reserved for failures on Scripture's side.
3. Write raw agent output to the run directory (`transcript-<attempt>.jsonl` or
   `.log`).
4. Treat any report as untrusted. `report::parse` is lenient, capped at 1 MB, and
   ignores unknown fields. The [transaction](../commands/apply.md) then validates
   `files` against the change set.

## Implementations

The runners are the children of this entity: Claude, command and print.
