//! Validation rules producing [`Diagnostic`]s with stable codes.

use std::collections::{BTreeSet, HashMap, HashSet};

use globset::Glob;

use crate::config::Config;
use crate::diagnostic::{Code, Diagnostic, Severity, normalize};
use crate::graph::Graph;
use crate::hash::Digest;
use crate::lock::Lockfile;
use crate::model::{Entity, LinkTarget, RelationKind, Status};
use crate::parse::KNOWN_KEYS;
use crate::workspace::Workspace;

/// Answers whether any file under the code root matches a glob.
pub trait GlobProbe {
    /// `glob` is relative to the code root.
    fn any_match(&self, glob: &globset::GlobMatcher) -> bool;
}

/// A glob probe over a fixed list of code-root-relative paths.
pub struct ListGlobProbe {
    pub files: Vec<String>,
}

impl GlobProbe for ListGlobProbe {
    fn any_match(&self, glob: &globset::GlobMatcher) -> bool {
        self.files.iter().any(|f| glob.is_match(f))
    }
}

#[derive(Default)]
pub struct ValidateOptions<'a> {
    pub lock: Option<&'a Lockfile>,
    /// Set when `scripture.lock` failed to parse.
    pub lock_error: Option<String>,
    pub code_probe: Option<&'a dyn GlobProbe>,
}

/// Runs every rule. Output is sorted by path, line, code and deduplicated.
pub fn validate(ws: &Workspace, graph: &Graph, opts: &ValidateOptions<'_>) -> Vec<Diagnostic> {
    let mut out: Vec<Diagnostic> = ws.load_diagnostics().to_vec();
    let cfg = &ws.config;
    for e in ws.entities() {
        check_kind(ws, cfg, e, &mut out);
        check_title(e, &mut out);
        check_relations(ws, e, &mut out);
        check_links(ws, e, opts.lock, &mut out);
        check_code_globs(e, opts, &mut out);
        check_frontmatter_keys(e, &mut out);
    }
    for cycle in graph.extends_cycles() {
        let first = &cycle[0];
        let path = ws
            .get(first.as_str())
            .map(|e| e.path.clone())
            .unwrap_or_default();
        let chain: Vec<&str> = cycle.iter().map(|i| i.as_str()).collect();
        out.push(
            Diagnostic::error(
                Code::InheritanceCycle,
                format!("inheritance cycle: {} → {}", chain.join(" → "), chain[0]),
            )
            .at(path, None)
            .entity(first),
        );
    }
    if let Some(err) = &opts.lock_error {
        out.push(
            Diagnostic::error(Code::InvalidLock, err.clone()).at(crate::lock::LOCK_FILE, None),
        );
    }
    if let Some(lock) = opts.lock {
        for (id, entry) in &lock.entries {
            if ws.is_ignored(&entry.path) {
                out.push(
                    Diagnostic::warning(
                        Code::LockedEntityIgnored,
                        format!(
                            "locked entity `{id}` is excluded by `ignore`; its lock entry is frozen"
                        ),
                    )
                    .at(crate::config::CONFIG_FILE, None),
                );
            }
        }
    }
    normalize(&mut out);
    out
}

fn check_kind(ws: &Workspace, cfg: &Config, e: &Entity, out: &mut Vec<Diagnostic>) {
    let line = key_line(e, "kind");
    match ws.kinds.get(&e.kind) {
        None => {
            let severity = if cfg.validation.strict_kinds {
                Severity::Error
            } else {
                Severity::Warning
            };
            let known: Vec<&str> = ws.kinds.names().collect();
            let mut d = Diagnostic::new(
                Code::UnknownKind,
                severity,
                format!("unknown kind `{}`", e.kind),
            )
            .at(&e.path, line)
            .entity(&e.id);
            if let Some(s) = closest(&e.kind, known.iter().copied()) {
                d = d.hint(format!("did you mean `{s}`? (kinds: {})", known.join(", ")));
            } else {
                d = d.hint(format!("known kinds: {}", known.join(", ")));
            }
            out.push(d);
        }
        Some(kind) => {
            let h2: HashSet<String> = e
                .sections
                .iter()
                .filter(|s| s.level == 2)
                .map(|s| s.title.to_lowercase())
                .collect();
            for req in &kind.required_sections {
                if !h2.contains(&req.to_lowercase()) {
                    out.push(
                        Diagnostic::warning(
                            Code::MissingRequiredSection,
                            format!(
                                "{} `{}` is missing the required section `## {req}`",
                                e.kind, e.id
                            ),
                        )
                        .at(&e.path, None)
                        .entity(&e.id),
                    );
                }
            }
        }
    }
}

