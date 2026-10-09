# Changelog

All notable changes are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project adheres to
[Semantic Versioning](https://semver.org/). The spec **format** version is tracked
separately (see `scripture/spec-format.md` §9).

## [Unreleased]

### Added

- Implementation plan (revision 3, after three staff-review rounds) and Scripture's own
  spec in `scripture/`, including the normative contracts.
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
- `scripture-desktop`: a native viewer for workspaces.
- Example repository (`examples/todo-service`), user guides, release workflow, and
  install scripts.
