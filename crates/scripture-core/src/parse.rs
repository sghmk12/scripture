//! Parsing of a single entity file: frontmatter split + YAML decode, and a single
//! pulldown-cmark pass for title, summary, sections and links.
//!
//! Nothing here resolves references; see [`crate::resolve`].

use std::collections::{BTreeMap, HashMap};
use std::ops::Range;

use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use serde_json::Value;

/// Frontmatter keys with defined meaning. Anything else is preserved in `extra`.
pub const KNOWN_KEYS: &[&str] = &[
    "id",
    "kind",
    "title",
    "summary",
    "status",
    "extends",
    "implements",
    "uses",
    "code",
    "owners",
    "tags",
];

pub const SUMMARY_MAX_CHARS: usize = 280;

/// A located frontmatter block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrontmatterBlock<'a> {
    pub yaml: &'a str,
    /// 1-based line of the first YAML line (the line after the opening fence).
    pub start_line: u32,
    /// Byte offset where the body starts.
    pub body_offset: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Split<'a> {
    None,
    Frontmatter(FrontmatterBlock<'a>),
    /// An opening fence without a closing one. The whole file is body.
    Unterminated,
}

/// Locates frontmatter per 04 §3.1. `text` must already be LF-normalised.
pub fn split_frontmatter(text: &str) -> Split<'_> {
    let Some(rest) = text
        .strip_prefix("---\n")
        .or_else(|| (text == "---").then_some(""))
    else {
        return Split::None;
    };
    let yaml_start = text.len() - rest.len();
    let mut offset = yaml_start;
    for line in rest.split_inclusive('\n') {
        let trimmed = line.strip_suffix('\n').unwrap_or(line);
        if trimmed == "---" || trimmed == "..." {
            return Split::Frontmatter(FrontmatterBlock {
                yaml: &text[yaml_start..offset],
                start_line: 2,
                body_offset: offset + line.len(),
            });
        }
        offset += line.len();
    }
    Split::Unterminated
}

/// Decoded frontmatter values, before resolution.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Frontmatter {
    pub id: Option<String>,
    pub kind: Option<String>,
    pub title: Option<String>,
    pub summary: Option<String>,
    pub status: Option<String>,
    pub extends: Vec<String>,
    pub implements: Vec<String>,
    pub uses: Vec<String>,
    pub code: Vec<String>,
    pub owners: Vec<String>,
    pub tags: Vec<String>,
    pub extra: BTreeMap<String, Value>,
    /// The full decoded mapping (for semantic comparison).
    pub raw: serde_json::Map<String, Value>,
    /// 1-based line (within the file) of each top-level key.
    pub key_lines: HashMap<String, u32>,
}

/// A problem found while decoding frontmatter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrontmatterError {
    pub message: String,
    /// 1-based line within the file, when known.
    pub line: Option<u32>,
}

/// Decodes the YAML of a frontmatter block. Structural failures return `Err`.
/// Type problems in individual fields are returned alongside a best-effort result.
pub fn parse_frontmatter(
    block: &FrontmatterBlock<'_>,
) -> Result<(Frontmatter, Vec<FrontmatterError>), FrontmatterError> {
    let mut fm = Frontmatter::default();
    let mut errors = Vec::new();
    if block.yaml.trim().is_empty() {
        return Ok((fm, errors));
    }
    let value: Value = serde_saphyr::from_str(block.yaml).map_err(|e| FrontmatterError {
        message: first_line(&e.to_string()),
        line: e
            .location()
            .map(|l| block.start_line + (l.line() as u32).saturating_sub(1)),
    })?;
    let map = match value {
        Value::Object(map) => map,
        Value::Null => return Ok((fm, errors)),
        _ => {
            return Err(FrontmatterError {
                message: "frontmatter must be a YAML mapping".into(),
                line: Some(block.start_line),
            });
        }
    };
    fm.key_lines = key_lines(block);
    for (key, value) in &map {
        let line = fm.key_lines.get(key).copied();
        let mut err = |message: String| errors.push(FrontmatterError { message, line });
        match key.as_str() {
            "id" => fm.id = scalar(key, value, &mut err),
            "kind" => fm.kind = scalar(key, value, &mut err),
            "title" => fm.title = scalar(key, value, &mut err),
            "summary" => fm.summary = scalar(key, value, &mut err),
            "status" => fm.status = scalar(key, value, &mut err),
            "extends" => fm.extends = list(key, value, &mut err),
            "implements" => fm.implements = list(key, value, &mut err),
            "uses" => fm.uses = list(key, value, &mut err),
            "code" => fm.code = list(key, value, &mut err),
            "owners" => fm.owners = list(key, value, &mut err),
            "tags" => fm.tags = list(key, value, &mut err),
            _ => {
                fm.extra.insert(key.clone(), value.clone());
            }
        }
    }
    fm.raw = map;
    Ok((fm, errors))
}

