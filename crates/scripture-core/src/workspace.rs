//! Workspace discovery and loading (spec format §1–3).

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use globset::{Glob, GlobSet, GlobSetBuilder};
use unicode_normalization::UnicodeNormalization;

use crate::config::{CONFIG_FILE, Config, ConfigError, KindRegistry};
use crate::diagnostic::{Code, Diagnostic, Severity, normalize};
use crate::git::Git;
use crate::hash::{blob_digest, normalize_newlines};
use crate::lock::LOCK_FILE;
use crate::model::{
    Entity, EntityId, Link, Relation, RelationKind, Section, Status, check_id, derive_id,
};
use crate::parse::{self, LineIndex, Split};
use crate::resolve::{
    self, EntityIndex, ExactFsProbe, FileProbe, ResolveCtx, SetProbe, SplitProbe,
};

/// Entity files larger than this are flagged (S016).
pub const MAX_ENTITY_BYTES: usize = 1024 * 1024;

/// Diagnostic codes that make an entity non-syncable when reported at error level.
pub const LOAD_ERROR_CODES: &[Code] = &[
    Code::InvalidFrontmatter,
    Code::DuplicateId,
    Code::InvalidStatus,
    Code::InvalidId,
    Code::InvalidEncoding,
    Code::CaseCollision,
    Code::Symlink,
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Roots {
    pub spec_root: PathBuf,
    pub code_root: PathBuf,
    pub repo_root: PathBuf,
    /// Spec root relative to the repository root, `/`-terminated, or "" when equal.
    pub spec_prefix: String,
    /// Code root relative to the repository root, `/`-terminated, or "" when equal.
    pub code_prefix: String,
}

impl Roots {
    /// Computes roots for a spec root on disk. The repository root is the nearest
    /// ancestor containing `.git`, else the code root.
    pub fn resolve(spec_root: &Path, config: &Config) -> Roots {
        let spec_root = canonical(spec_root);
        let code_root = canonical(&spec_root.join(&config.code_root));
        let repo_root = find_repo_root(&spec_root)
            .map(|r| canonical(&r))
            .unwrap_or_else(|| code_root.clone());
        Roots::from_paths(spec_root, code_root, repo_root)
    }

    pub fn from_paths(spec_root: PathBuf, code_root: PathBuf, repo_root: PathBuf) -> Roots {
        let spec_prefix = prefix_of(&spec_root, &repo_root);
        let code_prefix = prefix_of(&code_root, &repo_root);
        Roots {
            spec_root,
            code_root,
            repo_root,
            spec_prefix,
            code_prefix,
        }
    }
}

pub fn canonical(p: &Path) -> PathBuf {
    dunce_canonicalize(p).unwrap_or_else(|| p.to_path_buf())
}

/// `fs::canonicalize` without Windows `\\?\` verbatim prefixes.
fn dunce_canonicalize(p: &Path) -> Option<PathBuf> {
    let c = std::fs::canonicalize(p).ok()?;
    #[cfg(windows)]
    {
        let s = c.to_string_lossy();
        if let Some(rest) = s.strip_prefix(r"\\?\")
            && !rest.starts_with("UNC\\")
        {
            return Some(PathBuf::from(rest));
        }
    }
    Some(c)
}

fn prefix_of(path: &Path, root: &Path) -> String {
    match path.strip_prefix(root) {
        Ok(rel) if rel.as_os_str().is_empty() => String::new(),
        Ok(rel) => format!("{}/", to_slash(rel)),
        Err(_) => String::new(),
    }
}

pub(crate) fn to_slash(p: &Path) -> String {
    p.components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

pub fn find_repo_root(start: &Path) -> Option<PathBuf> {
    let mut dir = Some(start);
    while let Some(d) = dir {
        if d.join(".git").exists() {
            return Some(d.to_path_buf());
        }
        dir = d.parent();
    }
    None
}

#[derive(Debug, thiserror::Error)]
pub enum DiscoverError {
    #[error("{0} does not contain {CONFIG_FILE}")]
    NotAWorkspace(String),
    #[error(
        "no Scripture workspace found (looked for {CONFIG_FILE} or scripture/{CONFIG_FILE} from {0} upward); run `scripture init`"
    )]
    NotFound(String),
    #[error("multiple Scripture workspaces found ({0}); pass --root to choose one")]
    Ambiguous(String),
}

/// Resolves the spec root (spec format §1.1).
pub fn discover(start: &Path, explicit: Option<&Path>) -> Result<PathBuf, DiscoverError> {
    if let Some(root) = explicit {
        let root = if root.is_absolute() {
            root.to_path_buf()
        } else {
            start.join(root)
        };
        if root.join(CONFIG_FILE).is_file() {
            return Ok(canonical(&root));
        }
        return Err(DiscoverError::NotAWorkspace(root.display().to_string()));
    }
    let start = canonical(start);
    let repo_root = find_repo_root(&start);
    let mut dir = Some(start.as_path());
    while let Some(d) = dir {
        if d.join(CONFIG_FILE).is_file() {
            return Ok(d.to_path_buf());
        }
        let nested = d.join("scripture");
        if nested.join(CONFIG_FILE).is_file() {
            return Ok(nested);
        }
        if repo_root.as_deref() == Some(d) {
            break;
        }
        dir = d.parent();
    }
    if let Some(repo) = repo_root {
        let found = search_depth(&repo, 3);
        match found.len() {
            0 => {}
            1 => return Ok(found.into_iter().next().unwrap()),
            _ => {
                let list = found
                    .iter()
                    .map(|p| p.display().to_string())
                    .collect::<Vec<_>>();
                return Err(DiscoverError::Ambiguous(list.join(", ")));
            }
        }
    }
    Err(DiscoverError::NotFound(start.display().to_string()))
}

fn search_depth(repo: &Path, max_depth: usize) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let walker = walkdir::WalkDir::new(repo)
        .max_depth(max_depth)
        .into_iter()
        .filter_entry(|e| {
            let name = e.file_name().to_string_lossy();
            e.depth() == 0 || !(name.starts_with('.') || name == "target" || name == "node_modules")
        });
    for entry in walker.flatten() {
        if entry.file_type().is_file()
            && entry.file_name() == CONFIG_FILE
            && let Some(parent) = entry.path().parent()
        {
            out.push(parent.to_path_buf());
        }
    }
    out.sort();
    out
}

