---
kind: utility
implements: [sync-model]
code: [crates/scripture-cli/src/env.rs]
---

# Environment

Builds the allowlisted environments for agents and verification
([sync model §7.4](../sync-model.md)).

## Functions

```rust
pub struct Env { pub vars: Vec<(OsString, OsString)> }
pub fn verification_env(cfg: &AgentConfig, extra: &[(&str, String)]) -> Env;
pub fn agent_env(cfg: &AgentConfig, extra: &[(&str, String)]) -> Env;   // verification_env + model credentials
pub fn names(env: &Env) -> Vec<String>;                                  // recorded in summary.json
```

## Behavior

- The base allowlist is `PATH`, `HOME`, `USER`, `LOGNAME`, `SHELL`, `LANG`, `LC_*`,
  `TZ`, `TMPDIR`, `TEMP`, `TMP`, `TERM`, `CI`, plus the toolchain homes and Windows
  system variables listed in the sync model. `agent.pass_env` adds entries, where a
  trailing `*` means a prefix.
- Model credentials for the agent only: `ANTHROPIC_*`, `CLAUDE_CODE_*` (but not
  `CLAUDE_CODE_SUBPROCESS_ENV_SCRUB` overrides from the parent),
  `CLAUDE_CONFIG_DIR`, the Bedrock/Vertex selectors, and `agent.credential_env`.
- `GITHUB_*` tokens, `SSH_AUTH_SOCK`, `GPG_*`, `AWS_*` and similar are never passed
  unless listed explicitly.

## Acceptance criteria

- [ ] With `GITHUB_TOKEN`, `SSH_AUTH_SOCK` and `ANTHROPIC_API_KEY` set: the verification env contains none of them, and the agent env contains only `ANTHROPIC_API_KEY`.
