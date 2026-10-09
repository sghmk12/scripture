//! Background loading and live reload (`scripture/desktop/watcher.md`).
//!
//! - The **loader thread** receives [`Request`]s and replies with [`Response`]s,
//!   calling `ctx.request_repaint()` after each reply. Reload requests that arrive
//!   while a build is running coalesce into a single follow-up build.
//! - The **watcher** (`notify`, recursive on the spec root) forwards relevant events
//!   to a debounce thread, which sends one `Reload` after 150 ms of quiet.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use eframe::egui;
use notify::{EventKind, RecursiveMode, Watcher};
use scripture_core::git::Git;
use scripture_core::lock::Lockfile;
use scripture_core::status::{self, BlobSource, NoBlobs, StatusReport};
use scripture_core::validate::{self, GlobProbe, ListGlobProbe, ValidateOptions};
use scripture_core::{Digest, EntityId, Graph, Workspace, workspace};

use crate::state::{DiagCounts, Snapshot};
use crate::theme::FallbackFont;

/// Trailing debounce for file-system events.
pub const DEBOUNCE: Duration = Duration::from_millis(150);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// Discover the workspace from a path and load it (replacing the current one).
    Open(PathBuf),
    /// Rebuild the current workspace.
    Reload,
    /// Read old spec content by digest (changes view).
    Blob(Digest),
}

pub enum Response {
    /// Discovery succeeded; loading has started.
    Opened {
        spec_root: PathBuf,
    },
    Snapshot(Arc<Snapshot>),
    LoadFailed {
        path: PathBuf,
        error: String,
    },
    Blob(Digest, Option<Arc<str>>),
    /// The file watcher could not start; manual reload still works.
    WatcherFailed(String),
    /// A system fallback font, read because the workspace text needs it.
    Font(FallbackFont, Vec<u8>),
}

/// The UI side of the loader: send requests, poll responses. Never blocks.
pub struct LoaderHandle {
    tx: Sender<Request>,
    rx: Receiver<Response>,
}

impl LoaderHandle {
    /// Spawns the loader thread. `watch` enables the file watcher.
    pub fn spawn(ctx: egui::Context, watch: bool) -> LoaderHandle {
        let (tx, req_rx) = mpsc::channel();
        let (resp_tx, rx) = mpsc::channel();
        let self_tx = tx.clone();
        std::thread::Builder::new()
            .name("scripture-loader".into())
            .spawn(move || {
                Loader {
                    ctx,
                    rx: req_rx,
                    self_tx,
                    out: resp_tx,
                    watch,
                    spec_root: None,
                    git: None,
                    watcher: None,
                    generation: 0,
                    fonts_sent: Vec::new(),
                }
                .run();
            })
            .expect("spawn loader thread");
        LoaderHandle { tx, rx }
    }

    pub fn send(&self, req: Request) {
        let _ = self.tx.send(req);
    }

    pub fn try_recv(&self) -> Option<Response> {
        self.rx.try_recv().ok()
    }
}

struct Loader {
    ctx: egui::Context,
    rx: Receiver<Request>,
    self_tx: Sender<Request>,
    out: Sender<Response>,
    watch: bool,
    spec_root: Option<PathBuf>,
    git: Option<Git>,
    watcher: Option<WatchHandle>,
    generation: u64,
    /// Fallback fonts already sent (or not found), at most once per process.
    fonts_sent: Vec<FallbackFont>,
}

impl Loader {
    fn run(mut self) {
        while let Ok(first) = self.rx.recv() {
            // Drain everything queued (e.g. during the previous build) and coalesce.
            let mut open = None;
            let mut reload = false;
            let mut blobs = Vec::new();
            for req in std::iter::once(first).chain(self.rx.try_iter()) {
                match req {
                    Request::Open(p) => {
                        open = Some(p);
                        reload = false;
                    }
                    Request::Reload => reload = true,
                    Request::Blob(d) => blobs.push(d),
                }
            }
            if !blobs.is_empty() {
                self.read_blobs(&blobs);
            }
            if let Some(path) = open {
                self.open(path);
            } else if reload {
                self.build();
            }
        }
    }

    fn reply(&self, r: Response) {
        let _ = self.out.send(r);
        self.ctx.request_repaint();
    }