#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    #[error(transparent)]
    Config(#[from] ConfigError),
    #[error("could not read workspace at {path}: {source}")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },
}

/// A loaded workspace.
pub struct Workspace {
    pub config: Config,
    pub roots: Roots,
    pub kinds: KindRegistry,
    entities: Vec<Entity>,
    by_id: HashMap<String, usize>,
    by_path: HashMap<String, usize>,
    excluded: BTreeSet<EntityId>,
    errored: BTreeSet<String>,
    md_paths: BTreeSet<String>,
    ignored_md: BTreeSet<String>,
    ignore: GlobSet,
    diagnostics: Vec<Diagnostic>,
    files: Vec<String>,
}

impl std::fmt::Debug for Workspace {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Workspace")
            .field("spec_root", &self.roots.spec_root)
            .field("entities", &self.entities.len())
            .finish()
    }
}

/// One Markdown file read from the spec root, before parsing.
struct RawFile {
    path: String,
    text: Option<String>, // None: not valid UTF-8
}

/// Spec-relative file listing produced by enumeration.
struct Listing {
    files: Vec<String>,
    md: Vec<String>,
    ignored_md: Vec<String>,
    symlinks: Vec<String>,
}

impl Workspace {
    /// Loads the workspace rooted at `spec_root` from disk.
    pub fn load(spec_root: &Path) -> Result<Workspace, LoadError> {
        let config = Config::load(&spec_root.join(CONFIG_FILE))?;
        let roots = Roots::resolve(spec_root, &config);
        let mut diagnostics = check_config_paths(&config, &roots);
        let ignore = build_ignore(&config, &mut diagnostics);
        let raw_paths = enumerate(&roots).map_err(|source| LoadError::Io {
            path: spec_root.display().to_string(),
            source,
        })?;
        let listing = classify(raw_paths.0, raw_paths.1, &ignore);
        for s in &listing.symlinks {
            diagnostics.push(
                Diagnostic::error(
                    Code::Symlink,
                    "symbolic links are not allowed in the spec and are never followed",
                )
                .at(s, None),
            );
        }
        let raw = read_parallel(&roots.spec_root, listing.md.clone());
        let spec_set = SetProbe::new(
            listing
                .files
                .iter()
                .map(|f| format!("{}{f}", roots.spec_prefix)),
        );
        let code = ExactFsProbe::new(roots.repo_root.clone());
        let spec_prefix = roots.spec_prefix.clone();
        let probe = SplitProbe {
            spec_prefix: &spec_prefix,
            spec: &spec_set,
            code: &code,
        };
        Ok(Workspace::build(
            config,
            roots,
            raw,
            listing,
            &probe,
            diagnostics,
            ignore,
        ))
    }

    /// Builds a workspace from in-memory files (spec-relative path, text). `probe`
    /// answers existence questions for repo paths (links to code and assets).
    pub fn from_memory(
        config: Config,
        roots: Roots,
        files: Vec<(String, String)>,
        probe: &dyn FileProbe,
    ) -> Workspace {
        let mut diagnostics = Vec::new();
        let ignore = build_ignore(&config, &mut diagnostics);
        let mut texts: HashMap<String, String> = HashMap::new();
        let mut paths = Vec::new();
        for (path, text) in files {
            paths.push(path.clone());
            texts.insert(path, text);
        }
        let listing = classify(paths, Vec::new(), &ignore);
        let raw = listing
            .md
            .iter()
            .map(|p| RawFile {
                path: p.clone(),
                text: texts.remove(p),
            })
            .collect();
        Workspace::build(config, roots, raw, listing, probe, diagnostics, ignore)
    }

