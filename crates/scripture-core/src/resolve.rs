//! Resolution of relation refs and body link destinations (04 §5.2, §6).

use std::collections::HashSet;
use std::path::PathBuf;

use crate::model::{EntityId, LinkTarget, ROOT_ID};

/// Answers existence questions about repository paths (`/`-separated, repo-relative).
pub trait FileProbe: Send + Sync {
    fn exists(&self, repo_path: &str) -> bool;
    fn is_dir(&self, repo_path: &str) -> bool;
}

/// Probes the real file system under a repository root.
pub struct FsProbe {
    pub repo_root: PathBuf,
}

impl FileProbe for FsProbe {
    fn exists(&self, repo_path: &str) -> bool {
        self.repo_root.join(repo_path).exists()
    }

    fn is_dir(&self, repo_path: &str) -> bool {
        self.repo_root.join(repo_path).is_dir()
    }
}

/// Probes the file system case-exactly: every path component must match a directory
/// entry byte-for-byte, so results agree on case-insensitive and case-sensitive file
/// systems. Directory listings are cached.
pub struct ExactFsProbe {
    pub repo_root: PathBuf,
    cache: std::sync::Mutex<std::collections::HashMap<String, Option<HashSet<String>>>>,
}

impl ExactFsProbe {
    pub fn new(repo_root: PathBuf) -> Self {
        ExactFsProbe {
            repo_root,
            cache: Default::default(),
        }
    }

    fn listing_contains(&self, dir: &str, name: &str) -> Option<bool> {
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        let entry = cache.entry(dir.to_string()).or_insert_with(|| {
            let path = if dir.is_empty() {
                self.repo_root.clone()
            } else {
                self.repo_root.join(dir)
            };
            std::fs::read_dir(path).ok().map(|rd| {
                rd.flatten()
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect()
            })
        });
        entry.as_ref().map(|set| set.contains(name))
    }

    fn exact(&self, repo_path: &str) -> bool {
        let mut dir = String::new();
        for seg in repo_path.split('/').filter(|s| !s.is_empty()) {
            if self.listing_contains(&dir, seg) != Some(true) {
                return false;
            }
            if !dir.is_empty() {
                dir.push('/');
            }
            dir.push_str(seg);
        }
        true
    }
}

impl FileProbe for ExactFsProbe {
    fn exists(&self, repo_path: &str) -> bool {
        self.exact(repo_path)
    }

    fn is_dir(&self, repo_path: &str) -> bool {
        self.exact(repo_path) && self.repo_root.join(repo_path).is_dir()
    }
}

/// Answers spec-internal paths from an in-memory set and everything else from another
/// probe.
pub struct SplitProbe<'a> {
    pub spec_prefix: &'a str,
    pub spec: &'a SetProbe,
    pub code: &'a dyn FileProbe,
}

impl FileProbe for SplitProbe<'_> {
    fn exists(&self, repo_path: &str) -> bool {
        if self.in_spec(repo_path) {
            self.spec.exists(repo_path)
        } else {
            self.code.exists(repo_path)
        }
    }

    fn is_dir(&self, repo_path: &str) -> bool {
        if self.in_spec(repo_path) {
            self.spec.is_dir(repo_path)
        } else {
            self.code.is_dir(repo_path)
        }
    }
}

impl SplitProbe<'_> {
    fn in_spec(&self, repo_path: &str) -> bool {
        self.spec_prefix.is_empty()
            || repo_path.starts_with(self.spec_prefix)
            || repo_path == self.spec_prefix.trim_end_matches('/')
    }
}

/// GitHub-compatible heading slug: lowercase; drop everything except letters, digits,
/// spaces, `-` and `_`; spaces become `-`.
pub fn slugify(heading: &str) -> String {
    let mut out = String::with_capacity(heading.len());
    for c in heading.trim().chars() {
        if c.is_alphanumeric() || c == '-' || c == '_' {
            out.extend(c.to_lowercase());
        } else if c == ' ' {
            out.push('-');
        }
    }
    out
}

