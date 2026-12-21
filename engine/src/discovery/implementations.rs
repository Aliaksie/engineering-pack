//! Which declared Java method a call reaches by its receiver's written type, and which direct
//! implementations it could dispatch to. Pure rules over stored syntax facts: packages, imports,
//! type declarations, typed variables, supertype clauses, method parameter types and call
//! shapes. A call to a declared method and a possible dispatch to an implementation are separate
//! steps, and neither is an observed execution. Types are resolved only from an explicit
//! qualified name, a single-type import, the source's own or same-package declarations, or an
//! on-demand import of a package the inspected sources declare; anything else stays ambiguous
//! or unresolved with its reason.
use crate::Evidence;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// One stored fact and the source that holds it.
#[derive(Debug, Clone)]
pub struct Fact {
    pub path: String,
    pub evidence: Evidence,
}

/// Evidence kinds read for every Java source: where types are declared and in which package.
pub const GLOBAL_KINDS: &[&str] = &[
    "java:declares-package",
    "java:declares-type",
    "java:anonymous-type",
];

/// The method asked for: a type as written, a method name and, when given, parameter types.
#[derive(Debug, Clone, PartialEq)]
pub struct Wanted {
    pub qualifier: String,
    pub name: String,
    pub parameters: Option<Vec<String>>,
}

/// `shop.Store.save(String)`, `Store#save`, `Store::save()`: a type, a method and optional
/// parameter types. `()` asks for the overload without parameters.
pub fn wanted(value: &str) -> Result<Wanted, String> {
    let value = value.trim();
    let (head, parameters) = match value.find('(') {
        Some(open) if value.ends_with(')') => {
            let inside = &value[open + 1..value.len() - 1];
            (&value[..open], Some(split_types(inside)))
        }
        Some(_) => return Err("parameter types must close with `)`".into()),
        None => (value, None),
    };
    let split = ["::", "#", "."]
        .iter()
        .filter_map(|separator| head.rfind(separator).map(|at| (at, at + separator.len())))
        .max();
    let Some((end, start)) = split else {
        return Err(
            "name a method with its type, as in shop.Store.save(String) or Store.save".into(),
        );
    };
    let (qualifier, name) = (&head[..end], &head[start..]);
    if !identifier(name) || qualifier.is_empty() || !qualifier.split('.').all(identifier) {
        return Err(
            "name a method with its type, as in shop.Store.save(String) or Store.save".into(),
        );
    }
    Ok(Wanted {
        qualifier: qualifier.to_string(),
        name: name.to_string(),
        parameters,
    })
}

fn identifier(text: &str) -> bool {
    text.chars()
        .next()
        .is_some_and(|c| c.is_alphabetic() || c == '_' || c == '$')
        && text
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '$')
}

/// A declared method's stored target, `(String,int) private static`: its parameter types and
/// whether a subtype can override it, which a private or static method never is.
fn parameters_of(target: Option<&str>) -> (Vec<String>, bool) {
    let Some(target) = target else {
        return (Vec::new(), true);
    };
    let close = target.rfind(')').unwrap_or(target.len());
    let parameters = target[..close]
        .strip_prefix('(')
        .map(split_types)
        .unwrap_or_default();
    let modifiers = target.get(close + 1..).unwrap_or("");
    let fixed = modifiers
        .split_whitespace()
        .any(|m| m == "private" || m == "static");
    (parameters, !fixed)
}

/// Whether a declared method's stored target carries `modifier`.
fn has_modifier(target: Option<&str>, modifier: &str) -> bool {
    target.is_some_and(|t| {
        t.get(t.rfind(')').map_or(t.len(), |c| c + 1)..)
            .unwrap_or("")
            .split_whitespace()
            .any(|m| m == modifier)
    })
}

/// Comma-separated types split outside generic arguments; an empty list has no types.
fn split_types(list: &str) -> Vec<String> {
    let (mut parts, mut depth, mut current) = (Vec::new(), 0i32, String::new());
    for c in list.chars() {
        match c {
            '<' => depth += 1,
            '>' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(std::mem::take(&mut current));
                continue;
            }
            _ => {}
        }
        current.push(c);
    }
    parts.push(current);
    let parts: Vec<String> = parts
        .into_iter()
        .map(|p| p.split_whitespace().collect::<String>())
        .collect();
    if parts.len() == 1 && parts[0].is_empty() {
        Vec::new()
    } else {
        parts
    }
}

/// A type as compared: generic arguments erased, qualification dropped, arrays and varargs
/// kept: `java.util.List<String>` is `List`, `String...` stays `String...`.
fn erased(written: &str) -> String {
    let mut out = String::new();
    let mut depth = 0;
    for c in written.chars() {
        match c {
            '<' => depth += 1,
            '>' => depth -= 1,
            c if depth == 0 && !c.is_whitespace() => out.push(c),
            _ => {}
        }
    }
    let suffix_at = out
        .find('[')
        .or_else(|| out.find("..."))
        .unwrap_or(out.len());
    let (base, suffix) = out.split_at(suffix_at);
    let base = base.rsplit('.').next().unwrap_or(base);
    format!("{base}{suffix}")
}

/// A cited span of one fact.
fn cite(fact: &Fact) -> Value {
    let e = &fact.evidence;
    json!({"path": fact.path, "line": e.line, "column": e.column,
        "startByte": e.start_byte, "endByte": e.end_byte, "id": e.id})
}

fn within(inner: &Evidence, outer: &Evidence) -> bool {
    outer.start_byte <= inner.start_byte && inner.end_byte <= outer.end_byte && inner != outer
}

#[derive(Debug, Clone)]
struct TypeDecl {
    fqn: String,
    name: String,
    fact: Fact,
    /// An anonymous class: no name of its own, its written supertype in `name`.
    anonymous: bool,
    /// `class`, `interface`, `enum`, `record` or `annotation`; empty when not recorded.
    kind: String,
}

#[derive(Debug, Default)]
struct Source {
    package: String,
    single: Vec<String>,
    on_demand: Vec<String>,
    types: Vec<TypeDecl>,
    /// Read for the answer: its callers and implementations are reported.
    detailed: bool,
    /// Every fact of the source is loaded, whether or not it is reported.
    complete: bool,
    facts: Vec<Fact>,
}

impl Source {
    /// Order facts by position, outer before inner, and read the package and imports.
    fn settle(&mut self) {
        self.facts.sort_by_key(|f| {
            (
                f.evidence.start_byte,
                std::cmp::Reverse(f.evidence.end_byte),
            )
        });
        self.single.clear();
        self.on_demand.clear();
        for fact in &self.facts {
            let e = &fact.evidence;
            match e.kind.as_str() {
                "java:declares-package" => self.package = e.name.clone(),
                "java:imports" => {
                    let target = e.target.clone().unwrap_or_default();
                    match target.strip_suffix(".*") {
                        Some(package) => self.on_demand.push(package.to_string()),
                        None => self.single.push(target),
                    }
                }
                _ => {}
            }
        }
    }
}

/// Facts of the inspected Java sources: every source's package and type declarations, and
/// every fact of the sources loaded in detail or for context.
pub struct Index {
    sources: BTreeMap<String, Source>,
    /// Fully qualified name to its declarations; more than one is a duplicate declaration.
    types: BTreeMap<String, Vec<TypeDecl>>,
    packages: BTreeSet<String>,
}

