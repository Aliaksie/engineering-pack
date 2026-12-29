use super::*;

const AT: &str = "2026-12-09T08:00:00Z";

/// A repository the session changed from `start` to `new`; `start` and `before` are bases that
/// hold its whole change, `middle` is one that does not.
fn repository(id: &str) -> Value {
    json!({"path": id, "id": id, "folder": "", "start": "start", "head": "new",
        "uncommitted": false, "standards": ["public-text"],
        "ancestors": {"before": true, "start": true, "middle": false, "gone": null}})
}

fn result(repository: &str, base: &str, head: &str, recommendation: &str) -> Value {
    json!({"baseSha": base, "mergeBase": base, "headSha": head, "repository": repository,
        "folder": "", "recommendation": recommendation, "findings": 0, "at": AT})
}

fn review(findings: &[&str], resolved: &[&str]) -> Value {
    let findings: Vec<Value> = findings.iter().map(|id| json!({"id": id})).collect();
    json!({"findings": findings, "resolved": resolved})
}

fn decide(record: &Value, repositories: &[Value]) -> Value {
    let facts = json!({"reviews": {"standards": [{"id": "public-text"}],
        "repositories": repositories, "results": record["results"], "open": record["open"]}});
    steps(&facts)[0].clone()
}

/// The record after each `(result, review)` was kept in turn, covering what it does of `a`.
fn record(reviews: &[(Value, Value)]) -> Value {
    reviews.iter().fold(Value::Null, |saved, (result, review)| {
        kept(
            &saved,
            result,
            review,
            covered(result, &[repository("a"), repository("b")]),
        )
    })
}

fn state(reviews: &[(Value, Value)]) -> Value {
    decide(&record(reviews), &[repository("a")])["state"].clone()
}

#[test]
fn a_review_approves_only_the_range_it_read() {
    let approve = |base: &str, head: &str| (result("a", base, head, "approve"), review(&[], &[]));
    assert_eq!(state(&[approve("start", "new")]), "satisfied");
    assert_eq!(state(&[approve("before", "new")]), "satisfied");
    // Nothing, the last commit alone, a range Git cannot compare or never looked at.
    assert_eq!(state(&[approve("new", "new")]), "missing");
    assert_eq!(state(&[approve("middle", "new")]), "missing");
    assert_eq!(state(&[approve("gone", "new")]), "unknown");
    assert_eq!(state(&[approve("elsewhere", "new")]), "unknown");
    assert_eq!(state(&[approve("start", "old")]), "stale");
    // A later look at less takes nothing from a review of all of it.
    assert_eq!(
        state(&[approve("start", "new"), approve("middle", "new")]),
        "satisfied"
    );
}

#[test]
fn a_review_of_one_folder_covers_a_project_in_that_folder_only() {
    let mut folder = result("a", "start", "new", "approve");
    folder["folder"] = json!("services/");
    assert_eq!(coverage(&folder, &repository("a")), Coverage::Part);
    let mut project = repository("a");
    project["folder"] = json!("services/api/");
    assert_eq!(coverage(&folder, &project), Coverage::Whole);
}

#[test]
fn an_unknown_start_or_uncommitted_files_never_read_as_covered() {
    let whole = result("a", "start", "new", "approve");
    let mut unknown = repository("a");
    unknown["start"] = Value::Null;
    unknown["ancestors"] = json!({"start": null});
    assert_eq!(coverage(&whole, &unknown), Coverage::Unknown);
    let mut edited = repository("a");
    edited["uncommitted"] = json!(true);
    assert_eq!(coverage(&whole, &edited), Coverage::Uncommitted);
    let saved = record(&[(whole, review(&[], &[]))]);
    assert_eq!(decide(&saved, &[edited])["state"], "stale");
}

#[test]
fn requested_changes_stand_until_a_review_of_the_whole_change_names_each_finding() {
    let asked = (
        result("a", "start", "new", "request-changes"),
        review(&["F1", "F2"], &[]),
    );
    let after = |base: &str, resolved: &[&str]| {
        record(&[
            asked.clone(),
            (result("a", base, "new", "approve"), review(&[], resolved)),
        ])
    };
    let step = |record: &Value| decide(record, &[repository("a")]);
    assert_eq!(state(std::slice::from_ref(&asked)), "failed");
    // The last commit alone closes nothing, even when it names them.
    let narrow = step(&after("middle", &["F1", "F2"]));
    assert_eq!(narrow["state"], "failed");
    assert_eq!(narrow["open"], json!(["F1", "F2"]));
    let omitted = step(&after("start", &["F1"]));
    assert_eq!(omitted["state"], "failed");
    assert_eq!(omitted["open"], json!(["F2"]));
    let named = step(&after("start", &["F1", "F2"]));
    assert_eq!(named["state"], "satisfied");
    assert!(named.get("open").is_none());
}

