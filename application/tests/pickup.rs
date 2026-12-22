//! Work picked up from a tracker is asked about whatever the prompt said: sessions replayed
//! by what the agent did, with prompts in several languages and no recognizable wording.
mod support;
use serde_json::{Value, json};
use support::Repo;

const PROJECT: &str = r#"{"formatVersion":1,"modules":[
  {"name":"engine","path":"engine"},{"name":"application","path":"application"}]}"#;
const LOOP: &str = "for i in 371 381 390 399; do echo \"=== $i\"; gh issue view $i -R acme/shop --json title,body,comments -q '.title,.body'; done";

fn hook(host: &str, lifecycle: &str, repo: &Repo, extra: Value) -> Value {
    let mut payload = json!({"session_id": "S1", "cwd": repo.path()});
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
    serde_json::from_str(&wire.stdout).unwrap_or(Value::Null)
}

fn repo(name: &str) -> Repo {
    let repo = Repo::new(
        name,
        &[
            (".craft/project.json", PROJECT),
            ("engine/a.rs", "fn a() {}\n"),
            ("application/b.rs", "fn b() {}\n"),
        ],
    );
    hook(
        "claude",
        "session-start",
        &repo,
        json!({"source": "startup"}),
    );
    repo
}

fn prompt(repo: &Repo, text: &str) -> String {
    hook("claude", "before-prompt", repo, json!({"prompt": text})).to_string()
}

fn tool(repo: &Repo, name: &str, input: Value) -> String {
    hook(
        "claude",
        "before-tool",
        repo,
        json!({"tool_name": name, "tool_input": input}),
    )
    .to_string()
}

fn bash(repo: &Repo, command: &str) -> String {
    tool(repo, "Bash", json!({"command": command}))
}

fn held(answer: &str) -> bool {
    answer.contains("Craft holds this change") && answer.contains("\"deny\"")
}

fn ticket(repo: &Repo, args: &[&str]) -> Result<Value, String> {
    let line = format!("craft ticket {} --session S1", args.join(" "));
    assert!(!held(&bash(repo, &line)), "the intake itself is never held");
    let mut all = vec!["ticket"];
    all.extend_from_slice(args);
    all.extend_from_slice(&["--host", "claude", "--session", "S1"]);
    repo.cli(&all)
}

fn answer(repo: &Repo, question: &str, options: [&str; 2], chosen: &str) {
    let asked = json!([{"question": question, "options":
        [{"label": options[0]}, {"label": options[1]}]}]);
    hook(
        "claude",
        "after-tool",
        repo,
        json!({"tool_name": "AskUserQuestion", "tool_input": {"questions": asked},
            "tool_response": {"answers": {question: chosen}}}),
    );
}

#[test]
fn the_sessions_that_were_never_asked_are_asked_in_any_language() {
    for (at, said) in [
        "lets work on next issue for v0.1.0(https://github.com/acme/shop/milestone/4)",
        "trabajemos en el siguiente issue de v0.1.0",
        "давай возьмём следующую задачу из v0.1.0",
        "次の課題をやってください",
        "nxt 1 plz",
    ]
    .iter()
    .enumerate()
    {
        let repo = repo(&format!("pickup-replay-{at}"));
        prompt(&repo, said);
        assert!(!held(&bash(
            &repo,
            "gh issue list -R acme/shop --milestone v0.1.0 --state all"
        )));
        assert!(!held(&bash(&repo, LOOP)), "reading is never held");
        let start = bash(&repo, "git switch -c fix/one-verdict; cat engine/a.rs");
        assert!(held(&start), "{said}: {start}");
        assert!(start.contains("ticket --ticket"), "{start}");
        // The same first change by any other tool.
        assert!(held(&bash(&repo, "sed -i '' s/a/b/ engine/a.rs")));
        assert!(held(&bash(&repo, "git add -u && git commit -m x")));
        let file = json!({"file_path": format!("{}/engine/a.rs", repo.path())});
        assert!(held(&tool(&repo, "Edit", file)));
    }
}

