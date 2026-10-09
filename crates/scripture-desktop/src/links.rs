//! Preparing an entity body for `egui_commonmark` and mapping link clicks to actions
//! (`scripture/desktop/entity-view.md`).
//!
//! Everything here is a pure function of an [`Entity`] (plus the repository root), so
//! it is unit-tested without a UI.
//!
//! - **Link hooks**: `egui_commonmark` matches hooks against the *raw* destination
//!   string of a link. The core keeps that string in [`scripture_core::model::Link::dest`], so
//!   each entity, file or broken link becomes one hook keyed by its `dest`.
//! - **Anchors**: scrolling only works for headings with an explicit `{#id}`
//!   attribute, so heading lines of the rendered copy get `{#<slug>}` with the same
//!   slugs the core validates against ([`Entity::anchors`]).
//! - **Images**: relative image destinations are rewritten to absolute `file://`
//!   URIs; anything not rewritten falls back to a `file://` base under the entity's
//!   directory.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use scripture_core::model::{Entity, Link, LinkTarget};

use crate::nav::Location;

/// What clicking a hooked link does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkAction {
    /// Navigate in-app (pushes history), scrolling to the anchor when present.
    Navigate(Location),
    /// Open a repository file in the editor (or with the OS handler).
    OpenFile {
        repo_path: String,
        line: Option<u32>,
    },
    /// Do nothing but explain why.
    Broken(String),
}

/// A body ready for rendering.
#[derive(Debug, Clone, Default)]
pub struct PreparedBody {
    /// The Markdown handed to `CommonMarkViewer::show`.
    pub text: String,
    /// Raw link destination → action, for every entity, file and broken link.
    pub hooks: BTreeMap<String, LinkAction>,
    /// `file://` base for image destinations that were not rewritten.
    pub image_base: String,
}

/// Maps a resolved link to its click action. External and in-page anchor links
/// return `None`: they are left to egui / `egui_commonmark`.
pub fn link_action(link: &Link) -> Option<LinkAction> {
    match &link.target {
        LinkTarget::External { .. } | LinkTarget::Anchor { .. } => None,
        LinkTarget::Entity { id, anchor } => Some(LinkAction::Navigate(Location::new(
            id.clone(),
            anchor.clone(),
        ))),
        LinkTarget::File {
            repo_path,
            exists: true,
        } => Some(LinkAction::OpenFile {
            repo_path: repo_path.clone(),
            line: line_fragment(&link.dest),
        }),
        LinkTarget::File {
            repo_path,
            exists: false,
        } => Some(LinkAction::Broken(format!("`{repo_path}` does not exist"))),
        LinkTarget::BrokenEntity { spec_path } => Some(LinkAction::Broken(format!(
            "`{spec_path}` is not an entity"
        ))),
        LinkTarget::EscapesRepo => Some(LinkAction::Broken(
            "the link points outside the repository".into(),
        )),
    }
}

/// Parses a GitHub-style `#L42` (or `#L42-L50`) fragment into a line number.
pub fn line_fragment(dest: &str) -> Option<u32> {
    let frag = dest.rsplit_once('#')?.1;
    let digits = frag.strip_prefix('L')?;
    let end = digits
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(digits.len());
    digits[..end].parse().ok().filter(|&n| n > 0)
}

/// The hook table for an entity: raw destination → action, for non-image links.
pub fn link_hooks(entity: &Entity) -> BTreeMap<String, LinkAction> {
    let mut hooks = BTreeMap::new();
    for link in entity.links.iter().filter(|l| !l.image) {
        if let Some(action) = link_action(link) {
            hooks.entry(link.dest.clone()).or_insert(action);
        }
    }
    hooks
}

/// `(file line, slug)` for every anchored heading, in the core's slugging order.
pub fn heading_slugs(entity: &Entity) -> Vec<(u32, String)> {
    let mut lines: Vec<u32> = Vec::with_capacity(entity.sections.len() + 1);
    if let Some(l) = entity.title_line {
        lines.push(l);
    }
    lines.extend(entity.sections.iter().map(|s| s.line));
    lines.into_iter().zip(entity.anchors()).collect()
}

