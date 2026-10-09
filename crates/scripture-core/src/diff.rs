//! Semantic and textual diffs of entity text, and the normalisation that decides
//! whether a change is cosmetic (sync model §3 step 5).

use std::collections::{BTreeMap, BTreeSet};

use pulldown_cmark::{CodeBlockKind, Event, Parser, Tag};
use serde::Serialize;
use serde_json::Value;

use crate::hash::normalize_newlines;
use crate::model::RelationKind;
use crate::parse::{self, LineIndex, Split, collapse_ws, markdown_options};

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "change", rename_all = "snake_case")]
pub enum FieldChangeKind {
    Added { value: Value },
    Removed { value: Value },
    Changed { old: Value, new: Value },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FieldChange {
    pub key: String,
    #[serde(flatten)]
    pub change: FieldChangeKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RelationChange {
    pub kind: RelationKind,
    pub target: String,
    pub added: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SectionChangeKind {
    Added,
    Removed,
    Modified,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SectionChange {
    pub key: String,
    pub change: SectionChangeKind,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct EntityDiff {
    pub frontmatter: Vec<FieldChange>,
    pub relations: Vec<RelationChange>,
    pub sections: Vec<SectionChange>,
    pub unified: String,
    pub previous_unavailable: bool,
}

impl EntityDiff {
    pub fn is_empty(&self) -> bool {
        self.frontmatter.is_empty()
            && self.relations.is_empty()
            && self.sections.is_empty()
            && self.unified.is_empty()
    }
}

/// A parsed view of one version of an entity file.
#[derive(Default)]
struct View {
    fm: serde_json::Map<String, Value>,
    relations: BTreeMap<RelationKind, BTreeSet<String>>,
    sections: indexmap::IndexMap<String, String>,
}

fn strip_bom(s: &str) -> &str {
    s.strip_prefix('\u{feff}').unwrap_or(s)
}

fn view(text: &str) -> View {
    let text = normalize_newlines(text);
    let text = strip_bom(&text);
    let (fm, offset) = match parse::split_frontmatter(text) {
        Split::Frontmatter(b) => {
            let fm = parse::parse_frontmatter(&b)
                .map(|(f, _)| f)
                .unwrap_or_default();
            (fm, b.body_offset)
        }
        _ => (parse::Frontmatter::default(), 0),
    };
    let scan = parse::scan_markdown(text, offset, &LineIndex::new(text));
    let mut relations: BTreeMap<RelationKind, BTreeSet<String>> = BTreeMap::new();
    for (kind, vals) in [
        (RelationKind::Extends, &fm.extends),
        (RelationKind::Implements, &fm.implements),
        (RelationKind::Uses, &fm.uses),
    ] {
        relations
            .entry(kind)
            .or_default()
            .extend(vals.iter().cloned());
    }
    let mut raw = fm.raw.clone();
    for k in ["extends", "implements", "uses"] {
        raw.remove(k);
    }
    let sections = scan
        .sections
        .iter()
        .map(|s| (s.key.clone(), collapse_ws(&text[s.body.clone()])))
        .collect();
    View {
        fm: raw,
        relations,
        sections,
    }
}

/// Diffs two versions, each given as `(spec path, text)`. A missing side is an empty
/// file (`/dev/null` in the unified header).
pub fn diff_texts(old: Option<(&str, &str)>, new: Option<(&str, &str)>) -> EntityDiff {
    let ov = old.map(|(_, t)| view(t)).unwrap_or_default();
    let nv = new.map(|(_, t)| view(t)).unwrap_or_default();

    let mut frontmatter = Vec::new();
    let keys: BTreeSet<&String> = ov.fm.keys().chain(nv.fm.keys()).collect();
    for k in keys {
        match (ov.fm.get(k), nv.fm.get(k)) {
            (None, Some(v)) => frontmatter.push(FieldChange {
                key: k.clone(),
                change: FieldChangeKind::Added { value: v.clone() },
            }),
            (Some(v), None) => frontmatter.push(FieldChange {
                key: k.clone(),
                change: FieldChangeKind::Removed { value: v.clone() },
            }),
            (Some(a), Some(b)) if a != b => frontmatter.push(FieldChange {
                key: k.clone(),
                change: FieldChangeKind::Changed {
                    old: a.clone(),
                    new: b.clone(),
                },
            }),
            _ => {}
        }
    }

    let mut relations = Vec::new();
    for kind in RelationKind::ALL {
        let a = ov.relations.get(&kind).cloned().unwrap_or_default();
        let b = nv.relations.get(&kind).cloned().unwrap_or_default();
        for t in a.difference(&b) {
            relations.push(RelationChange {
                kind,
                target: t.clone(),
                added: false,
            });
        }
        for t in b.difference(&a) {
            relations.push(RelationChange {
                kind,
                target: t.clone(),
                added: true,
            });
        }
    }

    let mut sections = Vec::new();
    let keys: BTreeSet<&String> = ov.sections.keys().chain(nv.sections.keys()).collect();
    // Report in the new document's order, then removed ones in the old document's order.
    let mut ordered: Vec<&String> = Vec::new();
    for k in nv.sections.keys().chain(ov.sections.keys()) {
        if keys.contains(k) && !ordered.contains(&k) {
            ordered.push(k);
        }
    }
    for k in ordered {
        let change = match (ov.sections.get(k), nv.sections.get(k)) {
            (None, Some(_)) => Some(SectionChangeKind::Added),
            (Some(_), None) => Some(SectionChangeKind::Removed),
            (Some(a), Some(b)) if a != b => Some(SectionChangeKind::Modified),
            _ => None,
        };
        if let Some(change) = change {
            sections.push(SectionChange {
                key: k.clone(),
                change,
            });
        }
    }

    let old_text = old
        .map(|(_, t)| normalize_newlines(t).into_owned())
        .unwrap_or_default();
    let new_text = new
        .map(|(_, t)| normalize_newlines(t).into_owned())
        .unwrap_or_default();
    let unified = if old_text == new_text {
        String::new()
    } else {
        let a = old
            .map(|(p, _)| format!("a/{p}"))
            .unwrap_or_else(|| "/dev/null".into());
        let b = new
            .map(|(p, _)| format!("b/{p}"))
            .unwrap_or_else(|| "/dev/null".into());
        similar::TextDiff::from_lines(&old_text, &new_text)
            .unified_diff()
            .context_radius(3)
            .header(&a, &b)
            .to_string()
    };
    EntityDiff {
        frontmatter,
        relations,
        sections,
        unified,
        previous_unavailable: false,
    }
}

/// A token of the normalised Markdown event stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Token {
    Start(String),
    End(String),
    Text(String),
    Exact(String),
    Break,
    Rule,
    Task(bool),
}

fn tag_desc(tag: &Tag<'_>) -> String {
    match tag {
        Tag::Heading { level, id, .. } => {
            format!("h{}#{}", *level as u8, id.as_deref().unwrap_or(""))
        }
        Tag::CodeBlock(CodeBlockKind::Fenced(lang)) => format!("code:{}", lang.trim()),
        Tag::CodeBlock(CodeBlockKind::Indented) => "code".into(),
        Tag::List(start) => format!("list:{start:?}"),
        Tag::Link {
            dest_url, title, ..
        } => format!("link:{dest_url}:{title}"),
        Tag::Image {
            dest_url, title, ..
        } => format!("img:{dest_url}:{title}"),
        Tag::Table(align) => format!("table:{align:?}"),
        Tag::FootnoteDefinition(label) => format!("fn:{label}"),
        Tag::BlockQuote(kind) => format!("quote:{kind:?}"),
        Tag::Paragraph => "p".into(),
        Tag::Item => "li".into(),
        Tag::TableHead => "thead".into(),
        Tag::TableRow => "tr".into(),
        Tag::TableCell => "td".into(),
        Tag::Emphasis => "em".into(),
        Tag::Strong => "strong".into(),
        Tag::Strikethrough => "del".into(),
        Tag::HtmlBlock => "html".into(),
        other => format!("{other:?}"),
    }
}

/// The body's normalised event stream: structure exact, prose whitespace-collapsed,
/// code and HTML exact.
pub fn body_events(body: &str) -> Vec<Token> {
    let mut out = Vec::new();
    let mut text = String::new();
    let mut code_depth = 0usize;
    let flush = |text: &mut String, out: &mut Vec<Token>| {
        let t = collapse_ws(text);
        if !t.is_empty() {
            out.push(Token::Text(t));
        }
        text.clear();
    };
    for event in Parser::new_ext(body, markdown_options()) {
        match event {
            Event::Text(t) if code_depth > 0 => out.push(Token::Exact(t.to_string())),
            Event::Text(t) => text.push_str(&t),
            Event::SoftBreak => text.push(' '),
            other => {
                flush(&mut text, &mut out);
                match other {
                    Event::Start(tag) => {
                        if matches!(tag, Tag::CodeBlock(_)) {
                            code_depth += 1;
                        }
                        out.push(Token::Start(tag_desc(&tag)));
                    }
                    Event::End(end) => {
                        if matches!(end, pulldown_cmark::TagEnd::CodeBlock) {
                            code_depth = code_depth.saturating_sub(1);
                        }
                        out.push(Token::End(format!("{end:?}")));
                    }
                    Event::Code(c) => out.push(Token::Exact(format!("`{c}`"))),
                    Event::Html(h) | Event::InlineHtml(h) => out.push(Token::Exact(h.to_string())),
                    Event::FootnoteReference(f) => out.push(Token::Exact(format!("[^{f}]"))),
                    Event::HardBreak => out.push(Token::Break),
                    Event::Rule => out.push(Token::Rule),
                    Event::TaskListMarker(b) => out.push(Token::Task(b)),
                    Event::InlineMath(m) | Event::DisplayMath(m) => {
                        out.push(Token::Exact(m.to_string()))
                    }
                    _ => {}
                }
            }
        }
    }
    flush(&mut text, &mut out);
    out
}

fn frontmatter_value(text: &str) -> (Option<Value>, usize) {
    match parse::split_frontmatter(text) {
        Split::Frontmatter(b) => {
            let v = if b.yaml.trim().is_empty() {
                Some(Value::Object(Default::default()))
            } else {
                serde_saphyr::from_str::<Value>(b.yaml).ok()
            };
            (v, b.body_offset)
        }
        _ => (Some(Value::Object(Default::default())), 0),
    }
}

/// True when two versions differ only cosmetically: semantically equal frontmatter
/// (ignoring `id` if requested) and equal normalised body event streams.
pub fn is_cosmetic(old: &str, new: &str, ignore_id: bool) -> bool {
    let old = normalize_newlines(old);
    let new = normalize_newlines(new);
    let (old, new) = (strip_bom(&old), strip_bom(&new));
    let (Some(mut a), oa) = frontmatter_value(old) else {
        return false;
    };
    let (Some(mut b), ob) = frontmatter_value(new) else {
        return false;
    };
    if ignore_id {
        if let Value::Object(m) = &mut a {
            m.remove("id");
        }
        if let Value::Object(m) = &mut b {
            m.remove("id");
        }
    }
    if normalize_null(a) != normalize_null(b) {
        return false;
    }
    body_events(&old[oa..]) == body_events(&new[ob..])
}

fn normalize_null(v: Value) -> Value {
    match v {
        Value::Null => Value::Object(Default::default()),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_sections_relations_and_fields() {
        let old = "---\nkind: class\nuses: [a]\n---\n# T\n\n## Methods\nold\n\n## Gone\nx\n";
        let new = "---\nkind: utility\nuses: [a, b]\nowner: me\n---\n# T\n\n## Methods\nnew\n\n## Invariants\ny\n";
        let d = diff_texts(Some(("t.md", old)), Some(("t.md", new)));
        let keys: Vec<_> = d.frontmatter.iter().map(|f| f.key.as_str()).collect();
        assert_eq!(keys, ["kind", "owner"]);
        assert_eq!(
            d.relations,
            vec![RelationChange {
                kind: RelationKind::Uses,
                target: "b".into(),
                added: true
            }]
        );
        let s: Vec<_> = d
            .sections
            .iter()
            .map(|s| (s.key.as_str(), s.change))
            .collect();
        assert_eq!(
            s,
            [
                ("Methods", SectionChangeKind::Modified),
                ("Invariants", SectionChangeKind::Added),
                ("Gone", SectionChangeKind::Removed)
            ]
        );
        assert!(d.unified.starts_with("--- a/t.md\n+++ b/t.md\n"));
    }

    #[test]
    fn added_and_removed_files_diff_against_dev_null() {
        let d = diff_texts(None, Some(("n.md", "# N\n")));
        assert!(d.unified.starts_with("--- /dev/null\n+++ b/n.md"));
        let d = diff_texts(Some(("o.md", "# O\n")), None);
        assert!(d.unified.starts_with("--- a/o.md\n+++ /dev/null"));
    }

    #[test]
    fn rewrapping_is_cosmetic_but_words_are_not() {
        let a = "# T\n\nSome text that\nwraps here.\n";
        let b = "# T\n\nSome text\nthat wraps   here.\n";
        assert!(is_cosmetic(a, b, false));
        assert!(!is_cosmetic(
            a,
            "# T\n\nSome text that\nwraps there.\n",
            false
        ));
    }

    #[test]
    fn structure_changes_are_not_cosmetic() {
        // Merging paragraphs.
        assert!(!is_cosmetic("# T\n\na\n\nb\n", "# T\n\na b\n", false));
        // List items to a single item.
        assert!(!is_cosmetic("- a\n- b\n", "- a b\n", false));
        // Re-indenting a code block.
        assert!(!is_cosmetic(
            "```yaml\na:\n  b: 1\n```\n",
            "```yaml\na:\n    b: 1\n```\n",
            false
        ));
        // Heading level.
        assert!(!is_cosmetic("## A\n", "### A\n", false));
        // Link target.
        assert!(!is_cosmetic("[x](a.md)\n", "[x](b.md)\n", false));
    }

    #[test]
    fn frontmatter_is_semantic_and_id_can_be_ignored() {
        assert!(is_cosmetic(
            "---\nuses: [a, b]\n---\n# T\n",
            "---\nuses:\n  - a\n  - b\n---\n# T\n",
            false
        ));
        assert!(!is_cosmetic(
            "---\nkind: class\n---\n# T\n",
            "---\nkind: data\n---\n# T\n",
            false
        ));
        assert!(is_cosmetic("# T\n", "---\nid: t\n---\n# T\n", true));
        assert!(!is_cosmetic("# T\n", "---\nid: t\n---\n# T\n", false));
        assert!(is_cosmetic("# T\r\n", "\u{feff}# T\n", false));
    }
}
