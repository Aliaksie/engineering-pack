//! Decisions and the resume view: what a session needs to continue its work after its
//! context was compacted, or in a new session that adopted its task. Decisions belong to the
//! bound task, or to the session while none is bound and move to the task bound next. Records
//! only; nothing here judges evidence or renews authorization.
use crate::values::{js_length, text, truthy};
use serde_json::{Map, Value, json};

type Result<T = ()> = std::result::Result<T, String>;

/// Decisions one task keeps; recording more is refused rather than silently dropping one.
pub const DECISIONS: usize = 32;
/// Rejected alternatives per decision.
const REJECTED: usize = 4;
/// Current decisions and recent steps a resume view lists.
const SHOWN_DECISIONS: usize = 8;
const SHOWN_STEPS: usize = 8;
/// Serialized bytes of a resume view; steps, then the oldest decisions, give way first.
pub const RESUME_BYTES: usize = 4096;
const BY: &[&str] = &["user", "agent"];
const FIELDS: &[&str] = &["text", "why", "rejected", "by", "supersedes"];
/// How the session's first change of the repository was observed.
const VIA: &[&str] = &["edit", "shell"];

/// Record one decision `{text, why?, rejected?, by, supersedes?}` on the task state at
/// `at`; returns the stored decision. A superseded decision stays, marked, so the record
/// shows what changed.
pub fn decide(state: &mut Value, input: &Value, at: &str) -> Result<Value> {
    if !truthy(&state["taskRecord"]) {
        return Err("task-decide requires task-start for this session and task".into());
    }
    push(state, input, at)
}

/// An empty session record: decisions recorded while no task is bound, and the session's
/// implicit task once its first change of the repository was observed.
pub fn empty_session() -> Value {
    json!({"formatVersion": 1, "decisions": []})
}

/// Record one decision on the session record while no task is bound; the same shape and
/// limits as a task's decisions.
pub fn decide_unbound(record: &mut Value, input: &Value, at: &str) -> Result<Value> {
    push(record, input, at)
}

/// Mark the session's implicit task: its first observed change of the repository, `via` an
/// edit or a shell command, naming the first file. Only the first change counts; returns
/// whether this one started it.
pub fn implicit(record: &mut Value, file: &str, via: &str, at: &str) -> Result<bool> {
    if !VIA.contains(&via) {
        return Err(format!("an implicit task starts by {}", VIA.join(" or ")));
    }
    if record.get("implicit").is_some_and(|i| !i.is_null()) {
        return Ok(false);
    }
    let record = record
        .as_object_mut()
        .ok_or("invalid session decisions record")?;
    let mut first = Map::from_iter([
        ("at".to_string(), json!(at)),
        ("via".to_string(), json!(via)),
    ]);
    if !file.is_empty() {
        first.insert("file".into(), json!(file));
    }
    record.insert("implicit".into(), Value::Object(first));
    Ok(true)
}

/// Move the session's decisions into the task state bound now, in their order: ids continue
/// the task's numbering and references between them follow. All or none: when the task
/// cannot hold them all, none move and the count left is returned, so no decision is
/// dropped or split from the one it supersedes. Returns `(carried, left)`.
pub fn carry(record: &mut Value, state: &mut Value) -> Result<(usize, usize)> {
    if !truthy(&state["taskRecord"]) {
        return Err("decisions are carried into a started task".into());
    }
    let pending = record["decisions"].as_array().cloned().unwrap_or_default();
    if pending.is_empty() {
        return Ok((0, 0));
    }
    let existing = state["decisions"].as_array().map_or(0, Vec::len);
    if existing + pending.len() > DECISIONS {
        return Ok((0, pending.len()));
    }
    let renamed: Map<String, Value> = pending
        .iter()
        .enumerate()
        .filter_map(|(n, d)| {
            let id = d["id"].as_str()?;
            Some((id.to_string(), json!(format!("d{}", existing + n + 1))))
        })
        .collect();
    let rename = |value: &mut Value| {
        if let Some(new) = value.as_str().and_then(|id| renamed.get(id)) {
            *value = new.clone();
        }
    };
    let decisions = state
        .as_object_mut()
        .ok_or("invalid session state")?
        .entry("decisions")
        .or_insert_with(|| json!([]))
        .as_array_mut()
        .ok_or("invalid task decisions")?;
    for mut decision in pending.iter().cloned() {
        for key in ["id", "supersedes", "supersededBy"] {
            if let Some(value) = decision.get_mut(key) {
                rename(value);
            }
        }
        decisions.push(decision);
    }
    record["decisions"] = json!([]);
    Ok((pending.len(), 0))
}

