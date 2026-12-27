//! Work that starts from a ticket, as a session meets it: the prompt naming the ticket tells
//! the agent to state its facts, `craft ticket` decides direct, plan-first or ask and words
//! the next step for the host, and a planned change the user accepted ends with a review offer.
mod support;
use serde_json::{Value, json};
use support::Repo;

const PROJECT: &str = r#"{"formatVersion":1,"modules":[
  {"name":"engine","path":"engine"},{"name":"application","path":"application"}]}"#;
const ISSUE: &str = "https://github.com/acme/shop/issues/145";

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
    if wire.stdout.is_empty() {
        return Value::Null;
    }
    serde_json::from_str(&wire.stdout).unwrap()
}

fn context(output: &Value) -> String {
    output["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

fn prompted(repo: &Repo, prompt: &str) -> String {
    context(&hook(
        "claude",
        "before-prompt",
        repo,
        json!({"prompt": prompt, "hook_event_name": "UserPromptSubmit"}),
    ))
}

#[test]
fn a_prompt_that_names_a_ticket_asks_for_its_facts_before_any_edit() {
    let repo = Repo::new("ticket-intake", &[(".craft/project.json", PROJECT)]);
    hook(
        "claude",
        "session-start",
        &repo,
        json!({"source": "startup"}),
    );
    let said = prompted(&repo, &format!("let's implement {ISSUE}"));
    assert!(said.contains("Craft ticket intake"), "{said}");
    assert!(
        said.contains(&format!("craft ticket --ticket {ISSUE} --criteria")),
        "{said}"
    );
    assert!(said.contains("--host claude --session S1"), "{said}");
    assert!(!prompted(&repo, "fix the parser").contains("ticket intake"));

    // Turned off by the project.
    let off = Repo::new(
        "ticket-off",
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
    assert!(!prompted(&off, &format!("implement {ISSUE}")).contains("ticket intake"));
}

#[test]
fn a_small_ticket_is_the_users_choice_and_small_work_with_no_ticket_goes_on() {
    let repo = Repo::new("ticket-direct-kept", &[(".craft/project.json", PROJECT)]);
    hook(
        "claude",
        "session-start",
        &repo,
        json!({"source": "startup"}),
    );
    let said = prompted(&repo, &format!("let's implement {ISSUE}"));
    // A refused intake is said to the user, not passed over.
    assert!(said.contains("If the host refuses the command"), "{said}");
    let direct = repo
        .cli(&[
            "ticket",
            "--ticket",
            ISSUE,
            "--criteria",
            "clear",
            "--questions",
            "0",
            "--path",
            "application/src/hook.rs",
            "--host",
            "claude",
            "--session",
            "S1",
        ])
        .unwrap();
    assert_eq!(direct["mode"], "direct", "{direct}");
    let next = direct["next"].as_str().unwrap();
    // Work on a tracker's issue is asked about, with the smaller step recommended.
    assert!(next.contains("Ask the user with AskUserQuestion"), "{next}");
    assert!(
        next.contains("2. Implement directly (Recommended)"),
        "{next}"
    );
    assert!(next.contains("--accept direct --session S1"), "{next}");

    // Work named in a phrase is named by its words joined, not refused.
    let work = Repo::new("work-phrase", &[("package.json", "{}")]);
    let named = work
        .cli(&[
            "ticket",
            "--work",
            "fix duration padding",
            "--criteria",
            "clear",
            "--path",
            "src/duration.js",
            "--session",
            "S1",
        ])
        .unwrap();
    assert_eq!(named["ticket"], "work:fix-duration-padding", "{named}");
    // Craft decides it and keeps that itself: no question and no choice to record.
    let next = named["next"].as_str().unwrap();
    assert!(next.contains("implement directly"), "{next}");
    assert!(!next.contains("--accept"), "{next}");
    assert!(work.cli(&["ticket", "--work", "a/b"]).is_err());
}

#[test]
fn the_decision_follows_the_tickets_facts_and_the_hosts_question_tool() {
    let repo = Repo::new("ticket-decide", &[(".craft/project.json", PROJECT)]);
    let decide = |host: &str, extra: &[&str]| {
        let mut args = vec![
            "ticket",
            "--ticket",
            ISSUE,
            "--criteria",
            "clear",
            "--host",
            host,
            "--session",
            "S1",
        ];
        args.extend_from_slice(extra);
        repo.cli(&args).unwrap()
    };
    // One module, no contract, clear criteria: direct, one line for the user.
    let direct = decide("claude", &["--path", "application/src/hook.rs"]);
    assert_eq!(direct["mode"], "direct", "{direct}");
    assert_eq!(
        direct["line"],
        "Craft: direct delivery (1 module, no contract change, clear acceptance criteria)"
    );
    // Two modules and the published schema: plan first, asked with the host's question tool.
    let plan = decide(
        "claude",
        &[
            "--path",
            "engine/src/contracts.rs",
            "--path",
            "application/src/project.rs",
            "--path",
            "schemas/project.schema.json",
        ],
    );
    assert_eq!(plan["mode"], "plan", "{plan}");
    assert_eq!(
        plan["line"],
        "Craft suggests: plan → implement → review (2 modules, schema change)"
    );
    let next = plan["next"].as_str().unwrap();
    assert!(next.contains("Ask the user with AskUserQuestion"), "{next}");
    assert!(
        next.contains(&format!(
            "craft ticket --ticket {ISSUE} --accept plan --session S1"
        )),
        "{next}"
    );
    // A host without a question tool: a visible line, asked in the reply.
    let codex = decide(
        "codex",
        &["--path", "engine/a.rs", "--path", "application/b.rs"],
    );
    assert!(
        codex["next"]
            .as_str()
            .unwrap()
            .starts_with("Tell the user this line as is"),
        "{codex}"
    );
    // Open questions come first; a state format the agent names is a contract too.
    let ask = decide("claude", &["--questions", "2"]);
    assert_eq!(ask["mode"], "ask", "{ask}");
    let stated = decide("claude", &["--affects", "state", "--path", "engine/a.rs"]);
    assert_eq!(stated["reasons"], json!(["state change"]), "{stated}");

    let missing = repo.cli(&["ticket", "--ticket", ISSUE]).unwrap_err();
    assert!(missing.contains("--criteria"), "{missing}");
    let elsewhere = repo.cli(&["route", "--criteria", "clear"]).unwrap_err();
    assert!(elsewhere.contains("supported by ticket"), "{elsewhere}");
}

/// The ticket's plan recorded with one task and approved by the user, so files may change.
fn approved_plan(repo: &Repo) {
    let tasks = repo.input(
        "approved.json",
        &json!({"tasks": [{"id": "a", "goal": "Change a"}]}),
    );
    repo.cli(&[
        "plan-create",
        "--plan",
        "issue-145",
        "--goal",
        "Ship",
        "--data",
        &tasks,
    ])
    .unwrap();
    repo.cli(&["ticket", "--ticket", ISSUE, "--approve", "--session", "S1"])
        .unwrap();
}

#[test]
fn an_accepted_plan_ends_the_change_with_a_review_offer_said_once() {
    let repo = Repo::new(
        "ticket-review",
        &[
            (".craft/project.json", PROJECT),
            ("engine/a.rs", "fn a() {}\n"),
        ],
    );
    hook(
        "claude",
        "session-start",
        &repo,
        json!({"source": "startup"}),
    );
    let accepted = repo
        .cli(&[
            "ticket",
            "--ticket",
            ISSUE,
            "--accept",
            "plan",
            "--session",
            "S1",
        ])
        .unwrap();
    assert_eq!(accepted["delivery"], "plan", "{accepted}");
    assert!(
        accepted["next"]
            .as_str()
            .unwrap()
            .contains("--approve --session S1"),
        "{accepted}"
    );
    // The same ticket in a later prompt is not taken in again.
    assert!(!prompted(&repo, &format!("now comment on {ISSUE}")).contains("ticket intake"));

    let notice = |repo: &Repo| {
        hook("claude", "turn-end", repo, json!({}))["systemMessage"]
            .as_str()
            .map(str::to_owned)
    };
    assert_eq!(notice(&repo), None, "nothing changed yet");
    approved_plan(&repo);
    let call = json!({"tool_name": "Bash", "tool_input": {"command": "sh ./write.sh"}});
    hook("claude", "before-tool", &repo, call.clone());
    repo.write("engine/a.rs", "fn a() { b() }\n");
    hook("claude", "after-tool", &repo, call);
    // The review is of the commit, in a context of its own: Claude's agent tool starts it.
    let offer = notice(&repo).unwrap_or_default();
    for named in ["craft-review:review-change", ISSUE, "Agent"] {
        assert!(offer.contains(named), "{offer}");
    }
    assert_eq!(notice(&repo), None, "said once");

    let refused = repo
        .cli(&["ticket", "--ticket", ISSUE, "--accept", "plan"])
        .unwrap_err();
    assert!(refused.contains("--session"), "{refused}");
}

/// A stop that first names a declared check to run keeps the review due: the next stop names
/// it, though no file changed since.
#[test]
fn a_review_offer_waits_for_a_check_reminder_and_comes_next() {
    let project = r#"{"formatVersion":1,"modules":[{"name":"engine","path":"engine",
      "checks":[{"command":"git","args":["--version"],"id":"engine-build"}]}]}"#;
    let repo = Repo::new(
        "ticket-review-later",
        &[
            (".craft/project.json", project),
            ("engine/a.rs", "fn a() {}\n"),
        ],
    );
    hook(
        "claude",
        "session-start",
        &repo,
        json!({"source": "startup"}),
    );
    repo.cli(&[
        "ticket",
        "--ticket",
        ISSUE,
        "--accept",
        "plan",
        "--session",
        "S1",
    ])
    .unwrap();
    let notice = |repo: &Repo| {
        hook("claude", "turn-end", repo, json!({}))["systemMessage"]
            .as_str()
            .map(str::to_owned)
    };
    approved_plan(&repo);
    let call = json!({"tool_name": "Bash", "tool_input": {"command": "sh ./write.sh"}});
    hook("claude", "before-tool", &repo, call.clone());
    repo.write("engine/a.rs", "fn a() { b() }\n");
    hook("claude", "after-tool", &repo, call);
    let first = notice(&repo).unwrap_or_default();
    assert!(first.contains("craft check --stage commit"), "{first}");
    repo.cli(&["check", "--session", "S1", "--json"]).unwrap();
    let second = notice(&repo).unwrap_or_default();
    assert!(
        second.contains("craft-review:review-change") && second.contains(ISSUE),
        "{second}"
    );
    assert_eq!(notice(&repo), None, "said once");
}

