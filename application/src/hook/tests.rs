use super::*;

/// Codex `apply_patch` passes the patch text (openai/codex
/// `core/src/tools/handlers/apply_patch.rs`); the files come from its headers.
#[test]
fn a_patch_edit_names_every_file_it_writes() {
    let patch = "*** Begin Patch\n*** Update File: src/a.rs\n@@\n-x\n+y\n*** Add File: docs/b.md\n+b\n*** Delete File: old.rs\n*** Update File: src/c.rs\n*** Move to: src/d.rs\n@@\n-x\n+y\n*** Update File: src/a.rs\n*** End Patch";
    let payload = json!({"session_id": "S", "cwd": "/r", "tool_name": "apply_patch",
        "tool_input": {"command": patch}});
    let event = normalize(&payload, "codex", "after-tool");
    assert_eq!(event["tool"], "edit");
    assert_eq!(event["file"], "src/a.rs");
    assert_eq!(
        event["files"],
        json!(["src/a.rs", "docs/b.md", "old.rs", "src/c.rs", "src/d.rs"])
    );
    // A path-carrying edit keeps its one file; text that is not a patch names none.
    let path = json!({"tool_name": "Edit", "tool_input": {"file_path": "x.rs", "command": patch}});
    let event = normalize(&path, "claude", "after-tool");
    assert_eq!(
        (event["file"].as_str(), event.get("files")),
        (Some("x.rs"), None)
    );
    let prose =
        json!({"tool_name": "apply_patch", "tool_input": {"command": "*** Update File: a.rs"}});
    assert!(
        normalize(&prose, "codex", "after-tool")
            .get("file")
            .is_none()
    );
    let many: String = (0..100)
        .map(|i| format!("*** Add File: f{i}.rs\n"))
        .collect();
    let many = json!({"tool_name": "apply_patch", "tool_input": {"command": format!("*** Begin Patch\n{many}")}});
    assert_eq!(
        normalize(&many, "codex", "after-tool")["files"]
            .as_array()
            .unwrap()
            .len(),
        PATCH_FILES
    );
}

/// Payloads released hosts sent to Craft's hooks in live sessions, one file per host.
const OBSERVED: [&str; 5] = [
    include_str!("../../../tests/fixtures/hosts/antigravity-observed.json"),
    include_str!("../../../tests/fixtures/hosts/claude-observed.json"),
    include_str!("../../../tests/fixtures/hosts/codex-observed.json"),
    include_str!("../../../tests/fixtures/hosts/copilot-observed.json"),
    include_str!("../../../tests/fixtures/hosts/opencode-observed.json"),
];

/// The delivery hook `craft hook <host> <lifecycle>` runs: it receives every fact.
fn delivery_hook(host: &str, lifecycle: &str) -> Hook {
    let args = [
        host,
        lifecycle,
        "--package",
        "craft-delivery",
        "--handler",
        "deliver",
    ];
    arguments(&args.map(String::from)).unwrap()
}

/// The facts `craft hook` hands the delivery handler for a payload a host wrote to its stdin.
fn delivered_facts(host: &str, lifecycle: &str, payload: &Value) -> Value {
    let hook = delivery_hook(host, lifecycle);
    let text = serde_json::to_string(payload).unwrap();
    let (payload, status, error) = read_payload(&mut text.as_bytes());
    assert_eq!((status, error), ("complete", None), "{host} {lifecycle}");
    let payload = host_payload(host, payload);
    assert!(!repeated_invocation(&hook, &payload), "{host} {lifecycle}");
    hook_facts(&hook, &payload, status)
}

/// Every observed payload, read as `craft hook` reads it, gives the facts recorded beside it:
/// the tool, its file or files, a shell call's command, the prompt, the session, a test run's
/// result and a continued stop. A fact the case leaves out must be absent or empty.
#[test]
fn observed_host_payloads_give_their_recorded_facts() {
    for text in OBSERVED {
        let observed: Value = serde_json::from_str(text).unwrap();
        let host = observed["host"].as_str().unwrap();
        let cases = observed["cases"].as_array().unwrap();
        assert!(!cases.is_empty(), "{host}");
        for case in cases {
            let id = format!("{host} {}", case["id"].as_str().unwrap());
            let lifecycle = case["lifecycle"].as_str().unwrap();
            let facts = delivered_facts(host, lifecycle, &case["payload"]);
            let expect = &case["expect"];
            assert_eq!(facts["tool"], expect["tool"], "{id}");
            assert_eq!(facts["session"], expect["session"], "{id} session");
            assert_eq!(facts["cwd"], "/work/shop", "{id} cwd");
            let file = expect.get("file").cloned().unwrap_or(Value::Null);
            assert_eq!(facts["file"], file, "{id} file");
            let prompt = expect.get("prompt").cloned().unwrap_or(json!(""));
            assert_eq!(facts["prompt"], prompt, "{id} prompt");
            // A command reaches the handler for a shell call only, never a patch edit's text.
            for key in ["files", "command", "stopActive"] {
                assert_eq!(facts.get(key), expect.get(key), "{id} {key}");
            }
            // A content search's pattern and the places it reads, in each host's own keys.
            for key in ["pattern", "searchPaths"] {
                let fact = facts.get(key).filter(|value| !value.is_null());
                assert_eq!(fact, expect.get(key), "{id} {key}");
            }
            // The handler takes the whole verdict; the case records its result.
            let run = facts.get("testRun").map(|run| {
                assert!(run.is_object(), "{id} testRun");
                &run["result"]
            });
            assert_eq!(run, expect.get("testRun"), "{id} testRun");
            // A tool call's id reaches the handler, so an event sent twice counts once.
            let call = ["tool_use_id", "toolCallId"]
                .iter()
                .find_map(|key| case["payload"].get(*key));
            assert_eq!(facts.get("call"), call, "{id} call");
        }
    }
}

