use super::*;

const DAY: i64 = 86_400_000;

fn record(name: &str, at: &str, session: Option<&str>, extra: Value) -> Value {
    let scope = if session.is_some() {
        "session"
    } else {
        "invocation"
    };
    let mut record = json!({
        "schemaVersion": 1, "name": name, "kind": "operation", "timestamp": at,
        "sessionId": session.unwrap_or(&"c".repeat(32)), "traceId": "b".repeat(32),
        "operationId": "1234abcd-1234-4abc-8abc-000000000001", "packVersion": "0.0.12",
        "attributes": { "identityScope": scope }, "outcome": "success",
    });
    for (key, value) in extra.as_object().unwrap() {
        if key == "attributes" {
            for (k, v) in value.as_object().unwrap() {
                record["attributes"][k] = v.clone();
            }
        } else {
            record[key] = value.clone();
        }
    }
    record
}

fn op(n: u32) -> String {
    format!("1234abcd-1234-4abc-8abc-{n:012}")
}

#[test]
fn rotated_events_fold_by_session_or_day_with_failures_hooks_and_lookups() {
    let a = "a".repeat(32);
    let at = "2026-12-10T10:00:00.000Z";
    let records = [
        record("host.hook", at, Some(&a), json!({ "durationMs": 40 })),
        record(
            "host.hook",
            "2026-12-10T11:00:00.000Z",
            Some(&a),
            json!({ "durationMs": 900 }),
        ),
        record(
            "guidance.selected",
            at,
            Some(&a),
            json!({ "attributes": { "skill": "craft-delivery:apply-change" } }),
        ),
        record(
            "cli.command",
            at,
            Some(&a),
            json!({ "operationId": op(2),
            "attributes": { "command": "locate" } }),
        ),
        // The locate's own search is part of it; a discovery outside it is its own lookup.
        record(
            "discovery.completed",
            at,
            Some(&a),
            json!({ "operationId": op(3), "parentOperationId": op(2) }),
        ),
        record(
            "discovery.completed",
            at,
            Some(&a),
            json!({ "operationId": op(4) }),
        ),
        record(
            "cli.command",
            at,
            Some(&a),
            json!({ "outcome": "failure", "reasonCode": "INVALID_INPUT",
            "attributes": { "command": "plan-update", "failedAt": "options" } }),
        ),
        // No session: summarized under its UTC day.
        record(
            "cli.command",
            "2026-12-11T09:00:00.000Z",
            None,
            json!({ "outcome": "failure",
            "reasonCode": "INVALID_INPUT", "attributes": { "command": "unknown", "failedAt": "command" } }),
        ),
        json!({ "schemaVersion": 1, "name": "nope" }),
    ];
    let entries = summarize(&records);
    assert_eq!(entries.len(), 2);
    let session = &entries[0];
    assert_eq!(session["session"], a);
    assert_eq!(
        (session["first"].as_str(), session["last"].as_str()),
        (Some(at), Some("2026-12-10T11:00:00.000Z"))
    );
    assert_eq!(session["events"], 7);
    assert_eq!(
        session["hooks"],
        json!({ "count": 2, "totalMs": 940, "maxMs": 900 })
    );
    assert_eq!(
        session["guidance"],
        json!({ "craft-delivery:apply-change": 1 })
    );
    assert_eq!(
        (session["locates"].as_i64(), session["discoveries"].as_i64()),
        (Some(1), Some(1))
    );
    assert_eq!(
        session["failures"],
        json!([{ "event": "cli.command", "command": "plan-update", "reason": "INVALID_INPUT", "count": 1 }])
    );
    assert_eq!(entries[1]["day"], "2026-12-11");
    assert_eq!(entries[1]["failures"][0]["command"], "unknown");
    let state = fold(
        &empty(),
        &records,
        timestamp::parse(at).unwrap(),
        Policy::default(),
    );
    assert_eq!(validate(&state), Ok(()));
}

