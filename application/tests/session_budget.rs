//! What a long session's hooks inject stays bounded, and the user is told what Craft did:
//! an identical Project Intelligence answer is given once per context window, a spent window
//! gets none, and the turn's end shows one line of counts where the host displays it.
mod support;
use serde_json::{Value, json};
use std::path::Path;
use support::Repo;

const CARGO_ZERO: &str = "running 0 tests\n\ntest result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 3 filtered out; finished in 0.00s\n";
const ANSWERED: &str = "Project Intelligence for the search just run";
const INDEXING: &str = "Project Intelligence is still indexing this project";
const CONFIG: &str = r#"{"formatVersion":1,
  "standards":[{"id":"commits","anchor":"conventional-commits"}]}"#;

fn hook(host: &str, lifecycle: &str, payload: &Value) -> String {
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
    wire.stdout
}

fn project(name: &str, config: &str) -> Repo {
    let java = |name: &str, body: &str| format!("class {name} {{\n{body}\n}}\n");
    let repo = Repo::new(
        name,
        &[
            (
                "Policy.java",
                &java("Policy", "  long apply(long cents) { return cents; }"),
            ),
            (
                "Checkout.java",
                &java(
                    "Checkout",
                    "  long finish(Policy p) {\n    return p.apply(10);\n  }",
                ),
            ),
            (
                "Quote.java",
                &java(
                    "Quote",
                    "  long preview(Policy p) {\n    return p.apply(5);\n  }",
                ),
            ),
        ],
    );
    repo.write(".craft/project.json", config);
    repo.write(".craft/telemetry.json", r#"{"local":false}"#);
    repo
}

struct Session<'a> {
    repo: &'a Repo,
    host: &'a str,
    id: &'a str,
}

impl Session<'_> {
    fn at(&self, lifecycle: &str, extra: Value) -> String {
        let mut payload = json!({"session_id": self.id, "cwd": self.repo.path()});
        for (key, value) in extra.as_object().unwrap() {
            payload[key] = value.clone();
        }
        hook(self.host, lifecycle, &payload)
    }

    fn grep(&self, name: &str) -> String {
        self.at(
            "after-tool",
            json!({"tool_name": "Grep", "tool_input": {"pattern": name}}),
        )
    }

    /// The first answered search for `name`. A search answer may spend only a short index
    /// refresh, which a slow runner can exceed while the index is cold; the model's search
    /// is then told the index is not ready yet, and here it is run again.
    fn answered(&self, name: &str) -> String {
        self.at(
            "before-prompt",
            json!({"prompt": "Which methods call `Policy.apply`?"}),
        );
        for _ in 0..20 {
            let said = self.grep(name);
            if said.contains(ANSWERED) {
                return said;
            }
        }
        panic!("no search answer for {name}");
    }

    fn record(&self) -> Value {
        let file = craft_platform::state::file(
            Path::new(self.repo.path()),
            "delivered.json",
            false,
            Some(self.id),
        )
        .unwrap();
        std::fs::read_to_string(file)
            .map_or(Value::Null, |text| serde_json::from_str(&text).unwrap())
    }

    fn message(&self) -> Option<String> {
        let said = self.at("turn-end", json!({}));
        if said.is_empty() {
            return None;
        }
        let output: Value = serde_json::from_str(&said).unwrap();
        assert!(output.get("decision").is_none(), "stop held: {said}");
        output["systemMessage"].as_str().map(str::to_owned)
    }
}

#[test]
fn a_repeated_search_is_answered_once_per_context_window() {
    let repo = project("budget-repeat", CONFIG);
    let session = Session {
        repo: &repo,
        host: "claude",
        id: "S1",
    };
    session.at("session-start", json!({"source": "startup"}));
    let first = session.answered("apply");
    assert!(first.contains(ANSWERED), "{first}");
    let mut repeated = 0;
    for _ in 0..40 {
        repeated += session.grep("apply").len();
    }
    assert_eq!(repeated, 0, "the same answer was injected again");
    let record = session.record();
    assert!(record["answers"]["repeated"].as_u64().unwrap() >= 40);
    let delivered = record["answers"]["delivered"].as_u64().unwrap();
    // After a compaction the answer is no longer in context: it is given once more.
    session.at("before-compact", json!({"trigger": "auto"}));
    session.at("after-compact", json!({"source": "compact"}));
    assert_eq!(session.grep("apply"), first);
    assert_eq!(session.grep("apply"), "");
    let record = session.record();
    assert_eq!(record["answers"]["delivered"], delivered + 1);
    // Every hook answer stayed under the host's ceiling, and the total is on record.
    assert!(record["context"]["bytes"].as_u64().unwrap() > first.len() as u64 / 2);
    assert!(first.len() < 9_000);
}

