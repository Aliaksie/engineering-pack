//! Consumer standards: what the project declares "good" means, where it applies and how it
//! is kept. A declaration names a file, a folder or a known anchor; routing selects those
//! whose scope matches the work, and anchors with a deterministic check are verified without
//! a model. Declarations are the consumer's; nothing here reads or runs their content.
use crate::anchors::{self, Anchor, Input, Tier};
use crate::contracts::{LANGUAGES, LAYERS, kebab, relative_file};
use crate::routing::member;
use crate::safety::secrets::Declared;
use crate::values::object;
use serde_json::{Map, Value, json};

pub mod change;
pub mod kept;
pub mod rules;

pub use change::Change;

type Result<T = ()> = std::result::Result<T, String>;

pub const LEVELS: &[&str] = &["advise", "check", "review"];
const SOURCES: [&str; 3] = ["file", "folder", "anchor"];
const SCOPE: [&str; 5] = ["modules", "languages", "layers", "paths", "intents"];
/// How many standards a project declares; routes show only the matching ones.
const MAX_STANDARDS: usize = 64;
const MAX_CHECKLIST: usize = 16;
const MAX_TEXT: usize = 200;

fn text(value: Option<&Value>, label: &str) -> Result<Option<String>> {
    match value {
        None => Ok(None),
        Some(Value::String(text))
            if !text.trim().is_empty() && text.chars().count() <= MAX_TEXT =>
        {
            Ok(Some(text.clone()))
        }
        Some(_) => Err(format!(
            "{label} must be text of at most {MAX_TEXT} characters"
        )),
    }
}

fn names<'a>(value: Option<&'a Value>, label: &str) -> Result<Vec<&'a str>> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    let items = value
        .as_array()
        .filter(|items| !items.is_empty())
        .ok_or_else(|| format!("{label} must be a non-empty array"))?;
    items
        .iter()
        .map(|item| {
            item.as_str()
                .ok_or_else(|| format!("{label} entries must be text"))
        })
        .collect()
}

/// The declared source: exactly one of `file`, `folder` or `anchor`; a `review` with an
/// inline checklist needs none.
fn source(standard: &Map<String, Value>) -> Option<(&'static str, &Value)> {
    SOURCES
        .iter()
        .find_map(|kind| standard.get(*kind).map(|value| (*kind, value)))
}

/// The anchor a declaration names, as it resolves for the project.
fn anchor(settings: &Value, standard: &Value) -> Option<Anchor> {
    anchors::resolve(settings, standard["anchor"].as_str()?)
}

/// The level a declaration is kept at: as declared, else what its form implies. An anchor
/// with a check is checked, one with a checklist reviewed, any other advised.
pub fn level<'a>(settings: &Value, standard: &'a Value) -> &'a str {
    if let Some(level) = standard["level"].as_str() {
        return level;
    }
    if standard.get("run").is_some() || rules::is_rule(standard) {
        return "check";
    }
    if standard.get("checklist").is_some() {
        return "review";
    }
    match anchor(settings, standard) {
        Some(anchor) if anchor.check.is_some() => "check",
        Some(anchor) if !anchor.checklist.is_empty() => "review",
        _ => "advise",
    }
}

/// Validate a declaration's `scope` against the declared modules and routing intents;
/// `label` names the declaration in errors.
pub(crate) fn validate_scope(
    scope: &Value,
    label: &str,
    modules: &[&str],
    intents: &[&str],
) -> Result {
    let kind = label.split(' ').next().unwrap_or("declaration");
    let scope = object(scope, &SCOPE, &format!("{kind} scope"))?;
    for module in names(scope.get("modules"), "scope.modules")? {
        if !modules.contains(&module) {
            return Err(format!("{label}: unknown module {module}"));
        }
    }
    for (field, allowed) in [
        ("languages", LANGUAGES),
        ("layers", LAYERS),
        ("intents", intents),
    ] {
        for value in names(scope.get(field), &format!("scope.{field}"))? {
            if !allowed.contains(&value) {
                return Err(format!("{label}: unknown {field} value {value}"));
            }
        }
    }
    for path in names(scope.get("paths"), "scope.paths")? {
        relative_file(&json!(path.strip_suffix('/').unwrap_or(path)))
            .map_err(|error| format!("{label}: {error}"))?;
    }
    Ok(())
}

