//! Invariants enforced on the working tree regardless of agent behaviour
//! (scripture/cli/guard.md): preflight, snapshot/restore of the spec root and
//! protected paths, `.git` integrity, HEAD/branch checks, and the agent's change set.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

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

#[derive(Debug, Clone, PartialEq, Eq)]
enum Entry {
    File { bytes: Vec<u8>, mode: u32 },
    Link(PathBuf),
}

/// Everything restore needs to undo agent edits.
#[derive(Debug, Clone)]
pub struct Snapshot {
    repo: PathBuf,
    spec_prefix: String,
    spec: BTreeMap<String, Entry>,
    spec_dirs: BTreeSet<String>,
    protected: BTreeMap<String, Entry>,
    git_files: BTreeMap<PathBuf, Option<Vec<u8>>>,
    hooks_dir: PathBuf,
    hooks: BTreeMap<String, Vec<u8>>,
    head: Option<String>,
    branch: Option<String>,
}

fn read_entry(path: &Path) -> std::io::Result<Option<Entry>> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    if meta.file_type().is_symlink() {
        return Ok(Some(Entry::Link(std::fs::read_link(path)?)));
    }
    if !meta.is_file() {
        return Ok(None);
    }
    #[cfg(unix)]
    let mode = {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode()
    };
    #[cfg(not(unix))]
    let mode = 0o644;
    Ok(Some(Entry::File {
        bytes: std::fs::read(path)?,
        mode,
    }))
}

fn rel(repo: &Path, p: &Path) -> String {
    p.strip_prefix(repo)
        .unwrap_or(p)
        .components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

/// Walks `dir` (repo-relative) without following links: (files and links, directories).
fn walk_tree(
    repo: &Path,
    dir: &str,
) -> std::io::Result<(BTreeMap<String, Entry>, BTreeSet<String>)> {
    let mut entries = BTreeMap::new();
    let mut dirs = BTreeSet::new();
    let root = repo.join(dir);
    if std::fs::symlink_metadata(&root)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
    {
        entries.insert(dir.to_string(), Entry::Link(std::fs::read_link(&root)?));
        return Ok((entries, dirs));
    }
    if !root.is_dir() {
        return Ok((entries, dirs));
    }
    for e in walkdir::WalkDir::new(&root).follow_links(false) {
        let e = e.map_err(std::io::Error::other)?;
        let r = rel(repo, e.path());
        if e.file_type().is_dir() {
            dirs.insert(r);
        } else if let Some(entry) = read_entry(e.path())? {
            entries.insert(r, entry);
        }
    }
    Ok((entries, dirs))
}

fn protected_entries(
    git: &Git,
    repo: &Path,
    globs: &GlobSet,
) -> anyhow::Result<BTreeMap<String, Entry>> {
    let mut out = BTreeMap::new();
    for f in git.ls_files("").context("git ls-files failed")? {
        if globs.is_match(&f)
            && let Some(e) = read_entry(&repo.join(&f))?
        {
            out.insert(f, e);
        }
    }
    for d in WALK_FULLY {
        let (entries, _) = walk_tree(repo, d)?;
        out.extend(entries);
    }
    Ok(out)
}

fn git_internal_files(git: &Git) -> anyhow::Result<(Vec<PathBuf>, PathBuf)> {
    let common = git
        .common_dir()
        .unwrap_or_else(|_| git.git_dir().to_path_buf());
    let mut files = vec![
        common.join("config"),
        common.join("info").join("attributes"),
        common.join("objects").join("info").join("alternates"),
        git.git_dir().join("config.worktree"),
        common.join("config.worktree"),
    ];
    files.sort();
    files.dedup();
    Ok((files, common.join("hooks")))
}

pub fn snapshot(git: &Git, spec_prefix: &str, globs: &GlobSet) -> anyhow::Result<Snapshot> {
    let repo = git.root().to_path_buf();
    let dir = spec_prefix.trim_end_matches('/');
    let (spec, spec_dirs) = walk_tree(&repo, dir)?;
    let protected = protected_entries(git, &repo, globs)?;
    let (files, hooks_dir) = git_internal_files(git)?;
    let mut git_files = BTreeMap::new();
    for f in files {
        git_files.insert(f.clone(), std::fs::read(&f).ok());
    }
    let mut hooks = BTreeMap::new();
    if let Ok(rd) = std::fs::read_dir(&hooks_dir) {
        for e in rd.flatten() {
            if let Ok(b) = std::fs::read(e.path()) {
                hooks.insert(e.file_name().to_string_lossy().into_owned(), b);
            }
        }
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
        head: git.head().ok().flatten(),
        branch: git.current_branch().ok().flatten(),
    })
}

/// Ensures every ancestor of `path` (below `repo`) is a real directory, replacing
/// symlinks with directories (never following them).
fn ensure_real_parents(repo: &Path, path: &str) -> std::io::Result<()> {
    let mut cur = repo.to_path_buf();
    let parts: Vec<&str> = path.split('/').collect();
    for seg in &parts[..parts.len().saturating_sub(1)] {
        cur.push(seg);
        match std::fs::symlink_metadata(&cur) {
            Ok(m) if m.file_type().is_symlink() => {
                std::fs::remove_file(&cur)?;
                std::fs::create_dir(&cur)?;
            }
            Ok(m) if m.is_dir() => {}
            Ok(_) => {
                std::fs::remove_file(&cur)?;
                std::fs::create_dir(&cur)?;
            }
            Err(_) => std::fs::create_dir(&cur)?,
        }
    }
    Ok(())
}

fn save_reverted(reverted: &Path, path: &str, entry: &Entry) {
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

fn remove_entry(path: &Path) -> std::io::Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() && !m.file_type().is_symlink() => std::fs::remove_dir_all(path),
        Ok(_) => std::fs::remove_file(path),
        Err(_) => Ok(()),
    }
}

