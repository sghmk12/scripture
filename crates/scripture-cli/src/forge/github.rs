//! GitHub REST v3 forge (scripture/cli/forge/github.md).

use std::time::Duration;

use anyhow::{Context as _, anyhow, bail};
use scripture_core::git::Git;
use serde_json::{Value, json};

use super::{Forge, NewPullRequest, PullRequest};

pub struct GitHub {
    agent: ureq::Agent,
    api: String,
    host: String,
    owner: String,
    repo: String,
    token: String,
}

/// (host, owner, repo) from a remote URL: https, ssh:// or scp-like, with or without `.git`.
pub fn parse_remote(url: &str) -> Option<(String, String, String)> {
    let url = url.trim();
    let rest = if let Some(r) = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
    {
        let r = r.split_once('@').map(|(_, r)| r).unwrap_or(r); // strip credentials
        r.to_string()
    } else if let Some(r) = url.strip_prefix("ssh://") {
        let r = r.split_once('@').map(|(_, r)| r).unwrap_or(r);
        // host[:port]/owner/repo
        let (hostport, path) = r.split_once('/')?;
        let host = hostport.split(':').next()?;
        format!("{host}/{path}")
    } else if let Some((user_host, path)) = url.split_once(':') {
        let host = user_host
            .split_once('@')
            .map(|(_, h)| h)
            .unwrap_or(user_host);
        if host.contains('/') {
            return None;
        }
        format!("{host}/{path}")
    } else {
        return None;
    };
    let mut parts = rest.trim_end_matches('/').splitn(3, '/');
    let host = parts.next()?.to_string();
    let owner = parts.next()?.to_string();
    let repo = parts.next()?.trim_end_matches(".git").to_string();
    if host.is_empty() || owner.is_empty() || repo.is_empty() || repo.contains('/') {
        return None;
    }
    Some((host, owner, repo))
}

/// The REST API base for a host.
pub fn api_base(host: &str) -> String {
    if host == "github.com" {
        "https://api.github.com".into()
    } else {
        format!("https://{host}/api/v3")
    }
}

fn gh_token(host: &str) -> Option<String> {
    let out = std::process::Command::new("gh")
        .args(["auth", "token", "--hostname", host])
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
        .filter(|t| !t.is_empty())
}

impl GitHub {
    pub fn from_env(git: &Git) -> anyhow::Result<GitHub> {
        let remote = git.remote_url("origin")?.unwrap_or_default();
        let parsed = parse_remote(&remote);
        let (owner, repo) = match std::env::var("GITHUB_REPOSITORY") {
            Ok(slug) if slug.contains('/') => {
                let (o, r) = slug.split_once('/').unwrap();
                (o.to_string(), r.to_string())
            }
            _ => {
                let (_, o, r) = parsed.clone().ok_or_else(|| anyhow!("can't determine the GitHub repository from the `origin` remote ({remote:?}); set GITHUB_REPOSITORY"))?;
                (o, r)
            }
        };
        let host = match std::env::var("GITHUB_SERVER_URL") {
            Ok(u) if !u.is_empty() => u
                .trim_start_matches("https://")
                .trim_start_matches("http://")
                .trim_end_matches('/')
                .to_string(),
            _ => parsed
                .map(|(h, _, _)| h)
                .unwrap_or_else(|| "github.com".into()),
        };
        let api = std::env::var("GITHUB_API_URL")
            .ok()
            .filter(|u| !u.is_empty())
            .unwrap_or_else(|| api_base(&host));
        let token = ["SCRIPTURE_GITHUB_TOKEN", "GITHUB_TOKEN", "GH_TOKEN"]
            .iter()
            .find_map(|k| std::env::var(k).ok().filter(|t| !t.is_empty()))
            .or_else(|| gh_token(&host))
            .ok_or_else(|| anyhow!("no GitHub token: set SCRIPTURE_GITHUB_TOKEN (or GITHUB_TOKEN / GH_TOKEN), or log in with `gh auth login`"))?;
        Ok(GitHub::new(api, host, owner, repo, token))
    }