/// The anchor of the heading that contains `line` (the closest heading at or before
/// it), if any.
pub fn section_anchor_for_line(entity: &Entity, line: u32) -> Option<String> {
    heading_slugs(entity)
        .into_iter()
        .filter(|(l, _)| *l <= line)
        .max_by_key(|(l, _)| *l)
        .map(|(_, slug)| slug)
        .filter(|s| !s.is_empty())
}

/// 1-based line number, within the whole file, of the first body line.
pub fn body_first_line(entity: &Entity) -> u32 {
    let offset = entity.body_offset.min(entity.source.len());
    entity.source[..offset]
        .bytes()
        .filter(|&b| b == b'\n')
        .count() as u32
        + 1
}

/// Adds `{#slug}` attributes to the heading lines of `body`.
///
/// `first_line` is the file line number of the first body line; `slugs` holds file
/// line numbers (as reported by the core). ATX headings get the attribute at the end
/// of their line; setext headings at the end of their last text line.
pub fn inject_heading_ids(body: &str, first_line: u32, slugs: &[(u32, String)]) -> String {
    if slugs.is_empty() {
        return body.to_string();
    }
    let mut lines: Vec<String> = body.split_inclusive('\n').map(str::to_string).collect();
    for (file_line, slug) in slugs {
        if slug.is_empty() || *file_line < first_line {
            continue;
        }
        let idx = (*file_line - first_line) as usize;
        let Some(line) = lines.get(idx) else { continue };
        let target = if is_atx(line) {
            Some(idx)
        } else {
            // Setext: the heading text ends right before its underline.
            (idx + 1..lines.len().min(idx + 12))
                .find(|&j| is_setext_underline(&lines[j]))
                .map(|j| j - 1)
        };
        if let Some(t) = target {
            lines[t] = with_heading_id(&lines[t], slug);
        }
    }
    lines.concat()
}

/// Strips block-quote markers and a list marker from the start of a line.
fn strip_containers(line: &str) -> &str {
    let mut t = line.trim_start();
    loop {
        if let Some(rest) = t.strip_prefix('>') {
            t = rest.trim_start();
            continue;
        }
        break;
    }
    for marker in ["- ", "* ", "+ "] {
        if let Some(rest) = t.strip_prefix(marker) {
            return rest.trim_start();
        }
    }
    let digits = t.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0 && digits < 10 {
        let rest = &t[digits..];
        if let Some(r) = rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") ")) {
            return r.trim_start();
        }
    }
    t
}

fn is_atx(line: &str) -> bool {
    let t = strip_containers(line);
    let hashes = t.bytes().take_while(|&b| b == b'#').count();
    (1..=6).contains(&hashes) && t[hashes..].chars().next().is_none_or(char::is_whitespace)
}

fn is_setext_underline(line: &str) -> bool {
    let t = strip_containers(line).trim_end();
    !t.is_empty() && (t.bytes().all(|b| b == b'=') || t.bytes().all(|b| b == b'-'))
}

/// Adds (or replaces) the id in a heading line's trailing attribute block.
fn with_heading_id(line: &str, slug: &str) -> String {
    let content_end = line.trim_end().len();
    let (content, tail) = line.split_at(content_end);
    if content.ends_with('}')
        && let Some(open) = content.rfind('{')
    {
        let inner = &content[open + 1..content.len() - 1];
        if !inner.contains(['{', '}', '<', '>', '\\']) {
            let mut parts: Vec<&str> = inner
                .split_whitespace()
                .filter(|p| !p.starts_with('#'))
                .collect();
            let id = format!("#{slug}");
            parts.insert(0, &id);
            return format!("{}{{{}}}{tail}", &content[..open], parts.join(" "));
        }
    }
    format!("{content} {{#{slug}}}{tail}")
}

/// A `file://` URI for an absolute path, as `egui_extras`' file loader expects.
pub fn file_uri(path: &Path) -> String {
    let s = path.to_string_lossy().replace('\\', "/");
    if s.starts_with('/') {
        format!("file://{s}")
    } else {
        format!("file:///{s}")
    }
}

