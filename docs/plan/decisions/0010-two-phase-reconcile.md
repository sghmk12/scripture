# ADR-0010: Two-phase reconcile; publish re-derives everything

**Status:** Accepted · 2026-10-08 (revised after review round 2)

## Context

An agent that can edit files and run a verification command can run arbitrary code in
its job. In GitHub Actions that code can read the push credential `actions/checkout`
persists, `/proc/*/environ` of sibling processes, and (via passwordless sudo) the
runner's memory, which holds every secret referenced by the job. Round 2 added a
further point: when a second job merely *replays* a plan produced by that job, the
attacker still chooses what gets published.

## Decision

1. **Implement** (`reconcile --phase implement`).
   - Credentials: only the model key and a read-only token, with
     `persist-credentials: false`.
   - Output, per regenerated group: `{group, base_sha, carrier commit, report}`, plus
     a bundle holding the carriers. Nothing else.
2. **Publish** (`scripture publish`).
   - Credentials: a GitHub App token minted in-job. No agent runs and no repository
     code runs.
   - Builds Scripture from the action's own tree with a pinned toolchain
     (`RUSTUP_TOOLCHAIN`), an isolated `CARGO_HOME` and no cache.
   - Observes remote state itself and re-runs the same deterministic `decide`.
   - For regenerations, it validates the carrier **tree** and creates its own commit
     with `git commit-tree`, using the canonical message, marker and identity. It
     pushes with leases on the SHAs *it* observed.
   - All PR text comes from its own templates. Agent text is fenced and sanitised.

Locally (and in evaluation mode), `scripture reconcile` runs both phases in one
process, with the same validation. Post-agent git calls are hardened, which amends
ADR-0007's "honour user git config" for anything that runs after an agent.

## Consequences

- An injected agent can spend model budget, and at worst produce a carrier that fails
  validation or a visibly bad PR. It cannot choose branches, leases, labels, comments,
  commit metadata or base revisions.
- **Residual risk until M4b:** the implement job's agent can write Actions cache
  entries in the default branch's scope ([09 T16](../09-security.md)). Running the
  agent as an unprivileged user without sudo closes this.
- `decide` must be a pure function of observations. It is table-tested.
- Setup gets heavier (an App and two jobs). Evaluation mode (`init --github --mode
  eval`) and the CI guide mitigate this.
