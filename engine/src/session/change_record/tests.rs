use super::*;
use crate::session::acceptance::{Held, contract_digest, coverage};

const NOW: &str = "tree-now";
const BEFORE: &str = "tree-before";

fn contract() -> Value {
    serde_json::from_str(include_str!(
        "../../../../tests/fixtures/acceptance/contract.json"
    ))
    .unwrap()
}

fn state<'a>(record: &'a Value, id: &str) -> &'a str {
    record["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|step| step["id"] == id)
        .unwrap_or_else(|| panic!("no step {id} in {record}"))["state"]
        .as_str()
        .unwrap()
}

fn current() -> Value {
    json!({"identities": [NOW]})
}

fn check(id: &str, stage: &str) -> Value {
    json!({"id": id, "kind": "standard", "standard": id, "stage": stage})
}

/// A run that took every changed file its checks cover, unless an entry says otherwise.
fn run(source: Value, mut checks: Value) -> Value {
    for entry in checks.as_array_mut().into_iter().flatten() {
        if entry.get("leftOut").is_none() {
            entry["leftOut"] = json!({"count": 0, "files": []});
        }
    }
    json!({"at": "2026-12-09T08:00:00Z", "stage": "commit", "result": "passed",
        "source": source, "checks": checks, "skipped": [], "left": []})
}

/// The coverage of the fixture contract with `records` (format 2) on the tree `NOW`.
fn acceptance(records: &[Value]) -> Value {
    held(records, Held::NOTHING)
}

/// [`acceptance`] of a task that `held` holds.
fn held(records: &[Value], held: Held) -> Value {
    let evidence = json!({"formatVersion": 2, "records": records});
    let binding = json!({"kind": "repository", "identity": NOW});
    coverage(Some(&contract()), Some(&evidence), &binding, held).unwrap()
}

/// A record for both fixture criteria on `identity`, executed as `execution`, the test counts
/// `observed` by the host or declared by the agent.
fn evidence(id: &str, identity: &str, execution: &str, observed: bool) -> Value {
    let source = if observed { "observed" } else { "declared" };
    let failed = u64::from(execution == "failed");
    json!({"id": id, "criterionIds": ["value", "error"], "scope": ["src"],
        "contract": contract_digest(&contract()).unwrap(),
        "binding": {"kind": "repository", "identity": identity}, "checkId": "value-check",
        "kind": "check", "artifact": "cargo test", "observedAt": "2026-12-09T08:00:00Z",
        "reporter": "test", "basis": "cargo test", "support": "verified", "execution": execution,
        "tests": {"runner": "cargo", "executed": 3, "failed": failed, "skipped": 0, "source": source}})
}

#[test]
fn a_project_that_declares_nothing_requires_nothing() {
    let record = record(&json!({"current": current()}));
    assert_eq!(record["steps"], json!([]));
    assert_eq!(record["quiet"], true);
    assert_eq!(record["overstated"], false);
    // A completion report over no required step overstates nothing.
    let claimed = super::record(&json!({"current": current(), "claims": {"complete": true}}));
    assert_eq!(claimed["overstated"], false);
}

#[test]
fn every_step_satisfied_on_the_current_tree_is_quiet() {
    let facts = json!({
        "current": current(),
        "plan": {"id": "p", "delivery": "plan",
            "approval": {"revision": 2, "source": "host-observed", "current": true}},
        "checks": {"run": [check("fmt", "step"), check("lint", "commit")],
            "left": [check("full", "ci")]},
        "checkRuns": {"formatVersion": 1, "runs": [
            run(json!(NOW), json!([{"id": "fmt", "result": "passed"}, {"id": "lint", "result": "passed"}]))]},
        "acceptance": acceptance(&[evidence("run", NOW, "passed", true)]),
        "reviews": {"standards": [{"id": "public-text"}],
            "repositories": [{"path": "", "id": "own", "folder": "", "start": "base", "head": "abc",
                "uncommitted": false, "standards": ["public-text"], "ancestors": {"base": true}}],
            "results": [{"baseSha": "base", "mergeBase": "base", "headSha": "abc", "repository": "own",
                "folder": "", "recommendation": "approve", "at": "2026-12-09T08:00:00Z"}]},
        "claims": {"complete": true},
    });
    let record = record(&facts);
    assert_eq!(record["quiet"], true, "{record}");
    assert_eq!(record["overstated"], false);
    assert_eq!(state(&record, "check:full"), "deferred");
    assert_eq!(state(&record, "criterion:value"), "satisfied");
    let approval = &record["steps"][0];
    assert_eq!(approval["basis"], "observed");
    assert_eq!(approval["reported"], Value::Null);
}

