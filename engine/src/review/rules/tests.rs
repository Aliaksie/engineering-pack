use super::*;
use crate::review::artifact::{SEVERITIES, validate_review, validate_snapshot as snapshot_valid};

fn snapshot() -> Value {
    json!({"formatVersion": 1, "provider": "local", "repository": "local", "changeId": null,
        "baseSha": "a".repeat(40), "headSha": "b".repeat(40), "mergeBase": "a".repeat(40),
        "files": ["src/a.rs", "src/deep/b.rs"], "diff": "fixture",
        "standards": [{"id": "commits", "level": "check"}, {"id": "api", "level": "review"}],
        "guides": [{"path": "REVIEW.md", "text": "Name the rule.", "changed": false}]})
}

fn finding(id: &str, severity: &str, rule: Value) -> Value {
    json!({"id": id, "severity": severity, "path": "src/a.rs", "side": "new", "line": 3,
        "summary": "Synthetic.", "evidence": "Fixture.", "rule": rule})
}

fn review(findings: Value) -> Value {
    json!({"baseSha": "a".repeat(40), "headSha": "b".repeat(40), "summary": "Scope.",
        "recommendation": "request-changes", "verification": ["Read the diff."],
        "findings": findings,
        "coverage": {"checked": ["api", "REVIEW.md"],
            "unchecked": [{"id": "commits", "reason": "No commit message in the snapshot."}]}})
}

#[test]
fn guides_are_the_root_and_every_folder_above_a_change_shallowest_first() {
    let files = [
        "src/deep/b.rs".to_string(),
        "a.rs".into(),
        "docs/x.md".into(),
    ];
    assert_eq!(
        guide_paths(&files),
        [
            "REVIEW.md",
            "docs/REVIEW.md",
            "src/REVIEW.md",
            "src/deep/REVIEW.md"
        ]
    );
}

#[test]
fn bounds_take_a_positive_count_and_a_known_severity() {
    assert_eq!(bounds(None, None, &SEVERITIES), Ok(None));
    assert_eq!(
        bounds(Some("5"), Some("medium"), &SEVERITIES),
        Ok(Some(json!({"maxFindings": 5, "minSeverity": "medium"})))
    );
    for max in ["0", "-1", "1001", "two", ""] {
        assert!(bounds(Some(max), None, &SEVERITIES).is_err(), "{max}");
    }
    assert!(bounds(None, Some("critical"), &SEVERITIES).is_err());
}

#[test]
fn every_finding_names_its_rule_or_none() {
    let cited = review(json!([
        finding("F1", "medium", json!("api")),
        finding("F2", "low", json!("REVIEW.md")),
        finding("F3", "low", Value::Null)
    ]));
    let verdict = validate_review(&snapshot(), &cited).unwrap();
    assert_eq!(
        verdict["rules"]["findings"],
        json!({"api": 1, "REVIEW.md": 1})
    );
    assert_eq!(verdict["rules"]["unruledFindings"], 1);
    assert_eq!(verdict["rules"]["checked"], json!(["api", "REVIEW.md"]));
    let mut missing = finding("F1", "low", Value::Null);
    missing.as_object_mut().unwrap().remove("rule");
    let error = validate_review(&snapshot(), &review(json!([missing]))).unwrap_err();
    assert!(error.contains("needs rule"), "{error}");
    for rule in [json!("lint"), json!(""), json!(3), json!(["api"])] {
        let error =
            validate_review(&snapshot(), &review(json!([finding("F1", "low", rule)]))).unwrap_err();
        assert!(error.contains("F1"), "{error}");
    }
}