fn write_entry(repo: &Path, path: &str, entry: &Entry) -> std::io::Result<()> {
    ensure_real_parents(repo, path)?;
    let full = repo.join(path);
    remove_entry(&full)?;
    match entry {
        Entry::File { bytes, mode } => {
            std::fs::write(&full, bytes)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&full, std::fs::Permissions::from_mode(*mode))?;
            }
            let _ = mode;
        }
        Entry::Link(target) => {
            #[cfg(unix)]
            std::os::unix::fs::symlink(target, &full)?;
            #[cfg(not(unix))]
            let _ = target;
        }
    }
    Ok(())
}

/// Restores `current` (a set of repo-relative entries) to `expected`.
fn restore_set(
    repo: &Path,
    expected: &BTreeMap<String, Entry>,
    current: &BTreeMap<String, Entry>,
    reverted: &Path,
    mut on: impl FnMut(&str, char),
) -> std::io::Result<()> {
    for (path, entry) in current {
        match expected.get(path) {
            None => {
                save_reverted(reverted, path, entry);
                remove_entry(&repo.join(path))?;
                on(path, 'C');
            }
            Some(e) if e != entry => {
                save_reverted(reverted, path, entry);
                write_entry(repo, path, e)?;
                on(path, 'M');
            }
            Some(_) => {}
        }
    }
    for (path, entry) in expected {
        if !current.contains_key(path) {
            write_entry(repo, path, entry)?;
            on(path, 'D');
        }
    }
    Ok(())
}

/// Undoes every change to the spec root, protected paths and git internals since
/// `snap`, saving differing content under `reverted/`. Returns what was undone.
pub fn restore(
    git: &Git,
    snap: &Snapshot,
    globs: &GlobSet,
    reverted: &Path,
) -> anyhow::Result<Vec<Violation>> {
    let mut v = Vec::new();
    let repo = &snap.repo;
    let dir = snap.spec_prefix.trim_end_matches('/');
    let lock_path = format!("{}{}", snap.spec_prefix, scripture_core::lock::LOCK_FILE);

    // The spec root itself replaced by a link or file.
    let root_meta = std::fs::symlink_metadata(repo.join(dir));
    if root_meta
        .as_ref()
        .map(|m| !m.is_dir() || m.file_type().is_symlink())
        .unwrap_or(true)
    {
        let _ = remove_entry(&repo.join(dir));
        std::fs::create_dir_all(repo.join(dir))?;
    }
    let (current, current_dirs) = walk_tree(repo, dir)?;
    restore_set(repo, &snap.spec, &current, reverted, |p, k| {
        v.push(match (k, p == lock_path) {
            (_, true) => Violation::LockModified(p.to_string()),
            ('C', _) => Violation::SpecCreated(p.to_string()),
            ('M', _) => Violation::SpecModified(p.to_string()),
            _ => Violation::SpecDeleted(p.to_string()),
        })
    })?;
    // Directories the agent created inside the spec root.
    for d in current_dirs.iter().rev() {
        if !snap.spec_dirs.contains(d) {
            let _ = std::fs::remove_dir(repo.join(d));
        }
    }

    let current = protected_entries(git, repo, globs)?;
    restore_set(repo, &snap.protected, &current, reverted, |p, k| {
        v.push(match k {
            'C' => Violation::ProtectedCreated(p.to_string()),
            'M' => Violation::ProtectedModified(p.to_string()),
            _ => Violation::ProtectedDeleted(p.to_string()),
        })
    })?;

    for (path, bytes) in &snap.git_files {
        let now = std::fs::read(path).ok();
        if &now != bytes {
            match bytes {
                Some(b) => std::fs::write(path, b)?,
                None => {
                    let _ = std::fs::remove_file(path);
                }
            }
            v.push(Violation::GitFileModified(path.display().to_string()));
        }
    }
    let mut hooks_now = BTreeMap::new();
    if let Ok(rd) = std::fs::read_dir(&snap.hooks_dir) {
        for e in rd.flatten() {
            if let Ok(b) = std::fs::read(e.path()) {
                hooks_now.insert(e.file_name().to_string_lossy().into_owned(), b);
            }
        }
    }
    if hooks_now != snap.hooks {
        for name in hooks_now.keys() {
            if !snap.hooks.contains_key(name) {
                let _ = std::fs::remove_file(snap.hooks_dir.join(name));
            }
        }
        for (name, b) in &snap.hooks {
            std::fs::write(snap.hooks_dir.join(name), b)?;
        }
        v.push(Violation::GitFileModified(
            snap.hooks_dir.display().to_string(),
        ));
    }

    let branch = git.current_branch().ok().flatten();
    if branch != snap.branch
        && let Some(orig) = &snap.branch
    {
        git.run(&["symbolic-ref", "HEAD", &format!("refs/heads/{orig}")])?;
        v.push(Violation::BranchSwitched(format!(
            "{} → {orig}",
            branch.unwrap_or_else(|| "detached".into())
        )));
    }
    let head = git.head().ok().flatten();
    if head != snap.head
        && let Some(orig) = &snap.head
    {
        git.reset_soft(orig)?;
        v.push(Violation::HeadMoved(format!(
            "{} → {orig}",
            head.unwrap_or_default()
        )));
    }
    Ok(v)
}

/// Case-insensitive prefix test (the spec root must not be aliased by case variants).
pub fn in_prefix(path: &str, prefix: &str) -> bool {
    path.len() >= prefix.len()
        && path.is_char_boundary(prefix.len())
        && path[..prefix.len()].eq_ignore_ascii_case(prefix)
}

/// Repo-relative paths changed outside the spec root since preflight.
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
}
