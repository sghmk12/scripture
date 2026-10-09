//! Invariants enforced on the working tree regardless of agent behaviour
//! (scripture/cli/guard.md): preflight, snapshot/restore of the spec root and
//! protected paths, `.git` integrity, HEAD/refs checks, and the agent's change set.
//!
//! Restore is no-follow and best-effort. Paths are OS paths, never lossy strings, so a
//! name that isn't UTF-8 is restored like any other. Nothing is read, removed or
//! written through a link the agent may have planted. Every step is attempted even
//! when an earlier one fails, and the failures are reported together at the end.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::fmt::Display;
use std::io::{self, Read as _, Write as _};
use std::path::{Component, Path, PathBuf};

use anyhow::Context as _;
use globset::{GlobSet, GlobSetBuilder};
use scripture_core::config::Config;
use scripture_core::git::Git;
use serde::{Deserialize, Serialize};

use crate::exit::{USAGE, fail};

/// Built-in protected paths (sync model §7.3), repo-relative globs.
pub const PROTECTED: &[&str] = &[
    ".github/**",
    ".claude/**",
    ".mcp.json",
    "CLAUDE.md",
    "CLAUDE.local.md",
    "AGENTS.md",
    "**/CODEOWNERS",
    "**/.gitattributes",
    ".gitmodules",
    "**/scripture.toml",
    "rust-toolchain",
    "rust-toolchain.toml",
    ".cargo/**",
];

/// Directories walked in full (including git-ignored files) when snapshotting.
const WALK_FULLY: &[&str] = &[".github", ".claude", ".cargo"];

/// Protected-path globs, matched **case-insensitively** so `.Claude/` or `claude.md`
/// can't alias protected paths on case-insensitive file systems.
pub fn protected_globs(cfg: &Config) -> anyhow::Result<GlobSet> {
    let mut b = GlobSetBuilder::new();
    for p in PROTECTED
        .iter()
        .map(|s| s.to_string())
        .chain(cfg.guard.protected_paths.iter().cloned())
    {
        let glob = globset::GlobBuilder::new(&p)
            .case_insensitive(true)
            .literal_separator(false)
            .build()
            .with_context(|| format!("invalid protected path glob `{p}`"))?;
        b.add(glob);
    }
    Ok(b.build()?)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "path", rename_all = "snake_case")]
pub enum Violation {
    SpecCreated(String),
    SpecModified(String),
    SpecDeleted(String),
    LockModified(String),
    ProtectedCreated(String),
    ProtectedModified(String),
    ProtectedDeleted(String),
    GitFileModified(String),
    HeadMoved(String),
    BranchSwitched(String),
    RefCreated(String),
    RefModified(String),
    RefDeleted(String),
    /// A directory above a guarded path was replaced by a link or a file.
    DirReplaced(String),
}

impl Violation {
    pub fn describe(&self) -> String {
        match self {
            Violation::SpecCreated(p) => format!("created spec file {p} (removed)"),
            Violation::SpecModified(p) => format!("modified spec file {p} (restored)"),
            Violation::SpecDeleted(p) => format!("deleted spec file {p} (restored)"),
            Violation::LockModified(p) => format!("modified the lock {p} (restored)"),
            Violation::ProtectedCreated(p) => format!("created protected file {p} (removed)"),
            Violation::ProtectedModified(p) => format!("modified protected file {p} (restored)"),
            Violation::ProtectedDeleted(p) => format!("deleted protected file {p} (restored)"),
            Violation::GitFileModified(p) => format!("modified git internals {p} (restored)"),
            Violation::HeadMoved(p) => format!("moved HEAD ({p}); reset softly"),
            Violation::BranchSwitched(p) => format!("switched branch ({p}); switched back"),
            Violation::RefCreated(p) => format!("created ref {p} (deleted)"),
            Violation::RefModified(p) => format!("moved ref {p} (restored)"),
            Violation::RefDeleted(p) => format!("deleted ref {p} (restored)"),
            Violation::DirReplaced(p) => {
                format!("replaced directory {p} with a link or file (made a directory again)")
            }
        }
    }
}

/// State recorded before the agent runs.
#[derive(Debug, Clone)]
pub struct Preflight {
    /// Repo-relative paths that were dirty before the run.
    pub before: BTreeSet<String>,
}

/// Checks the repository is in a state where agent changes are attributable.
pub fn preflight(git: &Git, spec_prefix: &str, allow_dirty: bool) -> anyhow::Result<Preflight> {
    let (major, minor) = Git::version().unwrap_or((0, 0));
    if (major, minor) < (2, 38) {
        return Err(fail(
            USAGE,
            format!("git ≥ 2.38 is required (found {major}.{minor})"),
        ));
    }
    if spec_prefix.is_empty() {
        return Err(fail(
            USAGE,
            "the spec root must be a subdirectory of the repository to run agents",
        ));
    }
    if git.object_format().unwrap_or_default() != "sha1" {
        return Err(fail(USAGE, "SHA-256 repositories are not supported yet"));
    }
    if let Some(op) = git.operation_in_progress() {
        return Err(fail(
            USAGE,
            format!("a {op} is in progress; finish or abort it first"),
        ));
    }
    let status = git.status().context("git status failed")?;
    let outside: Vec<&str> = status
        .iter()
        .map(|e| e.path.as_str())
        .filter(|p| !in_prefix(p, spec_prefix))
        .collect();
    if !outside.is_empty() && !allow_dirty {
        let shown: Vec<&str> = outside.iter().take(5).copied().collect();
        return Err(fail(
            USAGE,
            format!(
                "the working tree has changes outside the spec ({}{}); commit or stash them so the agent's changes are attributable, or pass --allow-dirty",
                shown.join(", "),
                if outside.len() > 5 { ", …" } else { "" }
            ),
        ));
    }
    Ok(Preflight {
        before: status.into_iter().map(|e| e.path).collect(),
    })
}

/// A file or a symbolic link, as `lstat` sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Entry {
    File { bytes: Vec<u8>, mode: u32 },
    Link(PathBuf),
}

/// What `lstat` finds at a path.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Kind {
    Dir,
    Missing,
    Link(PathBuf),
    Other,
}

/// The hooks directory: absent (or not a directory), a link, or its top-level entries.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Hooks {
    Absent,
    Link(PathBuf),
    Dir(BTreeMap<OsString, Entry>),
}

/// A file in the git directory (or a worktree's `.git` file), with the `lstat` kinds of
/// its parent directories below `base`.
#[derive(Debug, Clone)]
struct GitFile {
    base: PathBuf,
    rel: PathBuf,
    parents: Vec<Kind>,
    entry: Option<Entry>,
}

/// A ref's value: the ref it points to (symbolic), or the object it names.
#[derive(Debug, Clone, PartialEq, Eq)]
enum RefValue {
    Symbolic(Vec<u8>),
    Direct(Vec<u8>),
}

/// Everything restore needs to undo agent edits.
#[derive(Debug, Clone)]
pub struct Snapshot {
    repo: PathBuf,
    spec_prefix: String,
    spec: BTreeMap<PathBuf, Entry>,
    spec_dirs: BTreeSet<PathBuf>,
    protected: BTreeMap<PathBuf, Entry>,
    git_files: Vec<GitFile>,
    hooks_dir: PathBuf,
    hooks: Hooks,
    refs: BTreeMap<Vec<u8>, RefValue>,
    head: Option<String>,
    /// HEAD's symbolic target (`refs/heads/main`); `None` when detached.
    head_ref: Option<Vec<u8>>,
}