    pub fn new(api: String, host: String, owner: String, repo: String, token: String) -> GitHub {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(60)))
            .build()
            .into();
        GitHub {
            agent,
            api: api.trim_end_matches('/').to_string(),
            host,
            owner,
            repo,
            token,
        }
    }

    fn url(&self, path: &str) -> String {
        if path.starts_with("http") {
            path.to_string()
        } else {
            format!("{}{path}", self.api)
        }
    }

    fn repo_path(&self, rest: &str) -> String {
        format!("/repos/{}/{}{rest}", self.owner, self.repo)
    }

    /// Sends a request. GETs are retried on secondary rate limits and 5xx; writes are
    /// never retried blindly. Returns (status, body, next-page URL).
    fn send(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
    ) -> anyhow::Result<(u16, Value, Option<String>)> {
        let url = self.url(path);
        let mut attempts = 0;
        loop {
            attempts += 1;
            let auth = format!("Bearer {}", self.token);
            let ua = format!("scripture/{}", scripture_core::VERSION);
            let result = match method {
                "GET" => self
                    .agent
                    .get(&url)
                    .header("Authorization", &auth)
                    .header("Accept", "application/vnd.github+json")
                    .header("X-GitHub-Api-Version", "2022-11-28")
                    .header("User-Agent", &ua)
                    .call(),
                "DELETE" => self
                    .agent
                    .delete(&url)
                    .header("Authorization", &auth)
                    .header("Accept", "application/vnd.github+json")
                    .header("X-GitHub-Api-Version", "2022-11-28")
                    .header("User-Agent", &ua)
                    .call(),
                "POST" => self
                    .agent
                    .post(&url)
                    .header("Authorization", &auth)
                    .header("Accept", "application/vnd.github+json")
                    .header("X-GitHub-Api-Version", "2022-11-28")
                    .header("User-Agent", &ua)
                    .send_json(body.cloned().unwrap_or(Value::Null)),
                "PATCH" => self
                    .agent
                    .patch(&url)
                    .header("Authorization", &auth)
                    .header("Accept", "application/vnd.github+json")
                    .header("X-GitHub-Api-Version", "2022-11-28")
                    .header("User-Agent", &ua)
                    .send_json(body.cloned().unwrap_or(Value::Null)),
                other => bail!("unsupported method {other}"),
            };
            let mut resp = match result {
                Ok(r) => r,
                Err(e) if method == "GET" && attempts < 3 => {
                    std::thread::sleep(Duration::from_secs(2 * attempts));
                    let _ = e;
                    continue;
                }
                Err(e) => return Err(anyhow!("{method} {path} failed: {e}")),
            };
            let status = resp.status().as_u16();
            let header = |name: &str| {
                resp.headers()
                    .get(name)
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_string)
            };
            let retry_after = header("retry-after").and_then(|v| v.parse::<u64>().ok());
            let remaining = header("x-ratelimit-remaining");
            let reset = header("x-ratelimit-reset");
            let next = header("link").and_then(|l| next_link(&l));
            let text = resp.body_mut().read_to_string().unwrap_or_default();
            let value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
            if (status == 403 || status == 429)
                && retry_after.is_some()
                && method == "GET"
                && attempts <= 3
            {
                std::thread::sleep(Duration::from_secs(retry_after.unwrap_or(1).min(60)));
                continue;
            }
            if (status == 403 || status == 429) && remaining.as_deref() == Some("0") {
                bail!(
                    "GitHub rate limit exhausted for {method} {path}; it resets at unix time {}",
                    reset.unwrap_or_default()
                );
            }
            if status >= 500 && method == "GET" && attempts < 3 {
                std::thread::sleep(Duration::from_secs(2 * attempts));
                continue;
            }
            return Ok((status, value, next));
        }
    }

    fn ok(&self, method: &str, path: &str, body: Option<&Value>) -> anyhow::Result<Value> {
        let (status, value, _) = self.send(method, path, body)?;
        if !(200..300).contains(&status) {
            let msg = value.get("message").and_then(|m| m.as_str()).unwrap_or("");
            bail!("GitHub {method} {path} returned {status}: {msg}");
        }
        Ok(value)
    }

    fn get_all(&self, path: &str) -> anyhow::Result<Vec<Value>> {
        let mut out = Vec::new();
        let mut next = Some(path.to_string());
        let mut pages = 0;
        while let Some(p) = next {
            pages += 1;
            if pages > 50 {
                break;
            }
            let (status, value, n) = self.send("GET", &p, None)?;
            if !(200..300).contains(&status) {
                let msg = value.get("message").and_then(|m| m.as_str()).unwrap_or("");
                bail!("GitHub GET {p} returned {status}: {msg}");
            }
            if let Some(items) = value.as_array() {
                out.extend(items.iter().cloned());
            }
            next = n;
        }
        Ok(out)
    }

    fn pulls(&self, state: &str, head: &str) -> anyhow::Result<Vec<PullRequest>> {
        let path = self.repo_path(&format!(
            "/pulls?state={state}&head={}:{}&per_page=100",
            self.owner,
            encode(head)
        ));
        Ok(self.get_all(&path)?.iter().filter_map(parse_pr).collect())
    }

    fn ensure_label(&self, name: &str) -> anyhow::Result<()> {
        let color = if name.contains("failed") || name.contains("removal") {
            "d73a4a"
        } else if name.contains("attention") {
            "fbca04"
        } else {
            "5319e7"
        };
        let (status, value, _) = self.send(
            "POST",
            &self.repo_path("/labels"),
            Some(&json!({"name": name, "color": color})),
        )?;
        if (200..300).contains(&status) || status == 422 {
            return Ok(());
        }
        bail!(
            "could not create label {name}: {status} {}",
            value.get("message").and_then(|m| m.as_str()).unwrap_or("")
        )
    }
}

fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// The `rel="next"` URL of a `Link` header.
pub fn next_link(link: &str) -> Option<String> {
    link.split(',').find_map(|part| {
        let (url, rel) = part.split_once(';')?;
        rel.contains("rel=\"next\"").then(|| {
            url.trim()
                .trim_start_matches('<')
                .trim_end_matches('>')
                .to_string()
        })
    })
}

fn parse_pr(v: &Value) -> Option<PullRequest> {
    Some(PullRequest {
        number: v.get("number")?.as_u64()?,
        url: v
            .get("html_url")
            .and_then(|u| u.as_str())
            .unwrap_or_default()
            .to_string(),
        head: v
            .pointer("/head/ref")
            .and_then(|u| u.as_str())
            .unwrap_or_default()
            .to_string(),
        head_sha: v
            .pointer("/head/sha")
            .and_then(|u| u.as_str())
            .unwrap_or_default()
            .to_string(),
        base: v
            .pointer("/base/ref")
            .and_then(|u| u.as_str())
            .unwrap_or_default()
            .to_string(),
        title: v
            .get("title")
            .and_then(|u| u.as_str())
            .unwrap_or_default()
            .to_string(),
        body: v
            .get("body")
            .and_then(|u| u.as_str())
            .unwrap_or_default()
            .to_string(),
        open: v.get("state").and_then(|s| s.as_str()) == Some("open"),
        merged: v.get("merged_at").is_some_and(|m| !m.is_null()),
        closed_at: v
            .get("closed_at")
            .and_then(|c| c.as_str())
            .map(str::to_string),
        labels: v
            .get("labels")
            .and_then(|l| l.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|l| l.get("name").and_then(|n| n.as_str()).map(str::to_string))
                    .collect()
            })
            .unwrap_or_default(),
    })
}

impl Forge for GitHub {
    fn default_branch(&self) -> anyhow::Result<String> {
        let v = self.ok("GET", &self.repo_path(""), None)?;
        v.get("default_branch")
            .and_then(|b| b.as_str())
            .map(str::to_string)
            .context("repository has no default_branch")
    }

