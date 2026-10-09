# ADR-0002: Plain GFM + YAML frontmatter; relative links are canonical

**Status:** Accepted · 2026-10-08

## Context

Specs must be pleasant to write in any editor, render well on GitHub (where most
review happens), and still carry enough structure (kinds, relations, code locations)
for tooling.

## Decision

- Entity files are GitHub-flavoured Markdown with optional YAML frontmatter.
- Typed relationships (`extends`, `implements`, `uses`) are frontmatter keys accepting
  ids (resolved like namespace lookups) or relative paths.
- Untyped references are standard relative Markdown links. Folders express
  containment, and a folder's `README.md`/`index.md` is its entity (GitHub renders
  READMEs on folder pages).

## Consequences

- Specs render correctly on GitHub, including frontmatter (shown as a table) and every
  link.
- No proprietary syntax to learn. Removing Scripture leaves ordinary documentation.
- Links must be relative paths, which are more verbose than wiki links. The desktop
  editor (M7) and LSP can help author them.

## Alternatives considered

- **Wiki links** (`[[invoice]]`): ergonomic, but they don't render on GitHub.
- **A structured format** (YAML/JSON schema per entity): machine-friendly, but hostile
  to prose, and prose is where intent lives.
- **TOML frontmatter** (`+++`): consistent with the config, but GitHub doesn't render it.
