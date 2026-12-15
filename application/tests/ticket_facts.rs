//! The ticket intake reads what it can itself: labels, state and listed acceptance criteria
//! from the tracker's read, the files the issue names from Git, and asks the agent only for
//! the rest, naming where each fact came from.
mod support;
use serde_json::{Value, json};
use support::Repo;

const PROJECT: &str = r#"{"formatVersion":1,
  "services":{"tasks":{"setup":"github","repository":"acme/shop"}}}"#;

fn repo(name: &str) -> Repo {
    Repo::new(
        name,
        &[
            (".craft/project.json", PROJECT),
            ("engine/a.rs", "fn a() {}\n"),
            ("docs/guide.md", "guide\n"),
        ],
    )
}

fn issue(body: &str, labels: Value) -> Value {
    let mut issue = json!({"number": 145, "title": "Checkout fails", "state": "OPEN",
                           "body": body, "milestone": null,
                           "url": "https://github.com/acme/shop/issues/145"});
    if !labels.is_null() {
        issue["labels"] = labels;
    }
    issue
}

fn intake(repo: &Repo, response: &Value, extra: &[&str]) -> Value {
    let file = repo.input("issue.json", response);
    let mut args = vec![
        "ticket",
        "--ticket",
        "#145",
        "--issue-data",
        &file,
        "--session",
        "S1",
    ];
    args.extend(extra);
    repo.cli(&args).unwrap()
}

#[test]
fn labels_state_criteria_and_named_files_come_from_the_read_and_git() {
    let repo = repo("ticket-facts");
    let body = "Checkout fails on retry.\n\n**Done when**\n- Retry succeeds\n- The receipt is sent once\n\nTouch `engine/a.rs:12` and docs/, not src/missing.rs.";
    let decided = intake(
        &repo,
        &issue(body, json!([{"name": "bug"}, {"name": "needs-design"}])),
        &[],
    );
    let facts = &decided["facts"];
    assert_eq!(
        facts["criteria"],
        json!({"value": "clear", "source": "tracker", "listed": 2})
    );
    assert_eq!(
        facts["labels"],
        json!({"value": ["bug", "needs-design"], "source": "tracker"})
    );
    assert_eq!(
        facts["status"],
        json!({"value": "OPEN", "source": "tracker"})
    );
    assert_eq!(
        facts["paths"],
        json!({"value": ["engine/a.rs", "docs/"], "source": "git"})
    );
    // The read facts decide: two modules and a label that asks for a design.
    assert_eq!(decided["mode"], "plan", "{decided}");
    assert_eq!(decided["modules"], json!(["docs", "engine"]));
    assert!(
        decided["line"]
            .as_str()
            .unwrap()
            .contains("labelled needs-design"),
        "{decided}"
    );

    // What the agent states adds to the read; its criteria replace the tracker's.
    let decided = intake(
        &repo,
        &issue(body, json!([{"name": "bug"}])),
        &["--criteria", "unclear", "--path", "engine/b.rs"],
    );
    assert_eq!(
        decided["facts"]["criteria"],
        json!({"value": "unclear", "source": "agent"})
    );
    assert_eq!(
        decided["facts"]["paths"],
        json!({"value": ["engine/a.rs", "docs/", "engine/b.rs"], "source": "git+agent"})
    );
}

#[test]
fn the_agent_is_asked_only_for_what_the_read_cannot_show() {
    let repo = repo("ticket-facts-ask");
    let asked = intake(&repo, &issue("Just prose, no list.", json!([])), &[]);
    assert_eq!(asked["linked"], true);
    assert_eq!(asked["ask"], json!(["criteria"]));
    assert!(asked.get("mode").is_none(), "{asked}");
    let next = asked["next"].as_str().unwrap();
    assert!(next.contains("--criteria clear|unclear|missing"), "{next}");
    assert!(next.contains("--issue-data <file>"), "{next}");
    assert!(!next.contains("--label"), "{next}");
    // An empty field of the read is a fact; a field the read lacks is unavailable.
    assert_eq!(
        asked["facts"]["labels"],
        json!({"value": [], "source": "tracker"})
    );
    let lacking = intake(&repo, &issue("Just prose.", Value::Null), &[]);
    assert_eq!(
        lacking["facts"]["labels"]["unavailable"],
        "the tracker's read holds no labels"
    );

    let decided = intake(
        &repo,
        &issue("Just prose, no list.", json!([])),
        &["--criteria", "clear"],
    );
    assert_eq!(decided["mode"], "direct", "{decided}");
    assert_eq!(decided["facts"]["criteria"]["source"], "agent");
}

#[test]
fn the_intake_cue_asks_for_the_read_first_and_only_the_facts_it_cannot_show() {
    let repo = repo("ticket-facts-cue");
    let payload = json!({"session_id": "S1", "cwd": repo.path(),
                         "prompt": "go ahead with #145", "hook_event_name": "UserPromptSubmit"});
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
    let output: Value = serde_json::from_str(&wire.stdout).unwrap();
    let said = output["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    assert!(
        said.contains("--issue-data <file> --questions <n>"),
        "{said}"
    );
    assert!(!said.contains("--criteria"), "{said}");
    assert!(!said.contains("--label"), "{said}");
    assert!(
        said.contains("Craft takes its labels, state and listed acceptance criteria"),
        "{said}"
    );
}