/// Produces unique slugs in document order (`x`, `x-1`, `x-2`, …), as GitHub does.
#[derive(Default)]
pub struct Slugger {
    seen: std::collections::HashMap<String, usize>,
}

impl Slugger {
    pub fn slug(&mut self, heading: &str) -> String {
        let base = slugify(heading);
        let n = self.seen.entry(base.clone()).or_insert(0);
        let slug = if *n == 0 {
            base.clone()
        } else {
            format!("{base}-{n}")
        };
        *n += 1;
        slug
    }
}

/// Probes an in-memory set of file paths. Directories are implied by file prefixes.
#[derive(Default)]
pub struct SetProbe {
    files: HashSet<String>,
    dirs: HashSet<String>,
}

impl SetProbe {
    pub fn new<I: IntoIterator<Item = String>>(files: I) -> Self {
        let mut probe = SetProbe::default();
        for f in files {
            let mut dir = f.as_str();
            while let Some((parent, _)) = dir.rsplit_once('/') {
                probe.dirs.insert(parent.to_string());
                dir = parent;
            }
            probe.files.insert(f);
        }
        probe
    }
}

impl FileProbe for SetProbe {
    fn exists(&self, repo_path: &str) -> bool {
        self.files.contains(repo_path) || self.dirs.contains(repo_path)
    }

    fn is_dir(&self, repo_path: &str) -> bool {
        self.dirs.contains(repo_path)
    }
}

/// Lookup tables the resolver needs from the workspace.
pub trait EntityIndex {
    fn has_id(&self, id: &str) -> bool;
    /// Entity id for a spec-relative path of an entity file.
    fn id_for_path(&self, spec_path: &str) -> Option<EntityId>;
}

pub struct ResolveCtx<'a> {
    pub index: &'a dyn EntityIndex,
    /// Spec root relative to the repository root, `/`-terminated, or "" if equal.
    pub spec_prefix: &'a str,
    pub probe: &'a dyn FileProbe,
}

/// Joins `rel` onto `base_dir`, collapsing `.` and `..`. Returns `None` if the result
/// would escape above the root.
pub fn normalize_path(base_dir: &str, rel: &str) -> Option<String> {
    let mut parts: Vec<&str> = base_dir.split('/').filter(|s| !s.is_empty()).collect();
    for seg in rel.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            s => parts.push(s),
        }
    }
    Some(parts.join("/"))
}

fn is_path_ref(raw: &str) -> bool {
    raw.starts_with("./")
        || raw.starts_with("../")
        || raw.starts_with('/')
        || raw.ends_with(".md")
        || raw.ends_with('/')
}

fn split_anchor(s: &str) -> (&str, Option<&str>) {
    match s.split_once('#') {
        Some((p, a)) => (p, Some(a)),
        None => (s, None),
    }
}

fn dir_of(spec_path: &str) -> &str {
    spec_path.rsplit_once('/').map(|(d, _)| d).unwrap_or("")
}

/// The outcome of resolving a relation ref.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RefResolution {
    pub target: Option<EntityId>,
    /// Outer-scope entities with the same name that the target shadows (S023).
    pub shadowed: Vec<EntityId>,
}

/// Resolves a relation ref declared in the entity file at `from_path` (04 §5.2).
///
/// - Path refs (`./x.md`, `../x/`, `/repo/path.md`, `x.md`) resolve like links.
/// - Refs containing `/` are absolute ids.
/// - Bare names resolve like OO name lookup: the declaring file's directory first,
///   then each enclosing directory, then the top level. `root` is the root entity.
pub fn resolve_ref(from_path: &str, raw: &str, ctx: &ResolveCtx<'_>) -> RefResolution {
    let raw = raw.trim();
    let (raw, _) = split_anchor(raw);
    if raw.is_empty() {
        return RefResolution::default();
    }
    if is_path_ref(raw) {
        let target = match resolve_repo_path(from_path, raw, ctx.spec_prefix) {
            Some(RepoPath::InSpec(spec_path)) => entity_for_spec_path(&spec_path, ctx),
            _ => None,
        };
        return RefResolution {
            target,
            shadowed: Vec::new(),
        };
    }
    if raw.contains('/') || raw == ROOT_ID {
        let target = ctx.index.has_id(raw).then(|| EntityId::new(raw));
        return RefResolution {
            target,
            shadowed: Vec::new(),
        };
    }
    let dir = dir_of(from_path);
    let segs: Vec<&str> = dir.split('/').filter(|s| !s.is_empty()).collect();
    let mut found: Vec<EntityId> = Vec::new();
    for i in (0..=segs.len()).rev() {
        let candidate = if i == 0 {
            raw.to_string()
        } else {
            format!("{}/{}", segs[..i].join("/"), raw)
        };
        if ctx.index.has_id(&candidate) {
            found.push(EntityId::new(candidate));
        }
    }
    let mut it = found.into_iter();
    RefResolution {
        target: it.next(),
        shadowed: it.collect(),
    }
}

