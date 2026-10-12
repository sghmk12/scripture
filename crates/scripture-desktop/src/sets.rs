//! Change sets and their merge status (`scripture/desktop/changes-view.md`).
//!
//! `scripture sets --format json` (sync model §8.1) says which pending spec changes are
//! implemented, reviewed and merged together, and where each set's pull request stands.
//! It needs git, the network and a GitHub token, so the [`SetsLoader`] runs it on a
//! short-lived background thread with a [`TIMEOUT`], and the Changes view falls back to
//! its flat list (with one line saying why) whenever it is unavailable.
//!
//! The status is display-only: nothing here acts on a pull request or writes to the
//! repository.

use std::ffi::OsStr;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use eframe::egui;
use scripture_core::status::Change;
use serde::Deserialize;

use crate::state::Snapshot;

/// How long `scripture sets` may run before it is killed.
pub const TIMEOUT: Duration = Duration::from_secs(30);
/// Reloads caused by the file watcher re-run the command at most this often.
pub const WATCH_INTERVAL: Duration = Duration::from_secs(60);
/// Output beyond this many bytes is not read (and so fails to parse).
const MAX_OUTPUT: u64 = 8 << 20;
/// Longest failure message shown in the fallback line.
const MAX_MESSAGE: usize = 160;

/// One change set, as `scripture sets --format json` prints it. Unknown fields are
/// ignored and missing optional ones default, so newer CLIs still parse.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ChangeSet {
    pub set: String,
    #[serde(default)]
    pub branch: String,
    /// Entity ids in the set.
    #[serde(default)]
    pub documents: Vec<String>,
    /// The spec updates behind the set, oldest first.
    #[serde(default)]
    pub updates: Vec<SpecUpdate>,
    #[serde(default)]
    pub pr: Option<PullRequest>,
    /// A one-line merge status.
    #[serde(default)]
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SpecUpdate {
    pub sha: String,
    #[serde(default)]
    pub subject: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PullRequest {
    pub number: u64,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub merge_state: Option<String>,
}

impl ChangeSet {
    /// The key as shown: commit-like keys abbreviated to 7 characters, others capped.
    pub fn short_key(&self) -> String {
        let k = self.set.as_str();
        if k.len() > 7 && k.chars().all(|c| c.is_ascii_hexdigit()) {
            k[..7].to_string()
        } else {
            truncate(k, 24)
        }
    }
}

impl SpecUpdate {
    pub fn short_sha(&self) -> &str {
        match self.sha.char_indices().nth(7) {
            Some((i, _)) => &self.sha[..i],
            None => &self.sha,
        }
    }
}

impl PullRequest {
    /// The URL, only when it is a web link (anything else is never opened).
    pub fn web_url(&self) -> Option<&str> {
        let u = self.url.as_str();
        (u.starts_with("https://") || u.starts_with("http://")).then_some(u)
    }
}

/// `s` cut to at most `max` characters, with an ellipsis when cut.
pub fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// Parses the JSON array `scripture sets --format json` prints.
pub fn parse(stdout: &[u8]) -> Result<Vec<ChangeSet>, String> {
    serde_json::from_slice(stdout).map_err(|e| e.to_string())
}

/// Why the merge status can't be shown. The view falls back to the flat list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unavailable {
    /// No `scripture` binary next to the app or on `PATH`.
    NotFound,
    /// The workspace is not in a git repository.
    NoGit,
    /// No GitHub token (or GitHub rejected it).
    NotSignedIn,
    /// The remote or the forge could not be reached.
    Offline,
    /// The installed CLI predates `scripture sets`.
    Outdated,
    TimedOut(Duration),
    /// A non-zero exit, with the CLI's error message.
    Failed(String),
    /// The command succeeded but printed something other than the expected JSON.
    BadOutput(String),
    /// The process could not be started.
    Spawn(String),
}