    fn build(
        config: Config,
        roots: Roots,
        raw: Vec<RawFile>,
        listing: Listing,
        probe: &dyn FileProbe,
        mut diagnostics: Vec<Diagnostic>,
        ignore: GlobSet,
    ) -> Workspace {
        let kinds = config.kind_registry();
        let md_paths: BTreeSet<String> = listing
            .md
            .iter()
            .chain(listing.symlinks.iter().filter(|s| s.ends_with(".md")))
            .cloned()
            .collect();
        let parsed = parse_all(raw, &config, &mut diagnostics);

        let mut entities: Vec<Entity> = Vec::with_capacity(parsed.len());
        let mut pending_refs: Vec<Vec<(RelationKind, String, u32)>> = Vec::new();
        let mut pending_links: Vec<Vec<parse::RawLink>> = Vec::new();
        for p in parsed {
            pending_refs.push(p.refs);
            pending_links.push(p.links);
            entities.push(p.entity);
        }

        let mut excluded = BTreeSet::new();
        // Reserved and invalid ids.
        for e in &entities {
            if let Err(reason) = check_id(e.id.as_str()) {
                diagnostics.push(
                    Diagnostic::error(Code::InvalidId, format!("invalid id `{}`: {reason}", e.id))
                        .at(&e.path, None)
                        .entity(&e.id),
                );
                excluded.insert(e.id.clone());
            } else if e.id.is_root() && e.path != "README.md" && e.path != "index.md" {
                diagnostics.push(
                    Diagnostic::error(
                        Code::InvalidId,
                        "the id `root` is reserved for the spec root's README.md",
                    )
                    .at(&e.path, None)
                    .entity(&e.id)
                    .hint("rename the file or pin a different `id`"),
                );
                excluded.insert(e.id.clone());
            }
        }

        // Duplicates (exact) and collisions under case-folding.
        let mut by_id_all: HashMap<&str, Vec<usize>> = HashMap::new();
        for (i, e) in entities.iter().enumerate() {
            by_id_all.entry(e.id.as_str()).or_default().push(i);
        }
        let mut dup_ids: Vec<&str> = by_id_all
            .iter()
            .filter(|(_, v)| v.len() > 1)
            .map(|(k, _)| *k)
            .collect();
        dup_ids.sort();
        for id in dup_ids {
            let idxs = &by_id_all[id];
            for &i in idxs {
                let others: Vec<&str> = idxs
                    .iter()
                    .filter(|&&j| j != i)
                    .map(|&j| entities[j].path.as_str())
                    .collect();
                diagnostics.push(
                    Diagnostic::error(
                        Code::DuplicateId,
                        format!(
                            "duplicate id `{id}` (also declared by {})",
                            others.join(", ")
                        ),
                    )
                    .at(&entities[i].path, None)
                    .entity(&entities[i].id),
                );
            }
            excluded.insert(EntityId::new(id));
        }
        let mut folded_ids: HashMap<String, &str> = HashMap::new();
        let mut folded_paths: HashMap<String, &str> = HashMap::new();
        for e in &entities {
            let key = e.id.as_str().to_lowercase();
            match folded_ids.get(&key) {
                Some(prev) if *prev != e.id.as_str() => diagnostics.push(
                    Diagnostic::error(
                        Code::CaseCollision,
                        format!(
                            "id `{}` collides with `{prev}` on case-insensitive file systems",
                            e.id
                        ),
                    )
                    .at(&e.path, None)
                    .entity(&e.id),
                ),
                Some(_) => {}
                None => {
                    folded_ids.insert(key, e.id.as_str());
                }
            }
            let pkey: String = e.path.nfc().collect::<String>().to_lowercase();
            match folded_paths.get(&pkey) {
                Some(prev) if *prev != e.path => diagnostics.push(
                    Diagnostic::error(
                        Code::CaseCollision,
                        format!(
                            "`{}` and `{prev}` differ only by case or Unicode form",
                            e.path
                        ),
                    )
                    .at(&e.path, None)
                    .hint("rename one of them"),
                ),
                Some(_) => {}
                None => {
                    folded_paths.insert(pkey, e.path.as_str());
                }
            }
        }

        // Index: entities sorted by (id, path); `get` returns the first by path.
        let mut order: Vec<usize> = (0..entities.len()).collect();
        order.sort_by(|&a, &b| {
            (entities[a].id.as_str(), &entities[a].path)
                .cmp(&(entities[b].id.as_str(), &entities[b].path))
        });
        type Slot = (
            Entity,
            Vec<(RelationKind, String, u32)>,
            Vec<parse::RawLink>,
        );
        let mut slots: Vec<Option<Slot>> = entities
            .into_iter()
            .zip(pending_refs)
            .zip(pending_links)
            .map(|((e, r), l)| Some((e, r, l)))
            .collect();
        let mut entities = Vec::with_capacity(slots.len());
        let mut refs = Vec::with_capacity(slots.len());
        let mut links = Vec::with_capacity(slots.len());
        for i in order {
            let (e, r, l) = slots[i].take().expect("each slot taken once");
            entities.push(e);
            refs.push(r);
            links.push(l);
        }
        let mut by_id = HashMap::new();
        let mut by_path = HashMap::new();
        for (i, e) in entities.iter().enumerate() {
            by_id.entry(e.id.as_str().to_string()).or_insert(i);
            by_path.insert(e.path.clone(), i);
        }

        // Resolve relations and links now that every id is known.
        let index = Index {
            by_id: &by_id,
            by_path: &by_path,
            entities: &entities,
        };
        let ctx = ResolveCtx {
            index: &index,
            spec_prefix: &roots.spec_prefix,
            probe,
        };
        let resolved: Vec<(Vec<Relation>, Vec<Link>)> = entities
            .iter()
            .enumerate()
            .map(|(i, e)| {
                let relations = refs[i]
                    .iter()
                    .map(|(kind, raw, line)| {
                        let r = resolve::resolve_ref(&e.path, raw, &ctx);
                        Relation {
                            kind: *kind,
                            raw: raw.clone(),
                            target: r.target,
                            shadowed: r.shadowed,
                            line: *line,
                        }
                    })
                    .collect();
                let links = links[i]
                    .iter()
                    .map(|l| Link {
                        text: l.text.clone(),
                        dest: l.dest.clone(),
                        target: resolve::resolve_link(&e.path, &l.dest, &ctx),
                        line: l.line,
                        image: l.image,
                    })
                    .collect();
                (relations, links)
            })
            .collect();
        for (e, (relations, links)) in entities.iter_mut().zip(resolved) {
            e.relations = relations;
            e.links = links;
        }

        normalize(&mut diagnostics);
        let errored: BTreeSet<String> = diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error && LOAD_ERROR_CODES.contains(&d.code))
            .filter_map(|d| d.path.clone())
            .collect();
        Workspace {
            config,
            roots,
            kinds,
            entities,
            by_id,
            by_path,
            excluded,
            errored,
            md_paths,
            ignored_md: listing.ignored_md.into_iter().collect(),
            ignore,
            diagnostics,
            files: listing.files,
        }
    }

    /// All entities, sorted by id (then path for duplicates).
    pub fn entities(&self) -> &[Entity] {
        &self.entities
    }

    pub fn get(&self, id: &str) -> Option<&Entity> {
        self.by_id.get(id).map(|&i| &self.entities[i])
    }

    pub fn by_path(&self, spec_path: &str) -> Option<&Entity> {
        self.by_path.get(spec_path).map(|&i| &self.entities[i])
    }

    /// Diagnostics produced while loading (parse errors, duplicates, invalid ids…).
    pub fn load_diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    /// Ids excluded from sync because they are duplicated, invalid or reserved.
    pub fn excluded_ids(&self) -> &BTreeSet<EntityId> {
        &self.excluded
    }

    /// True when the entity has an error-level load diagnostic.
    pub fn has_load_error(&self, e: &Entity) -> bool {
        self.errored.contains(&e.path)
    }

    /// Unique valid id, no load errors, not a draft (sync model §1).
    pub fn is_syncable(&self, e: &Entity) -> bool {
        !self.excluded.contains(&e.id) && !self.errored.contains(&e.path) && e.is_syncable()
    }

    pub fn syncable(&self) -> impl Iterator<Item = &Entity> {
        self.entities.iter().filter(|e| self.is_syncable(e))
    }

    /// True if an entity file exists at `spec_path`, whether or not it parsed.
    pub fn has_file(&self, spec_path: &str) -> bool {
        self.md_paths.contains(spec_path) || self.ignored_md.contains(spec_path)
    }

    /// True if `spec_path` matches an `ignore` glob (whether or not the file exists).
    pub fn is_ignored(&self, spec_path: &str) -> bool {
        self.ignore.is_match(spec_path)
    }

    /// True while some entity file has a load error that can hide its id (any load-level
    /// error except a duplicate id); removals are then report-only (sync model §3).
    pub fn ids_may_be_hidden(&self) -> bool {
        self.diagnostics.iter().any(|d| {
            d.severity == Severity::Error
                && LOAD_ERROR_CODES.contains(&d.code)
                && d.code != Code::DuplicateId
        })
    }

    /// Every file under the spec root (entities and assets), spec-relative.
    pub fn spec_files(&self) -> &[String] {
        &self.files
    }

    /// Resolves user input (an id, or a spec path with or without the spec prefix).
    pub fn lookup(&self, input: &str) -> Option<&Entity> {
        let input = input.trim().trim_start_matches("./");
        if let Some(e) = self.get(input) {
            return Some(e);
        }
        let path = input
            .strip_prefix(self.roots.spec_prefix.as_str())
            .unwrap_or(input);
        self.by_path(path)
            .or_else(|| self.by_path(&format!("{path}.md")))
    }

    /// The closest ids to `input` by edit distance (for "did you mean" hints).
    pub fn suggest(&self, input: &str, max: usize) -> Vec<&EntityId> {
        let mut scored: Vec<(usize, &EntityId)> = self
            .entities
            .iter()
            .map(|e| (crate::validate::edit_distance(input, e.id.as_str()), &e.id))
            .filter(|(d, id)| *d <= (id.as_str().len() / 2).max(2))
            .collect();
        scored.sort();
        scored.dedup();
        scored.into_iter().take(max).map(|(_, id)| id).collect()
    }

    /// Repository-relative path of a spec file.
    pub fn repo_path(&self, spec_path: &str) -> String {
        format!("{}{}", self.roots.spec_prefix, spec_path)
    }

    pub fn lock_path(&self) -> PathBuf {
        self.roots.spec_root.join(LOCK_FILE)
    }

    /// Resolves the relations and links of `text` as if it were the entity file at
    /// `spec_path`, against this workspace's index. File existence is not probed, so
    /// two resolutions compare equal exactly when they point at the same targets.
    pub fn resolve_as(
        &self,
        spec_path: &str,
        text: &str,
    ) -> (
        Vec<(RelationKind, Option<EntityId>)>,
        Vec<crate::model::LinkTarget>,
    ) {
        struct NullProbe;
        impl FileProbe for NullProbe {
            fn exists(&self, _: &str) -> bool {
                false
            }
            fn is_dir(&self, _: &str) -> bool {
                false
            }
        }
        let (parsed, _) = parse_entity(spec_path, text, &self.config);
        let index = Index {
            by_id: &self.by_id,
            by_path: &self.by_path,
            entities: &self.entities,
        };
        let ctx = ResolveCtx {
            index: &index,
            spec_prefix: &self.roots.spec_prefix,
            probe: &NullProbe,
        };
        let rels = parsed
            .refs
            .iter()
            .map(|(k, raw, _)| (*k, resolve::resolve_ref(spec_path, raw, &ctx).target))
            .collect();
        let links = parsed
            .links
            .iter()
            .map(|l| resolve::resolve_link(spec_path, &l.dest, &ctx))
            .collect();
        (rels, links)
    }

    /// Spec root relative to the repository root, without a trailing slash ("." if equal).
    pub fn spec_dir(&self) -> String {
        let p = self.roots.spec_prefix.trim_end_matches('/');
        if p.is_empty() { ".".into() } else { p.into() }
    }

    /// Code root relative to the repository root, without a trailing slash ("." if equal).
    pub fn code_dir(&self) -> String {
        let p = self.roots.code_prefix.trim_end_matches('/');
        if p.is_empty() { ".".into() } else { p.into() }
    }
}

