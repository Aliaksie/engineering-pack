use super::*;

#[test]
fn a_refused_command_is_counted_and_summarized() {
    let once = refusal(&Value::Null, None);
    validate(&once).expect("valid record");
    let twice = refusal(&once, None);
    assert_eq!(counts(&twice)["commandsRefused"], 2);
    assert_eq!(
        summary(&twice).as_deref(),
        Some("Craft this session: 2 commands refused by the safety policy")
    );
}

#[test]
fn a_failed_hook_is_counted_and_summarized() {
    let once = hook_failure(&Value::Null);
    validate(&once).expect("valid record");
    let twice = hook_failure(&once);
    assert_eq!(counts(&twice)["hookFailures"], 2);
    assert_eq!(
        summary(&twice).as_deref(),
        Some("Craft this session: 2 hook failures")
    );
}

fn after(record: &Value, delivery: Delivery) -> Value {
    let next = recorded(record, &delivery).expect("record changes");
    validate(&next).expect("valid record");
    next
}

#[test]
fn an_edit_hears_only_findings_it_was_not_told_and_a_fixed_one_again() {
    let standard = json!("docs");
    let verdicts = |messages: &[&str]| {
        vec![json!({"standard": standard, "findings": messages
            .iter()
            .map(|m| json!({"rule": "r", "message": m}))
            .collect::<Vec<_>>()})]
    };
    let key = |m: &str| finding_key('a', &standard, &json!("r"), &json!(m));
    let checked = |keys: Vec<String>| Checked {
        scope: "a.md".into(),
        kinds: "a".into(),
        keys,
        ..Checked::default()
    };
    let told = after(
        &Value::Null,
        Delivery {
            context_bytes: 100,
            checked: &[checked(vec![key("one"), key("two")])],
            ..Delivery::default()
        },
    );
    // The same two again: nothing new to say.
    assert!(unheard(&told, "a.md", 'a', verdicts(&["one", "two"])).is_empty());
    // A third appears: only it is said.
    assert_eq!(
        unheard(&told, "a.md", 'a', verdicts(&["one", "two", "three"])),
        verdicts(&["three"])
    );
    // Another file, kind or no record: said in full.
    assert_eq!(
        unheard(&told, "b.md", 'a', verdicts(&["one"])),
        verdicts(&["one"])
    );
    assert_eq!(
        unheard(&told, "a.md", 'd', verdicts(&["one"])),
        verdicts(&["one"])
    );
    assert_eq!(
        unheard(&Value::Null, "a.md", 'a', verdicts(&["one"])),
        verdicts(&["one"])
    );
    // Fixed, then back: told again.
    let fixed = after(
        &told,
        Delivery {
            checked: &[checked(vec![key("two")])],
            ..Delivery::default()
        },
    );
    assert_eq!(
        unheard(&fixed, "a.md", 'a', verdicts(&["one", "two"])),
        verdicts(&["one"])
    );
}

#[test]
fn an_answer_is_delivered_once_per_window_and_within_its_budget() {
    let answered = |record: &Value, key: &str, bytes| {
        after(
            record,
            Delivery {
                context_bytes: bytes + 80,
                answer: Some((key, bytes)),
                ..Delivery::default()
            },
        )
    };
    let mut record = Value::Null;
    assert_eq!(answer(&record, "a", 1600), Answer::Deliver);
    record = answered(&record, "a", 1600);
    assert_eq!(answer(&record, "a", 1600), Answer::Repeated);
    // Ten answers of 1600 bytes fit 16 KiB; the eleventh does not.
    for index in 1..10 {
        let key = format!("k{index}");
        assert_eq!(answer(&record, &key, 1600), Answer::Deliver, "{index}");
        record = answered(&record, &key, 1600);
    }
    assert_eq!(answer(&record, "new", 1600), Answer::OverBudget);
    assert_eq!(answer(&record, "small", 300), Answer::Deliver);
    assert!(!window_spent(&record));
    record = answered(&record, "small", 384);
    assert!(window_spent(&record));
    // Held answers are counted, not delivered.
    let held = after(
        &record,
        Delivery {
            held: Some(Answer::OverBudget),
            ..Delivery::default()
        },
    );
    assert_eq!(held["answers"]["overBudget"], 1);
    assert_eq!(held["answers"]["delivered"], 11);
    // A compaction starts a new window; session totals stay.
    let compacted = new_window(&held).expect("window reset");
    validate(&compacted).unwrap();
    assert_eq!(answer(&compacted, "a", 1600), Answer::Deliver);
    assert!(!window_spent(&compacted));
    assert_eq!(compacted["answers"]["delivered"], 11);
    assert_eq!(compacted["answers"]["bytes"], 16_384);
    assert_eq!(new_window(&compacted), None);
}

