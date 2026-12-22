//! What completes a task with an acceptance contract, driven as a host and an agent drive it:
//! Claude's hook payloads through `craft hook`, the agent's commands through the CLI. A pass
//! the agent reports never completes a check criterion; a run Craft observed does, for the
//! tree it ran on; a refusal changes nothing that was saved.
mod support;
use craft_engine::session::acceptance::contract_digest;
use craft_platform::{repository::snapshot, state};
use serde_json::{Value, json};
use std::path::Path;
use support::Repo;

const SESSION: &str = "S-done";
const CONTRACT: &str = include_str!("../../tests/fixtures/acceptance/contract.json");
const PASS: &str = "test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n";
const FAIL: &str = "test result: FAILED. 2 passed; 1 failed; 0 ignored; 0 measured\n";
/// A declared check Craft runs itself; Git stands in for the project's tool.
const PROJECT: &str = r#"{"formatVersion":1,
  "standards":[{"id":"lint","summary":"Lint","run":{"command":"git","args":["--version"]},
    "scope":{"paths":["src/"]}}]}"#;

fn contract() -> Value {
    serde_json::from_str(CONTRACT).unwrap()
}

/// A changed repository whose bound task carries `contract`.
fn started(name: &str, contract: &Value) -> Repo {
    let repo = Repo::new(
        name,
        &[
            ("src/value.rs", "pub fn value() -> u8 { 1 }\n"),
            (".craft/project.json", PROJECT),
        ],
    );
    claude(&repo, "session-start", json!({"source": "startup"}));
    let file = repo.input("contract.json", contract);
    repo.cli(&[
        "task-start",
        "--session",
        SESSION,
        "--task",
        "t1",
        "--goal",
        "Change value",
        "--file",
        "src",
        "--contract",
        &file,
    ])
    .unwrap();
    repo.write("src/value.rs", "pub fn value() -> u8 { 2 }\n");
    repo
}

fn claude(repo: &Repo, lifecycle: &str, mut payload: Value) -> String {
    payload["session_id"] = json!(SESSION);
    payload["cwd"] = json!(repo.path());
    let args = [
        "claude",
        lifecycle,
        "--package",
        "craft-delivery",
        "--handler",
        "deliver",
    ]
    .map(str::to_owned);
    let (wire, _) = craft_application::hook::run(&args, &mut payload.to_string().as_bytes());
    assert_eq!(wire.exit_code, 0, "{}", wire.stderr);
    wire.stdout
}

fn shell(repo: &Repo, call: &str, command: &str, exit: i64, output: &str) {
    let mut payload =
        json!({"tool_name": "Bash", "tool_input": {"command": command}, "tool_use_id": call});
    let lifecycle = if exit == 0 {
        payload["tool_response"] = json!({"stdout": output, "stderr": ""});
        "after-tool"
    } else {
        payload["error"] = json!(format!("Exit code {exit}\n{output}"));
        "after-tool-failure"
    };
    claude(repo, lifecycle, payload);
}

fn history(repo: &Repo) -> Value {
    let file = state::file(
        Path::new(repo.path()),
        "test-runs.json",
        false,
        Some(SESSION),
    )
    .unwrap();
    serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap()
}

fn run_count(repo: &Repo) -> usize {
    history(repo)["runs"].as_array().unwrap().len()
}

fn session(repo: &Repo) -> Value {
    repo.cli(&[
        "session",
        "--session",
        SESSION,
        "--bundle",
        &support::bundle(),
    ])
    .unwrap()
}

/// A record for both criteria; `extra` says where its result comes from.
fn record(contract: &Value, id: &str, extra: Value) -> Value {
    let mut record = json!({"id": id, "criterionIds": ["value", "error"], "scope": ["src"],
        "contract": contract_digest(contract).unwrap(), "checkId": "value-check", "kind": "check"});
    for (key, value) in extra.as_object().unwrap() {
        record[key] = value.clone();
    }
    record
}

