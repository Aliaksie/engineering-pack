//! Guidance selection as observed use-case steps: the route plan and its measured context.
use crate::failure::Failure;
use crate::telemetry::{Operation, Recorder};
use craft_engine::routing::explain;
use craft_engine::{context, routing};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

/// The route with its `routing.completed` operation and `guidance.selected` observations.
pub(crate) fn route(
    settings: &Value,
    request: &routing::Request,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Result<Value, Failure> {
    let operation = recorder.start("routing.completed", Some(parent));
    let result = routing::route(settings, request);
    let (attributes, failure) = match &result {
        Ok(plan) => {
            let catalog = routing::catalog::catalog()?;
            let known = routing::catalog::skills(catalog);
            // Route skills are already unique.
            let skills = plan["skills"].as_array().map_or(&[][..], Vec::as_slice);
            for skill in skills.iter().take(32) {
                let mut attributes = Map::from_iter([("skill".to_string(), skill.clone())]);
                // The route's one next step, which a hint no longer names for a package skill.
                if *skill == plan["next"] {
                    attributes.insert("workflow".to_string(), json!(true));
                }
                recorder.observe("guidance.selected", attributes, &operation, &known);
            }
            let attributes = Map::from_iter([
                ("intent".to_string(), plan["intent"].clone()),
                (
                    "capabilityClass".to_string(),
                    plan["capability"]["class"].clone(),
                ),
                ("selectedSkills".to_string(), json!(skills.len())),
            ]);
            (attributes, None)
        }
        Err(_) => (Map::new(), Some("OPERATION_FAILED")),
    };
    recorder.complete(operation, attributes, failure);
    Ok(result?)
}

/// Each step of `plan` with the path of its reference in the installed package `roots`, and
/// `paths` from each of its references to its file, so a model opens one in one read whatever
/// layout the host installed. A reference with no such file keeps its logical name.
pub(crate) fn locate_guidance(plan: &mut Value, roots: &[PathBuf]) {
    if roots.is_empty() {
        return;
    }
    let locate = |reference: &str| {
        craft_platform::guidance::locate(roots, reference).map(|path| json!(path.to_string_lossy()))
    };
    if let Some(steps) = plan.get_mut("steps").and_then(Value::as_array_mut) {
        for step in steps {
            if let Some(path) = step["reference"].as_str().and_then(locate) {
                step["path"] = path;
            }
        }
    }
    let paths: Map<String, Value> = plan["references"]
        .as_array()
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .filter_map(Value::as_str)
        .filter_map(|reference| Some((reference.to_string(), locate(reference)?)))
        .collect();
    if !paths.is_empty() {
        plan["paths"] = Value::Object(paths);
    }
}

/// The roots of the packages installed beside the bundle whose hook runs, if any.
pub(crate) fn hook_package_roots() -> Vec<PathBuf> {
    std::env::var_os(crate::PACKAGE_ROOT)
        .filter(|root| !root.is_empty())
        .and_then(|root| std::fs::canonicalize(root).ok())
        .and_then(|root| craft_platform::host_install::package_roots(&root))
        .unwrap_or_default()
}

/// Selected guidance files for `plan` in the verified `bundles`, observed as `context.observed`.
pub(crate) fn report(
    plan: &Value,
    bundles: &[String],
    budget: Option<&Value>,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Result<Value, Failure> {
    let operation = recorder.start("context.observed", Some(parent));
    let result = (|| -> Result<Value, Failure> {
        let requests = context::requests(plan)?;
        let (entries, missing) = craft_platform::guidance::measure(bundles, &requests)?;
        let budget = budget.map(context::budget).transpose()?;
        Ok(context::summary(entries, missing, budget))
    })();
    let (attributes, failure) = match &result {
        Ok(report) => {
            let totals = &report["totals"];
            let attributes = Map::from_iter([
                ("guidanceFiles".to_string(), totals["files"].clone()),
                ("guidanceBytes".to_string(), totals["bytes"].clone()),
                (
                    "estimatedTokens".to_string(),
                    totals["estimatedTokens"].clone(),
                ),
            ]);
            (attributes, None)
        }
        Err(error) => (Map::new(), Some(error.code("CONTEXT_UNAVAILABLE"))),
    };
    recorder.complete(operation, attributes, failure);
    result
}

/// How large a SKILL.md copy is read to name and compare it.
const COPY_BYTES: usize = 256 * 1024;

/// The skill folders `host` reads, each with its scope: the project's, then the user's.
fn skill_folders(root: &Path, host: &str) -> Vec<(PathBuf, String, &'static str)> {
    let mut folders: Vec<(PathBuf, String, &'static str)> = craft_engine::skills::folders(host)
        .into_iter()
        .map(|folder| (root.join(folder), folder.to_string(), "project"))
        .collect();
    let home = std::env::home_dir();
    for folder in craft_engine::skills::user_folders(host) {
        if let (Some(home), Some(rest)) = (&home, folder.strip_prefix("~/")) {
            folders.push((home.join(rest), folder.to_string(), "user"));
        }
    }
    folders
}

/// The route's explanation: where each standard, safety entry and skill came from, with the
/// skill copies `host` reads under their names and, from `bundles`, the installed package
/// skills they are compared with. Only SKILL.md files are read; nothing is run or installed.
pub(crate) fn explained(
    settings: &Value,
    plan: &Value,
    root: &Path,
    host: &str,
    history: &Map<String, Value>,
    bundles: &[String],
) -> Value {
    let named = explain::named(plan);
    let named: Vec<&str> = named.iter().filter_map(Value::as_str).collect();
    let mut names: Vec<String> = Vec::new();
    for skill in &named {
        for name in explain::folder_names(skill, host) {
            if !names.contains(&name) {
                names.push(name);
            }
        }
    }
    let mut copies = Vec::new();
    for (folder, shown, scope) in skill_folders(root, host) {
        for name in &names {
            let Some(bytes) = craft_platform::documents::skill_copy(&folder, name, COPY_BYTES)
            else {
                continue;
            };
            copies.push(explain::Copy {
                path: format!("{shown}/{name}"),
                scope,
                name: craft_engine::skills::front_matter_name(&String::from_utf8_lossy(&bytes)),
                digest: Some(craft_engine::hash(&bytes)),
            });
        }
    }
    let requests: Vec<context::Request> = named
        .iter()
        .filter(|skill| !craft_engine::skills::consumer(skill))
        .map(|skill| context::Request {
            target: skill.to_string(),
            selected_by: "explain".into(),
        })
        .collect();
    let mut packaged = Map::new();
    if !bundles.is_empty()
        && !requests.is_empty()
        && let Ok((entries, _)) = craft_platform::guidance::measure(bundles, &requests)
    {
        for entry in entries {
            if let (Some(target), Some(digest)) = (entry["target"].as_str(), entry.get("sha256")) {
                packaged.insert(target.to_string(), digest.clone());
            }
        }
    }
    let facts = explain::Facts {
        host,
        history,
        copies: &copies,
        packaged: &packaged,
    };
    explain::explain(settings, plan, &facts)
}