/// Validate `standards` against the declared module names and the routing intents.
pub fn validate(standards: &Value, modules: &[&str], intents: &[&str]) -> Result {
    let list = standards
        .as_array()
        .filter(|list| list.len() <= MAX_STANDARDS)
        .ok_or_else(|| format!("standards must be an array of at most {MAX_STANDARDS}"))?;
    let mut ids: Vec<&str> = Vec::new();
    for entry in list {
        let standard = object(
            entry,
            &[
                "id",
                "file",
                "folder",
                "anchor",
                "summary",
                "level",
                "scope",
                "run",
                "checklist",
                "when",
                "disabled",
                "match",
                "severity",
                "message",
            ],
            "standard",
        )?;
        let id = standard
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| kebab(id) && id.len() <= 64)
            .ok_or("standard id must be kebab-case")?;
        if ids.contains(&id) {
            return Err(format!("duplicate standard id: {id}"));
        }
        ids.push(id);
        // An entry that only removes the standard of this id an earlier layer declared.
        match standard.get("disabled") {
            None | Some(Value::Bool(false)) => {}
            Some(Value::Bool(true)) if standard.len() == 2 => continue,
            Some(Value::Bool(true)) => {
                return Err(format!("standard {id}: a disabled entry takes only its id"));
            }
            Some(_) => return Err(format!("standard {id}: disabled must be boolean")),
        }
        let sources = SOURCES
            .iter()
            .filter(|kind| standard.contains_key(**kind))
            .count();
        if sources > 1 {
            return Err(format!(
                "standard {id} names more than one of file, folder, anchor"
            ));
        }
        match source(standard) {
            Some(("anchor", name)) => {
                if !name.as_str().is_some_and(kebab) {
                    return Err(format!("standard {id}: anchor must be a kebab-case name"));
                }
            }
            Some((_, path)) => {
                relative_file(path).map_err(|error| format!("standard {id}: {error}"))?;
            }
            None if ["checklist", "run", "match"]
                .iter()
                .any(|field| standard.contains_key(*field)) => {}
            None => {
                return Err(format!(
                    "standard {id} needs a file, folder, anchor, run, checklist or match"
                ));
            }
        }
        text(standard.get("summary"), &format!("standard {id} summary"))?;
        rules::validate(id, standard)?;
        let level = match standard.get("level") {
            None => None,
            Some(level) => Some(
                level
                    .as_str()
                    .filter(|level| LEVELS.contains(level))
                    .ok_or_else(|| {
                        format!("standard {id} level must be advise, check or review")
                    })?,
            ),
        };
        if let Some(scope) = standard.get("scope") {
            validate_scope(scope, &format!("standard {id}"), modules, intents)?;
        }
        if let Some(run) = standard.get("run") {
            let run = object(
                run,
                &["command", "args", "cwd", "stage", "timeoutSeconds"],
                "standard run",
            )?;
            crate::checks::validate(run, &format!("standard {id} run"))?;
            if !run["command"]
                .as_str()
                .is_some_and(|c| !c.trim().is_empty())
            {
                return Err(format!("standard {id} run needs a command"));
            }
            if run.get("args").is_some() {
                names(run.get("args"), "run.args")?;
            }
            if let Some(cwd) = run.get("cwd") {
                relative_file(cwd).map_err(|error| format!("standard {id}: {error}"))?;
            }
        }
        if let Some(checklist) = standard.get("checklist") {
            let items = names(Some(checklist), "checklist")?;
            if items.len() > MAX_CHECKLIST
                || items
                    .iter()
                    .any(|item| item.trim().is_empty() || item.chars().count() > MAX_TEXT)
            {
                return Err(format!(
                    "standard {id} checklist takes 1..{MAX_CHECKLIST} items of at most {MAX_TEXT} characters"
                ));
            }
        }
        let when = names(standard.get("when"), "when")?;
        for (index, fact) in when.iter().enumerate() {
            if !change::FACTS.contains(fact) || when[..index].contains(fact) {
                return Err(format!(
                    "standard {id} when takes distinct facts among {}",
                    change::FACTS.join(", ")
                ));
            }
        }
        match level {
            Some("check")
                if !["run", "anchor", "match"]
                    .iter()
                    .any(|field| standard.contains_key(*field)) =>
            {
                return Err(format!(
                    "standard {id}: check needs an anchor, a run command or a match"
                ));
            }
            Some("review") if !standard.contains_key("checklist") && source(standard).is_none() => {
                return Err(format!(
                    "standard {id}: review needs a checklist or a source"
                ));
            }
            _ => {}
        }
    }
    Ok(())
}

/// Validate what needs the project's anchors: every named anchor resolves and is offered,
/// a declared `check` level has a check to run, and `anchors.disables` names known anchors.
pub fn validate_anchors(settings: &Value) -> Result {
    anchors::anchors().map_err(|error| format!("anchor overlay: {error}"))?;
    let offered = |name: &str, what: &str| -> Result<Anchor> {
        match anchors::resolve(settings, name) {
            None => Err(format!("{what}: unknown anchor {name}")),
            Some(anchor) if anchor.tier == Tier::Refused => Err(format!(
                "{what}: anchor {name} is not offered: {}",
                anchor.evidence.as_deref().unwrap_or_default()
            )),
            Some(anchor) => Ok(anchor),
        }
    };
    for standard in declared(settings) {
        let id = standard["id"].as_str().unwrap_or_default();
        if standard.get("when").is_some() && level(settings, standard) != "review" {
            return Err(format!(
                "standard {id}: when applies only to a review standard"
            ));
        }
        let Some(name) = standard["anchor"].as_str() else {
            continue;
        };
        let anchor = offered(name, &format!("standard {id}"))?;
        if standard["level"] == "check" && anchor.check.is_none() && standard.get("run").is_none() {
            return Err(format!(
                "standard {id}: anchor {name} has no check; use advise or review"
            ));
        }
    }
    for name in settings["anchors"]["disables"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        offered(name, "anchors.disables")?;
    }
    Ok(())
}

fn declared(settings: &Value) -> &[Value] {
    settings["standards"].as_array().map_or(&[], Vec::as_slice)
}

fn listed<'a>(standard: &'a Value, field: &str) -> Vec<&'a str> {
    standard["scope"][field]
        .as_array()
        .map(|items| items.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default()
}

fn prefix(path: &str) -> String {
    relative_file(&json!(path.strip_suffix('/').unwrap_or(path))).unwrap_or_default()
}

/// The intents a declaration applies to: declared, else its anchor's; empty is any.
fn intents(settings: &Value, standard: &Value) -> Vec<String> {
    let declared = listed(standard, "intents");
    if !declared.is_empty() {
        return declared.into_iter().map(str::to_owned).collect();
    }
    anchor(settings, standard)
        .map(|anchor| anchor.intents)
        .unwrap_or_default()
}

/// Requests that write documents or answers, not code.
pub const WRITES_NO_CODE: [&str; 4] = ["story", "explore", "plan", "locate"];

/// Whether a standard runs a command or checks commit messages.
fn gate(settings: &Value, standard: &Value) -> bool {
    standard.get("run").is_some()
        || anchor(settings, standard).and_then(|anchor| anchor.input())
            == Some(Input::CommitMessage)
}