#[test]
fn changes_requested_on_part_of_the_change_hold_a_later_approval_that_omits_them() {
    let part = (
        result("a", "middle", "new", "request-changes"),
        review(&["F1"], &[]),
    );
    let whole = |resolved: &[&str]| {
        (
            result("a", "start", "new", "approve"),
            review(&[], resolved),
        )
    };
    assert_eq!(state(std::slice::from_ref(&part)), "failed");
    assert_eq!(state(&[part.clone(), whole(&[])]), "failed");
    assert_eq!(state(&[part, whole(&["F1"])]), "satisfied");
}

#[test]
fn open_findings_outlive_the_results_kept_and_stay_bounded() {
    let mut reviews = vec![(
        result("a", "start", "new", "request-changes"),
        review(&["F1"], &[]),
    )];
    for _ in 0..KEPT + 2 {
        reviews.push((result("a", "start", "new", "approve"), review(&[], &[])));
    }
    let saved = record(&reviews);
    assert_eq!(saved["results"].as_array().unwrap().len(), KEPT);
    assert_eq!(decide(&saved, &[repository("a")])["state"], "failed");

    let long = "x".repeat(5000);
    let mut ids: Vec<String> = (0..OPEN + 10).map(|n| format!("F{n}")).collect();
    ids[0] = long;
    let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
    let saved = record(&[(
        result("a", "start", "new", "request-changes"),
        review(&ids, &[]),
    )]);
    let open = saved["open"].as_array().unwrap();
    assert_eq!(open.len(), OPEN);
    assert_eq!(open[OPEN - 1]["id"], Value::Null);
    assert_eq!(open[0]["id"].as_str().unwrap().len(), ID_CHARS);
}

#[test]
fn a_review_counts_for_its_own_repository_only() {
    let both = [repository("a"), repository("b")];
    let approve = |id: &str| (result(id, "start", "new", "approve"), review(&[], &[]));
    // Both are on the same commit; one review is not a review of the other.
    let one = decide(&record(&[approve("a")]), &both);
    assert_eq!(one["state"], "missing");
    assert_eq!(
        one["repositories"],
        json!([{"path": "a", "state": "satisfied"}, {"path": "b", "state": "missing"}])
    );
    let saved = record(&[approve("a"), approve("b")]);
    assert_eq!(decide(&saved, &both)["state"], "satisfied");
    let mut moved = both.clone();
    moved[1]["head"] = json!("newer");
    assert_eq!(decide(&saved, &moved)["state"], "stale");
    // A standard that covers nothing changed in a repository asks for no review there.
    moved[1]["standards"] = json!([]);
    assert_eq!(decide(&saved, &moved)["state"], "satisfied");
    // Findings in one repository are not closed by a review of the other.
    let saved = record(&[
        (
            result("a", "start", "new", "request-changes"),
            review(&["F1"], &[]),
        ),
        (result("b", "start", "new", "approve"), review(&[], &["F1"])),
    ]);
    assert_eq!(decide(&saved, &[repository("a")])["state"], "failed");
}

#[test]
fn a_record_of_an_earlier_release_never_counts_as_a_review_of_the_change() {
    let old = |base: &str, head: &str, recommendation: &str| json!({"baseSha": base, "headSha": head, "recommendation": recommendation, "findings": 1, "at": AT});
    let saved = |results: Value| json!({"formatVersion": 1, "results": results});
    let state = |record: &Value| decide(record, &[repository("a")])["state"].clone();
    assert_eq!(
        state(&saved(json!([old("start", "new", "approve")]))),
        "unknown"
    );
    assert_eq!(
        state(&saved(json!([old("new", "new", "approve")]))),
        "missing"
    );
    assert_eq!(
        state(&saved(json!([old("start", "old", "approve")]))),
        "stale"
    );
    let asked = saved(json!([old("start", "new", "request-changes")]));
    assert_eq!(state(&asked), "failed");
    // Its findings have no names to repeat: a review of the whole change answers them.
    let whole = result("a", "start", "new", "approve");
    let part = result("a", "middle", "new", "approve");
    let none = review(&[], &[]);
    let still = kept(&asked, &part, &none, Coverage::Part);
    assert_eq!(state(&still), "failed");
    assert_eq!(
        state(&kept(&still, &whole, &none, Coverage::Whole)),
        "satisfied"
    );
}
