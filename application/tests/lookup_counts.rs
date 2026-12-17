//! Each session counts the searches the model ran that a hook lookup could answer: answered,
//! or skipped with one reason. An event the host sends twice and a tool call that is no search
//! leave the totals alone, and `craft session` shows the same counts as text and JSON.
mod support;
use serde_json::{Value, json};
use std::path::Path;
use support::Repo;

const ANSWERED: &str = "Project Intelligence for the search just run";
const INDEXING: &str = "Project Intelligence is still indexing this project";

fn hook(repo: &Repo, payload: Value) -> String {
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
    let mut payload = payload;
    payload["session_id"] = json!("S1");
    payload["cwd"] = json!(repo.path());
    let (wire, _) = craft_application::hook::run(&args, &mut payload.to_string().as_bytes());
    assert_eq!(wire.exit_code, 0, "{}", wire.stderr);
    wire.stdout
}

fn grep(repo: &Repo, call: &str, pattern: &str) -> String {
    hook(
        repo,
        json!({"tool_name": "Grep", "tool_input": {"pattern": pattern}, "tool_use_id": call}),
    )
}

fn bash(repo: &Repo, call: &str, command: &str) -> String {
    hook(
        repo,
        json!({"tool_name": "Bash", "tool_input": {"command": command}, "tool_use_id": call,
            "tool_response": {"stdout": "", "stderr": ""}}),
    )
}

fn record(repo: &Repo) -> Value {
    let file =
        craft_platform::state::file(Path::new(repo.path()), "delivered.json", false, Some("S1"))
            .unwrap();
    std::fs::read_to_string(file).map_or(Value::Null, |text| serde_json::from_str(&text).unwrap())
}

fn searches(repo: &Repo) -> Value {
    craft_engine::session::delivered::searches(&record(repo))
}

fn project(name: &str) -> Repo {
    let repo = Repo::new(
        name,
        &[
            (
                "Policy.java",
                "class Policy {\n  long apply(long cents) { return cents; }\n}\n",
            ),
            (
                "Checkout.java",
                "class Checkout {\n  long finish(Policy p) {\n    return p.apply(10);\n  }\n}\n",
            ),
        ],
    );
    repo.write(".craft/telemetry.json", r#"{"local":false}"#);
    repo
}

#[test]
fn searches_reconcile_with_answers_and_one_reason_per_skip() {
    let repo = project("lookup-counts");
    // The session's background indexing holds the store while the first searches arrive.
    let database = craft_platform::state::shared(Path::new(repo.path()), "intelligence", true)
        .unwrap()
        .join("project.sqlite");
    let indexing = craft_platform::repository::database_guard(&database).unwrap();
    assert!(grep(&repo, "c1", "apply").contains(INDEXING));
    // The note is said once; the next search while indexing is still counted as not ready.
    assert_eq!(grep(&repo, "c2", "apply"), "");
    let cold = searches(&repo);
    assert_eq!(cold["reasons"], json!({"index-not-ready": 2}), "{cold}");
    assert_eq!(cold["answered"], 0, "the note answered nothing");
    assert_eq!(
        craft_engine::session::delivered::counts(&record(&repo))["lookupsAnswered"],
        0
    );
    // Replayed events and calls that are no search leave the totals alone.
    grep(&repo, "c2", "apply");
    hook(
        &repo,
        json!({"tool_name": "Read", "tool_input": {"file_path": "Policy.java"}, "tool_use_id": "r1"}),
    );
    hook(
        &repo,
        json!({"tool_name": "Glob", "tool_input": {"pattern": "apply"}, "tool_use_id": "g1"}),
    );
    hook(
        &repo,
        json!({"tool_name": "mcp__files__match", "tool_input": {"pattern": "apply"},
            "tool_use_id": "m1"}),
    );
    bash(&repo, "b1", "ls -la");
    bash(&repo, "b2", "git commit -m 'fix grep parsing'");
    assert_eq!(searches(&repo), cold);
    drop(indexing);
    // Searches no lookup answers, each with its reason.
    assert_eq!(bash(&repo, "b3", "ps aux | grep java"), "");
    assert_eq!(bash(&repo, "b4", "sudo rg apply ."), "");
    assert_eq!(grep(&repo, "c3", "apply.*cents"), "");
    // A warm hit: a slow runner may hear the index is not ready, or exceed the search's
    // refresh time, before the answer; each such search counts with its reason.
    let mut answered = None;
    for n in 0..20 {
        let call = format!("w{n}");
        if grep(&repo, &call, "apply").contains(ANSWERED) {
            answered = Some(call);
            break;
        }
    }
    let answered = answered.expect("an answered search");
    let warm = searches(&repo);
    assert_eq!(warm["answered"], 1, "{warm}");
    for (reason, n) in [
        ("not-code", 1),
        ("unsupported-form", 1),
        ("not-identifier", 1),
    ] {
        assert_eq!(warm["reasons"][reason], n, "{reason}: {warm}");
    }
    let skipped: u64 = warm["reasons"]
        .as_object()
        .unwrap()
        .values()
        .map(|n| n.as_u64().unwrap())
        .sum();
    assert_eq!(warm["skipped"], skipped);
    assert_eq!(warm["searches"], skipped + 1);
    // The answered call replayed: its answer is not injected again and nothing is counted.
    assert_eq!(grep(&repo, &answered, "apply"), "");
    assert_eq!(searches(&repo), warm);
    // The same answer for a new search is a repeat.
    assert_eq!(grep(&repo, "again", "apply"), "");
    assert_eq!(
        searches(&repo)["reasons"]["repeated"],
        1,
        "{}",
        searches(&repo)
    );
    // Only counts and hashes are kept.
    let text = record(&repo).to_string();
    for kept in ["apply", "grep", "sudo", "Policy", "java"] {
        assert!(!text.contains(kept), "{kept} in {text}");
    }

    // `craft session` shows the same totals in one line and under `delivered.searches`.
    let status = repo
        .cli(&[
            "session",
            "--session",
            "S1",
            "--bundle",
            repo.path(),
            "--json",
        ])
        .unwrap();
    assert_eq!(status["delivered"]["searches"], searches(&repo));
    let argv: Vec<String> = [
        "session",
        "--root",
        repo.path(),
        "--session",
        "S1",
        "--bundle",
        repo.path(),
    ]
    .iter()
    .map(|a| a.to_string())
    .collect();
    let shown = craft_application::cli::run(&argv);
    assert_eq!(shown.exit_code, 0, "{}", shown.stderr);
    let line = craft_engine::session::delivered::searches_line(&searches(&repo)).unwrap();
    assert!(line.starts_with("Searches: "), "{line}");
    assert!(shown.stdout.lines().any(|l| l == line), "{}", shown.stdout);
}

#[test]
fn a_failed_hook_counts_the_search_it_left_unanswered() {
    let repo = project("lookup-failed");
    repo.write(".craft/project.json", "{ not json");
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
        "tool_input": {"pattern": "apply"}, "tool_use_id": "f1"});
    for _ in 0..2 {
        craft_application::hook::run(&args, &mut payload.to_string().as_bytes());
    }
    let record = record(&repo);
    assert_eq!(record["hooks"]["failed"], 2, "{record}");
    assert_eq!(
        craft_engine::session::delivered::searches(&record),
        json!({"searches": 1, "answered": 0, "skipped": 1, "reasons": {"failed": 1},
            "withheld": {}})
    );
}