/// What an agent writes by hand: a verified pass, with counts, on the current tree.
fn declared(repo: &Repo, contract: &Value, id: &str, source: &str) -> Value {
    let tree = snapshot::workspace(Path::new(repo.path()), None, false).unwrap();
    record(
        contract,
        id,
        json!({"binding": {"kind": "repository", "identity": craft_engine::session::source(&tree)},
            "artifact": "cargo test", "observedAt": "2026-12-22T08:00:00Z", "reporter": "agent",
            "basis": "cargo test", "support": "verified", "execution": "passed",
            "tests": {"runner": "cargo", "executed": 3, "failed": 0, "skipped": 0, "source": source}}),
    )
}

struct Report<'a> {
    stage: &'a str,
    outcome: &'a str,
    complete: bool,
    /// The digests the agent last read; the current ones when absent.
    expected: Option<&'a Value>,
}

const DONE: Report = Report {
    stage: "verify",
    outcome: "passed",
    complete: true,
    expected: None,
};
const NOTED: Report = Report {
    complete: false,
    ..DONE
};

fn report(repo: &Repo, records: Option<Value>, report: Report) -> Result<Value, String> {
    let bundle = support::bundle();
    let current = session(repo);
    let expected = report.expected.unwrap_or(&current);
    let mut args = vec![
        "task-step",
        "--session",
        SESSION,
        "--stage",
        report.stage,
        "--target",
        "value",
        "--approach",
        "edit",
        "--evidence",
        "tests",
        "--outcome",
        report.outcome,
        "--result",
        "Value changed",
        "--next",
        "Finish",
        "--bundle",
        &bundle,
    ];
    let ledger = records.map(|records| {
        repo.input(
            "ledger.json",
            &json!({"formatVersion": 2, "records": records}),
        )
    });
    if let Some(ledger) = &ledger {
        args.extend([
            "--acceptance-evidence",
            ledger,
            "--expected-task-contract",
            expected["taskContract"].as_str().unwrap(),
            "--expected-evidence-digest",
            expected["evidenceDigest"].as_str().unwrap(),
        ]);
    }
    if report.complete {
        args.push("--complete");
    }
    repo.cli(&args)
}

