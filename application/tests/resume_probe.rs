//! Resume probe: a task worked to a recorded step, then its context compacted or its session
//! replaced. What the model receives must carry the goal, current decisions, finished and
//! open steps with their evidence and the next step, once, within its budget, and must say
//! when source changed so passed checks are rerun only then.
mod support;
use craft_engine::session::resume::RESUME_BYTES;
use serde_json::{Value, json};
use support::{Repo, bundle};

/// A delivery hook event as the native `host` handler receives it.
fn hook(repo: &Repo, host: &str, lifecycle: &str, session: &str, extra: Value) -> Value {
    let context_supported = !matches!(
        (host, lifecycle),
        (_, "before-compact" | "turn-end") | ("cursor", "before-prompt")
    );
    let mut facts = json!({
        "handler": "deliver", "host": host, "package": "craft-delivery", "lifecycle": lifecycle,
        "scope": "any", "inputStatus": "complete", "tool": "read", "contextSupported": context_supported,
        "cwd": repo.path(), "session": session, "file": "", "prompt": "", "pattern": null,
    });
    for (key, value) in extra.as_object().unwrap() {
        facts[key] = value.clone();
    }
    craft_application::hook::host::run(&facts).unwrap()
}

/// What `craft session` says became of the session's last resume after a compaction.
fn resume_status(repo: &Repo, session: &str) -> Value {
    let status = repo
        .cli(&[
            "session",
            "--session",
            session,
            "--bundle",
            repo.path(),
            "--json",
        ])
        .unwrap();
    status["resume"].clone()
}

fn resumed(decision: &Value) -> Option<&Value> {
    (decision["context"]["kind"] == "resume").then(|| &decision["context"]["data"])
}

/// A task with two decisions (one superseded), a passed and a failed step.
fn worked(repo: &Repo, session: &str) {
    let ok = |args: &[&str]| repo.cli(args).unwrap();
    ok(&[
        "task-start",
        "--session",
        session,
        "--task",
        "fix-value",
        "--goal",
        "Correct the value",
        "--file",
        "value.mjs",
    ]);
    repo.write("value.mjs", "export const value = 2;\n");
    ok(&[
        "task-decide",
        "--session",
        session,
        "--decision",
        "Rename to amount",
        "--by",
        "agent",
    ]);
    ok(&[
        "task-decide",
        "--session",
        session,
        "--decision",
        "Keep the exported name",
        "--why",
        "Two callers import it",
        "--rejected",
        "Rename to amount",
        "--by",
        "user",
        "--supersedes",
        "d1",
    ]);
    ok(&[
        "task-decide",
        "--session",
        session,
        "--decision",
        "Treat 0 as valid",
        "--by",
        "agent",
    ]);
    let bundle = bundle();
    ok(&[
        "task-step",
        "--session",
        session,
        "--bundle",
        &bundle,
        "--stage",
        "implement",
        "--target",
        "acceptance:value",
        "--approach",
        "bounded-fix",
        "--evidence",
        "checks/value-1",
        "--outcome",
        "passed",
        "--result",
        "Value corrected",
        "--next",
        "Verify acceptance",
    ]);
    ok(&[
        "task-step",
        "--session",
        session,
        "--bundle",
        &bundle,
        "--stage",
        "verify",
        "--target",
        "acceptance:zero",
        "--approach",
        "unit-test",
        "--evidence",
        "checks/value-2",
        "--outcome",
        "quality-failure",
        "--result",
        "Edge case 0 fails",
        "--next",
        "Handle zero",
    ]);
}

fn assert_resume(resume: &Value) {
    assert_eq!(resume["goal"], "Correct the value");
    assert_eq!(resume["done"], "Value corrected");
    assert_eq!(resume["open"], "Edge case 0 fails");
    assert_eq!(resume["next"], "Handle zero");
    // Current decisions only, one line each: the superseded d1 is left out.
    assert_eq!(
        resume["decisions"],
        json!([
            "d2 (user): Keep the exported name — because Two callers import it; rejected: Rename to amount",
            "d3 (agent): Treat 0 as valid"
        ])
    );
    assert_eq!(
        resume["steps"],
        json!([
            "implement acceptance:value passed (checks/value-1)",
            "verify acceptance:zero quality-failure (checks/value-2)"
        ])
    );
    assert!(resume.to_string().len() <= RESUME_BYTES);
}

