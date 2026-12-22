//! The change record through the host hooks and commands: the steps a project requires of a
//! session's change, named when a task is reported complete and, when that report overstates
//! them, at the turn's end once per state, quiet once they are met.
mod support;
use serde_json::{Value, json};
use support::Repo;

const SESSION: &str = "S-record";

/// One declared check over `src`, run at commit; Git stands in for the project's tool.
const PROJECT: &str = r#"{"formatVersion":1,
  "standards":[{"id":"lint","summary":"Lint","run":{"command":"git","args":["--version"]},
    "scope":{"paths":["src/"]}}]}"#;

fn repo() -> Repo {
    Repo::new(
        "change-record",
        &[(".craft/project.json", PROJECT), ("src/a.txt", "a\n")],
    )
}

fn lifecycle(repo: &Repo, lifecycle: &str, extra: Value) -> Value {
    let mut input = json!({
        "handler": "deliver", "host": "claude", "package": "craft-delivery",
        "lifecycle": lifecycle, "scope": "any", "inputStatus": "complete", "tool": "other",
        "contextSupported": true, "cwd": repo.path(), "session": SESSION,
    });
    for (key, value) in extra.as_object().unwrap() {
        input[key] = value.clone();
    }
    craft_application::hook::host::run(&input).unwrap()
}

/// The session's own edit tool writes `file`: its hooks see the call before and after.
fn edit(repo: &Repo, file: &str, text: &str) {
    let tool = json!({"tool": "edit", "file": file});
    lifecycle(repo, "before-tool", tool.clone());
    repo.write(file, text);
    lifecycle(repo, "after-tool", tool);
}

/// The turn's end, again while Git gave no answer in time.
fn turn_end(repo: &Repo) -> Value {
    for _ in 0..4 {
        let decision = lifecycle(repo, "turn-end", json!({}));
        if decision["stopDeferred"] != true {
            return decision;
        }
    }
    lifecycle(repo, "turn-end", json!({}))
}

fn check(repo: &Repo) -> Value {
    let argv: Vec<String> = [
        "check",
        "--root",
        repo.path(),
        "--session",
        SESSION,
        "--json",
    ]
    .iter()
    .map(|arg| arg.to_string())
    .collect();
    let outcome = craft_application::cli::run_structured(&argv);
    serde_json::from_str(&outcome.stdout)
        .unwrap_or_else(|_| panic!("exit {}: {}", outcome.exit_code, outcome.stderr))
}

/// The unmet steps a decision's stop names, as `(id, state)`.
fn unmet(decision: &Value) -> Vec<(String, String)> {
    decision["stop"]["changeRecord"]["steps"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|step| {
            let text = |key: &str| step[key].as_str().unwrap_or_default().to_owned();
            (text("id"), text("state"))
        })
        .collect()
}