/// What one route looked at: the facts a standard's scope is matched against.
pub struct Work<'a> {
    pub intent: &'a str,
    pub files: &'a [String],
    pub modules: &'a [Value],
    pub languages: &'a [Value],
    pub layers: &'a [Value],
}

/// Whether a declaration's `scope` (and its anchor's intents) covers `work`.
pub(crate) fn matches(settings: &Value, standard: &Value, work: &Work) -> bool {
    let intents = intents(settings, standard);
    if !intents.is_empty() && !intents.iter().any(|intent| intent == work.intent) {
        return false;
    }
    // A gate verifies changed files or a commit: a request that writes no code hears it at
    // the edit, with the files it covers, unless the standard names that kind of work.
    if work.files.is_empty()
        && intents.is_empty()
        && WRITES_NO_CODE.contains(&work.intent)
        && gate(settings, standard)
    {
        return false;
    }
    let overlap = |field: &str, values: &[Value]| {
        let wanted = listed(standard, field);
        wanted.is_empty()
            || values
                .iter()
                .any(|value| value.as_str().is_some_and(|v| wanted.contains(&v)))
    };
    if !overlap("languages", work.languages) || !overlap("layers", work.layers) {
        return false;
    }
    let modules = listed(standard, "modules");
    let paths = listed(standard, "paths");
    if modules.is_empty() && paths.is_empty() {
        return true;
    }
    // Without files a place-scoped standard is shown only for the kind of work it names:
    // requirements in `docs/requirements` matter to story work, a UI lint rule to no plan.
    if work.files.is_empty() {
        return !intents.is_empty();
    }
    let in_module = modules.is_empty()
        || work.modules.iter().any(|module| {
            module["name"]
                .as_str()
                .is_some_and(|name| modules.contains(&name))
        });
    let in_path = paths.is_empty()
        || work
            .files
            .iter()
            .any(|file| paths.iter().any(|path| member(file, &prefix(path))));
    in_module && in_path
}

/// The standards with a `run` command kept at `check` whose place covers `scope`, or every
/// one with `all`, in declaration order. Intents are left aside: a command verifies files,
/// whatever kind of work changed them.
pub fn commands<'a>(
    settings: &'a Value,
    scope: &crate::routing::Scope,
    all: bool,
) -> Vec<&'a Value> {
    declared(settings)
        .iter()
        .filter(|standard| standard.get("run").is_some() && level(settings, standard) == "check")
        .filter(|standard| all || covers(standard, scope))
        .collect()
}

/// Whether `scope` falls under a declaration's `scope`: languages, layers, modules and paths
/// each overlap where declared, and the scope names a file.
pub(crate) fn covers(standard: &Value, scope: &crate::routing::Scope) -> bool {
    let overlap = |field: &str, values: &[Value]| {
        let wanted = listed(standard, field);
        wanted.is_empty()
            || values
                .iter()
                .any(|value| value.as_str().is_some_and(|v| wanted.contains(&v)))
    };
    let modules = listed(standard, "modules");
    let paths = listed(standard, "paths");
    !scope.files.is_empty()
        && overlap("languages", &scope.languages)
        && overlap("layers", &scope.layers)
        && (modules.is_empty()
            || scope.modules.iter().any(|module| {
                module["name"]
                    .as_str()
                    .is_some_and(|name| modules.contains(&name))
            }))
        && (paths.is_empty()
            || scope
                .files
                .iter()
                .any(|file| paths.iter().any(|path| member(file, &prefix(path)))))
}

/// What a route shows for a standard: its handle, level and source, a one-line summary in
/// place of content, and content only where it is the thing to keep (a checklist, a command).
fn shown(settings: &Value, standard: &Value) -> Value {
    let mut entry = json!({"id": standard["id"], "level": level(settings, standard)});
    for kind in SOURCES {
        if let Some(value) = standard.get(kind) {
            entry[kind] = value.clone();
        }
    }
    let anchor = anchor(settings, standard);
    let summary = standard["summary"]
        .as_str()
        .or_else(|| anchor.as_ref().and_then(|anchor| anchor.summary.as_deref()));
    if let Some(summary) = summary {
        entry["summary"] = json!(summary);
    }
    for field in ["run", "checklist", "severity", "message"] {
        if let Some(value) = standard.get(field) {
            entry[field] = value.clone();
        }
    }
    if let Some(anchor) = anchor.filter(|anchor| !anchor.checklist.is_empty())
        && standard.get("checklist").is_none()
    {
        entry["checklist"] = json!(anchor.checklist);
    }
    entry
}

/// The declared standards a route's work falls under, in declaration order, then Craft's
/// defaults for the kind of work when the project turns them on.
pub fn select(settings: &Value, work: &Work) -> Vec<Value> {
    let mut selected: Vec<Value> = declared(settings)
        .iter()
        .filter(|standard| matches(settings, standard, work))
        .map(|standard| shown(settings, standard))
        .collect();
    if settings["anchors"]["defaults"] == true {
        selected.extend(defaults(settings, work.intent));
    }
    selected
}

/// The standards a review of a committed change checks: every declared standard whose place
/// covers the changed files, whatever its level, as a route shows it with its `when`
/// condition, then Craft's review defaults when the project turns them on. A standard named
/// only for kinds of work other than implementation and review is left out: the change is
/// code, and its condition is the reviewer's to judge from the diff.
pub fn for_review(settings: &Value, scope: &crate::routing::Scope) -> Vec<Value> {
    let mut selected: Vec<Value> = declared(settings)
        .iter()
        .filter(|standard| {
            let intents = intents(settings, standard);
            intents.is_empty()
                || intents
                    .iter()
                    .any(|intent| intent == "review" || intent == "implement")
        })
        .filter(|standard| covers(standard, scope))
        .map(|standard| {
            let mut entry = shown(settings, standard);
            if let Some(when) = standard.get("when") {
                entry["when"] = when.clone();
            }
            entry
        })
        .collect();
    if settings["anchors"]["defaults"] == true && !scope.files.is_empty() {
        // A declared standard may take an anchor's id for another source; the project's wins.
        for default in defaults(settings, "review") {
            if !selected.iter().any(|shown| shown["id"] == default["id"]) {
                selected.push(default);
            }
        }
    }
    selected
}