#[test]
fn coverage_accounts_for_every_standard_and_guide_once() {
    let base = review(json!([]));
    assert!(validate_review(&snapshot(), &base).is_ok());
    for (coverage, expected) in [
        (Value::Null, "checked and unchecked"),
        (
            json!({"checked": ["api", "REVIEW.md", "commits"]}),
            "checked and unchecked",
        ),
        (
            json!({"checked": ["api", "REVIEW.md"], "unchecked": []}),
            "whether commits",
        ),
        (
            json!({"checked": ["api", "REVIEW.md", "commits"], "unchecked": [], "extra": 1}),
            "only checked",
        ),
        (
            json!({"checked": ["api", "api", "REVIEW.md", "commits"], "unchecked": []}),
            "twice",
        ),
        (
            json!({"checked": ["api", "REVIEW.md"], "unchecked": [{"id": "commits"}]}),
            "reason",
        ),
        (
            json!({"checked": ["api", "REVIEW.md", "commits", "lint"], "unchecked": []}),
            "not a standard",
        ),
    ] {
        let mut changed = base.clone();
        changed["coverage"] = coverage;
        let error = validate_review(&snapshot(), &changed).unwrap_err();
        assert!(error.contains(expected), "{expected}: {error}");
    }
}

#[test]
fn coverage_may_be_left_out_when_the_change_answers_to_no_rule() {
    let mut bare = snapshot();
    bare["standards"] = json!([]);
    bare["guides"] = json!([]);
    let mut plain = review(json!([finding("F1", "low", Value::Null)]));
    plain.as_object_mut().unwrap().remove("coverage");
    let verdict = validate_review(&bare, &plain).unwrap();
    assert_eq!(verdict["rules"]["checked"], json!([]));
    let mut cited = plain.clone();
    cited["findings"][0]["rule"] = json!("api");
    assert!(
        validate_review(&bare, &cited)
            .unwrap_err()
            .contains("not a standard")
    );
}

#[test]
fn a_snapshot_without_rules_takes_reviews_as_before() {
    let mut old = snapshot();
    let object = old.as_object_mut().unwrap();
    object.remove("standards");
    object.remove("guides");
    let mut plain = review(json!([finding("F1", "low", json!("anything"))]));
    plain.as_object_mut().unwrap().remove("coverage");
    let verdict = validate_review(&old, &plain).unwrap();
    assert!(verdict.get("rules").is_none());
}

#[test]
fn bounds_hold_the_review_to_what_the_reader_asked_for() {
    let mut bounded = snapshot();
    bounded["bounds"] = json!({"maxFindings": 1, "minSeverity": "medium"});
    let two = review(json!([
        finding("F1", "high", Value::Null),
        finding("F2", "medium", Value::Null)
    ]));
    assert!(
        validate_review(&bounded, &two)
            .unwrap_err()
            .contains("at most 1")
    );
    let low = review(json!([finding("F1", "low", Value::Null)]));
    assert!(
        validate_review(&bounded, &low)
            .unwrap_err()
            .contains("minimum severity medium")
    );
    let mut kept = review(json!([finding("F1", "high", Value::Null)]));
    kept["omitted"] = json!(4);
    let verdict = validate_review(&bounded, &kept).unwrap();
    assert_eq!(verdict["omitted"], 4);
    assert_eq!(verdict["bounds"]["maxFindings"], 1);
    kept["omitted"] = json!(-1);
    assert!(
        validate_review(&bounded, &kept)
            .unwrap_err()
            .contains("omitted")
    );
}

#[test]
fn snapshot_rules_and_bounds_are_well_formed() {
    assert!(snapshot_valid(&snapshot()).is_ok());
    for (field, value) in [
        ("standards", json!([{"id": "a"}, {"id": "a"}])),
        ("standards", json!([{"level": "check"}])),
        ("standards", json!({})),
        (
            "guides",
            json!([{"path": "README.md", "text": "", "changed": false}]),
        ),
        (
            "guides",
            json!([{"path": "../REVIEW.md", "text": "", "changed": false}]),
        ),
        ("guides", json!([{"path": "REVIEW.md", "text": ""}])),
        ("bounds", json!({})),
        ("bounds", json!({"maxFindings": 0})),
        ("bounds", json!({"minSeverity": "info"})),
        ("bounds", json!({"maxFindings": 2, "other": 1})),
    ] {
        let mut changed = snapshot();
        changed[field] = value.clone();
        assert!(snapshot_valid(&changed).is_err(), "{field}: {value}");
    }
}