impl Index {
    /// `globals` are the `GLOBAL_KINDS` facts of every Java source; `detailed` every fact of
    /// the sources a lookup reads closely.
    pub fn new(globals: Vec<Fact>, detailed: Vec<Fact>) -> Self {
        let mut sources: BTreeMap<String, Source> = BTreeMap::new();
        let detailed_paths: BTreeSet<String> = detailed.iter().map(|f| f.path.clone()).collect();
        let mut seen = BTreeSet::new();
        for fact in globals.into_iter().chain(detailed) {
            if !seen.insert((fact.path.clone(), fact.evidence.id.clone())) {
                continue;
            }
            let source = sources.entry(fact.path.clone()).or_default();
            source.detailed = detailed_paths.contains(&fact.path);
            source.complete = source.detailed;
            source.facts.push(fact);
        }
        let mut types: BTreeMap<String, Vec<TypeDecl>> = BTreeMap::new();
        let mut packages = BTreeSet::new();
        for source in sources.values_mut() {
            source.settle();
            if !source.package.is_empty() || !source.facts.is_empty() {
                packages.insert(source.package.clone());
            }
            let declared: Vec<&Fact> = source
                .facts
                .iter()
                .filter(|f| {
                    matches!(
                        f.evidence.kind.as_str(),
                        "java:declares-type" | "java:anonymous-type"
                    )
                })
                .collect();
            for fact in &declared {
                let anonymous = fact.evidence.kind == "java:anonymous-type";
                // A nested type is named through the named types around it.
                let mut chain: Vec<&str> = declared
                    .iter()
                    .filter(|outer| {
                        outer.evidence.kind == "java:declares-type"
                            && within(&fact.evidence, &outer.evidence)
                    })
                    .map(|outer| outer.evidence.name.as_str())
                    .collect();
                let name = if anonymous {
                    erased(fact.evidence.target.as_deref().unwrap_or(""))
                } else {
                    chain.push(&fact.evidence.name);
                    fact.evidence.name.clone()
                };
                let local = chain.join(".");
                let fqn = match (source.package.is_empty(), anonymous) {
                    (_, true) => String::new(),
                    (true, false) => local,
                    (false, false) => format!("{}.{local}", source.package),
                };
                let kind = if anonymous {
                    "class".to_string()
                } else {
                    fact.evidence.target.clone().unwrap_or_default()
                };
                let declaration = TypeDecl {
                    fqn: fqn.clone(),
                    name,
                    fact: (*fact).clone(),
                    anonymous,
                    kind,
                };
                if !anonymous {
                    types.entry(fqn).or_default().push(declaration.clone());
                }
                source.types.push(declaration);
            }
        }
        Index {
            sources,
            types,
            packages,
        }
    }

    /// Load every fact of more sources for context: supertypes and receiver types a lookup
    /// follows. They are read, never reported.
    pub fn extend(&mut self, context: Vec<Fact>) {
        let mut touched = BTreeSet::new();
        for fact in context {
            let Some(source) = self.sources.get_mut(&fact.path) else {
                continue;
            };
            touched.insert(fact.path.clone());
            if !source
                .facts
                .iter()
                .any(|f| f.evidence.id == fact.evidence.id)
            {
                source.facts.push(fact);
            }
        }
        for path in touched {
            let source = self.sources.get_mut(&path).unwrap();
            source.complete = true;
            source.settle();
        }
    }

    /// Read the sources at `paths` in detail, with every fact of theirs in `facts`: their
    /// callers and implementations are reported from then on.
    pub fn detail(&mut self, paths: &[String], facts: Vec<Fact>) {
        self.extend(facts);
        for path in paths {
            if let Some(source) = self.sources.get_mut(path) {
                source.detailed = true;
                source.complete = true;
            }
        }
    }

    /// Sources to load for context before answering: those declaring a supertype of a type
    /// declared in a loaded source, and those declaring the receiver type of a loaded call
    /// named `name`. Empty once everything followed is loaded.
    pub fn context_needed(&self, name: Option<&str>) -> BTreeSet<String> {
        let mut needed = BTreeSet::new();
        let mut want = |fqn: &str| {
            for declaration in self.types.get(fqn).into_iter().flatten() {
                if !self.sources[&declaration.fact.path].complete {
                    needed.insert(declaration.fact.path.clone());
                }
            }
        };
        for (path, source) in self.sources.iter().filter(|(_, s)| s.complete) {
            for fact in &source.facts {
                let e = &fact.evidence;
                match e.kind.as_str() {
                    "java:implements" | "java:extends" | "java:anonymous-type" => {
                        if let Resolved::Type(fqn) =
                            self.resolve(path, e.target.as_deref().unwrap_or(""), e)
                        {
                            want(&fqn);
                        }
                    }
                    "java:invokes-syntax" if name.is_none_or(|n| n == e.name) => {
                        if let Resolved::Type(fqn) = self.receiver(fact).resolved {
                            want(&fqn);
                        }
                    }
                    _ => {}
                }
            }
        }
        needed
    }

    /// The innermost type, named or anonymous, whose declaration encloses `e` in `path`.
    fn owner(&self, path: &str, e: &Evidence) -> Option<&TypeDecl> {
        self.sources[path]
            .types
            .iter()
            .filter(|t| within(e, &t.fact.evidence))
            .min_by_key(|t| t.fact.evidence.end_byte - t.fact.evidence.start_byte)
    }

    /// Types named this way across the inspected sources, by simple name.
    fn named(&self, simple: &str) -> Vec<&TypeDecl> {
        self.types
            .values()
            .flatten()
            .filter(|t| t.name == simple)
            .collect()
    }

    /// Resolve a type as written in `path` at the position of `at`.
    fn resolve(&self, path: &str, written: &str, at: &Evidence) -> Resolved {
        let bare: String = {
            let mut out = String::new();
            let mut depth = 0;
            for c in written.chars() {
                match c {
                    '<' => depth += 1,
                    '>' => depth -= 1,
                    c if depth == 0 && !c.is_whitespace() => out.push(c),
                    _ => {}
                }
            }
            out
        };
        if bare.ends_with(']') || bare.ends_with("...") {
            return Resolved::Unresolved(format!("{written} is an array type"));
        }
        if bare == "var" {
            return Resolved::Unresolved("declared with var, whose type is inferred".into());
        }
        if matches!(
            bare.as_str(),
            "int" | "long" | "short" | "byte" | "char" | "boolean" | "float" | "double" | "void"
        ) {
            return Resolved::Unresolved(format!("{bare} is a primitive type"));
        }
        if bare.contains('|') || bare.contains('&') {
            return Resolved::Unresolved(format!("{written} is a union or intersection type"));
        }
        let source = &self.sources[path];
        let (first, rest) = match bare.split_once('.') {
            Some((first, rest)) => (first, Some(rest)),
            None => (bare.as_str(), None),
        };
        // A dotted name is a known fully qualified name, or a type then its nested types.
        if rest.is_some() && self.types.contains_key(&bare) {
            return Resolved::Type(bare);
        }
        let head = match self.simple(path, source, first, at) {
            Resolved::Type(fqn) => fqn,
            Resolved::External(fqn) => {
                return Resolved::External(match rest {
                    Some(rest) => format!("{fqn}.{rest}"),
                    None => fqn,
                });
            }
            other if rest.is_none() => return other,
            _ => return Resolved::External(bare),
        };
        match rest {
            None => Resolved::Type(head),
            Some(rest) => {
                let nested = format!("{head}.{rest}");
                if self.types.contains_key(&nested) {
                    Resolved::Type(nested)
                } else {
                    Resolved::External(nested)
                }
            }
        }
    }

