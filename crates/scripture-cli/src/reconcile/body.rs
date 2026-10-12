//! Pull request bodies, rendered by Scripture (never by the agent).

use std::fmt::Write as _;

use scripture_core::status::{Change, ChangeKind};
use scripture_core::workspace::Workspace;

use super::marker::Marker;
use super::sets::Update;
use crate::forge::Forge;
use crate::sanitize;
use crate::transaction::{Outcome, RunReport};

pub const MAX_BODY_BYTES: usize = 60_000;

/// Renders a PR body. `report` text is fenced and capped; `marker` goes last.
#[allow(clippy::too_many_arguments)]
pub fn render(
    ws: &Workspace,
    forge: &dyn Forge,
    base_sha: &str,
    group: &str,
    changes: &[Change],
    updates: &[Update],
    report: &RunReport,
    marker: Option<&Marker>,
) -> String {
    let mut b = String::new();
    let _ = writeln!(b, "## Scripture: change set `{group}`\n");
    let short = &base_sha[..base_sha.len().min(12)];
    let _ = writeln!(
        b,
        "Generated from spec changes at `{short}` by [Scripture](https://github.com/sghmk12/scripture). Review and merge it however your repository works (people, agents, or both); merging lands the whole change set. The spec is the source of truth.\n"
    );
    if !updates.is_empty() {
        b.push_str("### Spec updates in this change set\n\n| Update | Documents |\n|---|---|\n");
        for u in updates.iter().take(50) {
            let ids: Vec<String> = u.ids.iter().map(|i| format!("`{i}`")).collect();
            let _ = writeln!(
                b,
                "| {} {} | {} |",
                &u.sha[..u.sha.len().min(12)],
                sanitize::md_cell(&u.subject),
                ids.join(", ")
            );
        }
        b.push('\n');
    }
    b.push_str("### Spec changes\n\n| Entity | Change | Spec |\n|---|---|---|\n");
    for c in changes {
        let kind = match &c.kind {
            ChangeKind::Renamed { from } => format!("renamed from `{from}`"),
            k => k.label().to_string(),
        };
        let kind = if c.cosmetic {
            format!("{kind} (cosmetic)")
        } else {
            kind
        };
        let link = match &c.path {
            Some(p) => format!("[view]({})", forge.file_url(base_sha, &ws.repo_path(p))),
            None => "—".into(),
        };
        let _ = writeln!(b, "| `{}` | {kind} | {link} |", c.id);
    }
    b.push('\n');

    let outcome = match report.outcome {
        Outcome::Implemented => "✅ Implemented",
        Outcome::NoChanges => "✅ No code changes were necessary (lock update only)",
        Outcome::VerifyFailed => "⚠️ Implemented, but verification failed — needs a human",
        Outcome::AgentFailed => {
            "❌ The agent failed — nothing was implemented; see the run artefacts"
        }
        Outcome::Printed => "Plan printed (no changes)",
    };
    let _ = writeln!(b, "### Outcome\n\n{outcome}\n");
    if let Some(e) = &report.error {
        b.push_str(&sanitize::fence(e, 2_000));
        b.push('\n');
    }
    if !report.summary.trim().is_empty() {
        b.push_str("### Agent summary\n\n");
        b.push_str(&sanitize::fence(&report.summary, 8_000));
        b.push('\n');
    }
    if report.verification_configured || !report.verification.is_empty() {
        b.push_str("### Verification\n\n");
        if report.verification.is_empty() {
            b.push_str("Not run.\n");
        }
        // Commands are shown only if they are the configured ones (report text is
        // untrusted); anything else is summarised without its text.
        let configured = &ws.config.verify.commands;
        for v in &report.verification {
            let shown = match configured.iter().find(|c| **c == v.command) {
                Some(c) => format!("`{}`", c.replace('`', "'")),
                None => "an unrecognised command".to_string(),
            };
            let _ = writeln!(
                b,
                "- {} {shown} ({:.0} s)",
                if v.success { "✅" } else { "❌" },
                v.duration_ms as f64 / 1000.0
            );
        }
        b.push('\n');
    }
    let attention: Vec<(&String, &crate::agent::report::EntityStatus)> = report
        .entities
        .iter()
        .filter(|(_, s)| !matches!(s, crate::agent::report::EntityStatus::Implemented))
        .collect();
    if !attention.is_empty() || !report.violations.is_empty() || !report.notes.is_empty() {
        b.push_str("### Review notes\n\n");
        for (id, s) in attention {
            let _ = writeln!(b, "- ⚠️ `{}`: {s:?}", id.replace('`', "'"));
        }
        if !report.violations.is_empty() {
            let _ = writeln!(
                b,
                "- ⚠️ The agent touched paths it must not change; Scripture undid it:\n"
            );
            let lines: String = report
                .violations
                .iter()
                .take(50)
                .map(|v| format!("{}\n", v.describe()))
                .collect();
            b.push_str(&sanitize::fence(&lines, 4_000));
        }
        if !report.notes.is_empty() {
            let notes: String = report
                .notes
                .iter()
                .map(|(id, n)| format!("{id}: {}\n", sanitize::truncate(n, 1_000)))
                .collect();
            b.push_str("\nAgent notes:\n\n");
            b.push_str(&sanitize::fence(&notes, 8_000));
        }
        b.push('\n');
    }
    let runner = match report.runner.as_str() {
        r @ ("claude" | "command" | "print") => r,
        _ => "unknown",
    };
    let run_id = if is_run_id(&report.run_id) {
        report.run_id.as_str()
    } else {
        "unknown"
    };
    let cost = if report.cost_usd.is_finite() {
        report.cost_usd
    } else {
        0.0
    };
    let _ = writeln!(
        b,
        "<details><summary>Run details</summary>\n\nrunner `{runner}` · {} turns · ${cost:.2} · {} s · run `{run_id}`\n\n</details>\n",
        report.turns,
        report.duration_ms / 1000,
    );
    if let Some(m) = marker {
        b.push_str(&m.body());
        b.push('\n');
    }
    sanitize::cap_body(&b, MAX_BODY_BYTES)
}