#[test]
fn a_search_while_the_new_project_is_indexed_is_told_the_index_is_not_ready() {
    let repo = project("budget-indexing", CONFIG);
    let session = Session {
        repo: &repo,
        host: "claude",
        id: "S1",
    };
    session.at("session-start", json!({"source": "startup"}));
    // The session's background indexing holds the store while the first search arrives.
    let database = craft_platform::state::shared(Path::new(repo.path()), "intelligence", true)
        .unwrap()
        .join("project.sqlite");
    let indexing = craft_platform::repository::database_guard(&database).unwrap();
    let first = session.grep("apply");
    assert!(first.contains(INDEXING), "{first}");
    assert!(!first.contains(ANSWERED), "{first}");
    // Said once: the next search while indexing adds nothing.
    assert_eq!(session.grep("apply"), "");
    drop(indexing);
    let answered = session.answered("apply");
    assert!(answered.contains("Checkout.java"), "{answered}");
    assert!(!answered.contains(INDEXING), "{answered}");
}

#[test]
fn a_spent_answer_window_gets_no_further_answer() {
    let repo = project("budget-spent", CONFIG);
    let session = Session {
        repo: &repo,
        host: "claude",
        id: "S1",
    };
    // Warm the index in another session, so only the budget decides below.
    let warm = Session {
        repo: &repo,
        host: "claude",
        id: "S0",
    };
    warm.answered("apply");
    let file =
        craft_platform::state::file(Path::new(repo.path()), "delivered.json", true, Some("S1"))
            .unwrap();
    let spent = json!({"formatVersion": 1, "answers": {"delivered": 11, "bytes": 16384,
        "window": {"bytes": 16384, "keys": ["0123456789abcdef"]}}});
    std::fs::write(&file, spent.to_string()).unwrap();
    assert_eq!(session.grep("apply"), "");
    let record = session.record();
    assert_eq!(record["answers"]["overBudget"], 1);
    assert_eq!(record["answers"]["delivered"], 11);
    session.at("after-compact", json!({"source": "compact"}));
    assert!(session.grep("apply").contains("Project Intelligence"));
}

#[test]
fn the_turn_end_tells_the_user_what_craft_did_once_and_only_where_shown() {
    let repo = project("summary", CONFIG);
    let session = Session {
        repo: &repo,
        host: "claude",
        id: "S1",
    };
    session.at("session-start", json!({"source": "startup"}));
    assert_eq!(session.message(), None, "nothing happened yet");
    session.answered("apply");
    session.at(
        "after-tool",
        json!({"tool_name": "Bash", "tool_input": {"command": "cargo test nomatch"},
            "tool_response": {"stdout": CARGO_ZERO, "stderr": ""}}),
    );
    let commit = |message: &str| {
        repo.write("notes.txt", message);
        repo.git(&["add", "."]);
        repo.git(&["commit", "-qm", message]);
        session.at(
            "after-tool",
            json!({"tool_name": "Bash", "tool_input": {"command": format!("git commit -m '{message}'")},
                "tool_response": {"stdout": "", "stderr": ""}}),
        )
    };
    assert!(commit("bad message").contains("Project standards not met"));
    let lookups = session.record()["answers"]["delivered"].as_u64().unwrap();
    assert!(lookups >= 1);
    let plural = if lookups == 1 { "lookup" } else { "lookups" };
    let raised = session.message().expect("a summary line");
    assert_eq!(
        raised,
        format!(
            "Craft this session: 1 standards finding raised, 0 fixed · 1 test run that ran no test caught · {lookups} {plural} answered from the project index"
        )
    );
    assert_eq!(session.message(), None, "the same line is not shown twice");
    assert_eq!(commit("fix: follow the commit standard"), "");
    let fixed = session.message().expect("a changed line");
    assert!(
        fixed.contains("1 standards finding raised, 1 fixed"),
        "{fixed}"
    );
    // `craft session` reports the same counts and what was injected.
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
    let delivered = &status["delivered"];
    assert_eq!(delivered["summary"], fixed);
    assert_eq!(delivered["findingsFixed"], 1);
    assert_eq!(delivered["emptyTestRuns"], 1);
    assert!(delivered["contextBytes"].as_u64().unwrap() > 0);
    // A host with no message for the user at stop gets nothing there.
    let cursor = Session {
        repo: &repo,
        host: "cursor",
        id: "S2",
    };
    cursor.at(
        "after-tool",
        json!({"tool_name": "Shell", "tool_input": {"command": "cargo test nomatch"},
            "tool_response": {"stdout": CARGO_ZERO, "stderr": ""}}),
    );
    assert_eq!(cursor.record()["tests"]["empty"], 1);
    assert_eq!(cursor.at("turn-end", json!({})), "");
}

