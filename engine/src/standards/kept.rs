//! Rules the user stated in a session and asked to keep ("never touch the migrations"):
//! a repository's record, kept until the user drops it and restated whenever the session's
//! context is rebuilt. Records only; nothing here checks a rule against a change.
use crate::values::text;
use serde_json::{Value, json};

type Result<T = ()> = std::result::Result<T, String>;

/// Rules one repository keeps; keeping more is refused rather than silently dropping one.
pub const KEPT: usize = 16;
/// UTF-8 bytes of all kept rule texts together, so restating them leaves room in a hook's
/// context for the task records they come back with.
pub const RULES_BYTES: usize = 4096;
/// Serialized bytes of the record: [`RULES_BYTES`] of rules with their ids and times.
pub const RECORD_BYTES: usize = 16 * 1024;

/// An empty record.
pub fn empty() -> Value {
    json!({"formatVersion": 1, "rules": [], "next": 1})
}

/// Whether a saved record is well formed.
pub fn validate(record: &Value) -> Result {
    let rules = record["rules"].as_array();
    let valid = record["formatVersion"] == 1
        && record["next"].as_u64().is_some_and(|n| n >= 1)
        && rules.is_some_and(|rules| {
            rules.len() <= KEPT
                && bytes(rules) <= RULES_BYTES
                && rules.iter().all(|rule| {
                    text(&rule["id"])
                        && text(&rule["text"])
                        && rule["at"].as_str().is_some_and(|at| !at.is_empty())
                })
        });
    if valid {
        Ok(())
    } else {
        Err("invalid kept rules".into())
    }
}

fn bytes(rules: &[Value]) -> usize {
    rules
        .iter()
        .filter_map(|r| r["text"].as_str())
        .map(str::len)
        .sum()
}

/// Keep `rule` in `record` at `at`; returns the stored rule. The same text kept again is
/// the rule already kept, not a second copy.
pub fn keep(record: &mut Value, rule: &str, at: &str) -> Result<Value> {
    let rule = rule.trim();
    if !text(&json!(rule)) {
        return Err("a kept rule is 1..512 characters without control characters".into());
    }
    validate(record)?;
    let rules = record["rules"].as_array().expect("validated");
    if let Some(found) = rules.iter().find(|r| r["text"] == rule) {
        return Ok(found.clone());
    }
    if rules.len() >= KEPT || bytes(rules) + rule.len() > RULES_BYTES {
        return Err(format!(
            "at most {KEPT} rules of {RULES_BYTES} bytes together are kept; drop one before keeping another"
        ));
    }
    let next = record["next"].as_u64().expect("validated");
    let kept = json!({"id": format!("r{next}"), "text": rule, "at": at});
    record["rules"]
        .as_array_mut()
        .expect("validated")
        .push(kept.clone());
    record["next"] = json!(next + 1);
    Ok(kept)
}

/// Drop the rule `id` from `record`; returns the dropped rule.
pub fn drop(record: &mut Value, id: &str) -> Result<Value> {
    validate(record)?;
    let rules = record["rules"].as_array_mut().expect("validated");
    let at = rules
        .iter()
        .position(|r| r["id"] == id)
        .ok_or_else(|| format!("no kept rule {id}; list them with --list"))?;
    Ok(rules.remove(at))
}

/// The rules as a session's context restates them: id and text, oldest first.
pub fn shown(record: &Value) -> Vec<Value> {
    record["rules"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|rule| json!({"id": rule["id"], "text": rule["text"]}))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: &str = "2026-12-03T00:00:00.000Z";

    #[test]
    fn a_rule_is_kept_listed_and_dropped_by_id() {
        let mut record = empty();
        let kept = keep(&mut record, "  Never touch the migrations ", AT).unwrap();
        assert_eq!(kept["id"], "r1");
        assert_eq!(kept["text"], "Never touch the migrations");
        keep(&mut record, "Run the linter before committing", AT).unwrap();
        assert_eq!(
            shown(&record),
            [
                json!({"id": "r1", "text": "Never touch the migrations"}),
                json!({"id": "r2", "text": "Run the linter before committing"})
            ]
        );
        assert_eq!(drop(&mut record, "r1").unwrap()["id"], "r1");
        // An id is never reused, so a dropped rule's id cannot name a later one.
        assert_eq!(keep(&mut record, "Another", AT).unwrap()["id"], "r3");
        assert!(
            drop(&mut record, "r1")
                .unwrap_err()
                .contains("no kept rule r1")
        );
        validate(&record).unwrap();
    }

    #[test]
    fn the_same_rule_kept_twice_is_one_rule() {
        let mut record = empty();
        keep(&mut record, "Never touch the migrations", AT).unwrap();
        let again = keep(&mut record, "Never touch the migrations", AT).unwrap();
        assert_eq!(again["id"], "r1");
        assert_eq!(shown(&record).len(), 1);
    }

    #[test]
    fn keeping_past_the_bound_or_invalid_text_is_refused() {
        let mut record = empty();
        for n in 0..KEPT {
            keep(&mut record, &format!("Rule {n}"), AT).unwrap();
        }
        let refused = keep(&mut record, "one more", AT).unwrap_err();
        assert!(refused.contains("at most"));
        assert_eq!(shown(&record).len(), KEPT);
        assert!(keep(&mut empty(), "  ", AT).is_err());
        assert!(keep(&mut empty(), "line\nbreak", AT).is_err());
        assert!(keep(&mut empty(), &"x".repeat(513), AT).is_err());
        let mut long = empty();
        let rule = "x".repeat(510);
        for n in 0..8 {
            keep(&mut long, &format!("{n}{}", &rule[1..]), AT).unwrap();
        }
        assert!(
            keep(&mut long, &"y".repeat(RULES_BYTES - 8 * 510 + 1), AT)
                .unwrap_err()
                .contains("bytes together")
        );
        assert!(long.to_string().len() < RECORD_BYTES);
    }

    #[test]
    fn a_malformed_record_is_invalid() {
        assert!(
            validate(&json!({"formatVersion": 1, "rules": [{"id": "r1"}], "next": 2})).is_err()
        );
        assert!(validate(&json!({"rules": []})).is_err());
        assert!(keep(&mut json!({}), "x", AT).is_err());
        validate(&empty()).unwrap();
    }
}