    fn find_open_pr(&self, head: &str) -> anyhow::Result<Option<PullRequest>> {
        Ok(self.pulls("open", head)?.into_iter().next())
    }

    fn closed_prs(&self, head: &str) -> anyhow::Result<Vec<PullRequest>> {
        let mut v = self.pulls("closed", head)?;
        v.sort_by(|a, b| b.closed_at.cmp(&a.closed_at));
        Ok(v)
    }

    fn create_pr(&self, pr: &NewPullRequest) -> anyhow::Result<PullRequest> {
        let body = json!({"title": pr.title, "head": pr.head, "base": pr.base, "body": pr.body});
        let (status, value, _) = self.send("POST", &self.repo_path("/pulls"), Some(&body))?;
        if (200..300).contains(&status) {
            return parse_pr(&value).context("unexpected create-PR response");
        }
        // Never retry blindly: if it already exists, use it.
        if status == 422
            && let Some(existing) = self.find_open_pr(&pr.head)?
        {
            return Ok(existing);
        }
        bail!(
            "GitHub POST /pulls returned {status}: {}",
            value.get("message").and_then(|m| m.as_str()).unwrap_or("")
        )
    }

    fn update_pr(
        &self,
        number: u64,
        title: Option<&str>,
        body: Option<&str>,
        close: bool,
    ) -> anyhow::Result<()> {
        let mut v = serde_json::Map::new();
        if let Some(t) = title {
            v.insert("title".into(), json!(t));
        }
        if let Some(b) = body {
            v.insert("body".into(), json!(b));
        }
        if close {
            v.insert("state".into(), json!("closed"));
        }
        self.ok(
            "PATCH",
            &self.repo_path(&format!("/pulls/{number}")),
            Some(&Value::Object(v)),
        )?;
        Ok(())
    }

    fn add_labels(&self, number: u64, labels: &[String]) -> anyhow::Result<()> {
        if labels.is_empty() {
            return Ok(());
        }
        for l in labels {
            self.ensure_label(l)?;
        }
        self.ok(
            "POST",
            &self.repo_path(&format!("/issues/{number}/labels")),
            Some(&json!({"labels": labels})),
        )?;
        Ok(())
    }

    fn remove_label(&self, number: u64, label: &str) -> anyhow::Result<()> {
        let (status, value, _) = self.send(
            "DELETE",
            &self.repo_path(&format!("/issues/{number}/labels/{}", encode(label))),
            None,
        )?;
        if (200..300).contains(&status) || status == 404 {
            return Ok(());
        }
        bail!(
            "could not remove label {label}: {status} {}",
            value.get("message").and_then(|m| m.as_str()).unwrap_or("")
        )
    }

    fn comment(&self, number: u64, body: &str) -> anyhow::Result<()> {
        self.ok(
            "POST",
            &self.repo_path(&format!("/issues/{number}/comments")),
            Some(&json!({"body": body})),
        )?;
        Ok(())
    }

    fn list_comments(&self, number: u64) -> anyhow::Result<Vec<String>> {
        Ok(self
            .get_all(&self.repo_path(&format!("/issues/{number}/comments?per_page=100")))?
            .iter()
            .filter_map(|c| c.get("body").and_then(|b| b.as_str()).map(str::to_string))
            .collect())
    }

    fn request_reviewers(&self, number: u64, users: &[String]) -> anyhow::Result<()> {
        let (status, _, _) = self.send(
            "POST",
            &self.repo_path(&format!("/pulls/{number}/requested_reviewers")),
            Some(&json!({"reviewers": users})),
        )?;
        if (200..300).contains(&status) || status == 422 {
            return Ok(());
        }
        bail!("could not request reviewers ({status})")
    }

