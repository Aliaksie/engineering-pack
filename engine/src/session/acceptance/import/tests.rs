use super::*;
use crate::session::acceptance::{coverage, validate_contract};

const AT: &str = "2026-12-15T10:00:00Z";

fn document(path: &str, text: &str) -> Document {
    Document {
        path: path.into(),
        text: text.into(),
        identity: crate::hash(text.as_bytes()),
    }
}

fn request(documents: Vec<Document>, changes: Vec<Change>) -> Value {
    import(&Request {
        documents,
        changes,
        previous: None,
        intent: None,
        observed_at: AT,
    })
    .expect("imports")
}

fn ids(result: &Value) -> Vec<String> {
    result["contract"]["criteria"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap().to_owned())
        .collect()
}

fn reasons(result: &Value) -> Vec<String> {
    result["review"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            format!(
                "{}:{} {}",
                r["path"].as_str().unwrap(),
                r["line"],
                r["reason"].as_str().unwrap()
            )
        })
        .collect()
}

const STORY_SPEC: &str = "# Feature Specification: Cancel an order

## User Scenarios & Testing

### User Story 1 - Cancel before shipping (Priority: P1)

A customer cancels an order that has not shipped.

**Acceptance Scenarios**:

1. **Given** an unshipped order, **When** the customer cancels it, **Then** the order is cancelled
2. **Given** a shipped order, **When** the customer cancels it,
   **Then** cancellation is refused

### Edge Cases

- What happens when the order ships during cancellation?

## Requirements

### Functional Requirements

- **FR-001**: System MUST allow cancellation within [NEEDS CLARIFICATION: cancellation window not specified]
- **FR-002**: System MUST refund the payment of a cancelled order

```text
- **FR-999**: inside a code block, not a criterion
```
";

#[test]
fn a_story_spec_yields_its_scenarios_and_requirements_with_lines() {
    let result = request(
        vec![document("specs/001-cancel/spec.md", STORY_SPEC)],
        vec![],
    );
    assert_eq!(
        ids(&result),
        [
            "001-cancel/us1-as1",
            "001-cancel/us1-as2",
            "001-cancel/FR-001",
            "001-cancel/FR-002"
        ]
    );
    let contract = &result["contract"];
    validate_contract(contract).unwrap();
    // Original text, continuation lines joined; source cites path and line with the file hash.
    assert_eq!(
        contract["criteria"][1]["description"],
        "**Given** a shipped order, **When** the customer cancels it, **Then** cancellation is refused"
    );
    let source = &contract["context"]["sources"][1];
    assert_eq!(source["kind"], "specification");
    assert_eq!(source["reference"], "specs/001-cancel/spec.md:12");
    assert_eq!(source["identity"], crate::hash(STORY_SPEC.as_bytes()));
    assert_eq!(source["status"], "accepted");
    assert_eq!(contract["criteria"][1]["sourceIds"], json!(["spec-2"]));
    assert_eq!(result["criteria"][2]["line"], 23);
    // A clarification marker is a blocking open decision, citing where it is.
    assert_eq!(
        contract["decisions"],
        json!([{
            "id": "clarify:cancellation-window-not-specified",
            "description": "specs/001-cancel/spec.md:23: cancellation window not specified",
            "blocking": true, "resolved": false,
        }])
    );
    assert!(result["review"].as_array().unwrap().is_empty());
}

#[test]
fn an_open_clarification_keeps_the_contract_incomplete_whatever_the_evidence() {
    let result = request(
        vec![document("specs/001-cancel/spec.md", STORY_SPEC)],
        vec![],
    );
    let contract = &result["contract"];
    let digest = contract_digest(contract).unwrap();
    let records: Vec<Value> = ids(&result)
        .iter()
        .enumerate()
        .map(|(index, id)| {
            json!({
                "id": format!("e{index}"), "criterionIds": [id], "scope": ["."], "contract": digest,
                "binding": {"kind": "repository", "identity": "tree"}, "kind": "check",
                "checkId": CHECK, "artifact": "test-output.txt", "reporter": "qa", "basis": "ran the suite", "support": "verified",
                "execution": "passed", "observedAt": AT,
                "tests": {"runner": "cargo", "executed": 1, "source": "observed"},
            })
        })
        .collect();
    let ledger = json!({"formatVersion": 2, "records": records});
    let current = json!({"kind": "repository", "identity": "tree"});
    let covered = coverage(
        Some(contract),
        Some(&ledger),
        &current,
        crate::session::acceptance::Held::NOTHING,
    )
    .unwrap();
    assert!(
        covered["criteria"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["status"] == "verified")
    );
    assert_eq!(
        covered["decisions"],
        json!(["clarify:cancellation-window-not-specified"])
    );
    assert_eq!(covered["complete"], false);
}