#[test]
fn compaction_resumes_the_task_once_with_its_decisions() {
    let repo = Repo::new(
        "resume-compact",
        &[("value.mjs", "export const value = 1;\n")],
    );
    worked(&repo, "S1");
    let restorations = || {
        let status = repo
            .cli(&[
                "session",
                "--session",
                "S1",
                "--bundle",
                repo.path(),
                "--json",
            ])
            .unwrap();
        status["delivered"]["resumes"].as_u64().unwrap_or(0)
    };
    // A session the host starts again (each turn of a headless run) hears its task, but its
    // transcript was kept: the summary counts no restoration for it.
    for _ in 0..2 {
        let started = hook(&repo, "claude", "session-start", "S1", json!({}));
        assert!(resumed(&started).is_some(), "{started}");
    }
    assert_eq!(restorations(), 0);
    assert!(resume_status(&repo, "S1").is_null(), "no compaction yet");
    hook(&repo, "claude", "before-compact", "S1", json!({}));
    let prepared = resume_status(&repo, "S1");
    assert_eq!(prepared["status"], "pending", "{prepared}");
    assert_eq!(
        prepared["waitsFor"],
        json!(["SessionStart (compact)", "UserPromptSubmit", "PostToolUse"])
    );
    let restored = hook(&repo, "claude", "after-compact", "S1", json!({}));
    assert_eq!(restorations(), 1);
    let shown = resume_status(&repo, "S1");
    assert_eq!(shown["status"], "delivered", "{shown}");
    assert_eq!(shown["deliveredBy"], "SessionStart (compact)");
    let text = craft_application::cli::run(&[
        "session".into(),
        "--root".into(),
        repo.path().into(),
        "--session".into(),
        "S1".into(),
        "--bundle".into(),
        repo.path().into(),
    ])
    .stdout;
    assert!(
        text.contains("Resume after compaction: delivered by SessionStart (compact) at "),
        "{text}"
    );
    let resume = resumed(&restored).expect("resume after compaction");
    assert_resume(resume);
    assert_eq!(resume["source"], "unchanged since the last checkpoint");
    assert_eq!(restored["session"]["task"], "fix-value");
    // Raw fingerprints stay in checkpoint-read; the model gets the task.
    assert!(!restored["context"].to_string().contains("fingerprints"));
    let prompt = hook(
        &repo,
        "claude",
        "before-prompt",
        "S1",
        json!({"prompt": "continue"}),
    );
    assert!(resumed(&prompt).is_none(), "delivered once: {prompt}");
}

#[test]
fn a_host_without_a_restore_event_resumes_at_the_next_event_that_can_show_it() {
    // Copilot shows context at a prompt; Cursor cannot, so its resume waits for a tool result.
    for (host, at) in [("copilot", "before-prompt"), ("cursor", "after-tool")] {
        let repo = Repo::new(
            &format!("resume-{host}"),
            &[("value.mjs", "export const value = 1;\n")],
        );
        worked(&repo, "S1");
        hook(&repo, host, "before-compact", "S1", json!({}));
        let prompt = hook(
            &repo,
            host,
            "before-prompt",
            "S1",
            json!({"prompt": "continue"}),
        );
        let tool = hook(&repo, host, "after-tool", "S1", json!({}));
        let (first, later) = if at == "before-prompt" {
            (&prompt, &tool)
        } else {
            assert!(resumed(&prompt).is_none(), "{host}");
            (&tool, &tool)
        };
        assert_resume(resumed(first).unwrap_or_else(|| panic!("{host} resumes at {at}")));
        // The session says which of the host's events carried it.
        let shown = resume_status(&repo, "S1");
        let event = if host == "copilot" {
            "userPromptSubmitted"
        } else {
            "postToolUse"
        };
        assert_eq!(
            (&shown["status"], &shown["deliveredBy"]),
            (&json!("delivered"), &json!(event)),
            "{host}: {shown}"
        );
        let again = hook(&repo, host, "after-tool", "S1", json!({}));
        assert!(resumed(&again).is_none(), "{host} delivered once: {again}");
        if at == "before-prompt" {
            assert!(resumed(later).is_none(), "{host} delivered once: {later}");
        }
    }
}