impl Unavailable {
    pub fn reason(&self) -> String {
        match self {
            Unavailable::NotFound => "scripture not found".into(),
            Unavailable::NoGit => "the workspace is not in a git repository".into(),
            Unavailable::NotSignedIn => "not signed in to GitHub".into(),
            Unavailable::Offline => "could not reach the remote (offline?)".into(),
            Unavailable::Outdated => "this scripture CLI has no `sets` command".into(),
            Unavailable::TimedOut(d) => {
                format!("`scripture sets` timed out after {} s", d.as_secs())
            }
            Unavailable::Failed(m) => m.clone(),
            Unavailable::BadOutput(_) => "unexpected output from `scripture sets`".into(),
            Unavailable::Spawn(e) => format!("could not start scripture ({e})"),
        }
    }

    /// The one muted line the Changes view shows above its flat list.
    pub fn message(&self) -> String {
        let hint = match self {
            Unavailable::NotFound => {
                " (install the scripture CLI next to scripture-desktop or on PATH)"
            }
            Unavailable::NoGit => "",
            Unavailable::Outdated => " (update the scripture CLI)",
            _ => " (run `scripture sets` in a terminal to see why)",
        };
        format!("Merge status unavailable: {}{hint}", self.reason())
    }

    /// Extra detail for the line's tooltip.
    pub fn detail(&self) -> Option<&str> {
        match self {
            Unavailable::BadOutput(e) => Some(e),
            _ => None,
        }
    }
}

/// What the Changes view knows about change sets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SetsStatus {
    /// The first check for this workspace is running.
    Checking,
    Ready(Arc<Vec<ChangeSet>>),
    Unavailable(Unavailable),
}

/// Where to run `scripture sets`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetsRequest {
    pub repo_root: PathBuf,
    pub spec_root: PathBuf,
}

impl SetsRequest {
    /// The request for a snapshot's workspace; `None` without a git repository.
    pub fn for_snapshot(snap: &Snapshot) -> Option<SetsRequest> {
        snap.git.then(|| SetsRequest {
            repo_root: snap.ws.roots.repo_root.clone(),
            spec_root: snap.ws.roots.spec_root.clone(),
        })
    }
}

/// The raw result of running the command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunOutput {
    pub success: bool,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunError {
    NotFound,
    TimedOut(Duration),
    Spawn(String),
}

/// Runs `scripture sets --format json` for a workspace. Always called off the UI
/// thread. The default finds and runs the CLI; tests inject canned results.
pub type SetsRunner = Arc<dyn Fn(&SetsRequest) -> Result<RunOutput, RunError> + Send + Sync>;

/// Runs the installed CLI ([`find_cli`]) with [`TIMEOUT`].
pub fn default_runner() -> SetsRunner {
    Arc::new(|req: &SetsRequest| {
        let exe = find_cli().ok_or(RunError::NotFound)?;
        run_command(command(&exe, req), TIMEOUT)
    })
}

fn cli_name() -> &'static str {
    if cfg!(windows) {
        "scripture.exe"
    } else {
        "scripture"
    }
}

/// The `scripture` binary next to the running executable (`scripture gui` launches the
/// desktop from the same install), else the first one on `PATH`.
pub fn find_cli() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok();
    let path = std::env::var_os("PATH");
    find_cli_in(exe.as_deref().and_then(Path::parent), path.as_deref())
}

pub fn find_cli_in(exe_dir: Option<&Path>, path: Option<&OsStr>) -> Option<PathBuf> {
    let name = cli_name();
    if let Some(dir) = exe_dir {
        let sibling = dir.join(name);
        if sibling.is_file() {
            return Some(sibling);
        }
    }
    std::env::split_paths(path?)
        .map(|d| d.join(name))
        .find(|p| p.is_file())
}

