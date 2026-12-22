//! Bounded walks from one declared Java method over resolved calls and possible dispatch:
//! forward to the methods it calls and the implementations a call could dispatch to, or in
//! reverse to the methods that call it and the supertype methods it implements. A step is a
//! declared call or a dispatch possible by declared types, never an observed execution. An
//! ambiguous or unresolved call is kept with its reason and never followed as a step. Depth,
//! visited methods and examined steps are bounded; within the bounds the walk is breadth first
//! in a stable order, so a smaller bound answers a prefix of a larger one.
use super::{
    Entry, Fact, Index, Needs, TypeDecl, callers_of, cite, classify, label, parameters_of, report,
    same_parameters, signature, subtypes_of,
};
use crate::standards::change::test_file;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// Which way a walk follows steps: from a method to what it calls, or to what calls it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Forward,
    Reverse,
}

impl Direction {
    pub fn name(self) -> &'static str {
        match self {
            Direction::Forward => "forward",
            Direction::Reverse => "reverse",
        }
    }
}

/// How far a walk goes: levels of steps from the start, methods visited and steps examined.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub depth: usize,
    pub nodes: usize,
    pub steps: usize,
}

/// The index a walk reads, and how it asks for more of it.
pub trait Load {
    fn index(&self) -> &Index;
    /// Read in detail the sources that declare or name these types and methods and the
    /// sources at `paths`, with the context they need. `Ok(false)` when the time for the
    /// lookup ran out first.
    fn ensure(&mut self, needs: &[Needs], paths: &[String]) -> Result<bool, String>;
}

/// A method or constructor declaration, or the initializers of a type: the code holding a call
/// outside any method.
#[derive(Clone, Debug)]
struct Node {
    path: String,
    /// The declaration's evidence id; a type's for its initializers.
    id: String,
    initializer: bool,
    name: String,
}

impl Node {
    fn key(&self) -> (String, String, bool) {
        (self.path.clone(), self.id.clone(), self.initializer)
    }
}

struct Edge {
    from: Node,
    to: Node,
    kind: &'static str,
    at: Value,
    basis: Value,
}

#[derive(Default)]
struct Step {
    edges: Vec<Edge>,
    open: Vec<Value>,
    boundaries: Vec<Value>,
}

fn fact<'a>(index: &'a Index, path: &str, id: &str) -> Option<&'a Fact> {
    index
        .sources
        .get(path)?
        .facts
        .iter()
        .find(|f| f.evidence.id == id)
}

fn constructor(fact: &Fact) -> bool {
    fact.evidence.kind == "java:declares-constructor"
}

/// The node of a declaration cited as `{path, id}`.
fn cited(index: &Index, cite: &Value) -> Option<Node> {
    let path = cite["path"].as_str()?;
    let id = cite["id"].as_str()?;
    method_node(index, path, fact(index, path, id)?)
}

fn method_node(index: &Index, path: &str, fact: &Fact) -> Option<Node> {
    let owner = index.owner(path, &fact.evidence)?;
    let parameters = parameters_of(fact.evidence.target.as_deref()).0;
    let mut name = format!(
        "{}.{}",
        label(owner),
        signature(&fact.evidence.name, &parameters)
    );
    if owner.anonymous {
        name.push_str(&format!("@{path}:{}", fact.evidence.line));
    }
    Some(Node {
        path: path.to_string(),
        id: fact.evidence.id.clone(),
        initializer: false,
        name,
    })
}

fn initializer_node(path: &str, owner: &TypeDecl) -> Node {
    let mut name = format!("{} initializer", label(owner));
    if owner.anonymous {
        name.push_str(&format!("@{path}:{}", owner.fact.evidence.line));
    }
    Node {
        path: path.to_string(),
        id: owner.fact.evidence.id.clone(),
        initializer: true,
        name,
    }
}

