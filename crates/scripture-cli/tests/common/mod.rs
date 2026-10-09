//! Shared helpers for integration tests: temp git repos, the `scripture` binary, fake
//! agents and a fake forge.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

pub struct Repo {
    pub dir: tempfile::TempDir,
    pub home: tempfile::TempDir,
}

pub fn git_in(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

impl Repo {
    /// A fresh repository with an initial commit and user identity configured.
    pub fn new() -> Repo {
        let dir = tempfile::tempdir().unwrap();
        let home = tempfile::tempdir().unwrap();
        let r = Repo { dir, home };
        r.git(&["init", "-q", "-b", "main"]);
        r.git(&["config", "user.email", "dev@example.com"]);
        r.git(&["config", "user.name", "Dev"]);
        r.git(&["config", "commit.gpgsign", "false"]);
        r.write("src/lib.txt", "base\n");
        r.git(&["add", "-A"]);
        r.git(&["commit", "-q", "-m", "init"]);
        r
    }

    pub fn path(&self) -> &Path {
        self.dir.path()
    }

    pub fn git(&self, args: &[&str]) -> String {
        git_in(self.path(), args)
    }

    pub fn write(&self, rel: &str, text: &str) {
        let p = self.path().join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    pub fn read(&self, rel: &str) -> String {
        std::fs::read_to_string(self.path().join(rel)).unwrap_or_default()
    }

    pub fn commit_all(&self, msg: &str) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", msg]);
    }

    /// Runs `scripture` in the repo with an isolated environment.
    pub fn scripture(&self, args: &[&str]) -> Output {
        self.scripture_env(args, &[])
    }

    pub fn scripture_env(&self, args: &[&str], env: &[(&str, &str)]) -> Output {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_scripture"));
        cmd.args(args)
            .current_dir(self.path())
            .env_remove("GITHUB_TOKEN")
            .env_remove("GH_TOKEN")
            .env_remove("SCRIPTURE_GITHUB_TOKEN")
            .env_remove("GITHUB_STEP_SUMMARY")
            .env("XDG_STATE_HOME", self.home.path().join("state"))
            .env("RUNNER_TEMP", self.home.path().join("runner"))
            .env("NO_COLOR", "1")
            .env("GIT_CONFIG_NOSYSTEM", "1");
        for (k, v) in env {
            cmd.env(k, v);
        }
        cmd.output().unwrap()
    }

    /// Initialises a workspace whose agent is the given fake-agent script.
    pub fn init_with_agent(&self, agent: &str, verify: &[&str]) {
        let out = self.scripture(&["init"]);
        assert!(
            out.status.success(),
            "init failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let script = self.home.path().join("agent.sh");
        std::fs::write(&script, agent).unwrap();
        let verify: Vec<String> = verify.iter().map(|v| format!("{v:?}")).collect();
        let cfg = format!(
            "version = 1\ncode_root = \"..\"\n\n[agent]\nrunner = \"command\"\nfix_attempts = 1\n\n[agent.command]\nargv = [\"sh\", {script:?}, \"{{report_file}}\", \"{{prompt_file}}\"]\n\n[verify]\ncommands = [{}]\n",
            verify.join(", "),
            script = script.display().to_string()
        );
        self.write("scripture/scripture.toml", &cfg);
        self.commit_all("scripture init");
    }
}

pub fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

pub fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

pub fn code(o: &Output) -> i32 {
    o.status.code().unwrap_or(-1)
}

/// A well-behaved fake agent: implements every entity mentioned in the prompt by
/// writing `src/<id>.txt` and reporting it.
pub const GOOD_AGENT: &str = r#"
report="$1"; prompt="$2"
ids=$(grep -E '^### [0-9]+\. (added|modified|renamed)' "$prompt" | sed -E 's/.*`([^`]+)`.*/\1/' | sort -u)
entries=""
for id in $ids; do
  f="src/$(echo "$id" | tr '/' '_').txt"
  mkdir -p src
  echo "implements $id" > "$f"
  entries="$entries\"$id\":{\"status\":\"implemented\",\"files\":[\"$f\"]},"
done
entries=$(echo "$entries" | sed 's/,$//')
printf '{"summary":"implemented by the fake agent","entities":{%s}}' "$entries" > "$report"
"#;

pub fn spec_entity(kind: &str, title: &str, body: &str) -> String {
    format!("---\nkind: {kind}\n---\n\n# {title}\n\n{body}\n")
}

pub fn bare_origin(repo: &Repo) -> PathBuf {
    let bare = repo.home.path().join("origin.git");
    git_in(
        repo.home.path(),
        &["init", "-q", "--bare", "-b", "main", bare.to_str().unwrap()],
    );
    repo.git(&["remote", "add", "origin", bare.to_str().unwrap()]);
    repo.git(&["push", "-q", "origin", "main"]);
    bare
}
