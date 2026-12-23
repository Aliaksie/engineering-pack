//! A pull request is offered an independent review before it opens, planned or not, and the
//! user is asked once.
mod support;
use serde_json::{Value, json};
use support::Repo;

/// Posting to the code host needs no confirmation here, so the offer is a question of its own.
const ALLOWED: &str = r#"{"formatVersion":1,"safety":{"outcomes":{"post-to-code-host":"allow"}}}"#;
const PR: &str = "git push -u origin HEAD && gh pr create --fill";

fn hook(host: &str, lifecycle: &str, repo: &Repo, extra: Value) -> String {
    let mut payload = json!({"session_id": "S1", "cwd": repo.path()});
    for (key, value) in extra.as_object().unwrap() {
        payload[key] = value.clone();
    }
    let args = [
        host,
        lifecycle,
        "--package",
        "craft-delivery",
        "--handler",
        "deliver",
    ]
    .map(str::to_owned);
    let (wire, _) = craft_application::hook::run(&args, &mut payload.to_string().as_bytes());
    assert_eq!(wire.exit_code, 0, "{lifecycle}: {}", wire.stderr);
    wire.stdout
}

fn repo(name: &str, project: &str) -> Repo {
    let repo = Repo::new(
        name,
        &[(".craft/project.json", project), ("a.rs", "fn a() {}\n")],
    );
    repo.git(&["switch", "-q", "-c", "fix/x"]);
    hook(
        "claude",
        "session-start",
        &repo,
        json!({"source": "startup"}),
    );
    repo
}

fn tool(host: &str, repo: &Repo, name: &str, input: Value) -> String {
    let call = json!({"tool_name": name, "tool_input": input});
    hook(host, "before-tool", repo, call)
}

fn bash(repo: &Repo, command: &str) -> String {
    tool("claude", repo, "Bash", json!({"command": command}))
}

fn held(answer: &str) -> bool {
    answer.contains("Craft holds this pull request") && answer.contains("\"deny\"")
}

fn review(repo: &Repo, args: &[&str]) -> Result<Value, String> {
    let mut all = vec!["ticket", "--session", "S1", "--review"];
    all.extend_from_slice(args);
    repo.cli(&all)
}

fn answer(repo: &Repo, question: &str, options: [&str; 2], chosen: &str) {
    let asked = json!([{"question": question,
        "options": [{"label": options[0]}, {"label": options[1]}]}]);
    hook(
        "claude",
        "after-tool",
        repo,
        json!({"tool_name": "AskUserQuestion", "tool_input": {"questions": asked},
            "tool_response": {"answers": {question: chosen}}}),
    );
}

fn commit(repo: &Repo, text: &str) -> String {
    repo.write("a.rs", text);
    repo.git(&["commit", "-qam", "change"]);
    let head = std::process::Command::new("git")
        .args(["-C", repo.path(), "rev-parse", "HEAD"])
        .output()
        .unwrap();
    String::from_utf8(head.stdout).unwrap().trim().to_owned()
}

#[test]
fn a_pull_request_waits_until_the_user_chose_in_any_language() {
    let repo = repo("review-skip", ALLOWED);
    let first = bash(&repo, PR);
    assert!(held(&first) && first.contains("[review fix/x]"), "{first}");
    let read = bash(&repo, "gh pr view 3");
    assert!(!held(&read), "{read}");
    assert!(held(&tool(
        "claude",
        &repo,
        "mcp__github__create_pull_request",
        json!({"head": "fix/x", "title": "T"})
    )));
    // The agent cannot decline the review for the user.
    let refused = review(&repo, &["skip"]).unwrap_err();
    assert!(refused.contains("the user has not chosen"), "{refused}");
    let options = ["1. Revisar primero", "2. Abrir ya"];
    answer(&repo, "fix/x: which format?", options, options[1]);
    assert!(held(&bash(&repo, PR)), "another question decides nothing");
    answer(&repo, "¿Revisar antes? [review fix/x]", options, options[1]);
    assert!(!held(&bash(&repo, PR)));
    // Another branch is another pull request.
    repo.git(&["switch", "-q", "-c", "fix/y"]);
    assert!(held(&bash(&repo, PR)));
    hook(
        "claude",
        "before-prompt",
        &repo,
        json!({"prompt": "sin revisión"}),
    );
    assert_eq!(review(&repo, &["skip"]).unwrap()["source"], "agent");
    assert!(!held(&bash(&repo, PR)));
}

