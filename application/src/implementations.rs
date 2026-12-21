//! `craft locate --implementations`: which declared Java method a call reaches and which direct
//! implementations it could dispatch to, from the refreshed Project Intelligence index. Every
//! cited span is checked against the file as it is now; a source that changed since it was
//! indexed, or one still pending, leaves the answer incomplete rather than guessed.
use crate::{failure::Failure, project};
use craft_engine::{
    contracts,
    discovery::implementations::{self, Entry, GLOBAL_KINDS, Index, Needs, reach},
    discovery::question,
};
use craft_platform::{providers::java, repository::read_source, state};
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;
use std::path::Path;
use std::time::{Duration, Instant};

/// Sources one lookup reads in detail; past it the answer says it is incomplete.
const MAX_DETAILED: usize = 2_000;
/// Rounds of loading supertype and receiver-type sources: one level of the hierarchy each.
const CONTEXT_ROUNDS: usize = 16;
const LOOKUP_WAIT: Duration = Duration::from_millis(400);
const EXCERPT_CHARS: usize = 160;

/// A call site `path/To.java:line[:column]`, or a method named with its type.
fn entry(value: &str) -> Result<Entry, Failure> {
    let mut parts = value.rsplitn(3, ':').collect::<Vec<_>>();
    parts.reverse();
    let number = |text: &str| text.parse::<usize>().ok().filter(|n| *n > 0);
    let call = match parts.as_slice() {
        [path, line] if path.ends_with(".java") => number(line).map(|line| (*path, line, None)),
        [path, line, column] if path.ends_with(".java") => number(line)
            .zip(number(column))
            .map(|(line, column)| (*path, line, Some(column))),
        _ => None,
    };
    match call {
        Some((path, line, column)) => Ok(Entry::Call {
            path: craft_engine::discovery::scope(&json!(path))?,
            line,
            column,
        }),
        None => Ok(Entry::Method(implementations::wanted(value)?)),
    }
}

/// Sources a lookup reads in detail, by the names it needs, and the context they need: the
/// sources declaring the supertypes and receiver types it follows.
struct Loader<'a> {
    store: &'a craft_platform::store::Store,
    index: Index,
    sources: Map<String, Value>,
    scopes: Vec<String>,
    /// Qualified names of every declared type, to keep a declaring source outside the scopes.
    declaring: Vec<(String, String)>,
    detailed: BTreeSet<String>,
    context: usize,
    truncated: bool,
    deadline: Option<Instant>,
}

impl Loader<'_> {
    fn read(&mut self, needs: &[Needs], paths: &[String]) -> Result<(), Failure> {
        let provider = java::PROVIDER;
        let mut wanted: BTreeSet<String> = paths.iter().cloned().collect();
        let mut types = BTreeSet::new();
        for need in needs {
            let mut naming = |kinds: &[&str], name: &Option<String>| -> Result<(), Failure> {
                if let Some(name) = name.as_deref().filter(|n| !n.is_empty()) {
                    let found =
                        self.store
                            .paths_naming(provider, kinds, &[name], MAX_DETAILED + 1)?;
                    self.truncated |= found.len() > MAX_DETAILED;
                    wanted.extend(found.into_iter().take(MAX_DETAILED));
                }
                Ok(())
            };
            naming(
                &[
                    "java:declares-type",
                    "java:implements",
                    "java:extends",
                    "java:anonymous-type",
                ],
                &need.type_name,
            )?;
            naming(
                &["java:invokes-syntax", "java:references-syntax"],
                &need.method,
            )?;
            types.extend(need.type_name.clone());
        }
        // Scopes narrow the callers and implementations reported, never a declaring type.
        let new: Vec<String> = wanted
            .into_iter()
            .filter(|path| !self.detailed.contains(path))
            .filter(|path| {
                paths.contains(path)
                    || question::within(path, &self.scopes)
                    || self
                        .declaring
                        .iter()
                        .any(|(p, name)| p == path && types.contains(name))
            })
            .collect();
        let room = MAX_DETAILED.saturating_sub(self.detailed.len());
        self.truncated |= new.len() > room;
        let new: Vec<String> = new.into_iter().take(room).collect();
        if !new.is_empty() {
            let (facts, more) = self.store.facts(provider, &[], Some(&new))?;
            self.sources.extend(more);
            self.index.detail(&new, facts);
            self.detailed.extend(new);
        }
        Ok(())
    }

    /// Load the sources declaring supertypes and receiver types the loaded sources follow,
    /// for calls of `names` (every call with `None`), one level of the hierarchy a round.
    fn follow(&mut self, names: Option<&BTreeSet<String>>) -> Result<(), Failure> {
        let needed = |index: &Index| -> BTreeSet<String> {
            match names {
                None => index.context_needed(None),
                Some(names) => names
                    .iter()
                    .flat_map(|name| index.context_needed(Some(name)))
                    .collect(),
            }
        };
        for _ in 0..CONTEXT_ROUNDS {
            let next: Vec<String> = needed(&self.index)
                .into_iter()
                .take(MAX_DETAILED.saturating_sub(self.context))
                .collect();
            if next.is_empty() {
                break;
            }
            self.context += next.len();
            let (facts, more) = self.store.facts(java::PROVIDER, &[], Some(&next))?;
            self.sources.extend(more);
            self.index.extend(facts);
        }
        self.truncated |= !needed(&self.index).is_empty();
        Ok(())
    }
}

