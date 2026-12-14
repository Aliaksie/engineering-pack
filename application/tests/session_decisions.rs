//! Decisions recorded with or without a bound task: a session's first change of the
//! repository starts its implicit task, a decision needs no binding, the task bound next
//! takes the session's decisions once, and resumes and `craft session` show them one line
//! each.
mod support;
use craft_platform::state;
use serde_json::{Value, json};
use support::Repo;

/// What the hook added to the model's context at `lifecycle`, empty when nothing.
fn said(repo: &Repo, lifecycle: &str, session: &str, extra: Value) -> String {
    let mut payload = json!({"session_id": session, "cwd": repo.path()});
    for (key, value) in extra.as_object().unwrap() {
        payload[key] = value.clone();
    }
    let args: Vec<String> = [
        "claude",
        lifecycle,
        "--package",
        "craft-delivery",
        "--handler",
        "deliver",
    ]
    .iter()
    .map(|a| a.to_string())
    .collect();
    let (wire, _) = craft_application::hook::run(&args, &mut payload.to_string().as_bytes());
    assert_eq!(wire.exit_code, 0, "{lifecycle}: {}", wire.stderr);
    let output: Value = serde_json::from_str(&wire.stdout).unwrap_or_default();
    output["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

fn tool(repo: &Repo, session: &str, call: Value) {
    said(repo, "before-tool", session, call.clone());
    said(repo, "after-tool", session, call);
}

fn edit(repo: &Repo, session: &str, file: &str) {
    let path = std::path::Path::new(repo.path()).join(file);
    tool(
        repo,
        session,
        json!({"tool_name": "Edit", "tool_input": {"file_path": path,
            "old_string": "1", "new_string": "2"}}),
    );
}

fn compacted(repo: &Repo, session: &str) -> String {
    said(repo, "before-compact", session, json!({"trigger": "auto"}));
    said(repo, "after-compact", session, json!({"source": "compact"}))
}

fn decisions_file(repo: &Repo, session: &str) -> std::path::PathBuf {
    state::file(
        std::path::Path::new(repo.path()),
        "decisions.json",
        false,
        Some(session),
    )
    .unwrap()
}

#[test]
fn a_decision_before_the_first_edit_resumes_once_on_the_task_bound_later() {
    let repo = Repo::new(
        "decide-unbound",
        &[("value.mjs", "export const value = 1;\n")],
    );
    said(
        &repo,
        "before-prompt",
        "S1",
        json!({"prompt": "fix the rounding of value"}),
    );
    let decided = repo
        .cli(&[
            "task-decide",
            "--session",
            "S1",
            "--decision",
            "Round half to even",
            "--by",
            "user",
            "--why",
            "Matches the ledger",
        ])
        .unwrap();
    assert_eq!(decided["task"], Value::Null);
    assert_eq!(decided["decision"]["id"], "d1");
    assert_eq!(decided["current"], 1);

    // The first edit of a repository file starts the session's implicit task.
    edit(&repo, "S1", "value.mjs");
    let status = repo
        .cli(&["session", "--session", "S1", "--bundle", repo.path()])
        .unwrap();
    let line = "d1 (user): Round half to even — because Matches the ledger";
    assert_eq!(status["decisions"]["task"], Value::Null, "{status}");
    assert_eq!(status["decisions"]["current"], json!([line]));
    assert_eq!(status["decisions"]["implicitTask"]["file"], "value.mjs");
    assert_eq!(status["decisions"]["implicitTask"]["via"], "edit");

    // Without a bound task the session's decisions come back after compaction.
    let restored = compacted(&repo, "S1");
    assert!(
        restored.contains("Decisions recorded in this session"),
        "{restored}"
    );
    assert!(restored.contains(line), "{restored}");
    assert!(restored.contains("first edit of value.mjs"), "{restored}");

    // Binding a task explicitly takes them over: they resume once, on that task.
    let started = repo
        .cli(&[
            "task-start",
            "--session",
            "S1",
            "--task",
            "fix",
            "--goal",
            "Round the value",
            "--file",
            "value.mjs",
        ])
        .unwrap();
    assert_eq!(started["decisions"], json!({"carried": 1, "left": 0}));
    let resumed = compacted(&repo, "S1");
    assert!(
        resumed.contains("Craft task records to resume from"),
        "{resumed}"
    );
    assert!(
        !resumed.contains("Decisions recorded in this session"),
        "{resumed}"
    );
    assert_eq!(
        resumed.matches("Round half to even").count(),
        1,
        "{resumed}"
    );
    assert!(
        resumed.contains(&format!("\"decisions\":[\"{line}\"]")),
        "{resumed}"
    );
    let status = repo
        .cli(&["session", "--session", "S1", "--bundle", repo.path()])
        .unwrap();
    assert_eq!(status["decisions"]["task"], "fix");
    assert_eq!(status["decisions"]["current"], json!([line]));

    // Later decisions go to the bound task and continue its numbering.
    let next = repo
        .cli(&[
            "task-decide",
            "--session",
            "S1",
            "--decision",
            "Keep two places",
            "--by",
            "agent",
        ])
        .unwrap();
    assert_eq!(next["task"], "fix");
    assert_eq!(next["decision"]["id"], "d2");
    assert_eq!(next["current"], 2);
}

#[test]
fn a_read_only_session_starts_no_implicit_task() {
    let repo = Repo::new(
        "decide-read-only",
        &[("value.mjs", "export const value = 1;\n")],
    );
    said(
        &repo,
        "before-prompt",
        "S2",
        json!({"prompt": "explain how value is computed"}),
    );
    let path = std::path::Path::new(repo.path()).join("value.mjs");
    tool(
        &repo,
        "S2",
        json!({"tool_name": "Read", "tool_input": {"file_path": path}}),
    );
    tool(
        &repo,
        "S2",
        json!({"tool_name": "Grep", "tool_input": {"pattern": "value", "path": repo.path()}}),
    );
    tool(
        &repo,
        "S2",
        json!({"tool_name": "Bash", "tool_input": {"command": "cat value.mjs"},
            "tool_response": {"stdout": "export const value = 1;\n"}}),
    );
    assert!(!decisions_file(&repo, "S2").exists());
    let status = repo
        .cli(&["session", "--session", "S2", "--bundle", repo.path()])
        .unwrap();
    assert!(status.get("decisions").is_none(), "{status}");

    // A file Git ignores is not a change of the repository either.
    repo.write(".gitignore", "notes/\n");
    repo.git(&["add", ".gitignore"]);
    repo.git(&["commit", "-qm", "ignore notes"]);
    repo.write("notes/scratch.md", "1\n");
    edit(&repo, "S2", "notes/scratch.md");
    assert!(!decisions_file(&repo, "S2").exists());

    // A decision in a read-only session is kept without starting an implicit task.
    repo.cli(&[
        "task-decide",
        "--session",
        "S2",
        "--decision",
        "Answer only",
        "--by",
        "user",
    ])
    .unwrap();
    let status = repo
        .cli(&["session", "--session", "S2", "--bundle", repo.path()])
        .unwrap();
    assert_eq!(
        status["decisions"]["current"],
        json!(["d1 (user): Answer only"])
    );
    assert!(
        status["decisions"].get("implicitTask").is_none(),
        "{status}"
    );
}

#[test]
fn a_shell_command_that_writes_a_repository_file_starts_the_implicit_task() {
    let repo = Repo::new(
        "decide-shell",
        &[("value.mjs", "export const value = 1;\n")],
    );
    said(
        &repo,
        "before-prompt",
        "S3",
        json!({"prompt": "update the value"}),
    );
    repo.write("value.mjs", "export const value = 2;\n");
    tool(
        &repo,
        "S3",
        json!({"tool_name": "Bash",
            "tool_input": {"command": "echo 'export const value = 2;' > value.mjs"},
            "tool_response": {"stdout": ""}}),
    );
    repo.cli(&[
        "task-decide",
        "--session",
        "S3",
        "--decision",
        "Two",
        "--by",
        "agent",
    ])
    .unwrap();
    let status = repo
        .cli(&["session", "--session", "S3", "--bundle", repo.path()])
        .unwrap();
    assert_eq!(
        status["decisions"]["implicitTask"]["via"], "shell",
        "{status}"
    );
    assert_eq!(status["decisions"]["implicitTask"]["file"], "value.mjs");
}

#[test]
fn decisions_a_task_cannot_hold_stay_with_the_session() {
    let repo = Repo::new("decide-full", &[("value.mjs", "export const value = 1;\n")]);
    let decide = |text: &str| {
        repo.cli(&[
            "task-decide",
            "--session",
            "S4",
            "--decision",
            text,
            "--by",
            "agent",
        ])
        .unwrap()
    };
    repo.cli(&[
        "task-start",
        "--session",
        "S4",
        "--task",
        "full",
        "--goal",
        "Fill it",
    ])
    .unwrap();
    for n in 0..32 {
        decide(&format!("D{n}"));
    }
    let binding = repo.binding_file("S4");
    let from = binding
        .parent()
        .unwrap()
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    // A second session records one more before it adopts the full task.
    repo.cli(&[
        "task-decide",
        "--session",
        "S5",
        "--decision",
        "Extra",
        "--by",
        "user",
    ])
    .unwrap();
    let adopted = repo
        .cli(&["task-adopt", "--session", "S5", "--from", &from])
        .unwrap();
    assert_eq!(
        adopted["decisions"],
        json!({"carried": 0, "left": 1}),
        "{adopted}"
    );
    let file = decisions_file(&repo, "S5");
    let record: Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    assert_eq!(record["decisions"][0]["text"], "Extra");

    // What the task could not take over stays visible beside it and comes back after
    // compaction, next to the task's own resume.
    let status = repo
        .cli(&["session", "--session", "S5", "--bundle", repo.path()])
        .unwrap();
    assert_eq!(status["decisions"]["task"], "full", "{status}");
    assert_eq!(
        status["decisions"]["session"],
        json!(["d1 (user): Extra"]),
        "{status}"
    );
    let restored = compacted(&repo, "S5");
    assert!(
        restored.contains("Craft task records to resume from"),
        "{restored}"
    );
    assert!(restored.contains("no bound task holds"), "{restored}");
    assert!(restored.contains("d1 (user): Extra"), "{restored}");
}

#[test]
fn a_decision_the_user_states_is_cued_with_one_command() {
    let repo = Repo::new("decide-cue", &[("value.mjs", "export const value = 1;\n")]);
    let stated = said(
        &repo,
        "before-prompt",
        "S6",
        json!({"prompt": "Let's go with rounding half to even, then fix the value"}),
    );
    assert!(stated.contains("The user stated a decision"), "{stated}");
    assert!(
        stated.contains("task-decide --session S6 --by user --decision"),
        "{stated}"
    );
    let asked = said(
        &repo,
        "before-prompt",
        "S6",
        json!({"prompt": "Should we go with rounding half to even?"}),
    );
    assert!(!asked.contains("stated a decision"), "{asked}");
}