#[test]
fn a_window_remembers_a_bounded_number_of_answers() {
    let mut record = Value::Null;
    for index in 0..ANSWER_KEYS + 3 {
        let key = format!("k{index}");
        let delivery = Delivery {
            answer: Some((&key, 1)),
            ..Delivery::default()
        };
        record = after(&record, delivery);
    }
    let kept = keys(&record["answers"]["window"]["keys"]);
    assert_eq!(kept.len(), ANSWER_KEYS);
    assert_eq!(kept[0], "k3");
}

fn checked(scope: &str, kinds: &str, keys: &[&str]) -> Checked {
    Checked {
        scope: scope.into(),
        kinds: kinds.into(),
        keys: keys.iter().map(|k| k.to_string()).collect(),
        ..Checked::default()
    }
}

/// A check of `scope` for anchor findings of rule `rule` with `messages`.
fn anchors(scope: &str, rule: &str, messages: &[&str], edited: bool) -> Checked {
    let mut checked = Checked {
        scope: scope.into(),
        kinds: "a".into(),
        edited,
        ..Checked::default()
    };
    for message in messages {
        checked.found('a', &json!("docs"), &json!(rule), &json!(message));
    }
    checked
}

fn check(record: &Value, scopes: &[Checked]) -> Value {
    after(
        record,
        Delivery {
            checked: scopes,
            ..Delivery::default()
        },
    )
}

#[test]
fn a_finding_key_names_its_rule_so_a_fixed_finding_counts_for_it() {
    let key = finding_key('a', &json!("docs"), &json!("title"), &json!("missing"));
    assert_eq!(key.len(), 18);
    assert!(key.starts_with("a:"));
    let other = finding_key('a', &json!("docs"), &json!("title"), &json!("too long"));
    assert_eq!(key[..10], other[..10], "same rule, same rule part");
    assert_ne!(key, other);
    assert_eq!(
        rule_name(&json!("docs"), &json!("title")),
        Some((key[2..10].to_string(), "docs/title".to_string()))
    );
    assert_eq!(rule_name(&Value::Null, &json!("todo")).unwrap().1, "todo");
    assert_eq!(rule_name(&Value::Null, &Value::Null), None);
    assert_eq!(rule_name(&json!("x".repeat(RULE_BYTES)), &json!("r")), None);

    let record = check(
        &Value::Null,
        &[anchors("a.md", "title", &["one", "two"], true)],
    );
    let record = check(&record, &[anchors("a.md", "title", &["two"], true)]);
    let findings = findings(&record);
    assert_eq!(
        findings["rules"]["docs/title"],
        json!({"raised": 2, "fixed": 1, "dismissed": 1})
    );
    assert_eq!(
        findings["kinds"]["standards"],
        json!({"raised": 2, "fixed": 1, "dismissed": 1})
    );
    assert_eq!(findings["kinds"].get("commit messages"), None);
}