    /// A simple type name by Java's scoping, simplified: a type of this source enclosing or
    /// declared at top level, a single-type import, the same package, then on-demand imports.
    fn simple(&self, path: &str, source: &Source, name: &str, at: &Evidence) -> Resolved {
        let own: Vec<&TypeDecl> = source
            .types
            .iter()
            .filter(|t| !t.anonymous && t.name == name)
            .filter(|t| {
                // A member type is visible inside the type that declares it.
                let outer = source.types.iter().find(|o| {
                    !o.anonymous
                        && o.fact.evidence != t.fact.evidence
                        && within(&t.fact.evidence, &o.fact.evidence)
                });
                outer.is_none_or(|o| within(at, &o.fact.evidence))
            })
            .collect();
        if let Some(innermost) = own
            .iter()
            .filter(|t| within(at, &t.fact.evidence))
            .min_by_key(|t| t.fact.evidence.end_byte - t.fact.evidence.start_byte)
            .or(own.first())
        {
            return Resolved::Type(innermost.fqn.clone());
        }
        let imported: BTreeSet<&String> = source
            .single
            .iter()
            .filter(|i| i.rsplit('.').next() == Some(name))
            .collect();
        match imported.len() {
            1 => {
                let fqn = imported.into_iter().next().unwrap().clone();
                return if self.types.contains_key(&fqn) {
                    Resolved::Type(fqn)
                } else {
                    Resolved::External(fqn)
                };
            }
            0 => {}
            _ => {
                return Resolved::Ambiguous(
                    imported.into_iter().cloned().collect(),
                    format!("conflicting single-type imports of {name}"),
                );
            }
        }
        let local = if source.package.is_empty() {
            name.to_string()
        } else {
            format!("{}.{name}", source.package)
        };
        if self.types.contains_key(&local) {
            return Resolved::Type(local);
        }
        let candidates: BTreeSet<String> = source
            .on_demand
            .iter()
            .map(|package| format!("{package}.{name}"))
            .filter(|fqn| self.types.contains_key(fqn))
            .collect();
        let outside: Vec<&String> = source
            .on_demand
            .iter()
            .filter(|package| !self.packages.contains(*package))
            .collect();
        match (candidates.len(), outside.is_empty()) {
            (1, true) => Resolved::Type(candidates.into_iter().next().unwrap()),
            (0, true) if JAVA_LANG.contains(&name) => {
                Resolved::External(format!("java.lang.{name}"))
            }
            (0, _) if !self.named(name).is_empty() => Resolved::Unresolved(format!(
                "{name} is declared in {}, which {path} neither imports nor shares a package with",
                self.named(name)
                    .iter()
                    .map(|t| t.fqn.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
            (0, _) => Resolved::Unresolved(format!(
                "{name} is not declared in the inspected sources or a single-type import"
            )),
            (_, true) => Resolved::Ambiguous(
                candidates.into_iter().collect(),
                format!("on-demand imports give more than one {name}"),
            ),
            (_, false) => {
                let mut alternatives: Vec<String> = candidates.into_iter().collect();
                alternatives.extend(outside.iter().map(|p| format!("{p}.{name}")));
                Resolved::Ambiguous(
                    alternatives,
                    format!(
                        "{name} could also come from an on-demand import of a package outside the inspected sources"
                    ),
                )
            }
        }
    }

    /// The type's supertypes declared in the inspected sources, nearest first after the type
    /// itself; those declared outside them by qualified name; and the depth of the nearest one
    /// not known at all: not resolved, a record's or annotation's implicit supertype, or in a
    /// source not loaded. `java.lang.Object` is no such supertype.
    fn hierarchy<'a>(&'a self, start: &'a TypeDecl) -> Hierarchy<'a> {
        let mut types = vec![(start, 0)];
        let mut outside = Vec::new();
        let mut unknown: Option<usize> = None;
        let mut limit = |depth: usize| unknown = Some(unknown.map_or(depth, |o| o.min(depth)));
        let mut next = 0;
        while next < types.len() {
            let (declaration, depth) = types[next];
            next += 1;
            let path = &declaration.fact.path;
            let source = &self.sources[path];
            if !source.complete || depth >= MAX_DEPTH {
                limit(depth + 1);
                continue;
            }
            // An enum, record or annotation has an implicit supertype outside the sources; a
            // record also declares an accessor for each component, which is not indexed.
            match declaration.kind.as_str() {
                "enum" => outside.push(("java.lang.Enum".to_string(), depth + 1)),
                "record" | "annotation" => limit(depth + 1),
                _ => {}
            }
            let clauses: Vec<&Evidence> = if declaration.anonymous {
                vec![&declaration.fact.evidence]
            } else {
                source
                    .facts
                    .iter()
                    .filter(|f| {
                        matches!(f.evidence.kind.as_str(), "java:implements" | "java:extends")
                            && self.owner(path, &f.evidence).map(|t| &t.fact.evidence)
                                == Some(&declaration.fact.evidence)
                    })
                    .map(|f| &f.evidence)
                    .collect()
            };
            for clause in clauses {
                let written = clause.target.as_deref().unwrap_or("");
                match self.resolve(path, written, clause) {
                    Resolved::Type(fqn) => match self.types.get(&fqn).map(Vec::as_slice) {
                        Some([one]) => {
                            if !types.iter().any(|(t, _)| t.fqn == one.fqn) {
                                types.push((one, depth + 1));
                            }
                        }
                        _ => limit(depth + 1),
                    },
                    Resolved::External(fqn) if fqn == "java.lang.Object" => {}
                    Resolved::External(fqn) => outside.push((fqn, depth + 1)),
                    _ => limit(depth + 1),
                }
            }
        }
        Hierarchy {
            types,
            outside,
            unknown,
        }
    }

    /// Methods named `name` a type has: declared in it, then inherited from its supertypes in
    /// the hierarchy. A supertype's private methods and an interface's static methods are not
    /// inherited, and a nearer declaration with the same parameters overrides a farther one.
    fn members<'a>(&'a self, hierarchy: &Hierarchy<'a>, name: &str) -> Vec<Member<'a>> {
        let mut found: Vec<Member<'a>> = Vec::new();
        for &(declaration, depth) in &hierarchy.types {
            let path = &declaration.fact.path;
            for fact in &self.sources[path].facts {
                let e = &fact.evidence;
                if e.kind != "java:declares-method"
                    || e.name != name
                    || self.owner(path, e).map(|t| &t.fact.evidence)
                        != Some(&declaration.fact.evidence)
                {
                    continue;
                }
                let target = e.target.as_deref();
                let parameters = parameters_of(target).0;
                if depth > 0
                    && (has_modifier(target, "private")
                        || (declaration.kind == "interface" && has_modifier(target, "static"))
                        || found.iter().any(|m| {
                            m.depth < depth && same_parameters(&m.parameters, &parameters)
                        }))
                {
                    continue;
                }
                found.push(Member {
                    owner: declaration,
                    fact,
                    parameters,
                    depth,
                });
            }
        }
        found
    }

    /// The one declaration of a named type, when it has exactly one.
    fn declaration(&self, fqn: &str) -> Option<&TypeDecl> {
        match self.types.get(fqn).map(Vec::as_slice) {
            Some([one]) => Some(one),
            _ => None,
        }
    }

    /// Methods named `name` declared directly in the type `fqn`, in source order.
    fn methods(&self, fqn: &str, name: &str) -> Vec<Member<'_>> {
        let mut found = Vec::new();
        for declaration in self.types.get(fqn).into_iter().flatten() {
            let only = Hierarchy {
                types: vec![(declaration, 0)],
                outside: Vec::new(),
                unknown: None,
            };
            found.extend(self.members(&only, name));
        }
        found
    }

    /// Whether every fact of the type's declaring source is loaded.
    fn complete(&self, fqn: &str) -> bool {
        self.types
            .get(fqn)
            .into_iter()
            .flatten()
            .all(|t| self.sources[&t.fact.path].complete)
    }
}

/// How far supertypes are followed: deeper hierarchies are left open.
const MAX_DEPTH: usize = 16;

/// Methods of `java.lang.Object`, members of every class and interface.
const OBJECT_METHODS: &[&str] = &[
    "equals",
    "hashCode",
    "toString",
    "getClass",
    "notify",
    "notifyAll",
    "wait",
    "clone",
    "finalize",
];

/// A method a type has, declared in `owner` at `depth` supertypes above it.
struct Member<'a> {
    owner: &'a TypeDecl,
    fact: &'a Fact,
    parameters: Vec<String>,
    depth: usize,
}

/// A type and its supertypes declared in the inspected sources, each with its depth; its
/// supertypes declared outside them, by qualified name and depth; and the depth of the nearest
/// supertype not known at all.
struct Hierarchy<'a> {
    types: Vec<(&'a TypeDecl, usize)>,
    outside: Vec<(String, usize)>,
    unknown: Option<usize>,
}

impl Hierarchy<'_> {
    /// The depth of the nearest supertype outside the sources that may declare a method
    /// `name`, or with `None` a field. A supertype in `KNOWN_OUTSIDE` declares only the methods
    /// listed there and no field.
    fn open(&self, name: Option<&str>) -> Option<usize> {
        self.outside
            .iter()
            .filter(
                |(fqn, _)| match KNOWN_OUTSIDE.iter().find(|(known, _)| known == fqn) {
                    Some((_, methods)) => name.is_some_and(|name| methods.contains(&name)),
                    None => true,
                },
            )
            .map(|(_, depth)| *depth)
            .chain(self.unknown)
            .min()
    }
}

