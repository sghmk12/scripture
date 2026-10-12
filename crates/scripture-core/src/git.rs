//! A typed wrapper over the `git` CLI (ADR-0007). This is the only module that spawns
//! `git`.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::Mutex;

use crate::hash::Digest;
use crate::status::BlobSource;

#[derive(Debug, thiserror::Error)]
pub enum GitError {
    #[error("could not run git ({0}); is git installed?")]
    Spawn(std::io::Error),
    #[error("`git {args}` failed: {stderr}")]
    Failed { args: String, stderr: String },
    #[error("git output was not valid UTF-8")]
    Utf8,
}

pub type Result<T> = std::result::Result<T, GitError>;

/// One entry from `git status --porcelain=v1 -z`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusEntry {
    /// Two-letter XY status code (`??` for untracked).
    pub code: String,
    /// Repo-relative path (the new path for renames).
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MergeCheck {
    Clean,
    Conflicts(Vec<String>),
}

/// A git repository (working tree).
#[derive(Debug)]
pub struct Git {
    root: PathBuf,
    git_dir: PathBuf,
    /// When set, every invocation ignores hooks, fsmonitor, replace objects, signing and
    /// global/system config (used for anything that runs after an agent).
    hardened: Option<PathBuf>,
    blob_cache: Mutex<HashMap<Digest, Option<String>>>,
}

impl Clone for Git {
    fn clone(&self) -> Self {
        Git {
            root: self.root.clone(),
            git_dir: self.git_dir.clone(),
            hardened: self.hardened.clone(),
            blob_cache: Mutex::default(),
        }
    }
}

fn base_command(dir: &Path) -> Command {
    let mut cmd = Command::new("git");
    cmd.current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C")
        .args(["-c", "core.quotepath=off", "-c", "color.ui=never"]);
    cmd
}

const NULL_DEVICE: &str = if cfg!(windows) { "NUL" } else { "/dev/null" };

fn run_in(dir: &Path, args: &[&str]) -> Result<Output> {
    let out = base_command(dir)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(GitError::Spawn)?;
    Ok(out)
}

fn check(args: &[&str], out: Output) -> Result<Output> {
    if out.status.success() {
        Ok(out)
    } else {
        Err(GitError::Failed {
            args: args.join(" "),
            stderr: String::from_utf8_lossy(&out.stderr).trim().to_string(),
        })
    }
}

fn stdout_string(out: &Output) -> Result<String> {
    String::from_utf8(out.stdout.clone()).map_err(|_| GitError::Utf8)
}

impl Git {
    /// Finds the repository containing `path`. `Ok(None)` when not in a repository.
    pub fn discover(path: &Path) -> Result<Option<Git>> {
        let out = run_in(
            path,
            &["rev-parse", "--show-toplevel", "--absolute-git-dir"],
        )?;
        if !out.status.success() {
            return Ok(None);
        }
        let text = stdout_string(&out)?;
        let mut lines = text.lines();
        let (Some(root), Some(git_dir)) = (lines.next(), lines.next()) else {
            return Ok(None);
        };
        Ok(Some(Git {
            root: PathBuf::from(root),
            git_dir: PathBuf::from(git_dir),
            hardened: None,
            blob_cache: Mutex::default(),
        }))
    }

    /// A copy whose invocations are hardened against configuration an agent may have
    /// planted: hooks point at `empty_hooks_dir`, and fsmonitor, signing, replace objects
    /// and global/system config are disabled.
    pub fn hardened(&self, empty_hooks_dir: &Path) -> Git {
        let mut g = self.clone();
        g.hardened = Some(empty_hooks_dir.to_path_buf());
        g
    }

    pub fn is_hardened(&self) -> bool {
        self.hardened.is_some()
    }

    fn cmd(&self) -> Command {
        let mut cmd = base_command(&self.root);
        if let Some(hooks) = &self.hardened {
            cmd.arg("-c")
                .arg(format!("core.hooksPath={}", hooks.display()))
                .args([
                    "-c",
                    "core.fsmonitor=false",
                    "-c",
                    "commit.gpgsign=false",
                    "-c",
                    "tag.gpgsign=false",
                ])
                .env("GIT_NO_REPLACE_OBJECTS", "1")
                .env("GIT_CONFIG_GLOBAL", NULL_DEVICE)
                .env("GIT_CONFIG_NOSYSTEM", "1");
        }
        cmd
    }