fn states(repo: &Repo) -> Vec<String> {
    let record = repo
        .cli(&["acceptance-view", "--view", "change", "--session", SESSION])
        .unwrap();
    record["steps"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|step| step["kind"] == "criterion")
        .map(|step| step["state"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn four_reported_passes_do_not_complete_and_a_refusal_changes_nothing_saved() {
    let contract = contract();
    let repo = started("done-reported", &contract);
    let four: Vec<Value> = (0..4)
        .map(|n| declared(&repo, &contract, &format!("said-{n}"), "declared"))
        .collect();
    // Recording them is a step, not a completion.
    let step = report(&repo, Some(json!(four)), NOTED).unwrap();
    assert_eq!(step["complete"], false);
    let saved = repo.session_state(SESSION, "t1");
    let checkpoint = || session(&repo)["checkpoint"].clone();
    let before = checkpoint();

    for stage in ["verify", "implement"] {
        let refused = report(&repo, Some(json!(four)), Report { stage, ..DONE }).unwrap_err();
        assert!(
            refused.contains("criteria value, error (reported only;"),
            "{refused}"
        );
    }
    assert_eq!(repo.session_state(SESSION, "t1"), saved);
    assert_eq!(checkpoint(), before);
    assert_eq!(states(&repo), ["unknown", "unknown"]);
    assert_eq!(session(&repo)["task"]["goalComplete"], false);

    // Observed counts are Craft's to give.
    let forged = json!([declared(&repo, &contract, "forged", "observed")]);
    let refused = report(&repo, Some(forged), DONE).unwrap_err();
    assert!(refused.contains("Craft did not observe"), "{refused}");
    // A green run the ledger does not link says nothing of the criteria.
    shell(&repo, "c1", "cargo test", 0, PASS);
    assert!(report(&repo, Some(json!(four)), DONE).is_err());
    assert_eq!(states(&repo), ["unknown", "unknown"]);
    // Linked, it completes, and every reader agrees.
    let linked = json!([record(&contract, "run", json!({"tests": "observed"}))]);
    let done = report(&repo, Some(linked), DONE).unwrap();
    assert_eq!(done["complete"], true, "{done}");
    assert_eq!(states(&repo), ["satisfied", "satisfied"]);
    assert_eq!(session(&repo)["task"]["goalComplete"], true);
}

#[test]
fn a_manual_criterion_takes_an_attestation_and_keeps_its_origin() {
    let mut contract = contract();
    for criterion in contract["criteria"].as_array_mut().unwrap() {
        criterion["evidenceKind"] = json!("manual");
    }
    let repo = started("done-manual", &contract);
    let mut attested = declared(&repo, &contract, "seen-by-qa", "declared");
    attested.as_object_mut().unwrap().remove("tests");
    let as_check = report(&repo, Some(json!([attested])), DONE).unwrap_err();
    assert!(as_check.contains("no current evidence"), "{as_check}");
    attested["kind"] = json!("manual");
    let done = report(&repo, Some(json!([attested])), DONE).unwrap();
    assert_eq!(done["complete"], true);
    let view = repo
        .cli(&["acceptance-view", "--view", "change", "--session", SESSION])
        .unwrap();
    let step = view["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|step| step["id"] == "criterion:value")
        .unwrap();
    assert_eq!(step["state"], "satisfied");
    assert_eq!(step["basis"], "reported");
    assert_eq!(step["reported"][0]["kind"], "manual");
}

#[test]
fn a_failure_is_not_hidden_by_another_pass_a_declared_receipt_or_a_new_ledger() {
    let contract = contract();
    let repo = started("done-failure", &contract);
    let linked = || {
        Some(json!([record(
            &contract,
            "run",
            json!({"tests": "observed"})
        )]))
    };
    let failed = Report {
        outcome: "quality-failure",
        ..NOTED
    };
    shell(&repo, "c1", "cargo test", 101, FAIL);
    report(&repo, linked(), failed).unwrap();
    assert_eq!(states(&repo), ["failed", "failed"]);
    // A pass of other tests leaves the failure deciding, at any stage.
    shell(&repo, "c2", "cargo test other", 0, PASS);
    let refused = report(
        &repo,
        linked(),
        Report {
            stage: "implement",
            ..DONE
        },
    )
    .unwrap_err();
    assert!(refused.contains("`cargo test`"), "{refused}");
    // The ledger cannot be replaced without it.
    let said = json!([declared(&repo, &contract, "run", "declared")]);
    for next in [json!([]), said] {
        let failed = Report {
            outcome: "quality-failure",
            ..NOTED
        };
        let dropped = report(&repo, Some(next), failed).unwrap_err();
        assert!(dropped.contains("acceptance:dropped-failure"), "{dropped}");
    }
    // Fixed: the failure is of an earlier tree. A declared pass still does not close the
    // failure Craft saw.
    repo.write("src/value.rs", "pub fn value() -> u8 { 3 }\n");
    report(&repo, None, NOTED).unwrap();
    let attempts = repo.session_state(SESSION, "t1")["attempts"].clone();
    assert_eq!(attempts[0]["observed"], "failed");
    assert!(attempts[1].get("observed").is_none(), "{attempts}");
    assert_eq!(
        craft_engine::session::unresolved(attempts.as_array().unwrap()),
        [0]
    );
    shell(&repo, "c3", "cargo test", 0, PASS);
    let done = report(&repo, linked(), DONE).unwrap();
    assert_eq!(done["complete"], true, "{done}");
}

#[test]
fn an_observed_failure_holds_a_task_without_a_contract_too() {
    let repo = Repo::new("done-plain", &[("src/value.rs", "1\n")]);
    repo.cli(&[
        "task-start",
        "--session",
        SESSION,
        "--task",
        "t1",
        "--goal",
        "Change value",
        "--file",
        "src",
    ])
    .unwrap();
    // Without a contract the completion stands as the agent's statement, not as verified.
    let done = report(&repo, None, DONE).unwrap();
    assert_eq!(done["complete"], true);
    assert_eq!(done["acceptance"]["assurance"], "declared");
    assert_eq!(done["acceptance"]["complete"], false);
    shell(&repo, "c1", "cargo test", 101, FAIL);
    report(
        &repo,
        None,
        Report {
            outcome: "quality-failure",
            ..NOTED
        },
    )
    .unwrap();
    repo.write("src/value.rs", "2\n");
    let refused = report(&repo, None, DONE).unwrap_err();
    assert!(
        refused.contains("verify value (quality-failure Craft observed"),
        "{refused}"
    );
    shell(&repo, "c2", "cargo test", 0, PASS);
    assert_eq!(report(&repo, None, DONE).unwrap()["complete"], true);
}

#[test]
fn a_background_result_counts_once_it_arrives_and_never_before() {
    let contract = contract();
    let repo = started("done-background", &contract);
    let linked = || {
        Some(json!([record(
            &contract,
            "run",
            json!({"tests": "observed"})
        )]))
    };
    let output = repo.root.with_extension("inputs").join("b1.output");
    std::fs::write(&output, PASS).unwrap();
    let start = json!({"tool_name": "Bash", "tool_use_id": "c1",
        "tool_input": {"command": "cargo test", "run_in_background": true},
        "tool_response": {"stdout": "", "stderr": "", "backgroundTaskId": "b1", "backgroundOutputPath": output}});
    claude(&repo, "after-tool", start.clone());
    claude(&repo, "after-tool", start);
    assert_eq!(run_count(&repo), 0);
    let refused = report(&repo, linked(), DONE).unwrap_err();
    assert!(refused.contains("no test run observed"), "{refused}");
    assert_eq!(states(&repo), ["missing", "missing"]);

    let ended = |task: &str| json!({"prompt": format!("<task-notification>\n<task-id>{task}</task-id>\n<status>completed</status>\n<summary>Background command \"tests\" completed (exit code 0)</summary>\n</task-notification>")});
    // Another task's notice is not this run's; this one's, repeated, is one run.
    claude(&repo, "before-prompt", ended("b9"));
    assert_eq!(run_count(&repo), 0);
    claude(&repo, "before-prompt", ended("b1"));
    claude(&repo, "before-prompt", ended("b1"));
    assert_eq!(run_count(&repo), 1);
    assert_eq!(report(&repo, linked(), DONE).unwrap()["complete"], true);
}

#[test]
fn a_background_result_speaks_for_the_tree_it_started_on() {
    let contract = contract();
    let repo = started("done-background-stale", &contract);
    let output = repo.root.with_extension("inputs").join("b1.output");
    std::fs::write(&output, PASS).unwrap();
    claude(
        &repo,
        "after-tool",
        json!({"tool_name": "Bash", "tool_input": {"command": "cargo test", "run_in_background": true},
            "tool_response": {"backgroundTaskId": "b1", "backgroundOutputPath": output}}),
    );
    repo.write("src/value.rs", "pub fn value() -> u8 { 9 }\n");
    claude(
        &repo,
        "before-prompt",
        json!({"prompt": "<task-notification><task-id>b1</task-id><status>completed</status><summary>(exit code 0)</summary></task-notification>"}),
    );
    assert_eq!(run_count(&repo), 1);
    let linked = json!([record(&contract, "run", json!({"tests": "observed"}))]);
    let refused = report(&repo, Some(linked), DONE).unwrap_err();
    assert!(refused.contains("on the current tree"), "{refused}");
}

#[test]
fn a_tool_event_delivered_twice_is_one_run() {
    let repo = started("done-twice", &contract());
    shell(&repo, "c1", "cargo test", 0, PASS);
    shell(&repo, "c1", "cargo test", 0, PASS);
    assert_eq!(run_count(&repo), 1);
    shell(&repo, "c2", "cargo test", 0, PASS);
    assert_eq!(run_count(&repo), 2);
}

#[test]
fn a_declared_project_check_is_evidence_only_from_its_own_run() {
    let mut contract = contract();
    contract["context"]["checks"][0]["id"] = json!("lint");
    for criterion in contract["criteria"].as_array_mut().unwrap() {
        criterion["checkIds"] = json!(["lint"]);
    }
    let repo = started("done-check", &contract);
    let linked = || {
        Some(json!([record(
            &contract,
            "run",
            json!({"checkId": "lint", "tests": "observed"})
        )]))
    };
    // A green test suite is not the lint run the criterion names.
    shell(&repo, "c1", "cargo test", 0, PASS);
    let refused = report(&repo, linked(), DONE).unwrap_err();
    assert!(refused.contains("no craft check run of lint"), "{refused}");
    repo.cli(&["check", "--session", SESSION]).unwrap();
    let done = report(&repo, linked(), DONE).unwrap();
    assert_eq!(done["complete"], true, "{done}");
    assert_eq!(
        done["acceptance"]["records"][0]["tests"]["runner"],
        "craft check lint"
    );
}

#[test]
fn a_named_project_check_serves_a_criterion_with_its_own_check_id() {
    let contract = contract();
    let repo = started("done-named-check", &contract);
    repo.cli(&["check", "--session", SESSION]).unwrap();
    let named = json!([record(&contract, "run", json!({"tests": "observed:lint"}))]);
    assert_eq!(report(&repo, Some(named), DONE).unwrap()["complete"], true);
}

#[test]
fn committing_the_verified_tree_keeps_it_complete_and_an_amended_one_does_not() {
    let contract = contract();
    let repo = started("done-commit", &contract);
    shell(&repo, "c1", "cargo test", 0, PASS);
    // The project's own commit check has to pass before the session may commit.
    repo.cli(&["check", "--session", SESSION]).unwrap();
    let commit = |args: &[&str]| {
        let call = json!({"tool_name": "Bash", "tool_input": {"command": format!("git {}", args.join(" "))}});
        claude(&repo, "before-tool", call.clone());
        repo.git(args);
        let mut after = call;
        after["tool_response"] = json!({"stdout": "ok", "stderr": ""});
        claude(&repo, "after-tool", after);
    };
    commit(&["commit", "-qam", "change"]);
    // Verified, then committed, then completed: the run still speaks for the tree.
    let linked = json!([record(&contract, "run", json!({"tests": "observed"}))]);
    let done = report(&repo, Some(linked), DONE).unwrap();
    assert_eq!(done["complete"], true, "{done}");
    commit(&["commit", "-q", "--amend", "-m", "reworded"]);
    assert_eq!(session(&repo)["task"]["goalComplete"], true);
    assert_eq!(states(&repo), ["satisfied", "satisfied"]);

    repo.write("src/value.rs", "pub fn value() -> u8 { 4 }\n");
    repo.cli(&["check", "--session", SESSION]).unwrap();
    commit(&["commit", "-qa", "--amend", "--no-edit"]);
    let stale = session(&repo);
    assert_eq!(stale["task"]["goalComplete"], false, "{stale}");
    assert_eq!(states(&repo), ["stale", "stale"]);
    assert!(report(&repo, None, DONE).is_err());
}

/// A failure recorded before the tree was committed stays the same failure after: the agent
/// may resubmit it as saved, and cannot leave it out.
#[test]
fn a_committed_failure_is_still_kept_and_still_recognised() {
    let contract = contract();
    let repo = started("done-commit-failure", &contract);
    shell(&repo, "c1", "cargo test", 101, FAIL);
    let failed = || Report {
        outcome: "quality-failure",
        ..NOTED
    };
    let linked = json!([record(&contract, "run", json!({"tests": "observed"}))]);
    report(&repo, Some(linked), failed()).unwrap();
    let saved = repo.session_state(SESSION, "t1")["taskRecord"]["acceptanceEvidence"].clone();
    repo.cli(&["check", "--session", SESSION]).unwrap();
    let call = json!({"tool_name": "Bash", "tool_input": {"command": "git commit -qam change"}});
    claude(&repo, "before-tool", call.clone());
    repo.git(&["commit", "-qam", "change"]);
    let mut after = call;
    after["tool_response"] = json!({"stdout": "ok", "stderr": ""});
    claude(&repo, "after-tool", after);
    assert_eq!(states(&repo), ["failed", "failed"]);
    report(&repo, Some(saved["records"].clone()), failed()).unwrap();
    let dropped = report(&repo, Some(json!([])), failed()).unwrap_err();
    assert!(dropped.contains("acceptance:dropped-failure"), "{dropped}");
}

#[test]
fn another_checkout_or_a_changed_scope_does_not_inherit_the_completion() {
    let contract = contract();
    let repo = started("done-switch", &contract);
    shell(&repo, "c1", "cargo test", 0, PASS);
    let linked = json!([record(&contract, "run", json!({"tests": "observed"}))]);
    report(&repo, Some(linked), DONE).unwrap();
    // The same task over other files starts its evidence again.
    let file = repo.input("contract.json", &contract);
    repo.cli(&[
        "task-start",
        "--session",
        SESSION,
        "--task",
        "t1",
        "--goal",
        "Change value",
        "--file",
        "src",
        "--file",
        "docs",
        "--contract",
        &file,
    ])
    .unwrap();
    assert_eq!(session(&repo)["task"]["goalComplete"], false);
    repo.git(&["switch", "-qc", "elsewhere"]);
    let refused = repo.cli(&[
        "task-step",
        "--session",
        SESSION,
        "--stage",
        "verify",
        "--target",
        "value",
        "--approach",
        "edit",
        "--evidence",
        "tests",
        "--outcome",
        "passed",
        "--result",
        "Done",
        "--complete",
        "--bundle",
        &support::bundle(),
    ]);
    assert!(refused.is_err());
}

#[test]
fn a_delayed_writer_cannot_replace_a_newer_ledger() {
    let contract = contract();
    let repo = started("done-delayed", &contract);
    shell(&repo, "c1", "cargo test", 0, PASS);
    report(&repo, None, NOTED).unwrap();
    let read_earlier = session(&repo);
    let linked = || {
        Some(json!([record(
            &contract,
            "run",
            json!({"tests": "observed"})
        )]))
    };
    report(&repo, linked(), NOTED).unwrap();
    let saved = repo.session_state(SESSION, "t1");
    let late = Report {
        expected: Some(&read_earlier),
        ..DONE
    };
    let refused = report(&repo, linked(), late).unwrap_err();
    assert!(refused.contains("ledger changed"), "{refused}");
    assert_eq!(repo.session_state(SESSION, "t1"), saved);
}

#[test]
fn a_ledger_file_does_not_vouch_for_its_own_observations() {
    let contract = contract();
    let repo = started("done-view", &contract);
    let forged = declared(&repo, &contract, "forged", "observed");
    let identity = forged["binding"]["identity"].as_str().unwrap().to_owned();
    let file = repo.input("contract.json", &contract);
    let ledger = repo.input(
        "ledger.json",
        &json!({"formatVersion": 2, "records": [forged]}),
    );
    let view = repo
        .cli(&[
            "acceptance-view",
            "--view",
            "product",
            "--contract",
            &file,
            "--acceptance-evidence",
            &ledger,
            "--current-kind",
            "repository",
            "--current-identity",
            &identity,
        ])
        .unwrap();
    assert_eq!(view["coverage"]["complete"], false);
    assert_eq!(view["criteria"][0]["acceptance"]["reason"], "reported-only");
}
