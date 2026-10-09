# ADR-0004: Agents are subprocess runners; Claude Code first-class

**Status:** Accepted · 2026-10-08

## Context

The coding-agent landscape changes monthly. Scripture's value is the spec model and
sync loop, not a particular agent. Teams have different vendor constraints. Locally,
developers already have an authenticated agent CLI.

## Decision

Agents are external processes behind the `AgentRunner` trait. Built-in runners:
`claude` (Claude Code headless, `stream-json`), `command` (any CLI, argv template) and
`print` (no agent). Scripture owns everything around the agent: prompt construction,
guardrails, verification, version control and forge interaction.

## Consequences

- Vendor neutrality. A new agent is a config change, not a code change.
- Local runs reuse the developer's existing Claude Code login. CI uses
  `ANTHROPIC_API_KEY` / `CLAUDE_CODE_OAUTH_TOKEN`.
- Scripture depends on the `claude` CLI's output schema. Mitigations: lenient parsing,
  golden transcripts, and the `command` escape hatch.
- Agents get no forge credentials and cannot affect version control without detection.

## Alternatives considered

- **Call the Anthropic Messages API directly and implement a tool loop in Rust.** Full
  control, but it means reimplementing a coding agent (file editing, search, shell,
  context management). That isn't our product.
- **Embed the Agent SDK via a Node/Python sidecar.** It adds a runtime dependency the
  Rust decision (ADR-0001) was meant to avoid.