#[test]
fn a_finding_an_edit_leaves_in_place_is_dismissed_once_and_a_stop_check_is_no_edit() {
    let raised = check(&Value::Null, &[anchors("a.md", "title", &["one"], true)]);
    let counts_of = |record: &Value| {
        let counts = counts(record);
        (
            counts["findingsDismissed"].as_u64().unwrap(),
            counts["findingsLeftOpen"].as_u64().unwrap(),
        )
    };
    // Raised by this edit: told now, not yet left in place.
    assert_eq!(counts_of(&raised), (0, 1));
    // The stop reads the file again without an edit: still only left open.
    let mut stop = anchors("a.md", "title", &["one", "two"], false);
    stop.kinds = "a".into();
    let stopped = check(&raised, &[stop]);
    assert_eq!(counts_of(&stopped), (0, 2));
    // An edit keeps both: both dismissed, each once however often it happens.
    let edited = check(&stopped, &[anchors("a.md", "title", &["one", "two"], true)]);
    assert_eq!(counts_of(&edited), (2, 0));
    let again = recorded(
        &edited,
        &Delivery {
            checked: &[anchors("a.md", "title", &["one", "two"], true)],
            ..Delivery::default()
        },
    );
    assert_eq!(again, None, "nothing new to record");
    // Fixing a dismissed finding moves it to fixed.
    let fixed = check(&edited, &[anchors("a.md", "title", &["two"], true)]);
    assert_eq!(counts_of(&fixed), (1, 0));
    assert_eq!(counts(&fixed)["findingsFixed"], 1);
    assert!(
        summary(&fixed)
            .unwrap()
            .contains("2 standards findings raised, 1 fixed, 1 left in place after an edit")
    );
    // Fixing the rest leaves no kept list behind.
    let clean = check(&fixed, &[anchors("a.md", "title", &[], true)]);
    assert!(clean["findings"].get("kept").is_none());
    assert!(clean["findings"].get("open").is_none());
}

#[test]
fn rules_counted_by_name_stay_bounded_and_the_rest_count_per_kind() {
    let scopes: Vec<Checked> = (0..RULES + 2)
        .map(|index| anchors(&format!("f{index}.md"), &format!("r{index}"), &["x"], true))
        .collect();
    let mut record = Value::Null;
    for scope in scopes.chunks(8) {
        record = check(&record, scope);
    }
    let findings = findings(&record);
    assert_eq!(findings["rules"].as_object().unwrap().len(), RULES);
    assert_eq!(findings["kinds"]["standards"]["raised"], RULES as u64 + 2);
    validate(&record).unwrap();
}

#[test]
fn records_from_before_rule_counts_still_validate_and_count() {
    let older = json!({"formatVersion": 1, "findings": {"raised": 2, "fixed": 1,
        "open": {"a.md": ["a:0123456789abcdef"]}}});
    validate(&older).unwrap();
    assert_eq!(counts(&older)["findingsLeftOpen"], 1);
    assert_eq!(
        findings(&older)["kinds"]["standards"],
        json!({"leftOpen": 1})
    );
    assert_eq!(findings(&older)["rules"], json!({}));
}

#[test]
fn a_finding_is_raised_once_and_fixed_when_its_check_no_longer_finds_it() {
    let check = |record: &Value, scopes: &[Checked]| {
        recorded(
            record,
            &Delivery {
                checked: scopes,
                ..Delivery::default()
            },
        )
    };
    let first = [checked("src/a.rs", "ad", &["a:1", "a:2", "d:1"])];
    let record = check(&Value::Null, &first).unwrap();
    assert_eq!(record["findings"]["raised"], 3);
    // The same findings on the next edit are not raised again.
    assert_eq!(check(&record, &first), None);
    // The stop checks dependencies and markers only: anchor findings stay open.
    let stop = [checked("src/a.rs", "dm", &["m:1"])];
    let record = check(&record, &stop).unwrap();
    assert_eq!(
        (&record["findings"]["raised"], &record["findings"]["fixed"]),
        (&json!(4), &json!(1))
    );
    assert_eq!(
        record["findings"]["open"]["src/a.rs"],
        json!(["a:1", "a:2", "m:1"])
    );
    // A clean check of every kind closes the file.
    let clean = [checked("src/a.rs", "adm", &[])];
    let record = check(&record, &clean).unwrap();
    assert_eq!(record["findings"]["fixed"], 4);
    assert!(record["findings"].get("open").is_none());
    validate(&record).unwrap();
    // A clean check of a file with nothing open records nothing.
    assert_eq!(check(&Value::Null, &clean), None);
}

