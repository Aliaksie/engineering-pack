//! One corpus of evidence read by every surface that states a verification verdict: the same
//! case must read as verified on all of them or on none. Cases are made as a host and an agent
//! make them, Claude's hook payloads through `craft hook` and commands through the CLI, and
//! every reader is a new command over the saved records, as after a restart.
mod support;
use craft_engine::session::acceptance::contract_digest;
use craft_platform::{repository::snapshot, state};
use serde_json::{Value, json};
use std::path::Path;
use support::Repo;

const SESSION: &str = "S-readers";
const CONTRACT: &str = include_str!("../../tests/fixtures/acceptance/contract.json");
const PASS: &str = "test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n";
const FAIL: &str = "test result: FAILED. 2 passed; 1 failed; 0 ignored; 0 measured\n";

/// Four required criteria, each answered by the same check.
fn contract() -> Value {
    let mut contract: Value = serde_json::from_str(CONTRACT).unwrap();
    let criterion = contract["criteria"][0].clone();
    contract["criteria"] = (1..=4)
        .map(|n| {
            let mut criterion = criterion.clone();
            criterion["id"] = json!(format!("c{n}"));
            criterion["required"] = json!(true);
            criterion
        })
        .collect();
    contract
}

fn started(name: &str, contract: Option<&Value>) -> Repo {
    let repo = Repo::new(name, &[("src/value.rs", "pub fn value() -> u8 { 1 }\n")]);
    claude(&repo, "session-start", json!({"source": "startup"}));
    let file = contract.map(|contract| repo.input("contract.json", contract));
    let mut args = vec![
        "task-start",
        "--session",
        SESSION,
        "--task",
        "t1",
        "--goal",
        "Change value",
        "--file",
        "src",
    ];
    if let Some(file) = &file {
        args.extend(["--contract", file]);
    }
    repo.cli(&args).unwrap();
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

/// What the turn's end tells the agent; empty when the stop is not held.
fn turn_end(repo: &Repo) -> String {
    let said = claude(repo, "turn-end", json!({"stop_hook_active": false}));
    serde_json::from_str::<Value>(&said).map_or(String::new(), |output| {
        output["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    })
}

fn text(repo: &Repo, args: &[&str]) -> String {
    let mut argv = vec![args[0].to_owned(), "--root".into(), repo.path().into()];
    argv.extend(args[1..].iter().map(|arg| arg.to_string()));
    let outcome = craft_application::cli::run(&argv);
    assert_eq!(outcome.exit_code, 0, "{args:?}: {}", outcome.stderr);
    outcome.stdout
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

fn view(repo: &Repo, name: &str) -> Value {
    repo.cli(&["acceptance-view", "--view", name, "--session", SESSION])
        .unwrap()
}

/// A record of `criteria` that takes the run Craft observed.
fn linked(contract: &Value, id: &str, criteria: &[&str]) -> Value {
    json!({"id": id, "criterionIds": criteria, "scope": ["src"], "kind": "check",
        "contract": contract_digest(contract).unwrap(), "checkId": "value-check", "tests": "observed"})
}

/// A record the agent wrote by hand on the current tree.
fn reported(repo: &Repo, contract: &Value, id: &str, criteria: &[&str], kind: &str) -> Value {
    let tree = snapshot::workspace(Path::new(repo.path()), None, false).unwrap();
    json!({"id": id, "criterionIds": criteria, "scope": ["src"], "kind": kind,
        "contract": contract_digest(contract).unwrap(), "checkId": "value-check",
        "binding": {"kind": "repository", "identity": craft_engine::session::source(&tree)},
        "artifact": "report", "observedAt": "2026-12-22T08:00:00Z", "reporter": "agent",
        "basis": "looked", "support": "verified", "execution": "passed"})
}

/// `task-step` with `records`; `Err` is its refusal.
fn step(
    repo: &Repo,
    records: Option<Value>,
    outcome: &str,
    complete: bool,
) -> Result<Value, String> {
    let bundle = support::bundle();
    let current = session(repo);
    let mut args = vec![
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
        outcome,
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
            current["taskContract"].as_str().unwrap(),
            "--expected-evidence-digest",
            current["evidenceDigest"].as_str().unwrap(),
        ]);
    }
    if complete {
        args.push("--complete");
    }
    repo.cli(&args)
}

/// A task completed on four linked passes.
fn completed(name: &str) -> Repo {
    let contract = contract();
    let repo = started(name, Some(&contract));
    shell(&repo, "p1", "cargo test", 0, PASS);
    let ledger = json!([linked(&contract, "run", &["c1", "c2", "c3", "c4"])]);
    let done = step(&repo, Some(ledger), "passed", true).unwrap();
    assert_eq!(done["complete"], true, "{done}");
    repo
}

/// Whether each reader calls the task's acceptance met, by name.
fn verdicts(repo: &Repo) -> Vec<(&'static str, bool)> {
    let status = session(repo);
    let recovered = repo
        .cli(&["checkpoint-read", "--session", SESSION])
        .unwrap();
    let recovery = &recovered["taskRecovery"];
    let mut found = vec![
        ("session", status["acceptance"]["complete"] == true),
        (
            "checkpoint-read",
            recovery["acceptance"]["complete"] == true,
        ),
        (
            "resume",
            recovered["resume"]["acceptance"]["complete"] == true,
        ),
        ("change view", view(repo, "change")["quiet"] == true),
        (
            "session text",
            text(
                repo,
                &[
                    "session",
                    "--session",
                    SESSION,
                    "--bundle",
                    &support::bundle(),
                ],
            )
            .contains("Acceptance: attributed; complete"),
        ),
    ];
    for name in ["qa", "product", "architecture"] {
        let view = view(repo, name);
        found.push((name, view["coverage"]["complete"] == true));
        found.push((
            "changeRecord of a view",
            view["changeRecord"]["quiet"] == true,
        ));
    }
    found
}

/// Every reader gives `expected`, and a completed task reads so only where it is met.
fn agree(repo: &Repo, case: &str, expected: bool) {
    let verdicts = verdicts(repo);
    let differ: Vec<&str> = verdicts
        .iter()
        .filter(|(_, met)| *met != expected)
        .map(|(name, _)| *name)
        .collect();
    assert!(
        differ.is_empty(),
        "{case}: expected {expected}, but not in {differ:?}"
    );
    if !expected {
        assert_eq!(session(repo)["task"]["goalComplete"], false, "{case}");
    }
}

#[test]
fn three_of_four_and_four_reported_passes_are_verified_nowhere() {
    let contract = contract();
    let repo = started("readers-partial", Some(&contract));
    agree(&repo, "nothing recorded", false);
    shell(&repo, "p1", "cargo test", 0, PASS);
    let three = json!([linked(&contract, "run", &["c1", "c2", "c3"])]);
    step(&repo, Some(three), "passed", false).unwrap();
    agree(&repo, "three of four", false);
    let four = json!([reported(
        &repo,
        &contract,
        "said",
        &["c1", "c2", "c3", "c4"],
        "check"
    )]);
    step(&repo, Some(four), "passed", false).unwrap();
    agree(&repo, "four reported", false);
    assert!(step(&repo, None, "passed", true).is_err());
}

#[test]
fn four_linked_passes_are_verified_everywhere_until_the_source_changes() {
    let repo = completed("readers-linked");
    agree(&repo, "four linked", true);
    let before = std::fs::read_to_string(repo.root.join("src/value.rs")).unwrap();
    repo.write("src/value.rs", "pub fn value() -> u8 { 3 }\n");
    agree(&repo, "changed source", false);
    repo.write("src/value.rs", &before);
    agree(&repo, "restored source", true);
    // A rollback to the commit before the change is another tree.
    repo.git(&["checkout", "-q", "--", "src"]);
    agree(&repo, "rolled back", false);
}

#[test]
fn a_test_seen_failing_after_the_pass_holds_every_reader() {
    let repo = completed("readers-late-failure");
    shell(&repo, "f1", "cargo test", 101, FAIL);
    shell(&repo, "f1", "cargo test", 101, FAIL);
    agree(&repo, "failed since", false);
    shell(&repo, "p2", "cargo test", 0, PASS);
    agree(&repo, "passed again", true);
}

#[test]
fn a_test_seen_failing_holds_manual_criteria_as_it_holds_the_completion() {
    let mut contract = contract();
    for criterion in contract["criteria"].as_array_mut().unwrap() {
        criterion["evidenceKind"] = json!("manual");
    }
    let repo = started("readers-manual", Some(&contract));
    let seen = json!([reported(
        &repo,
        &contract,
        "seen",
        &["c1", "c2", "c3", "c4"],
        "manual"
    )]);
    step(&repo, Some(seen), "passed", true).unwrap();
    agree(&repo, "attested", true);
    shell(&repo, "f1", "cargo test", 101, FAIL);
    agree(&repo, "attested, tests failed since", false);
}

#[test]
fn an_open_attempt_or_decision_holds_every_reader() {
    let repo = completed("readers-attempt");
    let attempt = repo.input(
        "attempt.json",
        &json!({"operation": "verify", "target": "other", "approach": "probe",
            "outcome": "quality-failure", "evidence": "probe"}),
    );
    repo.cli(&[
        "session-attempt",
        "--session",
        SESSION,
        "--task",
        "t1",
        "--data",
        &attempt,
    ])
    .unwrap();
    agree(&repo, "open attempt", false);

    let mut contract = contract();
    contract["decisions"] =
        json!([{"id": "d1", "description": "Which rounding", "blocking": true, "resolved": false}]);
    let repo = started("readers-decision", Some(&contract));
    shell(&repo, "p1", "cargo test", 0, PASS);
    let all = json!([linked(&contract, "run", &["c1", "c2", "c3", "c4"])]);
    step(&repo, Some(all), "passed", false).unwrap();
    agree(&repo, "open decision", false);
}

#[test]
fn a_task_without_a_contract_is_not_complete_once_its_tests_are_seen_failing() {
    let repo = started("readers-plain", None);
    assert_eq!(step(&repo, None, "passed", true).unwrap()["complete"], true);
    assert_eq!(session(&repo)["task"]["goalComplete"], true);
    assert_eq!(session(&repo)["acceptance"]["complete"], false);
    shell(&repo, "f1", "cargo test", 101, FAIL);
    assert_eq!(session(&repo)["task"]["goalComplete"], false);
    let recovered = repo
        .cli(&["checkpoint-read", "--session", SESSION])
        .unwrap();
    assert_eq!(recovered["taskRecovery"]["task"]["goalComplete"], false);
    assert_eq!(view(&repo, "change")["quiet"], false);
}

#[test]
fn unread_or_truncated_records_are_never_a_pass() {
    let repo = completed("readers-unread");
    let root = Path::new(repo.path());
    let runs = state::file(root, "test-runs.json", false, Some(SESSION)).unwrap();
    let whole = std::fs::read(&runs).unwrap();
    std::fs::write(&runs, &whole[..whole.len() / 2]).unwrap();
    agree(&repo, "truncated test runs", false);
    assert!(
        view(&repo, "change")["unread"]
            .as_array()
            .unwrap()
            .contains(&json!("test-runs"))
    );
    std::fs::write(&runs, &whole).unwrap();
    agree(&repo, "restored test runs", true);

    let task = repo.session_file(SESSION, "t1");
    let whole = std::fs::read(&task).unwrap();
    std::fs::write(&task, &whole[..whole.len() / 2]).unwrap();
    assert_ne!(view(&repo, "change")["quiet"], true);
    assert_ne!(session(&repo)["acceptance"]["complete"], true);
    assert_ne!(session(&repo)["task"]["goalComplete"], true);
}

#[test]
fn evidence_for_this_tree_is_not_evidence_for_another_build() {
    let repo = completed("readers-artifact");
    for build in ["build-2", "build-1"] {
        for name in ["qa", "product", "architecture"] {
            let view = repo
                .cli(&[
                    "acceptance-view",
                    "--view",
                    name,
                    "--session",
                    SESSION,
                    "--current-kind",
                    "environment",
                    "--current-identity",
                    build,
                ])
                .unwrap();
            assert_eq!(view["coverage"]["complete"], false, "{name} {build}");
        }
    }
}

#[test]
fn a_failure_the_earlier_session_saw_is_handed_over_with_the_task() {
    let contract = contract();
    let repo = started("readers-handoff", Some(&contract));
    shell(&repo, "p1", "cargo test", 0, PASS);
    let all = json!([linked(&contract, "run", &["c1", "c2", "c3", "c4"])]);
    step(&repo, Some(all), "passed", false).unwrap();
    shell(&repo, "f1", "cargo test", 101, FAIL);
    agree(&repo, "before the handoff", false);
    let from = state::location(Path::new(repo.path()), Some(SESSION))
        .unwrap()
        .session_id;
    let adopted = repo
        .cli(&["task-adopt", "--session", "S-next", "--from", &from])
        .unwrap();
    assert_eq!(
        adopted["context"]["acceptance"]["complete"], false,
        "{adopted}"
    );
    assert_eq!(adopted["resume"]["acceptance"]["complete"], false);
    let next = repo
        .cli(&[
            "session",
            "--session",
            "S-next",
            "--bundle",
            &support::bundle(),
        ])
        .unwrap();
    assert_eq!(next["acceptance"]["complete"], false);
}

#[test]
fn a_late_failure_is_said_once_and_counted_once() {
    let repo = completed("readers-late-notice");
    let output = repo.root.with_extension("inputs").join("b1.output");
    std::fs::write(&output, FAIL).unwrap();
    claude(
        &repo,
        "after-tool",
        json!({"tool_name": "Bash", "tool_use_id": "b",
        "tool_input": {"command": "cargo test", "run_in_background": true},
        "tool_response": {"backgroundTaskId": "b1", "backgroundOutputPath": output}}),
    );
    assert_eq!(turn_end(&repo), "");
    agree(&repo, "result not arrived", true);
    let ended = json!({"prompt": "<task-notification><task-id>b1</task-id><status>completed</status><summary>(exit code 101)</summary></task-notification>"});
    claude(&repo, "before-prompt", ended.clone());
    claude(&repo, "before-prompt", ended);
    agree(&repo, "late failure", false);
    let said = turn_end(&repo);
    assert!(said.contains("criterion:c1"), "{said}");
    assert_eq!(turn_end(&repo), "");
    assert_eq!(session(&repo)["delivered"]["claimsContradicted"], 4);
    // Reporting completion again over the same failing run is the same refusal.
    for _ in 0..2 {
        assert!(step(&repo, None, "passed", true).is_err());
    }
    assert_eq!(session(&repo)["delivered"]["testsRefuted"], 1);
}

/// A session whose plan task `t1` was reported complete, with `t2` ready after it.
fn planned(name: &str) -> Repo {
    let repo = Repo::new(name, &[("src/value.rs", "pub fn value() -> u8 { 1 }\n")]);
    claude(&repo, "session-start", json!({"source": "startup"}));
    let plan = repo.input(
        "plan.json",
        &json!({"tasks": [{"id": "t1", "goal": "First value"}, {"id": "t2", "goal": "Second value"}]}),
    );
    repo.cli(&[
        "plan-create",
        "--plan",
        "p",
        "--goal",
        "Values",
        "--data",
        &plan,
    ])
    .unwrap();
    repo.cli(&[
        "task-start",
        "--session",
        SESSION,
        "--plan",
        "p",
        "--task",
        "t1",
    ])
    .unwrap();
    step(&repo, None, "passed", true).unwrap();
    repo
}

#[test]
fn a_plan_does_not_offer_its_next_task_over_a_contradicted_completion() {
    let end = json!({"stop_hook_active": false});
    let repo = planned("readers-plan");
    let raw = claude(&repo, "turn-end", end.clone());
    assert!(raw.contains("plan task t2"), "{raw}");

    let repo = planned("readers-plan-failed");
    shell(&repo, "f1", "cargo test", 101, FAIL);
    let said = turn_end(&repo);
    assert!(
        said.contains("Craft saw the tests of this tree fail"),
        "{said}"
    );
    let raw = claude(&repo, "turn-end", end);
    assert!(!raw.contains("plan task t2"), "{raw}");
}

/// A review of "verified" source is not offered once that source is seen failing.
#[test]
fn a_review_is_not_offered_for_source_seen_failing_since() {
    let repo = started("readers-offer", None);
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
        "--risk",
        "auth",
    ])
    .unwrap();
    step(&repo, None, "passed", false).unwrap();
    let facts = repo.input(
        "facts.json",
        &json!({"observations": {"task": {"risks": ["auth"]}}}),
    );
    let offered = || {
        repo.cli(&[
            "task-offer",
            "--session",
            SESSION,
            "--action",
            "review",
            "--scope",
            "review:current-source",
            "--benefit",
            "Check auth",
            "--evidence",
            "tests",
            "--data",
            &facts,
            "--bundle",
            &support::bundle(),
        ])
        .unwrap()["applicability"]["eligible"]
            .clone()
    };
    assert_eq!(offered(), true);
    shell(&repo, "f1", "cargo test", 101, FAIL);
    assert_eq!(offered(), false);
}

/// A release judged from its evidence files: a deploy that was submitted, another build's
/// evidence and a checkout's green tests are each no proof of the build being released.
#[test]
fn a_release_rehearsal_holds_until_each_criterion_is_proved_for_that_build() {
    let mut contract = contract();
    for criterion in contract["criteria"].as_array_mut().unwrap() {
        criterion["evidenceKind"] = json!("manual");
    }
    let repo = Repo::new("readers-release", &[("src/value.rs", "1\n")]);
    let file = repo.input("contract.json", &contract);
    let proof = |build: &str, criteria: &[&str], execution: &str| {
        let mut record = reported(
            &repo,
            &contract,
            &format!("{build}-{execution}"),
            criteria,
            "manual",
        );
        record["binding"] = json!({"kind": "environment", "identity": build});
        record["execution"] = json!(execution);
        record
    };
    let judged = |records: Value, build: &str| {
        let ledger = repo.input(
            "ledger.json",
            &json!({"formatVersion": 2, "records": records}),
        );
        let read = |view: &str| {
            repo.cli(&[
                "acceptance-view",
                "--view",
                view,
                "--contract",
                &file,
                "--acceptance-evidence",
                &ledger,
                "--current-kind",
                "environment",
                "--current-identity",
                build,
            ])
            .unwrap()["coverage"]["complete"]
                .clone()
        };
        let verdicts = ["qa", "product", "architecture"].map(read);
        assert!(verdicts.iter().all(|v| *v == verdicts[0]), "{verdicts:?}");
        verdicts[0] == true
    };
    let all = ["c1", "c2", "c3", "c4"];
    let submitted = json!([proof("build-2", &all, "not-run")]);
    let three = json!([proof("build-2", &all[..3], "passed")]);
    let proved = json!([proof("build-1", &all, "passed")]);
    assert!(!judged(json!([]), "build-2"), "no proof");
    assert!(
        !judged(submitted, "build-2"),
        "deploy submitted, nothing checked"
    );
    assert!(!judged(three, "build-2"), "one criterion unproved");
    assert!(!judged(proved.clone(), "build-2"), "proof of another build");
    // Rolled back to the build that was proved.
    assert!(judged(proved, "build-1"), "the proved build");
}