/// The declared `review` standards a change falls under, as a route shows them: what the
/// stop summary asks to be checked before the work is reported done. A standard with `when`
/// is listed only when one changed file in its scope holds one of those facts; `facts` gives
/// each changed file's.
pub fn reviewed(
    settings: &Value,
    intent: &str,
    scope: &crate::routing::Scope,
    facts: &[(String, Vec<&str>)],
) -> Vec<Value> {
    let work = Work {
        intent,
        files: &scope.files,
        modules: &scope.modules,
        languages: &scope.languages,
        layers: &scope.layers,
    };
    let holds = |standard: &Value| {
        let Some(when) = standard["when"].as_array() else {
            return true;
        };
        facts.iter().any(|(file, held)| {
            held.iter().any(|fact| when.iter().any(|w| w == fact))
                && crate::routing::scope(settings, &[json!(file)]).is_ok_and(|one| {
                    matches(
                        settings,
                        standard,
                        &Work {
                            intent,
                            files: &one.files,
                            modules: &one.modules,
                            languages: &one.languages,
                            layers: &one.layers,
                        },
                    )
                })
        })
    };
    declared(settings)
        .iter()
        .filter(|standard| level(settings, standard) == "review")
        .filter(|standard| matches(settings, standard, &work))
        .filter(|standard| holds(standard))
        .map(|standard| shown(settings, standard))
        .collect()
}

/// Every declared `review` standard for `intent` without a `when`, whatever files it covers:
/// those that may apply to a change whose files are not all known.
pub fn reviews(settings: &Value, intent: &str) -> Vec<Value> {
    declared(settings)
        .iter()
        .filter(|standard| level(settings, standard) == "review" && standard["when"].is_null())
        .filter(|standard| {
            let intents = intents(settings, standard);
            intents.is_empty() || intents.iter().any(|known| known == intent)
        })
        .map(|standard| shown(settings, standard))
        .collect()
}

/// The facts the declared `review` standards' `when` conditions name, so a stop computes
/// only those.
pub fn conditions(settings: &Value) -> Vec<&str> {
    let mut named: Vec<&str> = declared(settings)
        .iter()
        .filter(|standard| level(settings, standard) == "review")
        .flat_map(|standard| standard["when"].as_array().into_iter().flatten())
        .filter_map(Value::as_str)
        .collect();
    named.sort_unstable();
    named.dedup();
    named
}

/// The standards a delegated task's owned scope falls under, for its worker brief: the task's
/// files and owned paths (each up to its first wildcard segment) as the files of `implement`
/// work, so the worker hears the same names a route there shows.
pub fn for_task(settings: &Value, task: &Value) -> Vec<Value> {
    let owned = task["scope"]["paths"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|path| {
            path.split('/')
                .take_while(|segment| !segment.contains('*'))
                .collect::<Vec<_>>()
                .join("/")
        });
    let files: Vec<Value> = task["files"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .chain(owned)
        .filter(|file| !file.is_empty())
        .map(Value::from)
        .collect();
    if files.is_empty() {
        return Vec::new();
    }
    let Ok(scope) = crate::routing::scope(settings, &files) else {
        return Vec::new();
    };
    select(
        settings,
        &Work {
            intent: "implement",
            files: &scope.files,
            modules: &scope.modules,
            languages: &scope.languages,
            layers: &scope.layers,
        },
    )
}

/// The standards a worker the host spawns hears: those of the delegating session's scope.
/// That is the work the session established (`intent` over the files it was routed to), then
/// the files and owned scope of the task bound to the session, once each by id. Hosts do not pass
/// the delegated prompt, so the worker gets the names its parent was shown, nothing guessed.
pub fn delegated(
    settings: &Value,
    intent: Option<&str>,
    files: &[Value],
    task: Option<&Value>,
) -> Vec<Value> {
    let mut selected = Vec::new();
    if let Some(intent) = intent
        && let Ok(scope) = crate::routing::scope(settings, files)
    {
        selected = select(
            settings,
            &Work {
                intent,
                files: &scope.files,
                modules: &scope.modules,
                languages: &scope.languages,
                layers: &scope.layers,
            },
        );
    }
    for standard in task
        .map(|task| for_task(settings, task))
        .unwrap_or_default()
    {
        if !selected.iter().any(|shown| shown["id"] == standard["id"]) {
            selected.push(standard);
        }
    }
    selected
}

/// The standards a resumed task keeps after compaction: the `check` and `review` standards
/// of the session's scope, as [`delegated`] selects them. Adherence to rules decays after
/// compaction and returns when they are restated; advised standards return with routing.
pub fn pinned(
    settings: &Value,
    intent: Option<&str>,
    files: &[Value],
    task: Option<&Value>,
) -> Vec<Value> {
    delegated(settings, intent, files, task)
        .into_iter()
        .filter(|standard| matches!(standard["level"].as_str(), Some("check" | "review")))
        .collect()
}

/// Whether the stop summary is on: unless `routing.stopReview` is false.
pub fn stop_review(settings: &Value) -> bool {
    settings["routing"]["stopReview"] != false
}

/// Whether a worker the host starts gets the delegating scope's standards: unless
/// `routing.workerStandards` is false.
pub fn worker_standards(settings: &Value) -> bool {
    settings["routing"]["workerStandards"] != false
}

/// Whether new debt markers are reported: only when `routing.debtMarkers` is true.
pub fn debt_markers(settings: &Value) -> bool {
    settings["routing"]["debtMarkers"] == true
}

/// Whether test changes that weaken what a suite checks are reported: unless
/// `routing.testHonesty` is false.
pub fn test_honesty(settings: &Value) -> bool {
    settings["routing"]["testHonesty"] != false
}

/// Whether a stop has anything to review here: the summary is on and the project reports
/// weakened tests or debt markers, declares a `review` standard or a rule, checks module
/// dependencies or checks written files against an anchor. Otherwise a stop reads no Git
/// state at all.
pub fn stop_relevant(settings: &Value) -> bool {
    stop_review(settings)
        && (test_honesty(settings)
            || debt_markers(settings)
            || declared(settings)
                .iter()
                .any(|standard| level(settings, standard) == "review")
            || !checked(settings, Input::Imports).is_empty()
            || !checked(settings, Input::File).is_empty()
            || !rules::declared(settings).is_empty())
}

/// Craft's anchors for `intent`, advised and never checked. The project's own word wins: a
/// declared standard for this kind of work replaces them all, and an anchor the project
/// disables or already names is not added. A project catalog entry with the id supplies its
/// summary.
fn defaults(settings: &Value, intent: &str) -> Vec<Value> {
    let declared = declared(settings);
    if declared
        .iter()
        .any(|standard| intents(settings, standard).iter().any(|i| i == intent))
    {
        return Vec::new();
    }
    let excluded: Vec<&str> = settings["anchors"]["disables"]
        .as_array()
        .into_iter()
        .flatten()
        .chain(declared.iter().map(|standard| &standard["anchor"]))
        .filter_map(Value::as_str)
        .map(anchors::canonical)
        .collect();
    anchors::anchors()
        .unwrap_or_default()
        .iter()
        .filter(|anchor| anchor.defaults.iter().any(|i| i == intent))
        .filter(|anchor| !excluded.contains(&anchor.id.as_str()))
        .filter_map(|anchor| anchors::resolve(settings, &anchor.id))
        .filter(|anchor| anchor.tier != Tier::Refused)
        .map(|anchor| {
            let mut entry = json!({
                "id": anchor.id,
                "level": "advise",
                "anchor": anchor.id,
                "default": true,
            });
            if let Some(summary) = anchor.summary {
                entry["summary"] = json!(summary);
            }
            entry
        })
        .collect()
}

/// Whether the project keeps its anchor checks on: on unless `routing.standardChecks` is false.
pub fn checks_enabled(settings: &Value) -> bool {
    settings["routing"]["standardChecks"] != false
}

/// Whether `file` is one an anchor reads by default: a named file anywhere, or an extension.
fn default_target(anchor: &Anchor, file: &str) -> bool {
    let name = file.rsplit('/').next().unwrap_or(file);
    anchor.targets.iter().any(|target| {
        if target.starts_with('.') {
            name.ends_with(target.as_str())
        } else {
            name == target
        }
    })
}

/// One anchor check a standard asks for.
#[derive(Debug, PartialEq, Eq)]
pub struct Check<'a> {
    pub standard: &'a str,
    /// The anchor as declared.
    pub anchor: &'a str,
    /// The deterministic check it runs.
    pub check: String,
}