/// `YYYYMMDDTHHMMSSZ-<8 hex>` (see `rundir::new_run_id`).
fn is_run_id(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 25
        && b[..8].iter().all(u8::is_ascii_digit)
        && b[8] == b'T'
        && b[9..15].iter().all(u8::is_ascii_digit)
        && b[15] == b'Z'
        && b[16] == b'-'
        && b[17..]
            .iter()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(c))
}

/// A minimal body for a PR opened on an existing branch (crash recovery): no report.
pub fn render_recovered(group: &str, marker: &Marker) -> String {
    let ids: Vec<String> = marker.desired.keys().map(|k| format!("- `{k}`")).collect();
    format!(
        "## Scripture: implement `{group}`\n\nThis branch was pushed by an earlier Scripture run whose pull request wasn't opened. Entities:\n\n{}\n\n{}\n",
        ids.join("\n"),
        marker.body()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guard::Violation;
    use crate::verify::CommandResult;

    #[test]
    fn untrusted_report_fields_are_neutralised() {
        let ws = scripture_core::workspace::Workspace::from_memory(
            scripture_core::Config::default(),
            scripture_core::workspace::Roots::from_paths(
                "/r/scripture".into(),
                "/r".into(),
                "/r".into(),
            ),
            Vec::new(),
            &scripture_core::resolve::SetProbe::new(Vec::<String>::new()),
        );
        let evil = "x` ![img](https://e/) @team <!-- scripture:comment:x --> [ok](https://e)";
        let report = RunReport {
            runner: evil.into(),
            run_id: evil.into(),
            verification: vec![CommandResult {
                command: evil.into(),
                success: true,
                exit_code: Some(0),
                duration_ms: 0,
                output_tail: String::new(),
                timed_out: false,
            }],
            violations: vec![Violation::SpecModified(evil.into())],
            verification_configured: true,
            ..Default::default()
        };
        let forge =
            crate::forge::fake::FakeForge::open(tempfile::tempdir().unwrap().path().join("f.json"))
                .unwrap();
        let updates = [Update {
            sha: "b".repeat(40),
            subject: evil.into(),
            ids: ["g/a".to_string()].into(),
        }];
        let body = render(
            &ws,
            &forge,
            &"a".repeat(40),
            "g",
            &[],
            &updates,
            &report,
            None,
        );
        assert!(!body.contains("<!-- scripture:comment"), "{body}");
        let mut fenced = false;
        let mut outside = String::new();
        for line in body.lines() {
            if line.starts_with("```") {
                fenced = !fenced;
            } else if !fenced {
                outside.push_str(line);
                outside.push('\n');
            }
        }
        for bad in ["![img]", "@team", "[ok]"] {
            assert!(!outside.contains(bad), "{bad} outside a fence:\n{body}");
        }
        assert!(body.contains("runner `unknown`") && body.contains("run `unknown`"));
        assert!(body.contains("an unrecognised command"));
        assert!(is_run_id("20261008T120000Z-1a2b3c4d"));
    }
}