/// Supertypes from the Java 21 platform whose inherited methods are known, so a hierarchy
/// reaching them stays closed for every other name. Static interface methods are not
/// inherited and are not listed; an enum's implicit `values` and `valueOf` are.
const KNOWN_OUTSIDE: &[(&str, &[&str])] = &[
    ("java.io.Serializable", &[]),
    ("java.lang.Cloneable", &[]),
    ("java.util.RandomAccess", &[]),
    ("java.util.EventListener", &[]),
    ("java.io.Closeable", &["close"]),
    ("java.lang.AutoCloseable", &["close"]),
    ("java.io.Flushable", &["flush"]),
    ("java.lang.Comparable", &["compareTo"]),
    ("java.lang.Runnable", &["run"]),
    (
        "java.lang.Iterable",
        &["iterator", "forEach", "spliterator"],
    ),
    ("java.lang.reflect.Type", &["getTypeName"]),
    (
        "java.lang.reflect.ParameterizedType",
        &[
            "getActualTypeArguments",
            "getRawType",
            "getOwnerType",
            "getTypeName",
        ],
    ),
    (
        "java.lang.reflect.GenericArrayType",
        &["getGenericComponentType", "getTypeName"],
    ),
    (
        "java.lang.reflect.WildcardType",
        &["getUpperBounds", "getLowerBounds", "getTypeName"],
    ),
    (
        "java.lang.Enum",
        &[
            "name",
            "ordinal",
            "compareTo",
            "getDeclaringClass",
            "describeConstable",
            "values",
            "valueOf",
            "equals",
            "hashCode",
            "toString",
            "clone",
            "finalize",
        ],
    ),
];

/// Common `java.lang` types, imported implicitly into every source.
const JAVA_LANG: &[&str] = &[
    "Boolean",
    "Byte",
    "AutoCloseable",
    "CharSequence",
    "Character",
    "Class",
    "Cloneable",
    "Comparable",
    "Double",
    "Enum",
    "Error",
    "Exception",
    "Float",
    "Integer",
    "Iterable",
    "Long",
    "Math",
    "Number",
    "Object",
    "Record",
    "Runnable",
    "RuntimeException",
    "Short",
    "String",
    "StringBuilder",
    "System",
    "Thread",
    "Throwable",
    "Void",
];

#[derive(Debug, Clone, PartialEq)]
enum Resolved {
    /// A type declared in the inspected sources.
    Type(String),
    /// A type known by its qualified name only, declared outside the inspected sources.
    External(String),
    Ambiguous(Vec<String>, String),
    Unresolved(String),
}

/// A call's receiver, resolved to the declaration that types it.
struct Receiver {
    resolved: Resolved,
    /// How the receiver was found: field, parameter, local, this, implicit or type.
    via: &'static str,
    declaration: Option<Value>,
}

/// One call's shape from its stored target: receiver text, if any, and argument shapes.
fn shape(call: &Evidence) -> Option<(Option<String>, Vec<String>)> {
    let target = call.target.as_deref()?;
    let open = target.rfind('(')?;
    let inside = target[open + 1..].strip_suffix(')')?;
    let head = &target[..open];
    let receiver = head
        .strip_suffix(&call.name)
        .map(|r| r.strip_suffix('.').map(str::to_string));
    let receiver = receiver?;
    let arguments = if inside.is_empty() {
        Vec::new()
    } else {
        inside.split(',').map(str::to_string).collect()
    };
    Some((receiver, arguments))
}

/// A type's name in an answer: its qualified name, or `anonymous X` for an anonymous class.
fn label(declaration: &TypeDecl) -> String {
    if declaration.anonymous {
        format!("anonymous {}", declaration.name)
    } else {
        declaration.fqn.clone()
    }
}

impl Index {
    /// The types enclosing `e` in `path`, innermost first, named or anonymous.
    fn enclosing(&self, path: &str, e: &Evidence) -> Vec<&TypeDecl> {
        let mut around: Vec<&TypeDecl> = self.sources[path]
            .types
            .iter()
            .filter(|t| within(e, &t.fact.evidence))
            .collect();
        around.sort_by_key(|t| t.fact.evidence.end_byte - t.fact.evidence.start_byte);
        around
    }

    /// The receiver of a call without one, or of `this.name(...)` with `this_only`: the
    /// innermost enclosing type that has a method of the name, declared or inherited.
    fn implicit(&self, path: &str, call: &Evidence, this_only: bool) -> Receiver {
        let via = if this_only { "this" } else { "implicit" };
        let unresolved = |reason: String| Receiver {
            resolved: Resolved::Unresolved(reason),
            via,
            declaration: None,
        };
        let around = self.enclosing(path, call);
        let Some(innermost) = around.first() else {
            return unresolved("the call is outside any type declaration".into());
        };
        let name = call.name.as_str();
        for declaration in around.iter().take(if this_only { 1 } else { around.len() }) {
            let hierarchy = self.hierarchy(declaration);
            let members = self.members(&hierarchy, name);
            let has = !members.is_empty() || OBJECT_METHODS.contains(&name);
            if !has && hierarchy.open(Some(name)).is_none() && !this_only {
                // Not a member here: the next enclosing type may declare it.
                continue;
            }
            if !declaration.anonymous {
                return Receiver {
                    resolved: Resolved::Type(declaration.fqn.clone()),
                    via,
                    declaration: Some(cite(&declaration.fact)),
                };
            }
            // An anonymous class has no name: a method it inherits is the same member of its
            // direct supertype; one it declares itself cannot be named.
            if members.iter().any(|m| m.depth == 0) {
                return unresolved(
                    "the call is inside an anonymous class, which declares the method; its own type has no name".into(),
                );
            }
            return match hierarchy.types.get(1) {
                Some((parent, 1)) if has => Receiver {
                    resolved: Resolved::Type(parent.fqn.clone()),
                    via,
                    declaration: Some(cite(&declaration.fact)),
                },
                _ => unresolved(format!(
                    "the call is inside an anonymous {}, which may inherit {name} from a supertype outside the inspected sources",
                    declaration.name
                )),
            };
        }
        // No enclosing type has it: the innermost answers why.
        match innermost.anonymous {
            false => Receiver {
                resolved: Resolved::Type(innermost.fqn.clone()),
                via,
                declaration: Some(cite(&innermost.fact)),
            },
            true => unresolved(format!(
                "no enclosing type declares or inherits {name} in the inspected sources"
            )),
        }
    }

    /// `super.name(...)`: the direct superclass of the enclosing class.
    fn superclass(&self, path: &str, call: &Evidence) -> Receiver {
        let unresolved = |reason: String| Receiver {
            resolved: Resolved::Unresolved(reason),
            via: "super",
            declaration: None,
        };
        let Some(enclosing) = self.enclosing(path, call).into_iter().next() else {
            return unresolved("the call is outside any type declaration".into());
        };
        let source = &self.sources[path];
        let clause: Option<&Fact> = if enclosing.anonymous {
            Some(&enclosing.fact)
        } else {
            source.facts.iter().find(|f| {
                f.evidence.kind == "java:extends"
                    && self.owner(path, &f.evidence).map(|t| &t.fact.evidence)
                        == Some(&enclosing.fact.evidence)
            })
        };
        let object = Receiver {
            resolved: Resolved::External("java.lang.Object".into()),
            via: "super",
            declaration: None,
        };
        match (enclosing.kind.as_str(), clause) {
            ("enum" | "record" | "interface" | "annotation", _) => unresolved(format!(
                "super in {} {} reaches a supertype outside the inspected sources",
                enclosing.kind,
                label(enclosing)
            )),
            (_, None) => object,
            (_, Some(clause)) => {
                let written = clause.evidence.target.as_deref().unwrap_or("");
                match self.resolve(path, written, &clause.evidence) {
                    // An anonymous class of an interface has Object as its superclass.
                    Resolved::Type(fqn)
                        if self
                            .declaration(&fqn)
                            .is_some_and(|t| t.kind == "interface") =>
                    {
                        object
                    }
                    resolved => Receiver {
                        resolved,
                        via: "super",
                        declaration: Some(cite(clause)),
                    },
                }
            }
        }
    }