/// Image destination → absolute `file://` URI, for images that resolve to files.
pub fn image_uris(entity: &Entity, repo_root: &Path) -> HashMap<String, String> {
    entity
        .links
        .iter()
        .filter(|l| l.image)
        .filter_map(|l| match &l.target {
            LinkTarget::File { repo_path, .. } => {
                Some((l.dest.clone(), file_uri(&repo_root.join(repo_path))))
            }
            _ => None,
        })
        .collect()
}

/// Prefix of the destination given to broken links in the rendered copy. egui shows
/// it as the link's hover tooltip; clicks on it are intercepted (no-op + toast).
pub const BROKEN_PREFIX: &str = "Broken link: ";

/// An inline link or image (`[text](dest "title")`, `![alt](dest)`) in a body.
#[derive(Debug, Clone, PartialEq, Eq)]
struct InlineSpan {
    /// Byte index of `!` (images) or `[` (links).
    start: usize,
    /// Byte index just past the closing `)`.
    end: usize,
    /// The destination token, including `<…>` when present.
    token: std::ops::Range<usize>,
    /// The destination itself.
    dest: std::ops::Range<usize>,
    image: bool,
}

/// Byte ranges of fenced code blocks and inline code spans, where nothing is a link.
fn code_ranges(body: &str) -> Vec<std::ops::Range<usize>> {
    let mut out = Vec::new();
    let mut fence: Option<(usize, String)> = None;
    let mut offset = 0;
    for line in body.split_inclusive('\n') {
        let t = line.trim_start();
        let marker: String = t.chars().take_while(|c| *c == '`' || *c == '~').collect();
        match &fence {
            Some((begin, m)) => {
                if marker.len() >= m.len() && marker.starts_with(&m[..1]) {
                    out.push(*begin..offset + line.len());
                    fence = None;
                }
            }
            None if marker.len() >= 3
                && (marker.bytes().all(|b| b == b'`') || marker.bytes().all(|b| b == b'~')) =>
            {
                fence = Some((offset, marker));
            }
            None => {
                // Inline code spans on this line.
                let b = line.as_bytes();
                let mut i = 0;
                while i < b.len() {
                    if b[i] == b'`' {
                        let run = b[i..].iter().take_while(|&&c| c == b'`').count();
                        let ticks = &line[i..i + run];
                        if let Some(close) = line[i + run..].find(ticks) {
                            let end = i + run + close + run;
                            out.push(offset + i..offset + end);
                            i = end;
                            continue;
                        }
                        i += run;
                        continue;
                    }
                    i += 1;
                }
            }
        }
        offset += line.len();
    }
    if let Some((begin, _)) = fence {
        out.push(begin..body.len());
    }
    out
}

/// Finds inline links and images outside code.
fn inline_spans(body: &str) -> Vec<InlineSpan> {
    let bytes = body.as_bytes();
    let code = code_ranges(body);
    let in_code = |i: usize| code.iter().any(|r| r.contains(&i));
    let mut out = Vec::new();
    for (open, _) in body.match_indices('[') {
        if open > 0 && bytes[open - 1] == b'\\' || in_code(open) {
            continue;
        }
        let image = open > 0 && bytes[open - 1] == b'!';
        // The `]` that closes the text.
        let mut depth = 1usize;
        let mut j = open + 1;
        while j < bytes.len() && depth > 0 {
            match bytes[j] {
                b'\\' => j += 1,
                b'[' => depth += 1,
                b']' => depth -= 1,
                b'\n' if bytes.get(j + 1) == Some(&b'\n') => break,
                _ => {}
            }
            j += 1;
        }
        if depth != 0 || bytes.get(j) != Some(&b'(') {
            continue;
        }
        let mut k = j + 1;
        while k < bytes.len() && (bytes[k] == b' ' || bytes[k] == b'\t') {
            k += 1;
        }
        let (token, dest) = if bytes.get(k) == Some(&b'<') {
            let Some(close) = body[k + 1..].find(['>', '\n']).map(|c| k + 1 + c) else {
                continue;
            };
            if bytes[close] != b'>' {
                continue;
            }
            (k..close + 1, k + 1..close)
        } else {
            let mut e = k;
            let mut parens = 0i32;
            while e < bytes.len() {
                match bytes[e] {
                    b' ' | b'\t' | b'\n' => break,
                    b'(' => parens += 1,
                    b')' if parens == 0 => break,
                    b')' => parens -= 1,
                    b'\\' => e += 1,
                    _ => {}
                }
                e += 1;
            }
            let e = e.min(bytes.len());
            (k..e, k..e)
        };
        // Optional title, then `)`.
        let mut m = token.end;
        while m < bytes.len() && matches!(bytes[m], b' ' | b'\t' | b'\n') {
            m += 1;
        }
        if let Some(&q) = bytes.get(m)
            && matches!(q, b'"' | b'\'' | b'(')
        {
            let closing = if q == b'(' { b')' } else { q };
            let mut n = m + 1;
            while n < bytes.len() && bytes[n] != closing {
                if bytes[n] == b'\\' {
                    n += 1;
                }
                n += 1;
            }
            m = n + 1;
            while m < bytes.len() && matches!(bytes[m], b' ' | b'\t' | b'\n') {
                m += 1;
            }
        }
        if bytes.get(m) != Some(&b')') {
            continue;
        }
        out.push(InlineSpan {
            start: if image { open - 1 } else { open },
            end: m + 1,
            token,
            dest,
            image,
        });
    }
    out
}