#[test]
fn a_session_folded_twice_sums_without_counting_an_event_twice() {
    let a = "a".repeat(32);
    let now = timestamp::parse("2026-12-12T00:00:00.000Z").unwrap();
    let first = [record(
        "host.hook",
        "2026-12-10T10:00:00.000Z",
        Some(&a),
        json!({ "durationMs": 5 }),
    )];
    let second = [record(
        "host.hook",
        "2026-12-11T10:00:00.000Z",
        Some(&a),
        json!({ "durationMs": 7 }),
    )];
    let state = fold(
        &fold(&empty(), &first, now, Policy::default()),
        &second,
        now,
        Policy::default(),
    );
    let entry = session(&state, &a).unwrap();
    assert_eq!(entry["events"], 2);
    assert_eq!(
        entry["hooks"],
        json!({ "count": 2, "totalMs": 12, "maxMs": 7 })
    );
    assert_eq!(entry["first"], "2026-12-10T10:00:00.000Z");
    assert_eq!(entry["last"], "2026-12-11T10:00:00.000Z");
}

#[test]
fn retention_drops_old_entries_then_the_oldest_past_the_count_and_remembers_them() {
    let now = timestamp::parse("2026-12-31T00:00:00.000Z").unwrap();
    let records: Vec<Value> = (0..5)
        .map(|i| {
            let id = format!("{i}").repeat(32);
            let at = timestamp::format(now - (i * 20 + 1) * DAY);
            record("routing.completed", &at, Some(&id), json!({}))
        })
        .collect();
    // 1, 21, 41, 61 and 81 days old: the default keeps the first two.
    let state = fold(&empty(), &records, now, Policy::default());
    assert_eq!(state["entries"].as_array().unwrap().len(), 2);
    assert_eq!(state["evicted"]["entries"], 3);
    assert_eq!(
        state["evicted"]["through"],
        timestamp::format(now - 41 * DAY)
    );
    let one = fold(
        &state,
        &[],
        now,
        Policy {
            days: 365,
            entries: 1,
        },
    );
    assert_eq!(one["entries"][0]["session"], "0".repeat(32));
    assert_eq!(one["evicted"]["entries"], 4);
    // The byte cap holds whatever the configured count.
    let many: Vec<Value> = (0..1024_u32)
        .map(|i| {
            let id = format!("{i:032x}");
            record(
                "routing.completed",
                &timestamp::format(now - DAY),
                Some(&id),
                json!({}),
            )
        })
        .collect();
    let capped = fold(
        &empty(),
        &many,
        now,
        Policy {
            days: 365,
            entries: 1024,
        },
    );
    assert!(serde_json::to_vec(&capped).unwrap().len() <= BYTES);
    assert!(capped["evicted"]["entries"].as_i64().unwrap() > 0);
    assert_eq!(validate(&capped), Ok(()));
}

#[test]
fn policies_and_states_are_validated() {
    assert_eq!(policy(&json!({})), Some(Policy::default()));
    assert_eq!(
        policy(&json!({ "summaries": { "days": 7, "entries": 10 } })),
        Some(Policy {
            days: 7,
            entries: 10
        })
    );
    for invalid in [
        json!({ "summaries": [] }),
        json!({ "summaries": { "days": 0 } }),
        json!({ "summaries": { "entries": 5000 } }),
        json!({ "summaries": { "other": 1 } }),
    ] {
        assert_eq!(policy(&invalid), None, "{invalid}");
    }
    assert_eq!(validate(&empty()), Ok(()));
    let mut extra = empty();
    extra["entries"] = json!([{ "session": "x" }]);
    assert!(validate(&extra).is_err());
    // An unreadable state starts over rather than blocking the fold.
    let now = timestamp::parse("2026-12-12T00:00:00.000Z").unwrap();
    let folded = fold(&json!({ "bad": true }), &[], now, Policy::default());
    assert_eq!(folded["entries"], json!([]));
    assert_eq!(folded["evicted"]["through"], "2026-12-12T00:00:00.000Z");
    assert_eq!(fold(&Value::Null, &[], now, Policy::default()), empty());
}

