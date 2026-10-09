---
kind: utility
implements: [spec-format]
uses: [entity, diagnostic]
code: [crates/scripture-core/src/parse.rs]
---

# Parser

Turns the text of one entity file into its unresolved parts: frontmatter values,
title, summary, sections and raw links. Resolution against the rest of the workspace
is the [link resolver](./link-resolver.md)'s job.

## Functions

### `split_frontmatter(text: &str) -> Split<'_>`
Recognises frontmatter per [spec format §3.1](../spec-format.md):
an opening `---` line at byte 0 and a closing `---` or `...` line. Returns the YAML
slice, its 1-based starting line and the body offset. An unterminated block is **not**
frontmatter (the whole file is body), and the validator reports S001.

### `parse_frontmatter(yaml: &str) -> Result<Frontmatter, FrontmatterError>`
Decodes YAML (via `serde-saphyr`) into `Frontmatter`. Scalars are accepted where lists
are allowed. Unknown keys go to `extra`. The error carries a line relative to the YAML
start.

### `scan_markdown(body: &str, line_offset: u32) -> MarkdownScan`
Single pass over `pulldown_cmark::Parser::new_ext(body, ENABLE_TABLES | ENABLE_TASKLISTS | ENABLE_STRIKETHROUGH | ENABLE_FOOTNOTES).into_offset_iter()`:

- **Title**: text of the first H1.
- **Summary**: plain text of the first paragraph after the title, truncated to 280
  chars on a word boundary.
- **Sections**: every heading of level ≥ 2, with normalised title, level, line, and
  body byte range (up to the next heading of the same or higher level). Keys are built
  from the heading stack and joined with ` › `.
- **Links**: `Start(Tag::Link | Tag::Image)` events with destination, text and line.
  Reference-style links arrive already resolved by pulldown-cmark. Autolinks are
  included.

### `parse_entity_file(path: &str, text: &str, cfg: &Config) -> ParsedFile`
Composes the above. It normalises CRLF → LF and strips a leading BOM (the digest is taken before the BOM is stripped), and never fails. Problems are
returned as diagnostics (S001, S009) alongside a best-effort result.

## Invariants

- Never panics, for any UTF-8 input. Non-UTF-8 files are rejected earlier by the
  [workspace](./workspace.md) loader (S017 invalid-encoding).
- Line numbers are computed from byte offsets with one precomputed line-start table
  per file (O(log n) lookups).

## Acceptance criteria

- [ ] `---\nkind: class\n---\n# A\n` → kind `class`, title `A`.
- [ ] A file whose first line is `---` but which has no closing fence is all body, plus S001.
- [ ] Two `## Notes` headings produce keys `Notes` and `Notes (2)`.
- [ ] Link lines are correct when frontmatter is present.