/// The code holding `call`: its enclosing method or constructor, else its type's initializers.
fn holder(index: &Index, call: &Fact) -> Option<Node> {
    if let Some(container) = &call.evidence.container
        && let Some(found) = fact(index, &call.path, container).filter(|f| {
            matches!(
                f.evidence.kind.as_str(),
                "java:declares-method" | "java:declares-constructor"
            )
        })
    {
        return method_node(index, &call.path, found);
    }
    let owner = index.owner(&call.path, &call.evidence)?;
    Some(initializer_node(&call.path, owner))
}

/// A step's kind: a call from a test source only suggests a check.
fn call_kind(path: &str) -> &'static str {
    if test_file(path) {
        "test-calls"
    } else {
        "calls"
    }
}

fn open_site(site: &Value) -> Value {
    let mut open = json!({"status": site["status"], "call": site["call"],
        "reason": site["reason"]});
    if !site["alternatives"].is_null() {
        open["alternatives"] = site["alternatives"].clone();
    }
    open
}

/// Steps into `node`: the resolved calls of it, and the methods of its direct supertypes it
/// implements or overrides, from which a call may dispatch to it.
fn reverse(index: &Index, node: &Node) -> Step {
    let mut step = Step::default();
    if node.initializer {
        step.boundaries.push(json!(
            "initializers run when the type is created; what creates it is not followed"
        ));
        return step;
    }
    let Some(method) = fact(index, &node.path, &node.id) else {
        return step;
    };
    if constructor(method) {
        step.boundaries.push(json!(
            "a constructor runs where the type is created with `new`; those sites are not followed"
        ));
        return step;
    }
    let Some(owner) = index.owner(&node.path, &method.evidence) else {
        return step;
    };
    let name = method.evidence.name.as_str();
    if !owner.anonymous {
        for site in callers_of(index, &owner.fqn, method).0 {
            if site["status"] != "resolved" {
                step.open.push(open_site(&site));
                continue;
            }
            let call = cited_fact(index, &site["call"]);
            let Some(from) = call.and_then(|call| holder(index, call)) else {
                continue;
            };
            step.edges.push(Edge {
                kind: call_kind(&from.path),
                from,
                to: node.clone(),
                at: site["call"].clone(),
                basis: json!({"receiver": site["receiver"]}),
            });
        }
    }
    let (parameters, overridable) = parameters_of(method.evidence.target.as_deref());
    if !overridable {
        return step;
    }
    let hierarchy = index.hierarchy(owner);
    let mut direct = false;
    let mut farther = Vec::new();
    for &(supertype, depth) in hierarchy.types.iter().filter(|(_, d)| *d > 0) {
        for member in index.methods(&supertype.fqn, name) {
            let inherited = parameters_of(member.fact.evidence.target.as_deref()).1;
            if !inherited || !same_parameters(&member.parameters, &parameters) {
                continue;
            }
            if depth > 1 {
                farther.push(label(supertype));
                continue;
            }
            let Some(from) = method_node(index, &member.fact.path, member.fact) else {
                continue;
            };
            direct = true;
            let (at, relation) = clause(index, owner, supertype);
            step.edges.push(Edge {
                from,
                to: node.clone(),
                kind: "may-dispatch",
                at,
                basis: json!({"relation": relation}),
            });
        }
    }
    if !direct && !farther.is_empty() {
        step.open.push(json!({"status": "unresolved", "declaration": cite(method),
            "reason": format!("{} declares it above the direct supertypes; dispatch through it is not followed", farther.join(", "))}));
    }
    if hierarchy.open(Some(name)).is_some() {
        step.boundaries.push(json!(format!(
            "a supertype outside the inspected sources may declare {name}; calls through it are not followed"
        )));
    }
    step
}

fn cited_fact<'a>(index: &'a Index, cite: &Value) -> Option<&'a Fact> {
    fact(index, cite["path"].as_str()?, cite["id"].as_str()?)
}