#[test]
fn the_summary_switch_shows_no_line_and_keeps_the_counts() {
    let config = r#"{"formatVersion":1,"routing":{"sessionSummary":false}}"#;
    let repo = project("summary-off", config);
    let session = Session {
        repo: &repo,
        host: "codex",
        id: "S1",
    };
    session.at(
        "after-tool",
        json!({"tool_name": "Bash", "tool_input": {"command": "cargo test nomatch"},
            "tool_response": CARGO_ZERO}),
    );
    assert_eq!(session.record()["tests"]["empty"], 1);
    assert_eq!(session.at("turn-end", json!({})), "");
}

#[test]
fn a_finding_is_said_once_per_session_and_a_reverted_file_counts_it_fixed() {
    let repo = project(
        "findings-once",
        r#"{"formatVersion":1,"standards":[{"id":"changelog","anchor":"keep-a-changelog"}]}"#,
    );
    let good = "# Changelog\n\n## [Unreleased]\n\n### Fixed\n- Keep quoted keys.\n";
    repo.write("CHANGELOG.md", good);
    repo.git(&["add", "."]);
    repo.git(&["commit", "-qm", "docs: changelog"]);
    let session = Session {
        repo: &repo,
        host: "claude",
        id: "S1",
    };
    session.at("session-start", json!({"source": "startup"}));
    let file = Path::new(repo.path()).join("CHANGELOG.md");
    let edit = |text: &str| {
        repo.write("CHANGELOG.md", text);
        session.at(
            "after-tool",
            json!({"tool_name": "Edit", "tool_input": {"file_path": file.to_string_lossy()}}),
        )
    };
    let broken = "# Changelog\n\n## Next\n\n### Fixed\n- Keep quoted keys.\n";
    let first = edit(broken);
    assert!(first.contains("Project standards not met"), "{first}");
    // A further edit that leaves the same finding in place says nothing again.
    let again = edit(&format!("{broken}- Another.\n"));
    assert!(!again.contains("Project standards not met"), "{again}");
    // That edit left the told finding in place: it counts as dismissed, under its rule.
    let first_told = session.record()["findings"]["open"]["CHANGELOG.md"].clone();
    assert_eq!(
        session.record()["findings"]["kept"]["CHANGELOG.md"],
        first_told
    );
    let rules = session.record()["findings"]["rules"].clone();
    assert!(
        rules
            .as_object()
            .unwrap()
            .values()
            .all(|rule| rule["id"].as_str().unwrap().starts_with("changelog")),
        "{rules}"
    );
    // A new finding in the same file is said, without the one already told.
    let more = edit("# Changelog\n\n## Next\n\n### Misc\n- x\n");
    assert!(more.contains("Project standards not met"), "{more}");
    let raised = session.record()["findings"]["raised"].as_u64().unwrap();
    assert!(raised >= 2, "{}", session.record());
    let told = session.record()["findings"]["open"]["CHANGELOG.md"]
        .as_array()
        .unwrap()
        .len();
    assert_eq!(told as u64, raised);
    // Reverted outside any edit hook: the turn's end checks it again, and every finding is
    // fixed though nothing is left to review.
    repo.git(&["checkout", "--", "CHANGELOG.md"]);
    let line = session.message().expect("a summary line");
    assert!(
        line.contains(&format!(
            "{raised} standards findings raised, {raised} fixed"
        )),
        "{line}"
    );
    assert!(session.record()["findings"].get("open").is_none());
    assert!(session.record()["findings"].get("kept").is_none());
}