/// The checked standards whose anchor has a check reading `input`, with the anchor.
fn checked(settings: &Value, input: Input) -> Vec<(&Value, Anchor)> {
    if !checks_enabled(settings) {
        return Vec::new();
    }
    declared(settings)
        .iter()
        .filter(|standard| level(settings, standard) == "check")
        .filter_map(|standard| {
            let anchor = anchor(settings, standard)?;
            (anchor.input() == Some(input)).then_some((standard, anchor))
        })
        .collect()
}

fn planned<'a>(standard: &'a Value, anchor: Anchor) -> Check<'a> {
    Check {
        standard: standard["id"].as_str().unwrap_or_default(),
        anchor: standard["anchor"].as_str().unwrap_or_default(),
        check: anchor.check.unwrap_or_default(),
    }
}

/// The anchor checks that read `file` after it is written: the anchor's default targets,
/// or the files a declared `scope.paths` selects. A path that names the file selects it
/// whatever it is called. A folder selects the anchor's default targets inside it, and every
/// file inside it for an anchor that has none: a changelog format held to a folder is not
/// held to the folder's other documents. A file that commonly holds secrets, or that a
/// layer declared one, is never read for a check: a finding could quote its content.
pub fn file_checks<'a>(settings: &'a Value, file: &str) -> Vec<Check<'a>> {
    if Declared::of(settings).secret_file(file) {
        return Vec::new();
    }
    checked(settings, Input::File)
        .into_iter()
        .filter(|(standard, anchor)| {
            let paths = listed(standard, "paths");
            if paths.is_empty() {
                return default_target(anchor, file);
            }
            let named = anchor.targets.is_empty() || default_target(anchor, file);
            paths
                .iter()
                .map(|path| prefix(path))
                .any(|path| file == path || (named && member(file, &path)))
        })
        .map(|(standard, anchor)| planned(standard, anchor))
        .collect()
}

/// The module-dependency checks for a source file just written: standards whose anchor
/// reads imports, narrowed by a declared `scope.paths`. Whether the file's module is checked
/// at all is decided with the imports, in `dependency_verdicts`.
pub fn import_checks<'a>(settings: &'a Value, file: &str) -> Vec<Check<'a>> {
    if Declared::of(settings).secret_file(file) {
        return Vec::new();
    }
    checked(settings, Input::Imports)
        .into_iter()
        .filter(|(standard, _)| {
            let paths = listed(standard, "paths");
            paths.is_empty() || paths.iter().any(|path| member(file, &prefix(path)))
        })
        .map(|(standard, anchor)| planned(standard, anchor))
        .collect()
}