/// A turn end the host is already continuing for a hook reaches the handler as `stopActive`;
/// no recorded session continued one, so each host's own field is given here.
#[test]
fn a_continued_turn_end_reaches_the_handler_on_every_host() {
    for (host, field, value) in [
        ("claude", "stop_hook_active", json!(true)),
        ("codex", "stop_hook_active", json!(true)),
        ("copilot", "stop_hook_active", json!(true)),
        ("gemini", "stop_hook_active", json!(true)),
        ("antigravity", "continuationActive", json!(true)),
        ("cursor", "loop_count", json!(1)),
        ("opencode", "continued", json!(true)),
    ] {
        let mut payload = json!({"cwd": "/work/shop", "sessionID": "S", "session_id": "S"});
        payload[field] = value;
        let facts = delivered_facts(host, "turn-end", &payload);
        assert_eq!(facts["stopActive"], true, "{host}");
        payload.as_object_mut().unwrap().remove(field);
        let facts = delivered_facts(host, "turn-end", &payload);
        assert!(facts.get("stopActive").is_none(), "{host}");
    }
}

/// The frozen host corpus: payload normalization and wire serialization per host.
#[test]
fn frozen_host_contracts() {
    let corpus: Value = serde_json::from_str(include_str!(
        "../../../tests/fixtures/runtime/host-contracts.json"
    ))
    .unwrap();
    for case in corpus["cases"].as_array().unwrap() {
        let host = case["host"].as_str().unwrap();
        let lifecycle = case["definition"]["event"].as_str().unwrap();
        let actual = if case["operation"] == "normalize" {
            normalize(&case["input"], host, lifecycle)
        } else {
            let wire = serialize(&case["input"], host, lifecycle);
            json!({"output": wire.stdout, "error": wire.stderr, "exitCode": wire.exit_code})
        };
        assert_eq!(
            actual.to_string(),
            case["response"].to_string(),
            "{}",
            case["id"]
        );
    }
}

/// Structured contexts rendered as hosts receive them, incl. truncation.
#[test]
fn frozen_context_rendering() {
    let corpus: Value = serde_json::from_str(include_str!(
        "../../../tests/fixtures/runtime/render-contracts.json"
    ))
    .unwrap();
    let mut different = Vec::new();
    // JavaScript renders an absent `data` as "undefined"; JSON input cannot omit it
    // into anything but null, so those captured cases are unreachable.
    let reachable = |case: &&Value| {
        !case["id"]
            .as_str()
            .unwrap()
            .starts_with("services-missing:")
    };
    for case in corpus["render"]
        .as_array()
        .unwrap()
        .iter()
        .filter(reachable)
    {
        let actual = json!(render(&case["context"], case["host"].as_str().unwrap()));
        if actual != case["expected"] {
            different.push(format!("{} {actual} {}", case["id"], case["expected"]));
        }
    }
    for case in corpus["wire"].as_array().unwrap().iter().filter(reachable) {
        let wire = serialize(
            &case["result"],
            case["host"].as_str().unwrap(),
            case["event"].as_str().unwrap(),
        );
        let actual =
            json!({"output": wire.stdout, "error": wire.stderr, "exitCode": wire.exit_code});
        if actual != case["expected"] {
            different.push(format!("{} {actual} {}", case["id"], case["expected"]));
        }
    }
    assert!(different.is_empty(), "{}", different.join("\n"));
}

