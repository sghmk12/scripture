---
kind: data
code: [crates/scripture-core/src/diagnostic.rs]
---

# Diagnostic

One finding about a workspace, with a **stable code**. Codes are part of the public
contract. They are documented here and never reused.

## Fields

| Field | Type | Notes |
|-------|------|-------|
| `code` | `Code` | `S001`…, plus `name()` (e.g. `broken-relation`) |
| `severity` | `Severity` | `Error` \| `Warning` \| `Info` |
| `message` | `String` | One sentence, lowercase start, no trailing period |
| `path`, `line` | `Option<String>`, `Option<u32>` | Spec-relative file, 1-based line |
| `entity` | `Option<EntityId>` | |
| `hint` | `Option<String>` | Suggested fix |

## Codes

| Code | Name | Severity | Load-level |
|------|------|----------|------------|
| S001 | invalid-frontmatter | error | ✓ |
| S002 | unknown-kind | warning (error if `strict_kinds`) | |
| S003 | duplicate-id | error | ✓ |
| S004 | broken-relation | error | |
| S005 | broken-link | warning (error if `strict_links`; info for code links of pending-added entities) | |
| S006 | inheritance-cycle | error | |
| S007 | missing-title | warning | |
| S008 | missing-required-section | warning | |
| S009 | invalid-status | error (entity treated as draft) | ✓ |
| S010 | code-glob-unmatched | info (warning once locked) | |
| S011 | relation-kind-mismatch | warning | |
| S012 | self-relation | warning | |
| S013 | invalid-id | error (includes reserved `root`) | ✓ |
| S014 | invalid-glob | error | |
| S015 | link-escapes-repo | error | |
| S016 | file-too-large | warning | |
| S017 | invalid-encoding | error | ✓ |
| S018 | suspicious-frontmatter-key | warning | |
| S019 | relation-to-draft | info | |
| S020 | invalid-lock | error | |
| S021 | case-collision | error | ✓ |
| S022 | symlink | error | ✓ |
| S023 | shadowed-ref | warning | |
| S024 | locked-entity-ignored | warning | |
| S025 | broken-anchor | warning | |
| S026 | digest-mismatch | warning | |
| S027 | config-path-escapes | error | |
| S028 | execution-config-changed | warning (`check --base` only) | |

Entities with a *load-level* error are not syncable
([sync model §1](../sync-model.md)).

## Output formats

- **text:** `error[S004] billing/invoice.md:3: broken relation …`, plus an indented
  `= hint:` line.
- **json:** `{"schema":"scripture.check/v1","diagnostics":[…],"summary":{…}}`.
- **github:** `::error file=…,line=…,title=S004 broken-relation::…`, with `%`, `\r`
  and `\n` encoded in messages, and `:` and `,` encoded in properties.

Everywhere, diagnostics are ordered by path, line, then code.