    fn user_id(&self, login: &str) -> anyhow::Result<Option<u64>> {
        let (status, v, _) = self.send("GET", &format!("/users/{}", encode(login)), None)?;
        if status == 404 {
            return Ok(None);
        }
        Ok(v.get("id").and_then(|i| i.as_u64()))
    }

    fn merge_state(&self, number: u64) -> anyhow::Result<Option<String>> {
        let (status, v, _) =
            self.send("GET", &self.repo_path(&format!("/pulls/{number}")), None)?;
        if status == 404 {
            return Ok(None);
        }
        if v.get("draft").and_then(|d| d.as_bool()) == Some(true) {
            return Ok(Some("draft".into()));
        }
        Ok(v.get("mergeable_state")
            .and_then(|m| m.as_str())
            .map(str::to_string))
    }

    fn file_url(&self, rev: &str, path: &str) -> String {
        format!(
            "https://{}/{}/{}/blob/{rev}/{path}",
            self.host, self.owner, self.repo
        )
    }

    fn git_auth_env(&self) -> Vec<(String, String)> {
        let basic = crate::sanitize::base64(format!("x-access-token:{}", self.token).as_bytes());
        vec![
            ("GIT_CONFIG_COUNT".into(), "1".into()),
            (
                "GIT_CONFIG_KEY_0".into(),
                format!("http.https://{}/.extraheader", self.host),
            ),
            (
                "GIT_CONFIG_VALUE_0".into(),
                format!("AUTHORIZATION: basic {basic}"),
            ),
        ]
    }