const BASE: &str = "# auth Specification

## Purpose
Authentication.

## Requirements

### Requirement: User Login
The system SHALL issue a session on valid credentials.

#### Scenario: Valid credentials
- **WHEN** a user submits valid credentials
- **THEN** a session is issued

#### Scenario: Invalid credentials
- **WHEN** a user submits a wrong password
- **THEN** an error is shown

### Requirement: Remember Me
The system SHALL keep a session for 30 days when asked.

### Requirement: Legacy Tokens
The system SHALL accept legacy tokens.

### Requirement: Audit
The system SHALL log each login.
";

const CHANGE: &str = "# Delta for auth

## ADDED Requirements

### Requirement: Two-Factor
The system SHALL ask for a second factor.

#### Scenario: OTP required
- **WHEN** a user with two-factor logs in
- **THEN** a one-time code is requested

### Requirement: Audit
The system SHALL log twice.

## MODIFIED Requirements

### Requirement: User Login
The system SHALL issue a session on valid credentials.

#### Scenario: Valid credentials
- **WHEN** a user submits valid credentials
- **THEN** a session is issued

#### Scenario: Invalid credentials
- **WHEN** a user submits a wrong password
- **THEN** the account locks after five attempts

### Requirement: Password Rules
The system SHALL require 12 characters.

## REMOVED Requirements

### Requirement: Legacy Tokens
**Reason**: replaced by sessions

## RENAMED Requirements

- FROM: `### Requirement: Remember Me`
- TO: `### Requirement: Persistent Session`
";

fn change(base: Option<&str>) -> Change {
    Change {
        document: document("openspec/changes/add-2fa/specs/auth/spec.md", CHANGE),
        base_path: "openspec/specs/auth/spec.md".into(),
        base: base.map(|text| document("openspec/specs/auth/spec.md", text)),
    }
}

#[test]
fn a_change_applies_to_its_base_and_keeps_removed_criteria_in_history() {
    let result = request(vec![], vec![change(Some(BASE))]);
    assert_eq!(
        ids(&result),
        [
            "auth/user-login/valid-credentials",
            "auth/user-login/invalid-credentials",
            "auth/persistent-session",
            "auth/audit",
            "auth/two-factor/otp-required",
        ]
    );
    let entries = result["criteria"].as_array().unwrap();
    let by = |id: &str| entries.iter().find(|e| e["id"] == id).unwrap().clone();
    assert_eq!(
        by("auth/user-login/invalid-credentials")["change"],
        "modified"
    );
    assert_eq!(
        by("auth/user-login/invalid-credentials")["status"],
        "proposed"
    );
    assert_eq!(
        by("auth/user-login/invalid-credentials")["path"],
        "openspec/changes/add-2fa/specs/auth/spec.md"
    );
    assert_eq!(
        by("auth/user-login/valid-credentials")["change"],
        Value::Null
    );
    assert_eq!(
        by("auth/user-login/valid-credentials")["path"],
        "openspec/specs/auth/spec.md"
    );
    assert_eq!(by("auth/persistent-session")["change"], "renamed");
    assert_eq!(
        by("auth/persistent-session")["path"],
        "openspec/specs/auth/spec.md"
    );
    assert_eq!(by("auth/audit")["status"], "accepted");
    assert_eq!(by("auth/two-factor/otp-required")["change"], "added");
    let history: Vec<(String, String)> = result["history"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| {
            let reason = h["reason"].as_str().unwrap();
            (
                h["id"].as_str().unwrap().to_owned(),
                reason[..reason.find(' ').unwrap()].to_owned(),
            )
        })
        .collect();
    assert_eq!(
        history,
        [
            (
                "auth/user-login/invalid-credentials".to_owned(),
                "superseded".to_owned()
            ),
            ("auth/legacy-tokens".to_owned(), "removed".to_owned()),
            ("auth/remember-me".to_owned(), "renamed".to_owned()),
        ]
    );
    let reasons = reasons(&result);
    assert_eq!(reasons.len(), 2, "{reasons:?}");
    assert!(reasons[0].contains(
        ":12 adds requirement \"Audit\", which openspec/specs/auth/spec.md already states"
    ));
    assert!(reasons[1].contains(":28 modifies requirement \"Password Rules\", which openspec/specs/auth/spec.md does not state"));
    validate_contract(&result["contract"]).unwrap();
}

