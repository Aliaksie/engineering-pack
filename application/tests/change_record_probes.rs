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
        said.contains("reported complete while 1 of the steps the project requires is not met: check:lint, required by standard:lint"),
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
fn probe_a_completion_over_a_run_the_host_saw_then_saw_fail() {
    let repo = repo("probe-overstated", None);
    let contract = repo.input("contract.json", &serde_json::from_str(CONTRACT).unwrap());
    start(&repo, &["--file", "src", "--contract", &contract]);
    edit(&repo, "src/value.rs", "pub fn value() -> u8 { 2 }\n");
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
    assert!(receipt.contains("Task: complete"), "{receipt}");
    assert!(!receipt.contains("change record"), "{receipt}");
    assert!(!turn_end(&repo).contains("change record"));
    for criterion in ["criterion:value", "criterion:error"] {
        assert_eq!(
            viewed(&repo, criterion),
            json!({"state": "satisfied", "basis": "observed", "overstated": false})
        );
    }

    // Then the host sees the tests fail on that same tree: the completion is contradicted.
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
    assert_eq!(
        viewed(&repo, "criterion:value"),
        json!({"state": "contradicted", "basis": "observed", "overstated": true})
    );
    let counts = repo.cli(&["report", "--json"]).unwrap()["counts"].clone();
    assert_eq!(counts["completionsOverstated"], 0, "{counts}");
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

/// A valid review of the committed range from `base`, recorded for the session.
fn review(repo: &Repo, base: &str, name: &str) {
    let snapshot = repo.input(name, &Value::Null);
    std::fs::remove_file(&snapshot).unwrap();
    text(
        repo,
        &[
            "review-prepare",
            "--base",
            base,
            "--head",
            "HEAD",
            "--output",
            &snapshot,
            "--session",
            SESSION,
        ],
    );
    let taken: Value = serde_json::from_slice(&std::fs::read(&snapshot).unwrap()).unwrap();
    let mut checked = vec!["public-text"];
    // A review answers for each standard its snapshot names.
    if taken.to_string().contains(r#""id":"lint""#) {
        checked.push("lint");
    }
    let result = repo.input(
        &format!("result-{name}"),
        &json!({"baseSha": taken["baseSha"], "headSha": taken["headSha"], "summary": "Read the diff",
            "findings": [], "verification": ["read the diff"], "recommendation": "approve",
            "coverage": {"checked": checked, "unchecked": []}}),
    );
    let verdict = text(
        repo,
        &[
            "review-check",
            "--snapshot",
            &snapshot,
            "--review",
            &result,
            "--session",
            SESSION,
        ],
    );
    let verdict: Value = serde_json::from_str(&verdict).unwrap();
    assert_eq!(verdict["session"], "recorded", "{verdict}");
}

/// The session commits its change through its own shell tool.
fn commit(repo: &Repo, message: &str) {
    let call = json!({"tool_name": "Bash",
        "tool_input": {"command": format!("git commit -qam '{message}'")}});
    claude(repo, "before-tool", call.clone());
    repo.git(&["commit", "-qam", message]);
    claude(repo, "after-tool", call);
}

#[test]
fn probe_a_review_recorded_after_the_last_plan_task() {
    let project = r#"{"formatVersion":1,"standards":[{"id":"public-text","summary":"Public text",
        "checklist":["No internal names"],"scope":{"paths":["src/"]}}]}"#;
    let repo = repo("probe-late-review", Some(project));
    let plan = repo.input(
        "plan.json",
        &json!({"tasks": [{"id": "t1", "goal": "Change value"}]}),
    );
    let create = ["plan-create", "--plan", "p", "--goal", "Value", "--data"];
    repo.cli(&[&create[..], &[&plan]].concat()).unwrap();
    let claim = ["task-start", "--session", SESSION, "--plan", "p"];
    repo.cli(&[&claim[..], &["--task", "t1"]].concat()).unwrap();
    edit(&repo, "src/value.rs", "pub fn value() -> u8 { 2 }\n");
    commit(&repo, "two");
    let receipt = complete(&repo, &[]);
    let missing = "review:public-text, required by standard:public-text: missing";
    let said = receipt
        .lines()
        .find(|line| line.contains("reported complete"))
        .unwrap_or_else(|| panic!("{receipt}"));
    assert!(said.contains(missing), "named on the same line: {receipt}");
    let stop = turn_end(&repo);
    assert!(stop.contains(missing), "{stop}");
    assert!(stop.contains("craft review-check --snapshot"), "{stop}");

    // The finished task takes no step, and says where a review goes instead.
    let bundle = support::bundle();
    let refused = repo
        .cli(&[
            "task-step",
            "--session",
            SESSION,
            "--target",
            "review:public-text",
            "--approach",
            "read",
            "--evidence",
            "diff",
            "--outcome",
            "passed",
            "--result",
            "ok",
            "--complete",
            "--bundle",
            &bundle,
        ])
        .unwrap_err();
    assert!(refused.contains("review-check --session"), "{refused}");
    assert!(!refused.contains("--take-over"), "{refused}");

    review(&repo, "HEAD~1", "first.json");
    assert_eq!(viewed(&repo, "review:public-text")["state"], "satisfied");
    assert!(!turn_end(&repo).contains("review:public-text"));

    // A later commit of the session needs its own review, recorded the same way.
    edit(&repo, "src/value.rs", "pub fn value() -> u8 { 3 }\n");
    commit(&repo, "three");
    assert_eq!(viewed(&repo, "review:public-text")["state"], "stale");
    let stop = turn_end(&repo);
    assert!(stop.contains("review:public-text, required by"), "{stop}");
    // One of the last commit alone is not a review of the session's change.
    review(&repo, "HEAD~1", "part.json");
    assert_eq!(viewed(&repo, "review:public-text")["state"], "missing");
    review(&repo, "HEAD~2", "second.json");
    assert_eq!(viewed(&repo, "review:public-text")["state"], "satisfied");
    assert!(!turn_end(&repo).contains("review:public-text"));
}

