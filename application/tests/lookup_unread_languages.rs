//! A Java lookup beside more sources in a language no provider reads than one answer searches
//! literally: sources that never spell the name do not count, so the index answers; one that
//! does spell it keeps the answer withheld and is searched, never reported as proven.
mod support;
use serde_json::{Value, json};
use std::fs;
use support::Repo;

const DECLARED: &str = "package app;\nclass A {\n  void ping() {}\n}\n";
const CALLER: &str = "package app;\nclass C {\n  void go(A a) {\n    a.ping();\n  }\n}\n";
const ANSWERED: &str = "Project Intelligence for the search just run";

/// `craft locate --callers A.ping` as its text view or, `structured`, its JSON result.
fn lookup(repo: &Repo, structured: bool) -> String {
    let argv: Vec<String> = [
        "locate",
        "--root",
        repo.root.to_str().unwrap(),
        "--callers",
        "A.ping",
    ]
    .into_iter()
    .map(str::to_string)
    .collect();
    let outcome = if structured {
        craft_application::cli::run_structured(&argv)
    } else {
        craft_application::cli::run(&argv)
    };
    assert_eq!(outcome.exit_code, 0, "{}", outcome.stderr);
    outcome.stdout
}

fn json_lookup(repo: &Repo) -> Value {
    serde_json::from_str(&lookup(repo, true)).unwrap()
}

/// The after-search hook for a grep of `ping`, retried while a slow runner's refresh runs out of
/// time; its output and the session's withheld reasons.
fn search(repo: &Repo, call: usize) -> (String, Value) {
    let args: Vec<String> = [
        "claude",
        "after-tool",
        "--package",
        "craft-delivery",
        "--handler",
        "deliver",
    ]
    .iter()
    .map(|a| a.to_string())
    .collect();
    let payload = json!({"session_id": "S1", "cwd": repo.root, "tool_use_id": format!("t{call}"),
        "tool_name": "Grep", "tool_input": {"pattern": "ping"},
        "tool_response": {"stdout": "", "stderr": ""}});
    let (wire, _) = craft_application::hook::run(&args, &mut payload.to_string().as_bytes());
    assert_eq!(wire.exit_code, 0, "{}", wire.stderr);
    let file =
        craft_platform::state::file(&repo.root, "delivered.json", false, Some("S1")).unwrap();
    let record: Value =
        fs::read_to_string(file).map_or(Value::Null, |text| serde_json::from_str(&text).unwrap());
    (
        wire.stdout,
        craft_engine::session::delivered::searches(&record)["withheld"].clone(),
    )
}

#[test]
fn unread_sources_that_never_spell_the_name_leave_the_index_answering() {
    let count = craft_engine::discovery::question::MAX_GAP_FILES + 1;
    let mut files = vec![
        ("src/A.java".to_string(), DECLARED.to_string()),
        ("src/C.java".to_string(), CALLER.to_string()),
    ];
    files.extend((0..count).map(|i| (format!("kt/K{i:03}.kt"), format!("fun k{i}() = {i}\n"))));
    let refs: Vec<(&str, &str)> = files
        .iter()
        .map(|(p, t)| (p.as_str(), t.as_str()))
        .collect();
    let repo = Repo::new("lookup-unread", &refs);
    repo.write(".craft/telemetry.json", r#"{"local":false}"#);

    // Retried while a slow runner's refresh defers sources.
    let result = (0..20)
        .map(|_| json_lookup(&repo))
        .find(|result| result["route"]["detail"]["pending"].is_null())
        .expect("a refreshed index");
    let route = &result["route"];
    assert_eq!(
        (&route["answeredBy"], &route["reason"], &route["complete"]),
        (&json!("intelligence"), &json!("covered"), &json!(true)),
        "{route}"
    );
    assert_eq!(route["detail"]["nameAbsent"]["count"], count);
    let rows = result["results"].as_array().unwrap();
    assert!(
        rows.len() == 1 && rows[0]["path"] == "src/C.java",
        "{rows:?}"
    );
    assert!(lookup(&repo, false).contains(&format!("nameAbsent {count}")));
    let said = (0..20)
        .map(|call| search(&repo, call).0)
        .find(|said| said.contains(ANSWERED))
        .expect("an answered search");
    assert!(said.contains("src/C.java"), "{said}");

    // One Kotlin source spells the name: it is a gap again, searched and never proven.
    repo.write("kt/Use.kt", "fun use(a: A) = a.ping()\n");
    let result = json_lookup(&repo);
    let route = &result["route"];
    assert_eq!(
        (&route["reason"], &route["detail"]["unindexed"]),
        (&json!("gaps-searched"), &json!({"kt": 1})),
        "{route}"
    );
    let matched: Vec<_> = result["gapSearch"]["matches"]
        .as_array()
        .unwrap()
        .iter()
        .map(|found| found["path"].clone())
        .collect();
    assert_eq!(matched, [json!("kt/Use.kt")]);
    let (said, withheld) = search(&repo, 100);
    assert!(!said.contains(ANSWERED), "{said}");
    assert!(
        withheld["gaps-matched"].as_u64().unwrap_or(0) >= 1,
        "{withheld}"
    );
}