    /// A field named `name` visible in `enclosing`, declared in it or inherited from its
    /// supertypes in the sources; `Err` when a supertype outside the sources may declare it.
    fn field<'a>(
        &'a self,
        enclosing: &'a TypeDecl,
        name: &str,
    ) -> Result<Option<&'a Fact>, String> {
        let hierarchy = self.hierarchy(enclosing);
        // Valid code names one field: the nearest declaration in the sources is it.
        for &(declaration, _) in &hierarchy.types {
            let path = &declaration.fact.path;
            let found = self.sources[path].facts.iter().find(|f| {
                f.evidence.name == name
                    && match f.evidence.kind.as_str() {
                        "java:types-field" => true,
                        // A record component is a field of its record.
                        "java:types-parameter" => f.evidence.container.is_none(),
                        _ => false,
                    }
                    && self.owner(path, &f.evidence).map(|t| &t.fact.evidence)
                        == Some(&declaration.fact.evidence)
            });
            if found.is_some() {
                return Ok(found);
            }
        }
        match hierarchy.open(None) {
            Some(_) => Err(format!(
                "{name} is not declared in {} or its supertypes in the inspected sources; a supertype outside them may declare it",
                label(enclosing)
            )),
            None => Ok(None),
        }
    }

    fn receiver(&self, call: &Fact) -> Receiver {
        let path = call.path.as_str();
        let e = &call.evidence;
        let unresolved = |reason: &str, via| Receiver {
            resolved: Resolved::Unresolved(reason.to_string()),
            via,
            declaration: None,
        };
        let Some((receiver, _)) = shape(e) else {
            return unresolved("the call's receiver was not recorded", "none");
        };
        let Some(receiver) = receiver else {
            return self.implicit(path, e, false);
        };
        match receiver.as_str() {
            "?" => {
                return unresolved(
                    "the receiver is an expression whose type its syntax does not state",
                    "expression",
                );
            }
            "this" => return self.implicit(path, e, true),
            "super" => return self.superclass(path, e),
            _ => {}
        }
        let (field_only, name) = match receiver.strip_prefix("this.") {
            Some(rest) if !rest.contains('.') => (true, rest),
            Some(_) => return unresolved("a field chain's type is not followed", "field"),
            None => (false, receiver.as_str()),
        };
        // A variable's written type, resolved where the variable is declared.
        let typed = |fact: &Fact, via| {
            let written = fact.evidence.target.clone().unwrap_or_default();
            let resolved = if fact.path == path {
                self.resolve(path, &written, e)
            } else {
                self.resolve(&fact.path, &written, &fact.evidence)
            };
            Receiver {
                resolved,
                via,
                declaration: Some(cite(fact)),
            }
        };
        if !name.contains('.') {
            let facts = &self.sources[path].facts;
            if !field_only {
                // Parameters and locals of the method around the call, declared before it and
                // in a block, loop, `try`, `catch` or lambda that still encloses it.
                let scopes: Vec<&Evidence> = facts
                    .iter()
                    .filter(|f| f.evidence.kind == "java:scope")
                    .map(|f| &f.evidence)
                    .collect();
                let visible = |local: &Evidence| {
                    local.kind == "java:types-parameter"
                        || scopes
                            .iter()
                            .filter(|scope| within(local, scope))
                            .min_by_key(|scope| scope.end_byte - scope.start_byte)
                            .is_none_or(|scope| within(e, scope))
                };
                let locals: Vec<&Fact> = facts
                    .iter()
                    .filter(|f| {
                        matches!(
                            f.evidence.kind.as_str(),
                            "java:types-parameter" | "java:types-local" | "java:types-lambda"
                        ) && f.evidence.name == name
                            && f.evidence.start_byte < e.start_byte
                            && f.evidence.container.is_some()
                            && f.evidence.container == e.container
                            && visible(&f.evidence)
                    })
                    .collect();
                if locals
                    .iter()
                    .any(|f| f.evidence.kind == "java:types-lambda")
                {
                    return unresolved(
                        &format!("{name} may be a lambda parameter, whose type is inferred"),
                        "lambda",
                    );
                }
                let distinct: BTreeSet<&str> = locals
                    .iter()
                    .filter_map(|f| f.evidence.target.as_deref())
                    .collect();
                match distinct.len() {
                    0 => {}
                    1 => {
                        let last = locals.last().unwrap();
                        let via = if last.evidence.kind == "java:types-parameter" {
                            "parameter"
                        } else {
                            "local"
                        };
                        return typed(last, via);
                    }
                    _ => {
                        return Receiver {
                            resolved: Resolved::Ambiguous(
                                distinct.iter().map(|t| t.to_string()).collect(),
                                format!(
                                    "{name} is declared more than once in the method with different types"
                                ),
                            ),
                            via: "local",
                            declaration: None,
                        };
                    }
                }
            }
            // Fields of the enclosing types, innermost first, declared or inherited from their
            // supertypes in the sources.
            let around = self.enclosing(path, e);
            for enclosing in around
                .iter()
                .take(if field_only { 1 } else { around.len() })
            {
                match self.field(enclosing, name) {
                    Ok(Some(field)) => return typed(field, "field"),
                    Ok(None) => {}
                    // A capitalized name no source declares as a field is read as a type, as
                    // a field named like a type outside the sources is not expected.
                    Err(_) if !field_only && name.starts_with(char::is_uppercase) => break,
                    Err(reason) => return unresolved(&reason, "field"),
                }
            }
            if field_only {
                return unresolved(
                    &format!(
                        "this.{name} is not declared in the enclosing type or its supertypes in the inspected sources"
                    ),
                    "field",
                );
            }
        }
        // A type name: a static call, or a qualified type.
        if name.chars().next().is_some_and(char::is_uppercase) || name.contains('.') {
            let chain = || unresolved("a field chain's type is not followed", "field");
            return match self.resolve(path, name, e) {
                Resolved::Unresolved(_) if name.contains('.') => chain(),
                // `Type.FIELD`: a source type and then a name it does not declare as a type is
                // a static field, not a type outside the sources.
                Resolved::External(_)
                    if name.match_indices('.').any(|(at, _)| {
                        matches!(self.resolve(path, &name[..at], e), Resolved::Type(_))
                    }) =>
                {
                    chain()
                }
                resolved => Receiver {
                    resolved,
                    via: "type",
                    declaration: None,
                },
            };
        }
        unresolved(
            &format!(
                "{name} is not declared in the enclosing method, the enclosing types or their supertypes in the inspected sources"
            ),
            "none",
        )
    }
}

/// How an argument of this stated type passes to a parameter.
#[derive(PartialEq, Clone, Copy)]
enum Pass {
    Exact,
    Converts,
    Unknown,
    No,
}

const PRIMITIVES: &[&str] = &[
    "byte", "short", "char", "int", "long", "float", "double", "boolean",
];

fn boxed(primitive: &str) -> Option<&'static str> {
    Some(match primitive {
        "byte" => "Byte",
        "short" => "Short",
        "char" => "Character",
        "int" => "Integer",
        "long" => "Long",
        "float" => "Float",
        "double" => "Double",
        "boolean" => "Boolean",
        _ => return None,
    })
}

fn widens(from: &str, to: &str) -> bool {
    let order = ["byte", "short", "int", "long", "float", "double"];
    let rank = |t| order.iter().position(|o| *o == t);
    match (from, rank(to)) {
        ("char", Some(to)) => to >= 2,
        (from, Some(to)) => rank(from).is_some_and(|from| from < to),
        _ => false,
    }
}

/// Whether a parameter type is spelled like a type variable (`T`, `E`, `K2`): its argument is
/// not known from the declaration, so it matches anything and decides nothing.
fn type_variable(written: &str) -> bool {
    let erased = erased(written);
    let base: Vec<char> = erased
        .trim_end_matches("...")
        .trim_end_matches("[]")
        .chars()
        .collect();
    match base.as_slice() {
        [first] => first.is_ascii_uppercase(),
        [first, digit] => first.is_ascii_uppercase() && digit.is_ascii_digit(),
        _ => false,
    }
}

/// Parameter lists that declare the same method: equal erased types, a type variable on
/// either side matching any type.
fn same_parameters(left: &[String], right: &[String]) -> bool {
    left.len() == right.len()
        && left
            .iter()
            .zip(right)
            .all(|(l, r)| erased(l) == erased(r) || type_variable(l) || type_variable(r))
}

