---
kind: utility
status: draft
uses: [cli/commands/reconcile, cli/agent]
---

# Agent isolation

Closes residual risk T16 ([security plan](../../docs/plan/09-security.md)). Today the
implement job's agent runs as the runner user, who has passwordless sudo, so a hostile
agent can reach the runner's internal Actions token and write the Actions cache. This
utility runs the agent as a separate, unprivileged OS user instead. Its exit check
gates v0.1.0 ([milestones](../../docs/plan/12-milestones.md), M4b).

## Responsibilities

- In the implement job, before the agent step, create a user with no sudo rights and
  outside the `docker` group.
- Run the agent subprocess and verification commands as that user. The working tree
  is writable by it; the run directory, the git directory's config and hooks, and the
  runner's temp directories are not.
- `scripture` itself (snapshot, restore, staging, the lock) keeps running as the
  runner user.
- Fall back to the current behaviour, with a warning, on runners where users can't be
  created (self-hosted, macOS).

## Acceptance criteria

- [ ] In a sandbox run, the agent can't read `ACTIONS_RUNTIME_TOKEN` from the
      environment or the runner's process memory, and `sudo -n true` fails.
- [ ] A cache write attempted from the agent's user fails.
- [ ] The reconcile scenarios pass with isolation on.