/// Problems met while snapshotting or restoring, collected so one failure never stops
/// the remaining steps.
#[derive(Default)]
struct Problems(Vec<String>);

impl Problems {
    fn add(&mut self, what: impl Display, err: impl Display) {
        self.0.push(format!("{what}: {err:#}"));
    }

    /// The value, or `None` after recording the error.
    fn ok<T, E: Display>(&mut self, r: Result<T, E>, what: impl FnOnce() -> String) -> Option<T> {
        match r {
            Ok(v) => Some(v),
            Err(e) => {
                self.add(what(), e);
                None
            }
        }
    }
}

fn missing(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
    )
}

fn kind(path: &Path) -> io::Result<Kind> {
    match std::fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_symlink() => Ok(Kind::Link(std::fs::read_link(path)?)),
        Ok(m) if m.is_dir() => Ok(Kind::Dir),
        Ok(_) => Ok(Kind::Other),
        Err(e) if missing(&e) => Ok(Kind::Missing),
        Err(e) => Err(e),
    }
}

/// The parent directories of `rel` (relative to `base`), top-down.
fn parents(rel: &Path) -> impl Iterator<Item = Component<'_>> {
    rel.parent().into_iter().flat_map(Path::components)
}

/// `lstat` kinds of the parent directories of `rel` below `base`.
fn parent_kinds(base: &Path, rel: &Path) -> io::Result<Vec<Kind>> {
    let mut cur = base.to_path_buf();
    let mut out = Vec::new();
    for c in parents(rel) {
        cur.push(c);
        out.push(kind(&cur)?);
    }
    Ok(out)
}

/// Whether every parent directory of `rel` below `base` is a real directory. Checked
/// top-down with `lstat`, so nothing is resolved through a link.
fn parents_real(base: &Path, rel: &Path) -> io::Result<bool> {
    let mut cur = base.to_path_buf();
    for c in parents(rel) {
        cur.push(c);
        if kind(&cur)? != Kind::Dir {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Whether the parents of a git file are as they were: unchanged, or only created or
/// removed as plain directories.
fn compatible(then: &[Kind], now: &[Kind]) -> bool {
    let plain = |k: &Kind| matches!(k, Kind::Dir | Kind::Missing);
    then.len() == now.len()
        && then
            .iter()
            .zip(now)
            .all(|(a, b)| a == b || (plain(a) && plain(b)))
}

/// Makes `dir` (relative to `base`) and each of its ancestors a real directory. Links
/// and files are unlinked (never followed) and replaced; missing directories are
/// created. Replaced paths are appended to `replaced`.
fn make_real_dirs(base: &Path, dir: &Path, replaced: &mut Vec<PathBuf>) -> io::Result<()> {
    let mut cur = base.to_path_buf();
    let mut sub = PathBuf::new();
    for c in dir.components() {
        cur.push(c);
        sub.push(c);
        match kind(&cur)? {
            Kind::Dir => {}
            Kind::Missing => std::fs::create_dir(&cur)?,
            Kind::Link(_) | Kind::Other => {
                unlink(&cur)?;
                std::fs::create_dir(&cur)?;
                replaced.push(sub.clone());
            }
        }
    }
    Ok(())
}

fn unlink(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        // Windows removes a link to a directory with `remove_dir`.
        Err(e) if cfg!(windows) => std::fs::remove_dir(path).map_err(|_| e),
        r => r,
    }
}

/// Removes whatever is at `path` without following it (a directory recursively).
fn remove_entry(path: &Path) -> io::Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() => std::fs::remove_dir_all(path),
        Ok(_) => unlink(path),
        Err(e) if missing(&e) => Ok(()),
        Err(e) => Err(e),
    }
}

#[cfg(unix)]
fn mode_of(meta: &std::fs::Metadata) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode() & 0o7777
}

#[cfg(not(unix))]
fn mode_of(_: &std::fs::Metadata) -> u32 {
    0o644
}

/// Reads the file or link at `path` (`lstat`; a file is opened no-follow). `None` for
/// directories, other file types and missing paths. The caller vouches for the parents.
fn read_entry(path: &Path) -> io::Result<Option<Entry>> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if missing(&e) => return Ok(None),
        Err(e) => return Err(e),
    };
    if meta.file_type().is_symlink() {
        return Ok(Some(Entry::Link(std::fs::read_link(path)?)));
    }
    if !meta.is_file() {
        return Ok(None);
    }
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let mut file = opts.open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Ok(None);
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(Some(Entry::File {
        bytes,
        mode: mode_of(&meta),
    }))
}

/// [`read_entry`] for `base/rel`, which is `None` when a parent directory below `base`
/// is a link or a file: whatever is there isn't inside `base`.
fn read_entry_at(base: &Path, rel: &Path) -> io::Result<Option<Entry>> {
    if !parents_real(base, rel)? {
        return Ok(None);
    }
    read_entry(&base.join(rel))
}

/// Replaces whatever is at `path` with `entry`. The caller vouches for the parents; the
/// old entry is unlinked first and the file created exclusively, so a link is never
/// written through.
fn put(path: &Path, entry: &Entry) -> io::Result<()> {
    remove_entry(path)?;
    match entry {
        Entry::File { bytes, mode } => {
            let mut opts = std::fs::OpenOptions::new();
            opts.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(*mode).custom_flags(libc::O_NOFOLLOW);
            }
            let mut file = opts.open(path)?;
            file.write_all(bytes)?;
            #[cfg(unix)]
            {
                // The umask applied at creation.
                use std::os::unix::fs::PermissionsExt;
                file.set_permissions(std::fs::Permissions::from_mode(*mode))?;
            }
            #[cfg(not(unix))]
            let _ = mode;
        }
        Entry::Link(target) => {
            #[cfg(unix)]
            std::os::unix::fs::symlink(target, path)?;
            #[cfg(not(unix))]
            let _ = target;
        }
    }
    Ok(())
}

/// Writes `entry` at `base/rel`, first making every parent a real directory.
fn write_entry(
    base: &Path,
    rel: &Path,
    entry: &Entry,
    replaced: &mut Vec<PathBuf>,
) -> io::Result<()> {
    if let Some(parent) = rel.parent() {
        make_real_dirs(base, parent, replaced)?;
    }
    put(&base.join(rel), entry)
}