#[test]
fn a_declared_check_that_never_ran_is_missing_and_a_completion_report_overstates() {
    let facts = json!({
        "current": current(),
        "checks": {"run": [check("fmt", "step"), check("lint", "commit")], "left": []},
        "checkRuns": {"formatVersion": 1, "runs": [run(json!(NOW), json!([{"id": "fmt", "result": "passed"}]))]},
        "claims": {"complete": true},
    });
    let record = record(&facts);
    assert_eq!(state(&record, "check:fmt"), "satisfied");
    assert_eq!(state(&record, "check:lint"), "missing");
    assert_eq!(record["unmet"], json!(["check:lint"]));
    assert_eq!(record["quiet"], false);
    assert_eq!(record["overstated"], true);
}

#[test]
fn a_check_passed_on_an_earlier_tree_is_stale_and_a_failure_is_failed() {
    let facts = |source: Value, result: &str| {
        json!({"current": current(),
            "checks": {"run": [check("lint", "commit")], "left": []},
            "checkRuns": {"formatVersion": 1, "runs": [run(source, json!([{"id": "lint", "result": result}]))]}})
    };
    let stale = record(&facts(json!(BEFORE), "passed"));
    assert_eq!(state(&stale, "check:lint"), "stale");
    assert_eq!(stale["steps"][0]["evidence"]["identity"], BEFORE);
    assert_eq!(stale["steps"][0]["observed"]["result"], "passed");
    assert_eq!(
        state(&record(&facts(json!(NOW), "failed")), "check:lint"),
        "failed"
    );
    // A tree that could not be fingerprinted is unknown, never stale.
    assert_eq!(
        state(&record(&facts(Value::Null, "passed")), "check:lint"),
        "unknown"
    );
    let untold = record(&json!({"current": {"identities": []},
        "checks": {"run": [check("lint", "commit")], "left": []},
        "checkRuns": {"formatVersion": 1, "runs": [run(json!(BEFORE), json!([{"id": "lint", "result": "passed"}]))]}}));
    assert_eq!(state(&untold, "check:lint"), "unknown");
}

#[test]
fn evidence_a_whole_tree_commit_carried_forward_stays_current() {
    let facts = json!({"current": {"identities": [NOW, BEFORE]},
        "checks": {"run": [check("lint", "commit")], "left": []},
        "checkRuns": {"formatVersion": 1, "runs": [run(json!(BEFORE), json!([{"id": "lint", "result": "passed"}]))]}});
    assert_eq!(state(&record(&facts), "check:lint"), "satisfied");
}

#[test]
fn the_newest_result_of_a_check_decides_and_a_skipped_check_has_nothing_to_read() {
    let runs = json!({"formatVersion": 1, "runs": [
        run(json!(NOW), json!([{"id": "lint", "result": "failed"}])),
        {"at": "2026-12-09T09:00:00Z", "stage": "commit", "result": "nothing-run", "source": NOW,
            "checks": [], "skipped": [{"id": "lint", "result": "skipped", "leftOut": {"count": 0, "files": []}}], "left": []}]});
    let facts = json!({"current": current(),
        "checks": {"run": [check("lint", "commit")], "left": []}, "checkRuns": runs});
    assert_eq!(state(&record(&facts), "check:lint"), "satisfied");
}

#[test]
fn checks_left_to_a_later_stage_are_deferred_never_satisfied() {
    let facts = json!({"current": current(),
        "checks": {"run": [], "left": [check("full", "ci"), check("pr-gate", "pr")]},
        "checkRuns": {"formatVersion": 1, "runs": [run(json!(NOW), json!([{"id": "full", "result": "passed"}]))]}});
    let record = record(&facts);
    assert_eq!(state(&record, "check:full"), "deferred");
    assert_eq!(state(&record, "check:pr-gate"), "deferred");
    assert_eq!(record["steps"][0]["observed"], Value::Null);
    assert_eq!(record["quiet"], true);
}