struct Index<'a> {
    by_id: &'a HashMap<String, usize>,
    by_path: &'a HashMap<String, usize>,
    entities: &'a [Entity],
}

impl EntityIndex for Index<'_> {
    fn has_id(&self, id: &str) -> bool {
        self.by_id.contains_key(id)
    }

    fn id_for_path(&self, spec_path: &str) -> Option<EntityId> {
        self.by_path
            .get(spec_path)
            .map(|&i| self.entities[i].id.clone())
    }
}

/// True for paths with a segment starting with `.` or `_`.
pub fn is_excluded_path(spec_path: &str) -> bool {
    spec_path
        .split('/')
        .any(|seg| seg.starts_with('.') || seg.starts_with('_'))
}

fn build_ignore(config: &Config, diagnostics: &mut Vec<Diagnostic>) -> GlobSet {
    let mut builder = GlobSetBuilder::new();
    for pattern in &config.ignore {
        match Glob::new(pattern) {
            Ok(g) => {
                builder.add(g);
            }
            Err(e) => diagnostics.push(
                Diagnostic::error(
                    Code::InvalidGlob,
                    format!("invalid ignore glob `{pattern}`: {e}"),
                )
                .at(CONFIG_FILE, None),
            ),
        }
    }
    builder.build().unwrap_or_else(|_| GlobSet::empty())
}

