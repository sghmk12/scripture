//! The agent's report: untrusted input, parsed leniently (prompt contract).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub const MAX_REPORT_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EntityStatus {
    Implemented,
    Partial,
    Skipped,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EntityReport {
    pub status: EntityStatus,
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub notes: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AgentReport {
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub entities: BTreeMap<String, EntityReport>,
}

#[cfg(test)]
impl AgentReport {
    pub fn status_of(&self, id: &str) -> Option<EntityStatus> {
        self.entities.get(id).map(|e| e.status)
    }
}

/// Parses a report from JSON text; `None` if it's too large or malformed. Unknown
/// fields are ignored; malformed entity entries are dropped individually.
pub fn parse(text: &str) -> Option<AgentReport> {
    if text.len() > MAX_REPORT_BYTES {
        return None;
    }
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    from_value(&v)
}

pub fn from_value(v: &serde_json::Value) -> Option<AgentReport> {
    let obj = v.as_object()?;
    let summary = obj
        .get("summary")
        .and_then(|s| s.as_str())
        .unwrap_or_default()
        .to_string();
    let mut entities = BTreeMap::new();
    if let Some(map) = obj.get("entities").and_then(|e| e.as_object()) {
        for (id, e) in map {
            if let Ok(er) = serde_json::from_value::<EntityReport>(e.clone()) {
                entities.insert(id.clone(), er);
            }
        }
    }
    Some(AgentReport { summary, entities })
}

/// Reads a report file only if it is a regular file (no symlinks) within the size cap.
pub fn read_file(path: &std::path::Path) -> Option<AgentReport> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() as usize > MAX_REPORT_BYTES {
        return None;
    }
    parse(&std::fs::read_to_string(path).ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lenient_parsing() {
        let r = parse(r#"{"summary":"done","extra":1,"entities":{"a":{"status":"implemented","files":["src/a.rs"]},"b":{"status":"bogus"},"c":{"status":"skipped","notes":"ambiguous"}}}"#).unwrap();
        assert_eq!(r.summary, "done");
        assert_eq!(r.status_of("a"), Some(EntityStatus::Implemented));
        assert_eq!(r.status_of("b"), None);
        assert_eq!(r.status_of("c"), Some(EntityStatus::Skipped));
        assert!(parse("not json").is_none());
        assert!(parse(&"x".repeat(MAX_REPORT_BYTES + 1)).is_none());
    }
}
