use super::*;

fn task() -> Value {
    json!({"formatVersion": 1, "activity": {}, "lookups": {}, "attempts": [],
        "taskRecord": {"id": "fix", "goal": "Fix it", "stage": "implement", "status": "working"}})
}

#[test]
fn a_decision_is_recorded_with_its_reason_and_author() {
    let mut state = task();
    let input = json!({"text": "Keep the old API", "why": "Clients pin it",
        "rejected": ["Break it"], "by": "user"});
    let decision = decide(&mut state, &input, "2026-11-04T00:00:00.000Z").unwrap();
    assert_eq!(decision["id"], "d1");
    assert_eq!(state["decisions"][0]["rejected"][0], "Break it");
    validate(&state).unwrap();
}

#[test]
fn a_superseded_decision_leaves_the_resume_view() {
    let mut state = task();
    let at = "2026-11-04T00:00:00.000Z";
    decide(&mut state, &json!({"text": "Use A", "by": "agent"}), at).unwrap();
    decide(
        &mut state,
        &json!({"text": "Use B", "by": "user", "supersedes": "d1"}),
        at,
    )
    .unwrap();
    assert_eq!(state["decisions"][0]["supersededBy"], "d2");
    let context = json!({"task": state["taskRecord"].clone(), "stale": false});
    let view = view(&state, &context, Source::Unchanged);
    assert_eq!(view["decisions"].as_array().unwrap().len(), 1);
    assert_eq!(view["decisions"][0], "d2 (user): Use B");
    let again = decide(
        &mut state,
        &json!({"text": "C", "by": "user", "supersedes": "d1"}),
        at,
    );
    assert!(again.unwrap_err().contains("already superseded"));
}

#[test]
fn decisions_are_bounded_and_refused_rather_than_dropped() {
    let mut state = task();
    for n in 0..DECISIONS {
        decide(
            &mut state,
            &json!({"text": format!("D{n}"), "by": "agent"}),
            "t",
        )
        .unwrap();
    }
    let refused = decide(&mut state, &json!({"text": "one more", "by": "agent"}), "t");
    assert!(refused.unwrap_err().contains("at most"));
    assert!(decide(&mut task(), &json!({"text": "x", "by": "bot"}), "t").is_err());
}

#[test]
fn the_resume_view_shows_an_open_failure_and_stays_within_its_budget() {
    let mut state = task();
    state["taskRecord"]["summary"] = json!("Edge case 0 fails");
    state["taskRecord"]["nextStep"] = json!("Handle zero");
    let long = "x".repeat(500);
    for n in 0..DECISIONS {
        decide(
            &mut state,
            &json!({"text": format!("{n}{long}"), "why": long, "by": "agent"}),
            "t",
        )
        .unwrap();
    }
    state["attempts"] = json!(
        (0..24)
            .map(|n| json!({"operation": "verify",
        "target": format!("acceptance:{n}{long}"), "outcome": "passed"}))
            .collect::<Vec<_>>()
    );
    let mut current = state["taskRecord"].clone();
    current["status"] = json!("failed");
    let view = view(
        &state,
        &json!({"task": current, "stale": false}),
        Source::Changed,
    );
    assert_eq!(view["open"], "Edge case 0 fails");
    assert_eq!(view["next"], "Handle zero");
    assert!(view.get("state").is_none());
    assert!(js_length(&view.to_string()) <= RESUME_BYTES);
    assert!(view["earlierDecisions"].as_u64().unwrap() > 0);
    assert!(view["source"].as_str().unwrap().starts_with("changed"));
}

#[test]
fn structured_acceptance_shows_criteria_by_status_and_stale_evidence() {
    let state = task();
    let context = json!({"task": state["taskRecord"].clone(), "stale": false, "acceptance": {
        "complete": false,
        "criteria": [{"id": "a", "status": "verified"}, {"id": "b", "status": "gap"},
            {"id": "c", "status": "unknown"}],
        "records": [{"freshness": "stale"}, {"freshness": "current"}],
        "conflicts": [], "decisions": ["q1"]}});
    let view = view(&state, &context, Source::Unchanged);
    assert_eq!(
        view["acceptance"],
        json!({"complete": false, "gap": ["b"], "unknown": ["c"],
        "verified": ["a"], "staleEvidence": 1, "openDecisions": ["q1"]})
    );
    let plain = json!({"task": state["taskRecord"].clone(), "acceptance": {"criteria": []}});
    assert!(
        super::view(&state, &plain, Source::Unchanged)
            .get("acceptance")
            .is_none()
    );
}

#[test]
fn stale_steps_are_flagged_whatever_the_tree_comparison() {
    let state = task();
    let context = json!({"task": state["taskRecord"].clone(), "stale": true});
    let view = view(&state, &context, Source::Unchanged);
    assert!(view["source"].as_str().unwrap().contains("other source"));
}

