---
kind: utility
code: [crates/scripture-cli/src/process.rs]
---

# Process

Spawns agent and verification processes with bounded lifetime and output.

## Functions

```rust
pub struct Spawn<'a> { pub program: &'a OsStr, pub args: Vec<OsString>, pub cwd: &'a Path, pub env: &'a Env, pub stdin: Option<Vec<u8>>, pub timeout: Duration }
pub struct ProcessResult { pub status: Option<ExitStatus>, pub timed_out: bool, pub interrupted: bool, pub duration: Duration }
pub fn run(spec: Spawn<'_>, on_stdout: &mut dyn FnMut(&str), on_stderr: &mut dyn FnMut(&str)) -> io::Result<ProcessResult>;
pub fn install_signal_handlers();       // SIGINT/SIGTERM → global interrupted flag
pub fn interrupted() -> bool;
```

## Behavior

- **Unix.**
  - The child gets its own process group (`process_group(0)`). On Linux, the CLI also
    becomes a child subreaper (`PR_SET_CHILD_SUBREAPER`).
  - On timeout or interrupt, the group receives `SIGTERM`, then `SIGKILL` after 10 s.
  - After the child exits, the group is always `SIGKILL`ed, so daemonised leftovers
    die.
- **Windows.** `taskkill /T /F /PID` on timeout or interrupt.
- **Output.** stdout and stderr are pumped line by line on threads. Once the child
  exits, pipe draining is bounded to 5 s.

## Acceptance criteria

- [ ] A child that ignores SIGTERM is killed within timeout + 11 s.
- [ ] A grandchild holding stdout open doesn't hang the call beyond the drain bound.