impl reach::Load for Loader<'_> {
    fn index(&self) -> &Index {
        &self.index
    }

    fn ensure(&mut self, needs: &[Needs], paths: &[String]) -> Result<bool, String> {
        if self.deadline.is_some_and(|d| Instant::now() >= d) {
            return Ok(false);
        }
        self.read(needs, paths).map_err(|e| e.to_string())?;
        // A forward step follows every call of the sources it reads.
        let names: Option<BTreeSet<String>> = if needs.iter().any(|n| n.method.is_none()) {
            None
        } else {
            Some(needs.iter().filter_map(|n| n.method.clone()).collect())
        };
        self.follow(names.as_ref()).map_err(|e| e.to_string())?;
        Ok(true)
    }
}

/// The refreshed store, the scopes asked for and the lookup's entry.
struct Lookup {
    root: std::path::PathBuf,
    current: crate::evidence::Current,
    scopes: Vec<String>,
}

fn lookup(root: &Path, paths: &[String], refresh_ms: u64) -> Result<Lookup, Failure> {
    let mut scopes = Vec::new();
    for path in paths {
        scopes.push(craft_engine::discovery::scope(&json!(path))?);
    }
    if scopes.is_empty() || scopes.iter().any(|s| s == ".") {
        scopes = vec![".".into()];
    }
    let root = state::canonical_root(root)?;
    if !contracts::evidence_enabled(&project::configuration(&root)?)? {
        return Err(
            "the implementation lookup reads Project Intelligence, which this project turns off with evidence.enabled"
                .into(),
        );
    }
    let database = state::shared(&root, "intelligence", true)?.join("project.sqlite");
    let current =
        crate::evidence::current(&root, &database, LOOKUP_WAIT, refresh_ms, &mut |_, _| {})?;
    Ok(Lookup {
        root,
        current,
        scopes,
    })
}

fn loader<'a>(lookup: &'a Lookup, deadline: Option<Instant>) -> Result<Loader<'a>, Failure> {
    let store = &lookup.current.store;
    let (globals, sources) = store.facts(java::PROVIDER, GLOBAL_KINDS, None)?;
    let declaring = globals
        .iter()
        .filter(|f| f.evidence.kind == "java:declares-type")
        .map(|f| (f.path.clone(), f.evidence.name.clone()))
        .collect();
    Ok(Loader {
        store,
        index: Index::new(globals, Vec::new()),
        sources,
        scopes: lookup.scopes.clone(),
        declaring,
        detailed: BTreeSet::new(),
        context: 0,
        truncated: false,
        deadline,
    })
}

