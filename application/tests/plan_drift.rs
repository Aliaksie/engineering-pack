//! While a plan task is running, the session is told once which files changed since its
//! claim outside the files the task declares: new untracked files count, an edit made before
//! the claim and left alone does not.
mod support;
use serde_json::{Value, json};
use support::Repo;

/// What the hook added to the model's context before the prompt, empty when nothing.
fn before_prompt(repo: &Repo, session: &str) -> String {
    let payload = json!({"session_id": session, "cwd": repo.path(), "prompt": "continue"});
    let args: Vec<String> = [
        "claude",
        "before-prompt",
        "--package",
        "craft-delivery",
        "--handler",
        "deliver",
    ]
    .iter()
    .map(|a| a.to_string())
    .collect();
    let (wire, _) = craft_application::hook::run(&args, &mut payload.to_string().as_bytes());
    assert_eq!(wire.exit_code, 0, "{}", wire.stderr);
    let output: Value = serde_json::from_str(&wire.stdout).unwrap_or_default();
    output["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

fn planned(repo: &Repo, task: Value) {
    let data = repo.input("plan.json", &json!({"tasks": [task]}));
    repo.cli(&[
        "plan-create",
        "--plan",
        "drift",
        "--goal",
        "Ship",
        "--data",
        &data,
    ])
    .unwrap();
    repo.cli(&[
        "task-start",
        "--session",
        "S1",
        "--plan",
        "drift",
        "--task",
        "t1",
    ])
    .unwrap();
}

const LINE: &str = "outside the files it declares";

#[test]
fn files_changed_outside_a_running_task_are_named_once_until_they_change() {
    let repo = Repo::new(
        "plan-drift",
        &[
            ("src/lib.rs", "pub fn a() {}\n"),
            ("README.md", "readme\n"),
            ("notes.md", "notes\n"),
        ],
    );
    // Edited before the claim and left alone: never named.
    repo.write("notes.md", "notes, edited earlier\n");
    planned(
        &repo,
        json!({"id": "t1", "goal": "Change the library", "files": ["src/lib.rs"]}),
    );

    repo.write("src/lib.rs", "pub fn a() { }\n");
    assert!(!before_prompt(&repo, "S1").contains(LINE));
    let status = repo
        .cli(&["session", "--session", "S1", "--bundle", repo.path()])
        .unwrap();
    assert!(status.get("planDrift").is_none(), "{status}");

    repo.write("README.md", "readme, changed\n");
    repo.write("docs/new.md", "new\n");
    let said = before_prompt(&repo, "S1");
    assert!(said.contains(LINE), "{said}");
    assert!(said.contains("plan task t1"), "{said}");
    assert!(said.contains("README.md, docs/new.md"), "{said}");
    assert!(!said.contains("notes.md"), "{said}");
    let status = repo
        .cli(&["session", "--session", "S1", "--bundle", repo.path()])
        .unwrap();
    assert_eq!(
        status["planDrift"]["files"],
        json!(["README.md", "docs/new.md"])
    );

    // The same files are not named again; a new one names them all once more.
    assert!(!before_prompt(&repo, "S1").contains(LINE));
    repo.write("notes.md", "notes, edited again\n");
    let said = before_prompt(&repo, "S1");
    assert!(said.contains("README.md, docs/new.md, notes.md"), "{said}");
}

#[test]
fn a_task_that_declares_no_files_gets_no_line() {
    let repo = Repo::new("plan-drift-none", &[("src/lib.rs", "pub fn a() {}\n")]);
    planned(&repo, json!({"id": "t1", "goal": "Anything"}));
    repo.write("README.md", "readme\n");
    assert!(!before_prompt(&repo, "S1").contains(LINE));
    let status = repo
        .cli(&["session", "--session", "S1", "--bundle", repo.path()])
        .unwrap();
    assert!(status.get("planDrift").is_none(), "{status}");
}