#[test]
fn a_small_issue_is_asked_about_too_and_only_the_users_answer_makes_it_direct() {
    let repo = repo("pickup-direct");
    bash(&repo, "gh issue view 371 -R acme/shop");
    let facts = [
        "--ticket",
        "371",
        "--criteria",
        "clear",
        "--path",
        "engine/a.rs",
    ];
    let asked = ticket(&repo, &facts).unwrap();
    assert_eq!(asked["mode"], "direct", "{asked}");
    let next = asked["next"].as_str().unwrap();
    assert!(next.contains("Ask the user with AskUserQuestion"), "{next}");
    assert!(
        next.contains("2. Implement directly (Recommended)"),
        "{next}"
    );
    let start = "git switch -c fix/one-verdict";
    assert!(held(&bash(&repo, start)), "asked, not answered");

    // The agent records a choice the user never made.
    let refused = ticket(&repo, &["--ticket", "371", "--accept", "direct"]).unwrap_err();
    assert!(refused.contains("the user has not chosen"), "{refused}");
    assert!(held(&bash(&repo, start)));
    // An answer to another question is not this one's.
    answer(&repo, "371: which parser?", ["old", "new"], "new");
    assert!(ticket(&repo, &["--ticket", "371", "--accept", "direct"]).is_err());

    let options = [
        "1. Planificar primero",
        "2. Implementar directamente (Recomendado)",
    ];
    answer(&repo, "371: ¿planificar primero?", options, options[1]);
    ticket(&repo, &["--ticket", "371", "--accept", "direct"]).unwrap();
    assert!(!held(&bash(&repo, start)));

    // Reading another issue for background holds nothing; a branch for it asks again.
    bash(&repo, "gh issue view 390");
    assert!(!held(&bash(&repo, "sed -i '' s/a/b/ engine/a.rs")));
    assert!(!held(&bash(
        &repo,
        "git worktree add --detach /tmp/base main"
    )));
    assert!(held(&bash(&repo, "git switch -c fix/limits")));
}

#[test]
fn the_users_own_words_let_the_agent_record_them() {
    let repo = repo("pickup-words");
    bash(&repo, LOOP);
    ticket(&repo, &["--ticket", "371", "--criteria", "clear"]).unwrap();
    assert!(ticket(&repo, &["--ticket", "371", "--accept", "direct"]).is_err());
    prompt(&repo, "hazlo directamente");
    ticket(&repo, &["--ticket", "371", "--accept", "direct"]).unwrap();
}

#[test]
fn a_tracker_read_through_mcp_is_a_pickup() {
    let repo = repo("pickup-mcp");
    let read = json!({"issueIdOrKey": "SHOP-12"});
    assert!(!held(&tool(&repo, "mcp__atlassian__getJiraIssue", read)));
    let start = bash(&repo, "git checkout -b shop-12");
    assert!(
        held(&start) && start.contains("--ticket SHOP-12"),
        "{start}"
    );
}

#[test]
fn work_that_is_no_issue_goes_on_by_its_name() {
    let repo = repo("pickup-other");
    bash(&repo, LOOP);
    assert!(held(&bash(&repo, "git switch -c chore/typo")));
    let simple = ticket(
        &repo,
        &[
            "--work",
            "typo",
            "--criteria",
            "clear",
            "--path",
            "engine/a.rs",
        ],
    )
    .unwrap();
    assert!(!simple["next"].as_str().unwrap().contains("Ask the user"));
    assert!(!held(&bash(&repo, "git switch -c chore/typo")));
    // It grows into another module: said once.
    let grown = bash(&repo, "sed -i '' s/b/c/ application/b.rs");
    assert!(grown.contains("now also changes application"), "{grown}");
    assert!(!bash(&repo, "sed -i '' s/b/c/ application/b.rs").contains("work intake"));
}

#[test]
fn each_piece_of_work_with_no_ticket_is_offered_the_choice() {
    let repo = repo("pickup-work");
    prompt(&repo, "work on performance issue in separate worktreee");
    let first = "git worktree add -b perf/search ../search origin/main";
    assert!(bash(&repo, first).contains("work intake"));
    assert!(!bash(&repo, "sed -i '' s/a/b/ engine/a.rs").contains("work intake"));
    let second = "git worktree add -q -b perf/stop-hook ../stop --no-track origin/main";
    assert!(bash(&repo, second).contains("starts other work"));

    // A script that names no file it writes.
    let script = self::repo("pickup-script");
    let call = json!({"tool_name": "Bash", "tool_input": {"command": "python3 edit.py"}});
    hook("claude", "before-tool", &script, call.clone());
    assert!(
        !hook("claude", "after-tool", &script, call.clone())
            .to_string()
            .contains("work intake")
    );
    script.write("engine/a.rs", "fn a() { b() }\n");
    assert!(
        hook("claude", "after-tool", &script, call)
            .to_string()
            .contains("work intake")
    );
}

#[test]
fn offers_turned_off_hold_nothing() {
    let off = Repo::new(
        "pickup-off",
        &[(
            ".craft/project.json",
            r#"{"formatVersion":1,"routing":{"ticketOffer":false}}"#,
        )],
    );
    hook(
        "claude",
        "session-start",
        &off,
        json!({"source": "startup"}),
    );
    bash(&off, LOOP);
    assert!(!held(&bash(&off, "git switch -c x")));
}