#[test]
fn a_change_without_its_base_adds_only_and_lists_the_rest_for_review() {
    let result = request(vec![], vec![change(None)]);
    assert_eq!(ids(&result), ["auth/two-factor/otp-required", "auth/audit"]);
    let reasons = reasons(&result);
    assert!(reasons.iter().any(|r| r.contains(
        "modifies requirement \"User Login\", but openspec/specs/auth/spec.md does not exist"
    )));
    assert!(
        reasons
            .iter()
            .any(|r| r.contains("removes requirement \"Legacy Tokens\""))
    );
    assert!(
        reasons
            .iter()
            .any(|r| r.contains("renames requirement \"Remember Me\""))
    );
}

#[test]
fn a_base_named_as_a_document_is_read_once_with_its_change() {
    let result = request(
        vec![document("openspec/specs/auth/spec.md", BASE)],
        vec![change(Some(BASE))],
    );
    assert_eq!(ids(&result).len(), 5);
}

#[test]
fn a_change_document_alone_is_listed_for_review() {
    let result = request(
        vec![document(
            "openspec/changes/add-2fa/specs/auth/spec.md",
            CHANGE,
        )],
        vec![],
    );
    assert!(result["contract"].is_null());
    assert!(reasons(&result)[0].contains("is a change document"));
}

const FEATURE: &str = "@billing
Feature: Refunds

  Background:
    Given a paid order

  Scenario: Full refund
    Given the order is unshipped
    When the customer asks for a refund
    Then the whole amount is returned
    \"\"\"
    Then not a step
    \"\"\"

  Rule: Partial refunds

    Scenario Outline: Partial refund of <items>
      When the customer returns <items>
      Then <amount> is returned

      Examples:
        | items | amount |
        | 1     | 10     |

    Example: Full refund
      Then nothing else happens
";

#[test]
fn a_feature_file_yields_one_criterion_per_scenario_with_its_steps() {
    let result = request(vec![document("features/refunds.feature", FEATURE)], vec![]);
    assert_eq!(
        ids(&result),
        [
            "refunds/full-refund",
            "refunds/partial-refunds/partial-refund-of-items",
            "refunds/partial-refunds/full-refund",
        ]
    );
    let criteria = &result["contract"]["criteria"];
    assert_eq!(
        criteria[0]["description"],
        "Scenario: Full refund — Given the order is unshipped When the customer asks for a refund Then the whole amount is returned"
    );
    assert_eq!(
        criteria[1]["description"],
        "Scenario Outline: Partial refund of <items> — When the customer returns <items> Then <amount> is returned"
    );
    assert_eq!(result["criteria"][1]["line"], 17);
}

#[test]
fn a_feature_in_another_language_is_listed_for_review() {
    let result = request(
        vec![document(
            "features/x.feature",
            "# language: de\nFunktionalität: x\n",
        )],
        vec![],
    );
    assert!(result["contract"].is_null());
    assert_eq!(
        reasons(&result),
        [
            "features/x.feature:1 uses Gherkin keywords of language de; only English keywords are read"
        ]
    );
}

#[test]
fn a_criterion_too_long_for_a_contract_carries_its_heading() {
    let long = format!("Feature: f\nScenario: Long\n  Given {}\n", "x ".repeat(400));
    let result = request(vec![document("f.feature", &long)], vec![]);
    assert_eq!(
        result["contract"]["criteria"][0]["description"],
        "Scenario: Long"
    );
    assert_eq!(result["criteria"][0]["text"], "heading");
}

#[test]
fn criteria_past_the_contract_are_counted() {
    let text: String = (1..=40)
        .map(|n| format!("- **FR-{n:03}**: System MUST do thing {n}\n"))
        .collect();
    let result = request(vec![document("specs/big/spec.md", &text)], vec![]);
    assert_eq!(ids(&result).len(), MAX);
    assert_eq!(result["omitted"], 8);
    assert_eq!(result["contract"]["context"]["coverage"], "incomplete");
}

#[test]
fn the_same_criterion_in_two_documents_is_shown_once() {
    let result = request(
        vec![
            document("a/x.feature", "Feature: a\nScenario: Same\n  Then y\n"),
            document("b/x.feature", "Feature: b\nScenario: Same\n  Then z\n"),
        ],
        vec![],
    );
    assert_eq!(ids(&result), ["x/same"]);
    assert_eq!(
        reasons(&result),
        ["b/x.feature:2 states criterion x/same again; a/x.feature:2 is kept"]
    );
}

