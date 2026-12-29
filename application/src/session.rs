//! Session records: the active task binding, task state reads and locked task state
//! updates.
use crate::failure::Failure;
use crate::telemetry::observe_state;
use crate::telemetry::{Operation, Recorder};
use craft_engine::telemetry::State;
use craft_engine::{digest, session, values};
use craft_platform::{repository::snapshot, state};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

pub(crate) const BINDING_BYTES: usize = 16384;
pub(crate) const STATE_BYTES: usize = 131_072;

fn short(value: &Value) -> String {
    digest(value)[..24].to_string()
}

pub(crate) fn binding_file(root: &Path, session: &str, create: bool) -> Result<PathBuf, Failure> {
    session::identity(&json!(session), &json!("active-binding"))?;
    Ok(state::file(root, "task.json", create, Some(session))?)
}

pub(crate) fn state_file(
    root: &Path,
    session: &str,
    task: &str,
    create: bool,
) -> Result<PathBuf, Failure> {
    session::identity(&json!(session), &json!(task))?;
    let name = format!("activity-{}.json", short(&json!([session, task])));
    Ok(state::file(root, &name, create, Some(session))?)
}

/// A bounded record as JS reads it: absent or JSON `null` is `Null`; integral floats
/// are integers, so digests and comparisons match `JSON.stringify`.
pub fn read_record(file: &Path, max_bytes: usize) -> Result<Value, Failure> {
    let mut value = state::read(file, max_bytes)?.unwrap_or(Value::Null);
    values::normalize_numbers(&mut value);
    Ok(value)
}

/// The task bound to `session` for the current checkout, if any.
pub fn active_task(root: &Path, session: Option<&str>) -> Result<Option<String>, Failure> {
    let Some(session) = session else {
        return Ok(None);
    };
    Ok(active_binding(root, session)?
        .and_then(|binding| binding["task"].as_str().map(str::to_string)))
}

/// Whether `session` has a task binding, for any checkout; reads no Git state.
pub fn bound(root: &Path, session: &str) -> Result<bool, Failure> {
    Ok(saved_binding(root, session)?.is_some())
}

/// The binding `session` saved, without asking Git whether it is for the current checkout.
pub fn saved_binding(root: &Path, session: &str) -> Result<Option<Value>, Failure> {
    let saved = read_record(&binding_file(root, session, false)?, BINDING_BYTES)?;
    Ok(session::binding(&saved, None)?)
}

const UNCONFIRMED: &str =
    "Git did not answer in time; the task binding to the current checkout could not be confirmed";

/// The binding of `session` for the current checkout: its task, and its plan if any. An
/// error, not `None`, when Git gave no answer about the checkout.
pub fn active_binding(root: &Path, session: &str) -> Result<Option<Value>, Failure> {
    let saved = read_record(&binding_file(root, session, false)?, BINDING_BYTES)?;
    let Some(binding) = session::binding(&saved, None)? else {
        return Ok(None);
    };
    let current = snapshot::workspace(root, binding.get("repositories"), true)?;
    if current["checkoutUnread"] == true {
        return Err(UNCONFIRMED.into());
    }
    Ok(session::binding(&binding, Some(&current["checkout"]))?)
}

fn read(file: &Path) -> Result<Value, Failure> {
    let mut state = read_record(file, STATE_BYTES)?;
    if state.is_null() {
        state = session::empty();
    }
    session::validate(&state)?;
    Ok(state)
}

