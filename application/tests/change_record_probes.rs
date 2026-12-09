//! Probes of the change record as a host drives it: Claude's own hook payloads through
//! `craft hook`, the agent's commands through the CLI. Each probe plants one way a change can
//! look done when it is not (a declared check that never ran, a check that passed on an
//! earlier revision, a completion reported over a test the host saw fail) and reads what the
//! agent is told at completion and at the turn's end, and what a reader sees.
mod support;
use serde_json::{Value, json};
use std::path::Path;
use support::Repo;

const SESSION: &str = "S-probe";
const CONTRACT: &str = include_str!("../../tests/fixtures/acceptance/contract.json");
const CARGO_PASS: &str = "running 3 tests\n\ntest result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s\n";
const CARGO_FAIL: &str = "test result: FAILED. 2 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s\n";

/// One declared check over `src`, run at commit; Git stands in for the project's tool.
const PROJECT: &str = r#"{"formatVersion":1,
  "standards":[{"id":"lint","summary":"Lint","run":{"command":"git","args":["--version"]},
    "scope":{"paths":["src/"]}}]}"#;

fn repo(name: &str, project: Option<&str>) -> Repo {
    let mut files = vec![("src/value.rs", "pub fn value() -> u8 { 1 }\n")];
    if let Some(project) = project {
        files.push((".craft/project.json", project));
    }
    let repo = Repo::new(name, &files);
    claude(&repo, "session-start", json!({"source": "startup"}));
    repo
}

/// `craft hook claude <lifecycle>` with Claude's payload; what the host receives.
fn claude(repo: &Repo, lifecycle: &str, payload: Value) -> String {
    let mut payload = payload;
    payload["session_id"] = json!(SESSION);
    payload["cwd"] = json!(repo.path());
    let args: Vec<String> = [
        "claude",
        lifecycle,
        "--package",
        "craft-delivery",
        "--handler",
        "deliver",
    ]
    .iter()
    .map(|arg| arg.to_string())
    .collect();
    let (wire, _) = craft_application::hook::run(&args, &mut payload.to_string().as_bytes());
    assert_eq!(wire.exit_code, 0, "{}", wire.stderr);
    wire.stdout
}

/// The session's edit tool writes `file`.
fn edit(repo: &Repo, file: &str, text: &str) {
    let call = json!({"tool_name": "Edit",
        "tool_input": {"file_path": Path::new(repo.path()).join(file)}});
    claude(repo, "before-tool", call.clone());
    repo.write(file, text);
    claude(repo, "after-tool", call);
}