/// Rewrites inline images whose destination is in `images` to the given URI, and
/// renders inline links whose destination is in `broken` struck through, with the
/// reason as their destination (shown as the hover tooltip). Rewritten destinations
/// are wrapped in `<…>` so paths with spaces survive.
pub fn rewrite_links(
    body: &str,
    images: &HashMap<String, String>,
    broken: &HashMap<String, String>,
) -> String {
    if images.is_empty() && broken.is_empty() {
        return body.to_string();
    }
    // (position, end, replacement); inserts have position == end.
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    for span in inline_spans(body) {
        let dest = &body[span.dest.clone()];
        if span.image {
            if let Some(uri) = images.get(dest) {
                edits.push((span.token.start, span.token.end, format!("<{uri}>")));
            }
        } else if let Some(reason) = broken.get(dest) {
            let reason: String = reason
                .chars()
                .filter(|c| !matches!(c, '<' | '>' | '\n' | '\r'))
                .collect();
            edits.push((span.start, span.start, "~~".into()));
            edits.push((
                span.token.start,
                span.token.end,
                format!("<{BROKEN_PREFIX}{reason}>"),
            ));
            edits.push((span.end, span.end, "~~".into()));
        }
    }
    edits.sort_by_key(|(a, b, _)| (*a, *b));
    let mut out = String::with_capacity(body.len() + 64 * edits.len());
    let mut copied = 0;
    for (a, b, text) in edits {
        if a < copied {
            continue; // overlapping edit (malformed input): skip
        }
        out.push_str(&body[copied..a]);
        out.push_str(&text);
        copied = b;
    }
    out.push_str(&body[copied..]);
    out
}

/// Rewrites the destinations of inline images (`![alt](dest …)`) found in `uris`.
pub fn rewrite_images(body: &str, uris: &HashMap<String, String>) -> String {
    rewrite_links(body, uris, &HashMap::new())
}

/// Broken (non-image) link destinations → the reason they are broken.
pub fn broken_links(entity: &Entity) -> HashMap<String, String> {
    link_hooks(entity)
        .into_iter()
        .filter_map(|(dest, action)| match action {
            LinkAction::Broken(reason) => Some((dest, reason)),
            _ => None,
        })
        .collect()
}

/// Prepares an entity body for rendering: heading ids, image URIs and link hooks.
pub fn prepare(entity: &Entity, repo_root: &Path, spec_root: &Path) -> PreparedBody {
    let body = entity.body();
    let with_ids = inject_heading_ids(body, body_first_line(entity), &heading_slugs(entity));
    let text = rewrite_links(
        &with_ids,
        &image_uris(entity, repo_root),
        &broken_links(entity),
    );
    let dir: PathBuf = if entity.dir().is_empty() {
        spec_root.to_path_buf()
    } else {
        spec_root.join(entity.dir())
    };
    let mut image_base = file_uri(&dir);
    if !image_base.ends_with('/') {
        image_base.push('/');
    }
    PreparedBody {
        text,
        hooks: link_hooks(entity),
        image_base,
    }
}