#[test]
fn the_summary_names_only_what_happened_and_is_due_once() {
    assert_eq!(summary(&Value::Null), None);
    assert_eq!(summary_due(&json!({"formatVersion": 1})), None);
    // Context bytes alone are nothing a user asked about.
    let quiet = after(
        &Value::Null,
        Delivery {
            context_bytes: 200,
            ..Delivery::default()
        },
    );
    assert_eq!(summary(&quiet), None);
    let scopes = [checked("a.rs", "a", &["a:1", "a:2"])];
    let record = after(
        &quiet,
        Delivery {
            checked: &scopes,
            empty_test: true,
            answer: Some(("k", 100)),
            resume: true,
            ..Delivery::default()
        },
    );
    let (line, shown) = summary_due(&record).unwrap();
    assert_eq!(
        line,
        "Craft this session: 2 standards findings raised, 0 fixed · 1 test run that ran no test caught · 1 lookup answered from the project index · 1 context restored after compaction"
    );
    validate(&shown).unwrap();
    assert_eq!(summary_due(&shown), None);
    // A change makes the line due again.
    let fixed = [checked("a.rs", "a", &["a:2"])];
    let record = after(
        &shown,
        Delivery {
            checked: &fixed,
            ..Delivery::default()
        },
    );
    assert!(summary_due(&record).unwrap().0.contains("raised, 1 fixed"));
}

#[test]
fn a_next_step_is_said_once_while_it_applies_and_again_when_it_returns() {
    let check = Some("craft check --stage commit");
    assert_eq!(notice_due(&Value::Null, true, None), None);
    let (line, record) = notice_due(&Value::Null, true, check).unwrap();
    assert_eq!(
        line.as_deref(),
        Some("Craft next: craft check --stage commit")
    );
    validate(&record).unwrap();
    assert_eq!(notice_due(&record, true, check), None);
    // A new summary is said alone while the same next step still applies.
    let refused = refusal(&record, None);
    let (line, record) = notice_due(&refused, true, check).unwrap();
    assert_eq!(
        line.as_deref(),
        Some("Craft this session: 1 command refused by the safety policy")
    );
    // Once it no longer applies it is forgotten quietly, and said when it returns.
    let (line, record) = notice_due(&record, true, None).unwrap();
    assert_eq!(line, None);
    assert!(record.get("next").is_none());
    assert_eq!(notice_due(&record, true, None), None);
    let (line, record) = notice_due(&refusal(&record, None), true, check).unwrap();
    assert_eq!(
        line.as_deref(),
        Some(
            "Craft this session: 2 commands refused by the safety policy · next: craft check --stage commit"
        )
    );
    validate(&record).unwrap();
    // Without the summary only the next step speaks.
    let other = Some("context 80 %: save a checkpoint before compacting");
    assert_eq!(
        notice_due(&refusal(&record, None), false, other)
            .unwrap()
            .0
            .as_deref(),
        Some("Craft next: context 80 %: save a checkpoint before compacting")
    );
}

#[test]
fn records_of_another_shape_are_refused() {
    validate(&Value::Null).unwrap();
    for record in [
        json!({}),
        json!({"formatVersion": 2}),
        json!({"formatVersion": 1, "resumes": -1}),
        json!({"formatVersion": 1, "answers": {"window": {"keys": [1]}}}),
        json!({"formatVersion": 1, "findings": {"open": []}}),
        json!({"formatVersion": 1, "context": []}),
        json!({"formatVersion": 1, "shown": 1}),
        json!({"formatVersion": 1, "hooks": {"failed": "1"}}),
        json!({"formatVersion": 1, "findings": {"kinds": {"Z": {"raised": 1}}}}),
        json!({"formatVersion": 1, "findings": {"kinds": {"zz": {"raised": 1}}}}),
        json!({"formatVersion": 1, "tests": {"refuted": "1"}}),
        json!({"formatVersion": 1, "findings": {"kinds": {"a": {"id": "x"}}}}),
        json!({"formatVersion": 1, "findings": {"rules": {"0123abcd": {"raised": 1}}}}),
        json!({"formatVersion": 1, "findings": {"rules": {"short": {"id": "x"}}}}),
        json!({"formatVersion": 1, "findings": {"kept": []}}),
    ] {
        assert!(validate(&record).is_err(), "{record}");
    }
}