/// One host's tool call before it runs, as the deny it answers with or its plain output.
fn before(host: &str, repo: &Repo, tool: &str, input: Value) -> String {
    let args: Vec<String> = [
        host,
        "before-tool",
        "--package",
        "craft-delivery",
        "--handler",
        "deliver",
    ]
    .iter()
    .map(|a| a.to_string())
    .collect();
    let payload = json!({"session_id": "S1", "cwd": repo.path(), "hook_event_name": "PreToolUse",
        "tool_name": tool, "tool_input": input});
    let (wire, _) = craft_application::hook::run(&args, &mut payload.to_string().as_bytes());
    match wire.exit_code {
        2 => format!("deny {}", wire.stderr),
        0 if wire.stdout.contains(r#""deny""#) => format!("deny {}", wire.stdout),
        0 => wire.stdout,
        code => panic!("exit {code}: {}", wire.stderr),
    }
}

#[test]
fn a_planned_ticket_holds_file_edits_until_the_user_approves_its_plan() {
    let repo = Repo::new(
        "ticket-approval",
        &[
            (".craft/project.json", PROJECT),
            ("engine/a.rs", "fn a() {}\n"),
        ],
    );
    hook(
        "claude",
        "session-start",
        &repo,
        json!({"source": "startup"}),
    );
    let ticket = |extra: &[&str]| {
        let mut args = vec!["ticket", "--ticket", ISSUE, "--session", "S1"];
        args.extend(extra);
        repo.cli(&args)
    };
    let accepted = ticket(&["--accept", "plan", "--host", "claude"]).unwrap();
    assert_eq!(accepted["plan"], "issue-145", "{accepted}");
    let next = accepted["next"].as_str().unwrap();
    assert!(
        next.contains(&format!(
            "craft plan-create --plan issue-145 --reference link:{ISSUE} --goal"
        )),
        "{next}"
    );
    assert!(
        next.contains("ask the user with AskUserQuestion to approve the plan"),
        "{next}"
    );

    let edit = json!({"file_path": "engine/a.rs", "old_string": "a", "new_string": "b"});
    let held = before("claude", &repo, "Edit", edit.clone());
    assert!(held.starts_with("deny "), "{held}");
    assert!(
        held.contains("plan issue-145 is not recorded yet"),
        "{held}"
    );
    assert!(held.contains("--accept direct"), "{held}");
    // Shell commands are not held.
    let shell = before("claude", &repo, "Bash", json!({"command": "git status"}));
    assert!(!shell.starts_with("deny "), "{shell}");
    // The plan's own task list outside the repository is not held; another worktree of the
    // repository is.
    let outside = repo.root.with_extension("inputs");
    let scratch = outside.join("scratch/tasks.json");
    let list = json!({"file_path": scratch, "content": "{}"});
    let written = before("claude", &repo, "Write", list);
    assert!(!written.starts_with("deny "), "{written}");
    let worktree = outside.join("wt");
    repo.git(&[
        "worktree",
        "add",
        "-q",
        "-b",
        "work",
        worktree.to_str().unwrap(),
    ]);
    let there =
        json!({"file_path": worktree.join("engine/a.rs"), "old_string": "a", "new_string": "b"});
    let held_there = before("claude", &repo, "Edit", there);
    assert!(held_there.starts_with("deny "), "{held_there}");

    let missing = ticket(&["--approve"]).unwrap_err();
    assert!(missing.contains("no plan issue-145"), "{missing}");
    let empty = repo.input("empty.json", &json!({"tasks": []}));
    repo.cli(&[
        "plan-create",
        "--plan",
        "issue-145",
        "--goal",
        "Ship",
        "--data",
        &empty,
    ])
    .unwrap();
    assert!(before("claude", &repo, "Edit", edit.clone()).contains("has no tasks yet"));
    let bare = ticket(&["--approve"]).unwrap_err();
    assert!(bare.contains("no tasks to approve"), "{bare}");

    let tasks = repo.input(
        "tasks.json",
        &json!({"tasks": [{"id": "a", "goal": "Change a"}, {"id": "b", "goal": "Test a", "dependsOn": ["a"]}]}),
    );
    repo.cli(&[
        "plan-update",
        "--plan",
        "issue-145",
        "--expected-revision",
        "1",
        "--data",
        &tasks,
    ])
    .unwrap();
    assert!(before("claude", &repo, "Edit", edit.clone()).contains("has not approved plan"));
    let approved = ticket(&["--approve"]).unwrap();
    assert_eq!(approved["approved"]["revision"], 2, "{approved}");
    assert!(
        approved["next"]
            .as_str()
            .unwrap()
            .contains("craft task-start --session S1 --plan issue-145 --ready"),
        "{approved}"
    );
    assert!(!before("claude", &repo, "Edit", edit.clone()).starts_with("deny "));

    // Progress keeps the approval; a changed plan needs it again.
    repo.cli(&[
        "task-start",
        "--session",
        "S1",
        "--task",
        "a",
        "--plan",
        "issue-145",
    ])
    .unwrap();
    assert!(!before("claude", &repo, "Edit", edit.clone()).starts_with("deny "));
    let added = repo.input(
        "added.json",
        &json!({"tasks": [{"id": "c", "goal": "Document a"}]}),
    );
    repo.cli(&[
        "plan-update",
        "--plan",
        "issue-145",
        "--expected-revision",
        "3",
        "--data",
        &added,
    ])
    .unwrap();
    let changed = before("claude", &repo, "Edit", edit.clone());
    assert!(
        changed.contains("changed since the user approved it"),
        "{changed}"
    );

    // Every host whose hooks can refuse a tool refuses its own edit tool the same way.
    for (host, tool, input) in [
        (
            "codex",
            "apply_patch",
            json!({"command": "*** Begin Patch\n*** Update File: engine/a.rs\n@@\n-a\n+b\n*** End Patch"}),
        ),
        (
            "cursor",
            "Write",
            json!({"file_path": "engine/a.rs", "content": "b"}),
        ),
        (
            "copilot",
            "edit",
            json!({"path": "engine/a.rs", "old_str": "a", "new_str": "b"}),
        ),
        (
            "gemini",
            "replace",
            json!({"file_path": "engine/a.rs", "old_string": "a", "new_string": "b"}),
        ),
    ] {
        let output = before(host, &repo, tool, input);
        assert!(output.starts_with("deny "), "{host} {tool}: {output}");
        assert!(
            output.contains("changed since the user approved it"),
            "{host}: {output}"
        );
    }
    ticket(&["--approve"]).unwrap();
    assert!(!before("codex", &repo, "apply_patch", json!({"command": "*** Begin Patch\n*** Update File: engine/a.rs\n@@\n-a\n+b\n*** End Patch"})).starts_with("deny "));

    // Implementing directly holds nothing.
    ticket(&["--accept", "direct"]).unwrap();
    hook(
        "claude",
        "session-start",
        &repo,
        json!({"source": "startup"}),
    );
    assert!(!before("claude", &repo, "Edit", edit).starts_with("deny "));
}

/// The reason a turn-end hook holds the stop with, `None` when it lets the turn end. Claude
/// Code continues the turn with it as context, Cursor with a follow-up message, Codex with a
/// blocking reason.
fn held_stop(host: &str, repo: &Repo) -> Option<String> {
    let output = hook(host, "turn-end", repo, json!({}));
    let reason = match output["decision"].as_str() {
        Some("block") => output["reason"].as_str(),
        _ => output["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .or(output["followup_message"].as_str()),
    };
    reason
        .filter(|reason| reason.contains("Craft stop review"))
        .map(str::to_owned)
}

/// A shell command passes the hold on edit tools: the stop names what it changed in the
/// repository while the plan waits for approval, once, and nothing once the plan is approved,
/// for files elsewhere, or for files that were already changed when the plan was chosen.
#[test]
fn a_stop_names_repository_changes_made_while_the_plan_awaits_approval() {
    let repo = Repo::new(
        "ticket-unapproved",
        &[
            (".craft/project.json", PROJECT),
            ("engine/a.rs", "fn a() {}\n"),
            ("engine/b.rs", "fn b() {}\n"),
        ],
    );
    for host in ["claude", "codex"] {
        hook(host, "session-start", &repo, json!({"source": "startup"}));
    }
    // Already changed before the user chose to plan first: not the plan's change.
    repo.write("engine/b.rs", "fn b() { 1 }\n");
    repo.cli(&[
        "ticket",
        "--ticket",
        ISSUE,
        "--accept",
        "plan",
        "--session",
        "S1",
    ])
    .unwrap();
    // Cursor tells no session's writes from others': only the baseline keeps engine/b.rs out.
    assert_eq!(held_stop("cursor", &repo), None, "nothing changed since");

    let call =
        json!({"tool_name": "Bash", "tool_input": {"command": "sed -i '' s/a/c/ engine/a.rs"}});
    hook("claude", "before-tool", &repo, call.clone());
    repo.write("engine/a.rs", "fn c() {}\n");
    let outside = repo.root.with_extension("inputs").join("scratch.txt");
    std::fs::create_dir_all(outside.parent().unwrap()).unwrap();
    std::fs::write(&outside, "notes").unwrap();
    hook("claude", "after-tool", &repo, call);
    let reason = held_stop("claude", &repo).expect("the stop is held");
    assert!(
        reason.contains("engine/a.rs changed while edits wait for approval"),
        "{reason}"
    );
    assert!(
        reason.contains("plan issue-145 is not recorded yet"),
        "{reason}"
    );
    assert!(reason.contains("--accept direct"), "{reason}");
    assert!(!reason.contains("engine/b.rs"), "{reason}");
    assert!(!reason.contains("scratch"), "{reason}");
    assert_eq!(held_stop("claude", &repo), None, "said once per change");

    // Codex: a further change is named the same way.
    let call = json!({"tool_name": "shell", "tool_input": {"command": "./write.sh"}});
    hook("codex", "before-tool", &repo, call.clone());
    repo.write("engine/a.rs", "fn d() {}\n");
    hook("codex", "after-tool", &repo, call);
    let codex = held_stop("codex", &repo).expect("codex holds the stop");
    assert!(
        codex.contains("engine/a.rs changed while edits wait for approval"),
        "{codex}"
    );

    // Approved: a change goes unreported by this check.
    approved_plan(&repo);
    let call = json!({"tool_name": "Bash", "tool_input": {"command": "./write.sh"}});
    hook("claude", "before-tool", &repo, call.clone());
    repo.write("engine/a.rs", "fn e() {}\n");
    hook("claude", "after-tool", &repo, call);
    let after = held_stop("claude", &repo).unwrap_or_default();
    assert!(!after.contains("wait for approval"), "{after}");

    // Implementing directly: nothing waits.
    repo.cli(&[
        "ticket",
        "--ticket",
        ISSUE,
        "--accept",
        "direct",
        "--session",
        "S1",
    ])
    .unwrap();
    let call = json!({"tool_name": "Bash", "tool_input": {"command": "./write.sh"}});
    hook("claude", "before-tool", &repo, call.clone());
    repo.write("engine/a.rs", "fn f() {}\n");
    hook("claude", "after-tool", &repo, call);
    let direct = held_stop("claude", &repo).unwrap_or_default();
    assert!(!direct.contains("wait for approval"), "{direct}");
}

#[test]
fn a_plan_approval_names_whether_the_user_gave_it_or_the_agent_reported_it() {
    let repo = Repo::new(
        "ticket-approval-source",
        &[
            (".craft/project.json", PROJECT),
            ("engine/a.rs", "fn a() {}\n"),
        ],
    );
    let ticket = |extra: &[&str]| {
        let mut args = vec!["ticket", "--ticket", ISSUE, "--session", "S1"];
        args.extend(extra);
        repo.cli(&args)
    };
    let approval = || {
        repo.cli(&["plan", "--plan", "issue-145", "--session", "S1", "--json"])
            .unwrap()["approval"]
            .clone()
    };
    let approve =
        "craft ticket --ticket https://github.com/acme/shop/issues/145 --approve --session S1";
    let edit = json!({"file_path": "engine/a.rs", "old_string": "a", "new_string": "b"});
    ticket(&["--accept", "plan", "--host", "claude"]).unwrap();
    let tasks = repo.input(
        "tasks.json",
        &json!({"tasks": [{"id": "a", "goal": "Change a"}]}),
    );
    repo.cli(&[
        "plan-create",
        "--plan",
        "issue-145",
        "--goal",
        "Ship",
        "--data",
        &tasks,
    ])
    .unwrap();

    // No hook of the session was seen: nothing shows the user ran it.
    let unseen = ticket(&["--approve"]).unwrap();
    assert_eq!(unseen["approved"]["source"], "agent", "{unseen}");

    // The session's hooks run and saw the agent's shell command record it.
    assert!(!before("claude", &repo, "Bash", json!({"command": approve})).starts_with("deny "));
    let reported = ticket(&["--approve"]).unwrap();
    assert_eq!(reported["approved"]["source"], "agent", "{reported}");
    assert_eq!(
        approval(),
        json!({"revision": 1, "source": "agent", "current": true})
    );

    // A session start lists the plan with who approved it.
    let started = context(&hook(
        "claude",
        "session-start",
        &repo,
        json!({"source": "startup"}),
    ));
    assert!(started.contains(r#""source":"agent""#), "{started}");

    // A changed plan is held with the agent's report named, never as the user's approval.
    let added = repo.input(
        "added.json",
        &json!({"tasks": [{"id": "b", "goal": "Test a"}]}),
    );
    repo.cli(&[
        "plan-update",
        "--plan",
        "issue-145",
        "--expected-revision",
        "1",
        "--data",
        &added,
    ])
    .unwrap();
    let held = before("claude", &repo, "Edit", edit.clone());
    assert!(
        held.contains("changed since the agent reported the user's approval"),
        "{held}"
    );
    assert!(!held.contains("the user approved"), "{held}");
    assert_eq!(approval()["current"], false);

    // Hooks run and the agent ran no approval: the user ran it themselves.
    let own = ticket(&["--approve"]).unwrap();
    assert_eq!(own["approved"]["source"], "user", "{own}");
    assert_eq!(approval()["source"], "user");

    // An approval an earlier build saved has no source and reads as unknown.
    let file = craft_platform::state::file(&repo.root, "ticket.json", false, Some("S1")).unwrap();
    let mut record: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    record["approved"].as_object_mut().unwrap().remove("source");
    std::fs::write(&file, record.to_string()).unwrap();
    assert_eq!(approval()["source"], "unknown");
    let more = repo.input(
        "more.json",
        &json!({"tasks": [{"id": "c", "goal": "Document a"}]}),
    );
    repo.cli(&[
        "plan-update",
        "--plan",
        "issue-145",
        "--expected-revision",
        "2",
        "--data",
        &more,
    ])
    .unwrap();
    let legacy = before("claude", &repo, "Edit", edit);
    assert!(
        legacy.contains("changed since its approval, whose source is unknown"),
        "{legacy}"
    );
}

/// The user's answer to the host's question tool, as Claude Code reports it after the tool ran.
fn answered(host: &str, repo: &Repo, question: &str, answer: &str) {
    let asked = json!([{"question": question, "header": "Plan", "multiSelect": false,
        "options": [{"label": "Approve", "description": "Implement it"},
                    {"label": "Change the plan", "description": "Revise it first"}]}]);
    hook(
        host,
        "after-tool",
        repo,
        json!({"hook_event_name": "PostToolUse", "tool_name": "AskUserQuestion",
            "tool_input": {"questions": asked},
            "tool_response": {"questions": asked, "answers": {question: answer}, "annotations": {}}}),
    );
}

#[test]
fn the_users_answer_to_the_hosts_question_approves_the_plan_revision_it_showed() {
    let repo = Repo::new(
        "ticket-host-approval",
        &[
            (".craft/project.json", PROJECT),
            ("engine/a.rs", "fn a() {}\n"),
        ],
    );
    let ticket = |extra: &[&str]| {
        let mut args = vec!["ticket", "--ticket", ISSUE, "--session", "S1"];
        args.extend(extra);
        repo.cli(&args)
    };
    let approval = || {
        repo.cli(&["plan", "--plan", "issue-145", "--session", "S1", "--json"])
            .unwrap()["approval"]
            .clone()
    };
    let edit = json!({"file_path": "engine/a.rs", "old_string": "a", "new_string": "b"});
    // The session's hook sees the agent record the user's choice: the host's question is the
    // one approval path, and no approval command is asked for.
    let accept = format!("craft ticket --ticket {ISSUE} --accept plan --session S1 --host claude");
    assert!(!before("claude", &repo, "Bash", json!({"command": accept})).starts_with("deny "));
    let accepted = ticket(&["--accept", "plan", "--host", "claude"]).unwrap();
    let next = accepted["next"].as_str().unwrap();
    assert!(
        next.contains(
            "ask with AskUserQuestion the question \"Approve plan issue-145 revision <revision>? [issue-145@<revision>]\""
        ),
        "{next}"
    );
    assert!(next.contains("run no approval command"), "{next}");
    assert!(!next.contains("--approve"), "{next}");
    assert!(next.contains("craft task-start"), "{next}");

    let tasks = repo.input(
        "tasks.json",
        &json!({"tasks": [{"id": "a", "goal": "Change a"}]}),
    );
    repo.cli(&[
        "plan-create",
        "--plan",
        "issue-145",
        "--goal",
        "Ship",
        "--data",
        &tasks,
    ])
    .unwrap();
    let held = before("claude", &repo, "Edit", edit.clone());
    assert!(held.starts_with("deny "), "{held}");
    assert!(
        held.contains("Approve plan issue-145 revision 1?"),
        "{held}"
    );
    assert!(!held.contains("--approve"), "{held}");

    // Another answer, another revision or another plan approves nothing.
    let question = "Approve plan issue-145 revision 1?";
    answered("claude", &repo, question, "Change the plan");
    answered(
        "claude",
        &repo,
        "Approve plan issue-145 revision 2?",
        "Approve",
    );
    answered(
        "claude",
        &repo,
        "Approve plan issue-146 revision 1?",
        "Approve",
    );
    assert!(before("claude", &repo, "Edit", edit.clone()).starts_with("deny "));
    assert_eq!(approval(), Value::Null);

    // The approving answer to the revision shown is recorded as the host observed it.
    answered("claude", &repo, question, "Approve");
    assert!(!before("claude", &repo, "Edit", edit.clone()).starts_with("deny "));
    assert_eq!(
        approval(),
        json!({"revision": 1, "source": "host-observed", "current": true})
    );
    // An agent's approval command afterwards does not replace the user's own answer.
    let approve = format!("craft ticket --ticket {ISSUE} --approve --session S1");
    assert!(!before("claude", &repo, "Bash", json!({"command": approve})).starts_with("deny "));
    let again = ticket(&["--approve"]).unwrap();
    assert_eq!(again["approved"]["source"], "host-observed", "{again}");

    // A plan changed after the answer waits for a new one, named as the user's.
    let added = repo.input(
        "added.json",
        &json!({"tasks": [{"id": "b", "goal": "Test a"}]}),
    );
    repo.cli(&[
        "plan-update",
        "--plan",
        "issue-145",
        "--expected-revision",
        "1",
        "--data",
        &added,
    ])
    .unwrap();
    let changed = before("claude", &repo, "Edit", edit.clone());
    assert!(
        changed.contains("changed since the user approved it in the host's question"),
        "{changed}"
    );
    assert!(
        changed.contains("Approve plan issue-145 revision 2?"),
        "{changed}"
    );
    // The earlier revision's answer, given late, does not approve the changed plan.
    answered("claude", &repo, question, "Approve");
    assert!(before("claude", &repo, "Edit", edit.clone()).starts_with("deny "));
    // The agent's earlier command was consumed: the user's own run is the user's approval.
    let own = ticket(&["--approve"]).unwrap();
    assert_eq!(own["approved"]["source"], "user", "{own}");
    assert!(!before("claude", &repo, "Edit", edit.clone()).starts_with("deny "));
    // A host-observed answer to a later revision is recorded as the host saw it.
    let more = repo.input(
        "more.json",
        &json!({"tasks": [{"id": "c", "goal": "Document a"}]}),
    );
    repo.cli(&[
        "plan-update",
        "--plan",
        "issue-145",
        "--expected-revision",
        "2",
        "--data",
        &more,
    ])
    .unwrap();
    answered(
        "claude",
        &repo,
        "Approve plan issue-145 revision 3?",
        "Approve (Recommended)",
    );
    assert!(!before("claude", &repo, "Edit", edit).starts_with("deny "));
    assert_eq!(approval()["source"], "host-observed");
}

#[test]
fn a_host_whose_question_craft_cannot_observe_keeps_the_approval_command() {
    let repo = Repo::new(
        "ticket-command-approval",
        &[
            (".craft/project.json", PROJECT),
            ("engine/a.rs", "fn a() {}\n"),
        ],
    );
    let accept = format!("craft ticket --ticket {ISSUE} --accept plan --session S1 --host codex");
    before("codex", &repo, "Bash", json!({"command": accept}));
    let accepted = repo
        .cli(&[
            "ticket",
            "--ticket",
            ISSUE,
            "--session",
            "S1",
            "--accept",
            "plan",
            "--host",
            "codex",
        ])
        .unwrap();
    let next = accepted["next"].as_str().unwrap();
    assert!(
        next.contains(&format!(
            "craft ticket --ticket {ISSUE} --approve --session S1"
        )),
        "{next}"
    );
    assert!(!next.contains("Approve plan issue-145"), "{next}");
    let tasks = repo.input(
        "tasks.json",
        &json!({"tasks": [{"id": "a", "goal": "Change a"}]}),
    );
    repo.cli(&[
        "plan-create",
        "--plan",
        "issue-145",
        "--goal",
        "Ship",
        "--data",
        &tasks,
    ])
    .unwrap();
    // A question tool's answer on a host whose table keeps the command path records nothing.
    answered(
        "codex",
        &repo,
        "Approve plan issue-145 revision 1?",
        "Approve",
    );
    let edit = json!({"file_path": "engine/a.rs", "old_string": "a", "new_string": "b"});
    let held = before("codex", &repo, "Edit", edit);
    assert!(held.starts_with("deny "), "{held}");
    assert!(held.contains("--approve --session S1"), "{held}");
}

#[test]
fn a_ticket_only_a_relayed_report_names_starts_no_intake() {
    let repo = Repo::new("ticket-relayed", &[(".craft/project.json", PROJECT)]);
    hook(
        "claude",
        "session-start",
        &repo,
        json!({"source": "startup"}),
    );
    let hand_back = format!(
        "Another Claude session sent a message:\n<agent-message from=\"a1\">\n[Subagent hand-back] Start on #218; the fix is in {ISSUE}.\n</agent-message>"
    );
    let said = prompted(&repo, &hand_back);
    assert!(!said.contains("ticket intake"), "{said}");
    let said = prompted(
        &repo,
        &format!("<system-reminder>\nwork on #202\n</system-reminder id=\"r1\">\n{hand_back}"),
    );
    assert!(!said.contains("ticket intake"), "{said}");
    // The user's own words around the report still name the ticket.
    let said = prompted(&repo, &format!("{hand_back}\nok, go ahead with #221"));
    assert!(
        said.contains("craft ticket --ticket #221 --criteria"),
        "{said}"
    );
}

#[test]
fn work_a_prompt_names_by_number_reaches_the_ticket_step() {
    let repo = Repo::new("ticket-number", &[(".craft/project.json", PROJECT)]);
    hook(
        "claude",
        "session-start",
        &repo,
        json!({"source": "startup"}),
    );
    // Answering numbered findings names no ticket.
    let said = prompted(&repo, "yes, fix 2 and document 1");
    assert!(!said.contains("ticket intake"), "{said}");
    let said = prompted(&repo, "yes, go ahead with 176");
    assert!(
        said.contains("craft ticket --ticket 176 --criteria"),
        "{said}"
    );
    // The ticket's intake was the session's choice: its first edit is not offered another.
    let edit = before(
        "claude",
        &repo,
        "Edit",
        json!({"file_path": format!("{}/engine/a.rs", repo.path())}),
    );
    assert!(!edit.contains("work intake"), "{edit}");
}

#[test]
fn work_no_ticket_names_is_offered_the_delivery_choice_once_per_session() {
    let repo = Repo::new("ticket-work", &[(".craft/project.json", PROJECT)]);
    hook(
        "claude",
        "session-start",
        &repo,
        json!({"source": "startup"}),
    );
    let said = prompted(&repo, "fix the parser");
    assert!(said.contains("Craft work intake"), "{said}");
    assert!(
        said.contains("craft ticket --work <name> --criteria"),
        "{said}"
    );
    assert!(said.contains("--host claude --session S1"), "{said}");
    assert!(!said.contains("ticket intake"), "{said}");
    assert!(!prompted(&repo, "fix the lexer too").contains("work intake"));

    // Work the agent picked itself: no prompt asked for a change, so its first edit is offered.
    let picked = Repo::new("ticket-work-edit", &[(".craft/project.json", PROJECT)]);
    hook(
        "claude",
        "session-start",
        &picked,
        json!({"source": "startup"}),
    );
    assert!(!prompted(&picked, "what is next on the board?").contains("work intake"));
    let file = json!({"file_path": format!("{}/engine/a.rs", picked.path())});
    let first = before("claude", &picked, "Edit", file.clone());
    assert!(first.contains("Craft work intake"), "{first}");
    assert!(!before("claude", &picked, "Edit", file).contains("work intake"));

    // A session already bound to a task is in the chain: nothing is offered.
    let bound = Repo::new("ticket-work-bound", &[(".craft/project.json", PROJECT)]);
    hook(
        "claude",
        "session-start",
        &bound,
        json!({"source": "startup"}),
    );
    bound
        .cli(&[
            "task-start",
            "--session",
            "S1",
            "--task",
            "t1",
            "--goal",
            "Fix the parser",
        ])
        .unwrap();
    assert!(!prompted(&bound, "fix the parser").contains("work intake"));

    // Turned off with ticket offers.
    let off = Repo::new(
        "ticket-work-off",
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
    assert!(!prompted(&off, "fix the parser").contains("work intake"));
}

#[test]
fn work_with_no_ticket_is_decided_and_planned_by_its_name() {
    let repo = Repo::new("ticket-work-plan", &[(".craft/project.json", PROJECT)]);
    let plan = repo
        .cli(&[
            "ticket",
            "--work",
            "parser-quotes",
            "--criteria",
            "clear",
            "--path",
            "engine/a.rs",
            "--path",
            "application/b.rs",
            "--host",
            "claude",
            "--session",
            "S1",
        ])
        .unwrap();
    assert_eq!(plan["mode"], "plan", "{plan}");
    let next = plan["next"].as_str().unwrap();
    assert!(
        next.contains("craft ticket --work parser-quotes --accept plan --session S1"),
        "{next}"
    );
    let accepted = repo
        .cli(&[
            "ticket",
            "--work",
            "parser-quotes",
            "--accept",
            "plan",
            "--session",
            "S1",
        ])
        .unwrap();
    let next = accepted["next"].as_str().unwrap();
    assert!(
        next.contains("craft plan-create --plan work-parser-quotes --goal"),
        "{next}"
    );
    assert!(!next.contains("--reference"), "{next}");
    assert!(
        next.contains("craft ticket --work parser-quotes --approve --session S1"),
        "{next}"
    );

    let both = repo
        .cli(&[
            "ticket",
            "--ticket",
            ISSUE,
            "--work",
            "x",
            "--criteria",
            "clear",
        ])
        .unwrap_err();
    assert!(both.contains("not both"), "{both}");
    let refused = repo
        .cli(&["ticket", "--work", "two words; rm", "--criteria", "clear"])
        .unwrap_err();
    assert!(refused.contains("short name"), "{refused}");
}

#[test]
fn tests_of_a_change_are_not_a_module_of_their_own() {
    // No declared modules: top-level folders count, but a fix and its test stay one module.
    let repo = Repo::new("ticket-test-folders", &[("package.json", "{}")]);
    let decide = |paths: &[&str]| {
        let mut args = vec!["ticket", "--work", "slug-fix", "--criteria", "clear"];
        for path in paths {
            args.extend(["--path", path]);
        }
        repo.cli(&args).unwrap()
    };
    let fix = decide(&["src/slugify.js", "test/slugify.test.js"]);
    assert_eq!(fix["mode"], "direct", "{fix}");
    let tests_only = decide(&["test/slugify.test.js", "spec/other.spec.js"]);
    assert_eq!(tests_only["mode"], "plan", "{tests_only}");
    // The specification and the test it names, before the source file is known.
    let specified = decide(&["specs/slug/spec.md", "test/slugify.test.js"]);
    assert_eq!(specified["mode"], "direct", "{specified}");
    let documents_only = decide(&["handbook/slug.md", "docs/guide.md"]);
    assert_eq!(documents_only["mode"], "plan", "{documents_only}");
    let two = decide(&["src/slugify.js", "lib/route.js", "test/slugify.test.js"]);
    assert_eq!(two["mode"], "plan", "{two}");
    assert!(
        two["line"].as_str().unwrap().contains("(2 modules)"),
        "{two}"
    );
}

#[test]
fn a_request_about_a_ticket_that_changes_no_code_reads_it_without_a_delivery_choice() {
    let project = r#"{"formatVersion":1,"modules":[{"name":"engine","path":"engine"}],
      "services":{"tasks":{"setup":"github","repository":"acme/shop"}}}"#;
    for prompt in [
        "Write user stories with acceptance criteria for issue #134",
        "Audit the specification in issue #134 for gaps and conflicting rules",
        "Prepare an exploratory testing charter for issue #134",
        "What acceptance criteria of #134 have no evidence yet?",
        "Review the proposal in issue #134",
    ] {
        let repo = Repo::new("ticket-read", &[(".craft/project.json", project)]);
        hook(
            "claude",
            "session-start",
            &repo,
            json!({"source": "startup"}),
        );
        let said = prompted(&repo, prompt);
        assert!(
            said.contains("about the ticket #134 and changes no code"),
            "{prompt}: {said}"
        );
        assert!(
            said.contains("Read the ticket with `gh issue view 134"),
            "{prompt}: {said}"
        );
        assert!(!said.contains("--criteria"), "{prompt}: {said}");
        assert!(!said.contains("--issue-data"), "{prompt}: {said}");

        // Nothing was decided: a later request to change it gets the delivery choice, from
        // the tracker's read.
        let change = prompted(&repo, "now implement issue #134");
        assert!(
            change.contains("craft ticket --ticket #134 --issue-data <file> --questions"),
            "{prompt}: {change}"
        );
    }

    // A request to change it, or to start on it, keeps the delivery choice.
    let repo = Repo::new("ticket-read-change", &[(".craft/project.json", PROJECT)]);
    hook(
        "claude",
        "session-start",
        &repo,
        json!({"source": "startup"}),
    );
    assert!(prompted(&repo, "start on #134").contains("craft ticket --ticket #134 --criteria"));
}

#[test]
fn the_document_a_request_that_changes_no_code_writes_is_offered_no_delivery_choice() {
    let file = |repo: &Repo, path: &str| json!({"file_path": format!("{}/{path}", repo.path())});
    for (prompt, path) in [
        (
            "Draft user stories for the service setups",
            "docs/stories/setups.md",
        ),
        (
            "Draft an ADR for named service setups",
            "docs/adr/0003-setups.md",
        ),
        (
            "Prepare an exploratory testing charter for the service setups",
            "docs/qa/charter.md",
        ),
    ] {
        let repo = Repo::new("work-doc", &[(".craft/project.json", PROJECT)]);
        hook(
            "claude",
            "session-start",
            &repo,
            json!({"source": "startup"}),
        );
        prompted(&repo, prompt);
        let wrote = before("claude", &repo, "Write", file(&repo, path));
        assert!(!wrote.contains("work intake"), "{prompt}: {wrote}");
        // The offer stays for a change the session asks for later.
        assert!(
            prompted(&repo, "fix the parser").contains("Craft work intake"),
            "{prompt}"
        );
    }

    // A file Git ignores or excludes is not repository work; a tracked file still is.
    let repo = Repo::new(
        "work-ignored",
        &[(".craft/project.json", PROJECT), (".gitignore", "notes/\n")],
    );
    repo.write(".git/info/exclude", "private/\n");
    hook(
        "claude",
        "session-start",
        &repo,
        json!({"source": "startup"}),
    );
    for path in ["notes/todo.md", "private/findings.md"] {
        let wrote = before("claude", &repo, "Write", file(&repo, path));
        assert!(!wrote.contains("work intake"), "{path}: {wrote}");
    }
    let edit = before("claude", &repo, "Edit", file(&repo, "engine/a.rs"));
    assert!(edit.contains("Craft work intake"), "{edit}");
}

/// `craft <args>` for the delivery package, run from the package at `bundle` as its launcher
/// starts it, with `input` on stdin: no host puts that package's `craft` on PATH.
fn launched_run(bundle: &std::path::Path, repo: &Repo, args: &[&str], input: &str) -> String {
    use std::io::Write;
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_craft"))
        .args(args)
        .current_dir(repo.path())
        .env("CRAFT_PACKAGE_ROOT", bundle)
        .env("CRAFT_EVIDENCE_WARM", "0")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// `craft hook <host> <lifecycle>` for the delivery package as its launcher starts it: the
/// context the model receives.
fn launched(
    bundle: &std::path::Path,
    host: &str,
    lifecycle: &str,
    repo: &Repo,
    payload: Value,
) -> String {
    let args = [
        "hook",
        host,
        lifecycle,
        "--package",
        "craft-delivery",
        "--handler",
        "deliver",
    ];
    let stdout = launched_run(bundle, repo, &args, &payload.to_string());
    if stdout.is_empty() {
        return String::new();
    }
    let output: Value = serde_json::from_str(&stdout).unwrap();
    match host {
        "antigravity" => output["injectSteps"][0]["systemMessage"]["systemMessage"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
        _ => context(&output),
    }
}

/// A package at `home/plugins/craft delivery` in `repo` and how the model is told to run its
/// launcher: one shell word, though the path holds a space.
fn package(repo: &Repo) -> (std::path::PathBuf, String) {
    let bundle = std::path::Path::new(repo.path()).join("home/plugins/craft delivery");
    std::fs::create_dir_all(bundle.join("support")).unwrap();
    std::fs::write(bundle.join("support/craft"), "#!/bin/sh\n").unwrap();
    std::fs::write(bundle.join("support/craft.cmd"), "@echo off\r\n").unwrap();
    let launcher = std::fs::canonicalize(bundle.join("support/craft")).unwrap();
    let launcher = launcher.to_str().unwrap();
    // Windows names the cmd launcher, which every shell there runs, by its plain path.
    let launcher = match launcher.strip_prefix(r"\\?\") {
        Some(plain) => format!("\"{plain}.cmd\""),
        None => format!("'{launcher}'"),
    };
    (bundle, launcher)
}

#[test]
fn small_work_gets_its_edit_guidance_before_the_first_edit_and_the_edit_does_not_repeat_it() {
    let repo = Repo::new("ticket-guidance", &[("src/a.mjs", "export const a = 1;\n")]);
    let base = std::path::PathBuf::from(repo.path()).with_extension("installed");
    let _ = std::fs::remove_dir_all(&base);
    let languages =
        "packages/craft-engineering/skills/craft-engineering-foundations/references/languages";
    std::fs::create_dir_all(base.join(languages)).unwrap();
    std::fs::create_dir_all(base.join("packages/craft-delivery")).unwrap();
    for name in ["craft-engineering", "craft-delivery"] {
        let native = base.join(format!("packages/{name}/support/native-bin"));
        std::fs::create_dir_all(&native).unwrap();
        std::fs::write(native.join("runtime.json"), "{}").unwrap();
        std::fs::write(
            base.join(format!("packages/{name}/source-capability.json")),
            format!(r#"{{"name": "{name}"}}"#),
        )
        .unwrap();
    }
    std::fs::write(base.join(languages).join("javascript.md"), "# Guidance\n").unwrap();
    let bundle = std::fs::canonicalize(base.join("packages/craft-delivery")).unwrap();
    let event = |lifecycle: &str, extra: Value| {
        let mut payload = json!({"session_id": "S1", "cwd": repo.path()});
        for (key, value) in extra.as_object().unwrap() {
            payload[key] = value.clone();
        }
        launched(&bundle, "codex", lifecycle, &repo, payload)
    };
    let edit = |file: &str| {
        event(
            "before-tool",
            json!({"tool_name": "apply_patch", "tool_input": {
                "command": format!("*** Begin Patch\n*** Update File: {file}\n@@\n-a\n+b\n*** End Patch")}}),
        )
    };
    let answer = |paths: &[&str], json: bool| -> String {
        let mut args = vec![
            "ticket",
            "--work",
            "a-fix",
            "--criteria",
            "clear",
            "--questions",
            "0",
            "--host",
            "codex",
            "--session",
            "S1",
        ];
        for path in paths {
            args.extend(["--path", path]);
        }
        if json {
            args.push("--json");
        }
        launched_run(&bundle, &repo, &args, "")
    };
    let decide = |paths: &[&str]| -> Value { serde_json::from_str(&answer(paths, true)).unwrap() };
    event("session-start", json!({"source": "startup"}));

    let none = decide(&[]);
    assert!(none.get("read").is_none(), "no file, no guidance: {none}");

    let direct = decide(&["src/a.mjs"]);
    assert_eq!(direct["mode"], "direct", "{direct}");
    let given = &direct["guidance"][0];
    let path = given["path"].as_str().expect("the guidance file");
    assert!(std::path::Path::new(path).is_file(), "{path}");
    assert!(path.ends_with("javascript.md"), "{path}");
    assert_eq!(given["text"], "# Guidance\n");
    assert!(
        direct.get("read").is_none(),
        "nothing left to read: {direct}"
    );
    let next = direct["next"].as_str().unwrap();
    assert!(next.contains("comes with this answer"), "{next}");
    assert!(!next.contains("Before the first edit, read"), "{next}");

    let again = decide(&["src/a.mjs"]);
    assert!(again.get("guidance").is_none(), "given once: {again}");
    assert!(again.get("read").is_none(), "given once: {again}");

    let hint = edit("src/a.mjs");
    assert!(!hint.contains("javascript.md"), "named once: {hint}");

    // The compaction took the answer out of the context, so the next edit names it again.
    event("before-compact", json!({"trigger": "auto"}));
    event("after-compact", json!({"source": "compact"}));
    let hint = edit("src/b.mjs");
    assert!(hint.contains("javascript.md"), "{hint}");

    // The text answer carries the guidance after the next step.
    event("before-compact", json!({"trigger": "auto"}));
    event("after-compact", json!({"source": "compact"}));
    let text = answer(&["src/a.mjs"], false);
    assert!(text.ends_with("javascript.md:\n# Guidance\n"), "{text}");

    // Guidance too long for the answer is named, to be read with the files.
    std::fs::write(base.join(languages).join("javascript.md"), "x".repeat(4097)).unwrap();
    event("before-compact", json!({"trigger": "auto"}));
    event("after-compact", json!({"source": "compact"}));
    let long = decide(&["src/a.mjs"]);
    assert!(long.get("guidance").is_none(), "{long}");
    let read = long["read"][0].as_str().expect("a file to read");
    assert!(read.ends_with("javascript.md"), "{read}");
    let next = long["next"].as_str().unwrap();
    assert!(next.contains("Before the first edit, read"), "{next}");
}

#[test]
fn commands_the_model_runs_name_the_packages_own_launcher() {
    let repo = Repo::new("ticket-launcher", &[(".craft/project.json", PROJECT)]);
    let (bundle, launcher) = package(&repo);
    let started = launched(
        &bundle,
        "claude",
        "session-start",
        &repo,
        json!({"session_id": "S1", "cwd": repo.path(), "source": "startup"}),
    );
    assert!(started.contains(&format!("as `{launcher}`")), "{started}");
    let said = launched(
        &bundle,
        "claude",
        "before-prompt",
        &repo,
        json!({"session_id": "S1", "cwd": repo.path(), "prompt": format!("let's implement {ISSUE}"), "hook_event_name": "UserPromptSubmit"}),
    );
    assert!(
        said.contains(&format!("`{launcher} ticket --ticket {ISSUE} --criteria")),
        "{said}"
    );

    // The plan step the model reads long after the session line: every command it names
    // runs the launcher, not a `craft` no host puts on PATH.
    let accepted = launched_run(
        &bundle,
        &repo,
        &[
            "ticket",
            "--ticket",
            ISSUE,
            "--accept",
            "plan",
            "--session",
            "S1",
            "--host",
            "claude",
            "--json",
        ],
        "",
    );
    let accepted: Value = serde_json::from_str(&accepted).unwrap();
    let next = accepted["next"].as_str().unwrap();
    assert!(
        next.contains(&format!("`{launcher} plan-create --plan")),
        "{next}"
    );
    assert!(
        next.contains(&format!("`{launcher} ticket --ticket")),
        "{next}"
    );
    assert!(!next.contains("`craft "), "{next}");

    // The tasks the hint shows are taken as written; one acceptance text alone is refused as
    // not a list.
    let plan = next
        .split("plan-create --plan ")
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .unwrap();
    let example = next
        .split("tasks as ")
        .nth(1)
        .and_then(|rest| rest.split(": `dependsOn`").next())
        .unwrap();
    let mut tasks: Value = serde_json::from_str(example).unwrap();
    let data = std::path::Path::new(repo.path()).join("tasks.json");
    let create = ["plan-create", "--plan", plan, "--goal", "Pricing", "--data"];
    let data_arg = data.to_str().unwrap();
    let single = tasks["tasks"][0]["acceptance"][0].take();
    tasks["tasks"][0]["acceptance"] = single;
    std::fs::write(&data, tasks.to_string()).unwrap();
    let refused = launched_fail(&bundle, &repo, &[&create[..], &[data_arg]].concat());
    assert!(refused.contains("must be a list"), "{refused}");
    std::fs::write(&data, example).unwrap();
    launched_run(
        &bundle,
        &repo,
        &[&create[..], &[data_arg, "--json"]].concat(),
        "",
    );

    // Open questions: the decision is taken again with the same command, by the launcher.
    let asked = launched_run(
        &bundle,
        &repo,
        &[
            "ticket",
            "--work",
            "pricing",
            "--criteria",
            "unclear",
            "--questions",
            "2",
            "--json",
        ],
        "",
    );
    let asked: Value = serde_json::from_str(&asked).unwrap();
    let next = asked["next"].as_str().unwrap();
    assert!(next.contains(&format!("`{launcher} ticket`")), "{next}");
    assert!(!next.contains("`craft"), "{next}");

    // A refusal names the command that clears it by the launcher too.
    let refused = launched_fail(
        &bundle,
        &repo,
        &[
            "ticket",
            "--work",
            "pricing",
            "--approve",
            "--session",
            "S9",
        ],
    );
    assert!(
        refused.contains(&format!("`{launcher} ticket")),
        "{refused}"
    );
    assert!(!refused.contains("`craft "), "{refused}");
}

/// The stderr of a `craft <args>` the launcher starts that fails as invalid input.
fn launched_fail(bundle: &std::path::Path, repo: &Repo, args: &[&str]) -> String {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_craft"))
        .args(args)
        .current_dir(repo.path())
        .env("CRAFT_PACKAGE_ROOT", bundle)
        .env("CRAFT_EVIDENCE_WARM", "0")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// Antigravity starts the session and each model call with an injected message: the launcher
/// is named there, and so in every command an intake names.
#[test]
fn antigravity_sessions_name_the_packages_own_launcher() {
    let repo = Repo::new("ticket-launcher-agy", &[(".craft/project.json", PROJECT)]);
    let (bundle, launcher) = package(&repo);
    let payload = |event: &str, prompt: &str| {
        json!({"conversationId": "S1", "cwd": repo.path(), "hookEventName": event,
            "lastUserInput": prompt, "invocationNum": 0})
    };
    let started = launched(
        &bundle,
        "antigravity",
        "session-start",
        &repo,
        payload("SessionStart", "hello"),
    );
    assert!(started.contains(&format!("as `{launcher}`")), "{started}");
    let said = launched(
        &bundle,
        "antigravity",
        "before-prompt",
        &repo,
        payload("PreInvocation", &format!("let's implement {ISSUE}")),
    );
    assert!(
        said.contains(&format!("`{launcher} ticket --ticket {ISSUE} --criteria")),
        "{said}"
    );
    assert!(!said.contains("`craft "), "{said}");
}

/// `craft <args>` as a process the host started with `env`, the way a job declares that no one
/// can answer: only the environment a session starts with says so.
fn job(repo: &Repo, env: &[(&str, &str)], args: &[&str]) -> Result<Value, String> {
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_craft"));
    command
        .arg(args[0])
        .args(["--root", repo.path(), "--json"])
        .args(&args[1..])
        .env_remove("CRAFT_UNATTENDED")
        .env_remove("CLAUDE_CODE_SESSION_ATTENDED")
        .env("CRAFT_EVIDENCE_WARM", "0");
    for (name, value) in env {
        command.env(name, value);
    }
    let output = command.output().unwrap();
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned());
    }
    Ok(serde_json::from_slice(&output.stdout).unwrap())
}

const UNATTENDED: &[(&str, &str)] = &[("CRAFT_UNATTENDED", "1")];

/// The host starts `session` on `host` with `env`: its session-start hook records what the
/// environment declares about who can answer.
fn started(repo: &Repo, session: &str, host: &str, env: &[(&str, &str)]) {
    let payload = json!({"session_id": session, "cwd": repo.path(),
        "hook_event_name": "SessionStart", "source": "startup"});
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_craft"));
    command
        .args([
            "hook",
            host,
            "session-start",
            "--package",
            "craft-delivery",
            "--handler",
            "deliver",
        ])
        .current_dir(repo.path())
        .env_remove("CRAFT_UNATTENDED")
        .env_remove("CLAUDE_CODE_SESSION_ATTENDED")
        .env("CRAFT_EVIDENCE_WARM", "0")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null());
    for (name, value) in env {
        command.env(name, value);
    }
    let mut child = command.spawn().unwrap();
    std::io::Write::write_all(
        &mut child.stdin.take().unwrap(),
        payload.to_string().as_bytes(),
    )
    .unwrap();
    assert!(child.wait().unwrap().success());
}

#[test]
fn where_no_one_can_answer_a_planned_ticket_is_carried_out_or_stopped_never_asked() {
    let repo = Repo::new(
        "ticket-unattended",
        &[
            (".craft/project.json", PROJECT),
            ("engine/a.rs", "fn a() {}\n"),
        ],
    );
    hook(
        "claude",
        "session-start",
        &repo,
        json!({"source": "startup"}),
    );
    let ticket = |extra: &[&str]| {
        let mut args = vec!["ticket", "--ticket", ISSUE, "--session", "S1"];
        args.extend(extra);
        repo.cli(&args)
    };
    let two_modules = [
        "--criteria",
        "clear",
        "--path",
        "engine/a.rs",
        "--path",
        "application/b.rs",
        "--host",
        "claude",
    ];
    // A session someone can answer still asks first.
    let asked = ticket(&two_modules).unwrap();
    assert!(
        asked["next"]
            .as_str()
            .unwrap()
            .starts_with("Ask the user with AskUserQuestion"),
        "{asked}"
    );
    assert_eq!(asked["attendance"]["source"], "assumed", "{asked}");
    // The agent's own command cannot declare it: only what the session's hooks recorded counts.
    let inline = job(
        &repo,
        UNATTENDED,
        &[
            &["ticket", "--ticket", ISSUE, "--session", "S1"][..],
            &two_modules,
        ]
        .concat(),
    )
    .unwrap();
    assert_eq!(inline["attendance"]["unattended"], false, "{inline}");
    // The job declares no one can answer: the plan is chosen and written, never asked.
    started(&repo, "S1", "claude", UNATTENDED);
    let planned = ticket(&two_modules).unwrap();
    assert_eq!(planned["mode"], "plan", "{planned}");
    assert_eq!(planned["attendance"]["unattended"], true, "{planned}");
    let next = planned["next"].as_str().unwrap();
    assert!(!next.contains("AskUserQuestion"), "{next}");
    assert!(
        next.contains("craft plan-create --plan issue-145"),
        "{next}"
    );
    assert!(
        next.contains(&format!(
            "craft ticket --ticket {ISSUE} --proceed --session S1"
        )),
        "{next}"
    );
    assert!(next.contains("--stop --reason"), "{next}");
    assert!(
        next.contains("Commits, pushes and publishing still need their own authorization"),
        "{next}"
    );

    // Carrying it out needs the plan, and a session someone can answer is refused.
    let unwritten = ticket(&["--proceed"]).unwrap_err();
    assert!(unwritten.contains("no plan issue-145 yet"), "{unwritten}");
    let tasks = repo.input(
        "tasks.json",
        &json!({"tasks": [{"id": "a", "goal": "Change a"}]}),
    );
    repo.cli(&[
        "plan-create",
        "--plan",
        "issue-145",
        "--goal",
        "Ship",
        "--data",
        &tasks,
    ])
    .unwrap();
    let edit = json!({"file_path": "engine/a.rs", "old_string": "a", "new_string": "b"});
    assert!(before("claude", &repo, "Edit", edit.clone()).starts_with("deny "));
    // A session someone can answer is refused, whatever the command's own environment says.
    let other = ["ticket", "--ticket", ISSUE, "--session", "S2", "--proceed"];
    let attended = repo.cli(&other).unwrap_err();
    assert!(attended.contains("someone can answer"), "{attended}");
    let inline = job(&repo, UNATTENDED, &other).unwrap_err();
    assert!(inline.contains("someone can answer"), "{inline}");
    let carried = ticket(&["--proceed", "--host", "claude"]).unwrap();
    assert_eq!(carried["proceeded"]["revision"], 1, "{carried}");
    assert_eq!(
        carried["proceeded"]["source"], "CRAFT_UNATTENDED",
        "{carried}"
    );
    assert!(
        carried["next"]
            .as_str()
            .unwrap()
            .contains("craft task-start")
    );
    // Carried out, not approved: the edit is no longer held, and no approval is recorded.
    assert!(!before("claude", &repo, "Edit", edit.clone()).starts_with("deny "));
    // The change record leaves the approval open and does not ask the agent for it.
    repo.cli(&[
        "task-start",
        "--session",
        "S1",
        "--plan",
        "issue-145",
        "--ready",
    ])
    .unwrap();
    let change = repo
        .cli(&["acceptance-view", "--view", "change", "--session", "S1"])
        .unwrap()
        .to_string();
    assert!(change.contains("approval:issue-145"), "{change}");
    assert!(change.contains("deferred"), "{change}");
    assert!(!change.contains("missing"), "{change}");
    // Taking the ticket in again keeps what was carried out.
    ticket(&two_modules).unwrap();
    assert!(!before("claude", &repo, "Edit", edit.clone()).starts_with("deny "));
    let record: Value = serde_json::from_str(
        &std::fs::read_to_string(
            craft_platform::state::file(&repo.root, "ticket.json", false, Some("S1")).unwrap(),
        )
        .unwrap(),
    )
    .unwrap();
    assert!(record.get("approved").is_none(), "{record}");
    // A changed plan is not what was carried out. Claiming its task made revision 2.
    let changes = repo.input(
        "changes.json",
        &json!({"tasks": [{"id": "b", "goal": "Change b"}]}),
    );
    repo.cli(&[
        "plan-update",
        "--plan",
        "issue-145",
        "--expected-revision",
        "2",
        "--data",
        &changes,
    ])
    .unwrap();
    assert!(before("claude", &repo, "Edit", edit).starts_with("deny "));

    // Or the work stops with the plan written, and the session keeps why.
    let missing = ticket(&["--stop"]).unwrap_err();
    assert!(missing.contains("--reason"), "{missing}");
    let stopped = ticket(&["--stop", "--reason", "the owner picks the default"]).unwrap();
    assert_eq!(stopped["stopped"]["plan"], "issue-145", "{stopped}");
    assert_eq!(stopped["stopped"]["revision"], 3, "{stopped}");
    assert!(
        stopped["next"]
            .as_str()
            .unwrap()
            .contains("the owner picks the default")
    );
    let both = ticket(&["--stop", "--proceed", "--reason", "x"]).unwrap_err();
    assert!(both.contains("one of"), "{both}");
}

#[test]
fn where_no_one_can_answer_a_small_clear_ticket_needs_no_plan() {
    let repo = Repo::new(
        "ticket-unattended-small",
        &[("api/quote.rs", "fn q() {}\n")],
    );
    let ticket = |session: &str, extra: &[&str]| {
        let mut args = vec!["ticket", "--ticket", ISSUE, "--session", session];
        args.extend([
            "--criteria",
            "clear",
            "--affects",
            "api",
            "--host",
            "claude",
        ]);
        args.extend(["--path", "api/quote.rs", "--path", "pricing/stay.rs"]);
        args.extend(extra);
        repo.cli(&args).unwrap()
    };
    let edit = json!({"file_path": "api/quote.rs", "old_string": "q", "new_string": "r"});
    // Someone who can answer is still offered the plan.
    assert_eq!(ticket("attended", &[])["mode"], "plan");

    started(&repo, "S1", "claude", UNATTENDED);
    let small = ticket("S1", &[]);
    assert_eq!(small["mode"], "direct", "{small}");
    assert!(
        small["line"]
            .as_str()
            .unwrap()
            .contains("no one to approve"),
        "{small}"
    );
    assert!(!before("claude", &repo, "Edit", edit.clone()).starts_with("deny "));
    // Work that turns out larger is planned after all.
    let grown = ["web/a.rs", "web/b.rs", "web/c.rs", "web/d.rs"];
    let grown: Vec<&str> = grown.iter().flat_map(|file| ["--path", *file]).collect();
    assert_eq!(ticket("S1", &grown)["mode"], "plan");

    // A plan written for the ticket is carried out, in any session.
    let tasks = repo.input(
        "tasks.json",
        &json!({"tasks": [{"id": "a", "goal": "Change a"}]}),
    );
    let plan = ["plan-create", "--plan", "issue-145", "--goal", "Ship"];
    repo.cli(&[&plan[..], &["--data", &tasks]].concat())
        .unwrap();
    started(&repo, "S2", "claude", UNATTENDED);
    let kept = ticket("S2", &[]);
    assert_eq!(kept["mode"], "plan", "{kept}");
}

#[test]
fn where_no_one_can_answer_open_questions_still_block_the_work() {
    let repo = Repo::new("ticket-unattended-ask", &[(".craft/project.json", PROJECT)]);
    started(&repo, "S1", "codex", UNATTENDED);
    let asked = repo
        .cli(&[
            "ticket",
            "--ticket",
            ISSUE,
            "--criteria",
            "clear",
            "--questions",
            "2",
            "--host",
            "codex",
            "--session",
            "S1",
        ])
        .unwrap();
    assert_eq!(asked["mode"], "ask", "{asked}");
    let next = asked["next"].as_str().unwrap();
    assert!(next.contains("block the work: edit no file"), "{next}");
    assert!(next.contains("--stop --reason"), "{next}");
    // Without a session no hook recorded anything for it: it keeps asking.
    let parser = |session: &'static str| {
        [
            "ticket",
            "--work",
            "parser",
            "--criteria",
            "clear",
            "--path",
            "engine/a.rs",
            "--path",
            "application/b.rs",
            "--host",
            "claude",
            "--session",
            session,
        ]
    };
    let unrecorded = job(&repo, UNATTENDED, &parser("S9")[..11]).unwrap();
    assert_eq!(
        unrecorded["attendance"]["unattended"], false,
        "{unrecorded}"
    );
    // A job's session with no `--session` on the command is told to write and carry out.
    started(&repo, "P0", "claude", UNATTENDED);
    let planned = repo.cli(&parser("P0")).unwrap();
    let next = planned["next"].as_str().unwrap();
    assert!(
        next.starts_with("No one can answer in this session (CRAFT_UNATTENDED)"),
        "{next}"
    );
    // Claude Code's print mode says so itself; another host started from it inherits the
    // variable, which says nothing of that host whatever host the command names, and the
    // job's own word wins.
    let print = [("CLAUDE_CODE_SESSION_ATTENDED", "0")];
    started(&repo, "P1", "claude", &print);
    let printed = repo.cli(&parser("P1")).unwrap();
    assert_eq!(
        printed["attendance"]["source"], "CLAUDE_CODE_SESSION_ATTENDED",
        "{printed}"
    );
    started(&repo, "P2", "codex", &print);
    let inherited = repo.cli(&parser("P2")).unwrap();
    assert_eq!(inherited["attendance"]["unattended"], false, "{inherited}");
    started(
        &repo,
        "P3",
        "claude",
        &[
            ("CLAUDE_CODE_SESSION_ATTENDED", "0"),
            ("CRAFT_UNATTENDED", "0"),
        ],
    );
    let declared = repo.cli(&parser("P3")).unwrap();
    assert_eq!(declared["attendance"]["unattended"], false, "{declared}");
    // A session resumed with nothing declared is no longer taken as unattended.
    started(&repo, "P1", "claude", &[]);
    let resumed = repo.cli(&parser("P1")).unwrap();
    assert_eq!(resumed["attendance"]["unattended"], false, "{resumed}");
    let parser = parser("P1");
    // No flag declares it: the agent's own word is not the job's.
    let flagged = repo.cli(&[parser.as_slice(), &["--unattended"]].concat());
    assert!(flagged.is_err(), "{flagged:?}");
}

#[test]
fn an_intake_repeated_with_fewer_questions_keeps_its_block_until_an_answer() {
    let repo = Repo::new("ticket-retry", &[(".craft/project.json", PROJECT)]);
    hook(
        "claude",
        "session-start",
        &repo,
        json!({"source": "startup"}),
    );
    let intake = |questions: &str, criteria: &str, extra: &[&str]| {
        let mut args = vec![
            "ticket",
            "--ticket",
            ISSUE,
            "--criteria",
            criteria,
            "--questions",
            questions,
            "--path",
            "engine/a.rs",
            "--host",
            "claude",
            "--session",
            "S1",
        ];
        args.extend(extra);
        repo.cli(&args).unwrap()
    };
    assert_eq!(intake("2", "clear", &[])["mode"], "ask");
    let retry = intake("0", "clear", &[]);
    assert_eq!(retry["mode"], "ask", "{retry}");
    assert_eq!(retry["retried"], 1, "{retry}");
    assert!(
        retry["line"]
            .as_str()
            .unwrap()
            .contains("asked again with fewer questions and nothing new"),
        "{retry}"
    );
    // Held again: the earlier block, not the retry, is what an answer must lift.
    assert_eq!(intake("1", "clear", &[])["retried"], 2);
    // No answer reaches a session no one can answer: a prompt there lifts nothing.
    started(&repo, "S1", "claude", UNATTENDED);
    prompted(&repo, "continue");
    assert_eq!(intake("0", "clear", &[])["retried"], 3);
    // The user's answer, by prompt or by the host's question tool, reassesses.
    started(&repo, "S1", "claude", &[]);
    prompted(&repo, "the window is 30 days");
    assert_eq!(intake("0", "clear", &[])["mode"], "direct");
    assert_eq!(intake("2", "clear", &[])["mode"], "ask");
    answered("claude", &repo, "Which window?", "30 days");
    assert_eq!(intake("0", "clear", &[])["mode"], "direct");
    // So do changed facts.
    assert_eq!(intake("2", "clear", &[])["mode"], "ask");
    assert_eq!(intake("0", "unclear", &[])["mode"], "plan");
}