/// S027: configured paths must stay inside the repository.
fn check_config_paths(config: &Config, roots: &Roots) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let inside = |p: &Path| canonical(p).starts_with(&roots.repo_root);
    if !roots.code_root.starts_with(&roots.repo_root) {
        out.push(
            Diagnostic::error(
                Code::ConfigPathEscapes,
                format!(
                    "`code_root = {:?}` points outside the repository",
                    config.code_root
                ),
            )
            .at(CONFIG_FILE, None),
        );
    }
    let mut check = |key: &str, rel: &str| {
        if rel.is_empty() {
            return;
        }
        let joined = roots.spec_root.join(rel);
        let lexical_ok = resolve::normalize_path(&roots.spec_prefix, rel).is_some();
        if !lexical_ok || (joined.exists() && !inside(&joined)) {
            out.push(
                Diagnostic::error(
                    Code::ConfigPathEscapes,
                    format!("`{key} = {rel:?}` points outside the repository"),
                )
                .at(CONFIG_FILE, None),
            );
        }
    };
    check("agent.instructions_file", &config.agent.instructions_file);
    for (name, k) in &config.kinds {
        if let Some(t) = &k.template {
            check(&format!("kinds.{name}.template"), t);
        }
    }
    out
}

/// Lists spec files relative to the spec root. Inside a git repository this is git's
/// view (`ls-files --cached --others --exclude-standard`); otherwise a directory walk.
/// Returns (regular files, symlinks).
fn enumerate(roots: &Roots) -> std::io::Result<(Vec<String>, Vec<String>)> {
    if let Ok(Some(git)) = Git::discover(&roots.spec_root)
        && canonical(git.root()) == roots.repo_root
    {
        let pathspec = roots.spec_prefix.trim_end_matches('/');
        if let Ok(listed) = git.ls_files(pathspec) {
            let mut files = Vec::new();
            let mut links = Vec::new();
            for repo_path in listed {
                let Some(rel) = repo_path.strip_prefix(roots.spec_prefix.as_str()) else {
                    continue;
                };
                match std::fs::symlink_metadata(roots.repo_root.join(&repo_path)) {
                    Ok(m) if m.file_type().is_symlink() => links.push(rel.to_string()),
                    Ok(m) if m.is_file() => files.push(rel.to_string()),
                    _ => {} // deleted in the working tree, or not a file
                }
            }
            return Ok((files, links));
        }
    }
    let mut files = Vec::new();
    let mut links = Vec::new();
    let walker = walkdir::WalkDir::new(&roots.spec_root).follow_links(false);
    for entry in walker {
        let entry = entry.map_err(std::io::Error::other)?;
        if entry.depth() == 0 {
            continue;
        }
        let rel = to_slash(
            entry
                .path()
                .strip_prefix(&roots.spec_root)
                .unwrap_or(entry.path()),
        );
        if entry.file_type().is_symlink() {
            links.push(rel);
        } else if entry.file_type().is_file() {
            files.push(rel);
        }
    }
    Ok((files, links))
}

