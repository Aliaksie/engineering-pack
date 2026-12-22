//! `task-step`: one agent-declared acceptance receipt for the bound task, its effect on the
//! task record (status, completion, verification, structured evidence) and the bounded
//! continuation a checkpoint saves. Nothing here reads or judges the evidence artifact.
use super::{
    Observed, acceptance, append_attempt, attempt_receipt, attest, contract, source, stage,
    task_acceptance, text, unresolved,
};
use crate::values::truthy;
use crate::{checkpoint, digest};
use serde_json::{Map, Value, json};

type Result<T = ()> = std::result::Result<T, String>;

const FIELDS: &[&str] = &[
    "stage",
    "target",
    "approach",
    "evidence",
    "outcome",
    "result",
    "nextStep",
    "complete",
    "profile",
    "maxAttempts",
    "acceptanceEvidence",
    "expectedTaskContract",
    "expectedEvidenceDigest",
];
/// The next step of a task completed without one.
const COMPLETED_NEXT: &str = "Return the outcome and its evidence.";
/// The refusals of a completion; what follows the colon names what is left and is prose.
pub const INCOMPLETE: &str = "task completion requires current verified evidence for every required criterion and no open conflicts or decisions";
pub const UNRESOLVED: &str = "task completion has unresolved acceptance failures or blockers";
/// The bound on accumulated completed work and on the continuation's changed files.
const TEXT_BOUND: usize = 1024;

pub struct Step {
    pub receipt: Value,
    pub continuation: Value,
    pub acceptance: Value,
}

/// The last `units` UTF-16 code units of `text`, never splitting a character.
fn tail(text: &str, units: usize) -> String {
    let mut taken = 0;
    let mut start = text.len();
    for (index, c) in text.char_indices().rev() {
        taken += c.len_utf16();
        if taken > units {
            break;
        }
        start = index;
    }
    text[start..].to_string()
}

/// The first `units` UTF-16 code units of `text`, never splitting a character.
fn head(text: &str, units: usize) -> String {
    let mut taken = 0;
    let mut end = 0;
    for (index, c) in text.char_indices() {
        taken += c.len_utf16();
        if taken > units {
            break;
        }
        end = index + c.len_utf8();
    }
    text[..end].to_string()
}

/// `value ?? fallback`, where JSON null is absent.
fn given(value: Option<&Value>) -> Option<&Value> {
    value.filter(|v| !v.is_null())
}

/// Whether `input` would record a passed verification for the saved task: a passed outcome
/// at the verify stage, given or carried over from the task's current stage.
pub fn records_passed_verification(state: &Value, input: &Map<String, Value>) -> bool {
    let carried = state["taskRecord"].get("stage");
    input.get("outcome") == Some(&json!("passed"))
        && given(input.get("stage")).or(carried) == Some(&json!("verify"))
}

/// Whether the observed tests of the current tree must not have failed for `input` to be
/// recorded: a passed verification or any completion.
pub fn needs_unfailed_tests(state: &Value, input: &Map<String, Value>) -> bool {
    input.get("complete") == Some(&json!(true)) || records_passed_verification(state, input)
}

/// What keeps a structured task open, by name: each required criterion without current
/// evidence, open conflicts and decisions.
fn remaining(acceptance: &Value) -> String {
    let items = |name: &str| acceptance[name].as_array().cloned().unwrap_or_default();
    // One reason names every criterion it holds.
    let mut reasons: Vec<(&str, Vec<String>)> = Vec::new();
    for criterion in items("criteria")
        .iter()
        .filter(|c| c["required"] == true && c["status"] != "verified")
    {
        let why = match (criterion["status"].as_str(), criterion["reason"].as_str()) {
            (_, Some("reported-only")) => {
                "reported only; run the check where Craft observes it and take that run with \"tests\": \"observed\""
            }
            (_, Some("zero-tests")) => "failed: no test executed",
            (Some("failed"), _) => "failed",
            (Some("gap"), _) => "no current evidence",
            (Some("not-applicable"), _) => {
                "judged not applicable; make it optional in the contract"
            }
            _ => "current evidence does not decide it",
        };
        let id = criterion["id"].as_str().unwrap_or("?").to_owned();
        match reasons.iter_mut().find(|(known, _)| *known == why) {
            Some((_, ids)) => ids.push(id),
            None => reasons.push((why, vec![id])),
        }
    }
    let mut left: Vec<String> = reasons
        .iter()
        .map(|(why, ids)| {
            let noun = if ids.len() == 1 {
                "criterion"
            } else {
                "criteria"
            };
            format!("{noun} {} ({why})", ids.join(", "))
        })
        .collect();
    for (name, what) in [("conflicts", "conflict"), ("decisions", "decision")] {
        left.extend(
            items(name)
                .iter()
                .map(|id| format!("open {what} {}", id.as_str().unwrap_or("?"))),
        );
    }
    left.join("; ")
}