fn pass(argument: &str, parameter: &str) -> Pass {
    if argument == "?" || type_variable(parameter) {
        return Pass::Unknown;
    }
    let parameter = erased(parameter);
    let argument = erased(argument);
    if argument == parameter {
        return Pass::Exact;
    }
    let primitive = |t: &str| PRIMITIVES.contains(&t);
    if argument == "null" {
        return if primitive(&parameter) {
            Pass::No
        } else {
            Pass::Converts
        };
    }
    if primitive(&argument) {
        if primitive(&parameter) {
            return if widens(&argument, &parameter) {
                Pass::Converts
            } else {
                Pass::No
            };
        }
        let numeric = argument != "boolean" && argument != "char";
        return match parameter.as_str() {
            "Object" | "Serializable" | "Comparable" => Pass::Converts,
            "Number" if numeric => Pass::Converts,
            p if Some(p) == boxed(&argument) => Pass::Converts,
            _ => Pass::No,
        };
    }
    if primitive(&parameter) {
        // Unboxing then widening.
        return match PRIMITIVES
            .iter()
            .find(|p| boxed(p) == Some(argument.as_str()))
        {
            Some(p) if *p == parameter || widens(p, &parameter) => Pass::Converts,
            _ => Pass::No,
        };
    }
    if parameter == "Object" {
        return Pass::Converts;
    }
    // String is final: it passes only to the interfaces it implements.
    if argument == "String" {
        return match parameter.as_str() {
            "CharSequence" | "Comparable" | "Serializable" | "Constable" | "ConstantDesc" => {
                Pass::Converts
            }
            _ => Pass::No,
        };
    }
    // Another reference type may or may not be a subtype: the index does not know.
    Pass::Unknown
}

/// The overloads a call's arguments could select, and the reason when more than one remains.
/// With `inherited`, the receiver type has supertypes whose overloads are not read: only an
/// exact match on stated argument types is then unique, since no inherited overload can be
/// more specific.
fn select<'a>(
    overloads: &'a [Member<'a>],
    arguments: &[String],
    inherited: bool,
) -> (Vec<&'a Member<'a>>, Option<String>) {
    let applicable = |varargs: bool| -> Vec<(&'a Member<'a>, Vec<Pass>)> {
        overloads
            .iter()
            .filter_map(|overload| {
                let parameters = &overload.parameters;
                let spread = parameters.last().is_some_and(|p| p.ends_with("..."));
                let passes: Vec<Pass> = if varargs && spread {
                    if arguments.len() + 1 < parameters.len() {
                        return None;
                    }
                    let element = parameters.last().unwrap().trim_end_matches("...");
                    arguments
                        .iter()
                        .enumerate()
                        .map(|(i, a)| match parameters.get(i) {
                            Some(p) if i + 1 < parameters.len() => pass(a, p),
                            _ => pass(a, element),
                        })
                        .collect()
                } else {
                    if parameters.len() != arguments.len() {
                        return None;
                    }
                    arguments
                        .iter()
                        .zip(parameters)
                        .map(|(a, p)| pass(a, p))
                        .collect()
                };
                (!passes.contains(&Pass::No)).then_some((overload, passes))
            })
            .collect()
    };
    // Java tries fixed arity before variable arity.
    let mut found = applicable(false);
    if found.is_empty() {
        found = applicable(true);
    }
    let unknown = arguments.iter().any(|a| a == "?");
    if found.len() <= 1 && !inherited {
        return (found.into_iter().map(|(o, _)| o).collect(), None);
    }
    if found.len() == 1 && !unknown && found[0].1.iter().all(|p| *p == Pass::Exact) {
        return (vec![found[0].0], None);
    }
    if found.len() <= 1 {
        let reason = "a supertype outside the inspected sources may declare another overload";
        return (
            found.into_iter().map(|(o, _)| o).collect(),
            Some(reason.into()),
        );
    }
    let exact: Vec<_> = found
        .iter()
        .filter(|(_, passes)| passes.iter().all(|p| *p == Pass::Exact))
        .collect();
    if exact.len() == 1 && !arguments.iter().any(|a| a == "?") {
        return (vec![exact[0].0], None);
    }
    let reason = if arguments.iter().any(|a| a == "?") {
        "an argument's type is not stated by its syntax, so more than one overload could apply"
    } else {
        "more than one overload accepts these argument types; the most specific is not chosen"
    };
    (
        found.into_iter().map(|(o, _)| o).collect(),
        Some(reason.into()),
    )
}

fn signature(name: &str, parameters: &[String]) -> String {
    format!("{name}({})", parameters.join(","))
}

fn method_value(fqn: &str, fact: &Fact, parameters: &[String]) -> Value {
    json!({"type": fqn, "signature": signature(&fact.evidence.name, parameters),
        "declaration": cite(fact)})
}

/// Where a lookup starts: a method named with its type, or a call site.
pub enum Entry {
    Method(Wanted),
    Call {
        path: String,
        line: usize,
        column: Option<usize>,
    },
}

