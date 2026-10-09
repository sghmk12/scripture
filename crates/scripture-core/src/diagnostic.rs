//! Diagnostics with stable codes.

use std::fmt;

use serde::Serialize;

use crate::model::EntityId;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
    Info,
}

impl Severity {
    pub fn as_str(&self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Info => "info",
        }
    }
}

macro_rules! codes {
    ($( $variant:ident = ($code:literal, $name:literal) ),* $(,)?) => {
        /// Stable diagnostic codes. Never renumber or reuse.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Code { $( $variant ),* }

        impl Code {
            pub const ALL: &'static [Code] = &[ $( Code::$variant ),* ];

            /// `S004`
            pub fn as_str(&self) -> &'static str {
                match self { $( Code::$variant => $code ),* }
            }

            /// `broken-relation`
            pub fn name(&self) -> &'static str {
                match self { $( Code::$variant => $name ),* }
            }
        }
    };
}

codes! {
    InvalidFrontmatter = ("S001", "invalid-frontmatter"),
    UnknownKind = ("S002", "unknown-kind"),
    DuplicateId = ("S003", "duplicate-id"),
    BrokenRelation = ("S004", "broken-relation"),
    BrokenLink = ("S005", "broken-link"),
    InheritanceCycle = ("S006", "inheritance-cycle"),
    MissingTitle = ("S007", "missing-title"),
    MissingRequiredSection = ("S008", "missing-required-section"),
    InvalidStatus = ("S009", "invalid-status"),
    CodeGlobUnmatched = ("S010", "code-glob-unmatched"),
    RelationKindMismatch = ("S011", "relation-kind-mismatch"),
    SelfRelation = ("S012", "self-relation"),
    InvalidId = ("S013", "invalid-id"),
    InvalidGlob = ("S014", "invalid-glob"),
    LinkEscapesRepo = ("S015", "link-escapes-repo"),
    FileTooLarge = ("S016", "file-too-large"),
    InvalidEncoding = ("S017", "invalid-encoding"),
    SuspiciousFrontmatterKey = ("S018", "suspicious-frontmatter-key"),
    RelationToDraft = ("S019", "relation-to-draft"),
    InvalidLock = ("S020", "invalid-lock"),
    CaseCollision = ("S021", "case-collision"),
    Symlink = ("S022", "symlink"),
    ShadowedRef = ("S023", "shadowed-ref"),
    LockedEntityIgnored = ("S024", "locked-entity-ignored"),
    BrokenAnchor = ("S025", "broken-anchor"),
    DigestMismatch = ("S026", "digest-mismatch"),
    ConfigPathEscapes = ("S027", "config-path-escapes"),
    ExecutionConfigChanged = ("S028", "execution-config-changed"),
}

impl fmt::Display for Code {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl Serialize for Code {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
pub struct Diagnostic {
    pub code: Code,
    pub name: &'static str,
    pub severity: Severity,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entity: Option<EntityId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

impl Diagnostic {
    pub fn new(code: Code, severity: Severity, message: impl Into<String>) -> Self {
        Diagnostic {
            code,
            name: code.name(),
            severity,
            message: message.into(),
            path: None,
            line: None,
            entity: None,
            hint: None,
        }
    }

    pub fn error(code: Code, message: impl Into<String>) -> Self {
        Self::new(code, Severity::Error, message)
    }

    pub fn warning(code: Code, message: impl Into<String>) -> Self {
        Self::new(code, Severity::Warning, message)
    }

    pub fn info(code: Code, message: impl Into<String>) -> Self {
        Self::new(code, Severity::Info, message)
    }

    pub fn at(mut self, path: impl Into<String>, line: Option<u32>) -> Self {
        self.path = Some(path.into());
        self.line = line;
        self
    }

    pub fn entity(mut self, id: &EntityId) -> Self {
        self.entity = Some(id.clone());
        self
    }

    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    /// Sort key: path, line, code, message.
    pub fn sort_key(&self) -> (Option<&str>, u32, Code, &str) {
        (
            self.path.as_deref(),
            self.line.unwrap_or(0),
            self.code,
            &self.message,
        )
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Summary {
    pub errors: usize,
    pub warnings: usize,
    pub infos: usize,
}

pub fn summarize(diags: &[Diagnostic]) -> Summary {
    let mut s = Summary::default();
    for d in diags {
        match d.severity {
            Severity::Error => s.errors += 1,
            Severity::Warning => s.warnings += 1,
            Severity::Info => s.infos += 1,
        }
    }
    s
}

/// Sorts and removes exact duplicates.
pub fn normalize(diags: &mut Vec<Diagnostic>) {
    diags.sort_by(|a, b| a.sort_key().cmp(&b.sort_key()));
    diags.dedup();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_unique_and_sequential() {
        let mut seen = std::collections::HashSet::new();
        for (i, c) in Code::ALL.iter().enumerate() {
            assert_eq!(c.as_str(), format!("S{:03}", i + 1));
            assert!(seen.insert(c.name()));
        }
    }
}
