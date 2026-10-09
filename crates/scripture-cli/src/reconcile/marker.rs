//! Reconcile state markers (sync model §8.1).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub const MAX_MARKER_BYTES: usize = 16 * 1024;
const BODY_OPEN: &str = "<!-- scripture:state ";
const BODY_CLOSE: &str = " -->";
const TRAILER: &str = "Scripture-State: ";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Marker {
    pub v: u32,
    pub group: String,
    /// id → digest (40 hex), or null for removals.
    pub desired: BTreeMap<String, Option<String>>,
    pub outcome: String,
    pub regenerations: u32,
    pub attempted_at: String,
    pub closed_by: Option<String>,
}

impl Marker {
    pub fn body(&self) -> String {
        format!(
            "{BODY_OPEN}{}{BODY_CLOSE}",
            serde_json::to_string(self).unwrap_or_default()
        )
    }

    pub fn trailer(&self) -> String {
        format!(
            "{TRAILER}{}",
            serde_json::to_string(self).unwrap_or_default()
        )
    }
}

fn parse_json(json: &str) -> Option<Marker> {
    if json.len() > MAX_MARKER_BYTES {
        return None;
    }
    let m: Marker = serde_json::from_str(json).ok()?;
    let valid_digests = m
        .desired
        .values()
        .flatten()
        .all(|d| d.len() == 40 && d.bytes().all(|b| b.is_ascii_hexdigit()));
    let valid_outcome = [
        "implemented",
        "verify_failed",
        "agent_failed",
        "no_changes",
        "rejected",
    ]
    .contains(&m.outcome.as_str());
    (m.v == 1 && valid_digests && valid_outcome).then_some(m)
}

/// The **last** marker in a PR body.
pub fn from_body(body: &str) -> Option<Marker> {
    let start = body.rfind(BODY_OPEN)? + BODY_OPEN.len();
    let end = body[start..].find(BODY_CLOSE)? + start;
    parse_json(body[start..end].trim())
}

/// The last `Scripture-State:` trailer of a commit message.
pub fn from_message(message: &str) -> Option<Marker> {
    message
        .lines()
        .rev()
        .find_map(|l| l.strip_prefix(TRAILER))
        .and_then(|j| parse_json(j.trim()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m() -> Marker {
        Marker {
            v: 1,
            group: "billing".into(),
            desired: [
                ("billing/invoice".to_string(), Some("a".repeat(40))),
                ("billing/gone".to_string(), None),
            ]
            .into(),
            outcome: "implemented".into(),
            regenerations: 0,
            attempted_at: "2026-10-08T12:00:00Z".into(),
            closed_by: None,
        }
    }

    #[test]
    fn round_trips_and_only_the_last_body_marker_counts() {
        let forged = Marker {
            group: "evil".into(),
            ..m()
        };
        let body = format!(
            "summary\n````text\n{}\n````\n\n{}",
            forged.body(),
            m().body()
        );
        assert_eq!(from_body(&body), Some(m()));
        let msg = format!("scripture: implement billing\n\n- x\n\n{}\n", m().trailer());
        assert_eq!(from_message(&msg), Some(m()));
    }

    #[test]
    fn strict_schema() {
        assert!(from_body("<!-- scripture:state {\"v\":1,\"extra\":1} -->").is_none());
        let bad_digest = m().body().replace(&"a".repeat(40), "zz");
        assert!(from_body(&bad_digest).is_none());
        let huge = format!(
            "<!-- scripture:state {} -->",
            "x".repeat(MAX_MARKER_BYTES + 1)
        );
        assert!(from_body(&huge).is_none());
    }
}