/// A session start that would pass the host's ceiling keeps who the session is and the
/// task it resumes, leaves out whole lists of what earlier sessions left and says which.
#[test]
fn a_context_over_the_ceiling_loses_whole_low_priority_pieces() {
    let list = |name: &str| json!([{"name": name, "notes": "n".repeat(3_500)}]);
    let result = json!({"decision": "allow",
        "session": {"id": "S1", "task": "T1", "handoff": list("handoff"),
            "planning": list("planning"), "plans": list("plans")},
        "context": {"kind": "resume", "data": {"task": "T1", "next": "r".repeat(2_000)}}});
    for host in ["claude", "codex", "copilot", "cursor", "gemini"] {
        let shaped = shaped(&result, host, "session-start");
        let ceiling = ceiling(host, None);
        assert!(
            ceiling.unit.measure(&shaped.context) <= ceiling.bytes,
            "{host}"
        );
        assert_eq!(
            shaped.dropped,
            [
                "unfinished tasks of earlier sessions",
                "planning evidence of earlier sessions"
            ],
            "{host}"
        );
        assert_eq!(
            shaped.kept,
            ["session identity", "open work plans", RESUME],
            "{host}"
        );
        assert!(
            shaped
                .context
                .starts_with("Craft session (pass as --session")
        );
        assert!(shaped.context.ends_with(
            "[Craft left out, to stay within the host's hook output limit: unfinished tasks of earlier sessions, planning evidence of earlier sessions]"
        ));
        // The wire carries exactly this text, and the same bytes every time.
        let wire = serialize(&result, host, "session-start").stdout;
        assert!(wire.contains("Craft left out") && !wire.contains("[truncated"));
        assert_eq!(wire, serialize(&result, host, "session-start").stdout);
    }
    // Within the ceiling nothing is left out or added.
    let small = json!({"decision": "allow", "session": {"id": "S1", "task": null,
        "plans": [{"name": "p"}]}});
    let shaped = shaped(&small, "claude", "session-start");
    assert!(shaped.dropped.is_empty() && !shaped.context.contains("left out"));
}

/// The summary line reaches the user as the host's own message field, only at an event
/// where the host shows one, and never beside a held stop.
#[test]
fn the_session_summary_is_a_user_message_where_the_host_shows_one() {
    let result = json!({"decision": "allow", "notice": "Craft this session: 1 lookup"});
    for host in ["claude", "codex", "gemini"] {
        let wire = serialize(&result, host, "turn-end").stdout;
        assert_eq!(
            wire, "{\"systemMessage\":\"Craft this session: 1 lookup\"}\n",
            "{host}"
        );
    }
    for host in ["cursor", "copilot", "jetbrains"] {
        assert_eq!(serialize(&result, host, "turn-end").stdout, "", "{host}");
    }
    assert_eq!(serialize(&result, "claude", "after-tool").stdout, "");
    // Beside a held stop the user is shown the stop's list, not the summary.
    let held = json!({"decision": "allow", "notice": "n", "stop": {"findings": [{"rule": "r"}]}});
    let shown: Value =
        serde_json::from_str(&serialize(&held, "claude", "turn-end").stdout).unwrap();
    assert!(
        shown["systemMessage"]
            .as_str()
            .unwrap()
            .starts_with("Craft stop review"),
        "{shown}"
    );
}

/// Delegated standards reach a host-started subagent only where its start event takes
/// context; the answer never blocks the start.
#[test]
fn delegated_standards_answer_the_subagent_start_in_each_host_wire() {
    let result = json!({"decision": "allow", "delegation": {"intent": "story", "standards": [{"id": "stories"}]}});
    let output = |host: &str| -> Value {
        let wire = serialize(&result, host, "agent-start");
        serde_json::from_str(&wire.stdout).unwrap_or(Value::Null)
    };
    for host in ["claude", "codex"] {
        let answer = &output(host)["hookSpecificOutput"];
        assert_eq!(answer["hookEventName"], "SubagentStart");
        let context = answer["additionalContext"].as_str().unwrap();
        assert!(context.contains("\"stories\"") && context.contains("delegated from"));
        assert!(answer.get("permissionDecision").is_none());
    }
    assert!(
        output("copilot")["additionalContext"]
            .as_str()
            .unwrap()
            .contains("\"stories\"")
    );
    for host in ["cursor", "gemini", "jetbrains"] {
        assert_eq!(serialize(&result, host, "agent-start").stdout, "");
    }
}

/// A stop summary holds the stop in each host's own words, only where it can continue.
#[test]
fn a_stop_summary_holds_the_stop_where_the_host_continues() {
    let result = json!({"decision": "allow", "stop": {"findings": [{"rule": "todo-marker"}]}});
    let reason = |output: &Value, field: &str| {
        output[field]
            .as_str()
            .unwrap()
            .starts_with("Craft stop review")
    };
    for host in ["codex", "copilot"] {
        let wire = serialize(&result, host, "turn-end");
        let output: Value = serde_json::from_str(&wire.stdout).unwrap();
        assert_eq!(output["decision"], "block", "{host}");
        assert!(reason(&output, "reason"), "{host}");
    }
    // Claude continues the turn from feedback without labelling it a hook error.
    let claude: Value =
        serde_json::from_str(&serialize(&result, "claude", "turn-end").stdout).unwrap();
    assert!(claude.get("decision").is_none(), "{claude}");
    assert_eq!(claude["hookSpecificOutput"]["hookEventName"], "Stop");
    assert!(reason(&claude["hookSpecificOutput"], "additionalContext"));
    // Context reaches only the model: the user sees the same list as the hook's message.
    assert_eq!(
        claude["systemMessage"],
        claude["hookSpecificOutput"]["additionalContext"]
    );
    let gemini: Value =
        serde_json::from_str(&serialize(&result, "gemini", "turn-end").stdout).unwrap();
    assert_eq!(gemini["decision"], "deny");
    assert!(reason(&gemini, "reason"));
    let cursor: Value =
        serde_json::from_str(&serialize(&result, "cursor", "turn-end").stdout).unwrap();
    assert!(reason(&cursor, "followup_message"));
    // No stop event, or another event: nothing to hold.
    assert_eq!(serialize(&result, "jetbrains", "turn-end").stdout, "");
    assert_eq!(serialize(&result, "claude", "after-tool").stdout, "");
    assert_eq!(
        serialize(&json!({"decision": "allow"}), "claude", "turn-end").stdout,
        ""
    );
}

