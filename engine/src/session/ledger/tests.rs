use super::*;
use crate::session::delivered::{Checked, Delivery, recorded, refusal};

const NOW: i64 = 1_765_000_000_000;

/// A session record with one standards finding fixed and one left in place by an edit,
/// both of rule `docs/title`, and one refused command.
fn record() -> Value {
    let check = |messages: &[&str]| {
        let mut checked = Checked {
            scope: "a.md".into(),
            kinds: "a".into(),
            edited: true,
            ..Checked::default()
        };
        for message in messages {
            checked.found('a', &json!("docs"), &json!("title"), &json!(message));
        }
        checked
    };
    let one = recorded(
        &Value::Null,
        &Delivery {
            checked: &[check(&["one", "two"])],
            ..Delivery::default()
        },
    )
    .unwrap();
    let two = recorded(
        &one,
        &Delivery {
            checked: &[check(&["two"])],
            ..Delivery::default()
        },
    )
    .unwrap();
    refusal(&two, None)
}

#[test]
fn a_session_that_counted_nothing_has_no_entry() {
    assert_eq!(entry("S1", &Value::Null, NOW, None), None);
    assert_eq!(
        entry(
            "S1",
            &json!({"formatVersion": 1, "context": {"bytes": 9}}),
            NOW,
            None
        ),
        None
    );
}

#[test]
fn an_entry_keeps_counts_kinds_and_rules_without_the_session_id() {
    let entry = entry("S1", &record(), NOW, None).unwrap();
    assert_eq!(entry["session"], session_key("S1"));
    assert!(!entry.to_string().contains("S1"));
    assert!(!entry.to_string().contains("a.md"), "no paths");
    assert_eq!(
        entry["counts"],
        json!({"findingsRaised": 2, "findingsFixed": 1, "findingsDismissed": 1, "commandsRefused": 1})
    );
    assert_eq!(
        entry["kinds"],
        json!({"standards": {"raised": 2, "fixed": 1, "dismissed": 1}})
    );
    assert_eq!(
        entry["rules"],
        json!({"docs/title": {"raised": 2, "fixed": 1, "dismissed": 1}})
    );
    assert_eq!(
        (entry["first"].as_i64(), entry["last"].as_i64()),
        (Some(NOW), Some(NOW))
    );
    let ledger = merged(&Value::Null, entry, NOW);
    validate(&ledger).unwrap();
}

#[test]
fn a_session_written_again_replaces_its_entry_and_keeps_its_first_write() {
    let first = entry("S1", &record(), NOW, None).unwrap();
    let ledger = merged(&Value::Null, first, NOW);
    let earlier = find(&ledger, "S1");
    let again = entry("S1", &record(), NOW + 1000, earlier).unwrap();
    assert!(same(&again, earlier), "only the time changed");
    let more = entry("S1", &refusal(&record(), None), NOW + 2000, earlier).unwrap();
    assert!(!same(&more, earlier));
    let ledger = merged(&ledger, more, NOW + 2000);
    let sessions = ledger["sessions"].as_array().unwrap();
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0]["first"], NOW);
    assert_eq!(sessions[0]["last"], NOW + 2000);
    assert_eq!(sessions[0]["counts"]["commandsRefused"], 2);
    // Another session is a second entry, newest last.
    let other = entry("S2", &record(), NOW + 3000, None).unwrap();
    let ledger = merged(&ledger, other, NOW + 3000);
    assert_eq!(ledger["sessions"][1]["session"], session_key("S2"));
}

#[test]
fn old_and_surplus_sessions_are_forgotten() {
    let day = 86_400_000;
    let mut ledger = Value::Null;
    for index in 0..SESSIONS + 5 {
        let at = NOW + index as i64;
        let entry = entry(&format!("S{index}"), &record(), at, None).unwrap();
        ledger = merged(&ledger, entry, at);
    }
    let sessions = ledger["sessions"].as_array().unwrap();
    assert_eq!(sessions.len(), SESSIONS);
    assert_eq!(sessions[0]["session"], session_key("S5"));
    validate(&ledger).unwrap();
    let later = NOW + DAYS * day + SESSIONS as i64 + 10;
    let entry = entry("new", &record(), later, None).unwrap();
    let ledger = merged(&ledger, entry, later);
    assert_eq!(ledger["sessions"].as_array().unwrap().len(), 1);
}