#[test]
fn failures_sum_across_bodies_and_order_by_count() {
    let body = |command: &str, n: i64| json!({ "failures": [{ "event": "cli.command", "command": command, "reason": "INVALID_INPUT", "count": n }] });
    let (a, b, c) = (body("plan", 1), body("ticket", 2), body("plan", 2));
    assert_eq!(
        failures([&a, &b, &c]),
        json!([
            { "event": "cli.command", "command": "plan", "reason": "INVALID_INPUT", "count": 3 },
            { "event": "cli.command", "command": "ticket", "reason": "INVALID_INPUT", "count": 2 },
        ])
    );
    assert_eq!(source(true, false), "events");
    assert_eq!(source(false, false), "none");
}

#[test]
fn sessions_an_earlier_release_ran_are_named_as_uncounted() {
    let hook = |session: &str, at: &str, version: &str| {
        record(
            "host.hook",
            at,
            Some(&session.repeat(32)),
            json!({"packVersion": version}),
        )
    };
    let command = record(
        "cli.command",
        "2026-12-10T00:00:00.000Z",
        None,
        json!({"packVersion": "0.0.9"}),
    );
    let since = "2026-12-01T00:00:00.000Z";
    let current = [
        hook("a", "2026-12-10T00:00:00.000Z", "0.0.12"),
        hook("b", "2026-12-10T00:00:00.000Z", "0.1.0"),
        hook("d", "2026-11-10T00:00:00.000Z", "0.0.11"),
        command,
    ];
    assert_eq!(
        activity(&current, &Value::Null, since).get("uncounted"),
        None
    );
    let mut rolled = current.to_vec();
    rolled.extend([
        hook("a", "2026-12-11T00:00:00.000Z", "0.0.11"),
        hook("a", "2026-12-11T00:00:01.000Z", "0.0.11"),
        hook("e", "2026-12-12T00:00:00.000Z", "0.0.9"),
    ]);
    assert_eq!(
        activity(&rolled, &Value::Null, since)["uncounted"],
        json!({"sessions": 2, "versions": ["0.0.9", "0.0.11"]})
    );
}

#[test]
fn a_state_failure_is_counted_and_shown_by_the_state_it_names() {
    let at = "2026-12-10T10:00:00.000Z";
    let failed = |state: Option<&str>| {
        let attributes = state.map_or(json!({}), |state| json!({ "state": state }));
        record(
            "diagnostic",
            at,
            None,
            json!({ "outcome": "failure", "reasonCode": "STATE_UNAVAILABLE", "attributes": attributes }),
        )
    };
    let records = [
        failed(Some("plan")),
        failed(Some("plan")),
        failed(Some("ticket")),
        // An earlier release names none, and a value outside the set is dropped.
        failed(None),
        failed(Some("/private/path")),
    ];
    let state = fold(
        &empty(),
        &records,
        timestamp::parse(at).unwrap(),
        Policy::default(),
    );
    assert_eq!(validate(&state), Ok(()));
    let failures = failures(state["entries"].as_array().unwrap());
    let shown: Vec<String> = failures
        .as_array()
        .unwrap()
        .iter()
        .map(failure_text)
        .collect();
    assert_eq!(
        shown,
        [
            "diagnostic: STATE_UNAVAILABLE ×2",
            "diagnostic: STATE_UNAVAILABLE (plan) ×2",
            "diagnostic: STATE_UNAVAILABLE (ticket) ×1"
        ]
    );
    let mut unknown = state.clone();
    unknown["entries"][0]["failures"][0]["state"] = json!("/private/path");
    assert!(validate(&unknown).is_err());
}
