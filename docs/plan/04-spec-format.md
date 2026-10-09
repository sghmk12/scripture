# 04 — Spec format (rationale)

> **The normative format lives in the spec graph:
> [`scripture/spec-format.md`](../../scripture/spec-format.md)** (kind `contract`). The
> parser, resolver, workspace loader and validator `implements:` it, so editing a rule
> raises impact on exactly the components that must change
> ([ADR-0012](decisions/0012-normative-contracts-in-the-spec.md)). This page records
> *why* the format looks the way it does.

## Design goals

1. **Plain files, GitHub-native.** Every spec renders correctly on GitHub: frontmatter
   becomes a table, relative links work, and folder `README.md`s render on directory
   pages. Removing Scripture leaves ordinary documentation behind
   ([ADR-0002](decisions/0002-markdown-and-relative-links.md)).
2. **Object-oriented structure with almost no syntax.** Folders give containment.
   Three typed relationships (`extends`, `implements`, `uses`) give inheritance,
   interfaces and dependencies. Kinds give each document an expected shape. That is
   enough structure to bound an agent's context and drive impact analysis, while
   leaving the prose free.
3. **Same answer on every machine.** Determinism (I7) drives several rules: git's view
   of paths, NFC ids, case-collision errors, CRLF normalisation and no symlinks.

## Notable decisions and the problems they solve

| Rule | Problem it prevents |
|------|---------------------|
| Multi-segment refs are absolute; only bare names use nearest-scope lookup, with an S023 warning on shadowing | Adding a file must not silently re-point other entities' relations (round-1 review) |
| Enumerate via `git ls-files` inside repositories | On macOS `mv invoice.md Invoice.md` is invisible to git but visible to a directory walk, which made the lock ping-pong between platforms |
| Symlinks are errors and never followed | A spec PR adding `x.md -> /proc/self/environ` would otherwise leak secrets into prompts and artefacts |
| Invalid `status` is treated as `draft` | Unclear intent is never synced |
| Load errors make an entity non-syncable (frozen), not missing | A YAML typo must never become a "removal" that deletes code |
| BOM ignored for parsing, kept for hashing | Editors that add BOMs would otherwise hide frontmatter and silently un-draft entities |
| `root` is reserved | `root.md` would otherwise produce a confusing duplicate-id error |
| GitHub-compatible heading slugs | `invoice.md#methods` works identically on GitHub, in the desktop app and in validation (S025) |
| Lock sorted by (group, id) with blank lines between groups | Concurrent implementation PRs for different groups never touch adjacent lines, so they never conflict in the lock |

## Alternatives considered

- **Wiki links**: they don't render on GitHub
  ([ADR-0002](decisions/0002-markdown-and-relative-links.md)).
- **One structured file per entity (YAML/JSON)**: machine-friendly but hostile to
  prose.
- **Relation declarations in the body** (e.g. a "Relationships" section parsed by
  convention): fragile, and it mixes intent with machinery. Frontmatter is where
  GitHub and editors expect metadata.