/// The held stop reads as a short list: one line per finding and per review item, its
/// place, rule and what to check; no JSON.
#[test]
fn a_stop_summary_reads_as_one_line_per_item() {
    let summary = json!({
        "findings": [
            {"file": "src/a.rs", "line": 4, "rule": "todo-marker", "message": "TODO added"},
            {"file": "CHANGELOG.md", "rule": "unreleased-section", "standard": "changelog",
             "message": "no Unreleased section"},
            {"file": "web/a.ts", "line": 3, "rule": "no-axios", "standard": "no-axios",
             "severity": "error", "message": "Use web/net"}],
        "more": 2,
        "review": [
            {"id": "changelog-line", "level": "review", "summary": "Add a line.",
             "checklist": ["Observable change has a line", "Merged facts only"]},
            {"id": "module-map", "level": "review", "file": "docs/adr/0002.md",
             "checklist": ["Map and ADR change together"],
             "run": {"command": "npm", "args": ["run", "architecture"]}}]
    });
    let text = stop_line(&summary);
    let lines: Vec<&str> = text.lines().collect();
    assert!(lines[0].starts_with("Craft stop review, 7 items"), "{text}");
    assert_eq!(
        &lines[1..7],
        [
            "- src/a.rs:4 todo-marker: TODO added",
            "- CHANGELOG.md changelog unreleased-section: no Unreleased section",
            "- web/a.ts:3 no-axios (error): Use web/net",
            "- 2 more findings not listed",
            "- changelog-line: Add a line. — Observable change has a line; Merged facts only",
            "- module-map: Map and ADR change together; run `npm run architecture` (see docs/adr/0002.md)",
        ]
    );
    assert!(lines[7].starts_with("Address each"));
    assert!(!text.contains('{'), "{text}");
    let one = stop_line(&json!({"review": [{"id": "r", "summary": "s"}]}));
    assert!(one.starts_with("Craft stop review, 1 item "), "{one}");
}

/// Every answer shape, at every event a host maps, uses only the output fields that
/// host documents for that event: a field it ignores is lost, one it rejects breaks the
/// hook (Cursor refuses an answer outside its schema).
#[test]
fn every_answer_uses_only_fields_its_host_documents() {
    let documented: Value = serde_json::from_str(include_str!(
        "../../../tests/fixtures/runtime/host-response-fields.json"
    ))
    .unwrap();
    let hosts: Value = serde_json::from_str(HOSTS).unwrap();
    let results = [
        json!({"decision": "allow"}),
        json!({"decision": "allow", "context": {"kind": "routing", "skills": ["s"]}}),
        json!({"decision": "deny", "reason": "R", "context": {"kind": "answer"}}),
        json!({"decision": "deny", "rule": "read-secret-file", "reason": "R", "ask": "A"}),
        json!({"decision": "allow", "notice": "N", "standards": {"findings": []}}),
        json!({"decision": "allow", "notice": "N"}),
        json!({"decision": "allow", "notice": "N", "stop": {"findings": [{"rule": "r"}]}}),
        json!({"decision": "allow", "delegation": {"intent": "story", "standards": []}}),
        json!({"decision": "allow", "session": {"id": "s", "task": null}}),
    ];
    let mut checked = 0;
    for (host, table) in hosts.as_object().unwrap() {
        let Some(events) = table["events"].as_object().filter(|e| !e.is_empty()) else {
            continue;
        };
        for (lifecycle, mapping) in events {
            let name = mapping["name"].as_str().unwrap();
            let allowed = &documented["hosts"][host][name];
            assert!(allowed.is_object(), "{host} {name}: no documented fields");
            let listed = |field: &str| -> Vec<&str> {
                allowed[field]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|f| f.as_str().unwrap())
                    .collect()
            };
            for result in &results {
                let wire = serialize(result, host, lifecycle);
                if wire.stdout.is_empty() {
                    continue;
                }
                let output: Value = serde_json::from_str(&wire.stdout).unwrap();
                let label = format!("{host} {lifecycle} {result}: {output}");
                for field in output.as_object().unwrap().keys() {
                    assert!(listed("fields").contains(&field.as_str()), "{label}");
                }
                if let Some(nested) = output.get("hookSpecificOutput") {
                    assert_eq!(nested["hookEventName"], name, "{label}");
                    for field in nested.as_object().unwrap().keys() {
                        assert!(
                            listed("hookSpecificOutput").contains(&field.as_str()),
                            "{label}"
                        );
                    }
                }
                checked += 1;
            }
        }
    }
    assert!(checked > 40, "{checked}");
}

