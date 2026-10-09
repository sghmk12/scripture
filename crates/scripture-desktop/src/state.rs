//! The single owner of everything the UI shows (`scripture/desktop/app-state.md`).

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use scripture_core::lock::Lockfile;
use scripture_core::status::StatusReport;
use scripture_core::{Diagnostic, Digest, EntityId, Graph, Severity, Workspace};

use crate::nav::{Location, Navigator};

/// Diagnostic counts by severity.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DiagCounts {
    pub errors: usize,
    pub warnings: usize,
    pub infos: usize,
}

impl DiagCounts {
    pub fn add(&mut self, sev: Severity) {
        match sev {
            Severity::Error => self.errors += 1,
            Severity::Warning => self.warnings += 1,
            Severity::Info => self.infos += 1,
        }
    }

    pub fn total(&self) -> usize {
        self.errors + self.warnings + self.infos
    }

    /// The most severe level present, if any.
    pub fn worst(&self) -> Option<Severity> {
        if self.errors > 0 {
            Some(Severity::Error)
        } else if self.warnings > 0 {
            Some(Severity::Warning)
        } else if self.infos > 0 {
            Some(Severity::Info)
        } else {
            None
        }
    }
}

/// An immutable, fully built view of a workspace. Swapped atomically on reload.
pub struct Snapshot {
    /// Increases with every build (across workspaces).
    pub generation: u64,
    pub ws: Workspace,
    pub graph: Graph,
    /// Sorted, deduplicated diagnostics (same rules as `scripture check`).
    pub diagnostics: Vec<Diagnostic>,
    pub counts: DiagCounts,
    pub entity_counts: HashMap<EntityId, DiagCounts>,
    pub lock: Option<Lockfile>,
    /// Set when `scripture.lock` could not be read.
    pub lock_error: Option<String>,
    pub status: StatusReport,
    /// Index into `status.changes` by entity id.
    pub pending: HashMap<EntityId, usize>,
    /// Whether a git repository was found (blob history and code globs available).
    pub git: bool,
    pub build_time: Duration,
}

impl Snapshot {
    /// A short display name: the repository directory name, plus the spec directory
    /// when it is not the repository root.
    pub fn name(&self) -> String {
        let roots = &self.ws.roots;
        let repo = roots
            .repo_root
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| roots.repo_root.display().to_string());
        let spec = self.ws.spec_dir();
        if spec == "." {
            repo
        } else {
            format!("{repo} › {spec}")
        }
    }

    /// The entity to open first: `root` when it exists, else the first root.
    pub fn start_id(&self) -> Option<EntityId> {
        if self.ws.get(scripture_core::model::ROOT_ID).is_some() {
            return Some(EntityId::new(scripture_core::model::ROOT_ID));
        }
        self.graph.roots().into_iter().next()
    }

    /// The entity a diagnostic belongs to: its `entity`, else the entity at its path.
    pub fn diagnostic_entity(&self, d: &Diagnostic) -> Option<EntityId> {
        if let Some(id) = &d.entity
            && self.ws.get(id.as_str()).is_some()
        {
            return Some(id.clone());
        }
        d.path
            .as_deref()
            .and_then(|p| self.ws.by_path(p))
            .map(|e| e.id.clone())
    }

    pub fn is_pending(&self, id: &str) -> bool {
        self.pending.contains_key(id)
    }

    pub fn counts_for(&self, id: &str) -> DiagCounts {
        self.entity_counts.get(id).copied().unwrap_or_default()
    }
}

/// The current mode (centre view).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Docs,
    Graph,
    Changes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Warning,
    Error,
}

/// A transient notice in the bottom bar.
#[derive(Debug, Clone)]
pub struct Toast {
    pub text: String,
    pub kind: ToastKind,
    /// Seconds the toast stays visible once shown.
    pub ttl: f64,
    /// `ctx` time at which the toast was first shown.
    pub shown_at: Option<f64>,
}

impl Toast {
    pub fn new(kind: ToastKind, text: impl Into<String>) -> Self {
        Toast {
            text: text.into(),
            kind,
            ttl: 5.0,
            shown_at: None,
        }
    }
}

/// What the Docs view should do with its scroll position on the next frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScrollRequest {
    Top,
    Anchor(String),
}

/// Old blob contents for the changes view.
#[derive(Debug, Clone)]
pub enum BlobState {
    Requested,
    Ready(Option<Arc<str>>),
}

/// Loading status for the top bar / start screen.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum LoadStatus {
    #[default]
    Idle,
    Loading(PathBuf),
    Failed {
        path: PathBuf,
        error: String,
    },
}

/// Severity toggles for the diagnostics panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeverityFilter {
    pub errors: bool,
    pub warnings: bool,
    pub infos: bool,
}

impl Default for SeverityFilter {
    fn default() -> Self {
        SeverityFilter {
            errors: true,
            warnings: true,
            infos: true,
        }
    }
}

impl SeverityFilter {
    pub fn allows(&self, s: Severity) -> bool {
        match s {
            Severity::Error => self.errors,
            Severity::Warning => self.warnings,
            Severity::Info => self.infos,
        }
    }
}

/// Sidebar UI state.
#[derive(Debug, Clone, Default)]
pub struct SidebarState {
    pub filter: String,
    pub expanded: BTreeSet<EntityId>,
    /// Set on navigation: the selected row scrolls into view once.
    pub reveal: bool,
}

/// State of the quick-open modal.
#[derive(Debug, Clone, Default)]
pub struct QuickOpenState {
    pub query: String,
    pub selected: usize,
}

