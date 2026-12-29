//! Explicit local checkpoints and read-only recovery comparison.
use crate::failure::Failure;
use crate::session::{active_task, read_record, read_state};
use crate::telemetry::{Operation, Recorder, now_ms};
use craft_engine::telemetry::State;
use craft_engine::values::truthy;
use craft_engine::{checkpoint, session, timestamp};
use craft_platform::{repository::snapshot, state};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

pub(crate) const CHECKPOINT_BYTES: usize = 65536;

fn file(root: &Path, session: &str, create: bool) -> Result<PathBuf, Failure> {
    Ok(state::file(root, "checkpoint.json", create, Some(session))?)
}

/// The saved checkpoint, or `Null`.
pub fn read(
    root: &Path,
    session: &str,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Result<Value, Failure> {
    let operation = recorder.start("checkpoint.read", Some(parent));
    let result = (|| -> Result<Value, Failure> {
        let saved = read_record(&file(root, session, false)?, CHECKPOINT_BYTES)?;
        checkpoint::validate(&saved)?;
        Ok(saved)
    })();
    let (attributes, failure) = match &result {
        Ok(saved) => (
            Map::from_iter([("available".to_string(), json!(!saved.is_null()))]),
            None,
        ),
        Err(error) => (Map::new(), Some(error.code("CHECKPOINT_UNAVAILABLE"))),
    };
    recorder.complete(operation, attributes, failure);
    result
}

/// Present and not `null`, as `??` sees a field.
fn given<'a>(map: &'a Map<String, Value>, field: &str) -> Option<&'a Value> {
    map.get(field).filter(|v| !v.is_null())
}

