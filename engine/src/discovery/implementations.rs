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

/// Comma-separated types split outside generic arguments; an empty list has no types.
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
}

#[derive(Debug, Default)]
struct Source {
    package: String,
    single: Vec<String>,
    on_demand: Vec<String>,
    types: Vec<TypeDecl>,
    detailed: bool,
    facts: Vec<Fact>,
}

/// Facts of the inspected Java sources: every source's package and type declarations, and
/// every fact of the sources loaded in detail.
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
            source.facts.push(fact);
        }
        let mut types: BTreeMap<String, Vec<TypeDecl>> = BTreeMap::new();
        let mut packages = BTreeSet::new();
        for source in sources.values_mut() {
            source.facts.sort_by_key(|f| {
                (
                    f.evidence.start_byte,
                    std::cmp::Reverse(f.evidence.end_byte),
                )
            });
            for fact in &source.facts {
                let e = &fact.evidence;
                match e.kind.as_str() {
                    "java:declares-package" => source.package = e.name.clone(),
                    "java:imports" => {
                        let target = e.target.clone().unwrap_or_default();
                        match target.strip_suffix(".*") {
                            Some(package) => source.on_demand.push(package.to_string()),
                            None => source.single.push(target),
                        }
                    }
                    _ => {}
                }
            }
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
                let declaration = TypeDecl {
                    fqn: fqn.clone(),
                    name,
                    fact: (*fact).clone(),
                    anonymous,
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

    /// Methods named `name` declared directly in the type `fqn`, in source order.
    fn methods(&self, fqn: &str, name: &str) -> Vec<Overload<'_>> {
        let mut found = Vec::new();
        for declaration in self.types.get(fqn).into_iter().flatten() {
            let path = &declaration.fact.path;
            for fact in &self.sources[path].facts {
                let e = &fact.evidence;
                if e.kind == "java:declares-method"
                    && e.name == name
                    && self.owner(path, e).map(|t| &t.fact.evidence)
                        == Some(&declaration.fact.evidence)
                {
                    found.push((fact, parameters_of(e.target.as_deref()).0));
                }
            }
        }
        found
    }

    /// Whether a declaration of the type names a supertype in `implements` or `extends`.
    fn inherits(&self, fqn: &str) -> bool {
        self.types
            .get(fqn)
            .into_iter()
            .flatten()
            .any(|declaration| {
                self.sources[&declaration.fact.path].facts.iter().any(|f| {
                    matches!(f.evidence.kind.as_str(), "java:implements" | "java:extends")
                        && self.owner(&f.path, &f.evidence).map(|t| &t.fact.evidence)
                            == Some(&declaration.fact.evidence)
                })
            })
    }

    /// Whether the type's declaring source is read in detail.
    fn detailed(&self, fqn: &str) -> bool {
        self.types
            .get(fqn)
            .into_iter()
            .flatten()
            .all(|t| self.sources[&t.fact.path].detailed)
    }
}