#[test]
fn a_plan_carried_out_where_no_one_could_answer_is_open_but_not_unmet() {
    let plan = |approval: Value, proceeded: Value| {
        record(
            &json!({"current": current(), "plan": {"id": "p", "delivery": "plan",
            "approval": approval, "proceeded": proceeded}}),
        )
    };
    let carried = json!({"revision": 1, "source": "CRAFT_UNATTENDED"});
    let open = plan(Value::Null, carried.clone());
    assert_eq!(state(&open, "approval:p"), "deferred");
    assert_eq!(open["steps"][0]["proceeded"], carried, "{open}");
    assert_eq!(open["steps"][0]["observed"], Value::Null, "{open}");
    assert_eq!(open["unmet"], json!([]), "{open}");
    // Without it, or once the plan is another one, the approval is missing as before.
    assert_eq!(
        state(&plan(Value::Null, Value::Null), "approval:p"),
        "missing"
    );
    let approved = json!({"revision": 1, "source": "user", "current": true});
    assert_eq!(state(&plan(approved, carried), "approval:p"), "satisfied");
}

#[test]
fn plan_approval_keeps_the_agent_report_apart_from_the_user_answer() {
    let facts = |delivery: &str, approval: Value| json!({"current": current(), "plan": {"id": "p", "delivery": delivery, "approval": approval}});
    assert_eq!(record(&facts("direct", Value::Null))["steps"], json!([]));
    assert_eq!(
        state(&record(&facts("plan", Value::Null)), "approval:p"),
        "missing"
    );
    let reported = record(&facts(
        "plan",
        json!({"revision": 1, "source": "agent", "current": true}),
    ));
    let step = &reported["steps"][0];
    assert_eq!(step["state"], "satisfied");
    assert_eq!(step["basis"], "reported");
    assert_eq!(step["observed"], Value::Null);
    assert_eq!(step["reported"]["source"], "agent");
    let user = record(&facts(
        "plan",
        json!({"revision": 1, "source": "user", "current": true}),
    ));
    assert_eq!(user["steps"][0]["basis"], "observed");
    // The plan changed after its approval.
    let changed = facts(
        "plan",
        json!({"revision": 1, "source": "user", "current": false}),
    );
    assert_eq!(state(&record(&changed), "approval:p"), "stale");
    let unknown = facts(
        "plan",
        json!({"revision": 1, "source": "unknown", "current": true}),
    );
    assert_eq!(state(&record(&unknown), "approval:p"), "unknown");
}

#[test]
fn a_declared_test_pass_the_host_never_saw_is_unknown_and_one_it_saw_fail_is_contradicted() {
    let said = [evidence("said", NOW, "passed", false)];
    let facts = |status: &str| {
        let tests = json!({"status": status});
        let declared = held(
            &said,
            Held {
                tests: &tests,
                ..Held::NOTHING
            },
        );
        json!({"current": current(), "acceptance": declared, "claims": {"complete": true}})
    };
    let unseen = record(&facts("not-run"));
    assert_eq!(state(&unseen, "criterion:value"), "unknown");
    assert_eq!(unseen["steps"][0]["basis"], "reported");
    assert_eq!(unseen["steps"][0]["observed"], Value::Null);
    assert_eq!(unseen["overstated"], true);
    assert_eq!(
        state(&record(&facts("failed")), "criterion:value"),
        "contradicted"
    );
    // The host saw tests pass, but nothing says they are the ones reported.
    assert_eq!(
        state(&record(&facts("passed")), "criterion:value"),
        "unknown"
    );
}

#[test]
fn an_observed_pass_is_satisfied_until_the_same_tree_fails() {
    let seen = [evidence("seen", NOW, "passed", true)];
    let facts = |status: &str| {
        let tests = json!({"status": status});
        let seen = held(
            &seen,
            Held {
                tests: &tests,
                ..Held::NOTHING
            },
        );
        json!({"current": current(), "acceptance": seen})
    };
    assert_eq!(
        state(&record(&facts("passed")), "criterion:value"),
        "satisfied"
    );
    assert_eq!(
        state(&record(&facts("failed")), "criterion:value"),
        "contradicted"
    );
}

#[test]
fn a_criterion_judged_not_applicable_stays_listed() {
    let mut judged = evidence("judged", NOW, "not-applicable", false);
    judged.as_object_mut().unwrap().remove("tests");
    let record = record(&json!({"current": current(), "acceptance": acceptance(&[judged])}));
    assert_eq!(state(&record, "criterion:value"), "not-applicable");
    assert_eq!(record["quiet"], false);
}

#[test]
fn a_declared_pass_beside_an_observed_failure_is_contradicted() {
    let both = acceptance(&[
        evidence("said", NOW, "passed", false),
        evidence("seen", NOW, "failed", true),
    ]);
    let record = record(&json!({"current": current(), "acceptance": both}));
    let step = &record["steps"][0];
    assert_eq!(step["state"], "contradicted");
    assert_eq!(step["observed"][0]["id"], "seen");
    assert_eq!(step["reported"][0]["id"], "said");
    let failed = acceptance(&[evidence("seen", NOW, "failed", true)]);
    let alone = super::record(&json!({"current": current(), "acceptance": failed}));
    assert_eq!(state(&alone, "criterion:value"), "failed");
}