/// Check the answer's citations and state what it covers: Java sources the index has not
/// read in the scopes, cited sources that changed since, and the loading bounds reached.
fn cover(lookup: &Lookup, loader: &Loader, result: &mut Value) -> Result<bool, Failure> {
    let (mut pending, mut partial, mut failed) = (Vec::new(), Vec::new(), Vec::new());
    for (path, source_provider, outcome) in lookup.current.store.unextracted()? {
        if source_provider == java::PROVIDER && question::within(&path, &lookup.scopes) {
            match outcome.as_str() {
                "failed" => failed.push(path),
                "partial" => partial.push(path),
                _ => pending.push(path),
            }
        }
    }
    let stale = verify(&lookup.root, result, &loader.sources);
    let complete = pending.is_empty()
        && failed.is_empty()
        && partial.is_empty()
        && stale.is_empty()
        && !loader.truncated
        && result.get("incomplete").is_none();
    result["coverage"] = json!({
        "complete": complete,
        "detailedSources": loader.detailed.len(),
        "contextSources": loader.context,
        "pending": pending, "partial": partial, "failed": failed, "changed": stale,
        "truncated": loader.truncated,
        "inventoryComplete": lookup.current.refreshed["coverage"]["inventoryComplete"],
    });
    Ok(complete)
}

pub fn answer(
    root: &Path,
    value: &str,
    paths: &[String],
    refresh_ms: u64,
) -> Result<Value, Failure> {
    let entry = entry(value)?;
    let lookup = lookup(root, paths, refresh_ms)?;
    let mut loader = loader(&lookup, None)?;
    // Names to read in detail: the type and method asked for, or those of the call site.
    let needs = match &entry {
        Entry::Method(wanted) => implementations::needs(wanted),
        Entry::Call { path, line, column } => {
            loader.read(&[], std::slice::from_ref(path))?;
            match implementations::call_needs(&loader.index, path, *line, *column) {
                Ok(needs) => needs,
                // The report states why the call site is not resolved.
                Err(_) => Needs {
                    type_name: None,
                    method: None,
                },
            }
        }
    };
    let method = needs.method.clone();
    loader.read(std::slice::from_ref(&needs), &[])?;
    loader.follow(Some(&method.into_iter().collect()))?;
    let mut result = implementations::report(&loader.index, &entry);
    cover(&lookup, &loader, &mut result)?;
    result["question"] = json!({"ask": "implementations", "value": value, "scopes": lookup.scopes});
    Ok(result)
}

/// How far `craft locate --reach` walks unless asked otherwise.
pub const REACH_DEPTH: usize = 3;
pub const REACH_NODES: usize = 50;
pub const REACH_STEPS: usize = 200;
/// The time a walk reads the index for; past it the answer says it was interrupted.
const REACH_TIME: Duration = Duration::from_secs(20);

/// `craft locate --reach`: a bounded walk from one declared Java method over resolved calls
/// and possible dispatch, forward or in reverse.
pub fn reach(
    root: &Path,
    value: &str,
    direction: reach::Direction,
    limits: reach::Limits,
    paths: &[String],
    refresh_ms: u64,
) -> Result<Value, Failure> {
    let entry = entry(value)?;
    let lookup = lookup(root, paths, refresh_ms)?;
    let mut loader = loader(&lookup, Some(Instant::now() + REACH_TIME))?;
    let mut result = reach::walk(&mut loader, &entry, direction, limits)?;
    let complete = cover(&lookup, &loader, &mut result)?;
    // A walk cut short by a bound or by time answers a prefix, not every step.
    result["coverage"]["complete"] =
        json!(complete && result.get("truncated").is_none() && result.get("interrupted").is_none());
    result["question"] = json!({"ask": "reach", "value": value,
        "direction": direction.name(), "scopes": lookup.scopes});
    Ok(result)
}