    /// The common git directory (shared by all worktrees), absolute.
    pub fn common_dir(&self) -> Result<PathBuf> {
        let out = self.run(&["rev-parse", "--path-format=absolute", "--git-common-dir"])?;
        Ok(PathBuf::from(out.trim()))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn git_dir(&self) -> &Path {
        &self.git_dir
    }

    /// Runs git with `args` in the repository root, failing on non-zero exit.
    pub fn run(&self, args: &[&str]) -> Result<String> {
        let out = self
            .cmd()
            .args(args)
            .stdin(Stdio::null())
            .output()
            .map_err(GitError::Spawn)?;
        let out = check(args, out)?;
        stdout_string(&out)
    }

    /// Runs git with extra environment variables (e.g. per-command auth via
    /// `GIT_CONFIG_COUNT`), failing on non-zero exit.
    pub fn run_env(&self, args: &[&str], env: &[(String, String)]) -> Result<String> {
        let mut cmd = self.cmd();
        cmd.args(args).stdin(Stdio::null());
        for (k, v) in env {
            cmd.env(k, v);
        }
        let out = check(args, cmd.output().map_err(GitError::Spawn)?)?;
        stdout_string(&out)
    }

    /// Runs git and returns the raw output regardless of exit status.
    pub fn run_raw<I, S>(&self, args: I) -> Result<Output>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        self.cmd()
            .args(args)
            .stdin(Stdio::null())
            .output()
            .map_err(GitError::Spawn)
    }

    /// (major, minor) of the installed git.
    pub fn version() -> Result<(u32, u32)> {
        let out = check(&["--version"], run_in(Path::new("."), &["--version"])?)?;
        let text = stdout_string(&out)?;
        let v = text.split_whitespace().nth(2).unwrap_or("0.0");
        let mut parts = v.split('.').map(|p| p.parse::<u32>().unwrap_or(0));
        Ok((parts.next().unwrap_or(0), parts.next().unwrap_or(0)))
    }

    pub fn object_format(&self) -> Result<String> {
        let out = self.run_raw(["rev-parse", "--show-object-format"])?;
        if !out.status.success() {
            return Ok("sha1".into());
        }
        Ok(stdout_string(&out)?.trim().to_string())
    }

    pub fn is_shallow(&self) -> Result<bool> {
        Ok(self.run(&["rev-parse", "--is-shallow-repository"])?.trim() == "true")
    }

    pub fn head(&self) -> Result<Option<String>> {
        self.rev_parse("HEAD")
    }

    pub fn rev_parse(&self, rev: &str) -> Result<Option<String>> {
        let out = self.run_raw([
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{rev}^{{commit}}"),
        ])?;
        if !out.status.success() {
            return Ok(None);
        }
        Ok(Some(stdout_string(&out)?.trim().to_string()))
    }

    pub fn current_branch(&self) -> Result<Option<String>> {
        let out = self.run_raw(["symbolic-ref", "--quiet", "--short", "HEAD"])?;
        if !out.status.success() {
            return Ok(None);
        }
        Ok(Some(stdout_string(&out)?.trim().to_string()))
    }

    /// `git status --porcelain=v1 -z --untracked-files=all`.
    pub fn status(&self) -> Result<Vec<StatusEntry>> {
        let out = self.run(&["status", "--porcelain=v1", "-z", "--untracked-files=all"])?;
        let mut entries = Vec::new();
        let mut parts = out.split('\0');
        while let Some(rec) = parts.next() {
            if rec.len() < 4 {
                continue;
            }
            let code = rec[..2].to_string();
            let path = rec[3..].to_string();
            if code.starts_with('R') || code.starts_with('C') {
                parts.next(); // the original path
            }
            entries.push(StatusEntry { code, path });
        }
        Ok(entries)
    }