enum RepoPath {
    InSpec(String),
    Outside(String),
}

/// Resolves a relative or `/`-rooted path written in `from_path` to a repo path.
fn resolve_repo_path(from_path: &str, rel: &str, spec_prefix: &str) -> Option<RepoPath> {
    let (base, rel) = match rel.strip_prefix('/') {
        Some(r) => (String::new(), r),
        None => (format!("{spec_prefix}{}", dir_of(from_path)), rel),
    };
    let repo_path = normalize_path(&base, rel)?;
    let prefix = spec_prefix.trim_end_matches('/');
    if prefix.is_empty() {
        return Some(RepoPath::InSpec(repo_path));
    }
    if repo_path == prefix {
        return Some(RepoPath::InSpec(String::new()));
    }
    match repo_path.strip_prefix(spec_prefix) {
        Some(inner) => Some(RepoPath::InSpec(inner.to_string())),
        None => Some(RepoPath::Outside(repo_path)),
    }
}

fn entity_for_spec_path(spec_path: &str, ctx: &ResolveCtx<'_>) -> Option<EntityId> {
    if spec_path.ends_with(".md") {
        return ctx.index.id_for_path(spec_path);
    }
    folder_entity(spec_path, ctx)
}

fn folder_entity(spec_dir: &str, ctx: &ResolveCtx<'_>) -> Option<EntityId> {
    let base = spec_dir.trim_end_matches('/');
    ["README.md", "index.md"].iter().find_map(|f| {
        let p = if base.is_empty() {
            f.to_string()
        } else {
            format!("{base}/{f}")
        };
        ctx.index.id_for_path(&p)
    })
}

