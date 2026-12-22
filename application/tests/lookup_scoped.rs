//! A search that reads some files or folders of the project is answered from the index within
//! them: callers there, still certified by the one declaration in the whole project; for a
//! search for a declaration, the declarations there; for a name nothing calls there, its one
//! declaration only when that lies there too. The answer names the places it covers. When
//! those places give no answer, the search gets the one for the whole project.
mod support;
use serde_json::{Value, json};
use std::path::Path;
use support::Repo;

const ANSWERED: &str = "Project Intelligence for the search just run";

/// What became of one shell search in its own session: its answer, a note that the index is
/// not ready, or the reasons its session counted it skipped or withheld.
fn outcome(repo: &Repo, session: &str, command: &str) -> Value {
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
    let payload = json!({"session_id": session, "cwd": repo.path(), "tool_use_id": "call",
        "tool_name": "Bash", "tool_input": {"command": command},
        "tool_response": {"stdout": "", "stderr": ""}});
    let (wire, _) = craft_application::hook::run(&args, &mut payload.to_string().as_bytes());
    assert_eq!(wire.exit_code, 0, "{}", wire.stderr);
    let said = wire.stdout;
    if said.contains(ANSWERED) {
        let context: Value = serde_json::from_str(&said).unwrap();
        let text = context["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap();
        let answer: Value = serde_json::from_str(&text[text.find('{').unwrap()..]).unwrap();
        return json!({"answer": answer});
    }
    if said.contains("still indexing") {
        return json!({"indexing": true});
    }
    assert_eq!(said, "", "{command}");
    let file = craft_platform::state::file(
        Path::new(repo.path()),
        "delivered.json",
        false,
        Some(session),
    )
    .unwrap();
    let record: Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    let searches = craft_engine::session::delivered::searches(&record);
    json!({"reasons": searches["reasons"], "withheld": searches["withheld"]})
}

fn rows(answer: &Value) -> Vec<String> {
    answer["answer"]["rows"]
        .as_array()
        .unwrap_or_else(|| panic!("an answer: {answer}"))
        .iter()
        .map(|row| row.as_str().unwrap().to_string())
        .collect()
}

#[test]
fn a_search_of_some_places_is_answered_within_them() {
    let many: String = (0..12)
        .map(|n| format!("  long m{n}(Policy p) {{ return p.apply({n}); }}\n"))
        .collect();
    let repo = Repo::new(
        "lookup-scoped",
        &[
            (
                "src/Policy.java",
                "class Policy {\n  long apply(long cents) { return cents; }\n}\n",
            ),
            ("src/Many.java", &format!("class Many {{\n{many}}}\n")),
            (
                "lib/Few.java",
                "class Few {\n  long one(Policy p) {\n    return p.apply(1);\n  }\n}\n",
            ),
            ("tools/a.py", "def run():\n    return 1\n"),
            ("tools/b.py", "def run():\n    return 2\n"),
            ("web/total.mjs", "export const TAX_RATE = 3;\n"),
            ("web/other.mjs", "export const other = 1;\n"),
        ],
    );
    repo.write(".craft/telemetry.json", r#"{"local":false}"#);
    // The whole project holds more callers than an answer: withheld. Waits out indexing.
    let whole = (0..20)
        .map(|n| outcome(&repo, &format!("warm-{n}"), "rg -n apply"))
        .find(|outcome| outcome.get("indexing").is_none())
        .expect("a warm index");
    assert_eq!(whole["withheld"], json!({"too-many-rows": 1}), "{whole}");

    // One folder: its callers, the declaration from elsewhere, and the place it covers.
    let few = outcome(&repo, "few", "rg -n apply lib");
    assert_eq!(few["answer"]["scopes"], json!(["lib"]), "{few}");
    assert_eq!(rows(&few).len(), 1, "{few}");
    assert!(rows(&few)[0].starts_with("lib/Few.java:3"), "{few}");
    assert!(
        few["answer"]["declaration"]
            .as_str()
            .is_some_and(|line| line.starts_with("src/Policy.java:2")),
        "{few}"
    );
    // A file named by a shell pattern is scoped to the folder before it; through `cd` and
    // with several places, each place.
    for (session, command, scopes) in [
        ("glob", "grep -n apply lib/*.java", json!(["lib"])),
        (
            "cd",
            "cd lib && grep -n 'apply(' Few.java",
            json!(["lib/Few.java"]),
        ),
        (
            "two",
            "rg -n apply lib/Few.java src/Policy.java",
            json!(["lib/Few.java", "src/Policy.java"]),
        ),
    ] {
        let found = outcome(&repo, session, command);
        assert_eq!(found["answer"]["scopes"], scopes, "{command}: {found}");
        assert!(
            rows(&found).iter().all(|row| !row.contains("Many.java")),
            "{command}: {found}"
        );
    }
    // Still more callers than an answer holds within the place, and in the whole project:
    // withheld as before.
    let crowded = outcome(&repo, "crowded", "rg -n apply src/Many.java");
    assert_eq!(
        crowded["withheld"],
        json!({"too-many-rows": 1}),
        "{crowded}"
    );

    // A declaration search of a name declared twice: the declaration in the place searched.
    let declared = outcome(&repo, "declared", "rg -n 'def run' tools/a.py");
    assert_eq!(
        declared["answer"]["question"], "declaration run",
        "{declared}"
    );
    assert_eq!(rows(&declared).len(), 1, "{declared}");
    assert!(rows(&declared)[0].starts_with("tools/a.py:1"), "{declared}");
    let both = outcome(&repo, "both", "rg -n 'def run' tools");
    assert_eq!(rows(&both).len(), 2, "{both}");
    // A search for the name itself still needs one declaration in the whole project.
    let named = outcome(&repo, "named", "rg -n run tools/a.py");
    assert_eq!(
        named["withheld"],
        json!({"ambiguous-declaration": 1}),
        "{named}"
    );

    // A name nothing calls: its declaration when it lies in the place searched. A place that
    // holds neither a use nor the declaration gets the answer for the whole project, as a
    // search there before: where the index holds the name.
    let here = outcome(&repo, "here", "rg -n TAX_RATE web/total.mjs");
    assert!(rows(&here)[0].starts_with("web/total.mjs:1"), "{here}");
    assert_eq!(here["answer"]["scopes"], json!(["web/total.mjs"]), "{here}");
    let elsewhere = outcome(&repo, "elsewhere", "rg -n TAX_RATE web/other.mjs");
    assert_eq!(elsewhere["answer"]["scopes"], json!(["."]), "{elsewhere}");
    assert!(
        rows(&elsewhere)[0].starts_with("web/total.mjs:1"),
        "{elsewhere}"
    );
    // A declaration searched in a file that does not declare it: every declaration.
    let missed = outcome(&repo, "missed", "rg -n 'def run' web/other.mjs");
    assert_eq!(missed["answer"]["scopes"], json!(["."]), "{missed}");
    assert_eq!(rows(&missed).len(), 2, "{missed}");
}