#[test]
fn a_later_versions_fields_and_kinds_are_kept_and_not_counted() {
    let record = json!({"formatVersion": 1, "context": {"hooks": 1, "later": 2},
        "hooks": {"unread": 1},
        "findings": {"raised": 1, "kinds": {"z": {"raised": 1, "later": 1}}}});
    validate(&record).unwrap();
    let next = refutation(&record, "run-1");
    assert_eq!(next["hooks"]["unread"], 1);
    assert_eq!(next["context"]["later"], 2);
    assert!(findings(&next)["kinds"].get("z").is_none());
    assert_eq!(counts(&next)["testsRefuted"], 1);
}

#[test]
fn weakened_tests_and_refused_verifications_are_said_apart_from_standards() {
    let mut weakened = Checked {
        scope: "tests/a.rs".into(),
        kinds: "t".into(),
        ..Checked::default()
    };
    weakened.found(
        't',
        &Value::Null,
        &json!("skipped-test"),
        &json!("skips a test"),
    );
    weakened.found(
        't',
        &Value::Null,
        &json!("removed-test"),
        &json!("removes 1 test(s)"),
    );
    let record = check(
        &Value::Null,
        &[weakened, anchors("docs/a.md", "plain", &["x"], false)],
    );
    let record = refutation(&record, "run-1");
    assert_eq!(
        summary(&record).as_deref(),
        Some(
            "Craft this session: 1 standards finding raised, 0 fixed · 2 weakened tests flagged, 0 fixed · 1 passing verification refused after a failing test run"
        )
    );
    assert_eq!(findings(&record)["kinds"][WEAKENED_TESTS]["leftOpen"], 2);
    assert_eq!(findings(&record)["rules"]["skipped-test"]["leftOpen"], 1);
    // Fixed by a later check of the file that no longer finds them.
    let record = check(&record, &[checked("tests/a.rs", "t", &[])]);
    assert!(
        summary(&record)
            .unwrap()
            .contains("2 weakened tests flagged, 2 fixed")
    );
}

#[test]
fn what_the_change_record_said_is_counted_and_summarized() {
    let once = change_record(&Value::Null, true, 0, 0);
    let next = change_record(&once, false, 2, 1);
    validate(&next).unwrap();
    let said = counts(&next);
    assert_eq!(said["completionsOverstated"], 1);
    assert_eq!(said["claimsContradicted"], 2);
    assert_eq!(said["evidenceStale"], 1);
    let line = summary(&next).unwrap();
    assert!(
        line.contains("1 completion reported while required steps were unmet"),
        "{line}"
    );
    assert!(
        line.contains("2 reported results contradicted by what Craft observed"),
        "{line}"
    );
    // Nothing said leaves the record as it was; an earlier record without the section reads.
    assert_eq!(change_record(&next, false, 0, 0), next);
    assert_eq!(counts(&json!({"formatVersion": 1}))["evidenceStale"], 0);
    assert!(validate(&json!({"formatVersion": 1, "evidence": {"stale": "x"}})).is_err());
}

fn search<'a>(call: Option<&'a str>, skipped: Option<&'static str>) -> Searched<'a> {
    Searched {
        call,
        skipped,
        withheld: None,
    }
}

#[test]
fn each_search_counts_once_as_answered_or_with_one_reason() {
    let mut record = Value::Null;
    for (call, skipped) in [
        (Some("toolu_1"), Some("index-not-ready")),
        (Some("toolu_2"), Some("index-not-ready")),
        (Some("toolu_3"), None),
        (Some("toolu_3"), None),
        (None, Some("not-identifier")),
        (None, Some("not-identifier")),
        (Some("toolu_4"), Some("over-time")),
    ] {
        record = searched(&record, &search(call, skipped));
        validate(&record).expect("valid record");
    }
    record = searched(
        &record,
        &Searched {
            call: Some("toolu_5"),
            skipped: Some("withheld"),
            withheld: Some("ambiguous-declaration"),
        },
    );
    let view = searches(&record);
    assert_eq!(
        view,
        json!({"searches": 7, "answered": 1, "skipped": 6,
            "reasons": {"index-not-ready": 2, "not-identifier": 2, "over-time": 1, "withheld": 1},
            "withheld": {"ambiguous-declaration": 1}})
    );
    assert_eq!(
        searches_line(&view).as_deref(),
        Some(
            "Searches: 7 seen, 1 answered, 6 skipped: 2 index not ready, 2 not an identifier, \
             1 over the time budget, 1 incomplete answer withheld"
        )
    );
    // Only hashes of call ids are kept, never the ids or the searches.
    let text = record.to_string();
    assert!(!text.contains("toolu_"), "{text}");
    assert_eq!(searches_line(&searches(&Value::Null)), None);
}