fn classify(files: Vec<String>, symlinks: Vec<String>, ignore: &GlobSet) -> Listing {
    let mut out = Listing {
        files: Vec::new(),
        md: Vec::new(),
        ignored_md: Vec::new(),
        symlinks: Vec::new(),
    };
    for f in files {
        if is_excluded_path(&f) {
            continue;
        }
        if ignore.is_match(&f) {
            if f.ends_with(".md") {
                out.ignored_md.push(f);
            }
            continue;
        }
        if f.ends_with(".md") {
            out.md.push(f.clone());
        }
        out.files.push(f);
    }
    out.symlinks = symlinks
        .into_iter()
        .filter(|s| !is_excluded_path(s))
        .collect();
    out.files.sort();
    out.md.sort();
    out.ignored_md.sort();
    out.symlinks.sort();
    out
}

fn read_parallel(root: &Path, files: Vec<String>) -> Vec<RawFile> {
    let read = |path: String| {
        let text = std::fs::read(root.join(&path))
            .ok()
            .and_then(|b| String::from_utf8(b).ok());
        RawFile { path, text }
    };
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .min(8);
    if files.len() < 64 || threads == 1 {
        return files.into_iter().map(read).collect();
    }
    let chunk = files.len().div_ceil(threads);
    let chunks: Vec<Vec<String>> = files.chunks(chunk).map(|c| c.to_vec()).collect();
    std::thread::scope(|s| {
        let handles: Vec<_> = chunks
            .into_iter()
            .map(|c| s.spawn(move || c.into_iter().map(read).collect::<Vec<_>>()))
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().unwrap_or_default())
            .collect()
    })
}

pub(crate) struct ParsedEntity {
    pub(crate) entity: Entity,
    pub(crate) refs: Vec<(RelationKind, String, u32)>,
    pub(crate) links: Vec<parse::RawLink>,
}

fn parse_all(
    raw: Vec<RawFile>,
    config: &Config,
    diagnostics: &mut Vec<Diagnostic>,
) -> Vec<ParsedEntity> {
    let parse_one = |f: RawFile| -> (Option<ParsedEntity>, Vec<Diagnostic>) {
        match f.text {
            Some(text) => {
                let (p, d) = parse_entity(&f.path, &text, config);
                (Some(p), d)
            }
            None => (
                None,
                vec![
                    Diagnostic::error(Code::InvalidEncoding, "file is not valid UTF-8")
                        .at(&f.path, None),
                ],
            ),
        }
    };
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .min(8);
    let results: Vec<(Option<ParsedEntity>, Vec<Diagnostic>)> = if raw.len() < 64 || threads == 1 {
        raw.into_iter().map(parse_one).collect()
    } else {
        let chunk = raw.len().div_ceil(threads);
        let mut chunks: Vec<Vec<RawFile>> = Vec::new();
        let mut it = raw.into_iter().peekable();
        while it.peek().is_some() {
            chunks.push(it.by_ref().take(chunk).collect());
        }
        std::thread::scope(|s| {
            let handles: Vec<_> = chunks
                .into_iter()
                .map(|c| s.spawn(move || c.into_iter().map(parse_one).collect::<Vec<_>>()))
                .collect();
            handles
                .into_iter()
                .flat_map(|h| h.join().unwrap_or_default())
                .collect()
        })
    };
    let mut out = Vec::with_capacity(results.len());
    for (p, d) in results {
        diagnostics.extend(d);
        if let Some(p) = p {
            out.push(p);
        }
    }
    out.sort_by(|a, b| a.entity.path.cmp(&b.entity.path));
    out
}

