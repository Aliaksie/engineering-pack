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
    // Git's own default branch name differs between machines.
    repo.git(&["branch", "-M", "main"]);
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

/// `path` as a POSIX shell takes it unquoted, where a backslash escapes.
fn shell_path(path: &str) -> String {
    path.replace('\\', "/")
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
    assert!(user.contains("no independent review of fix/x"), "{user}");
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
    let there = format!("cd {} && gh pr create --fill", shell_path(other.path()));
    assert!(!held(&bash(&on, &there)));
}

/// The question a host shows the user for `command`: its text.
fn asked(repo: &Repo, command: &str) -> String {
    let answer: Value = serde_json::from_str(&bash(repo, command)).unwrap();
    let output = &answer["hookSpecificOutput"];
    assert_eq!(output["permissionDecision"], "ask", "{command}: {answer}");
    output["permissionDecisionReason"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn the_offer_joins_whatever_question_the_command_asks_and_never_lifts_a_refusal() {
    let repo = repo("review-compound", r#"{"formatVersion":1}"#);
    for command in [
        "git push -f origin fix/x && gh pr create --fill",
        "gh release create v1 && gh pr create --fill",
    ] {
        let user = asked(&repo, command);
        assert!(user.contains("no independent review"), "{user}");
    }
    let forbidden = bash(&repo, "git reset --hard && gh pr create --fill");
    assert!(
        forbidden.contains("\"deny\"") && !forbidden.contains("independent review"),
        "{forbidden}"
    );
    // A host that cannot ask refuses the command once and has the agent offer the review: the
    // user has no question there to allow or decline.
    let codex = tool("codex", &repo, "Bash", json!({"command": PR}));
    assert!(
        codex.contains("safety policy") && codex.contains("no independent review"),
        "{codex}"
    );
    assert!(!held(&codex), "{codex}");
    assert!(
        codex.contains("offer the user one") && codex.contains("--review done"),
        "{codex}"
    );
    assert!(!codex.contains("allow it to open"), "{codex}");
}

#[test]
fn a_review_of_an_earlier_pull_request_does_not_count_for_a_later_one() {
    let repo = repo("review-earlier", ALLOWED);
    let reviewed = commit(&repo, "fn a() { b() }\n");
    review(&repo, &["done", "--commit", &reviewed]).unwrap();
    assert!(!held(&bash(&repo, PR)));
    // A branch cut from the reviewed one, with no remote that names the base.
    repo.git(&["switch", "-q", "-c", "fix/stacked"]);
    commit(&repo, "fn a() { c() }\n");
    assert!(held(&bash(&repo, "gh pr create --base main")));
    // The name used again for new work; a skip of the first does not cover it either.
    hook("claude", "before-prompt", &repo, json!({"prompt": "go"}));
    review(&repo, &["skip"]).unwrap();
    assert!(!held(&bash(&repo, PR)));
    repo.git(&["switch", "-q", "-C", "fix/stacked", "main"]);
    commit(&repo, "fn a() { d() }\n");
    assert!(held(&bash(&repo, PR)));
}

#[test]
fn the_user_hears_which_commit_the_review_covers_where_nothing_is_asked() {
    let repo = repo("review-older", ALLOWED);
    let reviewed = commit(&repo, "fn a() { b() }\n");
    review(&repo, &["done", "--commit", &reviewed]).unwrap();
    let covers = format!("covers {}", &reviewed[..7]);
    assert!(!bash(&repo, PR).contains(&covers));
    // The command commits once more before it opens the request.
    assert!(
        bash(
            &repo,
            "git commit -qam x --no-verify && gh pr create --fill"
        )
        .contains(&covers)
    );
    commit(&repo, "fn a() { c() }\n");
    assert!(bash(&repo, PR).contains(&covers));
}

#[test]
fn a_choice_survives_the_delivery_decision_and_a_chosen_review_is_not_skipped_by_the_agent() {
    let repo = repo("review-chosen", ALLOWED);
    assert!(held(&bash(&repo, PR)));
    let options = ["1. Review first", "2. Open it now"];
    answer(&repo, "Review? [review fix/x]", options, options[0]);
    hook(
        "claude",
        "before-prompt",
        &repo,
        json!({"prompt": "review please"}),
    );
    assert!(review(&repo, &["skip"]).is_err());
    let waiting = bash(&repo, PR);
    assert!(
        waiting.contains("ask again"),
        "a way out is named: {waiting}"
    );
    answer(&repo, "Review? [review fix/x]", options, options[1]);
    repo.cli(&[
        "ticket",
        "--ticket",
        "7",
        "--accept",
        "direct",
        "--session",
        "S1",
    ])
    .unwrap();
    assert!(!held(&bash(&repo, PR)));
}

#[test]
fn a_command_run_in_a_linked_worktree_answers_the_session_of_the_main_checkout() {
    let repo = repo("review-worktree", ALLOWED);
    let place = format!("{}-linked", repo.path());
    repo.git(&["worktree", "add", "-q", "-b", "fix/w", &place]);
    let there = shell_path(&place);
    let opening = format!("cd {there} && gh pr create --fill");
    let first = bash(&repo, &opening);
    assert!(held(&first) && first.contains("[review fix/w]"), "{first}");
    hook(
        "claude",
        "before-prompt",
        &repo,
        json!({"prompt": "sin revisión"}),
    );
    let run = |args: &[&str]| {
        std::process::Command::new(env!("CARGO_BIN_EXE_craft"))
            .args(args)
            .args(["--session", "S1", "--host", "claude"])
            .current_dir(&place)
            .output()
            .unwrap()
    };
    let skipped = run(&["ticket", "--review", "skip"]);
    assert!(
        skipped.status.success(),
        "{}",
        String::from_utf8_lossy(&skipped.stderr)
    );
    assert!(!held(&bash(&repo, &opening)));
    // The delivery choice of an issue is answered from there too.
    bash(&repo, "gh issue view 7");
    let start = format!("cd {there} && git switch -c other");
    assert!(bash(&repo, &start).contains("Craft holds this change"));
    assert!(
        run(&["ticket", "--ticket", "7", "--criteria", "clear"])
            .status
            .success()
    );
    hook(
        "claude",
        "before-prompt",
        &repo,
        json!({"prompt": "directo"}),
    );
    assert!(
        run(&["ticket", "--ticket", "7", "--accept", "direct"])
            .status
            .success()
    );
    assert!(!bash(&repo, &start).contains("Craft holds this change"));
    repo.git(&["worktree", "remove", "--force", &place]);
}

#[test]
fn another_repositorys_request_is_not_this_projects() {
    let repo = repo("review-elsewhere", ALLOWED);
    repo.git(&["remote", "add", "origin", "git@github.com:acme/shop.git"]);
    let open = |name: &str| {
        let input = json!({"owner": "acme", "repo": name, "head": "fix/x"});
        held(&tool(
            "claude",
            &repo,
            "mcp__github__create_pull_request",
            input,
        ))
    };
    assert!(!open("other"));
    assert!(open("shop"));
    let elsewhere = std::env::temp_dir();
    let there = format!(
        "cd {} && gh -R acme/other pr create",
        shell_path(elsewhere.to_str().unwrap())
    );
    assert!(!held(&bash(&repo, &there)));
}

#[test]
fn a_run_no_one_can_answer_is_not_held() {
    let repo = repo("review-unattended", ALLOWED);
    let run = |lifecycle: &str, payload: Value| {
        let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_craft"))
            .args(["hook", "claude", lifecycle, "--package", "craft-delivery"])
            .args(["--handler", "deliver"])
            .current_dir(repo.path())
            .env("CRAFT_UNATTENDED", "1")
            .env("CRAFT_EVIDENCE_WARM", "0")
            .env_remove("CLAUDE_PROJECT_DIR")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        std::io::Write::write_all(&mut input, payload.to_string().as_bytes()).unwrap();
        drop(input);
        String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap()
    };
    run(
        "session-start",
        json!({"session_id": "S2", "cwd": repo.path(), "source": "startup"}),
    );
    let call = json!({"session_id": "S2", "cwd": repo.path(), "tool_name": "Bash",
        "tool_input": {"command": PR}});
    assert!(!held(&run("before-tool", call)));
}