pub fn read_state(
    root: &Path,
    session: &str,
    task: &str,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Result<Value, Failure> {
    let summary = Map::from_iter([("area".to_string(), json!("session"))]);
    observe_state(
        recorder,
        "state.read",
        parent,
        State::Task,
        summary,
        |_, _| read(&state_file(root, session, task, false)?),
    )
}

/// Apply `update` to the task state under its lock.
pub fn update_state(
    root: &Path,
    session: &str,
    task: &str,
    recorder: &mut Recorder,
    parent: &Operation,
    update: impl FnOnce(&mut Value) -> Result<(), Failure>,
) -> Result<Value, Failure> {
    let summary = Map::from_iter([("area".to_string(), json!("session"))]);
    observe_state(
        recorder,
        "state.updated",
        parent,
        State::Task,
        summary,
        |recorder, operation| {
            let file = state_file(root, session, task, true)?;
            let Some(_lock) = state::lock(&file)? else {
                recorder.report("state", "STATE_BUSY", Map::new(), operation);
                return Err("session state writer is busy".into());
            };
            let mut state = read(&file)?;
            update(&mut state)?;
            state::write(&file, &state, STATE_BYTES, false)?;
            Ok(state)
        },
    )
}

/// Bytes of the session's decisions record: 32 decisions of 512-character fields fit.
const DECISIONS_BYTES: usize = 131_072;

fn decisions_file(root: &Path, session: &str, create: bool) -> Result<PathBuf, Failure> {
    session::identity(&json!(session), &json!("session-decisions"))?;
    Ok(state::file(root, "decisions.json", create, Some(session))?)
}

/// The session's decisions record: decisions recorded while no task was bound, and its
/// implicit task. Null when the session has none.
pub fn read_decisions(root: &Path, session: &str) -> Result<Value, Failure> {
    let record = read_record(&decisions_file(root, session, false)?, DECISIONS_BYTES)?;
    session::resume::validate_session(&record)?;
    Ok(record)
}

/// Apply `update` to the session's decisions record under its lock; written only when the
/// update changed it. Returns the update's result.
pub fn update_decisions<T>(
    root: &Path,
    session: &str,
    update: impl FnOnce(&mut Value) -> Result<T, Failure>,
) -> Result<T, Failure> {
    let file = decisions_file(root, session, true)?;
    let Some(_lock) = state::lock(&file)? else {
        return Err("session decisions writer is busy".into());
    };
    let saved = read_record(&file, DECISIONS_BYTES)?;
    session::resume::validate_session(&saved)?;
    let mut record = if saved.is_null() {
        session::resume::empty_session()
    } else {
        saved.clone()
    };
    let result = update(&mut record)?;
    if record != saved {
        state::write(&file, &record, DECISIONS_BYTES, false)?;
    }
    Ok(result)
}

/// Move the decisions this session recorded while no task was bound into `task`, bound now.
/// Null when there were none; otherwise how many moved and how many the task could not hold.
pub fn carry_decisions(
    root: &Path,
    session: &str,
    task: &str,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Result<Value, Failure> {
    if read_decisions(root, session)?["decisions"]
        .as_array()
        .is_none_or(Vec::is_empty)
    {
        return Ok(Value::Null);
    }
    let (carried, left) = update_decisions(root, session, |record| {
        let mut moved = (0, 0);
        update_state(root, session, task, recorder, parent, |state| {
            moved = session::resume::carry(record, state)?;
            Ok(())
        })?;
        Ok(moved)
    })?;
    Ok(json!({"carried": carried, "left": left}))
}

/// Attempt `fields` with the budget they are accounted against: the selected profile's
/// `maxAttempts`, else the project default. Explicit fields win; with neither configured
/// the budget stays absent, never null.
pub fn bounded(settings: &Value, fields: Map<String, Value>) -> Map<String, Value> {
    let profile = fields.get("profile").and_then(Value::as_str);
    let limit = profile
        .and_then(|profile| settings["execution"]["profiles"][profile].get("maxAttempts"))
        .filter(|limit| !limit.is_null())
        .or_else(|| settings.pointer("/efficiency/attempts/maxAttempts"))
        .filter(|limit| !limit.is_null());
    let mut bounded = Map::new();
    if let Some(limit) = limit {
        bounded.insert("maxAttempts".into(), limit.clone());
    }
    bounded.extend(fields);
    bounded
}

/// Append one attempt receipt bound to the task's current source; the attempt budget is
/// the profile's, else the project default. Returns the updated state.
pub fn record_attempt(
    root: &Path,
    session: &str,
    task: &str,
    attempt: &Value,
    settings: &Value,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Result<Value, Failure> {
    let attempt = match attempt.as_object() {
        Some(fields) => Value::Object(bounded(settings, fields.clone())),
        None => attempt.clone(),
    };
    let state = read_state(root, session, task, recorder, parent)?;
    let tree = snapshot::Reading::of(root);
    let repository = tree.workspace(state["taskRecord"].get("repositories"))?;
    let id = craft_platform::telemetry::uuid()?;
    let at = craft_engine::timestamp::format(crate::telemetry::now_ms());
    let mut receipt = session::attempt_receipt(&attempt, &repository, &id, &at)?;
    let sources = crate::change_record::sources(root, session, &repository);
    let repositories = state["taskRecord"].get("repositories");
    if let Some(tests) = crate::test_runs::status_carried(&tree, session, repositories, &sources)? {
        session::attest(&mut receipt, &tests);
    }
    update_state(root, session, task, recorder, parent, |state| {
        Ok(session::append_attempt(state, receipt)?)
    })
}

/// Add activity counters to the task state; a failure is reported and returned as a
/// warning, never raised.
pub fn add_activity(
    root: &Path,
    session: &str,
    task: &str,
    values: &Map<String, Value>,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Option<String> {
    let result = update_state(root, session, task, recorder, parent, |state| {
        Ok(session::add_activity(state, values)?)
    });
    match result {
        Ok(_) => None,
        Err(failure) => {
            recorder.state_unavailable(State::Task, parent);
            Some(failure.message)
        }
    }
}

/// The task's feature report, after saving the agent declaration `input` when given. A
/// declaration needs the active binding, held for the update.
pub fn features(
    root: &Path,
    session: &str,
    task: &str,
    input: Option<&Value>,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Result<Value, Failure> {
    session::identity(&json!(session), &json!(task))?;
    let source = |state: &Value| -> Result<Value, Failure> {
        let repository = snapshot::workspace(root, state["taskRecord"].get("repositories"), false)?;
        Ok(session::source(&repository))
    };
    let Some(input) = input else {
        let state = read_state(root, session, task, recorder, parent)?;
        return Ok(session::feature_report(&state, &source(&state)?)?);
    };
    let Some(_lock) = state::lock(&binding_file(root, session, true)?)? else {
        return Err("active task writer is busy".into());
    };
    if active_task(root, Some(session))?.as_deref() != Some(task) {
        return Err("feature outcome requires the active task binding".into());
    }
    let source = source(&read_state(root, session, task, recorder, parent)?)?;
    let at = craft_engine::timestamp::format(crate::telemetry::now_ms());
    let mut recorded = Value::Null;
    let state = update_state(root, session, task, recorder, parent, |state| {
        recorded = session::record_feature(state, input, &source, &at, "agent-declared")?;
        Ok(())
    })?;
    let mut result = Map::from_iter([("recorded".to_string(), recorded)]);
    if let Value::Object(report) = session::feature_report(&state, &source)? {
        result.extend(report);
    }
    Ok(Value::Object(result))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attempt_budget_is_profile_then_project_then_absent_and_explicit_wins() {
        let settings = json!({
            "execution": {"profiles": {"deep": {"maxAttempts": 5}, "plain": {}}},
            "efficiency": {"attempts": {"maxAttempts": 2}}
        });
        let fields = |value: Value| value.as_object().unwrap().clone();
        let budget = |settings: &Value, value: Value| {
            bounded(settings, fields(value)).get("maxAttempts").cloned()
        };
        assert_eq!(
            budget(&settings, json!({"profile": "deep"})),
            Some(json!(5))
        );
        assert_eq!(
            budget(&settings, json!({"profile": "plain"})),
            Some(json!(2))
        );
        assert_eq!(
            budget(&settings, json!({"profile": "missing"})),
            Some(json!(2))
        );
        assert_eq!(budget(&settings, json!({})), Some(json!(2)));
        assert_eq!(
            budget(&settings, json!({"profile": "deep", "maxAttempts": 1})),
            Some(json!(1))
        );
        assert_eq!(budget(&json!({}), json!({"profile": "deep"})), None);
    }
}