/// One import a written source file adds, as the application resolved it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Import {
    /// 1-based.
    pub line: usize,
    /// The import as written.
    pub target: String,
    /// The project-relative file or directory it names; `None` when it is not resolvable
    /// (a third-party package, an alias, an unsupported language), which is never a finding.
    pub resolved: Option<String>,
}

/// The one declared module that owns `path`, or `None` when none or several (equally long
/// paths) do.
fn owner(settings: &Value, path: &str) -> Option<Value> {
    let mut owners = crate::routing::matching_modules(settings, &[path.to_owned()]);
    (owners.len() == 1).then(|| owners.remove(0))
}

/// Whether `file` lies in exactly one declared module that declares `dependsOn`, so the
/// imports it adds are worth resolving.
pub fn guards_dependencies(settings: &Value, file: &str) -> bool {
    owner(settings, file).is_some_and(|module| module["dependsOn"].is_array())
}

/// Results of `checks` over the imports `file` adds: an import whose resolved path lies in
/// another declared module that the file's module does not list in `dependsOn`. A module
/// without an explicit `dependsOn` is not checked, so partial declarations stay quiet.
pub fn dependency_verdicts(
    settings: &Value,
    checks: &[Check],
    file: &str,
    imports: &[Import],
) -> Vec<Value> {
    let Some(module) = owner(settings, file) else {
        return Vec::new();
    };
    let Some(allowed) = module.get("dependsOn").and_then(Value::as_array) else {
        return Vec::new();
    };
    let name = module["name"].as_str().unwrap_or_default();
    let mut findings = Vec::new();
    for import in imports {
        let Some(target) = import
            .resolved
            .as_deref()
            .and_then(|path| owner(settings, path))
        else {
            continue;
        };
        let other = target["name"].as_str().unwrap_or_default();
        if other == name || allowed.iter().any(|item| item == other) {
            continue;
        }
        findings.push(json!({
            "rule": "undeclared-dependency",
            "line": import.line,
            "message": format!(
                "imports {} from module {other}; module {name} does not declare dependsOn {other}",
                import.target
            ),
        }));
    }
    if findings.is_empty() {
        return Vec::new();
    }
    checks
        .iter()
        .map(|planned| {
            json!({
                "standard": planned.standard,
                "anchor": planned.anchor,
                "findings": findings,
            })
        })
        .collect()
}

/// The anchor checks for a commit message.
pub fn commit_checks(settings: &Value) -> Vec<Check<'_>> {
    checked(settings, Input::CommitMessage)
        .into_iter()
        .map(|(standard, anchor)| planned(standard, anchor))
        .collect()
}

/// One simple command of a shell command line.
#[derive(Default)]
struct Segment {
    text: String,
    /// Whether it runs only after the one before it succeeded: joined to it by `&&`.
    joined: bool,
    bound: Bound,
}

/// What a parenthesis outside quotes did just before a [`Segment`].
#[derive(Default, PartialEq)]
enum Bound {
    #[default]
    None,
    /// `(`, `$(` or `((`: what follows changes no directory or variable outside it.
    Opened,
    Closed,
}

impl Segment {
    fn after(bound: Bound) -> Self {
        Self {
            bound,
            ..Self::default()
        }
    }
}

/// The simple commands of a shell command line, each with how it follows the one before it:
/// split at the newlines, `;`, `&`, `|` and parentheses outside quotes, without comments or
/// the bodies of here-documents, which are data. A here-document whose delimiter never comes
/// is read as commands after all, so text misread as one cannot hide a command.
fn segments(command: &str) -> Vec<Segment> {
    let mut segments = vec![Segment::default()];
    // Here-document delimiters opened on the current line, and whether `<<-` strips tabs.
    let mut pending: Vec<(String, bool)> = Vec::new();
    let mut chars = command.chars().peekable();
    let (mut single, mut double, mut ansi) = (false, false, false);
    // Open `((` arithmetic, where `<<` shifts.
    let mut arithmetic = 0usize;
    while let Some(c) = chars.next() {
        let current = &mut segments.last_mut().expect("one segment at least").text;
        if single || ansi {
            current.push(c);
            if ansi && c == '\\' {
                current.extend(chars.next());
            } else if c == '\'' {
                (single, ansi) = (false, false);
            }
            continue;
        }
        match c {
            '\\' => {
                current.push(c);
                current.extend(chars.next());
            }
            '"' => {
                double = !double;
                current.push(c);
            }
            _ if double => current.push(c),
            '$' if chars.peek() == Some(&'\'') => {
                chars.next();
                ansi = true;
                current.push_str("$'");
            }
            '\'' => {
                single = true;
                current.push(c);
            }
            '#' if current.is_empty() || current.ends_with(char::is_whitespace) => {
                while chars.next_if(|c| *c != '\n').is_some() {}
            }
            '<' if arithmetic == 0 && chars.peek() == Some(&'<') => {
                chars.next();
                if chars.peek() == Some(&'<') {
                    // A here-string: its word is on this line.
                    chars.next();
                    current.push_str("<<<");
                    continue;
                }
                let strip = chars.next_if_eq(&'-').is_some();
                while chars.next_if(|c| *c == ' ' || *c == '\t').is_some() {}
                let mut word = String::new();
                while let Some(c) = chars.next_if(|c| !c.is_whitespace() && !";&|()<>".contains(*c))
                {
                    if !matches!(c, '\'' | '"' | '\\') {
                        word.push(c);
                    }
                }
                if word.starts_with(|c: char| c.is_alphabetic() || c == '_') {
                    pending.push((word, strip));
                }
            }
            '\n' => {
                segments.push(Segment::default());
                // The lines after it up to each delimiter are the here-documents' bodies.
                for (delimiter, strip) in std::mem::take(&mut pending) {
                    let mut body = String::new();
                    loop {
                        let mut line = String::new();
                        while let Some(c) = chars.next_if(|c| *c != '\n') {
                            line.push(c);
                        }
                        let ended = chars.next().is_none();
                        let word = line.trim_end_matches('\r');
                        let word = if strip {
                            word.trim_start_matches('\t')
                        } else {
                            word
                        };
                        if word == delimiter {
                            break;
                        }
                        body.push_str(&line);
                        body.push('\n');
                        if ended {
                            segments.extend(self::segments(&body).into_iter().map(|segment| {
                                Segment {
                                    joined: false,
                                    ..segment
                                }
                            }));
                            break;
                        }
                    }
                }
            }
            '(' => {
                if chars.next_if_eq(&'(').is_some() {
                    arithmetic += 1;
                }
                segments.push(Segment::after(Bound::Opened));
            }
            ')' => {
                if arithmetic > 0 && chars.next_if_eq(&')').is_some() {
                    arithmetic -= 1;
                }
                segments.push(Segment::after(Bound::Closed));
            }
            '&' if chars.next_if_eq(&'&').is_some() => segments.push(Segment {
                joined: true,
                ..Segment::default()
            }),
            ';' | '&' | '|' => segments.push(Segment::default()),
            _ => current.push(c),
        }
    }
    segments
}

