# 01 — Vision

## The problem

Coding agents have made writing code cheap. Writing down *what the code should be* is
still where the expensive thinking happens, and the current workflow throws that
thinking away:

1. **Intent is ephemeral.** The real spec is a chat prompt. It isn't versioned or
   reviewed, and it's gone when the session ends.
2. **Docs are an afterthought.** Agents produce Markdown *after* the code, describing
   what they did instead of what the system must do. Those docs drift from day one.
3. **Review happens at the wrong level.** Reviewers read thousands of generated lines
   to reverse-engineer intent they never got to approve.
4. **Context is unbounded.** Every prompt re-explains the system from scratch. Agents
   guess at boundaries, and humans can't see the model the agent was given.

## The inversion

> **Specs are the interface. Diffs are the prompts. Code is a reviewed, derived artifact.**

Engineers maintain a **graph of specifications** beside the code: one Markdown file per
*system*, *module*, *class*, *interface* or *utility*. The entities are linked with
ordinary Markdown links and a few typed relationships (`extends`, `implements`, `uses`).
Folders express containment. A change to this graph is a precise, versioned, reviewable
statement of intent. Scripture turns each committed change into a pull request against
the code, written by an agent and reviewed however the team works (by people, by
review agents, or both). Changes made together merge together, and follow-up edits
stack onto the open PR.

Why object-oriented? Because it gives both humans and agents **bounded context**:

- *Containment* (folders) tells an agent where a thing lives and what owns it.
- *Inheritance and interfaces* (`extends`, `implements`) tell it which contracts must
  hold and which other implementations a change ripples into.
- *Dependencies* (`uses`) tell it what it may call and what calls it.
- *Kinds* (system, class, utility…) give each document a predictable shape, so specs
  stay skimmable and diffs stay small.

## Principles

1. **Sidecar, not framework.** Scripture never touches build files or manifests,
   never generates code itself, and never runs at build time (invariant I8). Delete
   the `scripture/` directory and the binary, and nothing else changes.
2. **Plain files, no lock-in.** Specs are GitHub-flavoured Markdown with YAML
   frontmatter. They render on GitHub, in any editor, and in the Scripture desktop app.
3. **The spec owns intent; reviewers own the merge.** Agents never edit the spec.
   Whoever the repository trusts (people, review agents, or both) reviews the spec PR
   (intent) and the implementation PR (code). Scripture doesn't assume who; it shows
   each change set's merge status.
4. **Deterministic core, pluggable agents.** Everything except the agent's edits is
   deterministic, testable, and fast. The agent is a replaceable subprocess.
5. **Level-triggered, idempotent sync.** Scripture compares desired state (spec) to
   recorded state (lock). It does not depend on replaying events. Re-running is always
   safe.
6. **Efficient by construction.** Scripture is a single native Rust binary. It is
   instant on large spec graphs, with zero idle CPU in the GUI and no runtime
   dependencies besides `git`.

## Goals (v0.1)

| ID | Goal |
|----|------|
| G1 | A spec format that is plain, GitHub-renderable Markdown with minimal frontmatter, and models systems in OO terms. |
| G2 | One portable binary (`scripture`) that works in any language's codebase: init, scaffold, validate, inspect, diff, apply. |
| G3 | Deterministic, idempotent spec→code sync tracked in a committed lock file. |
| G4 | CI automation that opens and updates implementation PRs when spec changes land on the default branch. An opt-in labelled-spec-PR mode follows in v0.2 ([ADR-0009](decisions/0009-trigger-after-merge-with-opt-in-pr-mode.md)). |
| G5 | A native desktop app that renders and navigates the spec graph, with backlinks, a graph view, diagnostics and pending changes. |
| G6 | Agent-agnostic execution: Claude Code first-class; any CLI agent pluggable via configuration. |
| G7 | An open-source project that is easy to contribute to: clear architecture, fast tests, CI gates, and maintainer-approved merges. |

## Non-goals (v0.1)

- **Not a code generator or template engine.** Scripture prepares and constrains the
  work; agents write the code.
- **Not a documentation site generator.** GitHub and the desktop app are the readers.
- **No hosted service.** Everything runs on the developer's machine or the user's CI.
- **No automatic code→spec sync.** Drafting specs *from* existing code is a later,
  explicit, human-reviewed command (`scripture draft`, [M7](12-milestones.md)).
- **No editing in the GUI.** v0.1 renders and navigates. Editing comes in M7. Until
  then, "Open in editor" hands off to the user's editor.
- **Single forge.** Only GitHub (including GHES) in v0.1. The `Forge` abstraction leaves
  room for GitLab and others.
- **Not a replacement for code review.** Scripture makes implementation PRs better
  scoped, not exempt from review.

## Personas

| Persona | Needs |
|---------|-------|
| **Spec author** (engineer) | Writes and edits entity files. Wants fast feedback (`check`, `status`, `diff`), a local `apply`, and a pleasant reader. |
| **Reviewer / tech lead** | Reviews spec PRs for intent and implementation PRs for correctness. Wants small, traceable PRs that link spec changes to code changes. |
| **Repo maintainer** | Installs Scripture, sets up CI, chooses the agent, and owns tokens and costs. Wants least-privilege defaults and predictable spend. |
| **Scripture contributor** | Sends PRs to this project. Wants a clear architecture, fast tests and an obvious review path. |

## Success metrics

| Metric | Target |
|--------|--------|
| Install → first local `apply` (prebuilt binary) | < 15 minutes following the guide |
| Install → first CI implementation PR (GitHub App) | < 30 minutes following the CI guide |
| `scripture check` on 1,000 entities (warm cache) | < 100 ms |
| Desktop: open 1,000-entity workspace → first paint | < 300 ms; idle CPU ≈ 0% |
| Reconcile idempotency | Re-running with no spec change produces zero commits, zero PR updates |
| Spec immutability | 0 implementation PRs that modify spec files other than `scripture.lock` (enforced by the publish validator) |
| Adoption signal (tracked by users, not by us) | Share of implementation PRs merged without human code edits |