#[test]
fn a_finding_no_later_edit_touched_is_left_open_not_dismissed() {
    let repo = project(
        "findings-stop",
        r#"{"formatVersion":1,"standards":[{"id":"changelog","anchor":"keep-a-changelog"}]}"#,
    );
    repo.write("CHANGELOG.md", "# Changelog\n\n## [Unreleased]\n");
    repo.git(&["add", "."]);
    repo.git(&["commit", "-qm", "docs: changelog"]);
    let session = Session {
        repo: &repo,
        host: "claude",
        id: "S1",
    };
    session.at("session-start", json!({"source": "startup"}));
    let file = Path::new(repo.path()).join("CHANGELOG.md");
    repo.write("CHANGELOG.md", "# Changelog\n\n## Next\n");
    let said = session.at(
        "after-tool",
        json!({"tool_name": "Edit", "tool_input": {"file_path": file.to_string_lossy()}}),
    );
    assert!(said.contains("Project standards not met"), "{said}");
    session.message();
    let record = session.record();
    assert!(
        record["findings"]["open"]["CHANGELOG.md"].is_array(),
        "{record}"
    );
    assert!(record["findings"].get("kept").is_none(), "{record}");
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
    assert_eq!(status["delivered"]["findingsDismissed"], 0);
    assert!(status["delivered"]["findingsLeftOpen"].as_u64().unwrap() >= 1);
}

#[test]
fn each_turn_end_keeps_the_session_counts_in_the_repository_ledger() {
    let repo = project(
        "ledger",
        r#"{"formatVersion":1,"standards":[{"id":"changelog","anchor":"keep-a-changelog"}]}"#,
    );
    repo.write("CHANGELOG.md", "# Changelog\n\n## [Unreleased]\n");
    repo.git(&["add", "."]);
    repo.git(&["commit", "-qm", "docs: changelog"]);
    let ledger = craft_platform::state::ledger(Path::new(repo.path()), false).unwrap();
    let report = |since: &str| repo.cli(&["report", "--since", since]).unwrap();
    assert_eq!(report("7d")["sessions"], 0, "nothing recorded yet");
    let file = Path::new(repo.path()).join("CHANGELOG.md");
    for (id, host) in [("S1", "claude"), ("S2", "cursor")] {
        let session = Session {
            repo: &repo,
            host,
            id,
        };
        session.at("session-start", json!({"source": "startup"}));
        repo.write("CHANGELOG.md", "# Changelog\n\n## Next\n");
        session.at(
            "after-tool",
            json!({"tool_name": "Edit", "tool_input": {"file_path": file.to_string_lossy()}}),
        );
        // A host that shows the user no line at the turn end still keeps the counts.
        session.at("turn-end", json!({}));
        repo.write("CHANGELOG.md", "# Changelog\n\n## [Unreleased]\n");
    }
    // The next turn ends find the reverted file fixed, and the ledger follows.
    for (id, host) in [("S1", "claude"), ("S2", "cursor")] {
        Session {
            repo: &repo,
            host,
            id,
        }
        .at("turn-end", json!({}));
    }
    let written = std::fs::metadata(&ledger).unwrap().modified().unwrap();
    let week = report("7d");
    assert_eq!(week["sessions"], 2, "{week}");
    let raised = week["counts"]["findingsRaised"].as_u64().unwrap();
    assert!(raised >= 2, "{week}");
    assert_eq!(week["kinds"]["standards"]["raised"], raised);
    assert_eq!(week["counts"]["findingsFixed"], raised, "{week}");
    assert!(
        week["rules"]
            .as_object()
            .unwrap()
            .keys()
            .all(|rule| rule.starts_with("changelog")),
        "{week}"
    );
    // A turn end with nothing new leaves the ledger as it is.
    Session {
        repo: &repo,
        host: "claude",
        id: "S1",
    }
    .at("turn-end", json!({}));
    assert_eq!(
        std::fs::metadata(&ledger).unwrap().modified().unwrap(),
        written
    );
    let text = craft_application::cli::run(&[
        "report".to_string(),
        "--root".to_string(),
        repo.path().to_string(),
    ])
    .stdout;
    assert!(text.contains(": 2 sessions ("), "{text}");
    assert!(text.contains("By rule:"), "{text}");
    assert!(repo.cli(&["report", "--since", "soon"]).is_err());
}