    fn secrets(&self) -> Vec<String> {
        vec![self.token.clone()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;

    #[test]
    fn parses_remotes() {
        let want = Some((
            "github.com".to_string(),
            "sghmk12".to_string(),
            "scripture".to_string(),
        ));
        assert_eq!(
            parse_remote("https://github.com/sghmk12/scripture.git"),
            want
        );
        assert_eq!(
            parse_remote("https://x-access-token:abc@github.com/sghmk12/scripture"),
            want
        );
        assert_eq!(parse_remote("git@github.com:sghmk12/scripture.git"), want);
        assert_eq!(
            parse_remote("ssh://git@github.com:22/sghmk12/scripture.git"),
            want
        );
        assert_eq!(parse_remote("git@ghe.corp:team/app").unwrap().0, "ghe.corp");
        assert_eq!(parse_remote("/local/path"), None);
        assert_eq!(api_base("ghe.corp"), "https://ghe.corp/api/v3");
    }

    #[test]
    fn link_headers() {
        let l = r#"<https://api.github.com/x?page=2>; rel="next", <https://api.github.com/x?page=5>; rel="last""#;
        assert_eq!(
            next_link(l).as_deref(),
            Some("https://api.github.com/x?page=2")
        );
        assert_eq!(next_link(r#"<https://a>; rel="prev""#), None);
    }

    type Canned = (u16, Vec<(&'static str, String)>, String);

    /// A one-request-per-connection HTTP mock that serves canned responses in order and
    /// records request lines.
    fn mock(responses: Vec<Canned>) -> (String, std::sync::mpsc::Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = format!("http://{}", listener.local_addr().unwrap());
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for (status, headers, body) in responses {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let mut len = 0usize;
                loop {
                    let mut h = String::new();
                    reader.read_line(&mut h).unwrap();
                    if h == "\r\n" || h.is_empty() {
                        break;
                    }
                    if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap_or(0);
                    }
                }
                let mut buf = vec![0; len];
                reader.read_exact(&mut buf).unwrap();
                let _ = tx.send(format!("{} {}", line.trim(), String::from_utf8_lossy(&buf)));
                let extra: String = headers
                    .iter()
                    .map(|(k, v)| format!("{k}: {v}\r\n"))
                    .collect();
                let resp = format!(
                    "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n{extra}\r\n{body}",
                    body.len()
                );
                stream.write_all(resp.as_bytes()).unwrap();
            }
        });
        (addr, rx)
    }

    fn gh(api: &str) -> GitHub {
        GitHub::new(
            api.into(),
            "github.com".into(),
            "acme".into(),
            "repo".into(),
            "tok".into(),
        )
    }

    #[test]
    fn paginates_and_parses_prs() {
        let page1 = r#"[{"number":1,"state":"closed","head":{"ref":"scripture/sync/a"},"base":{"ref":"main"},"closed_at":"2026-01-01T00:00:00Z","merged_at":null,"labels":[{"name":"scripture"}]}]"#;
        let page2 = r#"[{"number":2,"state":"closed","head":{"ref":"scripture/sync/a"},"base":{"ref":"main"},"closed_at":"2026-02-01T00:00:00Z","merged_at":"2026-02-01T00:00:00Z","labels":[]}]"#;
        let (api, rx) = mock(vec![
            (
                200,
                vec![(
                    "link",
                    r#"</repos/acme/repo/pulls?page=2>; rel="next""#.to_string(),
                )],
                page1.to_string(),
            ),
            (200, vec![], page2.to_string()),
        ]);
        let prs = gh(&api).closed_prs("scripture/sync/a").unwrap();
        assert_eq!(
            prs.iter().map(|p| p.number).collect::<Vec<_>>(),
            vec![2, 1],
            "most recently closed first"
        );
        assert!(prs[0].merged && !prs[1].merged);
        assert_eq!(prs[1].labels, vec!["scripture"]);
        let reqs: Vec<String> = rx.iter().take(2).collect();
        assert!(
            reqs[0]
                .starts_with("GET /repos/acme/repo/pulls?state=closed&head=acme:scripture/sync/a"),
            "{}",
            reqs[0]
        );
        assert!(reqs[1].starts_with("GET /repos/acme/repo/pulls?page=2"));
    }

    #[test]
    fn retries_get_on_retry_after_but_never_blindly_retries_posts() {
        let (api, rx) = mock(vec![
            (429, vec![("retry-after", "0".into())], "{}".into()),
            (200, vec![], r#"{"default_branch":"trunk"}"#.into()),
        ]);
        assert_eq!(gh(&api).default_branch().unwrap(), "trunk");
        assert_eq!(rx.iter().take(2).count(), 2);

        let (api, rx) = mock(vec![(502, vec![], r#"{"message":"bad gateway"}"#.into())]);
        let err = gh(&api).comment(1, "hi").unwrap_err().to_string();
        assert!(err.contains("502"), "{err}");
        assert_eq!(rx.iter().count(), 1, "POST must not be retried");
    }

    #[test]
    fn create_pr_reuses_an_existing_pr_on_422() {
        let (api, _rx) = mock(vec![
            (422, vec![], r#"{"message":"A pull request already exists"}"#.into()),
            (200, vec![], r#"[{"number":7,"state":"open","head":{"ref":"scripture/sync/a"},"base":{"ref":"main"},"labels":[]}]"#.into()),
        ]);
        let pr = gh(&api)
            .create_pr(&NewPullRequest {
                title: "t".into(),
                head: "scripture/sync/a".into(),
                base: "main".into(),
                body: "b".into(),
            })
            .unwrap();
        assert_eq!(pr.number, 7);
    }

    #[test]
    fn labels_are_created_when_missing() {
        let (api, rx) = mock(vec![
            (422, vec![], r#"{"message":"already_exists"}"#.into()),
            (200, vec![], "[]".into()),
        ]);
        gh(&api).add_labels(3, &["scripture".into()]).unwrap();
        let reqs: Vec<String> = rx.iter().take(2).collect();
        assert!(reqs[0].starts_with("POST /repos/acme/repo/labels"));
        assert!(reqs[1].starts_with("POST /repos/acme/repo/issues/3/labels"));
    }

    #[test]
    fn auth_env_scopes_the_header_to_the_host() {
        let env = gh("http://x").git_auth_env();
        assert_eq!(env[1].1, "http.https://github.com/.extraheader");
        assert!(env[2].1.starts_with("AUTHORIZATION: basic "));
    }
}