#[test]
fn a_session_without_a_task_has_nothing_to_resume() {
    let repo = Repo::new("resume-none", &[("value.mjs", "export const value = 1;\n")]);
    hook(&repo, "gemini", "before-compact", "S1", json!({}));
    let prompt = hook(
        &repo,
        "gemini",
        "before-prompt",
        "S1",
        json!({"prompt": "continue"}),
    );
    assert!(resumed(&prompt).is_none());
    // The session says the compaction left nothing to restate, not that a resume was lost.
    assert_eq!(resume_status(&repo, "S1")["status"], "nothing-to-restate");
}

#[test]
fn a_new_session_adopts_the_task_with_its_decisions_and_learns_when_source_changed() {
    let repo = Repo::new(
        "resume-adopt",
        &[("value.mjs", "export const value = 1;\n")],
    );
    worked(&repo, "S1");
    hook(&repo, "claude", "turn-end", "S1", json!({}));
    let started = hook(&repo, "claude", "session-start", "S2", json!({}));
    let offered = &started["session"]["handoff"][0];
    assert_eq!(offered["task"], "fix-value");
    let from = offered["from"].as_str().unwrap();
    let adopted = repo
        .cli(&["task-adopt", "--session", "S2", "--from", from])
        .unwrap();
    assert_resume(&adopted["resume"]);
    assert_eq!(
        adopted["resume"]["source"],
        "unchanged since the last checkpoint"
    );

    // Source edited after the steps were recorded: passed checks need rerunning.
    repo.write("value.mjs", "export const value = 3;\n");
    let restored = hook(&repo, "claude", "after-compact", "S2", json!({}));
    let resume = resumed(&restored).expect("resume after compaction");
    assert!(
        resume["source"].as_str().unwrap().contains("recheck"),
        "{resume}"
    );
}

#[test]
fn decisions_need_no_bound_task_and_refuse_options_elsewhere() {
    let repo = Repo::new(
        "resume-refuse",
        &[("value.mjs", "export const value = 1;\n")],
    );
    let unbound = repo.cli(&[
        "task-decide",
        "--session",
        "S1",
        "--decision",
        "X",
        "--by",
        "user",
    ]);
    let unbound = unbound.unwrap();
    assert_eq!(unbound["task"], Value::Null);
    assert_eq!(unbound["decision"]["id"], "d1");
    let elsewhere = repo.cli(&["route", "--why", "because"]);
    assert!(elsewhere.unwrap_err().contains("task-decide"));
}

#[test]
fn compaction_restates_the_checked_and_reviewed_standards_of_the_task_scope() {
    let repo = Repo::new(
        "resume-standards",
        &[
            (
                ".craft/project.json",
                r#"{"formatVersion":1,"standards":[
                  {"id":"value-check","run":{"command":"node","args":["--test"]},"scope":{"paths":["value.mjs"]}},
                  {"id":"value-review","file":"docs/review.md","level":"review","scope":{"paths":["value.mjs"]}},
                  {"id":"value-style","file":"docs/style.md","scope":{"paths":["value.mjs"]}},
                  {"id":"ui-check","run":{"command":"npm","args":["run","lint:ui"]},"scope":{"paths":["ui"]}}
                ]}"#,
            ),
            ("value.mjs", "export const value = 1;\n"),
        ],
    );
    worked(&repo, "S1");
    hook(&repo, "claude", "before-compact", "S1", json!({}));
    let restored = hook(&repo, "claude", "after-compact", "S1", json!({}));
    let resume = resumed(&restored).expect("resume after compaction");
    let ids: Vec<&str> = resume["standards"]
        .as_array()
        .expect("standards pinned")
        .iter()
        .filter_map(|s| s["id"].as_str())
        .collect();
    // Advised standards come back with routing; other scopes are not this task's.
    assert_eq!(ids, ["value-check", "value-review"]);
    assert_eq!(resume["standards"][0]["run"]["command"], "node");
}
