//! The seam between Scripture and a code-hosting platform (scripture/cli/forge).

pub mod fake;
pub mod github;

use scripture_core::git::Git;
use serde::{Deserialize, Serialize};

use crate::ctx::Loaded;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRequest {
    pub number: u64,
    pub url: String,
    pub head: String,
    pub base: String,
    pub title: String,
    pub body: String,
    pub open: bool,
    pub merged: bool,
    pub closed_at: Option<String>,
    pub labels: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewPullRequest {
    pub title: String,
    pub head: String,
    pub base: String,
    pub body: String,
}

pub trait Forge {
    fn default_branch(&self) -> anyhow::Result<String>;
    fn find_open_pr(&self, head: &str) -> anyhow::Result<Option<PullRequest>>;
    /// Closed PRs for `head`, most recently closed first.
    fn closed_prs(&self, head: &str) -> anyhow::Result<Vec<PullRequest>>;
    fn create_pr(&self, pr: &NewPullRequest) -> anyhow::Result<PullRequest>;
    fn update_pr(
        &self,
        number: u64,
        title: Option<&str>,
        body: Option<&str>,
        close: bool,
    ) -> anyhow::Result<()>;
    fn add_labels(&self, number: u64, labels: &[String]) -> anyhow::Result<()>;
    fn remove_label(&self, number: u64, label: &str) -> anyhow::Result<()>;
    fn comment(&self, number: u64, body: &str) -> anyhow::Result<()>;
    fn list_comments(&self, number: u64) -> anyhow::Result<Vec<String>>;
    fn request_reviewers(&self, number: u64, users: &[String]) -> anyhow::Result<()>;
    fn user_id(&self, login: &str) -> anyhow::Result<Option<u64>>;
    fn file_url(&self, rev: &str, path: &str) -> String;
    /// Environment for an authenticated `git push`/`fetch` (empty: use git's own auth).
    fn git_auth_env(&self) -> Vec<(String, String)>;
    /// Secret values held by this forge (for outgoing-text scans).
    fn secrets(&self) -> Vec<String>;
}

/// The forge for this repository: the fake forge in debug builds when
/// `SCRIPTURE_FORGE=fake:<path>` is set, else GitHub.
pub fn forge_from_env(git: &Git) -> anyhow::Result<Box<dyn Forge>> {
    if cfg!(debug_assertions)
        && let Ok(spec) = std::env::var("SCRIPTURE_FORGE")
        && let Some(path) = spec.strip_prefix("fake:")
    {
        return Ok(Box::new(fake::FakeForge::open(path.into())?));
    }
    Ok(Box::new(github::GitHub::from_env(git)?))
}

/// Pushes the current branch and opens a PR for a local `apply --pr`.
pub fn open_apply_pr(
    git: &Git,
    loaded: &Loaded,
    branch: &str,
    changes: &[scripture_core::status::Change],
    report: &crate::transaction::RunReport,
) -> anyhow::Result<String> {
    let forge = forge_from_env(git)?;
    git.run_env(
        &["push", "--quiet", "--set-upstream", "origin", branch],
        &forge.git_auth_env(),
    )?;
    let cfg = &loaded.ws.config.github;
    let base = if cfg.base.is_empty() {
        forge.default_branch()?
    } else {
        cfg.base.clone()
    };
    let first = changes
        .first()
        .map(|c| c.id.to_string())
        .unwrap_or_default();
    let title = if changes.len() > 1 {
        format!("scripture: implement {first} (+{} more)", changes.len() - 1)
    } else {
        format!("scripture: implement {first}")
    };
    let body = crate::reconcile::body::render(
        &loaded.ws,
        forge.as_ref(),
        "HEAD",
        "local",
        changes,
        report,
        None,
    );
    let pr = forge.create_pr(&NewPullRequest {
        title,
        head: branch.to_string(),
        base,
        body,
    })?;
    let mut labels = cfg.labels.clone();
    if changes.iter().any(|c| c.is_removal()) {
        labels.push("scripture:removal".into());
    }
    forge.add_labels(pr.number, &labels)?;
    if !cfg.reviewers.is_empty() {
        let _ = forge.request_reviewers(pr.number, &cfg.reviewers);
    }
    Ok(pr.url)
}
