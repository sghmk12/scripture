# ADR-0009: Agents run after merge; PR mode is deferred to v0.2

**Status:** Accepted · 2026-10-08 (revised after review round 2)

## Context

The product brief says "any submitted changes to the filesystem trigger an agent".
Read literally, agents would run on every spec PR. Running on fork PRs carries
untrusted text into a job with secrets. Round 2 also showed that a same-repo "PR mode"
is subtle in three ways:

- pushing onto the PR branch re-triggers the workflow, which makes a spend loop;
- on `pull_request` events the workflow definition comes from the PR itself, so a
  writer could exfiltrate the publish key;
- approval by label isn't bound to a head SHA.

## Decision

- **v0.1:** agents run on pushes to the default branch, i.e. after spec review (W4).
  "Submitted" means *merged*. `scripture status` makes "spec ahead of code" visible.
  Local `scripture apply` is the fast loop that puts spec and code in one PR.
- **v0.2 (PR mode).** It ships only with all of the following:
  - the implement job on `pull_request`, with its model key in an environment that
    requires a reviewer;
  - publish triggered via `workflow_run`, so it uses the default branch's workflow
    definition and a main-only environment;
  - approval bound to a head SHA (the label is removed on any non-bot push);
  - a skip when the head tip is a Scripture commit whose marker equals the desired
    state;
  - no pushes on agent failure;
  - execution and validation config taken from the base, not the head;
  - an explicit I5 carve-out for the PR head.

## Consequences

- No agent ever runs on unreviewed spec text in CI.
- Teams wanting spec + code in one PR use `scripture apply` locally (W3).
