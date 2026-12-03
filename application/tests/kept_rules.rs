//! Rules the user keeps: one command keeps, lists and drops them, and they come back whenever
//! a session's context is rebuilt, until the user drops them.
mod support;
use serde_json::{Value, json};
use support::Repo;

fn texts(result: &Value) -> Vec<&str> {
    result["rules"]
        .as_array()
        .expect("rules")
        .iter()
        .map(|rule| rule["text"].as_str().unwrap())
        .collect()
}

#[test]
fn one_command_keeps_lists_and_drops_a_rule() {
    let repo = Repo::new(
        "kept-command",
        &[("value.mjs", "export const value = 1;\n")],
    );
    assert!(texts(&repo.cli(&["keep-rule", "--list"]).unwrap()).is_empty());
    let kept = repo
        .cli(&["keep-rule", "--text", "Never touch the migrations"])
        .unwrap();
    assert_eq!(
        kept["kept"],
        json!({"id": "r1", "text": "Never touch the migrations",
        "at": kept["kept"]["at"]})
    );
    repo.cli(&["keep-rule", "--text", "Run the linter first"])
        .unwrap();
    let listed = repo.cli(&["keep-rule"]).unwrap();
    assert_eq!(
        texts(&listed),
        ["Never touch the migrations", "Run the linter first"]
    );
    let dropped = repo.cli(&["keep-rule", "--drop", "r1"]).unwrap();
    assert_eq!(dropped["dropped"]["id"], "r1");
    assert_eq!(texts(&dropped), ["Run the linter first"]);
    let unknown = repo.cli(&["keep-rule", "--drop", "r1"]).unwrap_err();
    assert!(unknown.contains("no kept rule r1"), "{unknown}");
    let mixed = repo
        .cli(&["keep-rule", "--list", "--drop", "r2"])
        .unwrap_err();
    assert!(mixed.contains("--text, --drop or --list"), "{mixed}");
    let elsewhere = repo.cli(&["route", "--text", "x"]).unwrap_err();
    assert!(elsewhere.contains("keep-rule"), "{elsewhere}");
}

#[test]
fn a_damaged_record_is_reported_not_replaced() {
    let repo = Repo::new(
        "kept-damaged",
        &[("value.mjs", "export const value = 1;\n")],
    );
    repo.write(".craft/state/kept-rules.json", "{\"rules\": 3}");
    let refused = repo.cli(&["keep-rule", "--text", "x"]).unwrap_err();
    assert!(refused.contains("invalid kept rules"), "{refused}");
}

const PROJECT: &str = r#"{"formatVersion":1,"standards":[
  {"id":"value-check","run":{"command":"node","args":["--test"]},"scope":{"paths":["value.mjs"]}},
  {"id":"value-style","file":"docs/style.md","scope":{"paths":["value.mjs"]}}]}"#;