/// The session's shell runs `script`, the hooks around it.
fn shell(repo: &Repo, script: &[&[&str]]) {
    let command: Vec<String> = script
        .iter()
        .map(|args| format!("git {}", args.join(" ")))
        .collect();
    let call = json!({"tool_name": "Bash", "tool_input": {"command": command.join(" && ")}});
    claude(repo, "before-tool", call.clone());
    for args in script {
        repo.git(args);
    }
    let mut call = call;
    call["tool_response"] = json!({"stdout": "", "stderr": "", "interrupted": false});
    claude(repo, "after-tool", call);
}

/// A commit of everything Git tracks.
const COMMIT: &[&str] = &["commit", "-qam", "x"];

#[test]
fn probe_only_a_commit_of_exactly_the_checked_content_keeps_its_results() {
    let after = |name: &str, script: &[&[&str]]| {
        let repo = repo(name, Some(PROJECT));
        repo.git(&["checkout", "-q", "-b", "side"]);
        repo.write("src/side.rs", "side\n");
        repo.git(&["add", "-A"]);
        repo.git(&["commit", "-qm", "side"]);
        repo.git(&["checkout", "-q", "-"]);
        repo.git(&["tag", "start"]);
        edit(&repo, "src/value.rs", "pub fn value() -> u8 { 2 }\n");
        repo.cli(&["check", "--session", SESSION]).unwrap();
        shell(&repo, script);
        viewed(&repo, "check:lint")["state"].clone()
    };
    let amend: &[&str] = &["commit", "-q", "--amend", "-m", "y"];
    let add: &[&str] = &["add", "-A"];
    let staged: &[&str] = &["commit", "-qm", "x"];
    assert_eq!(after("carry-plain", &[COMMIT]), "satisfied");
    assert_eq!(after("carry-staged", &[add, staged]), "satisfied");
    assert_eq!(after("carry-amended", &[COMMIT, amend]), "satisfied");
    let merge: &[&str] = &["merge", "-q", "--no-edit", "side"];
    assert_eq!(after("carry-merge", &[COMMIT, merge]), "stale");
    // On the other branch the change holds its file, and nothing ran on it.
    assert_eq!(
        after("carry-checkout", &[COMMIT, &["checkout", "-q", "side"]]),
        "stale"
    );
    // The change was discarded; the merge after it leaves a change nothing ran on.
    let discarded: [&[&str]; 3] = [
        &["reset", "-q", "--hard"],
        &["commit", "-q", "--allow-empty", "-m", "x"],
        merge,
    ];
    assert_eq!(after("carry-discarded", &discarded), "stale");
}

#[test]
fn probe_a_cut_list_of_changed_files_never_reads_as_complete() {
    let record = |repo: &Repo| {
        repo.cli(&["acceptance-view", "--view", "change", "--session", SESSION])
            .unwrap()
    };
    // `src/value.rs` sorts after every file in `new/`, so the list is cut before it.
    let many = |name: &str, new: usize| {
        let repo = repo(name, Some(PROJECT));
        repo.write("src/value.rs", "pub fn value() -> u8 { 2 }\n");
        for at in 0..new {
            repo.write(&format!("new/{at:03}.txt"), "n\n");
        }
        repo
    };
    let whole = many("cut-256", 255);
    let seen = record(&whole);
    assert_eq!(seen["unread"], json!([]));
    assert_eq!(viewed(&whole, "check:lint")["state"], "missing");

    let cut = many("cut-257", 256);
    let seen = record(&cut);
    assert_eq!(seen["quiet"], false);
    assert_eq!(seen["unread"], json!(["changed-files"]));
    assert_eq!(seen["unmet"], json!(["check:lint"]));
    assert_eq!(viewed(&cut, "check:lint")["state"], "unknown");
    // A completion, the turn's end and the report say the same.
    start(&cut, &[]);
    let receipt = complete(&cut, &[]);
    assert!(
        receipt.contains("the list of changed files is incomplete"),
        "{receipt}"
    );
    let said = turn_end(&cut);
    assert!(
        said.contains("check:lint, required by standard:lint: unknown"),
        "{said}"
    );
    assert!(
        said.contains("the list of changed files is incomplete"),
        "{said}"
    );
}

#[test]
fn probe_an_unreadable_status_leaves_earlier_results_unknown() {
    let project = PROJECT.replacen(
        r#""standards":["#,
        r#""standards":[{"id":"public-text","summary":"Public text","checklist":["Holds"]},"#,
        1,
    );
    let repo = repo("status-unreadable", Some(&project));
    repo.git(&["tag", "start"]);
    edit(&repo, "src/value.rs", "pub fn value() -> u8 { 2 }\n");
    repo.cli(&["check", "--session", SESSION]).unwrap();
    commit(&repo, "two");
    review(&repo, "start", "whole");
    for id in ["check:lint", "review:public-text"] {
        assert_eq!(viewed(&repo, id)["state"], "satisfied", "{id}");
    }
    // An index Git cannot read fails its status, not the commit it is on.
    std::fs::write(Path::new(repo.path()).join(".git/index"), "broken").unwrap();
    for id in ["check:lint", "review:public-text"] {
        assert_eq!(viewed(&repo, id)["state"], "unknown", "{id}");
    }
}