/// The words of one simple command, quotes kept: white space inside quotes, or escaped, is
/// part of its word, as in `git -C "/work tree" commit`.
fn words(text: &str) -> Vec<&str> {
    let mut words = Vec::new();
    let (mut start, mut quote, mut escaped) = (None, None, false);
    for (at, c) in text.char_indices() {
        if quote.is_none() && !escaped && c.is_whitespace() {
            words.extend(start.take().map(|from| &text[from..at]));
            continue;
        }
        start.get_or_insert(at);
        if escaped {
            escaped = false;
        } else if quote == Some(c) {
            quote = None;
        } else if c == '\\' && quote != Some('\'') {
            escaped = true;
        } else if quote.is_none() && (c == '"' || c == '\'') {
            quote = Some(c);
        }
    }
    words.extend(start.map(|from| &text[from..]));
    words
}

/// Whether a shell command runs `git commit`: in any simple command of it, `git` with its
/// global options (`-C <dir>`, `-c <key=value>`, flags) then `commit`. Text in quotes or in a
/// here-document only names it.
pub fn commits(command: &str) -> bool {
    !commit_directories(command, &|_| None).is_empty()
}

/// Where one `git commit` of a shell command runs, relative to the command's own directory.
#[derive(Debug, PartialEq)]
pub enum CommitDirectory {
    /// The directory changes before it, in order (`cd`, `pushd`, `git -C`): an absolute one
    /// replaces the directory before it. None: the command's own directory.
    Changes(Vec<String>),
    /// A change of directory that cannot be read from the text: a variable neither `env` nor
    /// one plain assignment of the command names, `cd -`, `popd`, or parentheses that do not
    /// pair up.
    Unknown,
}

/// One `git commit` of a shell command, or another `git` call [`git_directories`] looks for.
#[derive(Debug, PartialEq)]
pub struct Commit {
    pub directory: CommitDirectory,
    /// Whether it runs only after `craft check` passed at the commit stage or later, in the
    /// same directory: `craft check --stage commit && git commit` commits checked files.
    pub checked: bool,
}

/// Each `git commit` in `command`, in order. `env` resolves a variable the command does not
/// set itself, such as a scratch directory the host names. A directory or variable set in a
/// subshell ends with it.
pub fn commit_directories(command: &str, env: &dyn Fn(&str) -> Option<String>) -> Vec<Commit> {
    git_directories(command, env, &|subcommand, _| subcommand == "commit")
}

/// Each `git` call in `command` that `wanted` accepts by its subcommand and the words after
/// it, with where it runs, read as [`commit_directories`] reads a commit.
pub fn git_directories(
    command: &str,
    env: &dyn Fn(&str) -> Option<String>,
    wanted: &dyn Fn(&str, &[&str]) -> bool,
) -> Vec<Commit> {
    directories(command, env, "git", wanted)
}

/// Each call of `program` in `command` that `wanted` accepts, as [`git_directories`] does.
pub fn directories(
    command: &str,
    env: &dyn Fn(&str) -> Option<String>,
    program: &str,
    wanted: &dyn Fn(&str, &[&str]) -> bool,
) -> Vec<Commit> {
    let mut directory = Some(Vec::new());
    let mut names = Names {
        command,
        env,
        assigned: Vec::new(),
    };
    let mut outer = Vec::new();
    let mut found = Vec::new();
    let mut checked = false;
    for segment in segments(command) {
        match segment.bound {
            Bound::None => {}
            Bound::Opened => outer.push((directory.clone(), names.assigned.clone())),
            Bound::Closed => {
                (directory, names.assigned) = outer.pop().unwrap_or_default();
            }
        }
        checked &= segment.joined;
        names.assign(&segment.text);
        // The segment's command word, after environment assignments: `echo git commit`
        // only prints.
        let mut words = words(&segment.text)
            .into_iter()
            .skip_while(|word| word.contains('=') && !word.starts_with('-'));
        let Some(first) = words.next() else {
            checked = false;
            continue;
        };
        if first == "craft" || first.ends_with("/craft") || first.ends_with("/craft.exe") {
            let args: Vec<&str> = words.collect();
            checked = commit_check(&args);
            continue;
        }
        match first {
            "cd" | "pushd" | "popd" => {
                checked = false;
                let target = words.find(|word| !word.starts_with('-') || *word == "-");
                let target = target
                    .filter(|_| first != "popd")
                    .and_then(|word| literal_directory(word, &names));
                directory = match (directory, target) {
                    (Some(mut changes), Some(target)) => {
                        changes.push(target);
                        Some(changes)
                    }
                    _ => None,
                };
            }
            _ if first.rsplit('/').next() == Some(program) => {
                let mut options = Some(Vec::new());
                while let Some(next) = words.next() {
                    match next {
                        "-C" => {
                            let target = words
                                .next()
                                .and_then(|word| literal_directory(word, &names));
                            options = options.zip(target).map(|(mut changes, target)| {
                                changes.push(target);
                                changes
                            });
                        }
                        "-c" | "--git-dir" | "--work-tree" => {
                            words.next();
                        }
                        "-R" | "--repo" if program != "git" => {
                            words.next();
                        }
                        flag if flag.starts_with('-') => {}
                        subcommand if wanted(subcommand, &words.clone().collect::<Vec<_>>()) => {
                            let moved = options.as_ref().is_none_or(|o| !o.is_empty());
                            let directory = match (&directory, options) {
                                (Some(changes), Some(options)) => CommitDirectory::Changes(
                                    changes.iter().cloned().chain(options).collect(),
                                ),
                                _ => CommitDirectory::Unknown,
                            };
                            found.push(Commit {
                                directory,
                                checked: checked && !moved,
                            });
                            break;
                        }
                        _ => break,
                    }
                }
            }
            _ => {}
        }
    }
    found
}