/// `scripture --color never --root <spec root> sets --format json`, in the repository
/// root, with no stdin and no interactive git prompts.
pub fn command(exe: &Path, req: &SetsRequest) -> Command {
    let mut cmd = Command::new(exe);
    cmd.arg("--color")
        .arg("never")
        .arg("--root")
        .arg(&req.spec_root)
        .args(["sets", "--format", "json"])
        .current_dir(&req.repo_root)
        .env("GIT_TERMINAL_PROMPT", "0");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Runs `cmd` with piped output, killing it after `timeout`.
pub fn run_command(mut cmd: Command, timeout: Duration) -> Result<RunOutput, RunError> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => RunError::NotFound,
        _ => RunError::Spawn(e.to_string()),
    })?;
    // Reader threads, so a full pipe never stalls the child. Their results are awaited
    // with a deadline too: a grandchild holding the pipe open must not hang the run.
    let drain = |pipe: Option<Box<dyn Read + Send>>| {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(p) = pipe {
                let _ = p.take(MAX_OUTPUT).read_to_end(&mut buf);
            }
            let _ = tx.send(buf);
        });
        rx
    };
    let out = drain(
        child
            .stdout
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let err = drain(
        child
            .stderr
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(RunError::TimedOut(timeout));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(RunError::Spawn(e.to_string()));
            }
        }
    };
    let grace = deadline
        .saturating_duration_since(Instant::now())
        .max(Duration::from_secs(1));
    let stdout = out.recv_timeout(grace).unwrap_or_default();
    let stderr = err.recv_timeout(Duration::from_secs(1)).unwrap_or_default();
    Ok(RunOutput {
        success: status.success(),
        stdout,
        stderr,
    })
}

/// Turns a run into what the view shows.
pub fn interpret(result: Result<RunOutput, RunError>) -> SetsStatus {
    let out = match result {
        Ok(out) => out,
        Err(RunError::NotFound) => return SetsStatus::Unavailable(Unavailable::NotFound),
        Err(RunError::TimedOut(d)) => return SetsStatus::Unavailable(Unavailable::TimedOut(d)),
        Err(RunError::Spawn(e)) => return SetsStatus::Unavailable(Unavailable::Spawn(e)),
    };
    if !out.success {
        return SetsStatus::Unavailable(classify_failure(&String::from_utf8_lossy(&out.stderr)));
    }
    match parse(&out.stdout) {
        Ok(sets) => SetsStatus::Ready(Arc::new(sets)),
        Err(e) => SetsStatus::Unavailable(Unavailable::BadOutput(e)),
    }
}

/// Classifies a failed run by the CLI's error output.
pub fn classify_failure(stderr: &str) -> Unavailable {
    let text = strip_ansi(stderr);
    let lower = text.to_lowercase();
    let has = |needles: &[&str]| needles.iter().any(|n| lower.contains(n));
    if has(&["no github token", "returned 401", "bad credentials"]) {
        Unavailable::NotSignedIn
    } else if has(&["unrecognized subcommand"]) {
        Unavailable::Outdated
    } else if has(&["needs a git repository", "not a git repository"]) {
        Unavailable::NoGit
    } else if has(&[
        "git fetch failed",
        "could not resolve host",
        "failed to lookup address",
        "dns error",
        "connection refused",
        "network is unreachable",
        "connection reset",
        "timed out",
    ]) {
        Unavailable::Offline
    } else {
        let line = text
            .lines()
            .map(str::trim)
            .find(|l| l.starts_with("error:"))
            .or_else(|| text.lines().map(str::trim).find(|l| !l.is_empty()))
            .unwrap_or("");
        let msg = line.trim_start_matches("error:").trim();
        let msg = if msg.is_empty() {
            "`scripture sets` failed".to_string()
        } else {
            truncate(&redact_userinfo(msg), MAX_MESSAGE)
        };
        Unavailable::Failed(msg)
    }
}

/// Removes ANSI escape sequences (CSI `ESC [ … final`, and lone `ESC x`).
fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            out.push(c);
            continue;
        }
        if chars.next_if_eq(&'[').is_some() {
            for c in chars.by_ref() {
                if ('@'..='~').contains(&c) {
                    break;
                }
            }
        } else {
            chars.next();
        }
    }
    out
}

/// Hides credentials embedded in URLs (`https://user:token@host` → `https://***@host`).
fn redact_userinfo(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find("://") {
        let (head, tail) = rest.split_at(i + 3);
        out.push_str(head);
        let end = tail
            .find(|c: char| c == '/' || c.is_whitespace() || c == '\'' || c == '"')
            .unwrap_or(tail.len());
        match tail[..end].rfind('@') {
            Some(at) => {
                out.push_str("***");
                rest = &tail[at..];
            }
            None => rest = tail,
        }
    }
    out.push_str(rest);
    out
}

/// One change set in the Changes list.
#[derive(Debug)]
pub struct SetGroup<'a> {
    pub set: &'a ChangeSet,
    /// The set's documents that are pending in this checkout, in display order.
    pub changes: Vec<&'a Change>,
    /// The set's documents that are not pending in this checkout.
    pub elsewhere: Vec<&'a str>,
}

