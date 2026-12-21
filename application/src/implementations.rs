//! `craft locate --implementations`: which declared Java method a call reaches and which direct
//! implementations it could dispatch to, from the refreshed Project Intelligence index. Every
//! cited span is checked against the file as it is now; a source that changed since it was
//! indexed, or one still pending, leaves the answer incomplete rather than guessed.
use crate::{evidence::budget::Budget, failure::Failure, project};
use craft_engine::{
    contracts,
    discovery::implementations::{self, Entry, GLOBAL_KINDS, Index, Needs},
    discovery::question,
};
use craft_platform::{
    providers::java,
    repository::{database_guard_within, read_source},
    state,
    store::Store,
};
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;
use std::path::Path;

/// Sources one lookup reads in detail; past it the answer says it is incomplete.
const MAX_DETAILED: usize = 2_000;
/// Rounds of loading supertype and receiver-type sources: one level of the hierarchy each.
const CONTEXT_ROUNDS: usize = 16;
const LOOKUP_WAIT: std::time::Duration = std::time::Duration::from_millis(400);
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

pub fn answer(
    root: &Path,
    value: &str,
    paths: &[String],
    refresh_ms: u64,
) -> Result<Value, Failure> {
    let entry = entry(value)?;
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
    let _guard = database_guard_within(&database, LOOKUP_WAIT)?;
    let mut store = Store::open(&database)?;
    let mut budget = Budget::from_input(&json!({"maxDurationMs": refresh_ms}))?;
    let refreshed = crate::evidence::refresh(&root, &mut store, &mut budget, &mut |_, _| {})?;
    let provider = java::PROVIDER;
    let (globals, mut sources) = store.facts(provider, GLOBAL_KINDS, None)?;
    // Names to read in detail: the type and method asked for, or those of the call site.
    let needs = match &entry {
        Entry::Method(wanted) => implementations::needs(wanted),
        Entry::Call { path, line, column } => {
            let (facts, more) = store.facts(provider, &[], Some(std::slice::from_ref(path)))?;
            sources.extend(more);
            let index = Index::new(globals.clone(), facts);
            match implementations::call_needs(&index, path, *line, *column) {
                Ok(needs) => needs,
                // The report states why the call site is not resolved.
                Err(_) => Needs {
                    type_name: None,
                    method: None,
                },
            }
        }
    };
    let mut detailed = BTreeSet::new();
    if let Entry::Call { path, .. } = &entry {
        detailed.insert(path.clone());
    }
    let mut truncated = false;
    let mut read = |kinds: &[&str], name: &Option<String>| -> Result<(), Failure> {
        if let Some(name) = name.as_deref().filter(|n| !n.is_empty()) {
            let found = store.paths_naming(provider, kinds, &[name], MAX_DETAILED + 1)?;
            truncated |= found.len() > MAX_DETAILED;
            detailed.extend(found.into_iter().take(MAX_DETAILED));
        }
        Ok(())
    };
    read(
        &[
            "java:declares-type",
            "java:implements",
            "java:extends",
            "java:anonymous-type",
        ],
        &needs.type_name,
    )?;
    read(
        &["java:invokes-syntax", "java:references-syntax"],
        &needs.method,
    )?;
    // Scopes narrow the callers and implementations reported, never the declaring type.
    let declaring = |path: &String| {
        globals
            .iter()
            .any(|f| &f.path == path && Some(&f.evidence.name) == needs.type_name.as_ref())
    };
    let detailed: Vec<String> = detailed
        .into_iter()
        .filter(|path| question::within(path, &scopes) || declaring(path))
        .collect();
    let (facts, more) = store.facts(provider, &[], Some(&detailed))?;
    sources.extend(more);
    let mut index = Index::new(globals, facts);
    // Context: the sources declaring supertypes and receiver types the answer follows, read
    // but not reported, until nothing more is needed or the bound is reached.
    let mut context = 0;
    for _ in 0..CONTEXT_ROUNDS {
        let needed: Vec<String> = index
            .context_needed(needs.method.as_deref())
            .into_iter()
            .take(MAX_DETAILED.saturating_sub(context))
            .collect();
        if needed.is_empty() {
            break;
        }
        context += needed.len();
        let (facts, more) = store.facts(provider, &[], Some(&needed))?;
        sources.extend(more);
        index.extend(facts);
    }
    truncated |= !index.context_needed(needs.method.as_deref()).is_empty();
    let mut result = implementations::report(&index, &entry);
    // Coverage: Java sources the index has not read, and cited sources that changed since.
    let mut pending = Vec::new();
    let mut partial = Vec::new();
    let mut failed = Vec::new();
    for (path, source_provider, outcome) in store.unextracted()? {
        if source_provider == provider && question::within(&path, &scopes) {
            match outcome.as_str() {
                "failed" => failed.push(path),
                "partial" => partial.push(path),
                _ => pending.push(path),
            }
        }
    }
    let stale = verify(&root, &mut result, &sources);
    let complete = pending.is_empty()
        && failed.is_empty()
        && partial.is_empty()
        && stale.is_empty()
        && !truncated
        && result.get("incomplete").is_none();
    result["coverage"] = json!({
        "complete": complete,
        "detailedSources": detailed.len(),
        "contextSources": context,
        "pending": pending, "partial": partial, "failed": failed, "changed": stale,
        "truncated": truncated,
        "inventoryComplete": refreshed["coverage"]["inventoryComplete"],
    });
    result["question"] = json!({"ask": "implementations", "value": value, "scopes": scopes});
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