/// Check every citation in `value` against its file as it is now, adding the cited line as
/// `excerpt`. Returns the cited sources that changed since they were indexed; their
/// citations are marked `stale`.
fn verify(root: &Path, value: &mut Value, sources: &Map<String, Value>) -> Vec<String> {
    let mut current = std::collections::BTreeMap::new();
    let mut stale = BTreeSet::new();
    walk(value, &mut |cite| {
        let Some(path) = cite["path"].as_str().map(str::to_string) else {
            return;
        };
        let content = current.entry(path.clone()).or_insert_with(|| {
            read_source(root, &path).ok().filter(|bytes| {
                sources[&path]["hash"].as_str() == Some(craft_engine::hash(bytes).as_str())
            })
        });
        let (start, end) = (
            cite["startByte"].as_u64().unwrap_or(0) as usize,
            cite["endByte"].as_u64().unwrap_or(0) as usize,
        );
        match content.as_ref().filter(|c| end <= c.len() && start < end) {
            Some(content) => {
                cite["excerpt"] = json!(craft_engine::values::line_excerpt(
                    content,
                    start,
                    EXCERPT_CHARS
                ));
            }
            None => {
                cite["stale"] = json!(true);
                stale.insert(path);
            }
        }
    });
    stale.into_iter().collect()
}

/// Visit every citation object: one with a path and a byte span.
fn walk(value: &mut Value, visit: &mut dyn FnMut(&mut Value)) {
    match value {
        Value::Object(map) => {
            if map.contains_key("path") && map.contains_key("startByte") {
                visit(value);
                return;
            }
            for child in map.values_mut() {
                walk(child, visit);
            }
        }
        Value::Array(items) => {
            for item in items {
                walk(item, visit);
            }
        }
        _ => {}
    }
}

fn at(cite: &Value) -> String {
    format!(
        "{}:{}",
        cite["path"].as_str().unwrap_or("?"),
        cite["line"].as_u64().unwrap_or(0)
    )
}