#[test]
fn a_continued_stop_is_marked_active() {
    let active = |payload: Value| normalize(&payload, "claude", "turn-end")["stopActive"] == true;
    assert!(active(json!({"stop_hook_active": true})));
    assert!(active(json!({"loop_count": 1})));
    assert!(!active(json!({"stop_hook_active": false, "loop_count": 0})));
    assert!(!active(json!({})));
}

#[test]
fn lone_surrogate_escapes_become_replacement_characters() {
    let parse = |text: &str| serde_json::from_str::<Value>(&repair_surrogates(text)).unwrap();
    assert_eq!(parse(r#""a\ud800b""#), json!("a\u{fffd}b"));
    assert_eq!(parse(r#""\udc00""#), json!("\u{fffd}"));
    assert_eq!(parse(r#""\ud83d\ude00""#), json!("\u{1f600}"));
    // An escaped backslash starts no escape sequence.
    assert_eq!(parse(r#""\\ud800""#), json!("\\ud800"));
    assert_eq!(
        parse(r#"{"k":"\ud800\ud800"}"#),
        json!({"k": "\u{fffd}\u{fffd}"})
    );
}

/// Text whose JSON form is much longer than itself, text of multibyte characters, and a mix of
/// both, each cut at the ceiling: what is written to the host holds the unit its table names.
#[test]
fn the_bytes_written_to_a_host_hold_its_ceiling() {
    const CEILING: usize = 9_000;
    let table: Value = serde_json::from_str(HOSTS).unwrap();
    let corpus = [
        ("plain", "x"),
        ("escapes", "\"\\\n\t\r"),
        ("control", "\u{1}\u{1f}\u{0}"),
        ("multibyte", "\u{e9}\u{4e16}\u{1f642}"),
        ("mix", "a\"\u{1f642}\n\u{1}\u{4e16}\\"),
    ];
    let mut checked = 0;
    for (host, entry) in table.as_object().unwrap() {
        assert_eq!(entry["contextBytes"], CEILING, "{host}");
        let counts = entry["contextUnit"]["counts"].as_str().unwrap();
        assert!(["text", "payload"].contains(&counts), "{host}");
        for (lifecycle, mapping) in entry["events"].as_object().unwrap() {
            for (name, unit) in corpus {
                let long = unit.repeat(CEILING + 1);
                let notice = "\"n\"\n".repeat(20);
                let result = if mapping["context"] == true {
                    json!({"decision": "allow", "notice": notice, "context": long})
                } else if mapping["continue"] == true {
                    json!({"decision": "allow", "notice": notice,
                        "stop": {"findings": [{"rule": "todo-marker", "file": long}]}})
                } else {
                    continue;
                };
                let at = format!("{host} {lifecycle} {name}");
                let written = serialize(&result, host, lifecycle).stdout;
                let shaped = shaped(&result, host, lifecycle);
                let text = shaped.stop.unwrap_or(shaped.context);
                assert!(text.contains("[truncated"), "{at}");
                let answer: Value = serde_json::from_str(&written).unwrap();
                assert!(holds(&answer, &text), "{at}: {answer}");
                let used = if counts == "text" {
                    text.len()
                } else {
                    written.len()
                };
                // Under the ceiling, and not far under it: the room is used.
                assert!((CEILING - 300..=CEILING).contains(&used), "{at}: {used}");
                checked += 1;
            }
        }
    }
    assert!(checked > 100, "{checked}");
}

/// Whether some string in `answer` is exactly `text`.
fn holds(answer: &Value, text: &str) -> bool {
    match answer {
        Value::String(found) => found == text,
        Value::Array(items) => items.iter().any(|item| holds(item, text)),
        Value::Object(fields) => fields.values().any(|item| holds(item, text)),
        _ => false,
    }
}

/// Context held over several tool calls is written at the next model call under the same ceiling.
#[test]
fn held_context_is_written_within_the_ceiling() {
    let root = std::env::temp_dir().join(format!("craft-held-ceiling-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join(".git")).unwrap();
    let root = std::fs::canonicalize(root).unwrap();
    for found in ["\u{1f642}\"\n".repeat(700), "\\\u{1}".repeat(900)] {
        next_call::hold(&root, "S-1", &found).unwrap();
    }
    let args = [
        "antigravity",
        "before-prompt",
        "--package",
        "craft-delivery",
        "--handler",
        "deliver",
    ];
    let payload = json!({"invocationNum": 1, "conversationId": "S-1", "cwd": root,
        "workspacePaths": [root]});
    let (wire, _) = run(&args.map(String::from), &mut payload.to_string().as_bytes());
    assert!(wire.stdout.contains("\\\\\\u0001"), "{}", wire.stdout);
    assert!(wire.stdout.len() <= 9_000, "{}", wire.stdout.len());
    let _ = std::fs::remove_dir_all(&root);
}

/// A routing hint over the host's ceiling is cut from its end; the lookup answer it carries
/// comes before the standards a long project configuration adds, so the cut spares it.
#[test]
fn a_hint_over_the_ceiling_keeps_its_answer() {
    let standards: Vec<Value> = (0..60)
        .map(|n| json!({"id": format!("s{n}"), "level": "review", "summary": "x".repeat(200)}))
        .collect();
    let answer = json!({"question": "who calls apply", "rows": ["src/a.rs:3 in run: apply()"]});
    let result = json!({"decision": "allow", "context": {"kind": "routing", "data": {
        "intent": "investigate", "answer": answer, "standards": standards}}});
    // Cursor shows no context at a prompt.
    for host in ["claude", "codex", "copilot", "gemini"] {
        let shaped = shaped(&result, host, "before-prompt");
        let ceiling = ceiling(host, None);
        assert!(
            ceiling.unit.measure(&shaped.context) <= ceiling.bytes,
            "{host}"
        );
        assert!(
            shaped.context.contains("src/a.rs:3 in run: apply()"),
            "{host}: {}",
            shaped.context
        );
    }
}

#[test]
fn a_planned_delivery_names_the_hosts_own_agent_tool_only_where_the_table_does() {
    use craft_engine::ticket::Reviewer;
    assert_eq!(reviewer(Some("claude")), Reviewer::Separate("Agent".into()));
    for host in [
        Some("codex"),
        Some("cursor"),
        Some("copilot"),
        Some("gemini"),
        Some("jetbrains"),
        Some("agents"),
        Some("unknown"),
        None,
    ] {
        assert_eq!(reviewer(host), Reviewer::IfAvailable, "{host:?}");
    }
}

#[test]
fn antigravity_reads_a_failed_command_and_a_continued_stop() {
    let failed = json!({"toolCall": {"name": "run_command", "args": {"CommandLine": "cargo test"}},
        "error": "exit status 101", "cwd": "/work"});
    let verdict = test_run(&failed, "antigravity", "after-tool", "cargo test").unwrap();
    assert_eq!(verdict["result"], "failed", "{verdict}");
    let passed = json!({"toolCall": {"name": "run_command", "args": {"CommandLine": "cargo test"}},
        "error": "", "cwd": "/work"});
    assert!(test_run(&passed, "antigravity", "after-tool", "cargo test").is_none());
    let stop = |active| {
        normalize(
            &json!({"continuationActive": active}),
            "antigravity",
            "turn-end",
        )
    };
    assert_eq!(stop(true)["stopActive"], true);
    assert!(stop(false).get("stopActive").is_none());
}

/// Antigravity refuses a tool call whose hook answers `{}`; an empty answer keeps its own
/// permission flow. Other events take `{}` as nothing to add.
#[test]
fn antigravity_answers_in_its_own_wire() {
    let wire = |result: Value, lifecycle| serialize(&result, "antigravity", lifecycle).stdout;
    let parsed = |text: String| serde_json::from_str::<Value>(&text).unwrap();
    assert_eq!(wire(json!({"decision": "allow"}), "before-tool"), "");
    assert_eq!(
        parsed(wire(
            json!({"decision": "deny", "reason": "R"}),
            "before-tool"
        )),
        json!({"decision": "deny", "reason": "R"})
    );
    // A secret read is the person's to approve, past any earlier "always allow".
    assert_eq!(
        parsed(wire(
            json!({"decision": "deny", "rule": "read-secret-file", "reason": "R", "ask": "A"}),
            "before-tool"
        )),
        json!({"decision": "force_ask", "reason": "A"})
    );
    for lifecycle in ["after-tool", "before-prompt", "session-start", "turn-end"] {
        assert_eq!(
            wire(json!({"decision": "allow"}), lifecycle),
            "{}\n",
            "{lifecycle}"
        );
    }
    let session = parsed(wire(
        json!({"decision": "allow", "notice": "N", "session": {"id": "s", "task": null}}),
        "session-start",
    ));
    let message = &session["injectSteps"][0]["systemMessage"];
    assert!(
        message["systemMessage"]
            .as_str()
            .unwrap()
            .starts_with("Craft session"),
        "{session}"
    );
    assert_eq!(message["metadata"]["user_markdown"], "N");
    // A prompt hint has no notice for the user.
    let hint = parsed(wire(
        json!({"decision": "allow", "notice": "N", "context": {"kind": "routing", "skills": ["s"]}}),
        "before-prompt",
    ));
    assert!(
        hint["injectSteps"][0]["systemMessage"]
            .get("metadata")
            .is_none(),
        "{hint}"
    );
    let held = parsed(wire(
        json!({"decision": "allow", "stop": {"findings": [{"rule": "todo-marker"}]}}),
        "turn-end",
    ));
    assert_eq!(held["decision"], "continue");
    assert!(
        held["reason"]
            .as_str()
            .unwrap()
            .starts_with("Craft stop review")
    );
}

/// The prompt hook runs before every model call of a turn; only the first is the prompt.
#[test]
fn antigravity_answers_later_model_calls_of_a_prompt_without_deciding() {
    let args: Vec<String> = [
        "antigravity",
        "before-prompt",
        "--package",
        "craft-delivery",
        "--handler",
        "deliver",
        "--scope",
        "any",
    ]
    .map(String::from)
    .to_vec();
    let payload = json!({"invocationNum": 3, "lastUserInput": "fix it", "cwd": "/nonexistent"});
    let (wire, export) = run(&args, &mut payload.to_string().as_bytes());
    assert_eq!(wire.stdout, "{}\n");
    assert_eq!(wire.exit_code, 0);
    assert!(export.is_none());
}

/// Antigravity ignores a failing hook's exit status, so shell policy that could not read its
/// input refuses in the host's format instead.
#[test]
fn antigravity_refuses_shell_input_it_could_not_read() {
    let args: Vec<String> = [
        "antigravity",
        "before-tool",
        "--package",
        "craft-review",
        "--handler",
        "review-read-only",
        "--scope",
        "shell",
    ]
    .map(String::from)
    .to_vec();
    let command = format!("gh pr comment 1 --body {}", "x".repeat(MAX_INPUT));
    let payload = json!({"toolCall": {"name": "run_command", "args": {"CommandLine": command}},
        "cwd": std::env::temp_dir()});
    let (wire, _) = run(&args, &mut payload.to_string().as_bytes());
    assert_eq!(wire.exit_code, 0, "{}", wire.stderr);
    let output: Value = serde_json::from_str(&wire.stdout).unwrap();
    assert_eq!(output["decision"], "deny", "{output}");
    assert!(wire.stderr.contains("1 MiB"), "{}", wire.stderr);
}

#[test]
fn antigravity_judges_input_typed_into_a_running_command_as_shell() {
    let send = |action: &str, input: &str| {
        json!({"toolCall": {"name": "manage_task", "args": {"Action": action, "Input": input,
            "TaskId": "conversation/task-2"}}, "cwd": "/work/shop", "conversationId": "c"})
    };
    let typed = normalize(
        &send("send_input", "rm -rf ~\n"),
        "antigravity",
        "before-tool",
    );
    assert_eq!(
        (typed["tool"].clone(), typed["command"].clone()),
        (json!("shell"), json!("rm -rf ~\n"))
    );
    let status = normalize(&send("status", ""), "antigravity", "before-tool");
    assert_eq!(
        (status["tool"].clone(), status["command"].clone()),
        (json!("other"), json!(""))
    );
}

/// Craft's OpenCode plugin passes OpenCode's own plugin event: the tool call, its result and
/// the prompt read as they do on other hosts. A failed shell command still completes, with
/// its exit code in the result.
#[test]
fn opencode_events_read_as_tool_calls_prompts_and_runs() {
    let read =
        |event: Value, lifecycle| normalize(&opencode_payload(&event), "opencode", lifecycle);
    let edit = read(
        json!({"sessionID": "ses_1", "cwd": "/work", "tool": "edit",
            "input": {"path": "src/a.rs", "oldString": "a", "newString": "b"}}),
        "after-tool",
    );
    assert_eq!(
        (&edit["tool"], &edit["file"], &edit["session"], &edit["cwd"]),
        (
            &json!("edit"),
            &json!("src/a.rs"),
            &json!("ses_1"),
            &json!("/work")
        )
    );
    let shell = read(
        json!({"sessionID": "ses_1", "tool": "shell", "input": {"command": "cat .env"}}),
        "before-tool",
    );
    assert_eq!(
        (&shell["tool"], &shell["command"]),
        (&json!("shell"), &json!("cat .env"))
    );
    let prompt = read(
        json!({"sessionID": "ses_1", "prompt": {"text": "fix it", "files": []}}),
        "before-prompt",
    );
    assert_eq!(prompt["prompt"], "fix it");
    let failed = opencode_payload(&json!({"sessionID": "ses_1", "tool": "shell",
        "input": {"command": "cargo test"},
        "result": {"output": {"output": "test result: FAILED. 1 passed; 1 failed", "exitCode": 101},
            "metadata": {"exit": 101}}}));
    let verdict = test_run(&failed, "opencode", "after-tool", "cargo test").unwrap();
    assert_eq!(verdict["result"], "failed", "{verdict}");
    let stop = |continued| {
        read(
            json!({"sessionID": "ses_1", "continued": continued}),
            "turn-end",
        )
    };
    assert_eq!(stop(true)["stopActive"], true);
    assert!(stop(false).get("stopActive").is_none());
}

/// The plugin refuses a call on a denial, adds context where the event lets it reach the model
/// and continues a held stop with its reason.
#[test]
fn opencode_answers_in_the_plugins_wire() {
    let wire = |result: Value, lifecycle| serialize(&result, "opencode", lifecycle).stdout;
    let parsed = |text: String| serde_json::from_str::<Value>(&text).unwrap();
    assert_eq!(wire(json!({"decision": "allow"}), "before-tool"), "");
    assert_eq!(
        parsed(wire(
            json!({"decision": "deny", "reason": "R", "ask": "A"}),
            "before-tool"
        )),
        json!({"decision": "deny", "reason": "R"})
    );
    let session = parsed(wire(
        json!({"decision": "allow", "notice": "N", "session": {"id": "s", "task": null}}),
        "session-start",
    ));
    assert!(
        session["context"]
            .as_str()
            .unwrap()
            .starts_with("Craft session"),
        "{session}"
    );
    assert!(session.get("notice").is_none());
    let held = parsed(wire(
        json!({"decision": "allow", "stop": {"findings": [{"rule": "todo-marker"}]}}),
        "turn-end",
    ));
    assert_eq!(held["decision"], "continue");
    assert!(
        held["reason"]
            .as_str()
            .unwrap()
            .starts_with("Craft stop review")
    );
}

/// A decision that asks first goes to the user where the host's before-tool hook can ask, in
/// that host's own words, and is refused with the reason everywhere else.
#[test]
fn an_ask_reaches_the_user_only_where_the_host_can_ask() {
    let asked = json!({"decision": "deny", "outcome": "ask", "rule": "force-push",
        "reason": "R", "ask": "A"});
    let parsed =
        |host| serde_json::from_str::<Value>(&serialize(&asked, host, "before-tool").stdout);
    assert_eq!(
        parsed("copilot").unwrap(),
        json!({"permissionDecision": "ask", "permissionDecisionReason": "A"})
    );
    assert_eq!(
        parsed("claude").unwrap()["hookSpecificOutput"]["permissionDecision"],
        "ask"
    );
    assert_eq!(
        parsed("antigravity").unwrap(),
        json!({"decision": "force_ask", "reason": "A"})
    );
    for host in ["codex", "cursor", "gemini", "opencode"] {
        let output = serialize(&asked, host, "before-tool").stdout;
        assert!(
            output.contains("\"deny\"") && output.contains('R'),
            "{host}: {output}"
        );
        assert!(!output.contains("\"ask\""), "{host}: {output}");
        assert!(
            super::asked(&asked, host, "before-tool").is_none(),
            "{host}"
        );
    }
}

/// A change record's unmet steps are one stop item: each step with why it is unmet, and an
/// overstated completion said as such.
#[test]
fn a_stop_names_the_unmet_steps_of_the_change_record_as_one_item() {
    let summary = json!({"changeRecord": {"overstated": true, "more": 2, "steps": [
        {"id": "check:lint", "kind": "check", "state": "stale", "basis": "observed",
            "requiredBy": "standard:lint"},
        {"id": "criterion:ac-1", "kind": "criterion", "state": "unknown", "basis": "reported",
            "requiredBy": "contract"},
        {"id": "review:public-text", "kind": "review", "state": "missing", "basis": null,
            "requiredBy": "standard:public-text"}]}});
    let text = stop_line(&summary);
    assert!(text.contains("1 item"), "{text}");
    assert!(
        text.contains(
            "reported complete while 5 of the steps the project requires are not met: check:lint"
        ),
        "{text}"
    );
    assert!(
        text.contains(
            "check:lint, required by standard:lint: stale — it ran on an earlier revision"
        ),
        "{text}"
    );
    assert!(
        text.contains("criterion:ac-1, required by contract: unknown — reported by the agent"),
        "{text}"
    );
    assert!(
        text.contains("review:public-text, required by standard:public-text: missing — no review"),
        "{text}"
    );
    assert!(text.contains("and 2 more, listed by"), "{text}");
    assert!(text.contains("craft review-check --snapshot"), "{text}");
    assert!(change_record_lines(&Value::Null).is_empty());
}

#[test]
fn a_resume_withholds_only_whole_unchanged_start_sections() {
    let mut start = json!({
        "decision": "allow",
        "session": {"id": "S1", "task": null},
        "context": {"kind": "resume", "data": {"task": "t1"}},
    });
    let first = shaped(&start, "claude", "session-start");
    assert_eq!(
        first.sections.len(),
        1,
        "a task's records are no start section"
    );
    start["heldSections"] = first
        .sections
        .iter()
        .map(|(name, key)| ((*name).to_owned(), json!(key)))
        .collect::<serde_json::Map<_, _>>()
        .into();
    let again = shaped(&start, "claude", "session-start");
    assert_eq!(again.kept, vec![RESUME], "{}", again.context);
    // A section the ceiling leaves out or cuts did not reach the model.
    let long = json!({"decision": "allow", "session": {"id": "S1", "task": null,
        "plans": ["x".repeat(200_000)]}});
    let fitted = shaped(&long, "claude", "session-start");
    assert_eq!(fitted.dropped, vec!["open work plans"]);
    let sections: Vec<_> = fitted
        .sections
        .iter()
        .map(|(name, key)| (*name, key.is_some()))
        .collect();
    assert_eq!(
        sections,
        vec![("session identity", true), ("open work plans", false)]
    );
    let cut = json!({"decision": "allow", "session": {"id": "x".repeat(200_000), "task": null}});
    let cut = shaped(&cut, "claude", "session-start");
    assert!(cut.truncated && cut.sections.iter().all(|(_, key)| key.is_none()));
}
