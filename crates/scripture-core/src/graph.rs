//! Typed relationships over a workspace: containment, extends, implements, uses and
//! body references; plus navigation and impact queries.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

use serde::Serialize;

use crate::model::{EntityId, LinkTarget, ROOT_ID, RelationKind};
use crate::workspace::Workspace;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum EdgeKind {
    Contains,
    Extends,
    Implements,
    Uses,
    References,
}

impl EdgeKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            EdgeKind::Contains => "contains",
            EdgeKind::Extends => "extends",
            EdgeKind::Implements => "implements",
            EdgeKind::Uses => "uses",
            EdgeKind::References => "references",
        }
    }
}

impl From<RelationKind> for EdgeKind {
    fn from(k: RelationKind) -> Self {
        match k {
            RelationKind::Extends => EdgeKind::Extends,
            RelationKind::Implements => EdgeKind::Implements,
            RelationKind::Uses => EdgeKind::Uses,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
pub struct Edge {
    pub from: EntityId,
    pub to: EntityId,
    pub kind: EdgeKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ImpactReason {
    InheritsFrom,
    Implements,
    DependsOn,
}

impl ImpactReason {
    pub fn describe(&self, because_of: &EntityId) -> String {
        match self {
            ImpactReason::InheritsFrom => format!("inherits from `{because_of}`, which changed"),
            ImpactReason::Implements => format!("implements `{because_of}`, which changed"),
            ImpactReason::DependsOn => format!("depends on `{because_of}`, which changed"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Impact {
    pub id: EntityId,
    pub because_of: EntityId,
    pub reason: ImpactReason,
}

#[derive(Debug, Default)]
pub struct Graph {
    edges: Vec<Edge>,
    outgoing: HashMap<EntityId, Vec<Edge>>,
    incoming: HashMap<EntityId, Vec<Edge>>,
    parent: HashMap<EntityId, EntityId>,
    children: HashMap<EntityId, Vec<EntityId>>,
    nodes: Vec<EntityId>,
}

const NO_EDGES: &[Edge] = &[];
const NO_IDS: &[EntityId] = &[];

impl Graph {
    pub fn build(ws: &Workspace) -> Graph {
        let mut g = Graph::default();
        let ids: BTreeSet<&str> = ws.entities().iter().map(|e| e.id.as_str()).collect();
        g.nodes = ids.iter().map(|s| EntityId::new(*s)).collect();

        // Containment: nearest ancestor directory with a folder entity.
        let folder_of_dir: HashMap<&str, &EntityId> = ws
            .entities()
            .iter()
            .filter(|e| e.is_folder_entity())
            .map(|e| (e.dir(), &e.id))
            .collect();
        for e in ws.entities() {
            if e.id.is_root() && e.dir().is_empty() {
                continue;
            }
            let mut dir = if e.is_folder_entity() {
                parent_dir(e.dir())
            } else {
                Some(e.dir())
            };
            let mut parent = None;
            while let Some(d) = dir {
                if let Some(p) = folder_of_dir.get(d)
                    && **p != e.id
                {
                    parent = Some((*p).clone());
                    break;
                }
                dir = parent_dir(d);
            }
            let parent = parent
                .or_else(|| (ids.contains(ROOT_ID) && !e.id.is_root()).then(|| ROOT_ID.into()));
            if let Some(p) = parent {
                g.parent.entry(e.id.clone()).or_insert(p);
            }
        }
        let mut children: BTreeMap<EntityId, BTreeSet<EntityId>> = BTreeMap::new();
        for (c, p) in &g.parent {
            children.entry(p.clone()).or_default().insert(c.clone());
        }
        g.children = children
            .into_iter()
            .map(|(p, c)| (p, c.into_iter().collect()))
            .collect();

        // Typed relations and references.
        let mut edges: BTreeSet<Edge> = BTreeSet::new();
        for e in ws.entities() {
            for r in &e.relations {
                if let Some(t) = &r.target
                    && t != &e.id
                {
                    edges.insert(Edge {
                        from: e.id.clone(),
                        to: t.clone(),
                        kind: r.kind.into(),
                    });
                }
            }
            for l in &e.links {
                if let LinkTarget::Entity { id, .. } = &l.target
                    && id != &e.id
                {
                    edges.insert(Edge {
                        from: e.id.clone(),
                        to: id.clone(),
                        kind: EdgeKind::References,
                    });
                }
            }
        }
        for edge in &edges {
            g.outgoing
                .entry(edge.from.clone())
                .or_default()
                .push(edge.clone());
            g.incoming
                .entry(edge.to.clone())
                .or_default()
                .push(edge.clone());
        }
        for list in g.incoming.values_mut() {
            list.sort_by(|a, b| (a.kind, &a.from).cmp(&(b.kind, &b.from)));
        }
        g.edges = edges.into_iter().collect();
        g
    }

    pub fn nodes(&self) -> &[EntityId] {
        &self.nodes
    }

    pub fn parent(&self, id: &str) -> Option<&EntityId> {
        self.parent.get(id)
    }

    pub fn children(&self, id: &str) -> &[EntityId] {
        self.children.get(id).map(Vec::as_slice).unwrap_or(NO_IDS)
    }

    /// Entities with no parent, sorted (the root entity first when present).
    pub fn roots(&self) -> Vec<EntityId> {
        let mut roots: Vec<EntityId> = self
            .nodes
            .iter()
            .filter(|n| !self.parent.contains_key(n.as_str()))
            .cloned()
            .collect();
        roots.sort_by_key(|id| (!id.is_root(), id.clone()));
        roots
    }

    /// Outgoing non-containment edges.
    pub fn outgoing(&self, id: &str) -> &[Edge] {
        self.outgoing.get(id).map(Vec::as_slice).unwrap_or(NO_EDGES)
    }

    /// Incoming non-containment edges (backlinks).
    pub fn incoming(&self, id: &str) -> &[Edge] {
        self.incoming.get(id).map(Vec::as_slice).unwrap_or(NO_EDGES)
    }

    /// All non-containment edges, sorted.
    pub fn edges(&self) -> &[Edge] {
        &self.edges
    }

    fn targets(&self, id: &str, kind: EdgeKind) -> impl Iterator<Item = &EntityId> {
        self.outgoing(id)
            .iter()
            .filter(move |e| e.kind == kind)
            .map(|e| &e.to)
    }

    fn sources(&self, id: &str, kind: EdgeKind) -> impl Iterator<Item = &EntityId> {
        self.incoming(id)
            .iter()
            .filter(move |e| e.kind == kind)
            .map(|e| &e.from)
    }

    /// The extends chain, nearest first (breadth-first for multiple inheritance), cycle-safe.
    pub fn ancestors(&self, id: &str) -> Vec<EntityId> {
        self.bfs(id, |g, n| {
            g.targets(n, EdgeKind::Extends).cloned().collect()
        })
    }

    /// Everything that transitively extends `id`.
    pub fn descendants(&self, id: &str) -> Vec<EntityId> {
        self.bfs(id, |g, n| {
            g.sources(n, EdgeKind::Extends).cloned().collect()
        })
    }

    pub fn implementors(&self, id: &str) -> Vec<EntityId> {
        self.sources(id, EdgeKind::Implements).cloned().collect()
    }

    pub fn dependents(&self, id: &str) -> Vec<EntityId> {
        self.sources(id, EdgeKind::Uses).cloned().collect()
    }

    fn bfs(&self, start: &str, next: impl Fn(&Graph, &str) -> Vec<EntityId>) -> Vec<EntityId> {
        let mut seen: BTreeSet<EntityId> = BTreeSet::new();
        seen.insert(EntityId::new(start));
        let mut out = Vec::new();
        let mut queue: VecDeque<EntityId> = VecDeque::from([EntityId::new(start)]);
        while let Some(n) = queue.pop_front() {
            for m in next(self, n.as_str()) {
                if seen.insert(m.clone()) {
                    out.push(m.clone());
                    queue.push_back(m);
                }
            }
        }
        out
    }

    /// Each `extends` cycle once, rotated to start at its smallest id.
    pub fn extends_cycles(&self) -> Vec<Vec<EntityId>> {
        // Tarjan's SCC over extends edges; an SCC with >1 node (or a self-loop) is a cycle.
        struct State<'a> {
            g: &'a Graph,
            index: HashMap<EntityId, usize>,
            low: HashMap<EntityId, usize>,
            on_stack: BTreeSet<EntityId>,
            stack: Vec<EntityId>,
            next: usize,
            out: Vec<Vec<EntityId>>,
        }
        fn strong(s: &mut State<'_>, v: &EntityId) {
            s.index.insert(v.clone(), s.next);
            s.low.insert(v.clone(), s.next);
            s.next += 1;
            s.stack.push(v.clone());
            s.on_stack.insert(v.clone());
            let targets: Vec<EntityId> =
                s.g.targets(v.as_str(), EdgeKind::Extends)
                    .cloned()
                    .collect();
            for w in targets {
                if !s.index.contains_key(&w) {
                    strong(s, &w);
                    let lw = s.low[&w];
                    let lv = s.low.get_mut(v).unwrap();
                    *lv = (*lv).min(lw);
                } else if s.on_stack.contains(&w) {
                    let iw = s.index[&w];
                    let lv = s.low.get_mut(v).unwrap();
                    *lv = (*lv).min(iw);
                }
            }
            if s.low[v] == s.index[v] {
                let mut comp = Vec::new();
                while let Some(w) = s.stack.pop() {
                    s.on_stack.remove(&w);
                    let done = &w == v;
                    comp.push(w);
                    if done {
                        break;
                    }
                }
                if comp.len() > 1 {
                    comp.sort();
                    s.out.push(comp);
                }
            }
        }
        let mut s = State {
            g: self,
            index: HashMap::new(),
            low: HashMap::new(),
            on_stack: BTreeSet::new(),
            stack: Vec::new(),
            next: 0,
            out: Vec::new(),
        };
        for n in &self.nodes {
            if !s.index.contains_key(n) {
                strong(&mut s, n);
            }
        }
        s.out.sort();
        s.out
    }

    /// Entities outside `changed` that may need code changes (05 §5). `changed` pairs
    /// each changed id with whether its change is cosmetic.
    pub fn impact(&self, changed: &[(EntityId, bool)]) -> Vec<Impact> {
        let changed_ids: BTreeSet<&EntityId> = changed.iter().map(|(id, _)| id).collect();
        let mut out: BTreeMap<EntityId, Impact> = BTreeMap::new();
        let mut add = |id: EntityId, because_of: &EntityId, reason: ImpactReason| {
            if !changed_ids.contains(&id) {
                out.entry(id.clone()).or_insert(Impact {
                    id,
                    because_of: because_of.clone(),
                    reason,
                });
            }
        };
        // Rule order matters for which reason wins: inheritance, interfaces, dependencies.
        for (c, cosmetic) in changed {
            if *cosmetic {
                continue;
            }
            for d in self.descendants(c.as_str()) {
                add(d, c, ImpactReason::InheritsFrom);
            }
        }
        for (c, cosmetic) in changed {
            if *cosmetic {
                continue;
            }
            for i in self.implementors(c.as_str()) {
                add(i, c, ImpactReason::Implements);
            }
        }
        for (c, cosmetic) in changed {
            if *cosmetic {
                continue;
            }
            for d in self.dependents(c.as_str()) {
                add(d, c, ImpactReason::DependsOn);
            }
        }
        out.into_values().collect()
    }

    /// Entities within `depth` hops of `id` over non-containment edges (both directions).
    pub fn neighbourhood(&self, id: &str, depth: usize) -> BTreeSet<EntityId> {
        let mut seen: BTreeSet<EntityId> = BTreeSet::new();
        seen.insert(EntityId::new(id));
        let mut frontier = vec![EntityId::new(id)];
        for _ in 0..depth {
            let mut next = Vec::new();
            for n in &frontier {
                for e in self
                    .outgoing(n.as_str())
                    .iter()
                    .chain(self.incoming(n.as_str()))
                {
                    let other = if &e.from == n { &e.to } else { &e.from };
                    if seen.insert(other.clone()) {
                        next.push(other.clone());
                    }
                }
            }
            frontier = next;
        }
        seen
    }
}

fn parent_dir(dir: &str) -> Option<&str> {
    if dir.is_empty() {
        None
    } else {
        Some(dir.rsplit_once('/').map(|(p, _)| p).unwrap_or(""))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::resolve::SetProbe;
    use crate::workspace::Roots;

    fn ws(files: &[(&str, &str)]) -> Workspace {
        let roots = Roots::from_paths("/r/s".into(), "/r".into(), "/r".into());
        let files: Vec<(String, String)> = files
            .iter()
            .map(|(p, t)| (p.to_string(), t.to_string()))
            .collect();
        Workspace::from_memory(Config::default(), roots, files, &SetProbe::default())
    }

    fn ids(v: &[EntityId]) -> Vec<&str> {
        v.iter().map(|i| i.as_str()).collect()
    }

    fn oo() -> Workspace {
        ws(&[
            ("README.md", "# Root\n"),
            ("billing/README.md", "# Billing\n"),
            ("billing/document.md", "# Doc\n"),
            (
                "billing/invoice.md",
                "---\nextends: document\nimplements: serializable\nuses: tax\n---\n# Invoice\nSee [doc](./document.md).\n",
            ),
            (
                "billing/credit-note.md",
                "---\nextends: invoice\n---\n# Credit\n",
            ),
            ("billing/tax.md", "# Tax\n"),
            ("billing/payments/README.md", "# Payments\n"),
            (
                "billing/payments/refund.md",
                "---\nuses: billing/invoice\n---\n# Refund\n",
            ),
            ("serializable.md", "---\nkind: interface\n---\n# Ser\n"),
            ("loose/thing.md", "# Loose\n"),
        ])
    }

    #[test]
    fn containment() {
        let g = Graph::build(&oo());
        assert_eq!(g.parent("billing/invoice").unwrap().as_str(), "billing");
        assert_eq!(g.parent("billing/payments").unwrap().as_str(), "billing");
        assert_eq!(
            g.parent("billing/payments/refund").unwrap().as_str(),
            "billing/payments"
        );
        assert_eq!(g.parent("billing").unwrap().as_str(), "root");
        assert_eq!(g.parent("loose/thing").unwrap().as_str(), "root");
        assert!(g.parent("root").is_none());
        assert_eq!(ids(&g.roots()), ["root"]);
        assert_eq!(
            ids(g.children("billing")),
            [
                "billing/credit-note",
                "billing/document",
                "billing/invoice",
                "billing/payments",
                "billing/tax"
            ]
        );
    }

    #[test]
    fn inheritance_and_backlinks() {
        let g = Graph::build(&oo());
        assert_eq!(
            ids(&g.ancestors("billing/credit-note")),
            ["billing/invoice", "billing/document"]
        );
        assert_eq!(
            ids(&g.descendants("billing/document")),
            ["billing/invoice", "billing/credit-note"]
        );
        assert_eq!(ids(&g.implementors("serializable")), ["billing/invoice"]);
        let incoming: Vec<_> = g
            .incoming("billing/document")
            .iter()
            .map(|e| (e.kind, e.from.as_str()))
            .collect();
        assert_eq!(
            incoming,
            [
                (EdgeKind::Extends, "billing/invoice"),
                (EdgeKind::References, "billing/invoice")
            ]
        );
    }

    #[test]
    fn impact_follows_rules() {
        let g = Graph::build(&oo());
        let impact = g.impact(&[(EntityId::new("billing/document"), false)]);
        let got: Vec<_> = impact.iter().map(|i| (i.id.as_str(), i.reason)).collect();
        assert_eq!(
            got,
            [
                ("billing/credit-note", ImpactReason::InheritsFrom),
                ("billing/invoice", ImpactReason::InheritsFrom)
            ]
        );
        let impact = g.impact(&[(EntityId::new("billing/invoice"), false)]);
        let got: Vec<_> = impact.iter().map(|i| (i.id.as_str(), i.reason)).collect();
        assert_eq!(
            got,
            [
                ("billing/credit-note", ImpactReason::InheritsFrom),
                ("billing/payments/refund", ImpactReason::DependsOn)
            ]
        );
        assert!(g.impact(&[(EntityId::new("billing/tax"), true)]).is_empty());
        let impact = g.impact(&[(EntityId::new("serializable"), false)]);
        assert_eq!(impact[0].reason, ImpactReason::Implements);
    }

    #[test]
    fn detects_cycles_once() {
        let g = Graph::build(&ws(&[
            ("a.md", "---\nextends: b\n---\n# A\n"),
            ("b.md", "---\nextends: a\n---\n# B\n"),
            ("c.md", "---\nextends: c\n---\n# C\n"),
        ]));
        let raw = g.extends_cycles();
        let cycles: Vec<Vec<&str>> = raw.iter().map(|c| ids(c)).collect();
        assert_eq!(cycles, vec![vec!["a", "b"]]);
        // Ancestors terminate despite the cycle.
        assert_eq!(ids(&g.ancestors("a")), ["b"]);
    }

    #[test]
    fn neighbourhood() {
        let g = Graph::build(&oo());
        let n = g.neighbourhood("billing/tax", 1);
        let v: Vec<&str> = n.iter().map(|i| i.as_str()).collect();
        assert_eq!(v, ["billing/invoice", "billing/tax"]);
    }
}
