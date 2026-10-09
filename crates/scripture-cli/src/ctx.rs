//! Resolved invocation context: where we are, the workspace, its lock and git.

use std::path::{Path, PathBuf};

use anyhow::Context as _;
use scripture_core::git::Git;
use scripture_core::lock::Lockfile;
use scripture_core::workspace::{Workspace, discover};
use scripture_core::{Graph, VERSION};

use crate::exit::{USAGE, WithCode, fail};

pub struct Ctx {
    pub cwd: PathBuf,
    pub root: Option<PathBuf>,
    pub verbose: u8,
    pub quiet: bool,
}

/// A loaded workspace with everything commands usually need.
pub struct Loaded {
    pub ws: Workspace,
    pub graph: Graph,
    pub lock: Lockfile,
    /// Set when the lock failed to parse (the lock is then empty).
    pub lock_error: Option<String>,
    pub git: Option<Git>,
}

impl Ctx {
    pub fn spec_root(&self) -> anyhow::Result<PathBuf> {
        discover(&self.cwd, self.root.as_deref()).code(USAGE)
    }

    /// Loads the workspace, enforcing `requires`.
    pub fn load(&self) -> anyhow::Result<Loaded> {
        let spec_root = self.spec_root()?;
        load_at(&spec_root)
    }
}

pub fn load_at(spec_root: &Path) -> anyhow::Result<Loaded> {
    let ws = Workspace::load(spec_root)
        .with_context(|| format!("could not load the workspace at {}", spec_root.display()))
        .code(USAGE)?;
    if let Err(e) = ws.config.check_requires(VERSION) {
        return Err(fail(
            USAGE,
            format!(
                "{e}\n  install a matching version, e.g.: curl -fsSL https://raw.githubusercontent.com/sghmk12/scripture/main/install.sh | sh -s -- --version <version>"
            ),
        ));
    }
    let (lock, lock_error) = match Lockfile::load(&ws.lock_path()) {
        Ok(l) => (l, None),
        Err(e) => (Lockfile::default(), Some(e.to_string())),
    };
    let git = Git::discover(&ws.roots.spec_root).ok().flatten();
    let graph = Graph::build(&ws);
    Ok(Loaded {
        ws,
        graph,
        lock,
        lock_error,
        git,
    })
}

impl Loaded {
    /// The blob source for old spec content: git when available.
    pub fn blobs(&self) -> &dyn scripture_core::status::BlobSource {
        match &self.git {
            Some(g) => g,
            None => &scripture_core::status::NoBlobs,
        }
    }

    /// Refuses to proceed when the lock could not be parsed.
    pub fn require_valid_lock(&self) -> anyhow::Result<()> {
        if let Some(e) = &self.lock_error {
            return Err(fail(
                USAGE,
                format!("{e}\n  fix or regenerate scripture.lock before syncing"),
            ));
        }
        Ok(())
    }

    pub fn require_git(&self) -> anyhow::Result<&Git> {
        self.git
            .as_ref()
            .ok_or_else(|| fail(USAGE, "this command needs a git repository"))
    }
}