#[test]
fn a_report_sums_the_sessions_of_its_period() {
    let day = 86_400_000;
    let mut ledger = Value::Null;
    for (session, at) in [("old", NOW - 10 * day), ("a", NOW - day), ("b", NOW)] {
        let entry = entry(session, &record(), at, None).unwrap();
        ledger = merged(&ledger, entry, NOW);
    }
    let week = report(&ledger, NOW - 7 * day);
    assert_eq!(week["sessions"], 2);
    assert_eq!(week["counts"]["findingsRaised"], 4);
    assert_eq!(week["counts"]["lookupsAnswered"], 0, "every count present");
    assert_eq!(week["kinds"]["standards"]["dismissed"], 2);
    assert_eq!(week["rules"]["docs/title"]["fixed"], 2);
    assert_eq!(week["first"], NOW - day);
    let text = text(&week);
    assert!(text.contains(": 2 sessions ("), "{text}");
    assert!(
        text.contains("Findings: 4 raised, 2 fixed, 2 left in place after an edit"),
        "{text}"
    );
    assert!(text.contains("  docs/title: 4 raised, 2 fixed"), "{text}");
    assert!(
        text.contains("Commands refused by the safety policy: 2"),
        "{text}"
    );
    let none = report(&ledger, NOW + day);
    assert_eq!(none["sessions"], 0);
    assert!(text_of(&none).starts_with("Craft recorded nothing in this project since"));
}

fn text_of(report: &Value) -> String {
    text(report)
}

#[test]
fn ledgers_of_another_shape_are_refused() {
    validate(&Value::Null).unwrap();
    let good = json!({"session": "0123456789abcdef", "first": 1, "last": 2, "counts": {}, "kinds": {}, "rules": {}});
    validate(&json!({"formatVersion": 1, "sessions": [good]})).unwrap();
    let with = |field: &str, value: Value| {
        let mut entry = good.clone();
        entry[field] = value;
        json!({"formatVersion": 1, "sessions": [entry]})
    };
    for ledger in [
        json!({"formatVersion": 2, "sessions": []}),
        json!({"formatVersion": 1}),
        json!({"formatVersion": 1, "sessions": [], "extra": 1}),
        with("session", json!("S1")),
        with("last", json!(0)),
        with("counts", json!({"": 1})),
        with("counts", json!({"guessed": -1})),
        with("kinds", json!({"other": {"raised": "1"}})),
        with("rules", json!({"r": {"estimated": 1.5}})),
        with("path", json!("a.md")),
    ] {
        assert!(validate(&ledger).is_err(), "{ledger}");
    }
    // A later version's counts and kinds are kept and left out of the report.
    let later = with("counts", json!({"emptyTestRuns": 1, "guessed": 4}));
    let later = {
        let mut later = later;
        later["sessions"][0]["kinds"] = json!({"other": {"raised": 1}});
        later
    };
    validate(&later).unwrap();
    let report = report(&later, 0);
    assert_eq!(report["counts"]["emptyTestRuns"], 1);
    assert!(report["counts"].get("guessed").is_none());
    assert!(report["kinds"].get("other").is_none());
}

#[test]
fn a_report_sums_what_change_records_said_and_older_entries_count_zero() {
    let said = delivered::change_record(&Value::Null, true, 1, 2);
    let mut ledger = json!({"formatVersion": 1, "sessions": [
        entry("a", &said, NOW, None).unwrap(),
        entry("b", &record(), NOW, None).unwrap(),
    ]});
    // An entry an earlier version wrote has none of these counts.
    ledger["sessions"][1]["counts"]
        .as_object_mut()
        .unwrap()
        .retain(|name, _| name == "commandsRefused" || name.starts_with("findings"));
    validate(&ledger).unwrap();
    let report = report(&ledger, NOW - 1);
    assert_eq!(report["counts"]["completionsOverstated"], 1);
    assert_eq!(report["counts"]["claimsContradicted"], 1);
    assert_eq!(report["counts"]["evidenceStale"], 2);
    let text = text_of(&report);
    assert!(
        text.contains("Completions reported while required steps were unmet: 1"),
        "{text}"
    );
    assert!(
        text.contains("Reported results contradicted by what Craft observed: 1"),
        "{text}"
    );
    assert!(
        text.contains("Required steps whose evidence was on an earlier revision: 2"),
        "{text}"
    );
}
