//! A hook delivers only answers the index proves, so when the index cannot answer a search the
//! hook spends no literal search of the project on it: on a large checkout that search alone
//! outlasts the hook's deadline. The search is still counted with its reason.
mod support;
use serde_json::{Value, json};
use std::fs;
use support::Repo;

fn grep(repo: &Repo, call: &str) -> String {
    let args: Vec<String> = [
        "claude",
        "after-tool",
        "--package",
        "craft-delivery",
        "--handler",
        "deliver",
    ]
    .iter()
    .map(|a| a.to_string())
    .collect();
    let payload = json!({"session_id": "S1", "cwd": repo.path(), "tool_name": "Grep",
        "tool_input": {"pattern": "apply"}, "tool_use_id": call});
    let (wire, _) = craft_application::hook::run(&args, &mut payload.to_string().as_bytes());
    assert_eq!(wire.exit_code, 0, "{}", wire.stderr);
    wire.stdout
}

/// The lookups recorded, newest last: the hook's own and any literal search it ran.
fn discoveries(repo: &Repo) -> Vec<Value> {
    let log = fs::read_to_string(repo.root.join(".craft/state/telemetry/events.jsonl"))
        .unwrap_or_default();
    log.lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|event| event["name"] == "discovery.completed")
        .map(|event| event["attributes"].clone())
        .collect()
}

fn searches(repo: &Repo) -> Value {
    let file = craft_platform::state::file(
        std::path::Path::new(repo.path()),
        "delivered.json",
        false,
        Some("S1"),
    )
    .unwrap();
    let record = serde_json::from_str(&fs::read_to_string(file).unwrap()).unwrap();
    craft_engine::session::delivered::searches(&record)
}

#[test]
fn a_search_the_index_cannot_answer_runs_no_literal_search_in_the_hook() {
    let repo = Repo::new(
        "lookup-cost",
        &[
            (
                "Policy.java",
                "class Policy {\n  long apply(long c) { return c; }\n}\n",
            ),
            (
                "Checkout.java",
                "class Checkout {\n  long go(Policy p) { return p.apply(1); }\n}\n",
            ),
            (
                ".craft/project.json",
                r#"{"formatVersion":1,"evidence":{"enabled":false}}"#,
            ),
        ],
    );
    assert_eq!(grep(&repo, "c1"), "", "a disabled index adds no context");
    let recorded = discoveries(&repo);
    assert_eq!(
        recorded.len(),
        1,
        "only the hook's own lookup: {recorded:?}"
    );
    assert_eq!(
        (&recorded[0]["reason"], &recorded[0]["withheld"]),
        (&json!("incomplete"), &json!("not-indexed"))
    );
    let counted = searches(&repo);
    assert_eq!(
        (&counted["searches"], &counted["reasons"]),
        (&json!(1), &json!({"withheld": 1}))
    );
}