#[derive(Debug)]
pub struct Grouping<'a> {
    pub sets: Vec<SetGroup<'a>>,
    /// Pending changes no set names (uncommitted or unmerged edits).
    pub ungrouped: Vec<&'a Change>,
}

impl<'a> Grouping<'a> {
    /// The first change in display order.
    pub fn first(&self) -> Option<&'a Change> {
        self.sets
            .iter()
            .flat_map(|g| g.changes.iter())
            .chain(self.ungrouped.iter())
            .next()
            .copied()
    }
}

/// Groups `changes` (in display order) under the sets that name them, in the CLI's
/// order. A change named by two sets (one being combined into the other) is listed
/// under both. Changes no set names are `ungrouped`.
pub fn group<'a>(changes: &[&'a Change], sets: &'a [ChangeSet]) -> Grouping<'a> {
    let mut named = std::collections::HashSet::new();
    let groups = sets
        .iter()
        .map(|set| {
            let docs: std::collections::HashSet<&str> =
                set.documents.iter().map(String::as_str).collect();
            let in_set: Vec<&Change> = changes
                .iter()
                .copied()
                .filter(|c| docs.contains(c.id.as_str()))
                .collect();
            named.extend(in_set.iter().map(|c| c.id.as_str()));
            let elsewhere = set
                .documents
                .iter()
                .map(String::as_str)
                .filter(|d| !in_set.iter().any(|c| c.id.as_str() == *d))
                .collect();
            SetGroup {
                set,
                changes: in_set,
                elsewhere,
            }
        })
        .collect();
    let ungrouped = changes
        .iter()
        .copied()
        .filter(|c| !named.contains(c.id.as_str()))
        .collect();
    Grouping {
        sets: groups,
        ungrouped,
    }
}

/// Runs `scripture sets` in the background and keeps the latest status.
///
/// - Opening a workspace runs it once (or records [`Unavailable::NoGit`]).
/// - Each explicit reload runs it once; one arriving mid-run queues a single re-run.
/// - Reloads caused by the file watcher re-run it only when the last run started at
///   least [`WATCH_INTERVAL`] ago.
///
/// Each run is a short-lived thread that sends its result and requests one repaint.
/// Results for a workspace that is no longer open are dropped.
pub struct SetsLoader {
    runner: SetsRunner,
    ctx: egui::Context,
    tx: Sender<(u64, SetsStatus)>,
    rx: Receiver<(u64, SetsStatus)>,
    /// Bumped whenever the workspace changes; tags each run.
    epoch: u64,
    request: Option<SetsRequest>,
    in_flight: bool,
    follow_up: bool,
    last_started: Option<Instant>,
    status: SetsStatus,
    runs: u64,
}

impl SetsLoader {
    pub fn new(ctx: egui::Context, runner: SetsRunner) -> SetsLoader {
        let (tx, rx) = mpsc::channel();
        SetsLoader {
            runner,
            ctx,
            tx,
            rx,
            epoch: 0,
            request: None,
            in_flight: false,
            follow_up: false,
            last_started: None,
            status: SetsStatus::Checking,
            runs: 0,
        }
    }

    pub fn status(&self) -> &SetsStatus {
        &self.status
    }

    /// Runs started so far (across workspaces).
    pub fn runs(&self) -> u64 {
        self.runs
    }

    /// A different workspace was loaded: forget the old status and check this one.
    /// `None` means the workspace has no git repository.
    pub fn open(&mut self, request: Option<SetsRequest>) {
        self.epoch += 1;
        self.in_flight = false;
        self.follow_up = false;
        self.last_started = None;
        self.status = match request {
            Some(_) => SetsStatus::Checking,
            None => SetsStatus::Unavailable(Unavailable::NoGit),
        };
        self.request = request;
        if self.request.is_some() {
            self.start();
        }
    }

    /// The workspace was closed.
    pub fn close(&mut self) {
        self.epoch += 1;
        self.request = None;
        self.in_flight = false;
        self.follow_up = false;
        self.status = SetsStatus::Checking;
    }

