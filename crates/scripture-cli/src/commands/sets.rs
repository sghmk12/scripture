//! `scripture sets`: each change set's documents, implementation PR and merge status.
//! Read-only: it observes and decides exactly like `reconcile`, and acts on nothing.

use std::collections::BTreeSet;

use serde::Serialize;

use crate::cli::{SetsArgs, SetsFormat};
use crate::ctx::Ctx;
use crate::exit::{FORGE, OK, USAGE, WithCode, fail};
use crate::forge::forge_from_env;
use crate::output::{BOLD, DIM, paint};
use crate::reconcile::decide::{Decision, LABEL_FAILED, decide};
use crate::reconcile::observe::{BaseState, branch_groups, branch_name, fetch, observe, open_sets};
use crate::reconcile::{bot_identity, temp_root};

#[derive(Debug, Serialize)]
struct SetRow {
    set: String,
    branch: String,
    documents: Vec<String>,
    updates: Vec<UpdateRow>,
    pr: Option<PrRow>,
    status: String,
}

#[derive(Debug, Serialize)]
struct UpdateRow {
    sha: String,
    subject: String,
}

#[derive(Debug, Serialize)]
struct PrRow {
    number: u64,
    url: String,
    merge_state: Option<String>,
}

pub fn run(ctx: &Ctx, args: SetsArgs) -> anyhow::Result<u8> {
    let local = ctx.load()?;
    crate::reconcile::require_full_history(local.require_git()?)?;
    let tmp = temp_root();
    std::fs::create_dir_all(tmp.join("empty-hooks"))?;
    // Read-only, but it creates a worktree of the base: no hooks or filters run.
    let git = local.require_git()?.hardened(&tmp.join("empty-hooks"));
    let cfg = &local.ws.config;
    let prefix = cfg.github.branch_prefix.clone();
    if prefix.trim().is_empty() {
        return Err(fail(USAGE, "github.branch_prefix must not be empty"));
    }
    let forge = forge_from_env(&git).code(FORGE)?;
    let base = if cfg.github.base.is_empty() {
        forge.default_branch().code(FORGE)?
    } else {
        cfg.github.base.clone()
    };
    fetch(&git, forge.as_ref(), &args.remote, &base, &prefix).code(FORGE)?;
    let b_sha = git
        .rev_parse(&format!("refs/remotes/{}/{base}", args.remote))?
        .ok_or_else(|| fail(FORGE, format!("{}/{base} not found", args.remote)))?;
    let spec_prefix = local.ws.roots.spec_prefix.clone();
    let mut base_state = BaseState::load(&git, &b_sha, &spec_prefix, &tmp, "sets-base")?;
    let bcfg = base_state.config().clone();
    let (_, bot_email) = bot_identity(&bcfg, forge.as_ref())?;
    let branches = branch_groups(&git, &args.remote, &prefix)?;
    let open = open_sets(
        &git,
        forge.as_ref(),
        &branches,
        &args.remote,
        &b_sha,
        &bot_email,
    )
    .code(FORGE)?;
    base_state.assign(&git, &open)?;
    let mut keys: BTreeSet<String> = base_state.keys();
    keys.extend(branches.into_keys());

    let mut rows = Vec::new();
    for key in &keys {
        let (o, _) = observe(
            &git,
            forge.as_ref(),
            &base_state,
            &args.remote,
            key,
            &bot_email,
            false,
        )
        .code(FORGE)?;
        let decision = decide(&o, bcfg.github.max_regenerations);
        let set = base_state.sets.get(key);
        let mut documents: Vec<String> = o.desired.keys().cloned().collect();
        if documents.is_empty()
            && let Some(m) = &o.marker
        {
            documents = m.desired.keys().cloned().collect();
        }
        if documents.is_empty() && o.open_pr.is_none() && o.branch_tip.is_none() {
            continue;
        }
        let merge_state = match &o.open_pr {
            Some(pr) => forge.merge_state(pr.number).unwrap_or(None),
            None => None,
        };
        let status = describe(&o, &decision, merge_state.as_deref());
        rows.push(SetRow {
            set: key.clone(),
            branch: branch_name(&prefix, key),
            documents,
            updates: set
                .map(|s| {
                    s.updates
                        .iter()
                        .map(|u| UpdateRow {
                            sha: u.sha.clone(),
                            subject: u.subject.clone(),
                        })
                        .collect()
                })
                .unwrap_or_default(),
            pr: o.open_pr.as_ref().map(|p| PrRow {
                number: p.number,
                url: p.url.clone(),
                merge_state,
            }),
            status,
        });
    }

    drop(base_state);
    let _ = std::fs::remove_dir_all(&tmp);
    match args.format {
        SetsFormat::Json => {
            anstream::println!("{}", serde_json::to_string_pretty(&rows)?);
        }
        SetsFormat::Text => {
            if rows.is_empty() {
                anstream::println!("No change sets: nothing is pending on `{base}`.");
            }
            for r in &rows {
                let pr = match &r.pr {
                    Some(p) => format!("#{} ", p.number),
                    None => String::new(),
                };
                anstream::println!("{} {}{}", paint(BOLD, &r.set), pr, r.status);
                let shown: Vec<&str> = r.documents.iter().take(8).map(String::as_str).collect();
                let more = r.documents.len().saturating_sub(shown.len());
                anstream::println!(
                    "  {}{}",
                    shown.join(", "),
                    if more > 0 {
                        format!(" (+{more} more)")
                    } else {
                        String::new()
                    }
                );
                if !r.updates.is_empty() {
                    let ups: Vec<String> = r
                        .updates
                        .iter()
                        .map(|u| u.sha[..7.min(u.sha.len())].to_string())
                        .collect();
                    anstream::println!(
                        "  {}",
                        paint(DIM, format!("spec updates: {}", ups.join(" ")))
                    );
                }
                if let Some(p) = &r.pr {
                    anstream::println!("  {}", paint(DIM, &p.url));
                }
            }
        }
    }
    Ok(OK)
}

/// A one-line merge status for a change set.
fn describe(
    o: &crate::reconcile::decide::Observation,
    d: &Decision,
    merge_state: Option<&str>,
) -> String {
    let failed = o
        .open_pr
        .as_ref()
        .is_some_and(|p| p.labels.iter().any(|l| l == LABEL_FAILED));
    match (&o.open_pr, d) {
        (Some(_), Decision::Absorbed { pr, .. }) => format!("closing: combined into #{pr}"),
        (Some(_), Decision::Hold(why)) => format!("held: {why}"),
        (Some(_), Decision::Close) => "superseded: closing (nothing pending)".into(),
        (Some(_), Decision::Stack) => "open: new spec changes waiting to be stacked".into(),
        (Some(_), Decision::Regenerate { .. }) => "open: will be rebuilt from the base".into(),
        (Some(_), _) if failed => "open: the last implementation attempt failed".into(),
        (Some(_), _) => match merge_state {
            Some("clean") => "open: ready to merge".into(),
            Some("dirty") => "open: has conflicts with the base".into(),
            Some("blocked") => "open: waiting on reviews or checks".into(),
            Some("unstable") => "open: checks failing".into(),
            Some("behind") => "open: behind the base".into(),
            Some("draft") => "open: draft".into(),
            _ => "open: in review".into(),
        },
        (None, Decision::Nothing(why)) => format!("not implementing: {why}"),
        (None, Decision::OpenPr) => "branch pushed; PR not open yet".into(),
        (None, Decision::DeleteBranch) => "leftover branch (cleaned up next run)".into(),
        (None, _) => "pending: waiting to be implemented".into(),
    }
}