/// Everything the UI renders from, apart from per-view caches.
#[derive(Default)]
pub struct AppState {
    pub snapshot: Option<Arc<Snapshot>>,
    pub mode: Mode,
    pub nav: Option<Navigator>,
    pub sidebar: SidebarState,
    pub diagnostics_open: bool,
    pub severity_filter: SeverityFilter,
    pub quick_open: Option<QuickOpenState>,
    pub toasts: Vec<Toast>,
    pub blob_cache: HashMap<Digest, BlobState>,
    pub scroll_request: Option<ScrollRequest>,
    pub load: LoadStatus,
    /// The selected change in the changes view.
    pub selected_change: Option<EntityId>,
    /// Set by `apply_snapshot` when the snapshot replaced one of another workspace.
    pub workspace_changed: bool,
}

impl AppState {
    pub fn toast(&mut self, kind: ToastKind, text: impl Into<String>) {
        let text = text.into();
        self.toasts.retain(|t| t.text != text);
        self.toasts.push(Toast::new(kind, text));
        if self.toasts.len() > 4 {
            self.toasts.remove(0);
        }
    }

    pub fn current(&self) -> Option<&Location> {
        self.nav.as_ref().map(Navigator::current)
    }

    pub fn current_id(&self) -> Option<&EntityId> {
        self.current().map(|l| &l.id)
    }

    /// Swaps in a new snapshot, keeping the selection by id. If the selected entity
    /// disappeared, selects its nearest existing parent (old containment, then id
    /// prefix, then the start entity) and shows a toast.
    pub fn apply_snapshot(&mut self, snap: Arc<Snapshot>) {
        let old = self.snapshot.take();
        let same_workspace = old
            .as_ref()
            .is_some_and(|o| o.ws.roots.spec_root == snap.ws.roots.spec_root);
        self.workspace_changed = !same_workspace;
        if !same_workspace {
            self.nav = None;
            self.blob_cache.clear();
            self.selected_change = None;
            self.sidebar.expanded.clear();
        }
        let exists = |id: &EntityId| snap.ws.get(id.as_str()).is_some();
        match self.nav.as_mut() {
            None => {
                if let Some(start) = snap.start_id() {
                    self.sidebar.expanded.insert(start.clone());
                    self.nav = Some(Navigator::new(Location::entity(start)));
                    self.scroll_request = Some(ScrollRequest::Top);
                    self.sidebar.reveal = true;
                }
            }
            Some(nav) => {
                let current = nav.current().id.clone();
                if !exists(&current) {
                    let fallback = fallback_for(&current, old.as_deref(), &snap);
                    if let Some(f) = fallback {
                        self.toasts.push(Toast::new(
                            ToastKind::Warning,
                            format!("`{current}` was removed; showing `{f}`"),
                        ));
                        nav.go(Location::entity(f));
                        self.scroll_request = Some(ScrollRequest::Top);
                        self.sidebar.reveal = true;
                    }
                }
                nav.retain(exists);
                if !exists(&nav.current().id) {
                    // The workspace became empty.
                    self.nav = None;
                }
            }
        }
        if let Some(sel) = &self.selected_change
            && !snap.pending.contains_key(sel)
        {
            self.selected_change = None;
        }
        self.sidebar
            .expanded
            .retain(|id| snap.ws.get(id.as_str()).is_some());
        self.load = LoadStatus::Idle;
        self.snapshot = Some(snap);
    }

    /// Navigates to an entity (pushes history), switches to Docs and requests a
    /// scroll to the anchor (or the top).
    pub fn navigate(&mut self, id: EntityId, anchor: Option<String>) {
        let loc = Location::new(id, anchor.clone());
        match self.nav.as_mut() {
            Some(nav) => nav.go(loc),
            None => self.nav = Some(Navigator::new(loc)),
        }
        self.mode = Mode::Docs;
        self.scroll_request = Some(match anchor {
            Some(a) if !a.is_empty() => ScrollRequest::Anchor(a),
            _ => ScrollRequest::Top,
        });
        self.sidebar.reveal = true;
    }

    pub fn back(&mut self) -> bool {
        let moved = self.nav.as_mut().is_some_and(Navigator::back);
        if moved {
            self.after_history_move();
        }
        moved
    }

    pub fn forward(&mut self) -> bool {
        let moved = self.nav.as_mut().is_some_and(Navigator::forward);
        if moved {
            self.after_history_move();
        }
        moved
    }

    fn after_history_move(&mut self) {
        self.mode = Mode::Docs;
        // Restore the remembered scroll position of the entity, unless the entry has an anchor.
        self.scroll_request = self
            .current()
            .and_then(|l| l.anchor.clone())
            .map(ScrollRequest::Anchor);
        self.sidebar.reveal = true;
    }
}

/// The entity to show when `missing` disappeared from the workspace.
pub fn fallback_for(
    missing: &EntityId,
    old: Option<&Snapshot>,
    new: &Snapshot,
) -> Option<EntityId> {
    let exists = |id: &str| new.ws.get(id).is_some();
    if let Some(old) = old {
        let mut cur = old.graph.parent(missing.as_str());
        while let Some(p) = cur {
            if exists(p.as_str()) {
                return Some(p.clone());
            }
            cur = old.graph.parent(p.as_str());
        }
    }
    let mut id = missing.as_str();
    while let Some((prefix, _)) = id.rsplit_once('/') {
        if exists(prefix) {
            return Some(EntityId::new(prefix));
        }
        id = prefix;
    }
    new.start_id()
}