    /// An explicit reload (⌘R, F5, ⟳).
    pub fn explicit_reload(&mut self) {
        if self.request.is_none() {
            return;
        }
        if self.in_flight {
            self.follow_up = true;
        } else {
            self.start();
        }
    }

    /// The workspace was rebuilt (after a file change, or after an explicit reload).
    pub fn rebuilt(&mut self) {
        let due = self
            .last_started
            .is_none_or(|t| t.elapsed() >= WATCH_INTERVAL);
        if self.request.is_some() && !self.in_flight && due {
            self.start();
        }
    }

    fn start(&mut self) {
        let Some(req) = self.request.clone() else {
            return;
        };
        self.in_flight = true;
        self.last_started = Some(Instant::now());
        self.runs += 1;
        let (runner, tx, ctx, epoch) = (
            self.runner.clone(),
            self.tx.clone(),
            self.ctx.clone(),
            self.epoch,
        );
        let spawned = std::thread::Builder::new()
            .name("scripture-sets".into())
            .spawn(move || {
                let status = interpret(runner(&req));
                let _ = tx.send((epoch, status));
                ctx.request_repaint();
            });
        if let Err(e) = spawned {
            self.in_flight = false;
            self.status = SetsStatus::Unavailable(Unavailable::Spawn(e.to_string()));
        }
    }

    /// Applies finished runs. Returns true when a result for this workspace arrived.
    pub fn poll(&mut self) -> bool {
        let mut any = false;
        while let Ok((epoch, status)) = self.rx.try_recv() {
            if epoch != self.epoch {
                continue;
            }
            any = true;
            self.in_flight = false;
            self.status = status;
            if std::mem::take(&mut self.follow_up) {
                self.start();
            }
        }
        any
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const SAMPLE: &str = r#"[
      {
        "set": "3f2a1b9c0d1e",
        "branch": "scripture/sync/3f2a1b9c0d1e",
        "documents": ["billing", "billing/invoice", "gone"],
        "updates": [
          {"sha": "3f2a1b9c0d1e2f3a4b5c6d7e8f9a0b1c2d3e4f5a", "subject": "Describe billing", "extra": 1}
        ],
        "pr": {"number": 42, "url": "https://github.com/acme/acme/pull/42", "merge_state": "clean"},
        "status": "open: ready to merge",
        "future_field": {"nested": true}
      },
      {
        "set": "9c0d1e2f3a4b",
        "branch": "scripture/sync/9c0d1e2f3a4b",
        "documents": ["core"],
        "updates": [],
        "pr": null,
        "status": "pending: waiting to be implemented"
      }
    ]"#;

    fn change(id: &str) -> Change {
        Change {
            id: id.into(),
            kind: scripture_core::status::ChangeKind::Added,
            cosmetic: false,
            group: "root".into(),
            path: Some(format!("{id}.md")),
            digest: None,
            locked: None,
            previous_available: true,
            held: false,
        }
    }