    fn read_blobs(&self, digests: &[Digest]) {
        let map: HashMap<Digest, Option<String>> = match &self.git {
            Some(g) => g.read_blobs(digests).unwrap_or_default(),
            None => HashMap::new(),
        };
        for d in digests {
            let text = map.get(d).cloned().flatten().map(Arc::<str>::from);
            let _ = self.out.send(Response::Blob(*d, text));
        }
        self.ctx.request_repaint();
    }

    fn open(&mut self, path: PathBuf) {
        self.watcher = None;
        let spec_root = match workspace::discover(&path, None) {
            Ok(root) => root,
            Err(e) => {
                self.spec_root = None;
                self.reply(Response::LoadFailed {
                    path,
                    error: e.to_string(),
                });
                return;
            }
        };
        self.git = Git::discover(&spec_root).ok().flatten();
        self.spec_root = Some(spec_root.clone());
        let _ = self.out.send(Response::Opened {
            spec_root: spec_root.clone(),
        });
        // Watch before the first build so edits made during it trigger a follow-up.
        if self.watch {
            match start_watcher(&spec_root, self.self_tx.clone()) {
                Ok(w) => self.watcher = Some(w),
                Err(e) => self.reply(Response::WatcherFailed(e)),
            }
        }
        self.build();
    }

    fn build(&mut self) {
        let Some(root) = self.spec_root.clone() else {
            return;
        };
        self.generation += 1;
        match build_snapshot(&root, self.git.as_ref(), self.generation) {
            Ok(snap) => {
                let wanted: Vec<FallbackFont> = FallbackFont::ALL
                    .into_iter()
                    .filter(|f| !self.fonts_sent.contains(f) && needs_font(&snap.ws, *f))
                    .collect();
                self.reply(Response::Snapshot(Arc::new(snap)));
                for f in wanted {
                    self.fonts_sent.push(f);
                    if let Some(bytes) = f.candidates().iter().find_map(|p| std::fs::read(p).ok()) {
                        self.reply(Response::Font(f, bytes));
                    }
                }
            }
            Err(error) => self.reply(Response::LoadFailed { path: root, error }),
        }
    }
}

/// Code-root-relative literal directories that together contain every file the
/// workspace's `code:` globs can match; `None` when some glob can match anywhere.
pub fn code_glob_bases(ws: &Workspace) -> Option<BTreeSet<String>> {
    let mut bases = BTreeSet::new();
    for e in ws.entities() {
        for g in &e.code {
            let base = crate::links::glob_base(g);
            if base.is_empty() {
                return None;
            }
            bases.insert(base.to_string());
        }
    }
    Some(bases)
}

/// Code-root-relative paths of the files git sees (tracked, or untracked and not
/// ignored) that `code:` globs could match. Listing only under the globs' literal
/// base directories keeps this fast in large repositories, and is exact for the
/// S010 check (a glob can only match below its base).
fn code_files(git: &Git, ws: &Workspace) -> Option<Vec<String>> {
    let prefix = ws.roots.code_prefix.as_str();
    let pathspecs: Vec<String> = match code_glob_bases(ws) {
        Some(bases) if bases.is_empty() => return Some(Vec::new()),
        Some(bases) => bases
            .iter()
            .map(|b| format!(":(literal){prefix}{b}"))
            .collect(),
        None if prefix.is_empty() => Vec::new(),
        None => vec![format!(":(literal){}", prefix.trim_end_matches('/'))],
    };
    let mut args = vec![
        "ls-files",
        "-z",
        "--cached",
        "--others",
        "--exclude-standard",
    ];
    if !pathspecs.is_empty() {
        args.push("--");
        args.extend(pathspecs.iter().map(String::as_str));
    }
    let out = git.run(&args).ok()?;
    let mut files: Vec<String> = out
        .split('\0')
        .filter_map(|f| f.strip_prefix(prefix))
        .filter(|f| !f.is_empty())
        .map(str::to_string)
        .collect();
    files.sort();
    files.dedup();
    Some(files)
}

/// Repo paths under the spec directory with staged or unstaged changes (tracked files
/// only: untracked files have no index blob to compare against).
fn dirty_spec_paths(git: &Git, ws: &Workspace) -> HashSet<String> {
    let spec = if ws.roots.spec_prefix.is_empty() {
        ".".to_string()
    } else {
        ws.spec_dir()
    };
    let pathspec = format!(":(literal){spec}");
    let Ok(out) = git.run(&[
        "status",
        "--porcelain=v1",
        "-z",
        "--untracked-files=no",
        "--",
        &pathspec,
    ]) else {
        return HashSet::new();
    };
    let mut dirty = HashSet::new();
    let mut parts = out.split('\0');
    while let Some(rec) = parts.next() {
        if rec.len() < 4 {
            continue;
        }
        if rec.starts_with('R') || rec.starts_with('C') {
            parts.next(); // the original path
        }
        dirty.insert(rec[3..].to_string());
    }
    dirty
}