#[test]
fn a_review_the_user_chose_is_awaited_and_not_offered_again_after_fixes() {
    let repo = repo("review-done", ALLOWED);
    let reviewed = commit(&repo, "fn a() { b() }\n");
    assert!(held(&bash(&repo, PR)));
    let options = ["1. Review first (Recommended)", "2. Open it now"];
    answer(&repo, "Review? [review fix/x]", options, options[0]);
    let waiting = bash(&repo, PR);
    assert!(
        held(&waiting) && waiting.contains("chose a review"),
        "{waiting}"
    );
    assert!(review(&repo, &["done", "--commit", "abcdef1"]).is_err());
    let done = review(&repo, &["done", "--commit", &reviewed[..7]]).unwrap();
    assert_eq!(done["commit"], reviewed.as_str());
    assert!(!held(&bash(&repo, PR)));
    commit(&repo, "fn a() { c() }\n");
    assert!(!held(&bash(&repo, PR)), "fixes after the review");
    // Work of a branch that does not hold the reviewed commit.
    repo.git(&["switch", "-q", "-c", "fix/z", "main"]);
    assert!(held(&bash(&repo, PR)));
}

#[test]
fn the_hosts_own_confirmation_carries_the_offer_so_the_user_is_asked_once() {
    let repo = repo("review-ask", r#"{"formatVersion":1}"#);
    let reviewed = commit(&repo, "fn a() { b() }\n");
    let asked = |repo: &Repo| -> (String, Value) {
        let answer: Value = serde_json::from_str(&bash(repo, PR)).unwrap();
        let output = &answer["hookSpecificOutput"];
        assert_eq!(output["permissionDecision"], "ask", "{answer}");
        let reason = output["permissionDecisionReason"].as_str().unwrap();
        (reason.to_owned(), output["additionalContext"].clone())
    };
    let (user, agent) = asked(&repo);
    assert!(user.contains("No independent review of fix/x"), "{user}");
    assert!(agent.as_str().unwrap().contains("--review done"), "{agent}");
    review(&repo, &["done", "--commit", &reviewed]).unwrap();
    let (user, agent) = asked(&repo);
    assert!(!user.contains("review") && agent.is_null(), "{user}");
    commit(&repo, "fn a() { c() }\n");
    let (user, _) = asked(&repo);
    assert!(
        user.contains(&format!("covers {}", &reviewed[..7])),
        "{user}"
    );
}

#[test]
fn a_host_with_no_question_craft_reads_takes_the_agents_report() {
    let repo = repo("review-codex", ALLOWED);
    let call = || tool("codex", &repo, "Bash", json!({"command": PR}));
    assert!(held(&call()));
    review(&repo, &["skip"]).unwrap();
    assert!(!held(&call()));
}

#[test]
fn nothing_is_held_when_turned_off_or_for_another_repository() {
    let off = repo(
        "review-off",
        r#"{"formatVersion":1,"routing":{"reviewOffer":false},
            "safety":{"outcomes":{"post-to-code-host":"allow"}}}"#,
    );
    assert!(!held(&bash(&off, PR)));
    let on = repo("review-here", ALLOWED);
    let other = repo("review-other", ALLOWED);
    let there = format!("cd {} && gh pr create --fill", other.path());
    assert!(!held(&bash(&on, &there)));
}
