//! A JSON-file-backed forge for tests (debug builds only, via `SCRIPTURE_FORGE=fake:<path>`).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::{Forge, NewPullRequest, PullRequest};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FakePr {
    #[serde(flatten)]
    pub pr: PullRequest,
    #[serde(default)]
    pub comments: Vec<String>,
    /// What `merge_state` reports (tests set it).
    #[serde(default)]
    pub merge_state: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FakeState {
    #[serde(default = "main")]
    pub default_branch: String,
    #[serde(default)]
    pub prs: Vec<FakePr>,
    /// Every write, in order (tests assert idempotency on this).
    #[serde(default)]
    pub writes: Vec<String>,
}

fn main() -> String {
    "main".into()
}

impl Default for PullRequest {
    fn default() -> Self {
        PullRequest {
            number: 0,
            url: String::new(),
            head: String::new(),
            head_sha: String::new(),
            base: String::new(),
            title: String::new(),
            body: String::new(),
            open: true,
            merged: false,
            closed_at: None,
            labels: Vec::new(),
        }
    }
}

pub struct FakeForge {
    path: PathBuf,
}

impl FakeForge {
    pub fn open(path: PathBuf) -> anyhow::Result<Self> {
        if !path.exists() {
            std::fs::write(
                &path,
                serde_json::to_string_pretty(&FakeState {
                    default_branch: main(),
                    ..Default::default()
                })?,
            )?;
        }
        Ok(FakeForge { path })
    }

    fn load(&self) -> FakeState {
        std::fs::read_to_string(&self.path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    fn save(&self, s: &FakeState) {
        let _ = std::fs::write(
            &self.path,
            serde_json::to_string_pretty(s).unwrap_or_default(),
        );
    }

    fn write(&self, what: String, f: impl FnOnce(&mut FakeState)) {
        let mut s = self.load();
        f(&mut s);
        s.writes.push(what);
        self.save(&s);
    }
}

impl Forge for FakeForge {
    fn default_branch(&self) -> anyhow::Result<String> {
        Ok(self.load().default_branch)
    }

    fn find_open_pr(&self, head: &str) -> anyhow::Result<Option<PullRequest>> {
        Ok(self
            .load()
            .prs
            .into_iter()
            .map(|p| p.pr)
            .find(|p| p.open && p.head == head))
    }

    fn closed_prs(&self, head: &str) -> anyhow::Result<Vec<PullRequest>> {
        let mut v: Vec<PullRequest> = self
            .load()
            .prs
            .into_iter()
            .map(|p| p.pr)
            .filter(|p| !p.open && p.head == head)
            .collect();
        v.sort_by(|a, b| b.closed_at.cmp(&a.closed_at));
        Ok(v)
    }

    fn create_pr(&self, new: &NewPullRequest) -> anyhow::Result<PullRequest> {
        let mut s = self.load();
        let number = s.prs.iter().map(|p| p.pr.number).max().unwrap_or(0) + 1;
        let pr = PullRequest {
            number,
            url: format!("https://example.test/acme/repo/pull/{number}"),
            head: new.head.clone(),
            base: new.base.clone(),
            title: new.title.clone(),
            body: new.body.clone(),
            ..Default::default()
        };
        s.prs.push(FakePr {
            pr: pr.clone(),
            comments: Vec::new(),
            merge_state: None,
        });
        s.writes.push(format!("create_pr {number} {}", new.head));
        self.save(&s);
        Ok(pr)
    }

    fn update_pr(
        &self,
        number: u64,
        title: Option<&str>,
        body: Option<&str>,
        close: bool,
    ) -> anyhow::Result<()> {
        self.write(format!("update_pr {number} close={close}"), |s| {
            if let Some(p) = s.prs.iter_mut().find(|p| p.pr.number == number) {
                if let Some(t) = title {
                    p.pr.title = t.into();
                }
                if let Some(b) = body {
                    p.pr.body = b.into();
                }
                if close {
                    p.pr.open = false;
                    p.pr.closed_at = Some(crate::rundir::rfc3339_now());
                }
            }
        });
        Ok(())
    }

    fn add_labels(&self, number: u64, labels: &[String]) -> anyhow::Result<()> {
        self.write(format!("add_labels {number} {}", labels.join(",")), |s| {
            if let Some(p) = s.prs.iter_mut().find(|p| p.pr.number == number) {
                for l in labels {
                    if !p.pr.labels.contains(l) {
                        p.pr.labels.push(l.clone());
                    }
                }
            }
        });
        Ok(())
    }

    fn remove_label(&self, number: u64, label: &str) -> anyhow::Result<()> {
        self.write(format!("remove_label {number} {label}"), |s| {
            if let Some(p) = s.prs.iter_mut().find(|p| p.pr.number == number) {
                p.pr.labels.retain(|l| l != label);
            }
        });
        Ok(())
    }

    fn comment(&self, number: u64, body: &str) -> anyhow::Result<()> {
        self.write(format!("comment {number}"), |s| {
            if let Some(p) = s.prs.iter_mut().find(|p| p.pr.number == number) {
                p.comments.push(body.into());
            }
        });
        Ok(())
    }

    fn list_comments(&self, number: u64) -> anyhow::Result<Vec<String>> {
        Ok(self
            .load()
            .prs
            .into_iter()
            .find(|p| p.pr.number == number)
            .map(|p| p.comments)
            .unwrap_or_default())
    }

    fn request_reviewers(&self, number: u64, users: &[String]) -> anyhow::Result<()> {
        self.write(
            format!("request_reviewers {number} {}", users.join(",")),
            |_| {},
        );
        Ok(())
    }

    fn user_id(&self, login: &str) -> anyhow::Result<Option<u64>> {
        // Logins containing "missing" don't exist (tests of strict identity resolution).
        Ok((!login.contains("missing")).then_some(4242))
    }

    fn merge_state(&self, number: u64) -> anyhow::Result<Option<String>> {
        Ok(self
            .load()
            .prs
            .into_iter()
            .find(|p| p.pr.number == number)
            .and_then(|p| p.merge_state))
    }

    fn file_url(&self, rev: &str, path: &str) -> String {
        format!("https://example.test/acme/repo/blob/{rev}/{path}")
    }

    fn git_auth_env(&self) -> Vec<(String, String)> {
        Vec::new()
    }

    fn secrets(&self) -> Vec<String> {
        vec!["fake-forge-secret-token".into()]
    }
}
