//! Replay of the frozen acceptance-view corpus (`tests/fixtures/runtime/view-contracts.json`)
//! captured from the JS engine. Results compare as serialized JSON, so key order is part of
//! the contract; the `qa:`, `product:` and `acceptance:` reasons, each message's first word,
//! compare exactly.
//!
//! Edited in the corpus itself: `qa:evidence-invalid` probes an unsupported ledger version
//! and names version 3 since ledger format 2 (test counts per record) became valid.
//! Each criterion in the QA, product and architecture results carries `sources`, the context
//! sources it cites, added to the views after the capture; the results are otherwise as captured.
//!
//! Edited in the corpus itself: a check criterion whose pass is only reported is `unknown`
//! (`reported-only`), not verified, so work completed on such a pass reads as unfinished.
use craft_engine::session::acceptance::Held;
use craft_engine::session::views::{self, Reader};
use craft_engine::values::normalize_numbers;
use serde_json::Value;

/// Intentional corrections over the captured JavaScript, by case ID, with the new reason.
/// A QA view without a contract was reported as invalid probes; it names the contract now.
const CORRECTIONS: &[(&str, &str)] = &[
    ("qa:contract-null", "qa:missing-contract"),
    ("qa:contract-missing", "qa:missing-contract"),
    ("qa:empty", "qa:missing-contract"),
];

/// A failure's reason: its first word; what follows locates it and is not compared.
fn reason_of(message: &str) -> &str {
    craft_engine::session::acceptance::reason(message)
}

/// The views take a boolean; JS checked the type of `blockers` after the documents.
fn run(view: &str, input: &Value) -> Result<Value, String> {
    let blockers = input.get("blockers");
    let held = Held {
        blockers: blockers == Some(&Value::Bool(true)),
        ..Held::NOTHING
    };
    let result = match view {
        "qa" => views::qa(
            input.get("contract"),
            input.get("evidence"),
            input.get("current").unwrap_or(&Value::Null),
            input.get("probes"),
            held,
        ),
        reader => views::reader(
            if reader == "product" {
                Reader::Product
            } else {
                Reader::Architecture
            },
            input.get("contract"),
            input.get("evidence"),
            input.get("current").unwrap_or(&Value::Null),
            input.get("focus"),
            held,
        ),
    }?;
    if blockers.is_some_and(|b| !b.is_boolean()) {
        return Err("acceptance:invalid-value".into());
    }
    Ok(result)
}

#[test]
fn frozen_view_contracts() {
    let corpus: Value = serde_json::from_str(include_str!(
        "../../tests/fixtures/runtime/view-contracts.json"
    ))
    .unwrap();
    let cases = corpus["cases"].as_array().unwrap();
    let (mut failures, mut corrected) = (Vec::new(), 0);
    for case in cases {
        let id = case["id"].as_str().unwrap();
        let mut input = case["input"].clone();
        normalize_numbers(&mut input);
        let actual = run(case["view"].as_str().unwrap(), &input);
        let expected = &case["response"];
        let matches = if let Some((_, reason)) = CORRECTIONS.iter().find(|(c, _)| *c == id) {
            corrected += 1;
            actual.as_ref().err().map(|m| reason_of(m)) == Some(*reason)
        } else if expected["ok"] == true {
            actual.as_ref().is_ok_and(|result| {
                serde_json::to_string(result).unwrap()
                    == serde_json::to_string(&expected["result"]).unwrap()
            })
        } else {
            actual.as_ref().err().map(|m| reason_of(m)) == expected["error"]["message"].as_str()
        };
        if !matches {
            failures.push(format!("{id}: expected {expected}, got {actual:?}"));
        }
    }
    assert_eq!(corrected, CORRECTIONS.len());
    assert_eq!(cases.len(), 157);
    assert!(
        failures.is_empty(),
        "{} of {} cases differ:\n{}",
        failures.len(),
        cases.len(),
        failures.join("\n")
    );
}
