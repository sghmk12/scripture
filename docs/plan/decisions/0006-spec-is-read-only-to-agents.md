# ADR-0006: The spec is read-only to agents

**Status:** Accepted · 2026-10-08

## Context

If agents can edit the spec, they can "resolve" a hard implementation by weakening the
spec. Intent would then silently drift toward whatever the agent found easy. That is
the exact failure mode Scripture exists to prevent.

## Decision

Agents MUST NOT modify anything under the spec root. Scripture enforces this
mechanically: an in-memory snapshot is taken before each agent invocation, every
spec-root change is restored afterwards, and each violation is reported. The lock file
is likewise written only by Scripture. Code locations the agent discovers flow back
through the **report** into the lock's `code` hints, never into frontmatter.

## Consequences

- Invariant I1 holds regardless of agent behaviour.
- When an agent finds the spec ambiguous or wrong, the channel is the report's `notes`,
  surfaced in the PR for a human to fix in the spec.
- New entities' code locations are not written back to frontmatter automatically.
  The lock records them, and the GUI shows both.