/// Builds the argv for opening `path` (at `line`) with an editor command template
/// such as `code -g {path}:{line}`. Returns `None` for an empty template.
pub fn editor_argv(template: &str, path: &Path, line: Option<u32>) -> Option<Vec<String>> {
    let path = path.to_string_lossy();
    let line = line.unwrap_or(1).to_string();
    let argv: Vec<String> = split_command(template)
        .into_iter()
        .map(|a| a.replace("{path}", &path).replace("{line}", &line))
        .collect();
    if argv.is_empty() { None } else { Some(argv) }
}

/// Splits a command line on whitespace, honouring single and double quotes.
pub fn split_command(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut has = false;
    for c in s.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => cur.push(c),
            (None, '"' | '\'') => {
                quote = Some(c);
                has = true;
            }
            (None, c) if c.is_whitespace() => {
                if has || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                    has = false;
                }
            }
            (None, c) => cur.push(c),
        }
    }
    if has || !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// The literal directory prefix of a glob (`crates/x/src/**/*.rs` → `crates/x/src`):
/// every path the glob can match lies under it. A glob without wildcards is itself.
pub fn glob_base(glob: &str) -> &str {
    let cut = glob.find(['*', '?', '[', '{', '\\']).unwrap_or(glob.len());
    let literal = &glob[..cut];
    if cut == glob.len() {
        return literal.trim_end_matches('/');
    }
    literal.rsplit_once('/').map(|(d, _)| d).unwrap_or("")
}

/// The default editor template: VS Code when `code` is on `PATH`, else none (the OS
/// handler is used).
pub fn default_editor_template() -> Option<String> {
    let path = std::env::var_os("PATH")?;
    let found = std::env::split_paths(&path).any(|dir| {
        let candidate = dir.join(if cfg!(windows) { "code.cmd" } else { "code" });
        candidate.is_file()
    });
    found.then(|| "code -g {path}:{line}".to_string())
}