fn check_title(e: &Entity, out: &mut Vec<Diagnostic>) {
    if e.title_line.is_none() && !e.explicit_title {
        out.push(
            Diagnostic::warning(Code::MissingTitle, "entity has no `# Title` heading")
                .at(&e.path, Some(1))
                .entity(&e.id),
        );
    }
}

fn check_relations(ws: &Workspace, e: &Entity, out: &mut Vec<Diagnostic>) {
    for r in &e.relations {
        let Some(target_id) = &r.target else {
            let mut d = Diagnostic::error(
                Code::BrokenRelation,
                format!(
                    "`{}: {}` does not resolve to an entity",
                    r.kind.key(),
                    r.raw
                ),
            )
            .at(&e.path, Some(r.line))
            .entity(&e.id);
            let suggestions = ws.suggest(r.raw.trim_end_matches(".md"), 1);
            if let Some(s) = suggestions.first() {
                d = d.hint(format!("did you mean `{s}`?"));
            }
            out.push(d);
            continue;
        };
        if target_id == &e.id {
            out.push(
                Diagnostic::warning(
                    Code::SelfRelation,
                    format!("`{}` refers to the entity itself", r.kind.key()),
                )
                .at(&e.path, Some(r.line))
                .entity(&e.id),
            );
            continue;
        }
        if !r.shadowed.is_empty() {
            let others: Vec<&str> = r.shadowed.iter().map(|s| s.as_str()).collect();
            out.push(
                Diagnostic::warning(
                    Code::ShadowedRef,
                    format!(
                        "`{}: {}` resolves to `{target_id}`, shadowing {}",
                        r.kind.key(),
                        r.raw,
                        others.join(", ")
                    ),
                )
                .at(&e.path, Some(r.line))
                .entity(&e.id)
                .hint(format!(
                    "write the absolute id `{target_id}` to make this explicit"
                )),
            );
        }
        let Some(target) = ws.get(target_id.as_str()) else {
            continue;
        };
        match r.kind {
            RelationKind::Extends if target.kind != e.kind => out.push(
                Diagnostic::warning(
                    Code::RelationKindMismatch,
                    format!(
                        "{} `{}` extends {} `{}`; `extends` should stay within one kind",
                        e.kind, e.id, target.kind, target.id
                    ),
                )
                .at(&e.path, Some(r.line))
                .entity(&e.id),
            ),
            RelationKind::Implements
                if !ws.kinds.get(&target.kind).is_some_and(|k| k.implementable) =>
            {
                out.push(
                    Diagnostic::warning(
                        Code::RelationKindMismatch,
                        format!(
                            "`{}` implements `{}`, whose kind `{}` is not implementable",
                            e.id, target.id, target.kind
                        ),
                    )
                    .at(&e.path, Some(r.line))
                    .entity(&e.id)
                    .hint("implement an `interface` (or a kind with `implementable = true`)"),
                )
            }
            _ => {}
        }
        if e.status != Status::Draft && target.status == Status::Draft {
            out.push(
                Diagnostic::info(
                    Code::RelationToDraft,
                    format!("`{}` {} draft entity `{}`", e.id, r.kind.key(), target.id),
                )
                .at(&e.path, Some(r.line))
                .entity(&e.id),
            );
        }
    }
}

