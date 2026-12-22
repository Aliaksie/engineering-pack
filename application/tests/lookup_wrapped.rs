//! A search the model runs through a wrapper, a shell's script or PowerShell gets the answer
//! the plain search gets: the same cited rows in the same order with the same basis, or the
//! same skip reason. A wrapper that may run another program, a pattern the shell builds at run
//! time and a search of a nested checkout stay unanswered, each counted with its reason.
mod support;
use serde_json::{Value, json};
use std::path::Path;
use support::Repo;

const ANSWERED: &str = "Project Intelligence for the search just run";

/// An after-search hook for one shell command in its own session; its stdout.
fn run(repo: &Repo, session: &str, tool: &str, command: &str) -> String {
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
        "tool_name": tool, "tool_input": {"command": command},
        "tool_response": {"stdout": "", "stderr": ""}});
    let (wire, _) = craft_application::hook::run(&args, &mut payload.to_string().as_bytes());
    assert_eq!(wire.exit_code, 0, "{}", wire.stderr);
    wire.stdout
}

/// What became of a search: its answer, or the reason its session counted it skipped.
fn outcome(repo: &Repo, session: &str, tool: &str, command: &str) -> Value {
    let said = run(repo, session, tool, command);
    if said.contains(ANSWERED) {
        let context: Value = serde_json::from_str(&said).unwrap();
        let text = context["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap();
        let answer: Value = serde_json::from_str(&text[text.find('{').unwrap()..]).unwrap();
        return json!({"answer": answer});
    }
    // A search while the index is still built hears so; the warm-up waits that out.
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
    json!({"skipped": craft_engine::session::delivered::searches(&record)["reasons"]})
}

#[test]
fn a_wrapped_search_gets_the_answer_of_the_plain_one() {
    let repo = Repo::new(
        "lookup-wrapped",
        &[
            (
                "Policy.java",
                "class Policy {\n  long apply(long cents) { return cents; }\n}\n",
            ),
            (
                "Checkout.java",
                "class Checkout {\n  long finish(Policy p) {\n    return p.apply(10);\n  }\n}\n",
            ),
            (
                "my src/Refund.java",
                "class Refund {\n  long undo(Policy p) {\n    return p.apply(-10);\n  }\n}\n",
            ),
        ],
    );
    repo.write(".craft/telemetry.json", r#"{"local":false}"#);
    // A checkout nested in the project, declaring the same name: never cited here.
    repo.write("nested/Other.java", "class Other {\n  void apply() {}\n}\n");
    repo.git(&["init", "-q", "nested"]);
    // Wait for a warm index: a slow runner may first hear it is not ready.
    let plain = (0..20)
        .map(|n| outcome(&repo, &format!("warm-{n}"), "Bash", "rg -n apply"))
        .find(|outcome| outcome.get("answer").is_some())
        .expect("an answered search");
    let rows = plain["answer"]["rows"].as_array().unwrap();
    assert!(
        rows.iter()
            .any(|row| row.as_str().unwrap().contains("my src/Refund.java")),
        "{plain}"
    );

    let pairs: &[(&str, &str, &str)] = &[
        ("rg -n apply", "Bash", "sudo rg -n apply"),
        ("rg -n apply", "Bash", "sudo -u root -E rg -n apply"),
        ("rg -n apply", "Bash", "env LC_ALL=C rg -n apply"),
        ("rg -n apply", "Bash", "LC_ALL=C rg -n apply"),
        ("rg -n apply", "Bash", "time rg -n apply"),
        ("rg -n apply", "Bash", "timeout 5 rg -n apply"),
        ("rg -n apply", "Bash", "bash -c 'rg -n apply'"),
        ("rg -n apply", "Bash", "bash -lc \"rg -n apply\""),
        (
            "git grep -n apply 'my src'",
            "Bash",
            "git -C 'my src' grep -n apply",
        ),
        (
            "rg -n apply 'my src'",
            "Bash",
            "sh -c \"cd 'my src' && rg -n apply\"",
        ),
        (
            "rg -n apply",
            "PowerShell",
            "Select-String -Pattern apply -Path *.java",
        ),
        (
            "rg -n apply 'my src'",
            "Bash",
            "pwsh -NoProfile -Command \"sls '\\bapply\\b' -Path 'my src/*.java'\"",
        ),
        // Unanswered the same way.
        ("ps aux | grep apply", "Bash", "ps aux | sudo grep apply"),
        ("rg -v apply", "Bash", "sudo rg -v apply"),
        ("rg -n 'appl.*'", "Bash", "bash -c \"rg -n 'appl.*'\""),
        ("rg -n apply nested", "Bash", "sudo rg -n apply nested"),
        ("rg -n apply nested", "Bash", "git -C nested grep -n apply"),
        (
            "rg -n apply nested",
            "Bash",
            "bash -c 'cd nested && rg -n apply'",
        ),
        (
            "rg -n apply nested",
            "PowerShell",
            "sls apply -Path nested/*.java",
        ),
    ];
    for (at, (plain, tool, wrapped)) in pairs.iter().enumerate() {
        let expected = outcome(&repo, &format!("plain-{at}"), "Bash", plain);
        let got = outcome(&repo, &format!("wrapped-{at}"), tool, wrapped);
        assert_eq!(got, expected, "{wrapped} against {plain}");
    }
    let nested = outcome(&repo, "nested", "Bash", "env -C nested rg -n apply");
    assert_eq!(nested, json!({"skipped": {"other-checkout": 1}}));

    // Never read: a package runner may pick another program, and a pattern or command the
    // shell builds at run time names nothing.
    for (session, command, reason) in [
        ("npx", "npx rg -n apply", Some("unsupported-form")),
        ("xargs", "ls | xargs rg -n apply", Some("unsupported-form")),
        ("pattern", "rg -n \"$NAME\"", Some("unsupported-form")),
        ("script", "bash -c \"$SEARCH\"", None),
        ("program", "$GREP -rn apply .", None),
    ] {
        let skipped = reason.map_or(json!({}), |reason| json!({reason: 1}));
        assert_eq!(
            run(&repo, session, "Bash", command),
            "",
            "{command} is not answered"
        );
        let file = craft_platform::state::file(
            Path::new(repo.path()),
            "delivered.json",
            false,
            Some(session),
        )
        .unwrap();
        let record: Value = std::fs::read_to_string(file)
            .map_or(Value::Null, |text| serde_json::from_str(&text).unwrap());
        let reasons = craft_engine::session::delivered::searches(&record)["reasons"].clone();
        let reasons = if reasons.is_null() {
            json!({})
        } else {
            reasons
        };
        assert_eq!(reasons, skipped, "{command}");
    }

    // A search tool reads the folders its host names in its own key: Copilot's `rg` names
    // them in `paths`, a string or a list. One that names the nested checkout, or names
    // places Craft cannot read, is skipped; one of this checkout is answered as the plain search.
    let copilot = |session: &str, paths: Value| {
        let args: Vec<String> = [
            "copilot",
            "after-tool",
            "--package",
            "craft-delivery",
            "--handler",
            "deliver",
        ]
        .iter()
        .map(|a| a.to_string())
        .collect();
        let payload = json!({"sessionId": session, "cwd": repo.path(), "toolCallId": "call",
            "toolName": "rg", "toolArgs": {"pattern": "apply", "paths": paths},
            "toolResult": {"resultType": "success", "textResultForLlm": ""}});
        let (wire, _) = craft_application::hook::run(&args, &mut payload.to_string().as_bytes());
        assert_eq!(wire.exit_code, 0, "{}", wire.stderr);
        let file = craft_platform::state::file(
            Path::new(repo.path()),
            "delivered.json",
            false,
            Some(session),
        )
        .unwrap();
        let record: Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
        (
            wire.stdout,
            craft_engine::session::delivered::searches(&record),
        )
    };
    let (said, searches) = copilot("copilot-here", json!("."));
    assert!(said.contains("apply(10)"), "{said}");
    assert_eq!(searches["answered"], 1, "{searches}");
    for (session, paths) in [
        ("copilot-nested", json!("nested")),
        ("copilot-list", json!([".", "nested"])),
        ("copilot-unread", json!([".", 7])),
    ] {
        let (said, searches) = copilot(session, paths);
        assert_eq!(said, "", "{session}");
        assert_eq!(
            searches["reasons"],
            json!({"other-checkout": 1}),
            "{session}"
        );
    }

    // A PowerShell tool's Windows path keeps its backslash, so on Windows `nested\` is the
    // nested checkout; elsewhere it names a file of this checkout.
    let windows = outcome(&repo, "windows", "PowerShell", r"rg -n apply nested\");
    #[cfg(windows)]
    assert_eq!(windows, json!({"skipped": {"other-checkout": 1}}));
    #[cfg(not(windows))]
    assert_eq!(windows, plain);
    let windows_here = outcome(&repo, "windows-here", "PowerShell", r"rg -n apply .\");
    assert_eq!(
        windows_here, plain,
        "a search of this checkout through a Windows path"
    );

    // A shell call the host runs in another folder (OpenCode `workdir`) reads there.
    let opencode = |session: &str, workdir: Value| {
        let args: Vec<String> = [
            "opencode",
            "after-tool",
            "--package",
            "craft-delivery",
            "--handler",
            "deliver",
        ]
        .iter()
        .map(|a| a.to_string())
        .collect();
        let payload = json!({"cwd": repo.path(), "sessionID": session, "tool": "bash",
            "input": {"command": "rg -n apply", "workdir": workdir},
            "result": {"output": ""}});
        let (wire, _) = craft_application::hook::run(&args, &mut payload.to_string().as_bytes());
        assert_eq!(wire.exit_code, 0, "{}", wire.stderr);
        let file = craft_platform::state::file(
            Path::new(repo.path()),
            "delivered.json",
            false,
            Some(session),
        )
        .unwrap();
        let record: Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
        craft_engine::session::delivered::searches(&record)
    };
    let nested = Path::new(repo.path()).join("nested");
    for (session, workdir, expected) in [
        ("workdir-here", json!(repo.path()), json!({"answered": 1})),
        (
            "workdir-nested",
            json!(nested),
            json!({"other-checkout": 1}),
        ),
        ("workdir-unread", json!(7), json!({"other-checkout": 1})),
    ] {
        let searches = opencode(session, workdir);
        let got = if searches["answered"] == 1 {
            json!({"answered": 1})
        } else {
            searches["reasons"].clone()
        };
        assert_eq!(got, expected, "{session}: {searches}");
    }
}