/// Common `java.lang` types, imported implicitly into every source.
const JAVA_LANG: &[&str] = &[
    "Boolean",
    "Byte",
    "CharSequence",
    "Character",
    "Class",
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

impl Index {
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
        let enclosing = self.owner(path, e);
        let this = |via| match enclosing {
            Some(t) if !t.anonymous => Receiver {
                resolved: Resolved::Type(t.fqn.clone()),
                via,
                declaration: Some(cite(&t.fact)),
            },
            Some(_) => unresolved(
                "the call is inside an anonymous class, whose own type has no name",
                via,
            ),
            None => unresolved("the call is outside any type declaration", via),
        };
        let Some(receiver) = receiver else {
            return this("implicit");
        };
        match receiver.as_str() {
            "?" => {
                return unresolved(
                    "the receiver is an expression whose type its syntax does not state",
                    "expression",
                );
            }
            "this" => return this("this"),
            "super" => {
                return unresolved(
                    "a super call reaches an inherited declaration, which is not followed",
                    "super",
                );
            }
            _ => {}
        }
        let (field_only, name) = match receiver.strip_prefix("this.") {
            Some(rest) if !rest.contains('.') => (true, rest),
            Some(_) => return unresolved("a field chain's type is not followed", "field"),
            None => (false, receiver.as_str()),
        };
        let typed = |fact: &Fact, via| {
            let written = fact.evidence.target.clone().unwrap_or_default();
            Receiver {
                resolved: self.resolve(path, &written, e),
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
            // Fields of the enclosing named types, innermost first; a record component is a
            // field of its record.
            let mut scope = enclosing;
            while let Some(owner) = scope {
                let field = facts.iter().find(|f| {
                    f.evidence.name == name
                        && match f.evidence.kind.as_str() {
                            "java:types-field" => {
                                self.owner(path, &f.evidence).map(|t| &t.fact.evidence)
                                    == Some(&owner.fact.evidence)
                            }
                            "java:types-parameter" => {
                                f.evidence.container.is_none()
                                    && self.owner(path, &f.evidence).map(|t| &t.fact.evidence)
                                        == Some(&owner.fact.evidence)
                            }
                            _ => false,
                        }
                });
                if let Some(field) = field {
                    return typed(field, "field");
                }
                if owner.anonymous {
                    return unresolved(
                        &format!("{name} is not declared here; an anonymous class may inherit it"),
                        "field",
                    );
                }
                scope = self.owner(path, &owner.fact.evidence);
            }
            if field_only {
                return unresolved(
                    &format!(
                        "this.{name} is not declared in the enclosing type; inherited fields are not followed"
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
                "{name} is not declared in the enclosing method or type; inherited fields are not followed"
            ),
            "none",
        )
    }
}

/// A declared method and its parameter types as written.
type Overload<'a> = (&'a Fact, Vec<String>);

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
    overloads: &'a [Overload<'a>],
    arguments: &[String],
    inherited: bool,
) -> (Vec<&'a Overload<'a>>, Option<String>) {
    let applicable = |varargs: bool| -> Vec<(&'a Overload<'a>, Vec<Pass>)> {
        overloads
            .iter()
            .filter_map(|overload| {
                let parameters = &overload.1;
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
        let reason = "a supertype of the receiver's type may declare another overload, which is not followed";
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
                                .find(|(f, _)| f.evidence.id == id)
                                .map(|(f, p)| (fqn, f, p))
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
    // Callers: every recorded call of the method's name in the sources read in detail.
    let mut callers = Vec::new();
    let mut excluded: BTreeMap<String, u64> = BTreeMap::new();
    let mut counts: BTreeMap<String, u64> = BTreeMap::new();
    for source in index.sources.values().filter(|s| s.detailed) {
        for fact in &source.facts {
            let e = &fact.evidence;
            if e.name != method.evidence.name {
                continue;
            }
            let site = match e.kind.as_str() {
                "java:invokes-syntax" => classify(index, fact, Some((&fqn, method))),
                "java:references-syntax" => json!({"status": "unresolved", "call": cite(fact),
                    "reason": "a method reference's receiver is not resolved"}),
                _ => continue,
            };
            let status = site["status"].as_str().unwrap_or("").to_string();
            if status == "other" {
                let other = site["receiver"]["type"].as_str().unwrap_or("unknown type");
                *excluded.entry(other.to_string()).or_default() += 1;
                continue;
            }
            *counts.entry(status).or_default() += 1;
            callers.push(site);
        }
    }
    out["callers"] = json!(callers);
    out["callerCounts"] = json!(counts);
    if !excluded.is_empty() {
        out["otherReceivers"] = json!(excluded);
    }
    // Direct subtypes: classes and interfaces that name the type in `implements` or
    // `extends`, and anonymous classes of it.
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
                        && same_parameters(&theirs, &parameters)
                })
                .collect();
            if !matching.is_empty() {
                for m in matching {
                    implementations.push(json!({"type": subtype_name, "relation": relation,
                        "clause": cite(clause), "method": cite(m),
                        "signature": signature(&method.evidence.name, &parameters)}));
                }
            } else {
                without.push(json!({"type": subtype_name, "relation": relation,
                    "clause": cite(clause),
                    "reason": "declares no method of this signature: it inherits one, is abstract, or a subtype of it declares one, which is not followed"}));
            }
        }
    }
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
    if !index.detailed(&fqn) {
        out["incomplete"] = json!("the declaring source was not read in detail");
    }
    out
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
    let fqn = declaration.fqn.clone();
    let overloads = index.methods(&fqn, &wanted.name);
    let matching: Vec<&(&Fact, Vec<String>)> = match &wanted.parameters {
        None => overloads.iter().collect(),
        Some(asked) => {
            let asked: Vec<String> = asked.iter().map(|p| erased(p)).collect();
            overloads
                .iter()
                .filter(|(_, ps)| ps.iter().map(|p| erased(p)).collect::<Vec<_>>() == asked)
                .collect()
        }
    };
    match matching.as_slice() {
        [(fact, parameters)] => Ok((fqn, *fact, parameters.clone())),
        [] => Err(json!({"status": "not-found",
            "reason": format!("{fqn} declares no method {}{}; inherited methods are not followed",
                wanted.name,
                wanted.parameters.as_ref().map(|p| format!("({})", p.join(","))).unwrap_or_default()),
            "alternatives": overloads.iter().map(|(f, p)| method_value(&fqn, f, p)).collect::<Vec<_>>()})),
        many => Err(json!({"status": "ambiguous",
            "reason": format!("{fqn} declares more than one {}; give its parameter types", wanted.name),
            "alternatives": many.iter().map(|(f, p)| method_value(&fqn, f, p)).collect::<Vec<_>>()})),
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
    if let Some((wanted, _)) = wanted
        && wanted != fqn
    {
        site["status"] = json!("other");
        return site;
    }
    let arguments = shape(&call.evidence).map(|(_, a)| a).unwrap_or_default();
    let overloads = index.methods(&fqn, &call.evidence.name);
    if overloads.is_empty() {
        site["status"] = json!("unresolved");
        site["reason"] = json!(format!(
            "{fqn} declares no method {}{}",
            call.evidence.name,
            if index.detailed(&fqn) {
                "; inherited methods are not followed"
            } else {
                " in the sources read"
            }
        ));
        return site;
    }
    let (selected, reason) = select(&overloads, &arguments, index.inherits(&fqn));
    match (selected.as_slice(), reason) {
        ([(fact, parameters)], None) => {
            if let Some((_, method)) = wanted
                && fact.evidence.id != method.evidence.id
            {
                site["status"] = json!("other");
                site["receiver"]["overload"] = json!(signature(&fact.evidence.name, parameters));
                return site;
            }
            site["status"] = json!("resolved");
            site["method"] = method_value(&fqn, fact, parameters);
        }
        ([], _) => {
            site["status"] = json!("unresolved");
            site["reason"] = json!(format!(
                "no overload of {fqn}.{} accepts these arguments{}",
                call.evidence.name,
                if index.inherits(&fqn) {
                    "; a supertype may declare one, which is not followed"
                } else {
                    ""
                }
            ));
            site["alternatives"] = json!(
                overloads
                    .iter()
                    .map(|(f, p)| method_value(&fqn, f, p))
                    .collect::<Vec<_>>()
            );
        }
        (many, reason) => {
            if let Some((_, method)) = wanted
                && !many
                    .iter()
                    .any(|(f, _)| f.evidence.id == method.evidence.id)
            {
                site["status"] = json!("other");
                return site;
            }
            site["status"] = json!("ambiguous");
            site["reason"] = json!(reason);
            site["alternatives"] = json!(
                many.iter()
                    .map(|(f, p)| method_value(&fqn, f, p))
                    .collect::<Vec<_>>()
            );
        }
    }
    site
}

#[cfg(test)]
mod tests;