/// [`save_from`] a reading of `root` now.
pub fn save(
    root: &Path,
    session: &str,
    metadata: &Value,
    expected_source: Option<&Value>,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Result<Value, Failure> {
    let tree = snapshot::Reading::of(root);
    save_from(&tree, session, metadata, expected_source, recorder, parent)
}

/// Save a checkpoint unless it is unchanged; `{file, state, unchanged}`. With
/// `expected_source`, refuse when the current source differs from the accepted one.
pub fn save_from(
    tree: &snapshot::Reading,
    session: &str,
    metadata: &Value,
    expected_source: Option<&Value>,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Result<Value, Failure> {
    let operation = recorder.start("checkpoint.saved", Some(parent));
    let result = save_locked(
        tree,
        session,
        metadata,
        expected_source,
        recorder,
        &operation,
    );
    let (attributes, failure) = match &result {
        Ok(saved) => {
            let count = if saved["unchanged"] == true { 0 } else { 1 };
            (
                Map::from_iter([("checkpoints".to_string(), json!(count))]),
                None,
            )
        }
        Err(error) => (Map::new(), Some(error.code("CHECKPOINT_UNAVAILABLE"))),
    };
    recorder.complete(operation, attributes, failure);
    result
}

fn save_locked(
    tree: &snapshot::Reading,
    session: &str,
    metadata: &Value,
    expected_source: Option<&Value>,
    recorder: &mut Recorder,
    operation: &Operation,
) -> Result<Value, Failure> {
    let root = tree.root();
    let mut metadata = metadata
        .as_object()
        .cloned()
        .ok_or("checkpoint metadata must be a JSON object")?;
    checkpoint::validate_metadata(&metadata)?;
    let target = file(root, session, true)?;
    let Some(_lock) = state::lock(&target)? else {
        recorder.report("checkpoint", "STATE_BUSY", Map::new(), operation);
        return Err("checkpoint writer is busy; retry at the next milestone".into());
    };
    let previous = read(root, session, recorder, operation)?;
    let task = match given(&metadata, "taskId") {
        Some(task) => Some(task.clone()),
        None => active_task(root, Some(session))?.map(Value::String),
    };
    let repositories = match given(&metadata, "repositories") {
        Some(repositories) => Some(repositories.clone()),
        None if truthy(task.as_ref()) => {
            let task = task.as_ref().and_then(Value::as_str).unwrap_or_default();
            let state = read_state(root, session, task, recorder, operation)?;
            state["taskRecord"].get("repositories").cloned()
        }
        None => previous.get("repositories").cloned(),
    }
    .filter(|r| truthy(Some(r)));
    let repository = tree.workspace(repositories.as_ref())?;
    // Git that could not be read is unobserved source, not changed source.
    let current = session::source(&repository);
    let refused = match expected_source {
        Some(expected) if *expected == current => None,
        Some(expected) if expected.is_null() => {
            Some("Accepted source was not observed; continuation was not bound to current source")
        }
        Some(_) if current.is_null() => {
            Some("Source could not be observed; continuation was not bound to accepted source")
        }
        _ => None,
    };
    if let Some(message) = refused {
        return Err(message.into());
    }
    if expected_source.is_some_and(|expected| *expected != current) {
        return Err(
            "Source changed after acceptance; continuation was not rebound to newer source".into(),
        );
    }
    if let Some(repositories) = repositories {
        metadata.insert("repositories".into(), repositories);
    }
    let earlier = if previous.is_null() {
        json!({})
    } else {
        previous.clone()
    };
    let updated = timestamp::format(now_ms());
    let next = checkpoint::state(&earlier, &metadata, &repository, &updated)?;
    if checkpoint::unchanged(&previous, &next) {
        return Ok(json!({"file": target, "state": previous, "unchanged": true}));
    }
    state::write(&target, &next, CHECKPOINT_BYTES, true)?;
    Ok(json!({"file": target, "state": next, "unchanged": false}))
}

/// Save an earlier session's checkpoint of `task` for `session` as it was, so recovery
/// compares it with the current tree; a checkpoint of another task is not replaced.
pub fn adopt(root: &Path, session: &str, saved: &Value, task: &str) -> Result<(), Failure> {
    let target = file(root, session, true)?;
    let Some(_lock) = state::lock(&target)? else {
        return Err("checkpoint writer is busy".into());
    };
    let previous = read_record(&target, CHECKPOINT_BYTES)?;
    if previous
        .get("taskId")
        .is_some_and(|id| !id.is_null() && *id != json!(task))
    {
        return Err("this session's checkpoint belongs to another task".into());
    }
    Ok(state::write(&target, saved, CHECKPOINT_BYTES, true)?)
}

/// Saved checkpoint against current source, with the task state as current source sees it.
/// A historical checkpoint cannot restore or certify acceptance.
pub fn recover(
    root: &Path,
    session: &str,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Result<Value, Failure> {
    let operation = recorder.start("checkpoint.recovered", Some(parent));
    let result = (|| -> Result<Value, Failure> {
        let saved = read(root, session, recorder, &operation)?;
        let current = snapshot::against(root, &saved)?;
        let mut recovered = checkpoint::compare(&saved, &current);
        let current = recovered["current"].clone();
        // Planning evidence is referenced, never copied into the checkpoint.
        match crate::hook::delivery::planning(root, session) {
            Ok(planning) if !planning.is_empty() => recovered["planning"] = json!(planning),
            Ok(_) => {}
            Err(_) => recorder.state_unavailable(State::Intent, &operation),
        }
        let changed = recovered["changed"].clone();
        let mut recovery = task_recovery(
            root, session, &saved, &current, &changed, recorder, &operation,
        )
        .unwrap_or_else(|_| {
            recorder.state_unavailable(State::Task, &operation);
            json!({"status": "unavailable"})
        });
        if let Some(resume) = recovery
            .as_object_mut()
            .and_then(|r| r.shift_remove("resume"))
        {
            recovered["resume"] = resume;
        }
        recovered["taskRecovery"] = recovery;
        Ok(recovered)
    })();
    let (attributes, failure) = match &result {
        Ok(recovered) => (
            Map::from_iter([
                (
                    "available".to_string(),
                    json!(!recovered["saved"].is_null()),
                ),
                (
                    "complete".to_string(),
                    recovered["changeDetection"]["complete"].clone(),
                ),
            ]),
            None,
        ),
        Err(error) => (Map::new(), Some(error.code("CHECKPOINT_UNAVAILABLE"))),
    };
    recorder.complete(operation, attributes, failure);
    result
}

fn task_recovery(
    root: &Path,
    session: &str,
    saved: &Value,
    current: &Value,
    changed: &Value,
    recorder: &mut Recorder,
    operation: &Operation,
) -> Result<Value, Failure> {
    let Some(task) = active_task(root, Some(session))? else {
        return Ok(json!({"status": "unavailable"}));
    };
    let state = read_state(root, session, &task, recorder, operation)?;
    let record = &state["taskRecord"];
    if !truthy(Some(record)) {
        return Ok(json!({"status": "unavailable"}));
    }
    let repository = if record.get("repositories") == saved.get("repositories") {
        current.clone()
    } else {
        snapshot::workspace(root, record.get("repositories"), false)?
    };
    let context = session::context(
        &state,
        &repository,
        &crate::change_record::observed(
            &snapshot::Reading::of(root),
            session,
            &repository,
            record.get("repositories"),
        ),
    )?;
    let matches = saved.get("taskId") == Some(&json!(task))
        && saved.get("taskContract") == Some(&context["taskContract"]);
    let mut recovery = json!({"status": "available"});
    for (key, value) in context.as_object().unwrap() {
        recovery[key] = value.clone();
    }
    recovery["checkpointTaskMatches"] = json!(matches);
    // The tree comparison speaks for this task only when the checkpoint is the task's.
    let source = match changed {
        Value::Bool(false) if matches => craft_engine::session::resume::Source::Unchanged,
        Value::Bool(true) if matches => craft_engine::session::resume::Source::Changed,
        _ => craft_engine::session::resume::Source::Unknown,
    };
    recovery["resume"] = craft_engine::session::resume::view(&state, &context, source);
    Ok(recovery)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// task-step saves its continuation only for the source its receipt accepted.
    #[test]
    fn a_continuation_is_not_rebound_to_newer_source() {
        let root =
            std::env::temp_dir().join(format!("craft-checkpoint-source-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let root = std::fs::canonicalize(&root).unwrap();
        let mut recorder = Recorder::open(&root, Some("s1"), None);
        let parent = recorder.start("cli.command", None);
        let metadata = json!({"taskId": "t1"});
        // A non-Git root has no observable source, so no accepted source can be confirmed.
        let accepted = json!("a".repeat(64));
        let refused = save(
            &root,
            "s1",
            &metadata,
            Some(&accepted),
            &mut recorder,
            &parent,
        )
        .unwrap_err();
        assert_eq!(
            refused.message,
            "Source could not be observed; continuation was not bound to accepted source"
        );
        assert!(read(&root, "s1", &mut recorder, &parent).unwrap().is_null());
        let saved = save(
            &root,
            "s1",
            &metadata,
            Some(&Value::Null),
            &mut recorder,
            &parent,
        )
        .unwrap();
        assert_eq!(saved["unchanged"], false);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