#[test]
fn a_previous_contract_is_compared_and_its_own_decisions_carried() {
    let first = request(
        vec![document("specs/001-cancel/spec.md", STORY_SPEC)],
        vec![],
    );
    let mut previous = first["contract"].clone();
    previous["decisions"].as_array_mut().unwrap().push(json!({
        "id": "window", "description": "Product decides the window", "blocking": true, "resolved": false,
    }));
    previous["decisions"][0]["resolved"] = json!(true);
    let revised = STORY_SPEC
        .replace("refund the payment", "refund the full payment")
        .replace("- **FR-001**: System MUST allow cancellation within [NEEDS CLARIFICATION: cancellation window not specified]\n", "- **FR-003**: System MUST email a receipt\n");
    let result = import(&Request {
        documents: vec![document("specs/001-cancel/spec.md", &revised)],
        changes: vec![],
        previous: Some(&previous),
        intent: Some("Cancel orders"),
        observed_at: AT,
    })
    .unwrap();
    let revision = &result["revision"];
    assert_eq!(revision["added"], json!(["001-cancel/FR-003"]));
    assert_eq!(revision["modified"], json!(["001-cancel/FR-002"]));
    assert_eq!(revision["removed"], json!(["001-cancel/FR-001"]));
    assert_eq!(
        revision["unchanged"],
        json!(["001-cancel/us1-as1", "001-cancel/us1-as2"])
    );
    assert_eq!(revision["evidence"], "stale");
    // The marker is gone from the specification; the decision the reviewer added stays open.
    assert_eq!(
        result["contract"]["decisions"],
        json!([{"id": "window", "description": "Product decides the window", "blocking": true, "resolved": false}])
    );
    assert_eq!(result["contract"]["intent"], "Cancel orders");
}

#[test]
fn a_requirement_without_text_or_scenarios_is_listed_for_review() {
    let result = request(
        vec![document(
            "openspec/specs/x/spec.md",
            "### Requirement: Empty\n\n### Requirement: Full\nThe system SHALL work.\n",
        )],
        vec![],
    );
    assert_eq!(ids(&result), ["x/full"]);
    assert_eq!(
        reasons(&result),
        ["openspec/specs/x/spec.md:1 requirement \"Empty\" states neither text nor scenarios"]
    );
}

#[test]
fn a_change_criterion_outside_a_change_section_is_listed_for_review() {
    let text = "## ADDED Requirements\n### Requirement: New\nThe system SHALL be new.\n\n## Notes\n### Requirement: Stray\nThe system SHALL stray.\n";
    let result = request(
        vec![],
        vec![Change {
            document: document("openspec/changes/c/specs/x/spec.md", text),
            base_path: "openspec/specs/x/spec.md".into(),
            base: None,
        }],
    );
    assert_eq!(ids(&result), ["x/new"]);
    assert_eq!(
        reasons(&result),
        [
            "openspec/changes/c/specs/x/spec.md:6 states a criterion outside an ADDED or MODIFIED requirement"
        ]
    );
}

#[test]
fn a_name_in_any_script_keeps_its_id_when_lines_move() {
    let text = "Feature: f\nScenario: Отмена заказа\n  Then ok\n";
    let first = request(vec![document("f.feature", text)], vec![]);
    let moved = request(
        vec![document("f.feature", &format!("# note\n\n{text}"))],
        vec![],
    );
    assert_eq!(ids(&first), ["f/отмена-заказа"]);
    assert_eq!(ids(&moved), ids(&first));
    let marked = request(
        vec![document(
            "specs/x/spec.md",
            "- **FR-001**: within [NEEDS CLARIFICATION: ???]\n",
        )],
        vec![],
    );
    assert_eq!(
        marked["contract"]["decisions"][0]["id"],
        "clarify:needs-clarification"
    );
}

#[test]
fn a_requirement_statement_keeps_its_list_and_a_story_ends_at_its_level() {
    let text = "### Requirement: Cancel\nThe system SHALL cancel:\n- within 24h\n- before shipping\n\n## User Stories\n### User Story 3 - x\n**Acceptance Scenarios**:\n1. one\n## Success Criteria\n### Acceptance Criteria\n- two\n";
    let result = request(vec![document("specs/x/spec.md", text)], vec![]);
    assert_eq!(ids(&result), ["x/cancel", "x/us3-as1", "x/as1"]);
    assert_eq!(
        result["contract"]["criteria"][0]["description"],
        "The system SHALL cancel: within 24h before shipping"
    );
}

#[test]
fn a_criterion_whose_name_a_contract_cannot_hold_is_listed_for_review() {
    let text = format!(
        "Feature: f\nScenario: {}\n  Given {}\nScenario: Fine\n  Then ok\n",
        "n".repeat(600),
        "x ".repeat(300)
    );
    let result = request(vec![document("f.feature", &text)], vec![]);
    assert_eq!(ids(&result), ["f/fine"]);
    assert!(reasons(&result)[0].starts_with("f.feature:2 states criterion"));
}