    #[test]
    fn parses_the_cli_json_ignoring_unknown_fields() {
        let sets = parse(SAMPLE.as_bytes()).unwrap();
        assert_eq!(sets.len(), 2);
        let a = &sets[0];
        assert_eq!(a.short_key(), "3f2a1b9");
        assert_eq!(a.documents, ["billing", "billing/invoice", "gone"]);
        assert_eq!(a.updates[0].short_sha(), "3f2a1b9");
        assert_eq!(a.updates[0].subject, "Describe billing");
        let pr = a.pr.as_ref().unwrap();
        assert_eq!(pr.number, 42);
        assert_eq!(pr.merge_state.as_deref(), Some("clean"));
        assert_eq!(pr.web_url(), Some("https://github.com/acme/acme/pull/42"));
        assert_eq!(sets[1].pr, None);
        // Missing optional fields default; only `set` is required.
        let minimal = parse(br#"[{"set": "billing", "pr": {"number": 7}}]"#).unwrap();
        assert_eq!(minimal[0].short_key(), "billing");
        assert!(minimal[0].documents.is_empty());
        assert_eq!(minimal[0].pr.as_ref().unwrap().web_url(), None);
        assert_eq!(parse(b"[]").unwrap(), vec![]);
        assert!(parse(b"{}").is_err());
        assert!(parse(b"No change sets").is_err());
    }

    #[test]
    fn keys_subjects_and_urls_are_shortened_safely() {
        let set = |k: &str| ChangeSet {
            set: k.into(),
            branch: String::new(),
            documents: vec![],
            updates: vec![],
            pr: None,
            status: String::new(),
        };
        assert_eq!(set("s0123456789a").short_key(), "s0123456789a");
        assert_eq!(set("all").short_key(), "all");
        assert_eq!(
            set("a-very-long-system-group-name-indeed").short_key(),
            "a-very-long-system-grou…"
        );
        assert_eq!(truncate("héllo wörld", 6), "héllo…");
        assert_eq!(truncate("short", 6), "short");
        let pr = |url: &str| PullRequest {
            number: 1,
            url: url.into(),
            merge_state: None,
        };
        assert_eq!(pr("javascript:alert(1)").web_url(), None);
        assert_eq!(pr("file:///etc/passwd").web_url(), None);
        assert!(pr("http://ghe.local/o/r/pull/1").web_url().is_some());
    }

    #[test]
    fn groups_pending_changes_under_their_sets() {
        let sets = parse(SAMPLE.as_bytes()).unwrap();
        let all: Vec<Change> = ["billing", "billing/invoice", "core/entity", "root"]
            .into_iter()
            .map(change)
            .collect();
        let changes: Vec<&Change> = all.iter().collect();
        let g = group(&changes, &sets);
        let ids = |v: &[&Change]| v.iter().map(|c| c.id.to_string()).collect::<Vec<_>>();
        assert_eq!(g.sets.len(), 2);
        assert_eq!(ids(&g.sets[0].changes), ["billing", "billing/invoice"]);
        assert_eq!(
            g.sets[0].elsewhere,
            ["gone"],
            "not pending in this checkout"
        );
        assert!(g.sets[1].changes.is_empty());
        assert_eq!(g.sets[1].elsewhere, ["core"]);
        assert_eq!(ids(&g.ungrouped), ["core/entity", "root"]);
        assert_eq!(g.first().unwrap().id.as_str(), "billing");

        // No sets: everything is ungrouped.
        let g = group(&changes, &[]);
        assert!(g.sets.is_empty());
        assert_eq!(g.ungrouped.len(), 4);
        assert_eq!(g.first().unwrap().id.as_str(), "billing");

        // A change two sets name (one being combined into the other) is under both.
        let mut twice = sets.clone();
        twice[1].documents.push("billing".into());
        let g = group(&changes, &twice);
        assert_eq!(ids(&g.sets[1].changes), ["billing"]);
        assert_eq!(ids(&g.ungrouped), ["core/entity", "root"]);
    }

    fn failed(stderr: &str) -> SetsStatus {
        interpret(Ok(RunOutput {
            success: false,
            stdout: vec![],
            stderr: stderr.as_bytes().to_vec(),
        }))
    }

    #[test]
    fn failures_fall_back_with_a_reason() {
        use Unavailable as U;
        let un = |u: U| SetsStatus::Unavailable(u);
        assert_eq!(interpret(Err(RunError::NotFound)), un(U::NotFound));
        assert_eq!(
            interpret(Err(RunError::TimedOut(TIMEOUT))),
            un(U::TimedOut(TIMEOUT))
        );
        assert_eq!(
            failed(
                "\u{1b}[31merror:\u{1b}[0m no GitHub token: set SCRIPTURE_GITHUB_TOKEN (or GITHUB_TOKEN / GH_TOKEN), or log in with `gh auth login`\n"
            ),
            un(U::NotSignedIn)
        );
        assert_eq!(
            failed("error: GitHub GET /repos/a/b/pulls returned 401: Bad credentials"),
            un(U::NotSignedIn)
        );
        assert_eq!(
            failed(
                "error: git fetch failed: fatal: unable to access 'https://github.com/a/b/': Could not resolve host: github.com"
            ),
            un(U::Offline)
        );
        assert_eq!(
            failed("error: unrecognized subcommand 'sets'\n\nUsage: scripture <COMMAND>"),
            un(U::Outdated)
        );
        assert_eq!(
            failed("error: this command needs a git repository"),
            un(U::NoGit)
        );
        assert_eq!(
            failed(
                "warning: something\nerror: can't determine the GitHub repository from the `origin` remote (\"https://bot:ghp_secret@example.com/x\"); set GITHUB_REPOSITORY"
            ),
            un(U::Failed(
                "can't determine the GitHub repository from the `origin` remote (\"https://***@example.com/x\"); set GITHUB_REPOSITORY"
                    .into()
            ))
        );
        assert_eq!(failed(""), un(U::Failed("`scripture sets` failed".into())));
        let long = format!("error: {}", "x".repeat(400));
        match failed(&long) {
            SetsStatus::Unavailable(U::Failed(m)) => assert_eq!(m.chars().count(), MAX_MESSAGE),
            other => panic!("{other:?}"),
        }
        // Success with output that isn't the JSON array.
        let bad = interpret(Ok(RunOutput {
            success: true,
            stdout: b"No change sets: nothing is pending".to_vec(),
            stderr: vec![],
        }));
        assert!(
            matches!(bad, SetsStatus::Unavailable(U::BadOutput(_))),
            "{bad:?}"
        );
        let ok = interpret(Ok(RunOutput {
            success: true,
            stdout: SAMPLE.as_bytes().to_vec(),
            stderr: vec![],
        }));
        assert!(matches!(ok, SetsStatus::Ready(s) if s.len() == 2));
    }

    #[test]
    fn fallback_messages() {
        assert_eq!(
            Unavailable::NotSignedIn.message(),
            "Merge status unavailable: not signed in to GitHub (run `scripture sets` in a terminal to see why)"
        );
        assert!(
            Unavailable::NotFound
                .message()
                .starts_with("Merge status unavailable: scripture not found")
        );
        assert_eq!(
            Unavailable::NoGit.message(),
            "Merge status unavailable: the workspace is not in a git repository"
        );
        assert!(
            Unavailable::TimedOut(TIMEOUT)
                .message()
                .contains("timed out after 30 s")
        );
        assert_eq!(Unavailable::BadOutput("eof".into()).detail(), Some("eof"));
    }

    #[test]
    fn finds_the_cli_next_to_the_app_then_on_path() {
        let dir = tempfile::tempdir().unwrap();
        let app_dir = dir.path().join("app");
        let path_dir = dir.path().join("bin");
        std::fs::create_dir_all(&app_dir).unwrap();
        std::fs::create_dir_all(&path_dir).unwrap();
        let path = std::env::join_paths([&path_dir]).unwrap();
        assert_eq!(find_cli_in(Some(&app_dir), Some(&path)), None);
        std::fs::write(path_dir.join(cli_name()), "").unwrap();
        assert_eq!(
            find_cli_in(Some(&app_dir), Some(&path)),
            Some(path_dir.join(cli_name()))
        );
        std::fs::write(app_dir.join(cli_name()), "").unwrap();
        assert_eq!(
            find_cli_in(Some(&app_dir), Some(&path)),
            Some(app_dir.join(cli_name()))
        );
        assert_eq!(find_cli_in(None, None), None);
    }

    #[test]
    fn the_command_runs_sets_as_json_in_the_repository_root() {
        let req = SetsRequest {
            repo_root: PathBuf::from("/repo"),
            spec_root: PathBuf::from("/repo/scripture"),
        };
        let cmd = command(Path::new("/bin/scripture"), &req);
        let args: Vec<&OsStr> = cmd.get_args().collect();
        assert_eq!(
            args,
            [
                "--color",
                "never",
                "--root",
                "/repo/scripture",
                "sets",
                "--format",
                "json"
            ]
        );
        assert_eq!(cmd.get_current_dir(), Some(Path::new("/repo")));
    }

    #[cfg(unix)]
    #[test]
    fn run_command_captures_output_and_times_out() {
        let mut sh = Command::new("sh");
        sh.args(["-c", "echo '[]'; echo oops >&2; exit 3"]);
        let out = run_command(sh, Duration::from_secs(10)).unwrap();
        assert!(!out.success);
        assert_eq!(out.stdout, b"[]\n");
        assert_eq!(out.stderr, b"oops\n");

        let mut slow = Command::new("sh");
        slow.args(["-c", "sleep 5"]);
        let t = Instant::now();
        let r = run_command(slow, Duration::from_millis(200));
        assert_eq!(r, Err(RunError::TimedOut(Duration::from_millis(200))));
        assert!(t.elapsed() < Duration::from_secs(3), "killed promptly");

        let missing = Command::new("/definitely/not/a/scripture");
        assert_eq!(
            run_command(missing, Duration::from_secs(1)),
            Err(RunError::NotFound)
        );
    }

    fn request() -> SetsRequest {
        SetsRequest {
            repo_root: PathBuf::from("/repo"),
            spec_root: PathBuf::from("/repo/scripture"),
        }
    }

    fn wait(l: &mut SetsLoader, f: impl Fn(&SetsLoader) -> bool) {
        let t = Instant::now();
        while !f(l) {
            l.poll();
            assert!(t.elapsed() < Duration::from_secs(5), "timed out");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn loader_runs_once_per_open_and_explicit_reload_and_throttles_watch_reloads() {
        let calls = Arc::new(AtomicUsize::new(0));
        let c = calls.clone();
        let runner: SetsRunner = Arc::new(move |_| {
            c.fetch_add(1, Ordering::SeqCst);
            Ok(RunOutput {
                success: true,
                stdout: b"[]".to_vec(),
                stderr: vec![],
            })
        });
        let mut l = SetsLoader::new(egui::Context::default(), runner);
        assert_eq!(l.status(), &SetsStatus::Checking);
        l.open(Some(request()));
        wait(&mut l, |l| matches!(l.status(), SetsStatus::Ready(_)));
        assert_eq!(l.runs(), 1);
        // A burst of watcher reloads within the interval runs nothing.
        for _ in 0..5 {
            l.rebuilt();
        }
        assert_eq!(l.runs(), 1);
        // Each explicit reload runs once.
        l.explicit_reload();
        assert_eq!(l.runs(), 2);
        wait(&mut l, |l| !l.in_flight);
        l.rebuilt(); // the reload's own snapshot
        assert_eq!(l.runs(), 2);
        // Once the interval has passed, a watcher reload runs again.
        l.last_started = Some(Instant::now() - WATCH_INTERVAL);
        l.rebuilt();
        assert_eq!(l.runs(), 3);
        wait(&mut l, |l| !l.in_flight);
        assert_eq!(calls.load(Ordering::SeqCst), 3);

        // No git: nothing runs, and the reason is recorded.
        l.open(None);
        assert_eq!(l.status(), &SetsStatus::Unavailable(Unavailable::NoGit));
        l.explicit_reload();
        l.rebuilt();
        assert_eq!(l.runs(), 3);
    }

    #[test]
    fn loader_coalesces_reloads_mid_run_and_drops_stale_results() {
        let (gate_tx, gate_rx) = mpsc::channel::<()>();
        let gate = Arc::new(Mutex::new(gate_rx));
        let runner: SetsRunner = Arc::new(move |req| {
            let _ = gate.lock().unwrap().recv();
            Ok(RunOutput {
                success: true,
                stdout: format!(r#"[{{"set": "{}"}}]"#, req.repo_root.display()).into_bytes(),
                stderr: vec![],
            })
        });
        let mut l = SetsLoader::new(egui::Context::default(), runner);
        l.open(Some(request()));
        l.explicit_reload();
        l.explicit_reload();
        assert_eq!(l.runs(), 1, "reloads mid-run queue one follow-up");
        gate_tx.send(()).unwrap();
        wait(&mut l, |l| l.runs() == 2);
        gate_tx.send(()).unwrap();
        wait(&mut l, |l| !l.in_flight);
        assert_eq!(l.runs(), 2);
        assert!(matches!(l.status(), SetsStatus::Ready(s) if s[0].set == "/repo"));

        // A run for a workspace that was replaced is ignored.
        l.open(Some(request()));
        l.open(Some(SetsRequest {
            repo_root: PathBuf::from("/other"),
            spec_root: PathBuf::from("/other"),
        }));
        gate_tx.send(()).unwrap();
        gate_tx.send(()).unwrap();
        wait(&mut l, |l| !l.in_flight);
        assert!(matches!(l.status(), SetsStatus::Ready(s) if s[0].set == "/other"));
    }
}
