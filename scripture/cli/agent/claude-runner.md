---
kind: class
implements: [agent, prompt]
code: [crates/scripture-cli/src/agent/claude.rs]
---

# Claude runner

Runs Claude Code headless with a hardened, Scripture-generated configuration
([06 §2.1](../../../docs/plan/06-agent-integration.md)).

## Responsibilities

- Generate `claude-settings.json` in the run directory:
  - `permissions.allow`: the allowed tools, plus `Bash(<cmd>)` and `Bash(<cmd> *)` for
    each verification command;
  - `permissions.deny`: `Edit(//<abs>/**)` for each deny-write path, plus
    `Read(**/.git/**)` and `Edit(**/.git/**)`;
  - `defaultMode: "dontAsk"`, `disableBypassPermissionsMode: "disable"`;
  - the AGENTS.md plugin set to `instructionFiles: "managed-only"`;
  - an optional `sandbox` block, per `agent.claude.sandbox`.
- Build the argv:
  - `-p --output-format stream-json --verbose`;
  - `--permission-mode <mode> --permission-prompts none`;
  - `--settings <file> --strict-mcp-config --tools Read,Glob,Grep,Edit,Write,Bash`;
  - `--append-system-prompt-file <rules> --json-schema <report schema>`;
  - `--no-session-persistence --max-turns <n>`;
  - optionally `--max-budget-usd <x>`, `--model <m>`, `--bare` (`bare = auto` and
    `ANTHROPIC_API_KEY` present), then `extra_args`.
- Set `CLAUDE_CODE_DISABLE_CLAUDE_MDS=1` in the child environment, and pass the
  prompt on stdin.
- Commands the agent itself runs through Bash inherit the **agent** environment (model
  key included), unless Claude Code's `CLAUDE_CODE_SUBPROCESS_ENV_SCRUB` is enabled
  (`agent.claude.sandbox = "on"` sets it). Scripture's own verification runs never get
  model credentials.
- Parse `stream-json`: progress from `tool_use` blocks, then the final `result` event.

## Behavior

- **Success** requires exit status 0, `subtype == "success"` and `!is_error`. The
  report is `structured_output`. `error_max_structured_output_retries` counts as
  success with no report, so every entity is treated as `partial`. A missing result event is a failure. Unknown event types
  and fields are ignored.
- **Preflight:**
  - `<binary> --version` must report ≥ 2.1.259; otherwise an upgrade hint is shown;
  - `extra_args` is an **allowlist**. Only `--model[=…]`, `--fallback-model[=…]` and
    `--debug` are accepted. Anything else needs `SCRIPTURE_ALLOW_UNSAFE_AGENT_CONFIG=1`
    (T11).
  - `permission_mode` must be `dontAsk`, `acceptEdits`, `default` or `plan`. `auto`
    and `bypassPermissions` need the same override.

## Acceptance criteria

- [ ] Recorded transcript fixtures (success, max turns, budget, missing result) yield the expected outcomes.
- [ ] The generated settings file denies edits under the spec root (snapshot test).