/// Whether `craft` with `args` runs the declared checks of the commit stage or a later one
/// on every changed file of the project in the current directory, and so fails when one
/// does not pass.
fn commit_check(args: &[&str]) -> bool {
    if args.first() != Some(&"check") {
        return false;
    }
    let mut args = args[1..].iter();
    while let Some(arg) = args.next() {
        match *arg {
            "--stage" => {
                if !matches!(args.next(), Some(&("commit" | "pr" | "ci"))) {
                    return false;
                }
            }
            "--session" | "--base" => {
                args.next();
            }
            "--json" | "--verbose" | "--all" => {}
            _ => return false,
        }
    }
    true
}

/// The variables a directory word of `command` may name.
struct Names<'a> {
    command: &'a str,
    env: &'a dyn Fn(&str) -> Option<String>,
    /// What the command assigned so far, where the text says the value.
    assigned: Vec<(String, String)>,
}

impl Names<'_> {
    /// How often the command's text assigns `name`, wherever it does.
    fn assignments(&self, name: &str) -> usize {
        self.command
            .match_indices(name)
            .filter(|(at, _)| {
                let rest = &self.command[at + name.len()..];
                (rest.starts_with('=') || rest.starts_with("+="))
                    && !self.command[..*at]
                        .ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
            })
            .count()
    }

    /// Keep the values of a segment that only assigns, such as `S=/scratch/repo`. A name
    /// assigned more than once, as in two branches, keeps none.
    fn assign(&mut self, segment: &str) {
        let words = words(segment);
        let words = words.strip_prefix(&["export"]).unwrap_or(&words);
        let pairs: Option<Vec<(&str, &str)>> =
            words.iter().map(|word| word.split_once('=')).collect();
        for (name, value) in pairs.unwrap_or_default() {
            if !name.is_empty()
                && self.assignments(name) == 1
                && let Some(value) = literal_directory(value, self)
            {
                self.assigned.push((name.to_owned(), value));
            }
        }
    }

    fn value(&self, name: &str) -> Option<String> {
        match self.assigned.iter().find(|(assigned, _)| assigned == name) {
            Some((_, value)) => Some(value.clone()),
            None if self.assignments(name) > 0 => None,
            None => (self.env)(name),
        }
    }
}

/// A directory word as a path: quotes removed, `~` and `$NAME` or `${NAME}` resolved through
/// `names`. Anything else that expands, or `-`, reads as None.
fn literal_directory(word: &str, names: &Names) -> Option<String> {
    let single = word.starts_with('\'');
    let quoted = word.starts_with(['\'', '"']);
    let word = match word.as_bytes() {
        [quote @ (b'"' | b'\''), .., last] if quote == last && word.len() > 1 => {
            &word[1..word.len() - 1]
        }
        [b'"' | b'\'', ..] => return None,
        _ => word,
    };
    // In single quotes `$` and `~` are literal; such a path is rare enough to stay unread.
    if single && word.contains(['$', '~']) {
        return None;
    }
    // Unquoted, a backslash escapes the next character; quoted, it is part of a Windows path.
    if word.is_empty()
        || word == "-"
        || word.contains(['`', '*', '?', '[', '\'', '"'])
        || (!quoted && word.contains('\\'))
    {
        return None;
    }
    let mut out = String::new();
    let mut rest = word;
    if let Some(after) = rest.strip_prefix('~') {
        if !(after.is_empty() || after.starts_with('/')) {
            return None;
        }
        out.push_str(&names.value("HOME")?);
        rest = after;
    }
    while let Some(at) = rest.find('$') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let (name, next) = match after.strip_prefix('{') {
            Some(inner) => {
                let end = inner.find('}')?;
                (&inner[..end], &inner[end + 1..])
            }
            None => {
                let end = after
                    .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .unwrap_or(after.len());
                (&after[..end], &after[end..])
            }
        };
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return None;
        }
        out.push_str(&names.value(name)?);
        rest = next;
    }
    out.push_str(rest);
    Some(out)
}

/// The result of running `checks` over `text`: only failing standards, each with findings.
pub fn verdicts(checks: &[Check], text: &str, path: Option<&str>) -> Vec<Value> {
    checks
        .iter()
        .filter_map(|planned| {
            let findings = anchors::checks::check(&planned.check, text, path);
            (!findings.is_empty()).then(|| {
                json!({
                    "standard": planned.standard,
                    "anchor": planned.anchor,
                    "findings": findings.iter().map(|f| {
                        let mut finding = json!({"rule": f.rule, "message": f.message});
                        if let Some(line) = f.line {
                            finding["line"] = json!(line);
                        }
                        finding
                    }).collect::<Vec<_>>(),
                })
            })
        })
        .collect()
}

#[cfg(test)]
mod tests;
