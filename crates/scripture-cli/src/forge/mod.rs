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
    /// The head commit when last seen (for a merged PR: the commit that was merged).
    #[serde(default)]
    pub head_sha: String,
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
    /// The PR's merge state as the forge reports it (GitHub's `mergeable_state`:
    /// `clean`, `blocked`, `dirty`, `unstable`, `behind`, `draft`, …), if known.
    fn merge_state(&self, number: u64) -> anyhow::Result<Option<String>>;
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

/// A forge that refuses to send any title, body or comment containing one of `secrets`
/// (sync model §8.7). Every forge write in `publish` and `apply --pr` goes through it.
pub struct Scanning<'a> {
    inner: &'a dyn Forge,
    secrets: Vec<String>,
}

impl<'a> Scanning<'a> {
    pub fn new(inner: &'a dyn Forge, extra: Vec<String>) -> Self {
        let mut secrets = inner.secrets();
        secrets.extend(extra);
        secrets.sort();
        secrets.dedup();
        Scanning { inner, secrets }
    }

    fn check(&self, texts: &[&str]) -> anyhow::Result<()> {
        if texts
            .iter()
            .any(|t| crate::sanitize::contains_secret(t, &self.secrets))
        {
            anyhow::bail!("refusing to send text that contains a credential");
        }
        Ok(())
    }
}

impl Forge for Scanning<'_> {
    fn default_branch(&self) -> anyhow::Result<String> {
        self.inner.default_branch()
    }
    fn find_open_pr(&self, head: &str) -> anyhow::Result<Option<PullRequest>> {
        self.inner.find_open_pr(head)
    }
    fn closed_prs(&self, head: &str) -> anyhow::Result<Vec<PullRequest>> {
        self.inner.closed_prs(head)
    }
    fn create_pr(&self, pr: &NewPullRequest) -> anyhow::Result<PullRequest> {
        self.check(&[&pr.title, &pr.body, &pr.head])?;
        self.inner.create_pr(pr)
    }
    fn update_pr(
        &self,
        number: u64,
        title: Option<&str>,
        body: Option<&str>,
        close: bool,
    ) -> anyhow::Result<()> {
        self.check(&[title.unwrap_or(""), body.unwrap_or("")])?;
        self.inner.update_pr(number, title, body, close)
    }
    fn add_labels(&self, number: u64, labels: &[String]) -> anyhow::Result<()> {
        self.inner.add_labels(number, labels)
    }
    fn remove_label(&self, number: u64, label: &str) -> anyhow::Result<()> {
        self.inner.remove_label(number, label)
    }
    fn comment(&self, number: u64, body: &str) -> anyhow::Result<()> {
        self.check(&[body])?;
        self.inner.comment(number, body)
    }
    fn list_comments(&self, number: u64) -> anyhow::Result<Vec<String>> {
        self.inner.list_comments(number)
    }
    fn request_reviewers(&self, number: u64, users: &[String]) -> anyhow::Result<()> {
        self.inner.request_reviewers(number, users)
    }
    fn user_id(&self, login: &str) -> anyhow::Result<Option<u64>> {
        self.inner.user_id(login)
    }
    fn merge_state(&self, number: u64) -> anyhow::Result<Option<String>> {
        self.inner.merge_state(number)
    }
    fn file_url(&self, rev: &str, path: &str) -> String {
        self.inner.file_url(rev, path)
    }
    fn git_auth_env(&self) -> Vec<(String, String)> {
        self.inner.git_auth_env()
    }
    fn secrets(&self) -> Vec<String> {
        self.secrets.clone()
    }
}

/// Pushes the current branch and opens a PR for a local `apply --pr`. `git` must be
/// hardened (it runs after the agent); `since` is the commit the apply started from,
/// so everything pushed is scanned for credentials first.
pub fn open_apply_pr(
    git: &Git,
    loaded: &Loaded,
    branch: &str,
    since: &str,
    changes: &[scripture_core::status::Change],
    report: &crate::transaction::RunReport,
) -> anyhow::Result<String> {
    anyhow::ensure!(git.is_hardened(), "open_apply_pr needs a hardened git");
    let inner = forge_from_env(git)?;
    let forge = Scanning::new(
        inner.as_ref(),
        crate::env::secret_values(&loaded.ws.config.agent),
    );
    let secrets = forge.secrets();
    let from = git.tree_of(since)?;
    let to = git.tree_of("HEAD")?;
    if let Some(path) = crate::sanitize::tree_leak(
        git,
        &from,
        &to,
        &secrets,
        crate::reconcile::publish::MAX_CHANGED_FILES,
    )? {
        anyhow::bail!(
            "refusing to push: {path} contains a credential value. The commit is local only; amend it before pushing"
        );
    }
    git.run_env(
        &[
            "push",
            "--quiet",
            "--no-verify",
            "--set-upstream",
            "origin",
            branch,
        ],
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
        &forge,
        "HEAD",
        "local",
        changes,
        &[],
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