/// Opens `path` with the editor template (auto-detected when `None`), else with the
/// OS handler. Runs on a background thread: detection probes `PATH` and spawning a
/// process is IO, which never happens on the UI thread.
pub fn open_path(template: Option<String>, path: PathBuf, line: Option<u32>) {
    std::thread::spawn(move || {
        let template = template.or_else(default_editor_template);
        if let Some(argv) = template.and_then(|t| editor_argv(&t, &path, line)) {
            let ok = std::process::Command::new(&argv[0])
                .args(&argv[1..])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .is_ok();
            if ok {
                return;
            }
        }
        let _ = open::that_detached(&path);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use scripture_core::config::Config;
    use scripture_core::resolve::SetProbe;
    use scripture_core::workspace::{Roots, Workspace};

    fn ws(files: &[(&str, &str)], extra_files: &[&str]) -> Workspace {
        let roots = Roots::from_paths("/repo/spec".into(), "/repo".into(), "/repo".into());
        let mut probe_files: Vec<String> = files.iter().map(|(p, _)| format!("spec/{p}")).collect();
        probe_files.extend(extra_files.iter().map(|s| s.to_string()));
        let probe = SetProbe::new(probe_files);
        Workspace::from_memory(
            Config::default(),
            roots,
            files
                .iter()
                .map(|(p, t)| (p.to_string(), t.to_string()))
                .collect(),
            &probe,
        )
    }

    const INVOICE: &str = "---\nkind: class\n---\n\n# Invoice\n\nSee [billing](./README.md), \
[tax](../tax.md#rates), [code](../../src/invoice.rs#L12), [gone](./gone.md), \
[web](https://example.com) and [here](#methods).\n\n![diagram](./diagram.png)\n\n\
## Methods\n\n### finalize()\n\nSetext heading\n--------------\n\n## Methods\n";

    fn fixture() -> Workspace {
        ws(
            &[
                ("README.md", "# Root\n"),
                ("billing/README.md", "# Billing\n"),
                ("billing/invoice.md", INVOICE),
                ("tax.md", "# Tax\n\n## Rates\n"),
            ],
            &["src/invoice.rs", "spec/billing/diagram.png"],
        )
    }

    #[test]
    fn hooks_map_raw_destinations_to_actions() {
        let ws = fixture();
        let e = ws.get("billing/invoice").unwrap();
        let hooks = link_hooks(e);
        assert_eq!(
            hooks.get("./README.md"),
            Some(&LinkAction::Navigate(Location::entity("billing")))
        );
        assert_eq!(
            hooks.get("../tax.md#rates"),
            Some(&LinkAction::Navigate(Location::new(
                "tax",
                Some("rates".into())
            )))
        );
        assert_eq!(
            hooks.get("../../src/invoice.rs#L12"),
            Some(&LinkAction::OpenFile {
                repo_path: "src/invoice.rs".into(),
                line: Some(12)
            })
        );
        assert!(
            matches!(hooks.get("./gone.md"), Some(LinkAction::Broken(r)) if r.contains("gone.md"))
        );
        // External and anchor links are left to egui / egui_commonmark.
        assert!(!hooks.contains_key("https://example.com"));
        assert!(!hooks.contains_key("#methods"));
        // Images are not hooks.
        assert!(!hooks.contains_key("./diagram.png"));
    }

    #[test]
    fn line_fragments() {
        assert_eq!(line_fragment("a.rs#L12"), Some(12));
        assert_eq!(line_fragment("a.rs#L3-L9"), Some(3));
        assert_eq!(line_fragment("a.rs#intro"), None);
        assert_eq!(line_fragment("a.rs"), None);
        assert_eq!(line_fragment("a.rs#L0"), None);
    }

    #[test]
    fn heading_ids_are_injected_with_core_slugs() {
        let ws = fixture();
        let e = ws.get("billing/invoice").unwrap();
        let slugs = heading_slugs(e);
        let names: Vec<&str> = slugs.iter().map(|(_, s)| s.as_str()).collect();
        assert_eq!(
            names,
            [
                "invoice",
                "methods",
                "finalize",
                "setext-heading",
                "methods-1"
            ]
        );
        let out = inject_heading_ids(e.body(), body_first_line(e), &slugs);
        assert!(out.contains("# Invoice {#invoice}\n"), "{out}");
        assert!(out.contains("## Methods {#methods}\n"));
        assert!(out.contains("### finalize() {#finalize}\n"));
        assert!(out.contains("Setext heading {#setext-heading}\n--------------\n"));
        assert!(out.ends_with("## Methods {#methods-1}\n"));
        // Nothing else changes.
        assert_eq!(out.lines().count(), e.body().lines().count());
    }

    #[test]
    fn heading_id_injection_handles_closers_quotes_and_existing_attributes() {
        let slugs = vec![
            (1, "a".to_string()),
            (2, "b".to_string()),
            (3, "c".to_string()),
        ];
        let body = "## A ##\n> ### B\n## C {.wide #old}\n";
        let out = inject_heading_ids(body, 1, &slugs);
        assert_eq!(out, "## A ## {#a}\n> ### B {#b}\n## C {#c .wide}\n");
    }

    #[test]
    fn body_lines_offset_past_frontmatter() {
        let ws = fixture();
        let e = ws.get("billing/invoice").unwrap();
        assert_eq!(body_first_line(e), 4);
        assert_eq!(e.title_line, Some(5));
    }

    #[test]
    fn section_anchor_for_a_line() {
        let ws = fixture();
        let e = ws.get("billing/invoice").unwrap();
        let methods = e.sections[0].line;
        assert_eq!(section_anchor_for_line(e, 1), None);
        assert_eq!(section_anchor_for_line(e, 7).as_deref(), Some("invoice"));
        assert_eq!(
            section_anchor_for_line(e, methods).as_deref(),
            Some("methods")
        );
        assert_eq!(
            section_anchor_for_line(e, methods + 1).as_deref(),
            Some("methods")
        );
    }

    #[test]
    fn images_are_rewritten_to_absolute_file_uris() {
        let ws = fixture();
        let e = ws.get("billing/invoice").unwrap();
        let uris = image_uris(e, Path::new("/repo"));
        assert_eq!(
            uris.get("./diagram.png").map(String::as_str),
            Some("file:///repo/spec/billing/diagram.png")
        );
        let out = rewrite_images(e.body(), &uris);
        assert!(
            out.contains("![diagram](<file:///repo/spec/billing/diagram.png>)"),
            "{out}"
        );
    }

    #[test]
    fn image_rewriting_only_touches_images() {
        let mut uris = HashMap::new();
        uris.insert("a b.png".to_string(), "file:///r/a b.png".to_string());
        uris.insert("x.png".to_string(), "file:///r/x.png".to_string());
        let body = "[link](x.png) ![alt [nested]](x.png \"title\") ![s](<a b.png>) ![o](other.png)";
        let out = rewrite_images(body, &uris);
        assert_eq!(
            out,
            "[link](x.png) ![alt [nested]](<file:///r/x.png> \"title\") ![s](<file:///r/a b.png>) ![o](other.png)"
        );
    }

    #[test]
    fn broken_links_are_struck_through_with_their_reason() {
        let ws = fixture();
        let e = ws.get("billing/invoice").unwrap();
        let broken = broken_links(e);
        assert_eq!(broken.len(), 1, "{broken:?}");
        let out = rewrite_links(e.body(), &HashMap::new(), &broken);
        assert!(
            out.contains("~~[gone](<Broken link: `billing/gone.md` is not an entity>)~~"),
            "{out}"
        );
        // Other links are untouched.
        assert!(out.contains("[billing](./README.md)"));
    }

    #[test]
    fn link_scanning_skips_code_and_handles_titles() {
        let mut broken = HashMap::new();
        broken.insert("x.md".to_string(), "nope".to_string());
        let body = "`[a](x.md)` and [b](x.md \"t\") and\n```\n[c](x.md)\n```\n\\[d](x.md)";
        let out = rewrite_links(body, &HashMap::new(), &broken);
        assert_eq!(
            out,
            "`[a](x.md)` and ~~[b](<Broken link: nope> \"t\")~~ and\n```\n[c](x.md)\n```\n\\[d](x.md)"
        );
    }

    #[test]
    fn links_wrapping_images_are_found_once_each() {
        let spans = inline_spans("[![i](a.png)](b.md)");
        assert_eq!(spans.len(), 2);
        assert!(spans.iter().any(|s| s.image && s.start == 1));
        assert!(
            spans
                .iter()
                .any(|s| !s.image && s.start == 0 && s.end == 19)
        );
    }

    #[test]
    fn prepare_combines_everything() {
        let ws = fixture();
        let e = ws.get("billing/invoice").unwrap();
        let p = prepare(e, Path::new("/repo"), Path::new("/repo/spec"));
        assert_eq!(p.image_base, "file:///repo/spec/billing/");
        assert!(p.text.contains("{#methods}"));
        assert!(p.text.contains("file:///repo/spec/billing/diagram.png"));
        assert!(p.hooks.contains_key("./README.md"));
        assert!(!p.text.starts_with("---"), "frontmatter is stripped");
    }

    #[test]
    fn file_uris() {
        assert_eq!(file_uri(Path::new("/a/b.png")), "file:///a/b.png");
        assert_eq!(file_uri(Path::new("C:\\a\\b.png")), "file:///C:/a/b.png");
    }

    #[test]
    fn glob_bases() {
        assert_eq!(glob_base("crates/x/src/**/*.rs"), "crates/x/src");
        assert_eq!(glob_base("crates/**"), "crates");
        assert_eq!(glob_base("crates/{a,b}/src"), "crates");
        assert_eq!(glob_base("Cargo.toml"), "Cargo.toml");
        assert_eq!(glob_base("src/"), "src");
        assert_eq!(glob_base("*.rs"), "");
        assert_eq!(glob_base("**/x.rs"), "");
    }

    #[test]
    fn editor_templates() {
        assert_eq!(
            editor_argv("code -g {path}:{line}", Path::new("/a b/c.rs"), Some(7)).unwrap(),
            ["code", "-g", "/a b/c.rs:7"]
        );
        assert_eq!(
            editor_argv(
                "\"my editor\" --line={line} '{path}'",
                Path::new("/x"),
                None
            )
            .unwrap(),
            ["my editor", "--line=1", "/x"]
        );
        assert!(editor_argv("   ", Path::new("/x"), None).is_none());
    }
}
