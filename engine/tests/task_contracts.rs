//! Replay of the frozen corpus (`tests/fixtures/runtime/task-contracts.json`) captured
//! from the JS engine `task-start` decision. Results compare as serialized JSON, so key order
//! is part of the contract; error messages reach stderr and compare exactly.
//!
//! Edited in the corpus itself: a stale task context names what changed (`staleBecause`).
//!
//! Edited in the corpus itself: a check criterion whose pass is only reported is `unknown`
//! (`reported-only`), not verified, so work completed on such a pass reads as unfinished.
use craft_engine::{session, values};
use serde_json::{Value, json};

/// Intentional message corrections over the captured JavaScript, by case ID: JS printed a
/// non-string path with `String()`, Rust prints its JSON.
const CORRECTIONS: &[(&str, &str)] = &[(
    "task-start:file=object",
    "expected project-relative path: {}",
)];

/// Serialized text, so key order counts (`Value` equality ignores object key order).
fn serialized(value: &Value) -> String {
    serde_json::to_string(value).unwrap()
}

fn start(request: &Value) -> Result<Value, String> {
    let mut state = request["state"].clone();
    values::normalize_numbers(&mut state);
    let repository = &request["repository"];
    let intent = session::start(&mut state, &request["input"], repository)?;
    let context = session::context(&state, repository, &session::Observed::default())?;
    Ok(json!({"state": state, "intent": intent, "context": context}))
}

/// An `acceptance:` failure compares by its reason, the message's first word; what follows
/// locates it. Other messages compare exactly.
fn same(message: &str, expected: &str) -> bool {
    if expected.starts_with("acceptance:") {
        craft_engine::session::acceptance::reason(message) == expected
    } else {
        message == expected
    }
}

#[test]
fn frozen_task_start_contracts() {
    let corpus: Value = serde_json::from_str(include_str!(
        "../../tests/fixtures/runtime/task-contracts.json"
    ))
    .unwrap();
    let cases = corpus["cases"].as_array().unwrap();
    let mut failures = Vec::new();
    let mut corrected = 0;
    for case in cases {
        let id = case["id"].as_str().unwrap();
        let expected = &case["response"];
        let actual = start(&case["request"]);
        let correction = CORRECTIONS.iter().find(|(case, _)| *case == id);
        let matches = match (&actual, expected["ok"].as_bool().unwrap()) {
            (Ok(result), true) => serialized(result) == serialized(&expected["result"]),
            (Err(message), false) => match correction {
                Some((_, corrected_message)) => {
                    corrected += 1;
                    message == corrected_message
                }
                None => same(message, expected["error"]["message"].as_str().unwrap()),
            },
            _ => false,
        };
        if !matches {
            failures.push(format!("{id}: expected {expected}, got {actual:?}"));
        }
    }
    assert_eq!(corrected, CORRECTIONS.len());
    assert!(
        failures.is_empty(),
        "{} of {} cases differ:\n{}",
        failures.len(),
        cases.len(),
        failures.join("\n")
    );
}

/// A step recorded while Git could not be read keeps its freshness unknown: once Git answers
/// again the task is not current, and its source is not reported as changed.
#[test]
fn a_step_recorded_without_observed_source_is_unknown_not_stale() {
    let corpus: Value = serde_json::from_str(include_str!(
        "../../tests/fixtures/runtime/task-contracts.json"
    ))
    .unwrap();
    let case = corpus["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["id"] == "task-start:accepted-repeat")
        .unwrap();
    let mut request = case["request"].clone();
    let current = start(&request).unwrap()["context"].clone();
    assert_eq!(current["stale"], false);
    assert_eq!(current["task"]["verification"], "passed");

    request["state"]["taskRecord"]["source"] = Value::Null;
    let unobserved = start(&request).unwrap()["context"].clone();
    assert_eq!(unobserved["stale"], false);
    assert!(unobserved.get("staleBecause").is_none());
    assert_eq!(unobserved["task"]["verification"], "unknown");
    assert_eq!(unobserved["task"]["status"], "working");
}