/// The answer as text: the declared method, its callers by status, then the possible
/// implementations and what was not followed.
pub fn text(result: &Value) -> String {
    let shown = crate::render::shown;
    let mut text = String::new();
    let coverage = &result["coverage"];
    let complete = coverage["complete"] == true;
    match result["status"].as_str() {
        Some("resolved") => {
            let method = &result["method"];
            text.push_str(&format!(
                "declared: {}.{} at {}\n",
                shown(&method["type"]),
                shown(&method["signature"]),
                at(&method["declaration"])
            ));
        }
        status => {
            text.push_str(&format!(
                "{}: {}\n",
                status.unwrap_or("unanswered"),
                shown(&result["reason"])
            ));
            for alternative in result["alternatives"].as_array().into_iter().flatten() {
                match alternative.get("declaration") {
                    Some(declaration) => text.push_str(&format!(
                        "  {}{} at {}\n",
                        alternative["type"].as_str().unwrap_or(""),
                        alternative["signature"]
                            .as_str()
                            .map(|s| format!(".{s}"))
                            .unwrap_or_default(),
                        at(declaration)
                    )),
                    None => text.push_str(&format!("  {}\n", shown(alternative))),
                }
            }
        }
    }
    if let Some(entry) = result.get("entry") {
        text.push_str(&format!(
            "from the call at {}: receiver by {}{}\n",
            at(&entry["call"]),
            shown(&entry["receiver"]["via"]),
            entry["receiver"]["declaration"]
                .as_object()
                .map(|_| format!(" declared at {}", at(&entry["receiver"]["declaration"])))
                .unwrap_or_default()
        ));
    }
    if result["status"] == "resolved" {
        let callers = result["callers"].as_array().map_or(&[][..], Vec::as_slice);
        text.push_str(&format!("callers: {}\n", callers.len()));
        for site in callers {
            text.push_str(&format!(
                "  {} {}{}{}\n",
                shown(&site["status"]),
                at(&site["call"]),
                site["in"]["name"]
                    .as_str()
                    .map(|n| format!(" in {n}"))
                    .unwrap_or_default(),
                site["reason"]
                    .as_str()
                    .map(|r| format!(": {r}"))
                    .unwrap_or_default()
            ));
        }
        if let Some(other) = result["otherReceivers"].as_object() {
            let other: Vec<String> = other
                .iter()
                .map(|(t, n)| format!("{t} {}", shown(n)))
                .collect();
            text.push_str(&format!(
                "same name, another receiver type or overload: {}\n",
                other.join(", ")
            ));
        }
        let implementations = result["implementations"]
            .as_array()
            .map_or(&[][..], Vec::as_slice);
        text.push_str(&format!(
            "implementations ({}): {}\n",
            shown(&result["dispatch"]),
            implementations.len()
        ));
        for found in implementations {
            text.push_str(&format!(
                "  {} {} at {}, clause at {}\n",
                shown(&found["type"]),
                shown(&found["relation"]),
                at(&found["method"]),
                at(&found["clause"])
            ));
        }
        for without in result["subtypesWithoutDeclaration"]
            .as_array()
            .into_iter()
            .flatten()
        {
            text.push_str(&format!(
                "  {} at {}: {}\n",
                shown(&without["type"]),
                at(&without["clause"]),
                shown(&without["reason"])
            ));
        }
        for unresolved in result["unresolvedSubtypes"]
            .as_array()
            .into_iter()
            .flatten()
        {
            text.push_str(&format!(
                "  possible subtype {} at {}: {}\n",
                shown(&unresolved["type"]),
                at(&unresolved["clause"]),
                shown(&unresolved["reason"])
            ));
        }
        for limit in result["limits"].as_array().into_iter().flatten() {
            text.push_str(&format!(
                "not followed: {} at {}: {}\n",
                shown(&limit["supertype"]),
                at(&limit["at"]),
                shown(&limit["limit"])
            ));
        }
    }
    if !complete {
        let mut gaps = Vec::new();
        for field in ["pending", "partial", "failed", "changed"] {
            let count = coverage[field].as_array().map_or(0, Vec::len);
            if count > 0 {
                gaps.push(format!("{field} {count}"));
            }
        }
        if coverage["truncated"] == true {
            gaps.push(format!("more than {MAX_DETAILED} sources"));
        }
        if let Some(incomplete) = result["incomplete"].as_str() {
            gaps.push(incomplete.to_string());
        }
        text.push_str(&format!(
            "incomplete: {}; not proof of absence\n",
            gaps.join(", ")
        ));
    }
    text
}

