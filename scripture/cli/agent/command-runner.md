---
kind: class
implements: [agent, prompt]
code: [crates/scripture-cli/src/agent/command.rs]
---

# Command runner

Runs any CLI agent from an argv template.

## Responsibilities

- Run an arbitrary agent CLI without a shell.
- Read its optional report safely.

## Behavior

- `agent.command.argv` MUST be non-empty. Otherwise preflight fails and shows an
  example. The program must resolve on `PATH` or be an absolute path.
- Placeholders `{prompt_file}`, `{system_file}`, `{report_file}`, `{workdir}` and
  `{run_dir}` are substituted inside each argument. Files are freshly created in the
  run directory for each attempt.
- With `stdin = true`, the prompt is also written to stdin.
- `success` ⇔ exit status 0. The report is read only if `report_file` is a regular
  file (lstat, no symlink) of at most 1 MB.

## Acceptance criteria

- [ ] `["sh", "-c", "echo hi > out.txt"]` creates `out.txt` in the workdir and succeeds.
- [ ] A report path replaced by a symlink is ignored.
