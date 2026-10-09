---
kind: command
uses: [core/graph, core/workspace]
code: [crates/scripture-cli/src/commands/inspect.rs]
---

# ls, show, graph

Read-only inspection of entities and relationships.

## Usage

```
scripture ls    [--kind <k>] [--status <s>] [--tag <t>] [--format text|json]
scripture show  <id> [--format text|json]
scripture graph [--format dot|mermaid|json] [--focus <id>] [--depth <n>]
```

## Behavior

- **ls:** a table of id, kind, status and title, sorted by id. Filters combine with AND.
- **show:** frontmatter fields, resolved relations, parent and children, inheritance
  chain, backlinks grouped by edge kind, code hints (declared + lock), and pending
  status.
- **graph:** all non-containment edges (containment included as clusters in dot).
  `--focus` limits to the n-hop neighbourhood (default depth 2). Mermaid output is
  `flowchart LR` with sanitised node ids.

## Acceptance criteria

- [ ] `graph --format dot | dot -Tsvg` succeeds on this workspace.
- [ ] `show` on an unknown id exits 2 and suggests the closest ids.