/// Decisions that still hold: not superseded.
pub fn current(holder: &Value) -> Vec<&Value> {
    holder["decisions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|d| d.get("supersededBy").is_none())
        .collect()
}

/// One decision on one line: id, who decided, what, why and the rejected alternatives.
pub fn line(decision: &Value) -> String {
    let part = |key: &str| decision[key].as_str().unwrap_or_default();
    let mut line = format!("{} ({}): {}", part("id"), part("by"), part("text"));
    if let Some(why) = decision["why"].as_str().filter(|w| !w.is_empty()) {
        line.push_str(&format!(" — because {why}"));
    }
    let rejected: Vec<&str> = decision["rejected"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    if !rejected.is_empty() {
        line.push_str(&format!("; rejected: {}", rejected.join(", ")));
    }
    line.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The record's decisions in one line each, the latest `SHOWN_DECISIONS` current ones, and
/// how many earlier current ones were left out.
pub fn lines(holder: &Value) -> (Vec<String>, usize) {
    let current = current(holder);
    let shown = current.len().min(SHOWN_DECISIONS);
    let lines = current[current.len() - shown..]
        .iter()
        .map(|d| line(d))
        .collect();
    (lines, current.len() - shown)
}

/// What a session without a bound task resumes from: its implicit task, if a change started
/// one, and the decisions recorded meanwhile, one line each. Null when there are none.
pub fn unbound_view(record: &Value) -> Value {
    let (decisions, hidden) = lines(record);
    if decisions.is_empty() {
        return Value::Null;
    }
    let mut view = Map::new();
    if let Some(first) = record.get("implicit").filter(|i| i.is_object()) {
        let mut said = format!(
            "started by the session's first {}",
            first["via"].as_str().unwrap_or("change")
        );
        if let Some(file) = first["file"].as_str() {
            said.push_str(&format!(" of {file}"));
        }
        view.insert("implicitTask".into(), json!(said));
    }
    let mut decisions = decisions;
    let mut hidden = hidden;
    let size = |view: &Map<String, Value>, decisions: &[String]| {
        let mut probe = view.clone();
        probe.insert("decisions".into(), json!(decisions));
        js_length(&Value::Object(probe).to_string())
    };
    while decisions.len() > 1 && size(&view, &decisions) > RESUME_BYTES {
        decisions.remove(0);
        hidden += 1;
    }
    view.insert("decisions".into(), json!(decisions));
    if hidden > 0 {
        view.insert("earlierDecisions".into(), json!(hidden));
    }
    Value::Object(view)
}

/// Whether a saved session decisions record is well formed; absent is valid.
pub fn validate_session(record: &Value) -> Result {
    if record.is_null() {
        return Ok(());
    }
    let implicit = record.get("implicit").is_none_or(|i| {
        i.is_null()
            || (text(&i["at"])
                && i["via"].as_str().is_some_and(|v| VIA.contains(&v))
                && i.get("file").is_none_or(text))
    });
    if record["formatVersion"] == 1 && implicit && record["decisions"].is_array() {
        validate(record).map_err(|_| "invalid session decisions record".into())
    } else {
        Err("invalid session decisions record".into())
    }
}

/// Append one decision to `holder["decisions"]`.
fn push(holder: &mut Value, input: &Value, at: &str) -> Result<Value> {
    let input = input
        .as_object()
        .filter(|m| m.keys().all(|k| FIELDS.contains(&k.as_str())))
        .ok_or("a decision is {text, why?, rejected?, by, supersedes?}")?;
    let line = |name: &str| -> Result<Option<Value>> {
        match input.get(name) {
            None | Some(Value::Null) => Ok(None),
            Some(value) if text(value) => Ok(Some(value.clone())),
            Some(_) => Err(format!(
                "decision {name} must be 1..512 characters without control characters"
            )),
        }
    };
    let what = line("text")?.ok_or("a decision needs its text")?;
    let by = input
        .get("by")
        .and_then(Value::as_str)
        .filter(|b| BY.contains(b))
        .ok_or("a decision is made by user or agent")?;
    let rejected = match input.get("rejected") {
        None | Some(Value::Null) => vec![],
        Some(Value::Array(items)) if items.len() <= REJECTED && items.iter().all(text) => {
            items.clone()
        }
        Some(_) => {
            return Err(format!(
                "at most {REJECTED} rejected alternatives of 1..512 characters"
            ));
        }
    };
    let decisions = holder
        .as_object_mut()
        .ok_or("invalid session state")?
        .entry("decisions")
        .or_insert_with(|| json!([]))
        .as_array_mut()
        .ok_or("invalid task decisions")?;
    if decisions.len() >= DECISIONS {
        return Err(format!(
            "a task holds at most {DECISIONS} decisions; supersede one in a new task"
        ));
    }
    let id = format!("d{}", decisions.len() + 1);
    let supersedes = line("supersedes")?;
    if let Some(earlier) = &supersedes {
        let found = decisions
            .iter_mut()
            .find(|d| d["id"] == *earlier)
            .ok_or_else(|| format!("no decision {earlier} to supersede"))?;
        if found.get("supersededBy").is_some() {
            return Err(format!("decision {earlier} is already superseded"));
        }
        found["supersededBy"] = json!(id);
    }
    let mut decision = Map::from_iter([("id".to_string(), json!(id)), ("text".to_string(), what)]);
    if let Some(why) = line("why")? {
        decision.insert("why".into(), why);
    }
    if !rejected.is_empty() {
        decision.insert("rejected".into(), json!(rejected));
    }
    if let Some(earlier) = supersedes {
        decision.insert("supersedes".into(), earlier);
    }
    decision.insert("by".into(), json!(by));
    decision.insert("at".into(), json!(at));
    let decision = Value::Object(decision);
    decisions.push(decision.clone());
    Ok(decision)
}

/// Whether saved decisions are well formed; absent is valid.
pub fn validate(state: &Value) -> Result {
    let Some(decisions) = state.get("decisions") else {
        return Ok(());
    };
    let valid = decisions.as_array().is_some_and(|items| {
        items.len() <= DECISIONS
            && items.iter().all(|d| {
                text(&d["id"])
                    && text(&d["text"])
                    && d["by"].as_str().is_some_and(|b| BY.contains(&b))
                    && d.get("why").is_none_or(text)
            })
    });
    if valid {
        Ok(())
    } else {
        Err("invalid task decisions".into())
    }
}

/// How the current tree relates to the checkpoint a resume starts from.
pub enum Source {
    Unchanged,
    Changed,
    Unknown,
}

/// Structured acceptance as current source sees it: criterion ids by status, stale evidence
/// and what blocks completion. Null without an engineering contract.
fn acceptance(acceptance: &Value) -> Value {
    let criteria = acceptance["criteria"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    if criteria.is_empty() {
        return Value::Null;
    }
    let mut view = Map::from_iter([("complete".to_string(), acceptance["complete"].clone())]);
    for status in ["failed", "gap", "unknown", "not-applicable", "verified"] {
        let ids: Vec<&Value> = criteria
            .iter()
            .filter(|c| c["status"] == status)
            .map(|c| &c["id"])
            .collect();
        if !ids.is_empty() {
            view.insert(status.into(), json!(ids));
        }
    }
    let stale = acceptance["records"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| r["freshness"] == "stale")
        .count();
    if stale > 0 {
        view.insert("staleEvidence".into(), json!(stale));
    }
    for key in ["conflicts", "decisions"] {
        if acceptance[key].as_array().is_some_and(|a| !a.is_empty()) {
            let name = if key == "decisions" {
                "openDecisions"
            } else {
                key
            };
            view.insert(name.into(), acceptance[key].clone());
        }
    }
    for (key, name) in [("tests", "tests"), ("blockers", "openAttempts")] {
        if !acceptance[key].is_null() {
            view.insert(name.into(), acceptance[key].clone());
        }
    }
    Value::Object(view)
}

/// The resume view of a task: goal, where it stands, what was done and decided, what is
/// open and the next step, within `RESUME_BYTES`. `context` is the task as current source
/// sees it (`session::context`); `state` the saved task state.
pub fn view(state: &Value, context: &Value, source: Source) -> Value {
    let record = &state["taskRecord"];
    let task = &context["task"];
    let mut view = Map::new();
    let mut put = |key: &str, value: &Value| {
        if truthy(value) {
            view.insert(key.into(), value.clone());
        }
    };
    put("task", &record["id"]);
    put("goal", &record["goal"]);
    put("stage", &task["stage"]);
    put("status", &task["status"]);
    put("done", &record["completed"]);
    let open = matches!(task["status"].as_str(), Some("failed" | "blocked"));
    put(if open { "open" } else { "state" }, &record["summary"]);
    put("files", &task["files"]);
    put("next", &record["nextStep"]);
    put("acceptance", &acceptance(&context["acceptance"]));
    let current: Vec<Value> = current(state).into_iter().map(|d| json!(line(d))).collect();
    let steps: Vec<Value> = state["attempts"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|a| {
            let part = |name: &str| a[name].as_str().unwrap_or_default();
            let evidence = part("evidence");
            let mut step = format!(
                "{} {} {}",
                part("operation"),
                part("target"),
                part("outcome")
            );
            if !evidence.is_empty() {
                step.push_str(&format!(" ({evidence})"));
            }
            json!(step.split_whitespace().collect::<Vec<_>>().join(" "))
        })
        .collect();
    let stale = context["stale"] == true;
    let source = match source {
        _ if stale => "steps were accepted against other source; recheck before relying on them",
        Source::Unchanged => "unchanged since the last checkpoint",
        Source::Changed => "changed since the last checkpoint; recheck evidence for changed files",
        Source::Unknown => "unknown whether it changed; recheck evidence before relying on it",
    };
    view.insert("source".into(), json!(source));
    let mut decisions = current[current.len().saturating_sub(SHOWN_DECISIONS)..].to_vec();
    let mut steps = steps[steps.len().saturating_sub(SHOWN_STEPS)..].to_vec();
    let total = |decisions: &[Value], steps: &[Value]| {
        let mut probe = view.clone();
        probe.insert("decisions".into(), json!(decisions));
        probe.insert("steps".into(), json!(steps));
        js_length(&Value::Object(probe).to_string())
    };
    while total(&decisions, &steps) > RESUME_BYTES && !steps.is_empty() {
        steps.remove(0);
    }
    while total(&decisions, &steps) > RESUME_BYTES && !decisions.is_empty() {
        decisions.remove(0);
    }
    let hidden = current.len() - decisions.len();
    if !decisions.is_empty() {
        view.insert("decisions".into(), json!(decisions));
    }
    if hidden > 0 {
        view.insert("earlierDecisions".into(), json!(hidden));
    }
    if !steps.is_empty() {
        view.insert("steps".into(), json!(steps));
    }
    Value::Object(view)
}

#[cfg(test)]
mod tests;