/// Parses one entity file. Never fails: problems become diagnostics.
pub(crate) fn parse_entity(
    path: &str,
    text: &str,
    config: &Config,
) -> (ParsedEntity, Vec<Diagnostic>) {
    let mut diags = Vec::new();
    let normalized = normalize_newlines(text);
    // The digest covers the bytes git stores (BOM included); parsing ignores the BOM.
    let digest = blob_digest(&normalized);
    let without_bom = normalized.strip_prefix('\u{feff}').unwrap_or(&normalized);
    let source: Arc<str> = Arc::from(without_bom);
    if source.len() > MAX_ENTITY_BYTES {
        diags.push(
            Diagnostic::warning(
                Code::FileTooLarge,
                format!(
                    "entity file is {} KB; the limit is {} KB",
                    source.len() / 1024,
                    MAX_ENTITY_BYTES / 1024
                ),
            )
            .at(path, None),
        );
    }
    let lines = LineIndex::new(&source);
    let (fm, body_offset) = match parse::split_frontmatter(&source) {
        Split::None => (parse::Frontmatter::default(), 0),
        Split::Unterminated => {
            diags.push(
                Diagnostic::error(
                    Code::InvalidFrontmatter,
                    "frontmatter opening `---` has no closing `---`; the file is treated as body",
                )
                .at(path, Some(1)),
            );
            (parse::Frontmatter::default(), 0)
        }
        Split::Frontmatter(block) => {
            let offset = block.body_offset;
            match parse::parse_frontmatter(&block) {
                Ok((fm, errs)) => {
                    for e in errs {
                        diags.push(
                            Diagnostic::error(Code::InvalidFrontmatter, e.message).at(path, e.line),
                        );
                    }
                    (fm, offset)
                }
                Err(e) => {
                    diags.push(
                        Diagnostic::error(
                            Code::InvalidFrontmatter,
                            format!("invalid YAML: {}", e.message),
                        )
                        .at(path, e.line.or(Some(1))),
                    );
                    (parse::Frontmatter::default(), offset)
                }
            }
        }
    };
    let scan = parse::scan_markdown(&source, body_offset, &lines);

    let pinned_id = fm.id.is_some();
    let raw_id = fm.id.clone().unwrap_or_else(|| derive_id(path));
    let id = EntityId::new(raw_id.nfc().collect::<String>());
    let status = match fm.status.as_deref() {
        None => Status::Active,
        Some(s) => Status::parse(s).unwrap_or_else(|| {
            diags.push(
                Diagnostic::error(
                    Code::InvalidStatus,
                    format!("invalid status `{s}`; expected draft, active or deprecated"),
                )
                .at(path, fm.key_lines.get("status").copied())
                .hint("treated as `draft` until fixed"),
            );
            Status::Draft
        }),
    };
    let title = fm
        .title
        .clone()
        .or_else(|| scan.title.clone())
        .unwrap_or_else(|| title_from_id(id.as_str()));
    let mut refs = Vec::new();
    for (kind, values) in [
        (RelationKind::Extends, &fm.extends),
        (RelationKind::Implements, &fm.implements),
        (RelationKind::Uses, &fm.uses),
    ] {
        let line = fm.key_lines.get(kind.key()).copied().unwrap_or(1);
        for v in values {
            refs.push((kind, v.clone(), line));
        }
    }
    let sections = scan
        .sections
        .iter()
        .map(|s| Section {
            key: s.key.clone(),
            title: s.title.clone(),
            level: s.level,
            line: s.line,
            body: s.body.clone(),
        })
        .collect();
    let entity = Entity {
        id,
        pinned_id,
        path: path.to_string(),
        kind: fm
            .kind
            .clone()
            .unwrap_or_else(|| config.defaults.kind.clone()),
        title,
        title_line: scan.title_line,
        explicit_title: fm.title.is_some(),
        summary: fm.summary.clone().or(scan.summary.clone()),
        status,
        relations: Vec::new(),
        code: fm.code.clone(),
        owners: fm.owners.clone(),
        tags: fm.tags.clone(),
        sections,
        links: Vec::new(),
        extra: fm.extra.clone(),
        frontmatter_keys: {
            let mut keys: Vec<(String, u32)> = fm
                .raw
                .keys()
                .map(|k| (k.clone(), fm.key_lines.get(k).copied().unwrap_or(1)))
                .collect();
            keys.sort_by_key(|(_, l)| *l);
            keys
        },
        source,
        body_offset,
        digest,
    };
    (
        ParsedEntity {
            entity,
            refs,
            links: scan.links,
        },
        diags,
    )
}

