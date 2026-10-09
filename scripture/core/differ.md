---
kind: utility
implements: [sync-model]
uses: [parser, entity]
code: [crates/scripture-core/src/diff.rs]
---

# Differ

The semantic and textual diff of one entity between two versions, and the
normalisation that decides whether a change is cosmetic.

## Functions

```rust
pub struct EntityDiff {
    pub frontmatter: Vec<FieldChange>,     // key + Added | Removed | Changed { old, new } (excludes relation keys)
    pub relations: Vec<RelationChange>,    // kind, raw target, added: bool
    pub sections: Vec<SectionChange>,      // key + Added | Removed | Modified
    pub unified: String,                   // 3 lines of context, a/<old> b/<new> headers
    pub previous_unavailable: bool,
}
pub fn diff_texts(old: Option<(&str, &str)>, new: Option<(&str, &str)>) -> EntityDiff;   // (path, text)
pub fn body_events(text: &str) -> Vec<Token>;    // normalised event stream used for cosmetic checks
pub fn frontmatter_equal(old: &str, new: &str, ignore_id: bool) -> bool;
```

## Behavior

- **Semantic diff.** Frontmatter is compared as parsed values. Relations are compared
  per kind, as sets of raw refs. Sections are compared by key, with bodies normalised
  for whitespace. A renamed heading is reported as removed + added.
- **Normalised event stream.** pulldown-cmark events are mapped to tokens:
  - container starts and ends carry their structural attributes (heading level,
    list ordering/start, code-block language, link/image destination, table
    alignment);
  - text tokens are merged and whitespace-collapsed;
  - code blocks, inline code and HTML are compared exactly.
- **Unified diff** uses `similar` with a context radius of 3. A missing side diffs
  against empty.

## Acceptance criteria

- [ ] Adding `## Invariants` reports exactly one `Added` section.
- [ ] `uses: [a]` → `uses: [a, b]` reports `+uses b` and no frontmatter change.
- [ ] Re-indenting a fenced YAML example is not cosmetic.