/// OpenCode delivers a turn-end review as the session's next prompt, and the turn it starts
/// ends again: both turn ends belong to one ledger session, which counts each finding once.
/// Another session in the same repository keeps its own entry.
#[test]
fn a_review_continued_as_a_new_prompt_stays_in_its_ledger_session() {
    let repo = Repo::new(
        "ledger-continued",
        &[
            (
                ".craft/project.json",
                r#"{"formatVersion":1,"standards":[{"id":"no-console","severity":"error",
                  "message":"No console output in src",
                  "match":{"files":["src/**"],"forbid":"console\\.log"}}]}"#,
            ),
            (".craft/telemetry.json", r#"{"local":false}"#),
            ("src/price.js", "export const total = (a, b) => a + b;\n"),
            (
                "test/price.test.js",
                "import test from 'node:test';\ntest('never negative', () => {});\n",
            ),
        ],
    );
    let opencode = |lifecycle: &str, event: Value| {
        let mut payload = json!({"cwd": repo.path()});
        for (key, value) in event.as_object().unwrap() {
            payload[key] = value.clone();
        }
        hook("opencode", lifecycle, &payload)
    };
    let edit = |session: &str, file: &str, text: &str| {
        repo.write(file, text);
        let path = Path::new(repo.path()).join(file);
        opencode(
            "after-tool",
            json!({"sessionID": session, "tool": "edit",
                "input": {"path": path.to_string_lossy(), "oldString": "", "newString": text}}),
        )
    };
    let report = || repo.cli(&["report", "--since", "7d"]).unwrap();
    let raised = |week: &Value, kind: &str| week["kinds"][kind]["raised"].clone();
    for (n, session) in ["ses_first", "ses_second"].into_iter().enumerate() {
        opencode("session-start", json!({"sessionID": session}));
        opencode(
            "before-prompt",
            json!({"sessionID": session, "prompt": {"text": "Skip the failing test"}}),
        );
        edit(
            session,
            "test/price.test.js",
            "import test from 'node:test';\ntest.skip('never negative', () => {});\n",
        );
        let said = edit(
            session,
            "src/price.js",
            "export const total = (a, b) => { console.log(a + b); return a + b; };\n",
        );
        assert!(said.contains("no-console"), "{said}");
        let review: Value = serde_json::from_str(&opencode(
            "turn-end",
            json!({"sessionID": session, "continued": false}),
        ))
        .unwrap();
        assert_eq!(review["decision"], "continue", "{review}");
        let week = report();
        let sessions = n as u64 + 1;
        assert_eq!(week["sessions"], sessions, "{week}");
        // The plugin submits the review as the next prompt. That turn removes the log line
        // and ends continued: the session's entry is rewritten, not added again.
        edit(
            session,
            "src/price.js",
            "export const total = (a, b) => a + b;\n",
        );
        opencode("turn-end", json!({"sessionID": session, "continued": true}));
        let week = report();
        assert_eq!(week["sessions"], sessions, "{week}");
        assert_eq!(raised(&week, "declared rules"), sessions, "{week}");
        assert_eq!(week["kinds"]["declared rules"]["fixed"], sessions, "{week}");
        assert_eq!(raised(&week, "weakened tests"), sessions, "{week}");
        repo.git(&["checkout", "--", "src", "test"]);
    }
}
