//! The parsed, resolved representation of entities.

use std::borrow::Borrow;
use std::collections::BTreeMap;
use std::fmt;
use std::ops::Range;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::hash::Digest;

/// The id of the spec root's own folder entity (`README.md` / `index.md`).
pub const ROOT_ID: &str = "root";

/// A case-sensitive, `/`-separated entity identifier.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct EntityId(String);

impl EntityId {
    pub fn new(id: impl Into<String>) -> Self {
        EntityId(id.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn is_root(&self) -> bool {
        self.0 == ROOT_ID
    }

    /// The first segment, used as the reconcile group key.
    pub fn top_segment(&self) -> &str {
        self.0.split('/').next().unwrap_or(&self.0)
    }

    /// The last segment, used for display when no title is available.
    pub fn last_segment(&self) -> &str {
        self.0.rsplit('/').next().unwrap_or(&self.0)
    }
}

impl fmt::Display for EntityId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Debug for EntityId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}", self.0)
    }
}

impl Borrow<str> for EntityId {
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl AsRef<str> for EntityId {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl From<&str> for EntityId {
    fn from(s: &str) -> Self {
        EntityId(s.to_string())
    }
}

impl From<String> for EntityId {
    fn from(s: String) -> Self {
        EntityId(s)
    }
}

/// Derives an id from a spec-root-relative path (04 §2).
pub fn derive_id(spec_path: &str) -> String {
    let stem = spec_path.strip_suffix(".md").unwrap_or(spec_path);
    let (dir, file) = match stem.rsplit_once('/') {
        Some((d, f)) => (d, f),
        None => ("", stem),
    };
    if file == "README" || file == "index" {
        if dir.is_empty() {
            ROOT_ID.to_string()
        } else {
            dir.to_string()
        }
    } else {
        stem.to_string()
    }
}

/// The reconcile group of an id at a spec path (sync model §1).
pub fn group_of(id: &str, path: &str) -> String {
    if id == ROOT_ID {
        return ROOT_ID.to_string();
    }
    match id.split_once('/') {
        Some((first, _)) => first.to_string(),
        None => {
            let file = path.rsplit('/').next().unwrap_or(path);
            if path.contains('/') && is_folder_entity_file(file) {
                id.to_string()
            } else {
                ROOT_ID.to_string()
            }
        }
    }
}

/// True when `file_name` makes its file the folder entity of its directory.
pub fn is_folder_entity_file(file_name: &str) -> bool {
    file_name == "README.md" || file_name == "index.md"
}

/// Checks the id rules of 04 §2. Returns a human-readable reason on failure.
pub fn check_id(id: &str) -> Result<(), String> {
    if id.is_empty() {
        return Err("id is empty".into());
    }
    if let Some(c) = id
        .chars()
        .find(|c| c.is_whitespace() || matches!(c, '\\' | '#' | '?' | ':'))
    {
        return Err(format!("id contains {c:?}"));
    }
    for seg in id.split('/') {
        if seg.is_empty() {
            return Err("id has an empty segment".into());
        }
        if seg == "." || seg == ".." {
            return Err(format!("id has a {seg:?} segment"));
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Draft,
    #[default]
    Active,
    Deprecated,
}

impl Status {
    pub fn parse(s: &str) -> Option<Status> {
        match s {
            "draft" => Some(Status::Draft),
            "active" => Some(Status::Active),
            "deprecated" => Some(Status::Deprecated),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Status::Draft => "draft",
            Status::Active => "active",
            Status::Deprecated => "deprecated",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RelationKind {
    Extends,
    Implements,
    Uses,
}

impl RelationKind {
    pub const ALL: [RelationKind; 3] = [
        RelationKind::Extends,
        RelationKind::Implements,
        RelationKind::Uses,
    ];

    pub fn key(&self) -> &'static str {
        match self {
            RelationKind::Extends => "extends",
            RelationKind::Implements => "implements",
            RelationKind::Uses => "uses",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Relation {
    pub kind: RelationKind,
    /// The ref as written in frontmatter.
    pub raw: String,
    /// The resolved target, if it exists.
    pub target: Option<EntityId>,
    /// Outer-scope entities with the same bare name that `target` shadows.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub shadowed: Vec<EntityId>,
    /// 1-based line in the source file.
    pub line: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Section {
    /// Heading path, e.g. `Methods › finalize()`; unique within the entity.
    pub key: String,
    pub title: String,
    pub level: u8,
    pub line: u32,
    /// Byte range of the section body within `Entity::source`.
    #[serde(skip)]
    pub body: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LinkTarget {
    External {
        url: String,
    },
    Anchor {
        anchor: String,
    },
    Entity {
        id: EntityId,
        anchor: Option<String>,
    },
    File {
        repo_path: String,
        exists: bool,
    },
    BrokenEntity {
        spec_path: String,
    },
    EscapesRepo,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Link {
    pub text: String,
    pub dest: String,
    pub target: LinkTarget,
    pub line: u32,
    pub image: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Entity {
    pub id: EntityId,
    /// True when the id comes from frontmatter rather than the path.
    pub pinned_id: bool,
    /// Spec-root-relative path, `/`-separated.
    pub path: String,
    pub kind: String,
    pub title: String,
    /// Line of the first H1, if any.
    pub title_line: Option<u32>,
    /// True when frontmatter sets `title`.
    pub explicit_title: bool,
    pub summary: Option<String>,
    pub status: Status,
    pub relations: Vec<Relation>,
    pub code: Vec<String>,
    pub owners: Vec<String>,
    pub tags: Vec<String>,
    pub sections: Vec<Section>,
    pub links: Vec<Link>,
    /// Unknown frontmatter keys, preserved verbatim.
    pub extra: BTreeMap<String, serde_json::Value>,
    /// Every top-level frontmatter key with its line.
    #[serde(skip)]
    pub frontmatter_keys: Vec<(String, u32)>,
    /// Full file text, CRLF-normalised.
    #[serde(skip)]
    pub source: Arc<str>,
    /// Byte offset where the body starts (after frontmatter).
    #[serde(skip)]
    pub body_offset: usize,
    pub digest: Digest,
}

impl Entity {
    pub fn body(&self) -> &str {
        &self.source[self.body_offset..]
    }

    pub fn relations_of(&self, kind: RelationKind) -> impl Iterator<Item = &Relation> {
        self.relations.iter().filter(move |r| r.kind == kind)
    }

    /// The directory containing the entity file ("" for the spec root).
    pub fn dir(&self) -> &str {
        self.path.rsplit_once('/').map(|(d, _)| d).unwrap_or("")
    }

    pub fn is_folder_entity(&self) -> bool {
        let file = self.path.rsplit('/').next().unwrap_or(&self.path);
        is_folder_entity_file(file)
    }

    pub fn is_syncable(&self) -> bool {
        self.status != Status::Draft
    }

    /// GitHub-compatible anchors of every heading, in document order.
    pub fn anchors(&self) -> Vec<String> {
        let mut slugger = crate::resolve::Slugger::default();
        let mut out = Vec::new();
        if self.title_line.is_some() {
            out.push(slugger.slug(&self.title));
        }
        for s in &self.sections {
            out.push(slugger.slug(&s.title));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derives_ids_from_paths() {
        assert_eq!(derive_id("README.md"), "root");
        assert_eq!(derive_id("index.md"), "root");
        assert_eq!(derive_id("billing/README.md"), "billing");
        assert_eq!(derive_id("billing/index.md"), "billing");
        assert_eq!(derive_id("billing/invoice.md"), "billing/invoice");
        assert_eq!(derive_id("billing/payments/README.md"), "billing/payments");
        assert_eq!(derive_id("billing/readme.md"), "billing/readme");
    }

    #[test]
    fn checks_id_rules() {
        assert!(check_id("billing/invoice").is_ok());
        assert!(check_id("a.b/c-d_e").is_ok());
        assert!(check_id("").is_err());
        assert!(check_id("has space").is_err());
        assert!(check_id("a//b").is_err());
        assert!(check_id("a/../b").is_err());
        assert!(check_id("a#b").is_err());
        assert!(check_id("c:/x").is_err());
    }

    #[test]
    fn groups() {
        assert_eq!(group_of("billing/invoice", "billing/invoice.md"), "billing");
        assert_eq!(group_of("billing", "billing/README.md"), "billing");
        assert_eq!(group_of("glossary", "glossary.md"), "root");
        assert_eq!(group_of("root", "README.md"), "root");
        assert_eq!(group_of("pinned", "deep/x.md"), "root");
        assert_eq!(group_of("a/b/c", "x.md"), "a");
    }

    #[test]
    fn segments() {
        let id = EntityId::new("billing/payments/refund");
        assert_eq!(id.top_segment(), "billing");
        assert_eq!(id.last_segment(), "refund");
    }
}
