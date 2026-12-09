use super::*;

const AT: i64 = 1_765_000_000_000;

#[test]
fn a_prepared_resume_waits_for_the_hosts_next_event_that_shows_context() {
    let prepared = compacted(&Value::Null, "cursor", AT, true);
    assert!(pending(&prepared));
    let view = view(&prepared, None);
    assert_eq!(view["status"], "pending");
    // Cursor's prompt hook takes no context: only a tool result carries it.
    assert_eq!(view["waitsFor"], json!(["postToolUse"]));
    let line = line(&view).unwrap();
    assert!(line.contains("not delivered yet"), "{line}");
    assert!(line.ends_with("the next postToolUse"), "{line}");
}

#[test]
fn a_delivered_resume_names_the_event_that_carried_it() {
    let prepared = compacted(&Value::Null, "claude", AT, true);
    let shown = delivered(
        &prepared,
        "after-compact",
        "SessionStart (compact)",
        AT + 1000,
    );
    assert!(!pending(&shown));
    let view = view(&shown, None);
    assert_eq!(view["status"], "delivered");
    assert_eq!(view["deliveredBy"], "SessionStart (compact)");
    assert_eq!(view["deliveredAt"], timestamp::format(AT + 1000));
    assert!(
        line(&view)
            .unwrap()
            .contains("delivered by SessionStart (compact)")
    );
    // The next compaction starts over and counts.
    let again = compacted(&shown, "claude", AT + 2000, true);
    assert!(again.get("delivered").is_none());
    assert_eq!(again["compactions"], 2);
    assert!(
        line(&super::view(&again, None))
            .unwrap()
            .contains("2 compactions")
    );
}

#[test]
fn a_resume_left_out_at_the_ceiling_stays_pending_and_says_so() {
    let prepared = compacted(&Value::Null, "copilot", AT, true);
    let shown = delivered(&prepared, "before-prompt", "userPromptSubmitted", AT);
    let left = dropped(&shown);
    assert!(pending(&left));
    assert!(left.get("delivered").is_none());
    let line = line(&view(&left, None)).unwrap();
    assert!(line.contains("left out 1 time "), "{line}");
    assert!(
        line.contains("userPromptSubmitted or postToolUse"),
        "{line}"
    );
}

#[test]
fn a_compaction_with_nothing_to_restate_says_so() {
    let nothing = compacted(&Value::Null, "gemini", AT, false);
    assert!(!pending(&nothing));
    let view = view(&nothing, None);
    assert_eq!(view["status"], "nothing-to-restate");
    assert!(line(&view).unwrap().contains("nothing to restate"));
}

#[test]
fn a_host_without_a_compaction_event_cannot_prepare_a_resume() {
    assert!(!observable("antigravity"));
    assert!(observable("copilot"));
    let view = view(&Value::Null, Some("antigravity"));
    assert_eq!(view["status"], "not-observable");
    assert!(line(&view).unwrap().contains("reports no compaction"));
    // A host that reports compaction and has no record has nothing to say.
    assert!(super::view(&Value::Null, Some("claude")).is_null());
    assert!(super::view(&Value::Null, Some("unknown-host")).is_null());
}

#[test]
fn a_record_an_earlier_version_wrote_still_reads() {
    let earlier = json!({"formatVersion": 1, "pending": true});
    let view = view(&earlier, Some("claude"));
    assert_eq!(view["status"], "pending");
    assert_eq!(view["compactions"], 1);
    assert_eq!(
        view["waitsFor"],
        json!(["SessionStart (compact)", "UserPromptSubmit", "PostToolUse"])
    );
    assert!(super::view(&json!({"formatVersion": 1, "pending": false}), None).is_null());
}

#[test]
fn a_full_record_stays_within_its_bytes() {
    let host = "gemini-extension";
    let prepared = compacted(&json!({"compactions": u64::MAX}), host, i64::MAX, true);
    let left = dropped(&json!({"dropped": u64::MAX}));
    let shown = delivered(&prepared, "after-compact", &"x".repeat(64), i64::MAX);
    for record in [prepared, left, shown] {
        assert!(record.to_string().len() <= BYTES, "{record}");
    }
}
