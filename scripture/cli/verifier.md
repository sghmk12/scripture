---
kind: utility
uses: [environment, process]
code: [crates/scripture-cli/src/verify.rs]
---

# Verifier

Runs `verify.commands` after each agent invocation
([sync model §7.5](../sync-model.md)).

## Functions

```rust
pub struct CommandResult { pub command: String, pub success: bool, pub exit_code: Option<i32>, pub duration: Duration, pub output_tail: String, pub timed_out: bool }
pub struct VerifyResult { pub results: Vec<CommandResult> }
impl VerifyResult { pub fn passed(&self) -> bool; pub fn first_failure(&self) -> Option<&CommandResult>; pub fn skipped(&self) -> bool; }
pub fn run(commands: &[String], workdir: &Path, env: &Env, timeout: Duration, log: &mut File) -> VerifyResult;
```

## Behavior

- Commands run through `sh -c` (Unix) or `cmd /C` (Windows), with the **verification
  environment** (no model credentials), and stop at the first failure.
- Output goes to `verify.log` with `$ <cmd>` headers. `output_tail` is the last 200
  lines.
- With no commands configured, the result passes and is reported as "no verification
  configured".

## Acceptance criteria

- [ ] `["true", "false", "true"]` runs two commands and reports the second as failed.
- [ ] A command exceeding its timeout is killed together with its process group.