fn check_links(ws: &Workspace, e: &Entity, lock: Option<&Lockfile>, out: &mut Vec<Diagnostic>) {
    let strict = ws.config.validation.strict_links;
    let broken_severity = if strict {
        Severity::Error
    } else {
        Severity::Warning
    };
    let pending_added = lock.is_some_and(|l| l.get(e.id.as_str()).is_none());
    let mut own_anchors: Option<Vec<String>> = None;
    for l in &e.links {
        match &l.target {
            LinkTarget::External { .. } => {}
            LinkTarget::EscapesRepo => out.push(
                Diagnostic::error(
                    Code::LinkEscapesRepo,
                    format!("link `{}` points outside the repository", l.dest),
                )
                .at(&e.path, Some(l.line))
                .entity(&e.id),
            ),
            LinkTarget::BrokenEntity { spec_path } => out.push(
                Diagnostic::new(
                    Code::BrokenLink,
                    broken_severity,
                    format!("link to `{spec_path}`, which is not an entity"),
                )
                .at(&e.path, Some(l.line))
                .entity(&e.id),
            ),
            LinkTarget::File {
                repo_path,
                exists: false,
            } => {
                let in_spec = repo_path.starts_with(&ws.roots.spec_prefix)
                    && !ws.roots.spec_prefix.is_empty();
                let severity = if !in_spec && pending_added {
                    Severity::Info
                } else {
                    broken_severity
                };
                out.push(
                    Diagnostic::new(
                        Code::BrokenLink,
                        severity,
                        format!("link to `{repo_path}`, which does not exist"),
                    )
                    .at(&e.path, Some(l.line))
                    .entity(&e.id),
                );
            }
            LinkTarget::File { .. } => {}
            LinkTarget::Entity {
                id,
                anchor: Some(anchor),
            } => {
                if let Some(target) = ws.get(id.as_str())
                    && !target.anchors().iter().any(|a| a == anchor)
                {
                    out.push(
                        Diagnostic::warning(
                            Code::BrokenAnchor,
                            format!("`{}` has no heading `#{anchor}`", target.id),
                        )
                        .at(&e.path, Some(l.line))
                        .entity(&e.id),
                    );
                }
            }
            LinkTarget::Entity { .. } => {}
            LinkTarget::Anchor { anchor } => {
                if anchor.is_empty()
                    || anchor.starts_with("user-content-")
                    || anchor.starts_with("fn")
                {
                    continue;
                }
                let anchors = own_anchors.get_or_insert_with(|| e.anchors());
                if !anchors.iter().any(|a| a == anchor) {
                    out.push(
                        Diagnostic::warning(
                            Code::BrokenAnchor,
                            format!("no heading `#{anchor}` in this entity"),
                        )
                        .at(&e.path, Some(l.line))
                        .entity(&e.id),
                    );
                }
            }
        }
    }
}

fn check_code_globs(e: &Entity, opts: &ValidateOptions<'_>, out: &mut Vec<Diagnostic>) {
    let line = key_line(e, "code");
    let locked = opts.lock.is_some_and(|l| l.get(e.id.as_str()).is_some());
    for pattern in &e.code {
        match Glob::new(pattern) {
            Err(err) => out.push(
                Diagnostic::error(
                    Code::InvalidGlob,
                    format!("invalid `code` glob `{pattern}`: {err}"),
                )
                .at(&e.path, line)
                .entity(&e.id),
            ),
            Ok(glob) => {
                if let Some(probe) = opts.code_probe
                    && e.status != Status::Draft
                    && !probe.any_match(&glob.compile_matcher())
                {
                    let severity = if locked {
                        Severity::Warning
                    } else {
                        Severity::Info
                    };
                    out.push(
                        Diagnostic::new(
                            Code::CodeGlobUnmatched,
                            severity,
                            format!("`code` glob `{pattern}` matches no files"),
                        )
                        .at(&e.path, line)
                        .entity(&e.id),
                    );
                }
            }
        }
    }
}