/// The clause by which `owner` names `supertype` directly, and its relation.
fn clause(index: &Index, owner: &TypeDecl, supertype: &TypeDecl) -> (Value, &'static str) {
    if owner.anonymous {
        return (cite(&owner.fact), "anonymous");
    }
    let path = &owner.fact.path;
    index.sources[path]
        .facts
        .iter()
        .filter(|f| matches!(f.evidence.kind.as_str(), "java:implements" | "java:extends"))
        .filter(|f| {
            index.owner(path, &f.evidence).map(|t| &t.fact.evidence) == Some(&owner.fact.evidence)
        })
        .find(|f| {
            matches!(index.resolve(path, f.evidence.target.as_deref().unwrap_or(""), &f.evidence),
                super::Resolved::Type(fqn) if fqn == supertype.fqn)
        })
        .map(|f| {
            (
                cite(f),
                if f.evidence.kind == "java:implements" {
                    "implements"
                } else {
                    "extends"
                },
            )
        })
        .unwrap_or_else(|| (cite(&owner.fact), "extends"))
}

/// Steps out of `node`: the possible dispatch to direct implementations, then the calls its
/// body makes, each resolved by its receiver's declared type.
fn forward(index: &Index, node: &Node) -> Step {
    let mut step = Step::default();
    if node.initializer {
        return step;
    }
    let Some(method) = fact(index, &node.path, &node.id) else {
        return step;
    };
    let Some(owner) = index.owner(&node.path, &method.evidence) else {
        return step;
    };
    let (parameters, overridable) = parameters_of(method.evidence.target.as_deref());
    if !constructor(method) && overridable && !owner.anonymous {
        let subtypes = subtypes_of(index, owner, &owner.fqn, method, &parameters);
        for found in &subtypes.implementations {
            let Some(to) = cited(index, &found["method"]) else {
                continue;
            };
            step.edges.push(Edge {
                from: node.clone(),
                to,
                kind: "may-dispatch",
                at: found["clause"].clone(),
                basis: json!({"relation": found["relation"]}),
            });
        }
        for open in subtypes.without.iter().chain(&subtypes.unresolved) {
            let mut open = open.clone();
            open["status"] = json!("unresolved");
            step.open.push(open);
        }
        if subtypes.implementations.is_empty() && owner.kind == "interface" {
            let hierarchy = index.hierarchy(owner);
            let outside: Vec<&str> = hierarchy.outside.iter().map(|(f, _)| f.as_str()).collect();
            step.boundaries.push(json!(if outside.is_empty() {
                "zero known implementations in the inspected sources".to_string()
            } else {
                format!(
                    "zero known implementations; {} extends {}, declared outside the inspected sources, which may provide or generate one; nothing past it is inferred",
                    owner.fqn,
                    outside.join(", ")
                )
            }));
        }
    }
    let mut outside: BTreeMap<String, u64> = BTreeMap::new();
    for call in index.sources[&node.path].facts.iter().filter(|f| {
        f.evidence.container.as_ref() == Some(&method.evidence.id)
            && matches!(
                f.evidence.kind.as_str(),
                "java:invokes-syntax" | "java:references-syntax"
            )
    }) {
        if call.evidence.kind == "java:references-syntax" {
            step.open
                .push(json!({"status": "unresolved", "call": cite(call),
                "reason": "a method reference's receiver is not resolved"}));
            continue;
        }
        let site = classify(index, call, None);
        match site["status"].as_str() {
            Some("resolved") => {
                let Some(to) = cited(index, &site["method"]["declaration"]) else {
                    continue;
                };
                step.edges.push(Edge {
                    from: node.clone(),
                    to,
                    kind: call_kind(&node.path),
                    at: site["call"].clone(),
                    basis: json!({"receiver": site["receiver"]}),
                });
            }
            Some("other") => {
                let receiver = &site["receiver"];
                let declared = receiver["declaredBy"]
                    .as_str()
                    .or(receiver["type"].as_str())
                    .unwrap_or("another type");
                *outside.entry(declared.to_string()).or_default() += 1;
            }
            _ => step.open.push(open_site(&site)),
        }
    }
    if !outside.is_empty() {
        step.boundaries.push(json!({
            "reason": "calls on types outside the inspected sources are not followed",
            "types": outside}));
    }
    step
}

