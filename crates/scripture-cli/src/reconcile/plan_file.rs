//! `plan.json`: the implement phase's output. Untrusted by publish (sync model §8.5).

use serde::{Deserialize, Serialize};

pub const SCHEMA: &str = "scripture.plan/v1";
pub const PLAN_FILE: &str = "plan.json";
pub const BUNDLE_FILE: &str = "bundle.git";
pub const MAX_PLAN_BYTES: u64 = 8 * 1024 * 1024;
/// Carriers are exported under this ref prefix.
pub const CARRIER_REF: &str = "refs/scripture/carrier/";
/// Publish imports them here.
pub const INCOMING_REF: &str = "refs/scripture/incoming/";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PlanFile {
    pub schema: String,
    /// The base implement observed (`B`); publish compares it with its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_sha: Option<String>,
    /// Groups implement started, recorded before the agent runs. A started group
    /// without a `groups` entry died mid-run (sync model §8.5).
    #[serde(default)]
    pub started: Vec<Started>,
    /// Groups implement deferred (run limits, large-change guard), with the reason.
    #[serde(default)]
    pub deferred: Vec<Deferred>,
    pub groups: Vec<PlanGroup>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanGroup {
    pub group: String,
    pub base_sha: String,
    pub carrier: String,
    /// For a stacked set: the branch tip implement built on (publish requires it to be
    /// the tip it observes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stacked_on: Option<String>,
    /// The set's desired state as implement computed it (publish requires its own to
    /// match, so both phases worked on the same change set).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub desired: Option<std::collections::BTreeMap<String, Option<String>>>,
    /// The transaction report (untrusted text; publish fences it).
    pub report: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Started {
    pub group: String,
    pub base_sha: String,
    pub started_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Deferred {
    pub group: String,
    pub reason: String,
}

impl PlanFile {
    pub fn new() -> PlanFile {
        PlanFile {
            schema: SCHEMA.into(),
            ..Default::default()
        }
    }

    pub fn entry(&self, group: &str) -> Option<&PlanGroup> {
        self.groups.iter().find(|g| g.group == group)
    }

    pub fn started(&self, group: &str) -> Option<&Started> {
        self.started.iter().find(|g| g.group == group)
    }

    pub fn deferred(&self, group: &str) -> Option<&Deferred> {
        self.deferred.iter().find(|g| g.group == group)
    }

    /// Loads an untrusted plan. A file that isn't a plan at all is an error; individual
    /// malformed entries are dropped with a warning, so one bad entry can't block
    /// every other group (sync model §8.5).
    pub fn load(dir: &std::path::Path) -> anyhow::Result<(PlanFile, Vec<String>)> {
        let path = dir.join(PLAN_FILE);
        let meta = std::fs::symlink_metadata(&path)?;
        anyhow::ensure!(
            meta.is_file() && meta.len() <= MAX_PLAN_BYTES,
            "plan.json is not a regular file under the size cap"
        );
        let raw: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path)?)?;
        let schema = raw.get("schema").and_then(|s| s.as_str()).unwrap_or("");
        anyhow::ensure!(schema == SCHEMA, "unsupported plan schema {schema:?}");
        let mut warnings = Vec::new();
        let base_sha = match raw.get("base_sha") {
            None | Some(serde_json::Value::Null) => None,
            Some(v) => match v.as_str().filter(|s| is_sha(s)) {
                Some(s) => Some(s.to_string()),
                None => {
                    warnings.push("ignored an invalid base_sha".to_string());
                    None
                }
            },
        };
        let mut plan = PlanFile {
            schema: SCHEMA.into(),
            base_sha,
            ..Default::default()
        };
        plan.groups = entries(&raw, "groups", &mut warnings, |g: &PlanGroup| {
            is_sha(&g.base_sha) && is_sha(&g.carrier) && g.stacked_on.as_deref().is_none_or(is_sha)
        });
        plan.started = entries(&raw, "started", &mut warnings, |s: &Started| {
            is_sha(&s.base_sha)
        });
        plan.deferred = entries(&raw, "deferred", &mut warnings, |_: &Deferred| true);
        Ok((plan, warnings))
    }
}

fn entries<T: serde::de::DeserializeOwned>(
    raw: &serde_json::Value,
    key: &str,
    warnings: &mut Vec<String>,
    valid: impl Fn(&T) -> bool,
) -> Vec<T> {
    let Some(items) = raw.get(key).and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (i, item) in items.iter().enumerate() {
        match serde_json::from_value::<T>(item.clone()) {
            Ok(t) if valid(&t) => out.push(t),
            _ => warnings.push(format!("ignored malformed {key}[{i}]")),
        }
    }
    out
}

pub fn is_sha(s: &str) -> bool {
    s.len() == 40
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn malformed_entries_are_dropped_not_fatal() {
        let dir = tempfile::tempdir().unwrap();
        let good = "a".repeat(40);
        let text = serde_json::json!({
            "schema": SCHEMA,
            "base_sha": good,
            "started": [{"group": "g", "base_sha": good, "started_at": "t"}, {"group": 1}],
            "deferred": [{"group": "d", "reason": "limits"}],
            "groups": [
                {"group": "g", "base_sha": good, "carrier": good, "report": {}},
                {"group": "bad", "base_sha": "HEAD", "carrier": good, "report": {}},
                {"group": "x", "base_sha": good, "carrier": good, "report": {}, "extra": 1}
            ]
        });
        std::fs::write(dir.path().join(PLAN_FILE), text.to_string()).unwrap();
        let (plan, warnings) = PlanFile::load(dir.path()).unwrap();
        assert_eq!(plan.groups.len(), 1);
        assert!(plan.entry("g").is_some() && plan.started("g").is_some());
        assert!(plan.deferred("d").is_some());
        assert_eq!(warnings.len(), 3, "{warnings:?}");
        std::fs::write(dir.path().join(PLAN_FILE), "not json").unwrap();
        assert!(PlanFile::load(dir.path()).is_err());
    }
}