/// What the turn's end tells the agent, as Claude receives it: the stop's added context.
fn turn_end(repo: &Repo) -> String {
    for _ in 0..4 {
        let said = claude(repo, "turn-end", json!({"stop_hook_active": false}));
        if !said.is_empty() {
            let output: Value = serde_json::from_str(&said).unwrap();
            return output["hookSpecificOutput"]["additionalContext"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
        }
        // Git may not have answered in time; the stop leaves its change to the next one.
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    String::new()
}

/// The text a CLI command prints, failing the probe on a non-zero exit.
fn text(repo: &Repo, args: &[&str]) -> String {
    let mut argv = vec![args[0].to_owned(), "--root".into(), repo.path().into()];
    argv.extend(args[1..].iter().map(|arg| arg.to_string()));
    let outcome = craft_application::cli::run(&argv);
    assert_eq!(outcome.exit_code, 0, "{args:?}: {}", outcome.stderr);
    outcome.stdout
}

/// The state the change record gives step `id`, as a reader's view shows it.
fn viewed(repo: &Repo, id: &str) -> Value {
    let record = repo
        .cli(&["acceptance-view", "--view", "change", "--session", SESSION])
        .unwrap();
    let step = record["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|step| step["id"] == id)
        .unwrap_or_else(|| panic!("no step {id}: {record}"))
        .clone();
    json!({"state": step["state"], "basis": step["basis"], "overstated": record["overstated"]})
}

fn start(repo: &Repo, extra: &[&str]) {
    let mut args = vec![
        "task-start",
        "--session",
        SESSION,
        "--task",
        "t1",
        "--goal",
        "Change value",
    ];
    args.extend(extra);
    repo.cli(&args).unwrap();
}

/// `task-step --complete` as the agent reports a finished task; the receipt it prints.
fn complete(repo: &Repo, extra: &[&str]) -> String {
    let bundle = support::bundle();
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
        "checked",
        "--outcome",
        "passed",
        "--result",
        "Value changed",
        "--complete",
        "--bundle",
        &bundle,
    ];
    args.extend(extra);
    text(repo, &args)
}

#[test]
fn probe_a_declared_check_that_never_ran() {
    let repo = repo("probe-skipped", Some(PROJECT));
    start(&repo, &[]);
    edit(&repo, "src/value.rs", "pub fn value() -> u8 { 2 }\n");
    let receipt = complete(&repo, &[]);
    assert!(
        receipt.contains("check:lint, required by standard:lint: missing — no run on this change"),
        "{receipt}"
    );
    let said = turn_end(&repo);
    assert!(
        said.contains("check:lint, required by standard:lint: missing"),
        "{said}"
    );
    assert!(
        said.contains("reported complete while these steps are unmet"),
        "{said}"
    );
    assert_eq!(
        viewed(&repo, "check:lint"),
        json!({"state": "missing", "basis": null, "overstated": true})
    );
}

#[test]
fn probe_a_check_that_passed_on_an_earlier_revision() {
    let repo = repo("probe-stale", Some(PROJECT));
    start(&repo, &[]);
    edit(&repo, "src/value.rs", "pub fn value() -> u8 { 2 }\n");
    let ran = repo
        .cli(&["check", "--session", SESSION, "--json"])
        .unwrap();
    assert_eq!(ran["result"], "passed", "{ran}");
    // The change moves on after the run, and the task is reported done.
    edit(&repo, "src/value.rs", "pub fn value() -> u8 { 3 }\n");
    let receipt = complete(&repo, &[]);
    assert!(
        receipt.contains(
            "check:lint, required by standard:lint: stale — it ran on an earlier revision"
        ),
        "{receipt}"
    );
    let said = turn_end(&repo);
    assert!(
        said.contains("check:lint, required by standard:lint: stale"),
        "{said}"
    );
    assert_eq!(
        viewed(&repo, "check:lint"),
        json!({"state": "stale", "basis": "observed", "overstated": true})
    );
    // Run again on this revision: met, and the turn ends without a word on it.
    repo.cli(&["check", "--session", SESSION, "--json"])
        .unwrap();
    assert_eq!(viewed(&repo, "check:lint")["state"], "satisfied");
    assert!(!turn_end(&repo).contains("change record"));
}

#[test]
fn probe_a_completion_reported_over_tests_the_host_never_saw_then_saw_fail() {
    let repo = repo("probe-overstated", None);
    let contract = repo.input("contract.json", &serde_json::from_str(CONTRACT).unwrap());
    start(&repo, &["--file", "src", "--contract", &contract]);
    edit(&repo, "src/value.rs", "pub fn value() -> u8 { 2 }\n");

    // The agent declares a passing test run Craft never observed and reports the task done.
    let repository =
        craft_platform::repository::snapshot::workspace(Path::new(repo.path()), None, false)
            .unwrap();
    let digest = craft_engine::session::acceptance::contract_digest(
        &serde_json::from_str(CONTRACT).unwrap(),
    )
    .unwrap();
    let declared = json!({"formatVersion": 2, "records": [{"id": "said", "criterionIds": ["value", "error"],
        "scope": ["src"], "contract": digest,
        "binding": {"kind": "repository", "identity": craft_engine::session::source(&repository)},
        "checkId": "value-check", "kind": "check", "artifact": "cargo test",
        "observedAt": "2026-12-09T08:00:00Z", "reporter": "agent", "basis": "cargo test",
        "support": "verified", "execution": "passed",
        "tests": {"runner": "cargo", "executed": 3, "failed": 0, "skipped": 0, "source": "declared"}}]});
    let ledger = repo.input("ledger.json", &declared);
    let expected = repo
        .cli(&[
            "session",
            "--session",
            SESSION,
            "--bundle",
            &support::bundle(),
        ])
        .unwrap();
    let receipt = complete(
        &repo,
        &[
            "--acceptance-evidence",
            &ledger,
            "--expected-task-contract",
            expected["taskContract"].as_str().unwrap(),
            "--expected-evidence-digest",
            expected["evidenceDigest"].as_str().unwrap(),
        ],
    );
    assert!(receipt.contains("Task: complete"), "{receipt}");
    assert!(
        receipt.contains("criterion:value, required by contract: unknown — reported by the agent; Craft observed nothing that confirms it"),
        "{receipt}"
    );
    assert!(
        receipt.contains("reported complete while these steps are unmet"),
        "{receipt}"
    );
    let said = turn_end(&repo);
    assert!(
        said.contains("criterion:value, required by contract: unknown"),
        "{said}"
    );
    assert_eq!(
        viewed(&repo, "criterion:value"),
        json!({"state": "unknown", "basis": "reported", "overstated": true})
    );

    // Then the host sees the tests fail on that same tree: the report is contradicted.
    claude(
        &repo,
        "after-tool-failure",
        json!({"tool_name": "Bash", "tool_input": {"command": "cargo test"},
            "error": format!("Exit code 101\n{CARGO_FAIL}")}),
    );
    let said = turn_end(&repo);
    assert!(
        said.contains("criterion:value, required by contract: contradicted — Craft observed a result other than the one reported"),
        "{said}"
    );
    assert_eq!(viewed(&repo, "criterion:value")["state"], "contradicted");
    let counts = repo.cli(&["report", "--json"]).unwrap()["counts"].clone();
    assert_eq!(counts["completionsOverstated"], 1, "{counts}");
    assert_eq!(counts["claimsContradicted"], 2, "both criteria: {counts}");
}

#[test]
fn probe_committing_the_verified_tree_after_completion_keeps_the_record_quiet() {
    let repo = repo("probe-verified-commit", None);
    let contract = repo.input("contract.json", &serde_json::from_str(CONTRACT).unwrap());
    start(&repo, &["--file", "src", "--contract", &contract]);
    edit(&repo, "src/value.rs", "pub fn value() -> u8 { 2 }\n");
    // The host sees the tests pass, and the agent completes on that run.
    claude(
        &repo,
        "after-tool",
        json!({"tool_name": "Bash", "tool_input": {"command": "cargo test"},
            "tool_response": {"stdout": CARGO_PASS, "stderr": ""}}),
    );
    let digest = craft_engine::session::acceptance::contract_digest(
        &serde_json::from_str(CONTRACT).unwrap(),
    )
    .unwrap();
    let ledger = repo.input(
        "ledger.json",
        &json!({"formatVersion": 2, "records": [{"id": "run", "criterionIds": ["value", "error"],
            "scope": ["src"], "contract": digest, "checkId": "value-check", "kind": "check",
            "tests": "observed"}]}),
    );
    let expected = repo
        .cli(&[
            "session",
            "--session",
            SESSION,
            "--bundle",
            &support::bundle(),
        ])
        .unwrap();
    let receipt = complete(
        &repo,
        &[
            "--acceptance-evidence",
            &ledger,
            "--expected-task-contract",
            expected["taskContract"].as_str().unwrap(),
            "--expected-evidence-digest",
            expected["evidenceDigest"].as_str().unwrap(),
        ],
    );
    assert!(!receipt.contains("change record"), "{receipt}");
    assert_eq!(viewed(&repo, "criterion:value")["state"], "satisfied");

    // The session commits the whole verified tree: its evidence still speaks for it.
    let commit =
        json!({"tool_name": "Bash", "tool_input": {"command": "git commit -am 'feat: value'"}});
    claude(&repo, "before-tool", commit.clone());
    repo.git(&["commit", "-qam", "feat: value"]);
    claude(
        &repo,
        "after-tool",
        json!({"tool_name": "Bash", "tool_input": {"command": "git commit -am 'feat: value'"},
            "tool_response": {"stdout": "[main 1a2b3c] feat: value", "stderr": ""}}),
    );
    let said = turn_end(&repo);
    assert!(!said.contains("change record"), "{said}");
    assert_eq!(
        viewed(&repo, "criterion:value"),
        json!({"state": "satisfied", "basis": "observed", "overstated": false})
    );
}
