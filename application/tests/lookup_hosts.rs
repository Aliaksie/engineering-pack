//! A search reaches the model's context with its answer on every host whose payloads were
//! recorded from a real session (`tests/fixtures/hosts/*-observed.json`), through the host's
//! shell tool and through its own content search tool where it has one: in the after-tool
//! hook's own output, or, where the host takes no context there, at its next model call.
mod support;
use serde_json::{Value, json};
use support::Repo;

const ANSWERED: &str = "Project Intelligence for the search just run";

/// The recorded case `id` of `host`, as a payload of `repo` in session `session`.
fn recorded(repo: &Repo, host: &str, id: &str, session: &str) -> Value {
    let file = format!(
        "{}/../tests/fixtures/hosts/{host}-observed.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let fixture: Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    let case = fixture["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["id"] == id)
        .unwrap_or_else(|| panic!("{host} has no case {id}"));
    let recorded_session = case["expect"]["session"].as_str().unwrap();
    // The path goes into JSON text: escaped, so a Windows path's backslashes stay valid.
    let path = serde_json::to_string(repo.path()).unwrap();
    let text = case["payload"]
        .to_string()
        .replace("/work/shop", &path[1..path.len() - 1])
        .replace(recorded_session, session);
    serde_json::from_str(&text).unwrap()
}

/// `payload` with its shell command replaced by `command`, where `host` records it.
fn with_command(host: &str, mut payload: Value, command: &str) -> Value {
    let pointer = match host {
        "claude" | "codex" => "/tool_input/command",
        "copilot" => "/toolArgs/command",
        "opencode" => "/input/command",
        "antigravity" => "/toolCall/args/CommandLine",
        _ => unreachable!("{host}"),
    };
    *payload.pointer_mut(pointer).unwrap() = json!(command);
    payload
}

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
    assert_eq!(wire.exit_code, 0, "{host} {lifecycle}: {}", wire.stderr);
    wire.stdout
}

#[test]
fn a_shell_search_is_answered_on_every_recorded_host() {
    let repo = Repo::new(
        "lookup-hosts",
        &[
            (
                "src/total.mjs",
                "export function computeTotal(items) {\n  return items.length;\n}\n",
            ),
            (
                "src/report.mjs",
                "import { computeTotal } from './total.mjs';\nexport const report = items => computeTotal(items);\n",
            ),
        ],
    );
    repo.write(".craft/telemetry.json", r#"{"local":false}"#);
    // Wait for a warm index: a slow runner may first hear it is not ready.
    let warm = (0..20).any(|n| {
        let payload = recorded(
            &repo,
            "claude",
            "after-tool-bash-test",
            &format!("warm-{n}"),
        );
        hook(
            "claude",
            "after-tool",
            &with_command("claude", payload, "rg -n computeTotal src"),
        )
        .contains(ANSWERED)
    });
    assert!(warm, "the index never answered");

    // The after-tool case each host recorded for a shell command, and where its answer lands.
    for (host, after, next_call) in [
        ("claude", "after-tool-bash-test", None),
        ("codex", "after-tool-exec-command", None),
        ("copilot", "after-tool-bash-test", None),
        ("opencode", "after-tool-shell-test", None),
        (
            "antigravity",
            "after-tool-run-command-search",
            Some("before-prompt"),
        ),
    ] {
        let session = format!("search-{host}");
        let payload = with_command(
            host,
            recorded(&repo, host, after, &session),
            "rg -n \"computeTotal\" src",
        );
        let said = hook(host, "after-tool", &payload);
        let delivered = match next_call {
            None => said,
            Some(case) => {
                assert!(!said.contains(ANSWERED), "{host} after-tool: {said}");
                // The model call after the tool's: a later invocation of the same turn.
                let mut next = recorded(&repo, host, case, &session);
                next["invocationNum"] = json!(1);
                hook(host, case, &next)
            }
        };
        assert!(delivered.contains(ANSWERED), "{host}: {delivered}");
        assert!(delivered.contains("src/total.mjs:1"), "{host}: {delivered}");
    }

    // Each host's own content search tool, as recorded: its pattern and the places it reads.
    for (host, case, input) in [
        ("claude", "after-tool-grep-path", "/tool_input"),
        ("copilot", "after-tool-rg-paths", "/toolArgs"),
        ("opencode", "after-tool-grep-path", "/input"),
    ] {
        let mut payload = recorded(&repo, host, case, &format!("tool-{host}"));
        payload.pointer_mut(input).unwrap()["pattern"] = json!("computeTotal");
        let said = hook(host, "after-tool", &payload);
        assert!(said.contains(ANSWERED), "{host} {case}: {said}");
        assert!(said.contains("src/total.mjs:1"), "{host} {case}: {said}");
    }
}
