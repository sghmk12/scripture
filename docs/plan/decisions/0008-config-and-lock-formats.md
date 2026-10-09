# ADR-0008: TOML for config and lock; YAML only for frontmatter

**Status:** Accepted · 2026-10-08

## Context

Three machine-readable surfaces exist: entity frontmatter, workspace config and the
lock file. Each has different readers.

## Decision

- **Frontmatter: YAML.** It is the de facto standard for Markdown frontmatter, and
  GitHub renders it. Parsed with `serde-saphyr` (panic-free, maintained, good errors).
  `serde_yaml` is deprecated.
- **Config (`scripture.toml`): TOML.** Unambiguous typing, comments, and idiomatic for
  Rust tools. Strict deserialisation (`deny_unknown_fields`) so typos fail loudly.
- **Lock (`scripture.lock`): TOML** in a canonical one-line-per-entity layout. It is
  human-readable, diffable and merge-friendly.

## Consequences

- Users meet two formats (YAML in specs, TOML in config). Both are familiar, and each
  sits where it is conventional.
- The lock writer is hand-written for canonical output. The reader is the standard
  `toml` crate.