/// Builds a snapshot: `Workspace::load → Graph::build → validate → status::pending`,
/// with git (when available) for code globs, digest checks and old blobs.
pub fn build_snapshot(
    spec_root: &Path,
    git: Option<&Git>,
    generation: u64,
) -> Result<Snapshot, String> {
    let t0 = Instant::now();
    let ws = Workspace::load(spec_root).map_err(|e| e.to_string())?;
    let graph = Graph::build(&ws);
    let (lock, lock_error) = match Lockfile::load(&ws.lock_path()) {
        Ok(l) => (Some(l), None),
        Err(e) => (None, Some(e.to_string())),
    };
    let probe = git
        .and_then(|g| code_files(g, &ws))
        .map(|files| ListGlobProbe { files });
    let opts = ValidateOptions {
        lock: lock.as_ref(),
        lock_error: lock_error.clone(),
        code_probe: probe.as_ref().map(|p| p as &dyn GlobProbe),
    };
    let mut diagnostics = validate::validate(&ws, &graph, &opts);
    if let Some(g) = git {
        let pathspec = if ws.roots.spec_prefix.is_empty() {
            ".".to_string()
        } else {
            ws.spec_dir()
        };
        if let Ok(index) = g.index_blobs(&pathspec) {
            let dirty = dirty_spec_paths(g, &ws);
            diagnostics.extend(validate::digest_mismatches(&ws, &index, &dirty));
            scripture_core::diagnostic::normalize(&mut diagnostics);
        }
    }
    let status = match &lock {
        Some(l) => {
            let blobs: &dyn BlobSource = match git {
                Some(g) => g,
                None => &NoBlobs,
            };
            status::pending(&ws, l, blobs)
        }
        None => StatusReport::default(),
    };
    let mut counts = DiagCounts::default();
    let mut entity_counts: HashMap<EntityId, DiagCounts> = HashMap::new();
    for d in &diagnostics {
        counts.add(d.severity);
        let id = d
            .entity
            .clone()
            .filter(|id| ws.get(id.as_str()).is_some())
            .or_else(|| {
                d.path
                    .as_deref()
                    .and_then(|p| ws.by_path(p))
                    .map(|e| e.id.clone())
            });
        if let Some(id) = id {
            entity_counts.entry(id).or_default().add(d.severity);
        }
    }
    let pending = status
        .changes
        .iter()
        .enumerate()
        .map(|(i, c)| (c.id.clone(), i))
        .collect();
    Ok(Snapshot {
        generation,
        ws,
        graph,
        diagnostics,
        counts,
        entity_counts,
        lock,
        lock_error,
        status,
        pending,
        git: git.is_some(),
        build_time: t0.elapsed(),
    })
}

fn needs_font(ws: &Workspace, font: FallbackFont) -> bool {
    ws.entities()
        .iter()
        .any(|e| e.source.chars().any(|c| font.covers(c)))
}

/// Keeps the watcher alive; dropping it stops watching (and ends the debounce thread).
pub struct WatchHandle {
    _watcher: notify::RecommendedWatcher,
    _debounce: JoinHandle<()>,
}

/// True when an event can change the workspace: Markdown files, `scripture.toml`,
/// `scripture.lock`, or a removed/renamed directory. Anything under `.git/` is ignored.
pub fn is_relevant(event: &notify::Event) -> bool {
    if matches!(event.kind, EventKind::Access(_)) {
        return false;
    }
    let structural = matches!(
        event.kind,
        EventKind::Remove(_)
            | EventKind::Modify(notify::event::ModifyKind::Name(_))
            | EventKind::Any
    );
    event.paths.iter().any(|p| is_relevant_path(p, structural))
}

pub fn is_relevant_path(p: &Path, structural: bool) -> bool {
    if p.components().any(|c| c.as_os_str() == ".git") {
        return false;
    }
    let name = p
        .file_name()
        .map(|n| n.to_string_lossy())
        .unwrap_or_default();
    if name == "scripture.toml" || name == "scripture.lock" {
        return true;
    }
    match p.extension() {
        Some(ext) => ext.eq_ignore_ascii_case("md"),
        None => structural,
    }
}