fn first_line(s: &str) -> String {
    s.lines().next().unwrap_or(s).trim().to_string()
}

fn scalar(key: &str, v: &Value, err: &mut impl FnMut(String)) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        Value::Null => None,
        _ => {
            err(format!("`{key}` must be a string"));
            None
        }
    }
}

fn list(key: &str, v: &Value, err: &mut impl FnMut(String)) -> Vec<String> {
    match v {
        Value::Null => Vec::new(),
        Value::Array(items) => items
            .iter()
            .filter_map(|item| match item {
                Value::String(s) => Some(s.clone()),
                Value::Number(n) => Some(n.to_string()),
                Value::Null => None,
                _ => {
                    err(format!("`{key}` entries must be strings"));
                    None
                }
            })
            .collect(),
        other => scalar(key, other, err).into_iter().collect(),
    }
}

/// Finds the file line of each top-level key by scanning unindented `key:` lines.
fn key_lines(block: &FrontmatterBlock<'_>) -> HashMap<String, u32> {
    let mut out = HashMap::new();
    for (i, line) in block.yaml.lines().enumerate() {
        if line.starts_with([' ', '\t', '-', '#']) {
            continue;
        }
        if let Some((key, _)) = line.split_once(':') {
            let key = key.trim().trim_matches(['"', '\'']);
            if !key.is_empty() {
                out.entry(key.to_string())
                    .or_insert(block.start_line + i as u32);
            }
        }
    }
    out
}

/// One heading as found in the body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawSection {
    pub key: String,
    pub title: String,
    pub level: u8,
    pub line: u32,
    /// Body byte range relative to the full file text.
    pub body: Range<usize>,
}

/// One link as found in the body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawLink {
    pub text: String,
    pub dest: String,
    pub line: u32,
    pub image: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MarkdownScan {
    pub title: Option<String>,
    pub title_line: Option<u32>,
    pub summary: Option<String>,
    pub sections: Vec<RawSection>,
    pub links: Vec<RawLink>,
}

pub fn markdown_options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_HEADING_ATTRIBUTES
}

/// Line-start table for converting byte offsets to 1-based line numbers.
pub struct LineIndex {
    starts: Vec<usize>,
}

impl LineIndex {
    pub fn new(text: &str) -> Self {
        let mut starts = vec![0];
        starts.extend(text.match_indices('\n').map(|(i, _)| i + 1));
        LineIndex { starts }
    }

    pub fn line(&self, offset: usize) -> u32 {
        match self.starts.binary_search(&offset) {
            Ok(i) => i as u32 + 1,
            Err(i) => i as u32,
        }
    }
}