#[test]
fn a_replayed_call_counts_once_within_the_bound() {
    let mut record = Value::Null;
    for n in 0..SEARCH_CALLS + 10 {
        record = searched(&record, &search(Some(&format!("call-{n}")), None));
    }
    validate(&record).expect("bounded calls");
    assert_eq!(
        record["searches"]["calls"].as_array().unwrap().len(),
        SEARCH_CALLS
    );
    let last = format!("call-{}", SEARCH_CALLS + 9);
    assert_eq!(searched(&record, &search(Some(&last), None)), record);
    assert_eq!(searches(&record)["answered"], SEARCH_CALLS as u64 + 10);
}

#[test]
fn the_not_ready_note_holds_its_place_but_answers_nothing() {
    let note = Delivery {
        context_bytes: 30,
        answer: Some(("k1", 30)),
        notice: true,
        search: Some(search(Some("c1"), Some("index-not-ready"))),
        ..Delivery::default()
    };
    let record = after(&Value::Null, note);
    assert_eq!(counts(&record)["lookupsAnswered"], 0);
    assert_eq!(answer(&record, "k1", 30), Answer::Repeated);
    assert_eq!(searches(&record)["reasons"]["index-not-ready"], 1);
    assert_eq!(summary(&record), None, "a note is no lookup answered");
    let warm = Delivery {
        context_bytes: 300,
        answer: Some(("k2", 300)),
        search: Some(search(Some("c2"), None)),
        ..Delivery::default()
    };
    let record = after(&record, warm);
    assert_eq!(counts(&record)["lookupsAnswered"], 1);
    assert_eq!(searches(&record)["answered"], 1);
}

#[test]
fn a_malformed_searches_section_is_refused_and_an_older_record_reads() {
    validate(&json!({"formatVersion": 1, "answers": {"delivered": 2}})).expect("older record");
    for searches in [
        json!([]),
        json!({"seen": -1}),
        json!({"skipped": {"failed": "x"}}),
        json!({"calls": ["", "a"]}),
    ] {
        let record = json!({"formatVersion": 1, "searches": searches});
        assert!(validate(&record).is_err(), "{record}");
    }
}

#[test]
fn a_retry_is_the_same_command_and_directory_at_another_call() {
    let first = proposal_key("gh pr create", "/work", "c1");
    let record = refusal(&Value::Null, Some(&first));
    assert!(validate(&record).is_ok());
    assert!(!refused_before(&record, &first), "the same call");
    let retry = proposal_key("gh pr create", "/work", "c2");
    assert!(refused_before(&record, &retry));
    for other in [
        proposal_key("gh pr create --draft", "/work", "c2"),
        proposal_key("gh pr create", "/other", "c2"),
    ] {
        assert!(!refused_before(&record, &other));
    }
    // A retry is counted but not kept again, and an earlier record has nothing to compare.
    let twice = refusal(&record, Some(&retry));
    assert_eq!(twice["refused"], 2);
    assert_eq!(twice["asks"], record["asks"]);
    assert!(!refused_before(&refusal(&Value::Null, None), &retry));
}

#[test]
fn remembered_refusals_are_bounded_and_the_oldest_goes_first() {
    let key = |n: usize| proposal_key(&format!("gh pr close {n}"), "/work", "c");
    let record = (0..ASK_KEYS + 3).fold(Value::Null, |record, n| refusal(&record, Some(&key(n))));
    assert!(validate(&record).is_ok());
    let kept = keys(&record["asks"]);
    assert_eq!(kept.len(), ASK_KEYS);
    assert_eq!(kept.last(), Some(&key(ASK_KEYS + 2)));
    assert!(!kept.contains(&key(2)));
}
