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
  - On Linux, after the child exits, processes reparented to us during the run (for
    example a `setsid` daemon that left the process group) are killed and reaped, best
    effort and for at most 2 s. Children of other concurrent runs are never touched.
- **Windows.** `taskkill /T /F /PID` on timeout or interrupt.
- **Output.** stdout and stderr are read in chunks on threads and delivered line by
  line, in order, through a bounded channel. A line longer than 1 MiB is truncated
  with a marker giving the number of dropped bytes. Once the pipes close, the wait
  loop sleeps between exit checks instead of spinning. After the child exits, pipe
  draining is bounded to 5 s.

## Acceptance criteria

- [ ] A child that ignores SIGTERM is killed within timeout + 11 s.
- [ ] A grandchild holding stdout open doesn't hang the call beyond the drain bound.
- [ ] A child that closes its pipes and keeps running doesn't make the caller spin.
- [ ] A 3 MB line is capped; 100,000 lines arrive in order.
- [ ] On Linux, a `setsid` daemon started by the child is killed.
