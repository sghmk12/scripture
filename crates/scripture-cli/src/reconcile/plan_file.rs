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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanFile {
    pub schema: String,
    pub groups: Vec<PlanGroup>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanGroup {
    pub group: String,
    pub base_sha: String,
    pub carrier: String,
    /// The transaction report (untrusted text; publish fences it).
    pub report: serde_json::Value,
}

impl PlanFile {
    pub fn load(dir: &std::path::Path) -> anyhow::Result<PlanFile> {
        let path = dir.join(PLAN_FILE);
        let meta = std::fs::symlink_metadata(&path)?;
        anyhow::ensure!(
            meta.is_file() && meta.len() <= MAX_PLAN_BYTES,
            "plan.json is not a regular file under the size cap"
        );
        let plan: PlanFile = serde_json::from_str(&std::fs::read_to_string(&path)?)?;
        anyhow::ensure!(
            plan.schema == SCHEMA,
            "unsupported plan schema {}",
            plan.schema
        );
        for g in &plan.groups {
            anyhow::ensure!(
                is_sha(&g.base_sha) && is_sha(&g.carrier),
                "plan entry for {} has invalid object ids",
                g.group
            );
        }
        Ok(plan)
    }
}

pub fn is_sha(s: &str) -> bool {
    s.len() == 40
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}
