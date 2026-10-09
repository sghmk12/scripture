---
kind: data
code: [crates/scripture-core/src/model.rs]
---

# Entity

The parsed, resolved representation of one entity file, and the value types it is
made of.

## Fields

| Field | Type | Notes |
|-------|------|-------|
| `id` | `EntityId` | Pinned or derived ([spec format §2](../spec-format.md)) |
| `path` | `String` | Spec-root-relative, `/`-separated |
| `kind` | `String` | Validated against the registry by the [validator](./validator.md) |
| `title` | `String` | Frontmatter `title` › first H1 › file stem |
| `summary` | `Option<String>` | Frontmatter `summary` › first paragraph after the H1 (plain text, ≤ 280 chars) |
| `status` | `Status` | `Draft` \| `Active` \| `Deprecated` |
| `relations` | `Vec<Relation>` | Typed relations in declaration order |
| `code` | `Vec<String>` | Globs relative to the code root |
| `owners`, `tags` | `Vec<String>` | |
| `sections` | `Vec<Section>` | Flattened heading tree (see below) |
| `links` | `Vec<Link>` | Body links with resolved targets |
| `extra` | `BTreeMap<String, serde_json::Value>` | Unknown frontmatter keys, preserved |
| `source` | `Arc<str>` | Full file text (CRLF normalised to LF) |
| `body_offset` | `usize` | Byte offset where the body starts (after frontmatter) |
| `digest` | `Digest` | [Blob hash](./blob-hash.md) of `source` |

```rust
pub struct EntityId(String);                     // Display, Ord, Hash, Borrow<str>
pub enum Status { Draft, Active, Deprecated }
pub enum RelationKind { Extends, Implements, Uses }
pub struct Relation { pub kind: RelationKind, pub raw: String, pub target: Option<EntityId>, pub shadowed: Vec<EntityId>, pub line: u32 }
pub struct Section { pub key: String, pub title: String, pub level: u8, pub line: u32, pub body: Range<usize> }
pub struct Link { pub text: String, pub dest: String, pub target: LinkTarget, pub line: u32, pub image: bool }
pub enum LinkTarget {
    External(String),
    Anchor(String),
    Entity { id: EntityId, anchor: Option<String> },
    File { repo_path: String, exists: bool },
    BrokenEntity { spec_path: String },          // inside spec root, not an entity
    EscapesRepo,
}
```

## Invariants

- `Section.key` is unique within an entity. Duplicate headings get ` (2)`, ` (3)`
  suffixes in document order.
- `line` values are 1-based and refer to `source` (frontmatter included).
- `EntityId` ordering is byte order, which is used everywhere determinism matters.

## Acceptance criteria

- [ ] `Status` and `RelationKind` serialize as lowercase strings in JSON output.