#[test]
fn criterion_evidence_on_an_earlier_tree_is_stale_and_none_is_missing() {
    let old = acceptance(&[evidence("seen", BEFORE, "passed", true)]);
    let stale = record(&json!({"current": current(), "acceptance": old}));
    assert_eq!(state(&stale, "criterion:value"), "stale");
    assert_eq!(stale["steps"][0]["basis"], Value::Null);
    let none = record(&json!({"current": current(), "acceptance": acceptance(&[])}));
    assert_eq!(state(&none, "criterion:error"), "missing");
    // No contract: the coverage is declared and requires no criterion.
    let declared = coverage(
        None,
        None,
        &json!({"kind": "repository", "identity": NOW}),
        Held::NOTHING,
    )
    .unwrap();
    assert_eq!(
        record(&json!({"current": current(), "acceptance": declared}))["steps"],
        json!([])
    );
}

#[test]
fn the_newest_review_of_the_whole_change_decides_by_its_recommendation() {
    let facts = |head: &str, recommendation: &str, uncommitted: bool| {
        let result = |head: &str, recommendation: &str, at: &str| {
            json!({"baseSha": "base", "mergeBase": "base", "headSha": head, "repository": "own",
                "folder": "", "recommendation": recommendation, "findings": 0, "at": at})
        };
        json!({"current": current(),
            "reviews": {"standards": [{"id": "public-text"}],
                "repositories": [{"path": "", "id": "own", "folder": "", "start": "base",
                    "head": "new", "uncommitted": uncommitted, "standards": ["public-text"],
                    "ancestors": {"base": true}}],
                "results": [result("old", "approve", "2026-12-09T07:00:00Z"),
                    result(head, recommendation, "2026-12-09T08:00:00Z")]}})
    };
    let state_of = |head, recommendation, uncommitted| {
        record(&facts(head, recommendation, uncommitted))["steps"][0]["state"].clone()
    };
    assert_eq!(state_of("new", "approve", false), "satisfied");
    assert_eq!(state_of("new", "request-changes", false), "failed");
    assert_eq!(state_of("new", "needs-verification", false), "unknown");
    // Reviewed an earlier head, or edits since that the review never saw.
    assert_eq!(state_of("old", "approve", false), "stale");
    assert_eq!(state_of("new", "approve", true), "stale");
    let none =
        record(&json!({"current": current(), "reviews": {"standards": [{"id": "public-text"}]}}));
    assert_eq!(state(&none, "review:public-text"), "missing");
    let step = &record(&facts("new", "approve", false))["steps"][0];
    assert_eq!(step["basis"], "observed");
    assert_eq!(step["evidence"]["identity"], "new");
    assert_eq!(step["observed"]["covers"], "whole");
}

#[test]
fn the_digest_follows_step_states_not_revisions() {
    let facts = |source: &str, identities: Value| {
        json!({"current": {"identities": identities},
            "checks": {"run": [check("lint", "commit")], "left": []},
            "checkRuns": {"formatVersion": 1, "runs": [run(json!(source), json!([{"id": "lint", "result": "passed"}]))]}})
    };
    let first = record(&facts("a", json!(["b"])));
    let moved = record(&facts("a", json!(["c"])));
    assert_eq!(first["digest"], moved["digest"]);
    let current = record(&facts("a", json!(["a"])));
    assert_ne!(first["digest"], current["digest"]);
}