/// Starts watching `spec_root`; relevant events become debounced `Reload`s.
pub fn start_watcher(spec_root: &Path, reload_tx: Sender<Request>) -> Result<WatchHandle, String> {
    let (ev_tx, ev_rx) = mpsc::channel::<()>();
    let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        if let Ok(ev) = res
            && is_relevant(&ev)
        {
            let _ = ev_tx.send(());
        }
    })
    .map_err(|e| format!("file watcher unavailable: {e}"))?;
    watcher
        .watch(spec_root, RecursiveMode::Recursive)
        .map_err(|e| format!("could not watch {}: {e}", spec_root.display()))?;
    let debounce = std::thread::Builder::new()
        .name("scripture-watch".into())
        .spawn(move || debounce_loop(&ev_rx, DEBOUNCE, || reload_tx.send(Request::Reload).is_ok()))
        .map_err(|e| e.to_string())?;
    Ok(WatchHandle {
        _watcher: watcher,
        _debounce: debounce,
    })
}

/// Trailing debounce: after an event, waits until `delay` passes with no further
/// events, then calls `fire` once. Returns when the event source disconnects or
/// `fire` returns false.
pub fn debounce_loop(rx: &Receiver<()>, delay: Duration, mut fire: impl FnMut() -> bool) {
    while rx.recv().is_ok() {
        loop {
            match rx.recv_timeout(delay) {
                Ok(()) => continue,
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
        if !fire() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn ten_saves_within_100ms_trigger_one_rebuild() {
        let (tx, rx) = mpsc::channel();
        let fired = Arc::new(AtomicUsize::new(0));
        let f = fired.clone();
        let t = std::thread::spawn(move || {
            debounce_loop(&rx, DEBOUNCE, || {
                f.fetch_add(1, Ordering::SeqCst);
                true
            })
        });
        for _ in 0..10 {
            tx.send(()).unwrap();
            std::thread::sleep(Duration::from_millis(10));
        }
        std::thread::sleep(DEBOUNCE + Duration::from_millis(150));
        assert_eq!(fired.load(Ordering::SeqCst), 1);
        // A later burst fires again.
        tx.send(()).unwrap();
        std::thread::sleep(DEBOUNCE + Duration::from_millis(150));
        assert_eq!(fired.load(Ordering::SeqCst), 2);
        drop(tx);
        t.join().unwrap();
    }

    #[test]
    fn watcher_sends_one_reload_for_a_burst_of_writes() {
        let dir = tempfile::tempdir().unwrap();
        let root = workspace::canonical(dir.path());
        std::fs::write(root.join("a.md"), "# A\n").unwrap();
        let (tx, rx) = mpsc::channel();
        let _w = start_watcher(&root, tx).unwrap();
        // Give the watcher a moment to arm (FSEvents starts asynchronously).
        std::thread::sleep(Duration::from_millis(300));
        for i in 0..10 {
            std::fs::write(root.join("a.md"), format!("# A {i}\n")).unwrap();
            std::thread::sleep(Duration::from_millis(5));
        }
        let first = rx.recv_timeout(Duration::from_secs(5));
        assert_eq!(first, Ok(Request::Reload));
        // Non-Markdown files are ignored.
        std::fs::write(root.join("image.png"), "x").unwrap();
        assert!(
            rx.recv_timeout(Duration::from_millis(600)).is_err(),
            "exactly one reload"
        );
    }

    fn git(dir: &Path, args: &[&str]) -> bool {
        std::process::Command::new("git")
            .args(args)
            .current_dir(dir)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }

    #[test]
    fn scoped_code_listing_matches_a_full_listing() {
        let dir = tempfile::tempdir().unwrap();
        let repo = workspace::canonical(dir.path());
        if !git(&repo, &["init", "-q"]) {
            return; // git unavailable
        }
        let w = |rel: &str, text: &str| {
            let p = repo.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        };
        w(".gitignore", "target/\n");
        w("src/a.rs", "");
        w("src/deep/b.rs", "");
        w("target/debug/x.rs", "");
        w("Cargo.toml", "");
        w("scripture/scripture.toml", "version = 1\n");
        w(
            "scripture/README.md",
            "---\ncode: [src/**/*.rs, lib/*.rs, Cargo.toml, target/**, \"src/deep/*.rs\"]\n---\n# R\n",
        );
        w("scripture/other.md", "---\ncode: [missing/**]\n---\n# O\n");
        let g = Git::discover(&repo).unwrap().unwrap();
        let ws = Workspace::load(&repo.join("scripture")).unwrap();
        let graph = Graph::build(&ws);
        let s010 = |files: Vec<String>| {
            let probe = ListGlobProbe { files };
            let opts = ValidateOptions {
                code_probe: Some(&probe),
                ..Default::default()
            };
            validate::validate(&ws, &graph, &opts)
                .into_iter()
                .filter(|d| d.code == scripture_core::Code::CodeGlobUnmatched)
                .map(|d| d.message)
                .collect::<Vec<_>>()
        };
        let full = g.ls_files("").unwrap();
        let scoped = code_files(&g, &ws).unwrap();
        assert!(scoped.len() < full.len(), "{scoped:?}");
        let expected = s010(full);
        assert_eq!(s010(scoped), expected);
        assert_eq!(expected.len(), 3, "{expected:?}"); // lib/*.rs, target/** (ignored), missing/**
    }

    #[test]
    fn relevance_filter() {
        assert!(is_relevant_path(Path::new("/w/billing/invoice.md"), false));
        assert!(is_relevant_path(Path::new("/w/scripture.toml"), false));
        assert!(is_relevant_path(Path::new("/w/scripture.lock"), false));
        assert!(!is_relevant_path(Path::new("/w/diagram.png"), false));
        assert!(!is_relevant_path(Path::new("/w/.git/index.md"), false));
        assert!(!is_relevant_path(Path::new("/w/billing"), false));
        assert!(is_relevant_path(Path::new("/w/billing"), true));
    }

    #[test]
    fn builds_a_snapshot_without_git() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(root.join("scripture.toml"), "version = 1\n").unwrap();
        std::fs::write(
            root.join("README.md"),
            "# Root\n\nSee [a](./a.md) and [x](./x.md).\n",
        )
        .unwrap();
        std::fs::write(root.join("a.md"), "---\nkind: module\n---\n# A\n").unwrap();
        let snap = build_snapshot(root, None, 1).unwrap();
        assert_eq!(snap.ws.entities().len(), 2);
        assert_eq!(snap.start_id().unwrap().as_str(), "root");
        assert!(
            snap.counts.warnings >= 1,
            "broken link to x.md: {:?}",
            snap.diagnostics
        );
        assert!(snap.counts_for("root").warnings >= 1);
        // Empty lock: everything syncable is pending as added.
        assert_eq!(snap.status.changes.len(), 2);
        assert!(snap.is_pending("a"));
    }
}

#[cfg(test)]
mod profile {
    /// `cargo test --release -p scripture-desktop --lib profile_build -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn profile_build() {
        use std::time::Instant;
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripture");
        let root = scripture_core::workspace::canonical(&root);
        let t = Instant::now();
        let git = scripture_core::git::Git::discover(&root).ok().flatten();
        eprintln!("git discover {:?}", t.elapsed());
        let t = Instant::now();
        let ws = scripture_core::Workspace::load(&root).unwrap();
        eprintln!("load {:?}", t.elapsed());
        let t = Instant::now();
        let g = scripture_core::Graph::build(&ws);
        eprintln!("graph {:?}", t.elapsed());
        let git = git.unwrap();
        let t = Instant::now();
        let files = super::code_files(&git, &ws).unwrap();
        eprintln!("ls-files {:?} ({} files)", t.elapsed(), files.len());
        let t = Instant::now();
        let probe = scripture_core::validate::ListGlobProbe { files };
        let opts = scripture_core::validate::ValidateOptions {
            lock: None,
            lock_error: None,
            code_probe: Some(&probe),
        };
        let d = scripture_core::validate::validate(&ws, &g, &opts);
        eprintln!("validate {:?} ({} diags)", t.elapsed(), d.len());
        let t = Instant::now();
        let _ = git.index_blobs("scripture");
        eprintln!("index_blobs {:?}", t.elapsed());
        let t = Instant::now();
        let _ = super::dirty_spec_paths(&git, &ws);
        eprintln!("status (spec dir, tracked) {:?}", t.elapsed());
        let t = Instant::now();
        let lock = scripture_core::Lockfile::load(&ws.lock_path()).unwrap();
        let _ = scripture_core::status::pending(&ws, &lock, &git);
        eprintln!("pending {:?}", t.elapsed());
        let t = Instant::now();
        let _ = super::build_snapshot(&root, Some(&git), 1).unwrap();
        eprintln!("full build {:?}", t.elapsed());
    }
}