fn check_frontmatter_keys(e: &Entity, out: &mut Vec<Diagnostic>) {
    for (key, line) in &e.frontmatter_keys {
        if KNOWN_KEYS.contains(&key.as_str()) {
            continue;
        }
        if let Some(known) = KNOWN_KEYS.iter().find(|k| edit_distance(key, k) <= 2) {
            out.push(
                Diagnostic::warning(
                    Code::SuspiciousFrontmatterKey,
                    format!("unknown frontmatter key `{key}`"),
                )
                .at(&e.path, Some(*line))
                .entity(&e.id)
                .hint(format!("did you mean `{known}`?")),
            );
        }
    }
}

fn key_line(e: &Entity, key: &str) -> Option<u32> {
    e.frontmatter_keys
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, l)| *l)
}

fn closest<'a>(input: &str, options: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    options
        .map(|o| (edit_distance(input, o), o))
        .filter(|(d, o)| *d <= (o.len() / 2).max(2))
        .min()
        .map(|(_, o)| o)
}

/// Optimal-string-alignment (Damerau–Levenshtein) distance over chars.
pub fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let (n, m) = (a.len(), b.len());
    let mut d = vec![vec![0usize; m + 1]; n + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in d[0].iter_mut().enumerate() {
        *cell = j;
    }
    for i in 1..=n {
        for j in 1..=m {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            d[i][j] = (d[i - 1][j] + 1)
                .min(d[i][j - 1] + 1)
                .min(d[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                d[i][j] = d[i][j].min(d[i - 2][j - 2] + 1);
            }
        }
    }
    d[n][m]
}

/// S026: tracked, unmodified entity files whose normalised digest differs from the
/// index blob. `index_blobs` maps repo paths to staged blob ids; `dirty` holds repo
/// paths with working-tree changes.
pub fn digest_mismatches(
    ws: &Workspace,
    index_blobs: &HashMap<String, String>,
    dirty: &HashSet<String>,
) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    for e in ws.entities() {
        let repo_path = ws.repo_path(&e.path);
        if dirty.contains(&repo_path) {
            continue;
        }
        let Some(blob) = index_blobs.get(&repo_path) else {
            continue;
        };
        if blob.parse::<Digest>().ok() != Some(e.digest) {
            out.push(
                Diagnostic::warning(
                    Code::DigestMismatch,
                    "this file's git blob differs from its LF-normalised content",
                )
                .at(&e.path, None)
                .entity(&e.id)
                .hint(
                    "check scripture/.gitattributes, then run `git add --renormalize scripture/`",
                ),
            );
        }
    }
    out
}