#[test]
fn a_decision_reads_as_one_line() {
    let decision = json!({"id": "d2", "by": "user", "text": "Round half\nto even",
        "why": "Matches the ledger", "rejected": ["Round half up", "Truncate"]});
    assert_eq!(
        line(&decision),
        "d2 (user): Round half to even — because Matches the ledger; rejected: Round half up, Truncate"
    );
    assert_eq!(
        line(&json!({"id": "d1", "by": "agent", "text": "Keep A"})),
        "d1 (agent): Keep A"
    );
}

#[test]
fn the_resume_view_lists_current_decisions_one_line_each() {
    let mut state = task();
    decide(&mut state, &json!({"text": "Use A", "by": "agent"}), "t").unwrap();
    decide(
        &mut state,
        &json!({"text": "Use B", "by": "user", "why": "Simpler",
        "supersedes": "d1"}),
        "t",
    )
    .unwrap();
    let context = json!({"task": state["taskRecord"].clone(), "stale": false});
    let view = view(&state, &context, Source::Unchanged);
    assert_eq!(
        view["decisions"],
        json!(["d2 (user): Use B — because Simpler"])
    );
}

#[test]
fn a_session_without_a_task_records_decisions_and_its_first_change() {
    let mut record = empty_session();
    assert!(decide(&mut json!({}), &json!({"text": "x", "by": "user"}), "t").is_err());
    decide_unbound(
        &mut record,
        &json!({"text": "Keep the old API", "by": "user"}),
        "t",
    )
    .unwrap();
    assert!(implicit(&mut record, "src/a.rs", "edit", "t1").unwrap());
    assert!(!implicit(&mut record, "src/b.rs", "shell", "t2").unwrap());
    assert!(implicit(&mut record, "src/a.rs", "read", "t").is_err());
    assert_eq!(record["implicit"]["file"], "src/a.rs");
    validate_session(&record).unwrap();
    assert_eq!(
        unbound_view(&record),
        json!({"implicitTask": "started by the session's first edit of src/a.rs",
            "decisions": ["d1 (user): Keep the old API"]})
    );
    assert!(unbound_view(&empty_session()).is_null());
    assert!(validate_session(&json!({"formatVersion": 2, "decisions": []})).is_err());
    assert!(validate_session(&Value::Null).is_ok());
}

#[test]
fn session_decisions_move_into_the_task_bound_next_once() {
    let mut record = empty_session();
    decide_unbound(&mut record, &json!({"text": "Use A", "by": "agent"}), "t").unwrap();
    decide_unbound(
        &mut record,
        &json!({"text": "Use B", "by": "user", "supersedes": "d1"}),
        "t",
    )
    .unwrap();
    let mut state = task();
    decide(&mut state, &json!({"text": "Earlier", "by": "agent"}), "t").unwrap();
    assert_eq!(carry(&mut record, &mut state).unwrap(), (2, 0));
    let ids: Vec<&Value> = state["decisions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| &d["id"])
        .collect();
    assert_eq!(ids, [&json!("d1"), &json!("d2"), &json!("d3")]);
    assert_eq!(state["decisions"][1]["supersededBy"], "d3");
    assert_eq!(state["decisions"][2]["supersedes"], "d2");
    validate(&state).unwrap();
    // Carried once: the session record holds none of them any more.
    assert_eq!(carry(&mut record, &mut state).unwrap(), (0, 0));
    assert_eq!(state["decisions"].as_array().unwrap().len(), 3);
    assert!(carry(&mut empty_session(), &mut json!({})).is_err());
}

#[test]
fn decisions_a_task_cannot_hold_stay_with_the_session() {
    let mut record = empty_session();
    decide_unbound(&mut record, &json!({"text": "One", "by": "user"}), "t").unwrap();
    decide_unbound(&mut record, &json!({"text": "Two", "by": "user"}), "t").unwrap();
    let mut state = task();
    for n in 0..DECISIONS - 1 {
        decide(
            &mut state,
            &json!({"text": format!("D{n}"), "by": "agent"}),
            "t",
        )
        .unwrap();
    }
    assert_eq!(carry(&mut record, &mut state).unwrap(), (0, 2));
    assert_eq!(record["decisions"].as_array().unwrap().len(), 2);
    assert_eq!(state["decisions"].as_array().unwrap().len(), DECISIONS - 1);
}

#[test]
fn an_unbound_resume_stays_within_its_budget() {
    let mut record = empty_session();
    let long = "x".repeat(500);
    for n in 0..8 {
        decide_unbound(
            &mut record,
            &json!({"text": format!("{n}{long}"), "why": long,
            "rejected": [long, long], "by": "agent"}),
            "t",
        )
        .unwrap();
    }
    let view = unbound_view(&record);
    assert!(js_length(&view.to_string()) <= RESUME_BYTES);
    assert!(view["earlierDecisions"].as_u64().unwrap() > 0);
}
