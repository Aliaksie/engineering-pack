//! A search answer says what its rows prove: a call site is real syntax, its target only a name,
//! and a method reference is never shown as a call. An answer the hook withholds delivers
//! nothing and records why.
mod support;
use serde_json::{Value, json};
use std::fs;
use support::Repo;

const ANSWERED: &str = "Project Intelligence for the search just run";

fn hook(repo: &Repo, session: &str, lifecycle: &str, extra: Value) -> String {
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
    wire.stdout
}

fn grep(repo: &Repo, session: &str) -> String {
    hook(
        repo,
        session,
        "after-tool",
        json!({"tool_name": "Grep", "tool_input": {"pattern": "ping"}}),
    )
}

/// The lookups hooks recorded, newest last.
fn discoveries(repo: &Repo) -> Vec<Value> {
    let log = fs::read_to_string(repo.root.join(".craft/state/telemetry/events.jsonl"))
        .unwrap_or_default();
    log.lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|event| event["name"] == "discovery.completed")
        .map(|event| event["attributes"].clone())
        .collect()
}

#[test]
fn a_search_answer_marks_references_and_a_withheld_one_records_why() {
    let repo = Repo::new(
        "lookup-marks",
        &[
            ("A.java", "class A {\n  void ping() {}\n}\n"),
            (
                "C.java",
                "class C {\n  void go(A a) {\n    a.ping();\n    Runnable r = a::ping;\n  }\n}\n",
            ),
        ],
    );
    // Warm the index the way a session's first lookup prompt does.
    hook(
        &repo,
        "warm",
        "before-prompt",
        json!({"prompt": "Which methods call `ping`?"}),
    );
    // A search answer may spend only a short refresh; a slow runner is told the index is not
    // ready yet, and searches again.
    let said = (0..20)
        .map(|n| grep(&repo, &format!("one-{n}")))
        .find(|said| said.contains(ANSWERED))
        .expect("an answered search");
    let context: Value = serde_json::from_str(&said).unwrap();
    let text = context["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    let answer: Value = serde_json::from_str(&text[text.find('{').unwrap()..]).unwrap();
    assert_eq!(
        answer["rows"],
        json!([
            "C.java:3 in go: a.ping();",
            "C.java:4 in go: Runnable r = a::ping; [reference]"
        ])
    );
    assert_eq!(answer["basis"], "name");
    assert!(
        answer["use"]
            .as_str()
            .unwrap()
            .ends_with("not a resolved target")
    );
    assert_eq!(answer["declaration"], "A.java:2: void ping() {}");
    let observed = discoveries(&repo);
    let last = observed.last().unwrap();
    assert_eq!(
        (&last["reason"], last.get("withheld")),
        (&json!("observed"), None)
    );

    // A second declaration of the name: the call sites stay real, but which one they call is
    // not known, so the search gets nothing and the lookup records the reason.
    repo.write("B.java", "class B {\n  void ping() {}\n}\n");
    repo.git(&["add", "B.java"]);
    let withheld = (0..20).find_map(|n| {
        let said = grep(&repo, &format!("two-{n}"));
        let last = discoveries(&repo).pop()?;
        (last.get("withheld").is_some()).then_some((said, last))
    });
    let (said, last) = withheld.expect("a withheld search answer");
    assert_eq!(said, "", "a withheld answer injects nothing");
    assert_eq!(
        (&last["reason"], &last["withheld"], &last["complete"]),
        (
            &json!("incomplete"),
            &json!("ambiguous-declaration"),
            &json!(false)
        )
    );
}