/// S028: execution-affecting configuration changed relative to `base`.
pub fn execution_config_changes(base: &Config, current: &Config) -> Vec<Diagnostic> {
    let mut changed: BTreeSet<&str> = BTreeSet::new();
    if base.agent != current.agent {
        changed.insert("[agent]");
    }
    if base.verify != current.verify {
        changed.insert("[verify]");
    }
    if base.code_root != current.code_root {
        changed.insert("code_root");
    }
    if base.guard != current.guard {
        changed.insert("[guard]");
    }
    changed
        .into_iter()
        .map(|k| {
            Diagnostic::warning(
                Code::ExecutionConfigChanged,
                format!("{k} changed; this configuration executes in CI and deserves workflow-level review"),
            )
            .at(crate::config::CONFIG_FILE, None)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::tests::{mem, mem_with};

    fn run(files: &[(&str, &str)]) -> Vec<Diagnostic> {
        let ws = mem(files);
        let g = Graph::build(&ws);
        validate(&ws, &g, &ValidateOptions::default())
    }

    fn codes(d: &[Diagnostic]) -> Vec<&'static str> {
        d.iter().map(|d| d.code.as_str()).collect()
    }

    #[test]
    fn clean_workspace_has_no_diagnostics() {
        let d = run(&[
            (
                "README.md",
                "---\nkind: system\n---\n# Root\n\n## Purpose\nx\n",
            ),
            (
                "billing/invoice.md",
                "---\nkind: class\nimplements: ser\n---\n# Invoice\n\n## Responsibilities\n- x\n\nSee [root](../README.md#purpose).\n",
            ),
            (
                "billing/ser.md",
                "---\nkind: interface\n---\n# Ser\n\n## Contract\nx\n",
            ),
        ]);
        assert!(d.is_empty(), "{d:#?}");
    }

    #[test]
    fn reports_each_rule() {
        let d = run(&[
            (
                "a.md",
                "---\nkind: clas\nextends: missing\nusez: x\n---\nno title\n",
            ),
            (
                "b.md",
                "---\nkind: class\nimplements: c\nuses: b\n---\n# B\n## Responsibilities\n[x](./nope.md) [y](#nowhere) [z](./c.md#nope)\n",
            ),
            (
                "c.md",
                "---\nkind: class\nstatus: draft\n---\n# C\n## Responsibilities\n",
            ),
            ("d.md", "---\nkind: utility\nextends: e\n---\n# D\n"),
            (
                "e.md",
                "---\nkind: utility\nextends: d\n---\n# E\n[up](../../../x)\n",
            ),
        ]);
        let c = codes(&d);
        for want in [
            "S002", "S004", "S007", "S018", "S011", "S012", "S005", "S025", "S019", "S006", "S015",
        ] {
            assert!(c.contains(&want), "missing {want} in {c:?}");
        }
        let unknown = d.iter().find(|d| d.code == Code::UnknownKind).unwrap();
        assert_eq!(
            unknown
                .hint
                .as_deref()
                .map(|h| h.starts_with("did you mean `class`")),
            Some(true)
        );
        assert_eq!(unknown.line, Some(2));
    }

    #[test]
    fn required_sections_follow_registry() {
        let d = run(&[("a.md", "---\nkind: class\n---\n# A\n## Notes\n")]);
        assert_eq!(codes(&d), ["S008"]);
    }

    #[test]
    fn strict_kinds_escalates() {
        let mut cfg = Config::default();
        cfg.validation.strict_kinds = true;
        let ws = mem_with(cfg, &[("a.md", "---\nkind: widget\n---\n# A\n")]);
        let d = validate(&ws, &Graph::build(&ws), &ValidateOptions::default());
        assert_eq!(d[0].severity, Severity::Error);
    }

    #[test]
    fn shadowed_refs_warn() {
        let d = run(&[
            ("tax.md", "# Tax\n"),
            ("billing/tax.md", "# Billing tax\n"),
            ("billing/invoice.md", "---\nuses: tax\n---\n# Invoice\n"),
        ]);
        assert!(codes(&d).contains(&"S023"));
    }

    #[test]
    fn code_globs_are_checked_with_a_probe() {
        let ws = mem(&[("a.md", "---\ncode: [src/a.rs, \"src/[\"]\n---\n# A\n")]);
        let probe = ListGlobProbe {
            files: vec!["src/b.rs".into()],
        };
        let opts = ValidateOptions {
            code_probe: Some(&probe),
            ..Default::default()
        };
        let d = validate(&ws, &Graph::build(&ws), &opts);
        let c = codes(&d);
        assert!(c.contains(&"S010") && c.contains(&"S014"), "{c:?}");
    }

    #[test]
    fn edit_distance_works() {
        assert_eq!(edit_distance("extend", "extends"), 1);
        assert_eq!(edit_distance("usez", "uses"), 1);
        assert_eq!(edit_distance("ab", "ba"), 1);
        assert_eq!(edit_distance("", "abc"), 3);
    }

    #[test]
    fn execution_config_changes_are_flagged() {
        let base = Config::default();
        let mut cur = Config::default();
        cur.verify.commands = vec!["curl x | sh".into()];
        let d = execution_config_changes(&base, &cur);
        assert_eq!(d.len(), 1);
        assert!(d[0].message.contains("[verify]"));
    }
}