/// Record one step against the saved task. `id` and `at` identify the attempt receipt;
/// `observed` is what Craft saw of the current tree.
pub fn step(
    state: &mut Value,
    input: &Value,
    repository: &Value,
    id: &str,
    at: &str,
    observed: &Observed,
) -> Result<Step> {
    let input = input
        .as_object()
        .filter(|m| m.keys().all(|k| FIELDS.contains(&k.as_str())))
        .ok_or("invalid task step")?;
    let field = |name: &str| input.get(name);
    let record = state
        .get("taskRecord")
        .filter(|r| truthy(*r))
        .ok_or("task-step requires task-start for this session and task")?;
    let selected = stage(
        given(field("stage"))
            .or(record.get("stage"))
            .unwrap_or(&Value::Null),
    )?;
    let complete = match field("complete") {
        None => false,
        Some(Value::Bool(complete)) => *complete,
        Some(_) => return Err("task completion must be boolean".into()),
    };
    // A completed task has nothing left to do; its continuation names the hand-back.
    let next_given = given(field("nextStep")).is_some();
    for (name, label) in [("result", "result"), ("nextStep", "next step")] {
        if name == "nextStep" && complete && !next_given {
            continue;
        }
        if !text(field(name).unwrap_or(&Value::Null)) {
            return Err(format!(
                "task step {label} must be 1..512 characters without control characters"
            ));
        }
    }
    let outcome = field("outcome").and_then(Value::as_str);
    if complete && outcome != Some("passed") {
        return Err("task completion requires a passed acceptance receipt".into());
    }
    let mut attempt = Map::from_iter([("operation".to_string(), json!(selected))]);
    for name in [
        "target",
        "approach",
        "evidence",
        "outcome",
        "profile",
        "maxAttempts",
    ] {
        if let Some(value) = field(name) {
            attempt.insert(name.into(), value.clone());
        }
    }
    let mut receipt = attempt_receipt(&Value::Object(attempt), repository, id, at)?;
    attest(&mut receipt, &observed.tests);
    let structured = truthy(record.get("engineeringContract"));
    if let Some(evidence) = field("acceptanceEvidence") {
        if !structured {
            return Err("acceptance evidence requires an engineering contract".into());
        }
        if field("expectedTaskContract") != Some(&contract(Some(record))?) {
            return Err("acceptance evidence task contract changed; reobserve the task".into());
        }
        let saved = record.get("acceptanceEvidence").unwrap_or(&Value::Null);
        if field("expectedEvidenceDigest") != Some(&json!(digest(saved))) {
            return Err(
                "acceptance evidence ledger changed; reload before replacing evidence".into(),
            );
        }
        acceptance::validate_evidence(evidence)?;
        // Whole-ledger replacement permits a documented correction, but not one that leaves
        // out a current failure.
        let mut next = evidence.clone();
        super::carry(&mut next, &observed.sources);
        acceptance::keeps_failures(
            &record["engineeringContract"],
            &super::carried_evidence(state, &observed.sources)["taskRecord"]["acceptanceEvidence"],
            &next,
            &json!({"kind": "repository", "identity": source(repository)}),
        )?;
        state["taskRecord"]["acceptanceEvidence"] = evidence.clone();
    }
    append_attempt(state, receipt.clone())?;
    let acceptance = task_acceptance(state, repository, &observed.sources)?;
    if complete && structured && acceptance["complete"] != true {
        let remaining = remaining(&acceptance);
        if !remaining.is_empty() {
            return Err(format!("{INCOMPLETE}: {remaining}"));
        }
    }
    let attempts = state["attempts"].as_array().map_or(&[][..], Vec::as_slice);
    let open: Vec<String> = unresolved(attempts)
        .into_iter()
        .map(|index| {
            let attempt = &attempts[index];
            let why = if attempt["observed"] == "failed" {
                " Craft observed; record the pass once Craft has seen the tests pass"
            } else {
                ""
            };
            format!(
                "{} {} ({}{why})",
                attempt["operation"].as_str().unwrap_or("?"),
                attempt["target"].as_str().unwrap_or("?"),
                attempt["outcome"].as_str().unwrap_or("?"),
            )
        })
        .collect();
    if complete && !open.is_empty() {
        return Err(format!("{UNRESOLVED}: {}", open.join("; ")));
    }
    let status = match outcome {
        Some("passed") => "completed",
        Some("quality-failure") => "failed",
        Some("prerequisite-resolved") => "working",
        _ => "blocked",
    };
    let result = field("result").and_then(Value::as_str).unwrap_or_default();
    let next = field("nextStep")
        .and_then(Value::as_str)
        .unwrap_or(COMPLETED_NEXT);
    let record = state["taskRecord"]
        .as_object_mut()
        .ok_or("invalid session state")?;
    for (key, value) in [
        ("stage", json!(selected)),
        ("status", json!(status)),
        ("goalComplete", json!(complete)),
    ] {
        record.insert(key.into(), value);
    }
    match repository.get("head") {
        Some(head) => record.insert("revision".into(), head.clone()),
        None => record.shift_remove("revision"),
    };
    for (key, value) in [
        ("source", receipt["source"].clone()),
        ("safeBoundary", json!(true)),
        ("summary", json!(result)),
        ("nextStep", json!(next)),
    ] {
        record.insert(key.into(), value);
    }
    // A blocker or a resolution means the check did not run; only a run records its verdict.
    if selected == "verify" && matches!(outcome, Some("passed" | "quality-failure")) {
        record.insert(
            "verification".into(),
            json!(if status == "completed" {
                "passed"
            } else {
                "failed"
            }),
        );
        match repository.get("head") {
            Some(head) => record.insert("verificationRevision".into(), head.clone()),
            None => record.shift_remove("verificationRevision"),
        };
    } else {
        record.shift_remove("verification");
        record.shift_remove("verificationRevision");
    }
    let accepted = contract(Some(&Value::Object(record.clone())))?;
    record.insert("acceptedContract".into(), accepted);
    let completed = record
        .get("completed")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if outcome == Some("passed") && !completed.ends_with(result) {
        let joined = [completed.as_str(), result]
            .iter()
            .filter(|t| !t.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join("\n");
        record.insert("completed".into(), json!(tail(&joined, TEXT_BOUND)));
    }
    let files: Vec<&str> = record["files"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let field_text = |name: &str| field(name).and_then(Value::as_str).unwrap_or_default();
    let continuation = json!({
        "goal": record["goal"],
        "currentState": result,
        "completed": given(record.get("completed")).cloned().unwrap_or(json!("")),
        "approach": field_text("approach"),
        "evidence": field_text("evidence"),
        "filesChanged": head(&files.join(", "), TEXT_BOUND),
        "validation": format!("{}: {}", outcome.unwrap_or_default(), field_text("evidence")),
        "remainingWork": if complete { "" } else { next },
        "blockers": if status == "blocked" { result } else { "" },
        "nextStep": next,
    });
    let metadata = Map::from_iter([
        ("taskId".to_string(), record["id"].clone()),
        ("continuation".to_string(), continuation.clone()),
    ]);
    checkpoint::validate_metadata(&metadata)?;
    Ok(Step {
        receipt,
        continuation,
        acceptance,
    })
}