    /// An in-progress merge, rebase, cherry-pick or revert, if any.
    pub fn operation_in_progress(&self) -> Option<&'static str> {
        let g = &self.git_dir;
        if g.join("MERGE_HEAD").exists() {
            Some("merge")
        } else if g.join("rebase-merge").exists() || g.join("rebase-apply").exists() {
            Some("rebase")
        } else if g.join("CHERRY_PICK_HEAD").exists() {
            Some("cherry-pick")
        } else if g.join("REVERT_HEAD").exists() {
            Some("revert")
        } else {
            None
        }
    }

    /// Tracked and untracked (non-ignored) files under `pathspec`, as git sees them
    /// (exact case and Unicode form), relative to the repository root.
    pub fn ls_files(&self, pathspec: &str) -> Result<Vec<String>> {
        let mut args = vec![
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ];
        if !pathspec.is_empty() {
            args.push("--");
            args.push(pathspec);
        }
        let out = self.run(&args)?;
        let mut files: Vec<String> = out
            .split('\0')
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
        files.sort();
        files.dedup();
        Ok(files)
    }

    /// Staged blob ids for tracked files under `pathspec` (`git ls-files -s`).
    pub fn index_blobs(&self, pathspec: &str) -> Result<HashMap<String, String>> {
        let out = self.run(&["ls-files", "-s", "-z", "--", pathspec])?;
        let mut map = HashMap::new();
        for rec in out.split('\0').filter(|s| !s.is_empty()) {
            // "<mode> <sha> <stage>\t<path>"
            if let Some((meta, path)) = rec.split_once('\t')
                && let Some(sha) = meta.split_whitespace().nth(1)
            {
                map.insert(path.to_string(), sha.to_string());
            }
        }
        Ok(map)
    }

    /// Reads many blobs with a single `git cat-file --batch` process. Missing objects
    /// map to `None`.
    pub fn read_blobs(&self, digests: &[Digest]) -> Result<HashMap<Digest, Option<String>>> {
        let mut result = HashMap::new();
        let mut wanted: Vec<Digest> = Vec::new();
        {
            let cache = self.blob_cache.lock().unwrap_or_else(|e| e.into_inner());
            for d in digests {
                match cache.get(d) {
                    Some(v) => {
                        result.insert(*d, v.clone());
                    }
                    None => wanted.push(*d),
                }
            }
        }
        wanted.sort();
        wanted.dedup();
        if wanted.is_empty() {
            return Ok(result);
        }
        let mut child = self
            .cmd()
            .args(["cat-file", "--batch"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(GitError::Spawn)?;
        let mut stdin = child.stdin.take().expect("piped stdin");
        let input: String = wanted.iter().map(|d| format!("{d}\n")).collect();
        let writer = std::thread::spawn(move || {
            let _ = stdin.write_all(input.as_bytes());
        });
        let mut reader = BufReader::new(child.stdout.take().expect("piped stdout"));
        let mut fetched = HashMap::new();
        for d in &wanted {
            let mut header = String::new();
            if reader.read_line(&mut header).map_err(GitError::Spawn)? == 0 {
                break;
            }
            let header = header.trim_end();
            if header.ends_with(" missing") || header.ends_with(" ambiguous") {
                fetched.insert(*d, None);
                continue;
            }
            let mut fields = header.split(' ');
            let _sha = fields.next();
            let kind = fields.next().unwrap_or("");
            let size: usize = fields.next().and_then(|s| s.parse().ok()).unwrap_or(0);
            let mut buf = vec![0u8; size + 1]; // content + trailing LF
            reader.read_exact(&mut buf).map_err(GitError::Spawn)?;
            buf.pop();
            let text = if kind == "blob" {
                String::from_utf8(buf).ok()
            } else {
                None
            };
            fetched.insert(*d, text);
        }
        let _ = writer.join();
        let _ = child.wait();
        let mut cache = self.blob_cache.lock().unwrap_or_else(|e| e.into_inner());
        for (d, v) in fetched {
            cache.insert(d, v.clone());
            result.insert(d, v);
        }
        for d in wanted {
            result.entry(d).or_insert(None);
        }
        Ok(result)
    }

    /// Contents of `path` at `rev`, or `None` if it doesn't exist there.
    pub fn show_file(&self, rev: &str, path: &str) -> Result<Option<String>> {
        let out = self.run_raw(["show", &format!("{rev}:{path}")])?;
        if !out.status.success() {
            return Ok(None);
        }
        Ok(String::from_utf8(out.stdout).ok())
    }

    pub fn switch_new(&self, branch: &str, start: &str) -> Result<()> {
        self.run(&["switch", "-c", branch, start]).map(|_| ())
    }

    pub fn switch(&self, branch: &str) -> Result<()> {
        self.run(&["switch", branch]).map(|_| ())
    }

    pub fn add_paths(&self, paths: &[String]) -> Result<()> {
        if paths.is_empty() {
            return Ok(());
        }
        let mut args: Vec<&str> = vec!["add", "-A", "--"];
        args.extend(paths.iter().map(String::as_str));
        self.run(&args).map(|_| ())
    }

    /// Commits the index. `author` overrides author and committer identity.
    pub fn commit(
        &self,
        message: &str,
        author: Option<(&str, &str)>,
        allow_empty: bool,
    ) -> Result<String> {
        let mut cmd = self.cmd();
        cmd.args(["commit", "--no-verify", "-q", "-F", "-"]);
        if allow_empty {
            cmd.arg("--allow-empty");
        }
        if let Some((name, email)) = author {
            cmd.env("GIT_AUTHOR_NAME", name)
                .env("GIT_AUTHOR_EMAIL", email)
                .env("GIT_COMMITTER_NAME", name)
                .env("GIT_COMMITTER_EMAIL", email);
        }
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(GitError::Spawn)?;
        child
            .stdin
            .take()
            .expect("piped")
            .write_all(message.as_bytes())
            .map_err(GitError::Spawn)?;
        let out = child.wait_with_output().map_err(GitError::Spawn)?;
        check(&["commit"], out)?;
        Ok(self.head()?.unwrap_or_default())
    }

    pub fn reset_soft(&self, rev: &str) -> Result<()> {
        self.run(&["reset", "--soft", rev]).map(|_| ())
    }

    pub fn fetch(&self, remote: &str, refspecs: &[&str]) -> Result<()> {
        let mut args = vec!["fetch", "--quiet", "--no-tags", remote];
        args.extend_from_slice(refspecs);
        self.run(&args).map(|_| ())
    }

    /// Pushes `local_ref` to `refs/heads/<branch>` on `remote`. With `lease`, uses
    /// `--force-with-lease=<branch>:<expected>` (empty expected = must not exist).
    pub fn push(
        &self,
        remote: &str,
        local_ref: &str,
        branch: &str,
        lease: Option<&str>,
    ) -> Result<()> {
        let refspec = format!("{local_ref}:refs/heads/{branch}");
        let lease_arg;
        let mut args = vec!["push", "--quiet", "--no-verify"];
        if let Some(expected) = lease {
            lease_arg = format!("--force-with-lease=refs/heads/{branch}:{expected}");
            args.push(&lease_arg);
        }
        args.push(remote);
        args.push(&refspec);
        self.run(&args).map(|_| ())
    }

    /// Checks whether merging `a` and `b` would conflict, without touching the working
    /// tree or index (`git merge-tree --write-tree`, git ≥ 2.38).
    pub fn merge_check(&self, a: &str, b: &str) -> Result<MergeCheck> {
        let out = self.run_raw([
            "merge-tree",
            "--write-tree",
            "--name-only",
            "--no-messages",
            a,
            b,
        ])?;
        match out.status.code() {
            Some(0) => Ok(MergeCheck::Clean),
            Some(1) => {
                let text = stdout_string(&out)?;
                let files = text
                    .lines()
                    .skip(1)
                    .filter(|l| !l.is_empty())
                    .map(str::to_string)
                    .collect();
                Ok(MergeCheck::Conflicts(files))
            }
            _ => Err(GitError::Failed {
                args: format!("merge-tree --write-tree {a} {b}"),
                stderr: String::from_utf8_lossy(&out.stderr).trim().to_string(),
            }),
        }
    }

    /// The tree a clean merge of `a` and `b` would produce, if there are no conflicts.
    pub fn merge_tree(&self, a: &str, b: &str) -> Result<Option<String>> {
        let out = self.run_raw(["merge-tree", "--write-tree", "--no-messages", a, b])?;
        if out.status.code() != Some(0) {
            return Ok(None);
        }
        Ok(stdout_string(&out)?.lines().next().map(str::to_string))
    }

    /// Commits in `range` (e.g. `origin/main..origin/scripture/sync/x`), oldest first.
    pub fn log_commits(&self, range: &str) -> Result<Vec<CommitInfo>> {
        let out = self.run(&[
            "log",
            "--reverse",
            "--format=%H%x1f%P%x1f%T%x1f%ae%x1f%ce%x1e",
            range,
        ])?;
        Ok(out
            .split('\x1e')
            .filter_map(|rec| {
                let rec = rec.trim_matches(['\n', '\r']);
                if rec.is_empty() {
                    return None;
                }
                let f: Vec<&str> = rec.split('\x1f').collect();
                if f.len() < 5 {
                    return None;
                }
                Some(CommitInfo {
                    sha: f[0].into(),
                    parents: f[1].split_whitespace().map(str::to_string).collect(),
                    tree: f[2].into(),
                    author_email: f[3].into(),
                    committer_email: f[4].into(),
                })
            })
            .collect())
    }

    /// Metadata of a single commit.
    pub fn commit_info(&self, rev: &str) -> Result<Option<CommitInfo>> {
        let out = self.run_raw(["log", "-1", "--format=%H%x1f%P%x1f%T%x1f%ae%x1f%ce", rev])?;
        if !out.status.success() {
            return Ok(None);
        }
        let text = stdout_string(&out)?;
        let f: Vec<&str> = text.trim_end().split('\x1f').collect();
        if f.len() < 5 {
            return Ok(None);
        }
        Ok(Some(CommitInfo {
            sha: f[0].into(),
            parents: f[1].split_whitespace().map(str::to_string).collect(),
            tree: f[2].into(),
            author_email: f[3].into(),
            committer_email: f[4].into(),
        }))
    }

    pub fn remote_url(&self, remote: &str) -> Result<Option<String>> {
        let out = self.run_raw(["remote", "get-url", remote])?;
        if !out.status.success() {
            return Ok(None);
        }
        Ok(Some(stdout_string(&out)?.trim().to_string()))
    }

    /// Remote-tracking branches under `refs/remotes/<remote>/<prefix>`, without the
    /// `<remote>/` part.
    pub fn remote_branches(&self, remote: &str, prefix: &str) -> Result<Vec<String>> {
        let pattern = format!("refs/remotes/{remote}/{prefix}");
        let out = self.run(&["for-each-ref", "--format=%(refname)", &pattern])?;
        let strip = format!("refs/remotes/{remote}/");
        Ok(out
            .lines()
            .filter_map(|l| l.strip_prefix(&strip))
            .map(str::to_string)
            .collect())
    }

    /// Creates a detached worktree of `rev` at `path`.
    pub fn worktree_add(&self, path: &Path, rev: &str) -> Result<Git> {
        let p = path.to_string_lossy().to_string();
        self.run(&["worktree", "add", "--detach", "--quiet", &p, rev])?;
        Git::discover(path)?.ok_or_else(|| GitError::Failed {
            args: format!("worktree add {p}"),
            stderr: "worktree not found after creation".into(),
        })
    }

    pub fn worktree_remove(&self, path: &Path) -> Result<()> {
        let p = path.to_string_lossy().to_string();
        let _ = self.run_raw(["worktree", "remove", "--force", &p])?;
        let _ = self.run_raw(["worktree", "prune"])?;
        Ok(())
    }

    /// Creates a commit object for `tree` with `parent`, message and identity, without
    /// touching the index or working tree. Returns the commit id.
    pub fn commit_tree(
        &self,
        tree: &str,
        parent: &str,
        message: &str,
        identity: (&str, &str),
        date: Option<&str>,
    ) -> Result<String> {
        self.commit_tree_with_parents(tree, &[parent], message, identity, date)
    }

    /// `git commit-tree` with any number of parents (a merge commit when more than one).
    pub fn commit_tree_with_parents(
        &self,
        tree: &str,
        parents: &[&str],
        message: &str,
        identity: (&str, &str),
        date: Option<&str>,
    ) -> Result<String> {
        let mut cmd = self.cmd();
        cmd.args(["commit-tree", tree]);
        for p in parents {
            cmd.args(["-p", p]);
        }
        cmd.args(["-F", "-"])
            .env("GIT_AUTHOR_NAME", identity.0)
            .env("GIT_AUTHOR_EMAIL", identity.1)
            .env("GIT_COMMITTER_NAME", identity.0)
            .env("GIT_COMMITTER_EMAIL", identity.1);
        if let Some(d) = date {
            cmd.env("GIT_AUTHOR_DATE", d).env("GIT_COMMITTER_DATE", d);
        }
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(GitError::Spawn)?;
        child
            .stdin
            .take()
            .expect("piped")
            .write_all(message.as_bytes())
            .map_err(GitError::Spawn)?;
        let out = child.wait_with_output().map_err(GitError::Spawn)?;
        let out = check(&["commit-tree"], out)?;
        Ok(stdout_string(&out)?.trim().to_string())
    }

    /// The best common ancestor of two commits, if any.
    pub fn merge_base(&self, a: &str, b: &str) -> Result<Option<String>> {
        let out = self.run_raw(["merge-base", a, b])?;
        if !out.status.success() {
            return Ok(None);
        }
        Ok(Some(stdout_string(&out)?.trim().to_string()))
    }

    /// First-parent commits of `rev` (newest first, at most `max`) that change files under
    /// `pathspec`, each with its subject and the paths it changed relative to its first
    /// parent. Merge commits count as one change (their first-parent diff).
    pub fn first_parent_changes(
        &self,
        rev: &str,
        pathspec: &str,
        max: usize,
    ) -> Result<Vec<HistoryCommit>> {
        let n = format!("--max-count={max}");
        let mut args = vec![
            "log",
            "--first-parent",
            "--diff-merges=first-parent",
            "-M",
            "--name-status",
            "--format=%x00%H%x1f%s",
            &n,
            rev,
            "--",
        ];
        if !pathspec.is_empty() {
            args.push(pathspec);
        }
        let out = self.run_raw(args)?;
        if !out.status.success() {
            return Err(GitError::Failed {
                args: format!("log --first-parent {rev}"),
                stderr: String::from_utf8_lossy(&out.stderr).trim().to_string(),
            });
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let mut commits = Vec::new();
        for rec in text.split('\0').filter(|r| !r.trim().is_empty()) {
            let mut lines = rec.lines();
            let Some(head) = lines.next() else { continue };
            let (sha, subject) = head.split_once('\x1f').unwrap_or((head, ""));
            let mut paths = Vec::new();
            let mut renames = Vec::new();
            for line in lines.map(str::trim_end).filter(|l| !l.is_empty()) {
                let mut fields = line.split('\t');
                let status = fields.next().unwrap_or("");
                let rest: Vec<&str> = fields.collect();
                match (status.chars().next(), rest.as_slice()) {
                    (Some('R'), [from, to]) => {
                        renames.push((from.to_string(), to.to_string()));
                        paths.push(from.to_string());
                        paths.push(to.to_string());
                    }
                    (Some('C'), [_, to]) => paths.push(to.to_string()),
                    (_, [path]) => paths.push(path.to_string()),
                    _ => {}
                }
            }
            commits.push(HistoryCommit {
                sha: sha.trim().to_string(),
                subject: subject.to_string(),
                paths,
                renames,
            });
        }
        Ok(commits)
    }

    /// Object ids for `<rev>:<path>`-style names, in one `cat-file --batch-check`
    /// process; `None` where the object doesn't exist.
    pub fn object_ids(&self, names: &[String]) -> Result<Vec<Option<String>>> {
        if names.is_empty() {
            return Ok(Vec::new());
        }
        let mut child = self
            .cmd()
            .args(["cat-file", "--batch-check=%(objectname)"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(GitError::Spawn)?;
        let input: String = names.iter().map(|s| format!("{s}\n")).collect();
        let mut stdin = child.stdin.take().expect("piped");
        let writer = std::thread::spawn(move || {
            let _ = stdin.write_all(input.as_bytes());
        });
        let out = child.wait_with_output().map_err(GitError::Spawn)?;
        let _ = writer.join();
        let text = String::from_utf8_lossy(&out.stdout);
        let ids: Vec<Option<String>> = text
            .lines()
            .map(|l| {
                let l = l.trim();
                (l.len() == 40 && l.bytes().all(|b| b.is_ascii_hexdigit())).then(|| l.to_string())
            })
            .collect();
        if ids.len() != names.len() {
            return Err(GitError::Failed {
                args: "cat-file --batch-check".into(),
                stderr: format!("expected {} answers, got {}", names.len(), ids.len()),
            });
        }
        Ok(ids)
    }

    /// The tree id of a commit.
    pub fn tree_of(&self, rev: &str) -> Result<String> {
        Ok(self
            .run(&["rev-parse", &format!("{rev}^{{tree}}")])?
            .trim()
            .to_string())
    }

    /// True if `commit` is on `tip`'s first-parent chain (within `max` commits).
    pub fn on_first_parent_chain(&self, commit: &str, tip: &str, max: usize) -> Result<bool> {
        let out = self.run(&[
            "rev-list",
            "--first-parent",
            &format!("--max-count={max}"),
            tip,
        ])?;
        Ok(out.lines().any(|l| l.trim() == commit))
    }

    /// Every path in a tree (`ls-tree -r --name-only -z`), capped.
    pub fn tree_paths(&self, tree: &str, limit: usize) -> Result<Vec<String>> {
        let out = self.run(&["ls-tree", "-r", "-z", "--name-only", "--full-tree", tree])?;
        let paths: Vec<String> = out
            .split('\0')
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
        if paths.len() > limit {
            return Err(GitError::Failed {
                args: "ls-tree".into(),
                stderr: format!("more than {limit} paths"),
            });
        }
        Ok(paths)
    }

    /// True if `ancestor` is an ancestor of (or equal to) `descendant`.
    pub fn is_ancestor(&self, ancestor: &str, descendant: &str) -> Result<bool> {
        let out = self.run_raw(["merge-base", "--is-ancestor", ancestor, descendant])?;
        Ok(out.status.success())
    }

    /// Raw `git diff-tree -r -z --no-renames` entries between two trees, read as a
    /// stream and aborted once more than `limit` entries arrive (git-bomb protection).
    pub fn diff_tree(&self, a: &str, b: &str, limit: usize) -> Result<Vec<TreeChange>> {
        let mut child = self
            .cmd()
            .args([
                "diff-tree",
                "-r",
                "-z",
                "--no-renames",
                "--no-commit-id",
                a,
                b,
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(GitError::Spawn)?;
        let mut reader = BufReader::new(child.stdout.take().expect("piped"));
        let mut raw: Vec<u8> = Vec::new();
        let mut records = 0usize;
        let mut buf = Vec::new();
        loop {
            buf.clear();
            let n = reader.read_until(0, &mut buf).map_err(GitError::Spawn)?;
            if n == 0 {
                break;
            }
            raw.extend_from_slice(&buf);
            records += 1;
            if records > limit * 2 + 2 {
                let _ = child.kill();
                let _ = child.wait();
                return Err(GitError::Failed {
                    args: "diff-tree".into(),
                    stderr: format!("more than {limit} changed paths"),
                });
            }
        }
        let status = child.wait().map_err(GitError::Spawn)?;
        if !status.success() {
            return Err(GitError::Failed {
                args: format!("diff-tree {a} {b}"),
                stderr: "failed".into(),
            });
        }
        let text = String::from_utf8_lossy(&raw).into_owned();
        let mut parts = text.split('\0');
        let mut changes = Vec::new();
        while let Some(meta) = parts.next() {
            if meta.is_empty() {
                continue;
            }
            let Some(path) = parts.next() else { break };
            let fields: Vec<&str> = meta.trim_start_matches(':').split(' ').collect();
            if fields.len() < 5 {
                continue;
            }
            changes.push(TreeChange {
                old_mode: fields[0].to_string(),
                new_mode: fields[1].to_string(),
                new_sha: fields[3].to_string(),
                status: fields[4].chars().next().unwrap_or('M'),
                path: path.to_string(),
            });
        }
        Ok(changes)
    }

    /// Sizes of objects, in one `cat-file --batch-check` process.
    pub fn object_sizes(&self, shas: &[String]) -> Result<u64> {
        if shas.is_empty() {
            return Ok(0);
        }
        let mut child = self
            .cmd()
            .args(["cat-file", "--batch-check=%(objectsize)"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(GitError::Spawn)?;
        let input: String = shas.iter().map(|s| format!("{s}\n")).collect();
        let mut stdin = child.stdin.take().expect("piped");
        let writer = std::thread::spawn(move || {
            let _ = stdin.write_all(input.as_bytes());
        });
        let out = child.wait_with_output().map_err(GitError::Spawn)?;
        let _ = writer.join();
        Ok(String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter_map(|l| l.trim().parse::<u64>().ok())
            .sum())
    }

    /// Streams the raw contents of blobs (one `cat-file --batch` process) to `f`. Fails
    /// on any missing or non-blob object, so callers scanning content fail closed.
    pub fn for_each_blob(&self, shas: &[String], mut f: impl FnMut(&str, &[u8])) -> Result<()> {
        if shas.is_empty() {
            return Ok(());
        }
        let mut child = self
            .cmd()
            .args(["cat-file", "--batch"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(GitError::Spawn)?;
        let mut stdin = child.stdin.take().expect("piped stdin");
        let input: String = shas.iter().map(|s| format!("{s}\n")).collect();
        let writer = std::thread::spawn(move || {
            let _ = stdin.write_all(input.as_bytes());
        });
        let mut reader = BufReader::new(child.stdout.take().expect("piped stdout"));
        let fail = |why: String| GitError::Failed {
            args: "cat-file --batch".into(),
            stderr: why,
        };
        let mut result = Ok(());
        for sha in shas {
            let mut header = String::new();
            if reader.read_line(&mut header).map_err(GitError::Spawn)? == 0 {
                result = Err(fail(format!("no output for {sha}")));
                break;
            }
            let fields: Vec<&str> = header.trim_end().split(' ').collect();
            if fields.len() != 3 || fields[1] != "blob" {
                result = Err(fail(format!("{sha} is not a readable blob")));
                break;
            }
            let size: usize = fields[2].parse().map_err(|_| fail("bad size".into()))?;
            let mut buf = vec![0u8; size + 1]; // content + trailing LF
            reader.read_exact(&mut buf).map_err(GitError::Spawn)?;
            buf.pop();
            f(sha, &buf);
        }
        drop(reader);
        let _ = child.kill();
        let _ = child.wait();
        let _ = writer.join();
        result
    }

    /// `merge-tree --write-tree` of `a` and `b`: the resulting tree (with conflict markers
    /// in conflicted files) and the conflicted paths.
    pub fn merge_tree_full(&self, a: &str, b: &str) -> Result<(String, Vec<String>)> {
        let out = self.run_raw([
            "merge-tree",
            "--write-tree",
            "--name-only",
            "--no-messages",
            a,
            b,
        ])?;
        let text = stdout_string(&out)?;
        let mut lines = text.lines();
        match (out.status.code(), lines.next()) {
            (Some(0 | 1), Some(tree)) if tree.len() == 40 => Ok((
                tree.to_string(),
                lines
                    .filter(|l| !l.is_empty())
                    .map(str::to_string)
                    .collect(),
            )),
            _ => Err(GitError::Failed {
                args: format!("merge-tree --write-tree {a} {b}"),
                stderr: String::from_utf8_lossy(&out.stderr).trim().to_string(),
            }),
        }
    }

    /// Writes `bytes` as a blob and returns its id.
    pub fn write_blob(&self, bytes: &[u8]) -> Result<String> {
        let mut child = self
            .cmd()
            .args(["hash-object", "-w", "--stdin"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(GitError::Spawn)?;
        child
            .stdin
            .take()
            .expect("piped")
            .write_all(bytes)
            .map_err(GitError::Spawn)?;
        let out = check(
            &["hash-object"],
            child.wait_with_output().map_err(GitError::Spawn)?,
        )?;
        Ok(stdout_string(&out)?.trim().to_string())
    }

    /// `tree` with the regular file at `path` replaced by `blob`, via a private index.
    pub fn replace_in_tree(&self, tree: &str, path: &str, blob: &str) -> Result<String> {
        let index = self.git_dir.join(format!(
            "scripture-index-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or_default()
        ));
        let env = [("GIT_INDEX_FILE".to_string(), index.display().to_string())];
        let result = (|| {
            self.run_env(&["read-tree", tree], &env)?;
            self.run_env(
                &[
                    "update-index",
                    "--add",
                    "--cacheinfo",
                    &format!("100644,{blob},{path}"),
                ],
                &env,
            )?;
            Ok(self.run_env(&["write-tree"], &env)?.trim().to_string())
        })();
        let _ = std::fs::remove_file(&index);
        result
    }

    /// Writes the index as a tree and returns its id.
    pub fn write_tree(&self) -> Result<String> {
        Ok(self.run(&["write-tree"])?.trim().to_string())
    }

    /// Bytes of `path` in `rev`'s tree, if present.
    pub fn show_bytes(&self, rev: &str, path: &str) -> Result<Option<Vec<u8>>> {
        let out = self.run_raw(["show", &format!("{rev}:{path}")])?;
        if !out.status.success() {
            return Ok(None);
        }
        Ok(Some(out.stdout))
    }

    pub fn check_ref_format(branch: &str) -> bool {
        run_in(Path::new("."), &["check-ref-format", "--branch", branch])
            .map(|o| o.status.success())
            .unwrap_or(false)
    }
}

/// One commit from [`Git::first_parent_changes`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryCommit {
    pub sha: String,
    pub subject: String,
    /// Repo-relative paths changed relative to the first parent (both sides of renames).
    pub paths: Vec<String>,
    /// Renames detected in the commit: (from, to).
    pub renames: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeChange {
    pub old_mode: String,
    pub new_mode: String,
    pub new_sha: String,
    /// `A`dded, `D`eleted, `M`odified, `T`ype changed.
    pub status: char,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitInfo {
    pub sha: String,
    pub parents: Vec<String>,
    pub tree: String,
    pub author_email: String,
    pub committer_email: String,
}

impl BlobSource for Git {
    fn read_blob(&self, digest: &Digest) -> Option<String> {
        self.read_blobs(std::slice::from_ref(digest))
            .ok()
            .and_then(|m| m.get(digest).cloned().flatten())
    }

    fn prefetch(&self, digests: &[Digest]) {
        let _ = self.read_blobs(digests);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hash::blob_digest;

    fn init() -> (tempfile::TempDir, Git) {
        let dir = tempfile::tempdir().unwrap();
        let ok = |args: &[&str]| {
            assert!(
                run_in(dir.path(), args).unwrap().status.success(),
                "{args:?}"
            )
        };
        ok(&["init", "-q", "-b", "main"]);
        ok(&["config", "user.email", "t@example.com"]);
        ok(&["config", "user.name", "T"]);
        ok(&["config", "commit.gpgsign", "false"]);
        let git = Git::discover(dir.path()).unwrap().unwrap();
        (dir, git)
    }

    #[test]
    fn reads_blobs_in_one_batch_and_reports_missing() {
        let (dir, git) = init();
        std::fs::write(dir.path().join("a.md"), "hello\n").unwrap();
        std::fs::write(dir.path().join("b.md"), "world\n").unwrap();
        git.add_paths(&["a.md".into(), "b.md".into()]).unwrap();
        git.commit("init", None, false).unwrap();
        let a = blob_digest("hello\n");
        let b = blob_digest("world\n");
        let missing = blob_digest("nope");
        let blobs = git.read_blobs(&[a, b, missing]).unwrap();
        assert_eq!(blobs[&a].as_deref(), Some("hello\n"));
        assert_eq!(blobs[&b].as_deref(), Some("world\n"));
        assert_eq!(blobs[&missing], None);
        assert_eq!(git.read_blob(&a).as_deref(), Some("hello\n"));
    }

    #[test]
    fn status_branch_and_ls_files() {
        let (dir, git) = init();
        std::fs::create_dir_all(dir.path().join("spec")).unwrap();
        std::fs::write(dir.path().join("spec/x.md"), "x").unwrap();
        std::fs::write(dir.path().join(".gitignore"), "ignored.md\n").unwrap();
        std::fs::write(dir.path().join("spec/ignored.md"), "x").unwrap();
        assert_eq!(git.current_branch().unwrap().as_deref(), Some("main"));
        assert_eq!(git.head().unwrap(), None);
        let st = git.status().unwrap();
        assert!(st.iter().any(|e| e.code == "??" && e.path == "spec/x.md"));
        assert_eq!(git.ls_files("spec").unwrap(), vec!["spec/x.md".to_string()]);
        assert!(git.operation_in_progress().is_none());
        assert!(!git.is_shallow().unwrap());
    }

    #[test]
    fn digests_match_git_hash_object() {
        let (dir, git) = init();
        let text = "---\nkind: class\n---\n# Ü — unicode\n";
        std::fs::write(dir.path().join("u.md"), text).unwrap();
        let out = git.run(&["hash-object", "u.md"]).unwrap();
        assert_eq!(out.trim(), blob_digest(text).to_string());
    }

    #[test]
    fn merge_check_detects_conflicts() {
        let (dir, git) = init();
        let p = dir.path().join("f.txt");
        std::fs::write(&p, "base\n").unwrap();
        git.add_paths(&["f.txt".into()]).unwrap();
        git.commit("base", None, false).unwrap();
        git.switch_new("a", "main").unwrap();
        std::fs::write(&p, "a\n").unwrap();
        git.add_paths(&["f.txt".into()]).unwrap();
        git.commit("a", None, false).unwrap();
        git.switch("main").unwrap();
        std::fs::write(&p, "b\n").unwrap();
        git.add_paths(&["f.txt".into()]).unwrap();
        git.commit("b", None, false).unwrap();
        assert_eq!(
            git.merge_check("main", "a").unwrap(),
            MergeCheck::Conflicts(vec!["f.txt".into()])
        );
        assert_eq!(git.merge_check("main", "main").unwrap(), MergeCheck::Clean);
        let commits = git.log_commits("main..a").unwrap();
        assert_eq!(commits.len(), 1);
        assert_eq!(commits[0].author_email, "t@example.com");
    }

    #[test]
    fn ref_format() {
        assert!(Git::check_ref_format("scripture/sync/billing"));
        assert!(!Git::check_ref_format("scripture/sync/x.lock"));
        assert!(!Git::check_ref_format("a..b"));
    }
}
