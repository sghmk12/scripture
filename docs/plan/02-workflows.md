# 02 — Workflows

These are the end-to-end journeys v0.1 supports. The command surface is specified in
[`scripture/cli/commands`](../../scripture/cli/commands/README.md). Step-by-step user
guides live in [`docs/guide`](../guide/README.md).

## W1 — Install and initialise

```bash
curl -fsSL https://raw.githubusercontent.com/sghmk12/scripture/v0.1.0/install.sh | sh -s -- --version 0.1.0
# or: cargo install --git https://github.com/sghmk12/scripture --tag v0.1.0 scripture-cli --locked

cd my-repo
scripture init
```

`init` creates exactly these files. No build file or manifest is touched (I8):

```
scripture/scripture.toml    scripture/scripture.lock    scripture/README.md    scripture/.gitattributes
```

Teams pin the version in `scripture.toml` (`requires = ">=0.1, <0.2"`), so nobody runs
mismatched sync semantics. `init --github` also writes the workflow templates
([08](08-github-integration.md)). Workflow files are not build files, but `init` still
writes them only on request.

## W2 — Onboard an existing codebase (baseline)

Specs written about existing code describe what already exists. They must be
**recorded as implemented**, not implemented again.

1. Describe the current systems: `scripture new class billing/invoice --active` (plus
   `code:` globs pointing at the existing implementation). Adopt incrementally: start
   with the area you are about to change, not the whole codebase.
2. `scripture check` until there are no errors.
3. `scripture lock --all`. Every syncable entity is recorded at its current content.
4. Commit spec + lock together. From now on, only *changes* produce agent work.

Only entity `.md` files are digested. Edits to assets (diagrams), `_agent.md` or
`_templates/` don't trigger agents. v0.2 may fold referenced assets into entity
digests.

If someone pushes active specs without locking them, the **large-change guard**
(`sync.max_changes`, default 25) stops `apply`/`reconcile`. It points at
`scripture lock --all` rather than letting an agent rebuild the codebase.

## W3 — Local, spec-first loop (one PR with spec + code)

```bash
git switch -c feat/invoice-retries
$EDITOR scripture/billing/invoice.md    # describe the retry policy
scripture check
scripture status                        # → modified: billing/invoice
scripture diff billing/invoice
scripture apply                         # agent implements; verify runs; lock updated
git add -A && git commit                # or: scripture apply --commit / --pr
```

By default `apply` leaves its changes uncommitted, for review in the engineer's own
tools. Spec edits saved *during* a run are reverted, with copies kept under the run
directory's `reverted/`.

## W4 — CI reconcile (spec PR → implementation PR)

1. A spec-only PR runs `scripture-check`, which needs no secrets.
2. A reviewer approves the **intent**, and the PR merges.
3. The `scripture` workflow runs **implement** (agent, read-only credentials), then
   **publish** (no agent, write token). The result is one implementation PR per
   **change set** (the docs changed together, sync model §8.1) on
   `scripture/sync/<set>`, labelled `scripture`. Its body lists the set's spec updates
   and links each entity change to its spec at the base revision.
4. The **code** is reviewed and merged however the repository works: by people, by
   review agents, or both. Scripture doesn't care who; `scripture sets` shows each
   set's merge status. Merging advances the lock on `main`, and the next run is a no-op.

## W5 — Docs updated again before their implementation PR merges

The next reconcile run sees that the set's desired state differs from the PR's marker
and **stacks** the new changes onto the PR: it merges `main` into the branch, the agent
implements only what the branch doesn't implement yet, and publish pushes a
fast-forward and comments "stacked N new spec changes". The PR now covers the bigger
set, merged in one go. Commits that reviewers (people or agents) pushed to the branch
are kept. An update that touches docs of two open PRs combines them into the older one.

Scripture holds the PR (`scripture:needs-attention`, one comment) only if it can't
stack: the branch itself edits spec or protected files, or conflicts with `main`
outside the lock. Then:

- move spec edits to `main` (or resolve the conflict), and the next run stacks; or
- apply `scripture:regenerate` to rebuild the branch from `main`. Commits Scripture
  didn't make are archived to `scripture/archive/…` first.

## W6 — Drafts

`status: draft` excludes an entity from sync. Flipping it to `active` is the change
that triggers implementation.

## W7 — Implementing by hand

Change the spec and the code, run `scripture lock <id>`, and commit all three.
Reconcile finds nothing pending.

## W8 — Reading and navigating (desktop)

`scripture gui` opens the desktop app on the workspace. From there you can:

- browse the containment tree;
- follow links with back/forward history;
- see backlinks, the inheritance chain and code locations;
- open the graph view and the pending-changes view;
- watch edits from any editor reload live.

## W9 — Removing a system

Deleting an entity file produces a `removed` change. This only happens when nothing on
disk could still be that entity; load errors freeze an entity instead. With
`sync.removals = "implement"`, the agent removes code that exists only for that
entity, and the PR is labelled `scripture:removal`. Entities still referencing the
removed one fail validation (S004) and block sync until they are updated. That is
intentional.

## W10 — Moving or renaming

Exact moves are cosmetic and lock-only: the content is unchanged, and links still
resolve to the same targets. Moves combined with edits look like a removal plus an
addition in v0.1. **Pin `id:` before moving** to keep identity. The large-change guard
catches accidental mass moves.

## W11 — PR mode (v0.2)

v0.2 will add implementing a labelled spec PR in place, under the constraints in
[ADR-0009](decisions/0009-trigger-after-merge-with-opt-in-pr-mode.md). Until then, use
W3 (`scripture apply` locally) to put spec and code in one PR.

## W12 — When something fails

- **Agent failed.** The PR is labelled `scripture:failed` and titled `[agent failed]`,
  with logs in the run artefact. It is not retried until the set's spec changes, or a
  dispatch with `retry: <set>`. A failed stack leaves the PR's earlier work in place.
- **Verification failed.** The PR is labelled `scripture:failed` and the lock is
  updated. A reviewer (person or agent) finishes the work on the branch; later spec
  changes stack on top of their commits.
- **Rejected** (a PR closed unmerged). Scripture doesn't reopen it for the same spec
  state.
- The **step summary** of each run shows a per-set table: action, PR, entities,
  verification, cost.
