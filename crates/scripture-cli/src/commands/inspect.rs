use std::collections::BTreeSet;
use std::fmt::Write as _;

use scripture_core::graph::EdgeKind;
use scripture_core::model::{EntityId, LinkTarget};
use scripture_core::status::pending;
use serde_json::json;

use crate::cli::{GraphArgs, GraphFormat, LsArgs, ShowArgs};
use crate::ctx::Ctx;
use crate::exit::{OK, USAGE, fail};
use crate::output::{BOLD, CYAN, DIM, Format, YELLOW, paint};

pub fn ls(ctx: &Ctx, args: LsArgs) -> anyhow::Result<u8> {
    let loaded = ctx.load()?;
    let rows: Vec<_> = loaded
        .ws
        .entities()
        .iter()
        .filter(|e| args.kind.as_deref().is_none_or(|k| e.kind == k))
        .filter(|e| {
            args.status
                .as_deref()
                .is_none_or(|s| e.status.as_str() == s)
        })
        .filter(|e| {
            args.tag
                .as_deref()
                .is_none_or(|t| e.tags.iter().any(|x| x == t))
        })
        .collect();
    match args.format {
        Format::Json => {
            let items: Vec<_> = rows
                .iter()
                .map(|e| json!({"id": e.id, "kind": e.kind, "status": e.status, "title": e.title, "path": loaded.ws.repo_path(&e.path), "summary": e.summary}))
                .collect();
            println!(
                "{}",
                serde_json::to_string_pretty(
                    &json!({"schema": "scripture.ls/v1", "entities": items})
                )?
            );
        }
        Format::Text => {
            let w = rows
                .iter()
                .map(|e| e.id.as_str().len())
                .max()
                .unwrap_or(2)
                .max(2);
            let k = rows.iter().map(|e| e.kind.len()).max().unwrap_or(4).max(4);
            for e in rows {
                let status = match e.status.as_str() {
                    "active" => String::new(),
                    s => paint(YELLOW, s),
                };
                anstream::println!(
                    "{:<w$}  {}  {} {}",
                    e.id.as_str(),
                    paint(CYAN, format!("{:<k$}", e.kind)),
                    e.title,
                    status
                );
            }
        }
    }
    Ok(OK)
}

pub fn show(ctx: &Ctx, args: ShowArgs) -> anyhow::Result<u8> {
    let loaded = ctx.load()?;
    let ws = &loaded.ws;
    let Some(e) = ws.lookup(&args.id) else {
        let hints: Vec<String> = ws
            .suggest(&args.id, 3)
            .iter()
            .map(|h| format!("`{h}`"))
            .collect();
        let hint = if hints.is_empty() {
            String::new()
        } else {
            format!(" (did you mean {}?)", hints.join(", "))
        };
        return Err(fail(USAGE, format!("unknown entity `{}`{hint}", args.id)));
    };
    let g = &loaded.graph;
    let id = e.id.as_str();
    let report = pending(ws, &loaded.lock, loaded.blobs());
    let sync = report
        .changes
        .iter()
        .find(|c| c.id == e.id)
        .map(|c| {
            format!(
                "{}{}",
                c.kind.label(),
                if c.cosmetic { " (cosmetic)" } else { "" }
            )
        })
        .unwrap_or_else(|| {
            if ws.is_syncable(e) {
                "in sync".into()
            } else {
                "frozen".into()
            }
        });
    let locked_code = loaded
        .lock
        .get(id)
        .map(|l| l.code.clone())
        .unwrap_or_default();
    let backlinks: Vec<_> = g
        .incoming(id)
        .iter()
        .map(|b| json!({"from": b.from, "kind": b.kind}))
        .collect();
    match args.format {
        Format::Json => {
            let v = json!({
                "schema": "scripture.show/v1",
                "entity": e,
                "path": ws.repo_path(&e.path),
                "parent": g.parent(id),
                "children": g.children(id),
                "ancestors": g.ancestors(id),
                "descendants": g.descendants(id),
                "backlinks": backlinks,
                "locked_code": locked_code,
                "sync": sync,
            });
            println!("{}", serde_json::to_string_pretty(&v)?);
        }
        Format::Text => {
            let mut out = String::new();
            let _ = writeln!(
                out,
                "{}  {}",
                paint(BOLD, &e.title),
                paint(DIM, ws.repo_path(&e.path))
            );
            let _ = writeln!(
                out,
                "{} {} · {} · {}",
                paint(CYAN, &e.kind),
                e.id,
                e.status.as_str(),
                sync
            );
            if let Some(s) = &e.summary {
                let _ = writeln!(out, "\n{s}\n");
            }
            if let Some(p) = g.parent(id) {
                let _ = writeln!(out, "{:<12}{p}", "parent");
            }
            for r in &e.relations {
                let target = r
                    .target
                    .as_ref()
                    .map(|t| t.to_string())
                    .unwrap_or_else(|| format!("{} (unresolved)", r.raw));
                let _ = writeln!(out, "{:<12}{target}", r.kind.key());
            }
            let chain = g.ancestors(id);
            if !chain.is_empty() {
                let _ = writeln!(
                    out,
                    "{:<12}{}",
                    "inherits",
                    chain
                        .iter()
                        .map(EntityId::as_str)
                        .collect::<Vec<_>>()
                        .join(" › ")
                );
            }
            let kids = g.children(id);
            if !kids.is_empty() {
                let _ = writeln!(
                    out,
                    "{:<12}{}",
                    "children",
                    kids.iter()
                        .map(EntityId::as_str)
                        .collect::<Vec<_>>()
                        .join(", ")
                );
            }
            let mut code: Vec<String> = e.code.clone();
            code.extend(locked_code.iter().map(|c| format!("{c} (lock)")));
            if !code.is_empty() {
                let _ = writeln!(out, "{:<12}{}", "code", code.join(", "));
            }
            for kind in [
                EdgeKind::Extends,
                EdgeKind::Implements,
                EdgeKind::Uses,
                EdgeKind::References,
            ] {
                let from: Vec<&str> = g
                    .incoming(id)
                    .iter()
                    .filter(|b| b.kind == kind)
                    .map(|b| b.from.as_str())
                    .collect();
                if !from.is_empty() {
                    let label = match kind {
                        EdgeKind::Extends => "extended by",
                        EdgeKind::Implements => "implemented by",
                        EdgeKind::Uses => "used by",
                        _ => "referenced by",
                    };
                    let _ = writeln!(out, "{label:<12}{}", from.join(", "));
                }
            }
            let files: BTreeSet<&str> = e
                .links
                .iter()
                .filter_map(|l| match &l.target {
                    LinkTarget::File { repo_path, .. } => Some(repo_path.as_str()),
                    _ => None,
                })
                .collect();
            if !files.is_empty() {
                let _ = writeln!(
                    out,
                    "{:<12}{}",
                    "files",
                    files.into_iter().collect::<Vec<_>>().join(", ")
                );
            }
            anstream::print!("{out}");
        }
    }
    Ok(OK)
}