/// Scans the body (`text[body_offset..]`) of an LF-normalised file.
pub fn scan_markdown(text: &str, body_offset: usize, lines: &LineIndex) -> MarkdownScan {
    let body = &text[body_offset..];
    let mut scan = MarkdownScan::default();

    struct Heading {
        level: u8,
        title: String,
        line: u32,
        range: Range<usize>,
    }
    let mut headings: Vec<Heading> = Vec::new();

    let mut heading: Option<(u8, String, Range<usize>)> = None;
    let mut link: Option<(String, String, u32, bool)> = None;
    let mut paragraph: Option<String> = None;
    let mut summary_done = false;

    for (event, range) in Parser::new_ext(body, markdown_options()).into_offset_iter() {
        let abs = range.start + body_offset..range.end + body_offset;
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                heading = Some((heading_level(level), String::new(), abs));
            }
            Event::End(TagEnd::Heading(_)) => {
                if let Some((level, title, range)) = heading.take() {
                    let title = collapse_ws(&title);
                    let line = lines.line(range.start);
                    if level == 1 && scan.title.is_none() {
                        scan.title = Some(title.clone());
                        scan.title_line = Some(line);
                    }
                    headings.push(Heading {
                        level,
                        title,
                        line,
                        range,
                    });
                }
            }
            Event::Start(Tag::Paragraph) => {
                if !summary_done && heading.is_none() {
                    paragraph = Some(String::new());
                }
            }
            Event::End(TagEnd::Paragraph) => {
                if let Some(p) = paragraph.take() {
                    let p = collapse_ws(&p);
                    if !p.is_empty() {
                        scan.summary = Some(truncate_words(&p, SUMMARY_MAX_CHARS));
                        summary_done = true;
                    }
                }
            }
            Event::Start(Tag::Link { dest_url, .. }) => {
                link = Some((
                    String::new(),
                    dest_url.to_string(),
                    lines.line(abs.start),
                    false,
                ));
            }
            Event::Start(Tag::Image { dest_url, .. }) => {
                link = Some((
                    String::new(),
                    dest_url.to_string(),
                    lines.line(abs.start),
                    true,
                ));
            }
            Event::End(TagEnd::Link) | Event::End(TagEnd::Image) => {
                if let Some((text, dest, line, image)) = link.take() {
                    scan.links.push(RawLink {
                        text: collapse_ws(&text),
                        dest,
                        line,
                        image,
                    });
                }
            }
            Event::Text(t) | Event::Code(t) => {
                push_text(&mut heading, &mut link, &mut paragraph, &t)
            }
            Event::SoftBreak | Event::HardBreak => {
                push_text(&mut heading, &mut link, &mut paragraph, " ")
            }
            _ => {}
        }
        // A summary is only taken from a paragraph that follows the title, or the
        // first paragraph when the document has no H1 before it.
        if !summary_done && scan.title.is_none() && headings.iter().any(|h| h.level >= 2) {
            summary_done = true;
        }
    }

    // Sections: every heading of level >= 2, with body up to the next heading of the
    // same or higher rank.
    let mut stack: Vec<(u8, String)> = Vec::new();
    let mut seen: HashMap<String, usize> = HashMap::new();
    for (i, h) in headings.iter().enumerate() {
        if h.level < 2 {
            stack.clear();
            continue;
        }
        while stack.last().is_some_and(|(l, _)| *l >= h.level) {
            stack.pop();
        }
        stack.push((h.level, h.title.clone()));
        let mut key = stack
            .iter()
            .map(|(_, t)| t.as_str())
            .collect::<Vec<_>>()
            .join(" › ");
        let n = seen.entry(key.clone()).or_insert(0);
        *n += 1;
        if *n > 1 {
            key = format!("{key} ({n})");
        }
        let end = headings[i + 1..]
            .iter()
            .find(|next| next.level <= h.level)
            .map(|next| next.range.start)
            .unwrap_or(text.len());
        scan.sections.push(RawSection {
            key,
            title: h.title.clone(),
            level: h.level,
            line: h.line,
            body: h.range.end..end.max(h.range.end),
        });
    }
    scan
}

fn push_text(
    heading: &mut Option<(u8, String, Range<usize>)>,
    link: &mut Option<(String, String, u32, bool)>,
    paragraph: &mut Option<String>,
    t: &str,
) {
    if let Some((_, title, _)) = heading {
        title.push_str(t);
    }
    if let Some((text, ..)) = link {
        text.push_str(t);
    }
    if let Some(p) = paragraph {
        p.push_str(t);
    }
}