fn capitalize(w: &str) -> String {
    let mut c = w.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// Title-cases the last segment of an id (`tax-calculator` → `Tax Calculator`).
pub fn title_from_id(id: &str) -> String {
    let last = id.rsplit('/').next().unwrap_or(id);
    last.split(['-', '_'])
        .filter(|w| !w.is_empty())
        .map(capitalize)
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::resolve::SetProbe;

    pub(crate) fn mem(files: &[(&str, &str)]) -> Workspace {
        mem_with(Config::default(), files)
    }

    pub(crate) fn mem_with(config: Config, files: &[(&str, &str)]) -> Workspace {
        let roots = Roots::from_paths("/r/scripture".into(), "/r".into(), "/r".into());
        let files: Vec<(String, String)> = files
            .iter()
            .map(|(p, t)| (p.to_string(), t.to_string()))
            .collect();
        let probe = SetProbe::new(files.iter().map(|(p, _)| format!("scripture/{p}")));
        Workspace::from_memory(config, roots, files, &probe)
    }

    fn codes(ws: &Workspace) -> Vec<&'static str> {
        ws.load_diagnostics()
            .iter()
            .map(|d| d.code.as_str())
            .collect()
    }

    #[test]
    fn loads_entities_with_derived_and_pinned_ids() {
        let ws = mem(&[
            ("README.md", "# Root\n"),
            ("billing/README.md", "---\nkind: system\n---\n# Billing\n"),
            (
                "billing/invoice.md",
                "---\nkind: class\nuses: tax\n---\n# Invoice\n",
            ),
            ("billing/tax.md", "---\nid: taxes\n---\n# Tax\n"),
        ]);
        let ids: Vec<_> = ws.entities().iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["billing", "billing/invoice", "root", "taxes"]);
        let inv = ws.get("billing/invoice").unwrap();
        assert_eq!(inv.kind, "class");
        assert_eq!(inv.relations[0].target, None); // `tax` is pinned to `taxes`
        assert!(ws.get("taxes").unwrap().pinned_id);
    }

    #[test]
    fn excludes_hidden_and_underscore_paths() {
        let ws = mem(&[
            ("README.md", "# R\n"),
            ("_templates/class.md", "# T\n"),
            (".hidden/x.md", "# X\n"),
            ("_agent.md", "x"),
        ]);
        assert_eq!(ws.entities().len(), 1);
    }

    #[test]
    fn duplicate_ids_are_reported_and_excluded() {
        let ws = mem(&[
            ("a.md", "---\nid: same\n---\n# A\n"),
            ("b.md", "---\nid: same\n---\n# B\n"),
        ]);
        assert!(ws.excluded_ids().contains("same"));
        assert_eq!(codes(&ws).iter().filter(|c| **c == "S003").count(), 2);
        assert_eq!(ws.get("same").unwrap().path, "a.md");
        assert_eq!(ws.syncable().count(), 0);
    }

    #[test]
    fn folder_entity_and_file_collide() {
        let ws = mem(&[("billing.md", "# A\n"), ("billing/README.md", "# B\n")]);
        assert!(ws.excluded_ids().contains("billing"));
        let ws = mem(&[
            ("billing/README.md", "# A\n"),
            ("billing/index.md", "# B\n"),
        ]);
        assert!(ws.excluded_ids().contains("billing"));
    }

    #[test]
    fn case_collisions_are_reported() {
        let ws = mem(&[("Billing.md", "# A\n"), ("billing.md", "# B\n")]);
        assert!(codes(&ws).contains(&"S021"));
        assert_eq!(ws.syncable().count(), 1);
    }

    #[test]
    fn root_is_reserved() {
        let ws = mem(&[("README.md", "# R\n"), ("root.md", "# X\n")]);
        assert!(codes(&ws).contains(&"S013"));
        let ws = mem(&[("x.md", "---\nid: root\n---\n# X\n")]);
        assert!(codes(&ws).contains(&"S013"));
    }

    #[test]
    fn titles_fall_back_to_id() {
        let ws = mem(&[("tax-calculator.md", "no heading\n")]);
        assert_eq!(ws.get("tax-calculator").unwrap().title, "Tax Calculator");
    }

    #[test]
    fn invalid_status_is_draft_and_not_syncable() {
        let ws = mem(&[("a.md", "---\nstatus: wip\n---\n# A\n")]);
        let a = ws.get("a").unwrap();
        assert_eq!(a.status, Status::Draft);
        assert!(!ws.is_syncable(a));
        assert!(codes(&ws).contains(&"S009"));
    }

    #[test]
    fn load_errors_make_entities_non_syncable_but_present() {
        let ws = mem(&[("a.md", "---\nid: pinned\nuses: [x\n---\n# A\n")]);
        let a = ws.by_path("a.md").unwrap();
        assert!(ws.has_load_error(a));
        assert!(!ws.is_syncable(a));
        assert!(ws.has_file("a.md"));
    }

    #[test]
    fn bom_is_ignored_for_parsing_but_hashed() {
        let with_bom = "\u{feff}---\nstatus: draft\n---\n# A\n";
        let ws = mem(&[("a.md", with_bom)]);
        let a = ws.get("a").unwrap();
        assert_eq!(a.status, Status::Draft);
        assert_eq!(a.digest, blob_digest(with_bom));
        assert_ne!(a.digest, blob_digest(&with_bom[3..]));
    }

    #[test]
    fn ids_are_nfc_normalized() {
        let nfd = "cafe\u{301}.md"; // e + combining acute
        let ws = mem(&[(nfd, "# Café\n")]);
        assert_eq!(ws.entities()[0].id.as_str(), "caf\u{e9}");
    }

    #[test]
    fn ignored_files_are_tracked() {
        let mut cfg = Config::default();
        cfg.ignore = vec!["archive/**".into()];
        let ws = mem_with(cfg, &[("archive/old.md", "# Old\n"), ("a.md", "# A\n")]);
        assert!(ws.get("archive/old").is_none());
        assert!(ws.is_ignored("archive/old.md"));
        assert!(ws.has_file("archive/old.md"));
    }

    #[test]
    fn lookup_accepts_ids_and_paths() {
        let ws = mem(&[("billing/invoice.md", "# I\n")]);
        assert!(ws.lookup("billing/invoice").is_some());
        assert!(ws.lookup("billing/invoice.md").is_some());
        assert!(ws.lookup("scripture/billing/invoice.md").is_some());
        assert!(ws.lookup("./billing/invoice.md").is_some());
    }

    #[test]
    fn crlf_files_have_lf_digests() {
        let a = mem(&[("a.md", "# A\r\nbody\r\n")]);
        let b = mem(&[("a.md", "# A\nbody\n")]);
        assert_eq!(a.get("a").unwrap().digest, b.get("a").unwrap().digest);
    }

    #[test]
    fn loads_from_disk_with_git_and_rejects_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let sh = |args: &[&str]| {
            assert!(
                std::process::Command::new("git")
                    .args(args)
                    .current_dir(root)
                    .status()
                    .unwrap()
                    .success()
            )
        };
        sh(&["init", "-q"]);
        std::fs::create_dir_all(root.join("scripture/billing")).unwrap();
        std::fs::write(root.join("scripture/scripture.toml"), "version = 1\n").unwrap();
        std::fs::write(root.join("scripture/README.md"), "# Root\n").unwrap();
        std::fs::write(
            root.join("scripture/billing/invoice.md"),
            "# Invoice\n[code](../../src/lib.rs)\n",
        )
        .unwrap();
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/lib.rs"), "").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("/etc/hosts", root.join("scripture/leak.md")).unwrap();
        let spec = discover(&root.join("src"), None).unwrap();
        let ws = Workspace::load(&spec).unwrap();
        assert_eq!(ws.roots.spec_prefix, "scripture/");
        assert!(ws.get("billing/invoice").is_some());
        assert!(ws.get("leak").is_none());
        #[cfg(unix)]
        assert!(
            ws.load_diagnostics()
                .iter()
                .any(|d| d.code == Code::Symlink)
        );
        let inv = ws.get("billing/invoice").unwrap();
        assert!(matches!(
            inv.links[0].target,
            crate::model::LinkTarget::File { exists: true, .. }
        ));
    }
}