/// A walk as text: each step in the direction of the call with where it is written, then the
/// calls left open, where the walk stops and what it leaves out.
pub fn reach_text(result: &Value) -> String {
    let shown = crate::render::shown;
    let mut text = String::new();
    if result["status"] != "resolved" {
        text.push_str(&format!(
            "{}: {}\n",
            result["status"].as_str().unwrap_or("unanswered"),
            shown(&result["reason"])
        ));
        for alternative in result["alternatives"].as_array().into_iter().flatten() {
            match alternative.get("declaration") {
                Some(declaration) => text.push_str(&format!(
                    "  {}{} at {}\n",
                    alternative["type"].as_str().unwrap_or(""),
                    alternative["signature"]
                        .as_str()
                        .map(|s| format!(".{s}"))
                        .unwrap_or_default(),
                    at(declaration)
                )),
                None => text.push_str(&format!("  {}\n", shown(alternative))),
            }
        }
        return text;
    }
    let nodes = result["nodes"].as_array().map_or(&[][..], Vec::as_slice);
    let steps = result["steps"].as_array().map_or(&[][..], Vec::as_slice);
    text.push_str(&format!(
        "{} from {}: {} methods, {} steps; possible by declared types, not observed\n",
        shown(&result["direction"]),
        shown(&result["start"]),
        nodes.len(),
        steps.len()
    ));
    if let Some(declaration) = nodes.first().map(|n| &n["declaration"]) {
        text.push_str(&format!("declared at {}\n", at(declaration)));
    }
    for step in steps {
        text.push_str(&format!(
            "{} {} -{}-> {} at {}\n",
            step["depth"],
            shown(&step["from"]),
            shown(&step["kind"]),
            shown(&step["to"]),
            at(&step["at"])
        ));
    }
    for open in result["open"].as_array().into_iter().flatten() {
        let place = open
            .get("call")
            .or(open.get("clause"))
            .or(open.get("declaration"))
            .map(at)
            .unwrap_or_default();
        text.push_str(&format!(
            "open {} {} in {}: {}\n",
            shown(&open["status"]),
            place,
            shown(&open["at"]),
            shown(&open["reason"])
        ));
    }
    for boundary in result["boundaries"].as_array().into_iter().flatten() {
        let types = boundary["types"]
            .as_object()
            .map(|types| {
                let listed: Vec<String> = types.iter().map(|(t, n)| format!("{t} {n}")).collect();
                format!(" ({})", listed.join(", "))
            })
            .unwrap_or_default();
        text.push_str(&format!(
            "stops at {}: {}{types}\n",
            shown(&boundary["at"]),
            shown(&boundary["reason"])
        ));
    }
    if let Some(truncated) = result.get("truncated") {
        let unexpanded = truncated["unexpanded"]
            .as_array()
            .map(|u| {
                let names: Vec<String> = u.iter().map(shown).collect();
                format!("; not expanded: {}", names.join(", "))
            })
            .unwrap_or_default();
        text.push_str(&format!(
            "truncated at the {} limit {}{unexpanded}\n",
            shown(&truncated["reason"]),
            truncated["limit"]
        ));
    }
    if let Some(interrupted) = result.get("interrupted") {
        text.push_str(&format!("interrupted: {}\n", shown(interrupted)));
    }
    let coverage = &result["coverage"];
    let mut gaps = Vec::new();
    for field in ["pending", "partial", "failed", "changed"] {
        let count = coverage[field].as_array().map_or(0, Vec::len);
        if count > 0 {
            gaps.push(format!("{field} {count}"));
        }
    }
    if coverage["truncated"] == true {
        gaps.push(format!("more than {MAX_DETAILED} sources"));
    }
    if !gaps.is_empty() {
        text.push_str(&format!(
            "incomplete: {}; not proof of absence\n",
            gaps.join(", ")
        ));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_citation_of_a_changed_source_is_stale_and_named() {
        let root = std::env::temp_dir().join(format!("craft-impl-verify-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("A.java"), "class A { void f() {} }\n").unwrap();
        let current = craft_engine::hash(b"class A { void f() {} }\n");
        let sources: Map<String, Value> = [
            ("A.java".to_string(), json!({"hash": current})),
            ("B.java".to_string(), json!({"hash": "0".repeat(64)})),
        ]
        .into_iter()
        .collect();
        std::fs::write(root.join("B.java"), "class B {}\n").unwrap();
        let mut result = json!({"method": {"declaration":
            {"path": "A.java", "line": 1, "startByte": 10, "endByte": 21}},
            "callers": [{"call": {"path": "B.java", "line": 1, "startByte": 0, "endByte": 5}}]});
        let stale = verify(&root, &mut result, &sources);
        assert_eq!(stale, ["B.java"]);
        assert_eq!(result["callers"][0]["call"]["stale"], true);
        assert!(result["method"]["declaration"]["excerpt"].is_string());
        assert!(result["method"]["declaration"].get("stale").is_none());
        // A malformed or entry-style value is refused before any index is read.
        assert!(entry("Store").is_err());
        assert!(matches!(
            entry("src/A.java:3:9"),
            Ok(Entry::Call {
                line: 3,
                column: Some(9),
                ..
            })
        ));
        assert!(matches!(
            entry("a.b.Store.save(String)"),
            Ok(Entry::Method(_))
        ));
        let _ = std::fs::remove_dir_all(&root);
    }
}