#[test]
fn whole_tree_commits_chain_back_to_the_sources_they_carried() {
    let one = carried(&Value::Null, &json!("a"), &json!("b"));
    let two = carried(&one, &json!("b"), &json!("c"));
    assert_eq!(identities(&json!("c"), &two), json!(["c", "b", "a"]));
    // The content moved on since: nothing earlier stands for it.
    assert_eq!(identities(&json!("d"), &two), json!(["d"]));
    assert_eq!(identities(&Value::Null, &two), json!([]));
    // An untold source or an unchanged tree links nothing; a repeat is kept once.
    assert_eq!(carried(&two, &Value::Null, &json!("d")), two);
    assert_eq!(carried(&two, &json!("c"), &json!("c")), two);
    assert_eq!(
        carried(&two, &json!("b"), &json!("c"))["links"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn carried_links_are_bounded_oldest_first() {
    let mut record = Value::Null;
    for n in 0..LINKS + 3 {
        record = carried(
            &record,
            &json!(format!("s{n}")),
            &json!(format!("s{}", n + 1)),
        );
    }
    let links = record["links"].as_array().unwrap();
    assert_eq!(links.len(), LINKS);
    assert_eq!(links[0]["from"], "s3");
}

#[test]
fn an_unread_check_history_leaves_checks_unknown_and_the_record_says_what_was_unread() {
    let facts = json!({"current": current(), "unread": ["check-runs"],
        "checks": {"run": [check("lint", "commit")], "left": []}, "checkRuns": {"unread": true}});
    let record = record(&facts);
    assert_eq!(state(&record, "check:lint"), "unknown");
    assert_eq!(record["unread"], json!(["check-runs"]));
    assert_eq!(super::record(&json!({}))["unread"], json!([]));
}

#[test]
fn a_pass_that_left_out_covered_files_leaves_the_check_open() {
    let state_of = |runs: Value| {
        let facts = json!({"current": current(),
            "checks": {"run": [check("lint", "commit")], "left": []},
            "checkRuns": {"formatVersion": 1, "runs": runs}});
        state(&record(&facts), "check:lint").to_owned()
    };
    let entry =
        |result: &str, left: Value| json!([{"id": "lint", "result": result, "leftOut": left}]);
    let part = || json!({"count": 1, "files": ["src/other"]});
    let whole = || json!({"count": 0, "files": []});
    let now = |entries: Value| run(json!(NOW), entries);
    assert_eq!(state_of(json!([now(entry("passed", part()))])), "missing");
    // A run an earlier release stored does not say what it took.
    assert_eq!(
        state_of(json!([now(entry("passed", Value::Null))])),
        "unknown"
    );
    // A full pass on the same content stands beside a later one of named files only.
    let full = now(entry("passed", whole()));
    assert_eq!(
        state_of(json!([full, now(entry("passed", part()))])),
        "satisfied"
    );
    // A failure counts whatever it left out, and an older tree's full pass does not.
    assert_eq!(
        state_of(json!([full, now(entry("failed", part()))])),
        "failed"
    );
    let earlier = run(json!(BEFORE), entry("passed", whole()));
    assert_eq!(
        state_of(json!([earlier, now(entry("passed", part()))])),
        "missing"
    );
}

#[test]
fn a_check_that_may_cover_an_unlisted_file_is_unknown_until_it_ran() {
    let plan = |run: Value, left: Value| json!({"run": run, "left": left});
    let possible = possible(
        &plan(json!([check("fmt", "step")]), json!([])),
        &plan(
            json!([check("fmt", "step"), check("lint", "commit")]),
            json!([check("full", "ci")]),
        ),
    );
    let facts = |runs: Value| {
        json!({"current": current(), "checks": possible, "unread": ["changed-files"],
            "checkRuns": {"formatVersion": 1, "runs": runs}})
    };
    let open = record(&facts(json!([])));
    assert_eq!(state(&open, "check:fmt"), "missing");
    assert_eq!(state(&open, "check:lint"), "unknown");
    assert_eq!(state(&open, "check:full"), "deferred");
    let ran = json!([{"id": "fmt", "result": "passed"}, {"id": "lint", "result": "passed"}]);
    let ran = record(&facts(json!([run(json!(NOW), ran)])));
    assert_eq!(ran["unmet"], json!([]));
    assert_eq!(ran["quiet"], false, "the list was cut");
}

#[test]
fn a_commit_takes_the_tree_exactly_when_every_file_holds_what_it_held() {
    let before = json!({"head": "h", "files": [["a", "1"], ["gone", "missing"]]});
    let took = |committed: Option<&[&str]>, a: &str| {
        let committed: Option<Vec<String>> =
            committed.map(|files| files.iter().map(|file| (*file).to_owned()).collect());
        let now = |file: &str| {
            if file == "a" {
                a.to_owned()
            } else {
                "missing".to_owned()
            }
        };
        took_exactly(&before, committed.as_deref(), &now)
    };
    assert!(took(Some(&["a", "gone"]), "1"));
    // Another file arrived, a file changed since, the changes were discarded, Git cannot say.
    assert!(!took(Some(&["a", "gone", "side"]), "1"));
    assert!(!took(Some(&["a", "gone"]), "2"));
    assert!(!took(Some(&[]), "0"));
    assert!(!took(None, "1"));
}