/// What the hook added to the model's context at `lifecycle` on `host`, empty when nothing.
fn said(repo: &Repo, host: &str, lifecycle: &str, session: &str, extra: Value) -> String {
    let mut payload = json!({"session_id": session, "cwd": repo.path()});
    for (key, value) in extra.as_object().unwrap() {
        payload[key] = value.clone();
    }
    let args: Vec<String> = [
        host,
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
        .or_else(|| output["additional_context"].as_str())
        .or_else(|| output["additionalContext"].as_str())
        .unwrap_or_default()
        .to_owned()
}

fn edit(repo: &Repo, session: &str, file: &str) {
    let path = std::path::Path::new(repo.path()).join(file);
    let call = json!({"tool_name": "Edit", "tool_input": {"file_path": path,
        "old_string": "1", "new_string": "2"}});
    said(repo, "claude", "before-tool", session, call.clone());
    said(repo, "claude", "after-tool", session, call);
}

#[test]
fn kept_rules_come_back_at_start_and_after_compaction_until_dropped() {
    let repo = Repo::new(
        "kept-compact",
        &[("value.mjs", "export const value = 1;\n")],
    );
    repo.cli(&["keep-rule", "--text", "Never touch the migrations"])
        .unwrap();
    let started = said(
        &repo,
        "claude",
        "session-start",
        "S1",
        json!({"source": "startup"}),
    );
    assert!(started.contains("Never touch the migrations"), "{started}");
    said(
        &repo,
        "claude",
        "before-prompt",
        "S1",
        json!({"prompt": "fix the value"}),
    );
    said(&repo, "claude", "before-compact", "S1", json!({}));
    let restored = said(
        &repo,
        "claude",
        "after-compact",
        "S1",
        json!({"source": "compact"}),
    );
    assert!(
        restored.contains("Never touch the migrations"),
        "{restored}"
    );
    assert!(restored.contains("craft keep-rule --drop"), "{restored}");
    // An ordinary prompt does not repeat them.
    let prompt = said(
        &repo,
        "claude",
        "before-prompt",
        "S1",
        json!({"prompt": "continue"}),
    );
    assert!(!prompt.contains("Never touch the migrations"), "{prompt}");
    repo.cli(&["keep-rule", "--drop", "r1"]).unwrap();
    said(&repo, "claude", "before-compact", "S1", json!({}));
    let dropped = said(
        &repo,
        "claude",
        "after-compact",
        "S1",
        json!({"source": "compact"}),
    );
    assert!(!dropped.contains("Never touch the migrations"), "{dropped}");
}

#[test]
fn without_a_task_the_scope_standards_come_back_after_compaction() {
    let repo = Repo::new(
        "kept-scope",
        &[
            (".craft/project.json", PROJECT),
            ("value.mjs", "export const value = 1;\n"),
        ],
    );
    said(
        &repo,
        "claude",
        "session-start",
        "S1",
        json!({"source": "startup"}),
    );
    said(
        &repo,
        "claude",
        "before-prompt",
        "S1",
        json!({"prompt": "fix the value in value.mjs"}),
    );
    edit(&repo, "S1", "value.mjs");
    said(&repo, "claude", "before-compact", "S1", json!({}));
    let restored = said(
        &repo,
        "claude",
        "after-compact",
        "S1",
        json!({"source": "compact"}),
    );
    assert!(restored.contains("value-check"), "{restored}");
    // Only checked and reviewed standards are restated; advised ones come back with routing.
    assert!(!restored.contains("value-style"), "{restored}");
}

#[test]
fn a_host_without_a_restore_event_restates_kept_rules_at_the_next_prompt() {
    let repo = Repo::new(
        "kept-copilot",
        &[("value.mjs", "export const value = 1;\n")],
    );
    repo.cli(&["keep-rule", "--text", "Never touch the migrations"])
        .unwrap();
    said(&repo, "copilot", "before-compact", "S1", json!({}));
    let prompt = said(
        &repo,
        "copilot",
        "before-prompt",
        "S1",
        json!({"prompt": "continue"}),
    );
    assert!(prompt.contains("Never touch the migrations"), "{prompt}");
    let again = said(
        &repo,
        "copilot",
        "before-prompt",
        "S1",
        json!({"prompt": "continue"}),
    );
    assert!(
        !again.contains("Never touch the migrations"),
        "delivered once: {again}"
    );
}

#[test]
fn without_checkpoints_a_host_without_a_restore_event_still_restates_kept_rules() {
    let repo = Repo::new(
        "kept-no-checkpoint",
        &[
            (
                ".craft/project.json",
                r#"{"formatVersion":1,"checkpoint":{"enabled":false}}"#,
            ),
            ("value.mjs", "export const value = 1;\n"),
        ],
    );
    repo.cli(&["keep-rule", "--text", "Never touch the migrations"])
        .unwrap();
    said(&repo, "copilot", "before-compact", "S1", json!({}));
    let prompt = said(
        &repo,
        "copilot",
        "before-prompt",
        "S1",
        json!({"prompt": "continue"}),
    );
    assert!(prompt.contains("Never touch the migrations"), "{prompt}");
    let again = said(
        &repo,
        "copilot",
        "before-prompt",
        "S1",
        json!({"prompt": "continue"}),
    );
    assert!(
        !again.contains("Never touch the migrations"),
        "delivered once: {again}"
    );
}

#[test]
fn many_long_rules_stay_within_the_hook_limit_and_are_kept_first() {
    let repo = Repo::new(
        "kept-budget",
        &[
            (".craft/project.json", PROJECT),
            ("value.mjs", "export const value = 1;\n"),
        ],
    );
    // Kept rules filled to their byte bound, with characters of several bytes.
    for n in 0..8 {
        let rule = format!("Rule {n}: {}", "näher ".repeat(72));
        repo.cli(&["keep-rule", "--text", rule.trim()]).unwrap();
    }
    assert!(
        repo.cli(&["keep-rule", "--text", "Rule 8: one more"])
            .is_err()
    );
    said(
        &repo,
        "claude",
        "before-prompt",
        "S1",
        json!({"prompt": "fix the value in value.mjs"}),
    );
    edit(&repo, "S1", "value.mjs");
    said(&repo, "claude", "before-compact", "S1", json!({}));
    let restored = said(
        &repo,
        "claude",
        "after-compact",
        "S1",
        json!({"source": "compact"}),
    );
    assert!(restored.len() <= 9_000, "{}", restored.len());
    assert!(restored.contains("Rule 7:"), "{restored}");
    assert!(restored.contains("value-check"), "{restored}");
    assert!(!restored.contains("left out"), "{restored}");
}

#[test]
fn a_cleared_session_gets_the_scope_standards_of_the_session_it_replaced() {
    let repo = Repo::new(
        "kept-clear",
        &[
            (".craft/project.json", PROJECT),
            ("value.mjs", "export const value = 1;\n"),
        ],
    );
    repo.cli(&["keep-rule", "--text", "Never touch the migrations"])
        .unwrap();
    said(
        &repo,
        "claude",
        "session-start",
        "S1",
        json!({"source": "startup"}),
    );
    said(
        &repo,
        "claude",
        "before-prompt",
        "S1",
        json!({"prompt": "fix the value in value.mjs"}),
    );
    edit(&repo, "S1", "value.mjs");
    // Another host's session ran later here; a clear in Claude does not borrow its scope.
    said(
        &repo,
        "codex",
        "session-start",
        "X1",
        json!({"source": "startup"}),
    );
    let cleared = said(
        &repo,
        "claude",
        "session-start",
        "S2",
        json!({"source": "clear"}),
    );
    assert!(cleared.contains("value-check"), "{cleared}");
    assert!(cleared.contains("Never touch the migrations"), "{cleared}");
    // A plain start is a fresh session: the rules come back, another session's scope does not.
    let fresh = said(
        &repo,
        "claude",
        "session-start",
        "S3",
        json!({"source": "startup"}),
    );
    assert!(!fresh.contains("value-check"), "{fresh}");
    assert!(fresh.contains("Never touch the migrations"), "{fresh}");
}