/// The call facts at a line, or at a column of it.
fn calls_at<'a>(index: &'a Index, path: &str, line: usize, column: Option<usize>) -> Vec<&'a Fact> {
    index
        .sources
        .get(path)
        .map(|s| {
            s.facts
                .iter()
                .filter(|f| {
                    f.evidence.kind == "java:invokes-syntax"
                        && f.evidence.line == line
                        && column.is_none_or(|c| {
                            f.evidence.column <= c && c < f.evidence.column + f.evidence.name.len()
                        })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// What a lookup needs read in detail: the simple type and method names it is about, or the
/// call site's source first when the type is not yet known.
pub struct Needs {
    pub type_name: Option<String>,
    pub method: Option<String>,
}

/// The names a method entry needs read: its type's simple name and the method's.
pub fn needs(wanted: &Wanted) -> Needs {
    Needs {
        type_name: wanted.qualifier.rsplit('.').next().map(str::to_string),
        method: Some(wanted.name.clone()),
    }
}

/// For a call entry whose source is loaded: the receiver type's simple name and the method
/// name, or the outcome when the call site itself cannot be resolved.
pub fn call_needs(
    index: &Index,
    path: &str,
    line: usize,
    column: Option<usize>,
) -> Result<Needs, Value> {
    let calls = calls_at(index, path, line, column);
    let call = match calls.as_slice() {
        [call] => *call,
        [] => {
            return Err(json!({"status": "not-found",
                "reason": format!("no recorded Java call at {path}:{line}{}",
                    column.map(|c| format!(":{c}")).unwrap_or_default())}));
        }
        many => {
            return Err(json!({"status": "ambiguous",
                "reason": "more than one call on this line; add its column",
                "alternatives": many.iter().map(|f| json!({"name": f.evidence.name,
                    "column": f.evidence.column, "call": f.evidence.target})).collect::<Vec<_>>()}));
        }
    };
    let receiver = index.receiver(call);
    let type_name = match &receiver.resolved {
        Resolved::Type(fqn) | Resolved::External(fqn) => fqn.rsplit('.').next().map(str::to_string),
        _ => None,
    };
    Ok(Needs {
        type_name,
        method: Some(call.evidence.name.clone()),
    })
}

/// Answer an implementation lookup over `index`: the declared method, the calls that reach it,
/// and the direct implementations a call could dispatch to.
pub fn report(index: &Index, entry: &Entry) -> Value {
    let mut out = json!({});
    // The declared method: from the qualified name, or from the call site's resolution.
    let declared: Result<(String, &Fact, Vec<String>), Value> = match entry {
        Entry::Method(wanted) => declared_method(index, wanted),
        Entry::Call { path, line, column } => {
            let calls = calls_at(index, path, *line, *column);
            match calls.as_slice() {
                [call] => {
                    let site = classify(index, call, None);
                    out["entry"] = site.clone();
                    match site["status"].as_str() {
                        Some("resolved") => {
                            let fqn = site["method"]["type"].as_str().unwrap_or("").to_string();
                            let id = site["method"]["declaration"]["id"].as_str().unwrap_or("");
                            index
                                .methods(&fqn, &call.evidence.name)
                                .into_iter()
                                .find(|m| m.fact.evidence.id == id)
                                .map(|m| (fqn, m.fact, m.parameters))
                                .ok_or_else(|| json!({"status": "not-found", "reason": "the resolved declaration is no longer loaded"}))
                        }
                        _ => Err(json!({"status": site["status"], "reason": site["reason"],
                            "alternatives": site["alternatives"]})),
                    }
                }
                [] => Err(json!({"status": "not-found",
                    "reason": format!("no recorded Java call at {path}:{line}")})),
                _ => Err(json!({"status": "ambiguous",
                    "reason": "more than one call on this line; add its column"})),
            }
        }
    };
    let (fqn, method, parameters) = match declared {
        Ok(found) => found,
        Err(outcome) => {
            out["status"] = outcome["status"].clone();
            out["reason"] = outcome["reason"].clone();
            if !outcome["alternatives"].is_null() {
                out["alternatives"] = outcome["alternatives"].clone();
            }
            out["dispatch"] = json!("not resolved");
            return out;
        }
    };
    out["status"] = json!("resolved");
    out["method"] = method_value(&fqn, method, &parameters);
    let declaration = &index.types[&fqn][0];
    out["method"]["owner"] = cite(&declaration.fact);
    // Supertypes of the declaring type outside the inspected sources: what they declare is
    // not followed.
    let mut limits = Vec::new();
    for fact in &index.sources[&declaration.fact.path].facts {
        let e = &fact.evidence;
        if matches!(e.kind.as_str(), "java:implements" | "java:extends")
            && index
                .owner(&fact.path, e)
                .is_some_and(|t| t.fact.evidence == declaration.fact.evidence)
        {
            let written = e.target.clone().unwrap_or_default();
            if let Resolved::External(_) | Resolved::Unresolved(_) =
                index.resolve(&fact.path, &written, e)
            {
                limits.push(json!({"supertype": written, "at": cite(fact),
                    "limit": "declared outside the inspected sources; methods it declares or a framework provides are not followed"}));
            }
        }
    }
    let (callers, excluded) = callers_of(index, &fqn, method);
    let mut counts: BTreeMap<String, u64> = BTreeMap::new();
    for site in &callers {
        *counts
            .entry(site["status"].as_str().unwrap_or("").to_string())
            .or_default() += 1;
    }
    out["callers"] = json!(callers);
    out["callerCounts"] = json!(counts);
    if !excluded.is_empty() {
        out["otherReceivers"] = json!(excluded);
    }
    let overridable = parameters_of(method.evidence.target.as_deref()).1;
    let subtypes = subtypes_of(index, declaration, &fqn, method, &parameters);
    let (implementations, without, unresolved_subtypes) = (
        subtypes.implementations,
        subtypes.without,
        subtypes.unresolved,
    );
    out["implementations"] = json!(implementations);
    out["dispatch"] = json!(if !overridable {
        "none: a private or static method is not overridden"
    } else if implementations.is_empty() {
        "zero known implementations"
    } else {
        "possible, by declared types only; not an observed execution"
    });
    if !without.is_empty() {
        out["subtypesWithoutDeclaration"] = json!(without);
    }
    if !unresolved_subtypes.is_empty() {
        out["unresolvedSubtypes"] = json!(unresolved_subtypes);
    }
    if !limits.is_empty() {
        out["limits"] = json!(limits);
    }
    if !index.complete(&fqn) {
        out["incomplete"] = json!("the declaring source was not read in detail");
    }
    out
}

/// Every recorded call of `method`, declared in `fqn`, in the sources read in detail, and the
/// count of calls of its name on other receiver types or overloads, by type.
fn callers_of(index: &Index, fqn: &str, method: &Fact) -> (Vec<Value>, BTreeMap<String, u64>) {
    let mut callers = Vec::new();
    let mut excluded: BTreeMap<String, u64> = BTreeMap::new();
    for source in index.sources.values().filter(|s| s.detailed) {
        for fact in &source.facts {
            let e = &fact.evidence;
            if e.name != method.evidence.name {
                continue;
            }
            let site = match e.kind.as_str() {
                "java:invokes-syntax" => classify(index, fact, Some((fqn, method))),
                "java:references-syntax" => json!({"status": "unresolved", "call": cite(fact),
                    "reason": "a method reference's receiver is not resolved"}),
                _ => continue,
            };
            if site["status"] == "other" {
                let other = site["receiver"]["type"].as_str().unwrap_or("unknown type");
                *excluded.entry(other.to_string()).or_default() += 1;
                continue;
            }
            callers.push(site);
        }
    }
    (callers, excluded)
}

/// A method's direct subtypes in the sources read in detail: those that declare it, those that
/// do not, and those whose supertype clause names the type without resolving to it.
struct Subtypes {
    implementations: Vec<Value>,
    without: Vec<Value>,
    unresolved: Vec<Value>,
}

/// Direct subtypes of `declaration`: classes and interfaces that name the type in `implements`
/// or `extends`, and anonymous classes of it, with their methods overriding `method`.
fn subtypes_of(
    index: &Index,
    declaration: &TypeDecl,
    fqn: &str,
    method: &Fact,
    parameters: &[String],
) -> Subtypes {
    let mut implementations = Vec::new();
    let mut without = Vec::new();
    let mut unresolved_subtypes = Vec::new();
    let overridable = parameters_of(method.evidence.target.as_deref()).1;
    for source in index.sources.values().filter(|s| s.detailed && overridable) {
        for fact in &source.facts {
            let e = &fact.evidence;
            let (subtype, clause) = match e.kind.as_str() {
                "java:implements" | "java:extends"
                    if erased(e.target.as_deref().unwrap_or("")) == declaration.name =>
                {
                    match index.owner(&fact.path, e) {
                        Some(owner) => (owner.clone(), fact),
                        None => continue,
                    }
                }
                "java:anonymous-type"
                    if erased(e.target.as_deref().unwrap_or("")) == declaration.name =>
                {
                    match source.types.iter().find(|t| t.fact.evidence == *e) {
                        Some(t) => (t.clone(), fact),
                        None => continue,
                    }
                }
                _ => continue,
            };
            let written = e.target.clone().unwrap_or_default();
            match index.resolve(&fact.path, &written, e) {
                Resolved::Type(resolved) if resolved == fqn => {}
                Resolved::Type(_) | Resolved::External(_) => continue,
                Resolved::Ambiguous(alternatives, reason) => {
                    unresolved_subtypes.push(json!({"type": subtype.fqn, "clause": cite(clause),
                        "reason": reason, "alternatives": alternatives}));
                    continue;
                }
                Resolved::Unresolved(reason) => {
                    unresolved_subtypes.push(json!({"type": subtype.fqn, "clause": cite(clause),
                        "reason": reason}));
                    continue;
                }
            }
            let relation = if subtype.anonymous {
                "anonymous"
            } else if e.kind == "java:implements" {
                "implements"
            } else {
                "extends"
            };
            let subtype_name = if subtype.anonymous {
                format!("anonymous {}", declaration.name)
            } else {
                subtype.fqn.clone()
            };
            // The subtype's own overriding methods of the same name and erased parameter types:
            // each constant body of an enum declares its own, so there may be several.
            let matching: Vec<&Fact> = source
                .facts
                .iter()
                .filter(|m| {
                    let me = &m.evidence;
                    let (theirs, overrides) = parameters_of(me.target.as_deref());
                    me.kind == "java:declares-method"
                        && me.name == method.evidence.name
                        && overrides
                        && index.owner(&m.path, me).map(|t| &t.fact.evidence)
                            == Some(&subtype.fact.evidence)
                        && same_parameters(&theirs, parameters)
                })
                .collect();
            if !matching.is_empty() {
                for m in matching {
                    implementations.push(json!({"type": subtype_name, "relation": relation,
                        "clause": cite(clause), "method": cite(m),
                        "signature": signature(&method.evidence.name, parameters)}));
                }
            } else {
                without.push(json!({"type": subtype_name, "relation": relation,
                    "clause": cite(clause),
                    "reason": "declares no method of this signature: it inherits one, is abstract, or a subtype of it declares one, which is not followed"}));
            }
        }
    }
    Subtypes {
        implementations,
        without,
        unresolved: unresolved_subtypes,
    }
}

/// The one declared method a qualified name names, or ambiguous or not-found with the reason.
fn declared_method<'a>(
    index: &'a Index,
    wanted: &Wanted,
) -> Result<(String, &'a Fact, Vec<String>), Value> {
    let types: Vec<&TypeDecl> = if let Some(declared) = index.types.get(&wanted.qualifier) {
        if declared.len() > 1 {
            return Err(json!({"status": "ambiguous",
                "reason": format!("{} is declared in more than one source", wanted.qualifier),
                "alternatives": declared.iter().map(|t| json!({"type": t.fqn, "declaration": cite(&t.fact)})).collect::<Vec<_>>()}));
        }
        declared.iter().collect()
    } else {
        let suffix = format!(".{}", wanted.qualifier);
        let mut found: Vec<&TypeDecl> = index
            .types
            .iter()
            .filter(|(fqn, _)| fqn.ends_with(&suffix) || **fqn == wanted.qualifier)
            .filter_map(|(_, declarations)| declarations.first())
            .collect();
        found.dedup_by(|a, b| a.fqn == b.fqn);
        found
    };
    let declaration = match types.as_slice() {
        [one] => *one,
        [] => {
            return Err(json!({"status": "not-found",
                "reason": format!("no type {} is declared in the inspected Java sources", wanted.qualifier)}));
        }
        many => {
            return Err(json!({"status": "ambiguous",
                "reason": format!("{} names more than one declared type; qualify it with its package", wanted.qualifier),
                "alternatives": many.iter().map(|t| json!({"type": t.fqn, "declaration": cite(&t.fact)})).collect::<Vec<_>>()}));
        }
    };
    // A type's own methods and those it inherits from supertypes in the sources: an inherited
    // one is answered with the type that declares it.
    let hierarchy = index.hierarchy(declaration);
    let overloads = index.members(&hierarchy, &wanted.name);
    let fqn = declaration.fqn.clone();
    let matching: Vec<&Member> = match &wanted.parameters {
        None => overloads.iter().collect(),
        Some(asked) => {
            let asked: Vec<String> = asked.iter().map(|p| erased(p)).collect();
            overloads
                .iter()
                .filter(|m| m.parameters.iter().map(|p| erased(p)).collect::<Vec<_>>() == asked)
                .collect()
        }
    };
    let value = |m: &&Member| method_value(&label(m.owner), m.fact, &m.parameters);
    match matching.as_slice() {
        [member] => Ok((
            member.owner.fqn.clone(),
            member.fact,
            member.parameters.clone(),
        )),
        [] => Err(json!({"status": "not-found",
            "reason": format!("{fqn} declares or inherits no method {}{}{}",
                wanted.name,
                wanted.parameters.as_ref().map(|p| format!("({})", p.join(","))).unwrap_or_default(),
                if hierarchy.open(Some(&wanted.name)).is_some() { " from the inspected sources; a supertype outside them may declare it" } else { "" }),
            "alternatives": overloads.iter().map(|m| value(&m)).collect::<Vec<_>>()})),
        many => Err(json!({"status": "ambiguous",
            "reason": format!("{fqn} has more than one {}; give its parameter types", wanted.name),
            "alternatives": many.iter().map(value).collect::<Vec<_>>()})),
    }
}

/// One call site: the declared method it reaches by its receiver's type, `ambiguous` with the
/// alternatives, `unresolved` with the reason, or `other` when its receiver is another type.
/// With `wanted`, a call resolved to another overload of the wanted type is `other` too.
fn classify(index: &Index, call: &Fact, wanted: Option<(&str, &Fact)>) -> Value {
    let receiver = index.receiver(call);
    let mut site = json!({"call": cite(call), "shape": call.evidence.target,
        "receiver": {"via": receiver.via}});
    if let Some(declaration) = &receiver.declaration {
        site["receiver"]["declaration"] = declaration.clone();
    }
    if let Some(container) = &call.evidence.container
        && let Some(owner) = index.sources[&call.path]
            .facts
            .iter()
            .find(|f| &f.evidence.id == container)
    {
        site["in"] = json!({"name": owner.evidence.name, "line": owner.evidence.line});
    }
    let fqn = match receiver.resolved {
        Resolved::Type(fqn) => fqn,
        Resolved::External(fqn) => {
            site["status"] = json!("other");
            site["receiver"]["type"] = json!(fqn);
            return site;
        }
        Resolved::Ambiguous(alternatives, reason) => {
            site["status"] = json!("ambiguous");
            site["reason"] = json!(format!("receiver type: {reason}"));
            site["alternatives"] = json!(alternatives);
            return site;
        }
        Resolved::Unresolved(reason) => {
            site["status"] = json!("unresolved");
            site["reason"] = json!(reason);
            return site;
        }
    };
    site["receiver"]["type"] = json!(fqn);
    let name = call.evidence.name.as_str();
    let Some(declaration) = index.declaration(&fqn) else {
        site["status"] = json!("unresolved");
        site["reason"] = json!(format!("{fqn} is declared in more than one source"));
        return site;
    };
    let hierarchy = index.hierarchy(declaration);
    // A call on another type, or on a supertype of the wanted one, reaches another declaration.
    if let Some((wanted, _)) = wanted
        && !hierarchy.types.iter().any(|(t, _)| t.fqn == wanted)
    {
        site["status"] = json!("other");
        return site;
    }
    let arguments = shape(&call.evidence).map(|(_, a)| a).unwrap_or_default();
    let overloads = index.members(&hierarchy, name);
    let open = hierarchy.open(Some(name));
    if overloads.is_empty() {
        if open.is_none() && OBJECT_METHODS.contains(&name) {
            site["status"] = json!("other");
            site["receiver"]["declaredBy"] = json!("java.lang.Object");
            return site;
        }
        site["status"] = json!("unresolved");
        site["reason"] = json!(if open.is_some() {
            format!(
                "{fqn} and its supertypes in the inspected sources declare no method {name}; a supertype outside them may"
            )
        } else {
            format!("{fqn} and its supertypes declare no method {name}")
        });
        return site;
    }
    let (selected, reason) = select(&overloads, &arguments, open.is_some());
    let values = |members: &[&Member]| -> Vec<Value> {
        members
            .iter()
            .map(|m| method_value(&label(m.owner), m.fact, &m.parameters))
            .collect()
    };
    match (selected.as_slice(), reason) {
        ([member], None)
            if open.is_some() && member.depth > 0 && member.owner.kind == "interface" =>
        {
            // A class outside the sources may implement the interface's method, and a class
            // method is chosen before an interface's.
            if let Some((_, method)) = wanted
                && member.fact.evidence.id != method.evidence.id
            {
                site["status"] = json!("other");
                return site;
            }
            site["status"] = json!("ambiguous");
            site["reason"] = json!(format!(
                "{} declares it, but a supertype of {fqn} outside the inspected sources may implement it",
                label(member.owner)
            ));
            site["alternatives"] = json!(values(&selected));
        }
        ([member], None) => {
            if let Some((_, method)) = wanted
                && member.fact.evidence.id != method.evidence.id
            {
                site["status"] = json!("other");
                site["receiver"]["overload"] = json!(signature(name, &member.parameters));
                return site;
            }
            site["status"] = json!("resolved");
            site["method"] = method_value(&label(member.owner), member.fact, &member.parameters);
            if member.depth > 0 {
                site["method"]["inherited"] = json!(true);
            }
        }
        ([], _) => {
            site["status"] = json!("unresolved");
            site["reason"] = json!(format!(
                "no overload of {fqn}.{name} accepts these arguments{}",
                if open.is_some() {
                    "; a supertype outside the inspected sources may declare one"
                } else {
                    ""
                }
            ));
            let all: Vec<&Member> = overloads.iter().collect();
            site["alternatives"] = json!(values(&all));
        }
        (many, reason) => {
            if let Some((_, method)) = wanted
                && !many
                    .iter()
                    .any(|m| m.fact.evidence.id == method.evidence.id)
            {
                site["status"] = json!("other");
                return site;
            }
            site["status"] = json!("ambiguous");
            site["reason"] = json!(reason);
            site["alternatives"] = json!(values(many));
        }
    }
    site
}

pub mod reach;

#[cfg(test)]
mod tests;
