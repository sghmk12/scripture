# Architecture decision records

Format: context → decision → consequences → alternatives considered. ADRs are
immutable once accepted. Changing a decision means writing a new ADR that supersedes
the old one.

| ADR | Title | Status |
|-----|-------|--------|
| [0001](0001-rust-workspace.md) | Rust workspace for core, CLI and desktop | Accepted |
| [0002](0002-markdown-and-relative-links.md) | Plain GFM + YAML frontmatter; relative links are canonical | Accepted |
| [0003](0003-lock-file-reconciliation.md) | Committed lock of git blob digests; level-triggered reconciliation | Accepted |
| [0004](0004-agents-as-subprocess-runners.md) | Agents are subprocess runners; Claude Code first-class | Accepted |
| [0005](0005-native-egui-desktop.md) | Native egui/eframe desktop viewer | Accepted |
| [0006](0006-spec-is-read-only-to-agents.md) | The spec is read-only to agents | Accepted |
| [0007](0007-shell-out-to-git.md) | Shell out to `git` instead of linking a git library | Accepted |
| [0008](0008-config-and-lock-formats.md) | TOML for config and lock; YAML only for frontmatter | Accepted |
| [0009](0009-trigger-after-merge-with-opt-in-pr-mode.md) | Agents run after merge; PR mode deferred to v0.2 | Accepted |
| [0010](0010-two-phase-reconcile.md) | Two-phase reconcile; publish re-derives everything | Accepted (amends 0007) |
| [0011](0011-regenerate-only-bot-branches.md) | v0.1 regenerates bot branches instead of updating them | Superseded by 0013 |
| [0012](0012-normative-contracts-in-the-spec.md) | Normative contracts live in the spec graph | Accepted |
| [0013](0013-change-sets-and-stacking.md) | Change sets that stack onto open PRs; reviewer-agnostic reconcile | Accepted (supersedes 0011) |