/// What to read before stepping from `node`.
fn needs(index: &Index, node: &Node, direction: Direction) -> (Option<Needs>, Option<String>) {
    let Some(method) = fact(index, &node.path, &node.id).filter(|_| !node.initializer) else {
        return (None, None);
    };
    let type_name = index
        .owner(&node.path, &method.evidence)
        .map(|owner| owner.name.clone());
    match direction {
        Direction::Reverse => (
            Some(Needs {
                type_name,
                method: Some(method.evidence.name.clone()),
            }),
            None,
        ),
        Direction::Forward => (
            Some(Needs {
                type_name,
                method: None,
            }),
            Some(node.path.clone()),
        ),
    }
}

fn node_value(index: &Index, node: &Node, depth: usize) -> Value {
    let mut value = json!({"id": node.name, "depth": depth, "test": test_file(&node.path)});
    if node.initializer {
        value["kind"] = json!("initializer");
        if let Some(owner) = fact(index, &node.path, &node.id) {
            value["declaration"] = cite(owner);
        }
        return value;
    }
    if let Some(method) = fact(index, &node.path, &node.id) {
        value["kind"] = json!(if constructor(method) {
            "constructor"
        } else {
            "method"
        });
        value["declaration"] = cite(method);
        if let Some(owner) = index.owner(&node.path, &method.evidence) {
            value["type"] = json!(label(owner));
        }
    }
    value
}

const DEADLINE: &str = "the lookup's time ran out";

