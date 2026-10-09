# Changelog

All notable changes are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project adheres to
[Semantic Versioning](https://semver.org/). The spec **format** version is tracked
separately (see `scripture/spec-format.md` §9).

## [Unreleased]

### Added

- Implementation plan (revision 4, after four staff-review rounds, the last a sign-off
  plus an implementation trust-boundary review) and Scripture's own spec in
  `scripture/`, including the normative contracts and invariants I1–I9.
- `scripture-core`: workspace discovery and loading (git-based enumeration, NFC ids,
  symlink and case-collision checks), GitHub-flavoured Markdown parsing, link and ref
  resolution with lexical scoping, relationship graph with impact analysis, 28
  diagnostics, git-compatible blob digests, a canonical merge-friendly lock, pending
  changes (frozen/held semantics, exact renames, structural cosmetic detection),
  semantic diffs, and deterministic agent prompts.
- `scripture` CLI: `init`, `new`, `check`, `ls`, `show`, `graph`, `status`, `diff`,
  `lock`, `plan`, `apply`, `reconcile`, `publish`, `gui`.
- Agent runners: Claude Code (hardened settings, structured report), any CLI agent via
  a command template, and print. Guarded transactions: spec, protected-path and `.git`
  restore, an allowlisted environment, process-group supervision, and a verification +
  fix loop.
- Two-phase CI reconcile: an implement job with read-only credentials, and a publish
  job that re-derives decisions, validates carrier trees, and pushes publisher-authored
  commits with leases. GitHub forge, composite Action, and workflow templates (secure
  and evaluation modes).
- Liveness (I9): consumed bot branches, failure memory for groups that die mid-run,
  strict bot identity from `github.bot_login`, and a publish failure for groups left
  untracked longer than `github.stale_after_hours`.
- Credential scanning of raw blobs, reports and all outgoing PR text in both reconcile
  phases and in `apply --pr`, failing closed.
- `scripture-desktop`: a native viewer for workspaces (Docs, Graph and Changes views,
  live reload).
- Example repository (`examples/todo-service`), user guides, release workflow, and
  install scripts.