/// True if `dest` starts with a URL scheme (`https:`, `mailto:`, …).
pub fn has_scheme(dest: &str) -> bool {
    let Some((scheme, _)) = dest.split_once(':') else {
        return false;
    };
    let mut chars = scheme.chars();
    // A single letter followed by ':' is a Windows drive, not a scheme.
    scheme.len() > 1
        && chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

/// Decodes `%XX` escapes. Invalid escapes are left as-is.
pub fn percent_decode(s: &str) -> String {
    if !s.contains('%') {
        return s.to_string();
    }
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(h), Some(l)) = (hex(bytes[i + 1]), hex(bytes[i + 2]))
        {
            out.push(h << 4 | l);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}

fn hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Classifies and resolves a body link destination written in `from_path`.
pub fn resolve_link(from_path: &str, dest: &str, ctx: &ResolveCtx<'_>) -> LinkTarget {
    let dest = dest.trim();
    if has_scheme(dest) {
        return LinkTarget::External {
            url: dest.to_string(),
        };
    }
    if let Some(anchor) = dest.strip_prefix('#') {
        return LinkTarget::Anchor {
            anchor: anchor.to_string(),
        };
    }
    if dest.is_empty() {
        return LinkTarget::Anchor {
            anchor: String::new(),
        };
    }
    let (path, anchor) = split_anchor(dest);
    let path = path.split('?').next().unwrap_or(path);
    let path = percent_decode(path);
    let anchor = anchor.filter(|a| !a.is_empty()).map(str::to_string);
    let Some(resolved) = resolve_repo_path(from_path, &path, ctx.spec_prefix) else {
        return LinkTarget::EscapesRepo;
    };
    match resolved {
        RepoPath::Outside(repo_path) => {
            let exists = ctx.probe.exists(&repo_path);
            LinkTarget::File { repo_path, exists }
        }
        RepoPath::InSpec(spec_path) => {
            let repo_path = format!("{}{}", ctx.spec_prefix, spec_path);
            if spec_path.ends_with(".md") {
                if let Some(id) = ctx.index.id_for_path(&spec_path) {
                    return LinkTarget::Entity { id, anchor };
                }
                if ctx.probe.exists(&repo_path) {
                    // An excluded Markdown file (`_agent.md`, ignored paths): a plain file.
                    return LinkTarget::File {
                        repo_path,
                        exists: true,
                    };
                }
                return LinkTarget::BrokenEntity { spec_path };
            }
            let is_dir =
                spec_path.is_empty() || path.ends_with('/') || ctx.probe.is_dir(&repo_path);
            if is_dir && let Some(id) = folder_entity(&spec_path, ctx) {
                return LinkTarget::Entity { id, anchor };
            }
            let exists = ctx.probe.exists(&repo_path);
            LinkTarget::File { repo_path, exists }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    struct Idx(HashMap<String, String>); // path -> id

    impl EntityIndex for Idx {
        fn has_id(&self, id: &str) -> bool {
            self.0.values().any(|v| v == id)
        }
        fn id_for_path(&self, p: &str) -> Option<EntityId> {
            self.0.get(p).map(|s| EntityId::new(s.clone()))
        }
    }

    fn idx() -> Idx {
        Idx([
            ("README.md", "root"),
            ("billing/README.md", "billing"),
            ("billing/invoice.md", "billing/invoice"),
            ("billing/tax-calculator.md", "billing/tax-calculator"),
            ("tax-calculator.md", "tax-calculator"),
            ("core/entity.md", "core/entity"),
        ]
        .into_iter()
        .map(|(p, i)| (p.to_string(), i.to_string()))
        .collect())
    }

    fn with_ctx<R>(f: impl FnOnce(&ResolveCtx<'_>) -> R) -> R {
        let index = idx();
        let probe = SetProbe::new(
            [
                "src/billing/invoice.rs",
                "scripture/billing/diagram.png",
                "scripture/_agent.md",
            ]
            .map(String::from),
        );
        let ctx = ResolveCtx {
            index: &index,
            spec_prefix: "scripture/",
            probe: &probe,
        };
        f(&ctx)
    }

    #[test]
    fn normalizes_paths() {
        assert_eq!(normalize_path("a/b", "../c").as_deref(), Some("a/c"));
        assert_eq!(normalize_path("a", "./b/./c").as_deref(), Some("a/b/c"));
        assert_eq!(normalize_path("", "..").as_deref(), None);
    }

    #[test]
    fn id_refs_use_lexical_lookup() {
        with_ctx(|ctx| {
            let r = resolve_ref("billing/invoice.md", "tax-calculator", ctx);
            assert_eq!(r.target.unwrap().as_str(), "billing/tax-calculator");
            assert_eq!(r.shadowed, vec![EntityId::new("tax-calculator")]);
            let r = resolve_ref("core/entity.md", "tax-calculator", ctx);
            assert_eq!(r.target.unwrap().as_str(), "tax-calculator");
            assert!(r.shadowed.is_empty());
            let r = resolve_ref("billing/invoice.md", "core/entity", ctx);
            assert_eq!(r.target.unwrap().as_str(), "core/entity");
            let r = resolve_ref("billing/invoice.md", "root", ctx);
            assert_eq!(r.target.unwrap().as_str(), "root");
            assert!(
                resolve_ref("billing/invoice.md", "nope", ctx)
                    .target
                    .is_none()
            );
        });
    }

    #[test]
    fn path_refs_resolve_relative_to_file() {
        with_ctx(|ctx| {
            let r = resolve_ref("billing/invoice.md", "../core/entity.md", ctx);
            assert_eq!(r.target.unwrap().as_str(), "core/entity");
            let r = resolve_ref("billing/invoice.md", "./README.md#x", ctx);
            assert_eq!(r.target.unwrap().as_str(), "billing");
            let r = resolve_ref("billing/invoice.md", "../", ctx);
            assert_eq!(r.target.unwrap().as_str(), "root");
            // Multi-segment refs are absolute: no lexical lookup.
            let r = resolve_ref("billing/invoice.md", "billing/invoice", ctx);
            assert_eq!(r.target.unwrap().as_str(), "billing/invoice");
        });
    }

    #[test]
    fn classifies_links() {
        with_ctx(|ctx| {
            let t = resolve_link("billing/invoice.md", "./tax-calculator.md#api", ctx);
            assert_eq!(
                t,
                LinkTarget::Entity {
                    id: "billing/tax-calculator".into(),
                    anchor: Some("api".into())
                }
            );
            let t = resolve_link("billing/invoice.md", "../../src/billing/invoice.rs", ctx);
            assert_eq!(
                t,
                LinkTarget::File {
                    repo_path: "src/billing/invoice.rs".into(),
                    exists: true
                }
            );
            let t = resolve_link("billing/invoice.md", "/src/missing.rs", ctx);
            assert_eq!(
                t,
                LinkTarget::File {
                    repo_path: "src/missing.rs".into(),
                    exists: false
                }
            );
            let t = resolve_link("billing/invoice.md", "https://x.dev", ctx);
            assert!(matches!(t, LinkTarget::External { .. }));
            let t = resolve_link("billing/invoice.md", "#methods", ctx);
            assert_eq!(
                t,
                LinkTarget::Anchor {
                    anchor: "methods".into()
                }
            );
            let t = resolve_link("billing/invoice.md", "./nope.md", ctx);
            assert_eq!(
                t,
                LinkTarget::BrokenEntity {
                    spec_path: "billing/nope.md".into()
                }
            );
            let t = resolve_link("billing/invoice.md", "../../../../etc/passwd", ctx);
            assert_eq!(t, LinkTarget::EscapesRepo);
            let t = resolve_link("billing/invoice.md", "./", ctx);
            assert_eq!(
                t,
                LinkTarget::Entity {
                    id: "billing".into(),
                    anchor: None
                }
            );
            let t = resolve_link("billing/invoice.md", "../_agent.md", ctx);
            assert!(matches!(t, LinkTarget::File { exists: true, .. }));
            let t = resolve_link("billing/invoice.md", "./diagram.png", ctx);
            assert!(matches!(t, LinkTarget::File { exists: true, .. }));
        });
    }

    #[test]
    fn slugs_match_github() {
        assert_eq!(slugify("Methods: `finalize()`!"), "methods-finalize");
        assert_eq!(slugify("Acceptance criteria"), "acceptance-criteria");
        assert_eq!(slugify("snake_case & co"), "snake_case--co");
        assert_eq!(slugify("Ünïcode Wörds"), "ünïcode-wörds");
        let mut s = Slugger::default();
        assert_eq!(s.slug("Notes"), "notes");
        assert_eq!(s.slug("Notes"), "notes-1");
        assert_eq!(s.slug("Notes"), "notes-2");
    }

    #[test]
    fn exact_probe_is_case_sensitive() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::write(dir.path().join("src/Invoice.rs"), "").unwrap();
        let p = ExactFsProbe::new(dir.path().to_path_buf());
        assert!(p.exists("src/Invoice.rs"));
        assert!(!p.exists("src/invoice.rs"));
        assert!(p.is_dir("src"));
        assert!(!p.exists("nope/x"));
    }

    #[test]
    fn percent_decoding() {
        assert_eq!(percent_decode("a%20b.md"), "a b.md");
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("%zz"), "%zz");
    }

    #[test]
    fn scheme_detection() {
        assert!(has_scheme("https://x"));
        assert!(has_scheme("mailto:a@b"));
        assert!(!has_scheme("C:/x"));
        assert!(!has_scheme("./a:b.md"));
        assert!(!has_scheme("a.md"));
    }
}