/// Walk from `entry` in `direction` within `limits`. The answer lists the methods reached with
/// their depth, the steps between them in the direction of the call, the calls left open with
/// their reason, the boundaries where the walk stops, and why it stopped early, if it did.
pub fn walk(
    loader: &mut dyn Load,
    entry: &Entry,
    direction: Direction,
    limits: Limits,
) -> Result<Value, String> {
    let (first_needs, first_paths) = match entry {
        Entry::Method(wanted) => (vec![super::needs(wanted)], vec![]),
        Entry::Call { path, .. } => (vec![], vec![path.clone()]),
    };
    if !loader.ensure(&first_needs, &first_paths)? {
        return Ok(json!({"status": "interrupted", "reason": DEADLINE}));
    }
    if let Entry::Call { path, line, column } = entry
        && let Ok(needs) = super::call_needs(loader.index(), path, *line, *column)
        && !loader.ensure(&[needs], &[])?
    {
        return Ok(json!({"status": "interrupted", "reason": DEADLINE}));
    }
    let first = report(loader.index(), entry);
    let start = (first["status"] == "resolved")
        .then(|| cited(loader.index(), &first["method"]["declaration"]))
        .flatten();
    let Some(start) = start else {
        let mut out = json!({"status": first["status"], "reason": first["reason"]});
        for field in ["alternatives", "entry"] {
            if !first[field].is_null() {
                out[field] = first[field].clone();
            }
        }
        return Ok(out);
    };
    let mut depths: BTreeMap<(String, String, bool), usize> = BTreeMap::new();
    let mut names: BTreeSet<String> = BTreeSet::new();
    depths.insert(start.key(), 0);
    names.insert(start.name.clone());
    let mut order = vec![(start.clone(), 0)];
    let mut frontier = vec![start.clone()];
    let (mut steps, mut open, mut boundaries) = (Vec::new(), Vec::new(), Vec::new());
    let mut examined = 0;
    let mut omitted = 0;
    let mut truncated = Value::Null;
    let mut interrupted = false;
    let mut depth = 0;
    'walk: while !frontier.is_empty() {
        if depth == limits.depth {
            truncated = json!({"reason": "depth", "limit": limits.depth,
                "unexpanded": frontier.iter().map(|n| n.name.clone()).collect::<Vec<_>>()});
            break;
        }
        let mut needed = Vec::new();
        let mut paths = Vec::new();
        for node in &frontier {
            let (need, path) = needs(loader.index(), node, direction);
            needed.extend(need);
            paths.extend(path);
        }
        if !loader.ensure(&needed, &paths)? {
            interrupted = true;
            break;
        }
        let index = loader.index();
        frontier.sort_by(|a, b| (&a.name, &a.path).cmp(&(&b.name, &b.path)));
        let mut next = Vec::new();
        for node in &frontier {
            let step = match direction {
                Direction::Forward => forward(index, node),
                Direction::Reverse => reverse(index, node),
            };
            // Open calls are bounded like steps; past the bound they are only counted.
            for mut item in step.open {
                if open.len() == limits.steps {
                    omitted += 1;
                    continue;
                }
                item["at"] = json!(node.name);
                open.push(item);
            }
            for boundary in step.boundaries {
                boundaries.push(match boundary {
                    Value::String(reason) => json!({"at": node.name, "reason": reason}),
                    mut other => {
                        other["at"] = json!(node.name);
                        other
                    }
                });
            }
            let mut edges = step.edges;
            let other = |edge: &Edge| match direction {
                Direction::Forward => edge.to.name.clone(),
                Direction::Reverse => edge.from.name.clone(),
            };
            edges.sort_by_cached_key(|edge| {
                (
                    edge.kind,
                    edge.at["path"].as_str().unwrap_or("").to_string(),
                    edge.at["line"].as_u64().unwrap_or(0),
                    edge.at["column"].as_u64().unwrap_or(0),
                    other(edge),
                )
            });
            for edge in edges {
                if examined == limits.steps {
                    truncated = json!({"reason": "steps", "limit": limits.steps});
                    break 'walk;
                }
                let mut reached = match direction {
                    Direction::Forward => edge.to.clone(),
                    Direction::Reverse => edge.from.clone(),
                };
                let known = depths.contains_key(&reached.key());
                if !known && depths.len() == limits.nodes {
                    truncated = json!({"reason": "nodes", "limit": limits.nodes});
                    break 'walk;
                }
                examined += 1;
                if !known {
                    // Two declarations of one qualified name stay apart by their place.
                    if !names.insert(reached.name.clone()) {
                        let line =
                            fact(index, &reached.path, &reached.id).map_or(0, |f| f.evidence.line);
                        reached.name = format!("{}@{}:{line}", reached.name, reached.path);
                        names.insert(reached.name.clone());
                    }
                    depths.insert(reached.key(), depth + 1);
                    order.push((reached.clone(), depth + 1));
                    next.push(reached.clone());
                }
                let name_of = |node: &Node| {
                    if node.key() == reached.key() {
                        reached.name.clone()
                    } else {
                        order
                            .iter()
                            .find(|(n, _)| n.key() == node.key())
                            .map_or(node.name.clone(), |(n, _)| n.name.clone())
                    }
                };
                steps.push(json!({"from": name_of(&edge.from), "to": name_of(&edge.to),
                    "kind": edge.kind, "at": edge.at, "basis": edge.basis, "depth": depth + 1}));
            }
        }
        frontier = next;
        depth += 1;
    }
    let index = loader.index();
    let nodes: Vec<Value> = order
        .iter()
        .map(|(node, depth)| node_value(index, node, *depth))
        .collect();
    let mut out = json!({"status": "resolved", "direction": direction.name(),
        "start": start.name, "nodes": nodes, "steps": steps, "open": open,
        "boundaries": boundaries, "examined": examined,
        "limits": {"depth": limits.depth, "nodes": limits.nodes, "steps": limits.steps}});
    if omitted > 0 {
        out["openOmitted"] = json!(omitted);
    }
    if !truncated.is_null() {
        out["truncated"] = truncated;
    }
    if interrupted {
        out["interrupted"] = json!(DEADLINE);
    }
    if let Some(entry) = first.get("entry") {
        out["entry"] = entry.clone();
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