fn mermaid_id(id: &str) -> String {
    id.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect()
}

pub fn graph(ctx: &Ctx, args: GraphArgs) -> anyhow::Result<u8> {
    let loaded = ctx.load()?;
    let ws = &loaded.ws;
    let g = &loaded.graph;
    let nodes: BTreeSet<EntityId> = match &args.focus {
        Some(f) => {
            let e = ws
                .lookup(f)
                .ok_or_else(|| fail(USAGE, format!("unknown entity `{f}`")))?;
            g.neighbourhood(e.id.as_str(), args.depth)
        }
        None => g.nodes().iter().cloned().collect(),
    };
    let edges: Vec<_> = g
        .edges()
        .iter()
        .filter(|e| nodes.contains(&e.from) && nodes.contains(&e.to))
        .collect();
    let contains: Vec<(EntityId, EntityId)> = nodes
        .iter()
        .filter_map(|n| {
            g.parent(n.as_str())
                .filter(|p| nodes.contains(*p))
                .map(|p| (p.clone(), n.clone()))
        })
        .collect();
    let title = |id: &EntityId| {
        ws.get(id.as_str())
            .map(|e| e.title.clone())
            .unwrap_or_else(|| id.to_string())
    };
    match args.format {
        GraphFormat::Json => {
            let v = json!({
                "schema": "scripture.graph/v1",
                "nodes": nodes.iter().map(|n| json!({"id": n, "title": title(n), "kind": ws.get(n.as_str()).map(|e| e.kind.clone())})).collect::<Vec<_>>(),
                "edges": edges.iter().map(|e| json!({"from": e.from, "to": e.to, "kind": e.kind})).chain(contains.iter().map(|(p, c)| json!({"from": p, "to": c, "kind": "contains"}))).collect::<Vec<_>>(),
            });
            println!("{}", serde_json::to_string_pretty(&v)?);
        }
        GraphFormat::Mermaid => {
            println!("flowchart LR");
            for n in &nodes {
                println!(
                    "  {}[\"{}\"]",
                    mermaid_id(n.as_str()),
                    title(n).replace('"', "'")
                );
            }
            for (p, c) in &contains {
                println!(
                    "  {} -.- {}",
                    mermaid_id(p.as_str()),
                    mermaid_id(c.as_str())
                );
            }
            for e in &edges {
                let arrow = match e.kind {
                    EdgeKind::Extends => "-->|extends|",
                    EdgeKind::Implements => "-.->|implements|",
                    EdgeKind::Uses => "-->|uses|",
                    _ => "-.->",
                };
                println!(
                    "  {} {arrow} {}",
                    mermaid_id(e.from.as_str()),
                    mermaid_id(e.to.as_str())
                );
            }
        }
        GraphFormat::Dot => {
            println!("digraph scripture {{\n  rankdir=LR;\n  node [shape=box, style=rounded];");
            for n in &nodes {
                println!("  \"{}\" [label=\"{}\"];", n, title(n).replace('"', "\\\""));
            }
            for (p, c) in &contains {
                println!("  \"{p}\" -> \"{c}\" [style=dotted, arrowhead=none, color=gray];");
            }
            for e in &edges {
                let style = match e.kind {
                    EdgeKind::Extends => "[label=extends]",
                    EdgeKind::Implements => "[label=implements, style=dashed]",
                    EdgeKind::Uses => "[label=uses]",
                    _ => "[style=dotted]",
                };
                println!("  \"{}\" -> \"{}\" {style};", e.from, e.to);
            }
            println!("}}");
        }
    }
    Ok(OK)
}