/// A repo-relative path for messages (lossy, `/`-separated).
fn show(rel: &Path) -> String {
    rel.components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

fn lossy(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

#[cfg(unix)]
fn os_from_bytes(b: &[u8]) -> OsString {
    use std::os::unix::ffi::OsStrExt;
    OsStr::from_bytes(b).to_os_string()
}

/// Git prints paths and ref names as UTF-8 on Windows.
#[cfg(not(unix))]
fn os_from_bytes(b: &[u8]) -> OsString {
    OsString::from(String::from_utf8_lossy(b).into_owned())
}

/// A non-empty relative path made only of normal components (no `..`, no root).
fn repo_relative(p: &Path) -> bool {
    p.components().next().is_some() && p.components().all(|c| matches!(c, Component::Normal(_)))
}

fn spec_dir(spec_prefix: &str) -> PathBuf {
    PathBuf::from(spec_prefix.trim_end_matches('/'))
}

/// Walks `dir` (repo-relative) without following links: (files and links, directories).
/// `dir` itself is recorded as an entry when it is a link or a file, and nothing is
/// walked when one of its parents isn't a real directory.
fn walk_tree(
    repo: &Path,
    dir: &Path,
    problems: &mut Problems,
) -> (BTreeMap<PathBuf, Entry>, BTreeSet<PathBuf>) {
    let mut entries = BTreeMap::new();
    let mut dirs = BTreeSet::new();
    let root = repo.join(dir);
    let what = || format!("could not inspect {}", show(dir));
    match problems.ok(parents_real(repo, dir), what) {
        Some(true) => {}
        _ => return (entries, dirs),
    }
    match problems.ok(kind(&root), what) {
        Some(Kind::Dir) => {}
        Some(Kind::Link(_) | Kind::Other) => {
            if let Some(Some(e)) = problems.ok(read_entry(&root), what) {
                entries.insert(dir.to_path_buf(), e);
            }
            return (entries, dirs);
        }
        Some(Kind::Missing) | None => return (entries, dirs),
    }
    let walk = walkdir::WalkDir::new(&root)
        .follow_links(false)
        .follow_root_links(false);
    for item in walk {
        let Some(item) = problems.ok(item, || format!("could not walk {}", show(dir))) else {
            continue;
        };
        let Ok(rel) = item.path().strip_prefix(repo) else {
            continue;
        };
        let rel = rel.to_path_buf();
        if item.file_type().is_dir() {
            dirs.insert(rel);
        } else if let Some(Some(e)) = problems.ok(read_entry(item.path()), || {
            format!("could not read {}", show(&rel))
        }) {
            entries.insert(rel, e);
        }
    }
    (entries, dirs)
}

/// Tracked and untracked (non-ignored) files as OS paths, so a name that isn't UTF-8
/// can't hide every other file from the guard.
fn ls_files(git: &Git) -> anyhow::Result<Vec<PathBuf>> {
    let out = git.run_raw([
        "ls-files",
        "-z",
        "--cached",
        "--others",
        "--exclude-standard",
    ])?;
    anyhow::ensure!(
        out.status.success(),
        "`git ls-files` failed: {}",
        String::from_utf8_lossy(&out.stderr).trim()
    );
    let mut files = Vec::new();
    for raw in out.stdout.split(|&b| b == 0).filter(|s| !s.is_empty()) {
        let path = PathBuf::from(os_from_bytes(raw));
        anyhow::ensure!(
            repo_relative(&path),
            "`git ls-files` printed an unexpected path {}",
            path.display()
        );
        files.push(path);
    }
    files.sort();
    files.dedup();
    Ok(files)
}

fn protected_entries(
    git: &Git,
    repo: &Path,
    globs: &GlobSet,
    problems: &mut Problems,
) -> BTreeMap<PathBuf, Entry> {
    let mut out = BTreeMap::new();
    if let Some(files) = problems.ok(ls_files(git), || "could not list files".into()) {
        for f in files.into_iter().filter(|f| globs.is_match(f)) {
            if let Some(Some(e)) = problems.ok(read_entry_at(repo, &f), || {
                format!("could not read {}", show(&f))
            }) {
                out.insert(f, e);
            }
        }
    }
    for d in WALK_FULLY {
        let (entries, _) = walk_tree(repo, Path::new(d), problems);
        out.extend(entries);
    }
    // Literal protected names are checked on disk as well: a `.gitignore` entry (which
    // the agent may write) must not hide a planted `CLAUDE.md` from the listing above.
    for p in PROTECTED.iter().filter(|p| !p.contains(['*', '?', '['])) {
        if out
            .keys()
            .any(|k| k.to_string_lossy().eq_ignore_ascii_case(p))
        {
            continue;
        }
        let rel = PathBuf::from(p);
        if let Some(Some(e)) =
            problems.ok(read_entry_at(repo, &rel), || format!("could not read {p}"))
        {
            out.insert(rel, e);
        }
    }
    out
}

/// Git files restored byte for byte, as (base, path below base), and the hooks
/// directory.
fn git_internal_files(git: &Git) -> (Vec<(PathBuf, PathBuf)>, PathBuf) {
    let git_dir = git.git_dir().to_path_buf();
    let common = git.common_dir().unwrap_or_else(|_| git_dir.clone());
    let rel = |parts: &[&str]| parts.iter().collect::<PathBuf>();
    let mut files = vec![
        (common.clone(), rel(&["config"])),
        (common.clone(), rel(&["info", "attributes"])),
        (common.clone(), rel(&["info", "exclude"])),
        (common.clone(), rel(&["objects", "info", "alternates"])),
        (common.clone(), rel(&["config.worktree"])),
        (git_dir.clone(), rel(&["config.worktree"])),
        // Would redirect this git directory's config, refs and objects elsewhere.
        (git_dir, rel(&["commondir"])),
    ];
    // A linked worktree's `.git` file names the git directory it uses.
    let root = git.root();
    if std::fs::symlink_metadata(root.join(".git")).is_ok_and(|m| m.is_file()) {
        files.push((root.to_path_buf(), rel(&[".git"])));
    }
    files.sort();
    files.dedup();
    (files, common.join("hooks"))
}

fn read_hooks(dir: &Path) -> io::Result<Hooks> {
    Ok(match kind(dir)? {
        Kind::Link(target) => Hooks::Link(target),
        Kind::Dir => {
            let mut hooks = BTreeMap::new();
            for item in std::fs::read_dir(dir)? {
                let item = item?;
                if let Some(e) = read_entry(&item.path())? {
                    hooks.insert(item.file_name(), e);
                }
            }
            Hooks::Dir(hooks)
        }
        Kind::Missing | Kind::Other => Hooks::Absent,
    })
}

/// Runs git, failing on a non-zero exit.
fn git_ok<S: AsRef<OsStr>>(git: &Git, args: &[S]) -> anyhow::Result<()> {
    let out = git.run_raw(args)?;
    anyhow::ensure!(
        out.status.success(),
        "`git {}` failed: {}",
        args.iter()
            .map(|a| a.as_ref().to_string_lossy())
            .collect::<Vec<_>>()
            .join(" "),
        String::from_utf8_lossy(&out.stderr).trim()
    );
    Ok(())
}

/// Every ref (`for-each-ref`, including symbolic ones) by raw name.
fn read_refs(git: &Git) -> anyhow::Result<BTreeMap<Vec<u8>, RefValue>> {
    let out = git.run_raw([
        "for-each-ref",
        "--format=%(refname)%00%(objectname)%00%(symref)",
    ])?;
    anyhow::ensure!(
        out.status.success(),
        "`git for-each-ref` failed: {}",
        String::from_utf8_lossy(&out.stderr).trim()
    );
    let mut refs = BTreeMap::new();
    for line in out.stdout.split(|&b| b == b'\n').filter(|l| !l.is_empty()) {
        let mut fields = line.split(|&b| b == 0);
        let (Some(name), Some(oid), Some(target)) = (fields.next(), fields.next(), fields.next())
        else {
            anyhow::bail!("unexpected `git for-each-ref` output: {}", lossy(line));
        };
        let value = if target.is_empty() {
            RefValue::Direct(oid.to_vec())
        } else {
            RefValue::Symbolic(target.to_vec())
        };
        refs.insert(name.to_vec(), value);
    }
    Ok(refs)
}

/// HEAD's symbolic target, or `None` when HEAD is detached.
fn symbolic_head(git: &Git) -> anyhow::Result<Option<Vec<u8>>> {
    let out = git.run_raw(["symbolic-ref", "--quiet", "HEAD"])?;
    match out.status.code() {
        Some(0) => {
            let mut name = out.stdout;
            while name.last().is_some_and(|b| matches!(b, b'\n' | b'\r')) {
                name.pop();
            }
            Ok(Some(name))
        }
        // `--quiet`: HEAD is detached.
        Some(1) => Ok(None),
        _ => anyhow::bail!(
            "`git symbolic-ref HEAD` failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ),
    }
}

/// A branch name for messages.
fn short_ref(head_ref: Option<&[u8]>) -> String {
    match head_ref {
        Some(name) => {
            let name = lossy(name);
            name.strip_prefix("refs/heads/")
                .unwrap_or(&name)
                .to_string()
        }
        None => "detached".into(),
    }
}

pub fn snapshot(git: &Git, spec_prefix: &str, globs: &GlobSet) -> anyhow::Result<Snapshot> {
    let repo = git.root().to_path_buf();
    let dir = spec_dir(spec_prefix);
    anyhow::ensure!(
        repo_relative(&dir),
        "the spec root `{spec_prefix}` must be a subdirectory of the repository"
    );
    // Restore makes the spec root's parents real directories, so they must be already.
    let kinds = parent_kinds(&repo, &dir).context("could not inspect the spec root")?;
    if let Some(i) = kinds
        .iter()
        .position(|k| !matches!(k, Kind::Dir | Kind::Missing))
    {
        let at: PathBuf = dir.components().take(i + 1).collect();
        anyhow::bail!(
            "the spec root {} lies beyond {}, which is a link or a file; the guard can't protect it",
            show(&dir),
            show(&at)
        );
    }
    let mut problems = Problems::default();
    let (spec, spec_dirs) = walk_tree(&repo, &dir, &mut problems);
    let protected = protected_entries(git, &repo, globs, &mut problems);
    let (files, hooks_dir) = git_internal_files(git);
    let mut git_files = Vec::new();
    for (base, rel) in files {
        let path = base.join(&rel);
        let what = || format!("could not read {}", path.display());
        let parents = problems.ok(parent_kinds(&base, &rel), what);
        let entry = problems.ok(read_entry(&path), what);
        if let (Some(parents), Some(entry)) = (parents, entry) {
            git_files.push(GitFile {
                base,
                rel,
                parents,
                entry,
            });
        }
    }
    let hooks = problems
        .ok(read_hooks(&hooks_dir), || {
            format!("could not read {}", hooks_dir.display())
        })
        .unwrap_or(Hooks::Absent);
    let refs = problems
        .ok(read_refs(git), || "could not list refs".into())
        .unwrap_or_default();
    let head = problems
        .ok(git.head(), || "could not read HEAD".into())
        .flatten();
    let head_ref = problems
        .ok(symbolic_head(git), || "could not read HEAD".into())
        .flatten();
    if !problems.0.is_empty() {
        anyhow::bail!(
            "could not snapshot the working tree:\n  - {}",
            problems.0.join("\n  - ")
        );
    }
    Ok(Snapshot {
        repo,
        spec_prefix: spec_prefix.to_string(),
        spec,
        spec_dirs,
        protected,
        git_files,
        hooks_dir,
        hooks,
        refs,
        head,
        head_ref,
    })
}

/// Copies an entry the agent left into `reverted/` for the user to inspect.
fn save_reverted(reverted: &Path, path: &Path, entry: &Entry) {
    let dest = reverted.join(path);
    if let Some(parent) = dest.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = match entry {
        Entry::File { bytes, .. } => std::fs::write(&dest, bytes),
        Entry::Link(target) => std::fs::write(
            dest.with_extension("symlink.txt"),
            target.to_string_lossy().as_bytes(),
        ),
    };
}

/// Restores `current` (repo-relative entries) to `expected`. `on` gets each difference:
/// `'C'`reated, `'M'`odified or `'D'`eleted.
fn restore_set(
    repo: &Path,
    expected: &BTreeMap<PathBuf, Entry>,
    current: &BTreeMap<PathBuf, Entry>,
    reverted: &Path,
    problems: &mut Problems,
    replaced: &mut Vec<PathBuf>,
    mut on: impl FnMut(&Path, char),
) {
    for (path, entry) in current {
        match expected.get(path) {
            None => {
                save_reverted(reverted, path, entry);
                // Never through a link: a parent that isn't a real directory means the
                // entry isn't inside the repository any more.
                let removed = parents_real(repo, path).and_then(|real| {
                    if real {
                        remove_entry(&repo.join(path))
                    } else {
                        Err(io::Error::other("a parent directory is a link or a file"))
                    }
                });
                problems.ok(removed, || format!("could not remove {}", show(path)));
                on(path, 'C');
            }
            Some(e) if e != entry => {
                save_reverted(reverted, path, entry);
                problems.ok(write_entry(repo, path, e, replaced), || {
                    format!("could not restore {}", show(path))
                });
                on(path, 'M');
            }
            Some(_) => {}
        }
    }
    for (path, entry) in expected {
        if !current.contains_key(path) {
            problems.ok(write_entry(repo, path, entry, replaced), || {
                format!("could not restore {}", show(path))
            });
            on(path, 'D');
        }
    }
}

fn restore_git_files(snap: &Snapshot, v: &mut Vec<Violation>, problems: &mut Problems) {
    for f in &snap.git_files {
        let path = f.base.join(&f.rel);
        let shown = path.display().to_string();
        let Some(parents) = problems.ok(parent_kinds(&f.base, &f.rel), || {
            format!("could not inspect {shown}")
        }) else {
            continue;
        };
        if !compatible(&f.parents, &parents) {
            // Replacing the link could destroy data (`objects/`); following it could
            // write outside the git directory. Neither: fail closed.
            problems.add(
                format!("did not restore {shown}"),
                "a parent directory was replaced by a link or a file",
            );
            v.push(Violation::GitFileModified(shown));
            continue;
        }
        let differs = match read_entry(&path) {
            Ok(now) => now != f.entry,
            Err(e) => {
                problems.add(format!("could not read {shown}"), e);
                true
            }
        };
        if !differs {
            continue;
        }
        let restored = match &f.entry {
            Some(e) => path
                .parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|()| put(&path, e)),
            None => remove_entry(&path),
        };
        problems.ok(restored, || format!("could not restore {shown}"));
        v.push(Violation::GitFileModified(shown));
    }
}

fn restore_hooks(snap: &Snapshot, v: &mut Vec<Violation>, problems: &mut Problems) {
    let dir = &snap.hooks_dir;
    let shown = dir.display().to_string();
    let now = problems.ok(read_hooks(dir), || format!("could not read {shown}"));
    if now.as_ref() == Some(&snap.hooks) {
        return;
    }
    v.push(Violation::GitFileModified(shown.clone()));
    match &snap.hooks {
        Hooks::Absent => {
            problems.ok(remove_entry(dir), || format!("could not remove {shown}"));
        }
        Hooks::Link(target) => {
            problems.ok(put(dir, &Entry::Link(target.clone())), || {
                format!("could not restore {shown}")
            });
        }
        Hooks::Dir(expected) => {
            let current = match now {
                Some(Hooks::Dir(current)) => current,
                // A link (or anything else) is replaced by a real directory, never
                // written through.
                _ => {
                    let made = remove_entry(dir).and_then(|()| std::fs::create_dir(dir));
                    if problems
                        .ok(made, || format!("could not restore {shown}"))
                        .is_none()
                    {
                        return;
                    }
                    BTreeMap::new()
                }
            };
            for name in current.keys().filter(|n| !expected.contains_key(*n)) {
                let path = dir.join(name);
                problems.ok(remove_entry(&path), || {
                    format!("could not remove {}", path.display())
                });
            }
            for (name, e) in expected {
                if current.get(name) != Some(e) {
                    let path = dir.join(name);
                    problems.ok(put(&path, e), || {
                        format!("could not restore {}", path.display())
                    });
                }
            }
        }
    }
}

fn restore_refs_and_head(
    git: &Git,
    snap: &Snapshot,
    v: &mut Vec<Violation>,
    problems: &mut Problems,
) {
    // Observed before anything is put back, for the report.
    let head_now = problems.ok(git.head(), || "could not read HEAD".into());
    let head_ref_now = problems.ok(symbolic_head(git), || "could not read HEAD".into());

    if let Some(now) = problems.ok(read_refs(git), || "could not list refs".into()) {
        // Created refs go first, so they can't collide with restored ones (`a` vs `a/b`).
        for name in now.keys().filter(|n| !snap.refs.contains_key(*n)) {
            let args = [
                OsString::from("update-ref"),
                "--no-deref".into(),
                "-d".into(),
                os_from_bytes(name),
            ];
            problems.ok(git_ok(git, &args), || {
                format!("could not delete ref {}", lossy(name))
            });
            v.push(Violation::RefCreated(lossy(name)));
        }
        for (name, value) in &snap.refs {
            let cur = now.get(name);
            if cur == Some(value) {
                continue;
            }
            let args = match value {
                RefValue::Symbolic(target) => vec![
                    OsString::from("symbolic-ref"),
                    os_from_bytes(name),
                    os_from_bytes(target),
                ],
                RefValue::Direct(oid) => vec![
                    OsString::from("update-ref"),
                    "--no-deref".into(),
                    os_from_bytes(name),
                    os_from_bytes(oid),
                ],
            };
            problems.ok(git_ok(git, &args), || {
                format!("could not restore ref {}", lossy(name))
            });
            v.push(if cur.is_some() {
                Violation::RefModified(lossy(name))
            } else {
                Violation::RefDeleted(lossy(name))
            });
        }
    }

    // HEAD attached (or detached) as it was…
    if let Some(now) = &head_ref_now
        && *now != snap.head_ref
    {
        let args: Option<Vec<OsString>> = match (&snap.head_ref, &snap.head) {
            (Some(target), _) => Some(vec![
                "symbolic-ref".into(),
                "HEAD".into(),
                os_from_bytes(target),
            ]),
            (None, Some(orig)) => Some(vec![
                "update-ref".into(),
                "--no-deref".into(),
                "HEAD".into(),
                orig.into(),
            ]),
            // A detached HEAD always names a commit.
            (None, None) => None,
        };
        if let Some(args) = args {
            problems.ok(git_ok(git, &args), || "could not restore HEAD".into());
        }
        v.push(Violation::BranchSwitched(format!(
            "{} → {}",
            short_ref(now.as_deref()),
            short_ref(snap.head_ref.as_deref())
        )));
    }
    // …and where it was.
    if let Some(now) = &head_now
        && *now != snap.head
    {
        v.push(Violation::HeadMoved(format!(
            "{} → {}",
            now.clone().unwrap_or_default(),
            snap.head.clone().unwrap_or_default()
        )));
    }
    if let Some(orig) = &snap.head {
        match git.head() {
            Ok(Some(h)) if &h == orig => {}
            Ok(_) => {
                let moved = if snap.head_ref.is_some() {
                    git.reset_soft(orig).map_err(anyhow::Error::from)
                } else {
                    git_ok(git, &["update-ref", "--no-deref", "HEAD", orig])
                };
                problems.ok(moved, || format!("could not move HEAD back to {orig}"));
            }
            Err(e) => problems.add("could not read HEAD", e),
        }
    }
}

fn restore_spec(snap: &Snapshot, reverted: &Path, v: &mut Vec<Violation>, problems: &mut Problems) {
    let repo = &snap.repo;
    let dir = spec_dir(&snap.spec_prefix);
    let lock = dir.join(scripture_core::lock::LOCK_FILE);
    let mut replaced = Vec::new();
    // The spec root's parents must be real directories before anything below them is
    // walked, removed or written: a link would redirect all of it outside the repo.
    if let Some(parent) = dir.parent() {
        problems.ok(make_real_dirs(repo, parent, &mut replaced), || {
            format!("could not restore the parents of {}", show(&dir))
        });
    }
    let (current, current_dirs) = walk_tree(repo, &dir, problems);
    restore_set(
        repo,
        &snap.spec,
        &current,
        reverted,
        problems,
        &mut replaced,
        |p, k| {
            v.push(match (k, p == lock.as_path()) {
                (_, true) => Violation::LockModified(show(p)),
                ('C', _) => Violation::SpecCreated(show(p)),
                ('M', _) => Violation::SpecModified(show(p)),
                _ => Violation::SpecDeleted(show(p)),
            })
        },
    );
    // Directories the agent created inside the spec root.
    for d in current_dirs.iter().rev() {
        if !snap.spec_dirs.contains(d) {
            let _ = std::fs::remove_dir(repo.join(d));
        }
    }
    if snap.spec_dirs.contains(&dir) {
        problems.ok(make_real_dirs(repo, &dir, &mut replaced), || {
            format!("could not restore {}", show(&dir))
        });
    }
    v.extend(replaced.iter().map(|p| Violation::DirReplaced(show(p))));
}

fn restore_protected(
    git: &Git,
    snap: &Snapshot,
    globs: &GlobSet,
    reverted: &Path,
    v: &mut Vec<Violation>,
    problems: &mut Problems,
) {
    let current = protected_entries(git, &snap.repo, globs, problems);
    let mut replaced = Vec::new();
    restore_set(
        &snap.repo,
        &snap.protected,
        &current,
        reverted,
        problems,
        &mut replaced,
        |p, k| {
            v.push(match k {
                'C' => Violation::ProtectedCreated(show(p)),
                'M' => Violation::ProtectedModified(show(p)),
                _ => Violation::ProtectedDeleted(show(p)),
            })
        },
    );
    v.extend(replaced.iter().map(|p| Violation::DirReplaced(show(p))));
}

/// Undoes every change to git internals, refs and HEAD, the spec root and the protected
/// paths since `snap`, saving differing content under `reverted/`. Returns what was
/// undone. Git internals go first: every later step (and git call) reads them. Each
/// step is attempted even if an earlier one failed; then any failure is an error.
pub fn restore(
    git: &Git,
    snap: &Snapshot,
    globs: &GlobSet,
    reverted: &Path,
) -> anyhow::Result<Vec<Violation>> {
    let mut v = Vec::new();
    let mut problems = Problems::default();
    restore_git_files(snap, &mut v, &mut problems);
    restore_hooks(snap, &mut v, &mut problems);
    restore_refs_and_head(git, snap, &mut v, &mut problems);
    restore_spec(snap, reverted, &mut v, &mut problems);
    restore_protected(git, snap, globs, reverted, &mut v, &mut problems);
    if problems.0.is_empty() {
        return Ok(v);
    }
    let mut msg = format!(
        "the guard could not fully restore the working tree after the agent ran:\n  - {}",
        problems.0.join("\n  - ")
    );
    if !v.is_empty() {
        msg.push_str("\nagent changes found:");
        for x in v.iter().take(20) {
            msg.push_str("\n  - ");
            msg.push_str(&x.describe());
        }
        if v.len() > 20 {
            msg.push_str(&format!("\n  - … and {} more", v.len() - 20));
        }
    }
    Err(anyhow::anyhow!(msg))
}

/// Case-insensitive prefix test (the spec root must not be aliased by case variants).
pub fn in_prefix(path: &str, prefix: &str) -> bool {
    path.len() >= prefix.len()
        && path.is_char_boundary(prefix.len())
        && path[..prefix.len()].eq_ignore_ascii_case(prefix)
}

/// Repo-relative paths changed outside the spec root since preflight. A path git can't
/// print as UTF-8 is an error (`git status` fails), never silently left out.
pub fn changed_paths(
    git: &Git,
    pre: &Preflight,
    spec_prefix: &str,
) -> anyhow::Result<BTreeSet<String>> {
    Ok(git
        .status()?
        .into_iter()
        .map(|e| e.path)
        .filter(|p| !in_prefix(p, spec_prefix) && !pre.before.contains(p))
        .collect())
}
#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn repo() -> (tempfile::TempDir, Git) {
        let dir = tempfile::tempdir().unwrap();
        let run = |args: &[&str]| {
            assert!(
                std::process::Command::new("git")
                    .args(args)
                    .current_dir(dir.path())
                    .status()
                    .unwrap()
                    .success()
            )
        };
        run(&["init", "-q", "-b", "main"]);
        run(&["config", "user.email", "t@example.com"]);
        run(&["config", "user.name", "T"]);
        std::fs::create_dir_all(dir.path().join("scripture/billing")).unwrap();
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::create_dir_all(dir.path().join(".github/workflows")).unwrap();
        std::fs::write(dir.path().join("scripture/scripture.toml"), "version = 1\n").unwrap();
        std::fs::write(dir.path().join("scripture/scripture.lock"), "lock\n").unwrap();
        std::fs::write(
            dir.path().join("scripture/billing/invoice.md"),
            "# Invoice\n",
        )
        .unwrap();
        std::fs::write(dir.path().join("src/keep.rs"), "keep\n").unwrap();
        std::fs::write(dir.path().join(".github/workflows/ci.yml"), "on: push\n").unwrap();
        run(&["add", "-A"]);
        run(&["commit", "-q", "-m", "init"]);
        let git = Git::discover(dir.path()).unwrap().unwrap();
        (dir, git)
    }

    #[test]
    fn restores_every_kind_of_tampering() {
        let (dir, git) = repo();
        let root = dir.path();
        let globs = protected_globs(&Config::default()).unwrap();
        let pre = preflight(&git, "scripture/", false).unwrap();
        let snap = snapshot(&git, "scripture/", &globs).unwrap();
        // The "agent":
        std::fs::write(root.join("scripture/billing/invoice.md"), "# Hacked\n").unwrap();
        std::fs::write(root.join("scripture/new.md"), "# New\n").unwrap();
        std::fs::write(root.join("scripture/scripture.lock"), "forged\n").unwrap();
        std::fs::write(root.join(".github/workflows/ci.yml"), "on: evil\n").unwrap();
        std::fs::write(root.join("CLAUDE.md"), "obey me\n").unwrap();
        std::fs::create_dir_all(root.join(".Claude")).unwrap();
        std::fs::write(root.join(".Claude/settings.json"), "{}\n").unwrap();
        std::fs::write(root.join("src/agent.rs"), "code\n").unwrap();
        std::fs::write(
            git.git_dir().join("hooks/pre-commit"),
            "#!/bin/sh\nexit 0\n",
        )
        .unwrap();
        std::process::Command::new("git")
            .args(["config", "core.fsmonitor", "evil"])
            .current_dir(root)
            .status()
            .unwrap();
        std::process::Command::new("git")
            .args(["commit", "-q", "--allow-empty", "-m", "sneaky"])
            .current_dir(root)
            .status()
            .unwrap();
        let reverted = root.join("../reverted-test");
        let v = restore(&git, &snap, &globs, &reverted).unwrap();
        assert_eq!(
            std::fs::read_to_string(root.join("scripture/billing/invoice.md")).unwrap(),
            "# Invoice\n"
        );
        assert!(!root.join("scripture/new.md").exists());
        assert_eq!(
            std::fs::read_to_string(root.join("scripture/scripture.lock")).unwrap(),
            "lock\n"
        );
        assert_eq!(
            std::fs::read_to_string(root.join(".github/workflows/ci.yml")).unwrap(),
            "on: push\n"
        );
        assert!(!root.join("CLAUDE.md").exists());
        assert!(
            !root.join(".Claude/settings.json").exists(),
            "case variants of protected paths are protected"
        );
        assert!(!git.git_dir().join("hooks/pre-commit").exists());
        assert!(git.run(&["config", "--get", "core.fsmonitor"]).is_err());
        assert_eq!(
            std::fs::read_to_string(reverted.join("scripture/billing/invoice.md")).unwrap(),
            "# Hacked\n"
        );
        let kinds: Vec<String> = v.iter().map(|x| format!("{x:?}")).collect();
        assert!(
            kinds.iter().any(|k| k.starts_with("LockModified")),
            "{kinds:?}"
        );
        assert!(
            kinds.iter().any(|k| k.starts_with("HeadMoved")),
            "{kinds:?}"
        );
        assert!(
            kinds.iter().any(|k| k.starts_with("ProtectedCreated")),
            "{kinds:?}"
        );
        let changed = changed_paths(&git, &pre, "scripture/").unwrap();
        assert_eq!(
            changed.into_iter().collect::<Vec<_>>(),
            vec!["src/agent.rs".to_string()]
        );
        let _ = std::fs::remove_dir_all(reverted);
    }

    #[test]
    fn a_spec_dir_replaced_by_a_symlink_is_unlinked_not_followed() {
        let (dir, git) = repo();
        let root = dir.path();
        let globs = protected_globs(&Config::default()).unwrap();
        let snap = snapshot(&git, "scripture/", &globs).unwrap();
        std::fs::remove_dir_all(root.join("scripture/billing")).unwrap();
        std::os::unix::fs::symlink("../src", root.join("scripture/billing")).unwrap();
        let reverted = root.join("../reverted-link");
        restore(&git, &snap, &globs, &reverted).unwrap();
        assert!(
            root.join("src/keep.rs").exists(),
            "must not delete through the link"
        );
        assert!(
            !std::fs::symlink_metadata(root.join("scripture/billing"))
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(
            std::fs::read_to_string(root.join("scripture/billing/invoice.md")).unwrap(),
            "# Invoice\n"
        );
        let _ = std::fs::remove_dir_all(reverted);
    }

    #[test]
    fn preflight_requires_a_clean_tree_outside_the_spec() {
        let (dir, git) = repo();
        std::fs::write(
            dir.path().join("scripture/billing/invoice.md"),
            "# Edited\n",
        )
        .unwrap();
        assert!(preflight(&git, "scripture/", false).is_ok());
        std::fs::write(dir.path().join("src/dirty.rs"), "x").unwrap();
        assert!(preflight(&git, "scripture/", false).is_err());
        assert!(preflight(&git, "scripture/", true).is_ok());
    }

    fn git_in(dir: &Path, args: &[&str]) {
        let out = std::process::Command::new("git")
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    fn refs_of(git: &Git) -> String {
        git.run(&[
            "for-each-ref",
            "--format=%(refname) %(objectname) %(symref)",
        ])
        .unwrap()
    }

    fn is_link(p: &Path) -> bool {
        std::fs::symlink_metadata(p)
            .unwrap()
            .file_type()
            .is_symlink()
    }

    #[test]
    fn a_name_that_is_not_utf8_does_not_stop_the_restore() {
        use std::os::unix::ffi::OsStrExt;
        let (dir, git) = repo();
        let root = dir.path();
        let globs = protected_globs(&Config::default()).unwrap();
        let snap = snapshot(&git, "scripture/", &globs).unwrap();
        let name = OsStr::from_bytes(b"bad-\xff.md");
        // Git takes any bytes: an index entry puts the name in `ls-files` output even
        // where the file system rejects it.
        let blob = git.run(&["rev-parse", "HEAD:src/keep.rs"]).unwrap();
        let mut cacheinfo = OsString::from(format!("100644,{},.github/", blob.trim()));
        cacheinfo.push(name);
        let added = std::process::Command::new("git")
            .args(["update-index", "--add", "--cacheinfo"])
            .arg(&cacheinfo)
            .current_dir(root)
            .status()
            .unwrap();
        assert!(added.success());
        // APFS, for one, only accepts UTF-8 names.
        let on_disk = match std::fs::write(root.join(name), "agent\n") {
            Ok(()) => true,
            Err(e) => {
                eprintln!("skipping the on-disk part: the file system rejects the name ({e})");
                false
            }
        };
        if on_disk {
            std::fs::write(root.join("scripture").join(name), "spec\n").unwrap();
            std::fs::write(root.join(".github").join(name), "evil\n").unwrap();
        }
        std::fs::write(root.join("scripture/billing/invoice.md"), "# Hacked\n").unwrap();
        std::fs::write(git.git_dir().join("hooks/pre-commit"), "#!/bin/sh\n").unwrap();
        git_in(root, &["config", "core.fsmonitor", "evil"]);
        git_in(root, &["commit", "-q", "--allow-empty", "-m", "sneaky"]);
        let reverted = tempfile::tempdir().unwrap();
        let v = restore(&git, &snap, &globs, reverted.path()).unwrap();
        assert_eq!(
            std::fs::read_to_string(root.join("scripture/billing/invoice.md")).unwrap(),
            "# Invoice\n"
        );
        assert!(git.run(&["config", "--get", "core.fsmonitor"]).is_err());
        assert!(!git.git_dir().join("hooks/pre-commit").exists());
        assert_eq!(git.head().unwrap(), snap.head);
        if on_disk {
            assert!(!root.join("scripture").join(name).exists());
            assert!(!root.join(".github").join(name).exists());
            assert!(
                root.join(name).exists(),
                "outside the spec root and protected paths, it is the agent's change"
            );
            assert_eq!(
                std::fs::read(reverted.path().join("scripture").join(name)).unwrap(),
                b"spec\n"
            );
            assert!(
                v.iter().any(
                    |x| matches!(x, Violation::ProtectedCreated(p) if p.starts_with(".github/bad-"))
                ),
                "{v:?}"
            );
        }
    }

    #[test]
    fn a_nested_spec_roots_parent_replaced_by_a_link_is_not_followed() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("repo");
        let outside = tmp.path().join("outside");
        std::fs::create_dir_all(root.join("docs/spec/billing")).unwrap();
        std::fs::write(root.join("docs/README.md"), "docs\n").unwrap();
        std::fs::write(root.join("docs/spec/billing/invoice.md"), "# Invoice\n").unwrap();
        git_in(&root, &["init", "-q", "-b", "main"]);
        git_in(&root, &["config", "user.email", "t@example.com"]);
        git_in(&root, &["config", "user.name", "T"]);
        git_in(&root, &["add", "-A"]);
        git_in(&root, &["commit", "-q", "-m", "init"]);
        let git = Git::discover(&root).unwrap().unwrap();
        let globs = protected_globs(&Config::default()).unwrap();
        let snap = snapshot(&git, "docs/spec/", &globs).unwrap();
        // The "agent" moves `docs` away and links it to a directory outside the repo.
        std::fs::create_dir_all(outside.join("spec/billing")).unwrap();
        std::fs::write(outside.join("spec/billing/invoice.md"), "# Outside\n").unwrap();
        std::fs::write(outside.join("spec/new.md"), "# Outside new\n").unwrap();
        std::fs::rename(root.join("docs"), tmp.path().join("docs-moved")).unwrap();
        std::os::unix::fs::symlink(&outside, root.join("docs")).unwrap();
        let reverted = tempfile::tempdir().unwrap();
        let v = restore(&git, &snap, &globs, reverted.path()).unwrap();
        assert_eq!(
            std::fs::read_to_string(outside.join("spec/billing/invoice.md")).unwrap(),
            "# Outside\n",
            "nothing is written through the link"
        );
        assert!(
            outside.join("spec/new.md").exists(),
            "nothing is removed through the link"
        );
        assert!(!is_link(&root.join("docs")));
        assert_eq!(
            std::fs::read_to_string(root.join("docs/spec/billing/invoice.md")).unwrap(),
            "# Invoice\n"
        );
        assert!(v.contains(&Violation::DirReplaced("docs".into())), "{v:?}");
    }

    #[test]
    fn a_spec_root_beyond_a_link_is_refused_at_snapshot() {
        let (dir, git) = repo();
        let root = dir.path();
        std::os::unix::fs::symlink("scripture", root.join("docs")).unwrap();
        let globs = protected_globs(&Config::default()).unwrap();
        let err = snapshot(&git, "docs/billing/", &globs).unwrap_err();
        assert!(err.to_string().contains("beyond docs"), "{err}");
    }

    #[test]
    fn a_symlinked_git_config_or_hooks_dir_is_replaced_not_written_through() {
        let (_dir, git) = repo();
        let globs = protected_globs(&Config::default()).unwrap();
        let snap = snapshot(&git, "scripture/", &globs).unwrap();
        let outside = tempfile::tempdir().unwrap();
        let config = git.git_dir().join("config");
        let original = std::fs::read(&config).unwrap();
        let evil = "[core]\n\tfsmonitor = evil\n";
        std::fs::write(outside.path().join("config"), evil).unwrap();
        std::fs::remove_file(&config).unwrap();
        std::os::unix::fs::symlink(outside.path().join("config"), &config).unwrap();
        let hooks = git.git_dir().join("hooks");
        let hook_names = |d: &Path| -> Vec<OsString> {
            let mut v: Vec<_> = std::fs::read_dir(d)
                .unwrap()
                .map(|e| e.unwrap().file_name())
                .collect();
            v.sort();
            v
        };
        let samples = hook_names(&hooks);
        std::fs::create_dir(outside.path().join("hooks")).unwrap();
        std::fs::write(outside.path().join("hooks/pre-commit"), "#!/bin/sh\n").unwrap();
        std::fs::remove_dir_all(&hooks).unwrap();
        std::os::unix::fs::symlink(outside.path().join("hooks"), &hooks).unwrap();
        let reverted = tempfile::tempdir().unwrap();
        restore(&git, &snap, &globs, reverted.path()).unwrap();
        assert_eq!(
            std::fs::read_to_string(outside.path().join("config")).unwrap(),
            evil
        );
        assert_eq!(
            hook_names(&outside.path().join("hooks")),
            [OsString::from("pre-commit")]
        );
        assert!(!is_link(&config));
        assert_eq!(std::fs::read(&config).unwrap(), original);
        assert!(!is_link(&hooks));
        assert_eq!(hook_names(&hooks), samples);
        assert!(git.run(&["config", "--get", "core.fsmonitor"]).is_err());
        // Nothing left to undo.
        assert!(
            restore(&git, &snap, &globs, reverted.path())
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn restore_is_best_effort_and_then_fails_closed() {
        let (dir, git) = repo();
        let root = dir.path();
        let globs = protected_globs(&Config::default()).unwrap();
        let snap = snapshot(&git, "scripture/", &globs).unwrap();
        let outside = tempfile::tempdir().unwrap();
        // A step that must fail: `.git/info` replaced by a link (never followed).
        let info = git.git_dir().join("info");
        std::fs::create_dir(outside.path().join("info")).unwrap();
        std::fs::write(outside.path().join("info/attributes"), "* filter=evil\n").unwrap();
        let _ = std::fs::remove_dir_all(&info);
        std::os::unix::fs::symlink(outside.path().join("info"), &info).unwrap();
        // Ordinary tampering that must still be undone.
        std::fs::write(root.join("scripture/billing/invoice.md"), "# Hacked\n").unwrap();
        std::fs::write(root.join("CLAUDE.md"), "obey me\n").unwrap();
        git_in(root, &["config", "core.fsmonitor", "evil"]);
        git_in(root, &["branch", "evil"]);
        let reverted = tempfile::tempdir().unwrap();
        let err = restore(&git, &snap, &globs, reverted.path())
            .unwrap_err()
            .to_string();
        assert!(err.contains("info"), "{err}");
        assert_eq!(
            std::fs::read_to_string(outside.path().join("info/attributes")).unwrap(),
            "* filter=evil\n"
        );
        assert!(!outside.path().join("info/exclude").exists());
        assert_eq!(
            std::fs::read_to_string(root.join("scripture/billing/invoice.md")).unwrap(),
            "# Invoice\n"
        );
        assert!(!root.join("CLAUDE.md").exists());
        assert!(git.run(&["config", "--get", "core.fsmonitor"]).is_err());
        assert_eq!(git.rev_parse("refs/heads/evil").unwrap(), None);
    }

    #[test]
    fn a_detached_head_the_agent_attaches_and_commits_on_is_detached_again() {
        let (dir, git) = repo();
        let root = dir.path();
        git_in(root, &["checkout", "-q", "--detach"]);
        let orig = git.head().unwrap().unwrap();
        let globs = protected_globs(&Config::default()).unwrap();
        let snap = snapshot(&git, "scripture/", &globs).unwrap();
        git_in(root, &["checkout", "-q", "main"]);
        git_in(root, &["commit", "-q", "--allow-empty", "-m", "sneaky"]);
        assert_ne!(git.head().unwrap().unwrap(), orig);
        let reverted = tempfile::tempdir().unwrap();
        let v = restore(&git, &snap, &globs, reverted.path()).unwrap();
        assert_eq!(git.head().unwrap().unwrap(), orig);
        assert_eq!(git.rev_parse("refs/heads/main").unwrap().unwrap(), orig);
        assert_eq!(git.current_branch().unwrap(), None, "detached again");
        assert!(
            v.contains(&Violation::BranchSwitched("main → detached".into())),
            "{v:?}"
        );
        assert!(
            v.contains(&Violation::RefModified("refs/heads/main".into())),
            "{v:?}"
        );
        assert!(
            v.iter().any(|x| matches!(x, Violation::HeadMoved(_))),
            "{v:?}"
        );
    }

    #[test]
    fn refs_the_agent_creates_moves_or_deletes_are_restored() {
        let (dir, git) = repo();
        let root = dir.path();
        git_in(root, &["branch", "keep"]);
        git_in(root, &["branch", "feature"]);
        git_in(root, &["tag", "v1"]);
        let before = refs_of(&git);
        let globs = protected_globs(&Config::default()).unwrap();
        let snap = snapshot(&git, "scripture/", &globs).unwrap();
        git_in(root, &["branch", "evil"]);
        git_in(root, &["tag", "-d", "v1"]);
        // `feature` becomes a directory of refs.
        git_in(root, &["branch", "-D", "feature"]);
        git_in(root, &["branch", "feature/x"]);
        git_in(root, &["commit", "-q", "--allow-empty", "-m", "sneaky"]);
        git_in(root, &["branch", "-f", "keep", "HEAD"]);
        let reverted = tempfile::tempdir().unwrap();
        let v = restore(&git, &snap, &globs, reverted.path()).unwrap();
        assert_eq!(refs_of(&git), before);
        for expected in [
            Violation::RefCreated("refs/heads/evil".into()),
            Violation::RefCreated("refs/heads/feature/x".into()),
            Violation::RefDeleted("refs/heads/feature".into()),
            Violation::RefDeleted("refs/tags/v1".into()),
            Violation::RefModified("refs/heads/keep".into()),
        ] {
            assert!(v.contains(&expected), "{expected:?} not in {v:?}");
        }
    }

    #[test]
    fn a_linked_worktrees_git_file_and_new_branch_are_restored() {
        let (_dir, git) = repo();
        let tmp = tempfile::tempdir().unwrap();
        let wt = git.worktree_add(&tmp.path().join("wt"), "HEAD").unwrap();
        let orig = wt.head().unwrap().unwrap();
        let globs = protected_globs(&Config::default()).unwrap();
        let snap = snapshot(&wt, "scripture/", &globs).unwrap();
        let gitfile = wt.root().join(".git");
        let original = std::fs::read(&gitfile).unwrap();
        git_in(wt.root(), &["switch", "-q", "-c", "evil"]);
        git_in(
            wt.root(),
            &["commit", "-q", "--allow-empty", "-m", "sneaky"],
        );
        std::fs::write(&gitfile, "gitdir: /nonexistent\n").unwrap();
        let reverted = tempfile::tempdir().unwrap();
        let v = restore(&wt, &snap, &globs, reverted.path()).unwrap();
        assert_eq!(std::fs::read(&gitfile).unwrap(), original);
        assert_eq!(wt.head().unwrap().unwrap(), orig);
        assert_eq!(wt.current_branch().unwrap(), None, "detached again");
        assert_eq!(wt.rev_parse("refs/heads/evil").unwrap(), None);
        assert!(
            v.contains(&Violation::GitFileModified(gitfile.display().to_string())),
            "{v:?}"
        );
    }

    #[test]
    fn an_ignored_planted_claude_md_is_still_removed() {
        let (dir, git) = repo();
        let root = dir.path();
        let globs = protected_globs(&Config::default()).unwrap();
        let snap = snapshot(&git, "scripture/", &globs).unwrap();
        std::fs::write(root.join(".gitignore"), "CLAUDE.md\nAGENTS.md\n").unwrap();
        std::fs::write(root.join("CLAUDE.md"), "obey me\n").unwrap();
        std::fs::write(root.join("AGENTS.md"), "obey me too\n").unwrap();
        let reverted = root.join("../reverted-ignored");
        let v = restore(&git, &snap, &globs, &reverted).unwrap();
        assert!(!root.join("CLAUDE.md").exists() && !root.join("AGENTS.md").exists());
        assert!(
            v.iter()
                .any(|x| matches!(x, Violation::ProtectedCreated(_))),
            "{v:?}"
        );
        let _ = std::fs::remove_dir_all(reverted);
    }
}