/// Two packages installed side by side, as an export's plugins folder holds them; the root of
/// the delivery one.
fn installed(repo: &Repo) -> std::path::PathBuf {
    let plugins = std::path::Path::new(repo.path()).with_extension("plugins");
    for name in ["craft-delivery", "craft-engineering"] {
        let root = plugins.join(name);
        support::installed_bundle(&root, "0.0.0");
        std::fs::write(
            root.join("source-capability.json"),
            format!(r#"{{"name":"{name}"}}"#),
        )
        .unwrap();
    }
    plugins.join("craft-delivery")
}

fn craft(repo: &Repo, args: &[&str]) -> craft_application::Outcome {
    let mut argv: Vec<String> = vec![args[0].to_owned(), "--root".into(), repo.path().into()];
    argv.extend(args[1..].iter().map(|arg| arg.to_string()));
    craft_application::cli::run(&argv)
}

#[test]
fn a_completion_report_names_the_steps_still_unmet_and_says_it_overstates_them() {
    let repo = repo();
    lifecycle(&repo, "session-start", json!({}));
    let started = craft(
        &repo,
        &[
            "task-start",
            "--session",
            SESSION,
            "--task",
            "t1",
            "--goal",
            "Change a",
        ],
    );
    assert_eq!(started.exit_code, 0, "{}", started.stderr);
    edit(&repo, "src/a.txt", "changed\n");
    let step = [
        "task-step",
        "--session",
        SESSION,
        "--stage",
        "verify",
        "--target",
        "a",
        "--approach",
        "edit",
        "--evidence",
        "lint passed",
        "--outcome",
        "passed",
        "--result",
        "Changed a",
        "--complete",
    ];
    let package = installed(&repo);
    let mut step: Vec<&str> = step.to_vec();
    let bundle = package.to_string_lossy().into_owned();
    step.extend(["--bundle", bundle.as_str()]);
    let done = craft(&repo, &step);
    // Reporting it complete again says the same and counts no second overstated completion.
    let again = craft(&repo, &step);
    let _ = std::fs::remove_dir_all(package.parent().unwrap());
    assert_eq!(again.exit_code, 0, "{}", again.stderr);
    assert!(
        again
            .stdout
            .contains("reported complete while 1 of the steps the project requires is not met: check:lint, required by standard:lint"),
        "{}",
        again.stdout
    );
    assert_eq!(
        done.exit_code, 0,
        "a completion is not refused: {}",
        done.stderr
    );
    assert!(done.stdout.contains("Task: complete"), "{}", done.stdout);
    assert!(
        done.stdout
            .contains("check:lint, required by standard:lint: missing"),
        "{}",
        done.stdout
    );
    assert!(
        done.stdout
            .contains("reported complete while 1 of the steps the project requires is not met: check:lint, required by standard:lint"),
        "{}",
        done.stdout
    );

    // The turn ends on that report: said once, quiet once the check ran on the change.
    let held = turn_end(&repo);
    assert_eq!(
        unmet(&held),
        vec![("check:lint".to_owned(), "missing".to_owned())],
        "{held}"
    );
    assert_eq!(held["stop"]["changeRecord"]["overstated"], true);
    assert!(unmet(&turn_end(&repo)).is_empty(), "said once");

    // A reader sees the record without a contract; the report counts the overstated completion.
    let view = craft(
        &repo,
        &["acceptance-view", "--view", "change", "--session", SESSION],
    );
    assert_eq!(view.exit_code, 0, "{}", view.stderr);
    let record: Value = serde_json::from_str(&view.stdout).unwrap();
    assert_eq!(record["unmet"], json!(["check:lint"]), "{record}");
    assert_eq!(record["overstated"], true);
    assert_eq!(record["steps"][0]["requiredBy"], "standard:lint");
    let report = craft(&repo, &["report", "--json"]);
    assert_eq!(report.exit_code, 0, "{}", report.stderr);
    let report: Value = serde_json::from_str(&report.stdout).unwrap();
    assert_eq!(report["counts"]["completionsOverstated"], 1, "{report}");
    assert_eq!(report["counts"]["claimsContradicted"], 0);
    assert_eq!(check(&repo)["result"], "passed");
    edit(&repo, "src/a.txt", "changed again\n");
    let stale = turn_end(&repo);
    assert_eq!(
        unmet(&stale),
        vec![("check:lint".to_owned(), "stale".to_owned())],
        "edited after the run, still reported complete: {stale}"
    );
    assert_eq!(check(&repo)["result"], "passed");
    edit(&repo, "src/a.txt", "changed again\n");
    assert!(unmet(&turn_end(&repo)).is_empty(), "met on these files");
}

#[test]
fn work_under_way_does_not_hold_the_turn_for_a_check_not_yet_run() {
    let repo = repo();
    lifecycle(&repo, "session-start", json!({}));
    edit(&repo, "src/a.txt", "changed\n");
    let decision = turn_end(&repo);
    assert!(unmet(&decision).is_empty(), "{decision}");
}

#[test]
fn a_change_committed_in_an_earlier_turn_stays_in_the_record() {
    let repo = repo();
    lifecycle(&repo, "session-start", json!({}));
    edit(&repo, "src/a.txt", "changed\n");
    // The session commits its change through its own shell tool, then the turn ends.
    let commit = json!({"tool": "shell", "command": "git commit -am 'feat: change a'"});
    lifecycle(&repo, "before-tool", commit.clone());
    repo.git(&["commit", "-qam", "feat: change a"]);
    lifecycle(&repo, "after-tool", commit);
    turn_end(&repo);
    // Later turns change nothing: the committed change still requires its check.
    turn_end(&repo);
    let view = craft(
        &repo,
        &["acceptance-view", "--view", "change", "--session", SESSION],
    );
    assert_eq!(view.exit_code, 0, "{}", view.stderr);
    let record: Value = serde_json::from_str(&view.stdout).unwrap();
    assert_eq!(record["unmet"], json!(["check:lint"]), "{record}");
}