fn heading_level(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

/// Collapses runs of whitespace into single spaces and trims.
pub fn collapse_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn truncate_words(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_string();
    }
    let mut out = String::new();
    for word in s.split(' ') {
        if out.chars().count() + word.chars().count() + 1 > max_chars - 1 {
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    if out.is_empty() {
        out = s.chars().take(max_chars - 1).collect();
    }
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scan(text: &str) -> MarkdownScan {
        let offset = match split_frontmatter(text) {
            Split::Frontmatter(b) => b.body_offset,
            _ => 0,
        };
        scan_markdown(text, offset, &LineIndex::new(text))
    }

    #[test]
    fn splits_frontmatter() {
        let text = "---\nkind: class\n---\n# A\n";
        let Split::Frontmatter(b) = split_frontmatter(text) else {
            panic!()
        };
        assert_eq!(b.yaml, "kind: class\n");
        assert_eq!(&text[b.body_offset..], "# A\n");
        let (fm, errs) = parse_frontmatter(&b).unwrap();
        assert_eq!(fm.kind.as_deref(), Some("class"));
        assert!(errs.is_empty());
    }

    #[test]
    fn accepts_dot_dot_dot_terminator_and_empty_block() {
        let Split::Frontmatter(b) = split_frontmatter("---\ntitle: x\n...\nbody") else {
            panic!()
        };
        assert_eq!(b.yaml, "title: x\n");
        let Split::Frontmatter(b) = split_frontmatter("---\n---\nbody") else {
            panic!()
        };
        assert_eq!(b.yaml, "");
        assert!(parse_frontmatter(&b).unwrap().0.kind.is_none());
    }

    #[test]
    fn unterminated_frontmatter_is_body() {
        assert_eq!(
            split_frontmatter("---\nkind: x\n# A\n"),
            Split::Unterminated
        );
        assert_eq!(split_frontmatter("# no fm\n---\n"), Split::None);
    }

    #[test]
    fn scalars_are_accepted_as_lists_and_unknown_keys_preserved() {
        let text = "---\nextends: base\nuses: [a, b]\nteam: payments\n---\n";
        let Split::Frontmatter(b) = split_frontmatter(text) else {
            panic!()
        };
        let (fm, _) = parse_frontmatter(&b).unwrap();
        assert_eq!(fm.extends, vec!["base"]);
        assert_eq!(fm.uses, vec!["a", "b"]);
        assert_eq!(
            fm.extra.get("team"),
            Some(&Value::String("payments".into()))
        );
        assert_eq!(fm.key_lines.get("uses"), Some(&3));
    }

    #[test]
    fn type_errors_are_reported_per_field() {
        let text = "---\nkind: [a, b]\ntitle: ok\n---\n";
        let Split::Frontmatter(b) = split_frontmatter(text) else {
            panic!()
        };
        let (fm, errs) = parse_frontmatter(&b).unwrap();
        assert_eq!(fm.title.as_deref(), Some("ok"));
        assert_eq!(errs.len(), 1);
        assert_eq!(errs[0].line, Some(2));
    }

    #[test]
    fn invalid_yaml_is_an_error_with_a_line() {
        let text = "---\nkind: class\nuses: [a\n---\n";
        let Split::Frontmatter(b) = split_frontmatter(text) else {
            panic!()
        };
        let err = parse_frontmatter(&b).unwrap_err();
        assert!(err.line.is_some());
    }

    #[test]
    fn non_mapping_frontmatter_is_an_error() {
        let Split::Frontmatter(b) = split_frontmatter("---\n- a\n- b\n---\n") else {
            panic!()
        };
        assert!(parse_frontmatter(&b).is_err());
    }

    #[test]
    fn finds_title_summary_and_sections() {
        let s = scan(
            "# Invoice\n\nA bill\nfor a period.\n\n## Methods\n\n### `finalize()`\n\ntext\n\n## Notes\n\n## Notes\n",
        );
        assert_eq!(s.title.as_deref(), Some("Invoice"));
        assert_eq!(s.summary.as_deref(), Some("A bill for a period."));
        let keys: Vec<_> = s.sections.iter().map(|s| s.key.as_str()).collect();
        assert_eq!(
            keys,
            ["Methods", "Methods › finalize()", "Notes", "Notes (2)"]
        );
        assert_eq!(s.sections[0].line, 6);
    }

    #[test]
    fn section_bodies_span_to_next_peer_heading() {
        let text = "# T\n## A\naaa\n### A1\nbbb\n## B\nccc\n";
        let s = scan(text);
        let a = &s.sections[0];
        assert_eq!(&text[a.body.clone()], "aaa\n### A1\nbbb\n");
        let b = &s.sections[2];
        assert_eq!(&text[b.body.clone()], "ccc\n");
    }

    #[test]
    fn link_lines_account_for_frontmatter() {
        let s = scan("---\nkind: class\n---\n# A\n\nSee [B](./b.md) and ![img](x.png).\n");
        assert_eq!(s.links.len(), 2);
        assert_eq!(s.links[0].dest, "./b.md");
        assert_eq!(s.links[0].text, "B");
        assert_eq!(s.links[0].line, 6);
        assert!(s.links[1].image);
    }

    #[test]
    fn reference_links_and_autolinks_are_found() {
        let s = scan("# A\n\n[ref][r] and <https://example.com>\n\n[r]: ./r.md\n");
        let dests: Vec<_> = s.links.iter().map(|l| l.dest.as_str()).collect();
        assert_eq!(dests, ["./r.md", "https://example.com"]);
    }

    #[test]
    fn summary_is_truncated_on_word_boundary() {
        let long = "word ".repeat(100);
        let s = scan(&format!("# T\n\n{long}\n"));
        let summary = s.summary.unwrap();
        assert!(summary.chars().count() <= SUMMARY_MAX_CHARS);
        assert!(summary.ends_with('…'));
    }

    #[test]
    fn line_index() {
        let idx = LineIndex::new("a\nb\nc");
        assert_eq!(idx.line(0), 1);
        assert_eq!(idx.line(2), 2);
        assert_eq!(idx.line(3), 2);
        assert_eq!(idx.line(4), 3);
    }
}
