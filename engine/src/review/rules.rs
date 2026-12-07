//! The rules a review answers to: the project's declared standards that cover the change and
//! the REVIEW.md guides above it, as the snapshot records them, and the reader's bounds on
//! how much the review reports. Each finding names the rule it rests on, or says it rests on
//! none, and the review says which rules it checked and which it could not. The checks are
//! structural: whether a rule was really checked stays the reviewer's claim.
use crate::values::{js_blank, safe_integer};
use serde_json::{Map, Value, json};

/// The file name of a review guide; one may sit at the root and in any folder.
pub const GUIDE: &str = "REVIEW.md";
/// The most guide text a snapshot keeps of one file.
pub const GUIDE_BYTES: usize = 64 * 1024;
/// The most findings a reader may ask a review to bound itself to.
const MAX_FINDINGS: u64 = 1000;

/// The guide paths that apply to `files`: the root guide, then the guide of every folder
/// above a changed file, shallowest first.
pub fn guide_paths(files: &[String]) -> Vec<String> {
    let mut paths = vec![GUIDE.to_string()];
    for file in files {
        let folders: Vec<&str> = file.split('/').collect();
        for depth in 1..folders.len() {
            let path = format!("{}/{GUIDE}", folders[..depth].join("/"));
            if !paths.contains(&path) {
                paths.push(path);
            }
        }
    }
    paths.sort_by(|a, b| {
        let depth = |path: &str| path.matches('/').count();
        depth(a).cmp(&depth(b)).then_with(|| a.cmp(b))
    });
    paths
}

/// The `bounds` a reader sets: at most `max_findings` findings, none below `min_severity`.
/// `None` when neither is given.
pub fn bounds(
    max_findings: Option<&str>,
    min_severity: Option<&str>,
    severities: &[&str],
) -> Result<Option<Value>, String> {
    let mut bounds = Map::new();
    if let Some(text) = max_findings {
        let count = text
            .parse::<u64>()
            .ok()
            .filter(|count| (1..=MAX_FINDINGS).contains(count))
            .ok_or(format!(
                "--max-findings must be a whole number from 1 to {MAX_FINDINGS}"
            ))?;
        bounds.insert("maxFindings".into(), json!(count));
    }
    if let Some(severity) = min_severity {
        if !severities.contains(&severity) {
            return Err(format!(
                "--min-severity must be one of {}",
                severities.join(", ")
            ));
        }
        bounds.insert("minSeverity".into(), json!(severity));
    }
    Ok((!bounds.is_empty()).then_some(Value::Object(bounds)))
}

/// Whether a snapshot carries rules the review must answer to.
pub fn carries_rules(snapshot: &Value) -> bool {
    snapshot.get("standards").is_some() || snapshot.get("guides").is_some()
}

fn nonblank(value: &Value) -> bool {
    value.as_str().is_some_and(|text| !js_blank(text))
}

/// Validate the snapshot's `standards`, `guides` and `bounds`, where present.
pub fn validate_snapshot(snapshot: &Value, severities: &[&str]) -> Result<(), String> {
    if let Some(standards) = snapshot.get("standards") {
        let valid = standards.as_array().is_some_and(|list| {
            list.iter().enumerate().all(|(index, standard)| {
                nonblank(&standard["id"])
                    && !list[..index]
                        .iter()
                        .any(|earlier| earlier["id"] == standard["id"])
            })
        });
        if !valid {
            return Err("snapshot standards need unique ids".into());
        }
    }
    if let Some(guides) = snapshot.get("guides") {
        let valid = guides.as_array().is_some_and(|list| {
            list.iter().enumerate().all(|(index, guide)| {
                guide["path"].as_str().is_some_and(|path| {
                    (path == GUIDE || path.ends_with(&format!("/{GUIDE}")))
                        && !path.starts_with('/')
                        && !path.split('/').any(|part| part == "..")
                }) && guide["text"].is_string()
                    && guide["changed"].is_boolean()
                    && !list[..index]
                        .iter()
                        .any(|earlier| earlier["path"] == guide["path"])
            })
        });
        if !valid {
            return Err("snapshot guides need unique REVIEW.md paths, text and changed".into());
        }
    }
    if let Some(bounds) = snapshot.get("bounds") {
        let max = bounds.get("maxFindings");
        let min = bounds.get("minSeverity");
        let valid = bounds.as_object().is_some_and(|fields| {
            !fields.is_empty()
                && fields
                    .keys()
                    .all(|key| key == "maxFindings" || key == "minSeverity")
        }) && max.is_none_or(|max| {
            safe_integer(max).is_some_and(|count| count >= 1 && count as u64 <= MAX_FINDINGS)
        }) && min
            .is_none_or(|min| min.as_str().is_some_and(|s| severities.contains(&s)));
        if !valid {
            return Err("snapshot bounds are invalid".into());
        }
    }
    Ok(())
}

/// The ids a finding may cite and coverage must account for: standard ids, then guide paths.
fn rule_ids(snapshot: &Value) -> Vec<&str> {
    let ids = |field: &str, key: &'static str| {
        snapshot[field]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(move |entry| entry[key].as_str())
    };
    ids("standards", "id")
        .chain(ids("guides", "path"))
        .collect()
}

/// The findings within the snapshot's bounds, and an optional `omitted` count.
pub fn check_bounds(
    snapshot: &Value,
    review: &Value,
    severities: &[&str],
) -> Result<Option<Value>, String> {
    let findings = review["findings"].as_array().map_or(&[][..], Vec::as_slice);
    let bounds = &snapshot["bounds"];
    if let Some(max) = safe_integer(&bounds["maxFindings"])
        && findings.len() as i64 > max
    {
        return Err(format!(
            "the review reports {} findings; the reader asked for at most {max}: keep the most severe and count the rest in omitted",
            findings.len()
        ));
    }
    if let Some(min) = bounds["minSeverity"].as_str() {
        let floor = severities.iter().position(|s| *s == min).unwrap_or(0);
        let below = findings.iter().any(|finding| {
            finding["severity"]
                .as_str()
                .and_then(|severity| severities.iter().position(|s| *s == severity))
                .is_some_and(|rank| rank > floor)
        });
        if below {
            return Err(format!(
                "a finding is below the reader's minimum severity {min}: leave it out and count it in omitted"
            ));
        }
    }
    match review.get("omitted") {
        None => Ok(None),
        Some(omitted) if safe_integer(omitted).is_some_and(|count| count >= 0) => {
            Ok(Some(omitted.clone()))
        }
        Some(_) => Err("review omitted must be a whole number of findings left out".into()),
    }
}

/// The rules part of a review verdict: which rules the review checked and could not, and
/// how many findings rest on each rule or on none.
pub fn check_rules(snapshot: &Value, review: &Value) -> Result<Value, String> {
    let ids = rule_ids(snapshot);
    let findings = review["findings"].as_array().map_or(&[][..], Vec::as_slice);
    let mut cited = Map::new();
    let mut unruled = 0u64;
    for finding in findings {
        let id = finding["id"].as_str().unwrap_or_default();
        match finding.get("rule") {
            Some(Value::Null) => unruled += 1,
            Some(Value::String(rule)) if ids.contains(&rule.as_str()) => {
                let count = cited.entry(rule.clone()).or_insert(json!(0));
                *count = json!(count.as_u64().unwrap_or(0) + 1);
            }
            Some(Value::String(rule)) => {
                return Err(format!(
                    "finding {id} cites {rule}, which is not a standard or guide of this snapshot"
                ));
            }
            _ => {
                return Err(format!(
                    "finding {id} needs rule: the standard id or guide path it rests on, or null for none"
                ));
            }
        }
    }
    // With no rule to account for, a review need not say so.
    let none = json!({"checked": [], "unchecked": []});
    let coverage = match review.get("coverage") {
        None if ids.is_empty() => &none,
        _ => &review["coverage"],
    };
    let checked = coverage["checked"].as_array();
    let unchecked = coverage["unchecked"].as_array();
    let (Some(checked), Some(unchecked)) = (checked, unchecked) else {
        return Err(
            "review coverage needs checked and unchecked: every standard and guide of the snapshot in one of them"
                .into(),
        );
    };
    if !coverage.as_object().is_some_and(|fields| fields.len() == 2) {
        return Err("review coverage holds only checked and unchecked".into());
    }
    for entry in unchecked {
        if !nonblank(&entry["reason"]) {
            return Err(
                "an unchecked rule needs its id and the reason it could not be checked".into(),
            );
        }
    }
    let named = checked
        .iter()
        .map(Value::as_str)
        .chain(unchecked.iter().map(|entry| entry["id"].as_str()));
    let mut accounted: Vec<&str> = Vec::new();
    for id in named {
        let id = id.filter(|id| ids.contains(id)).ok_or(
            "review coverage names a rule that is not a standard or guide of this snapshot",
        )?;
        if accounted.contains(&id) {
            return Err(format!("review coverage names {id} twice"));
        }
        accounted.push(id);
    }
    if let Some(missing) = ids.iter().find(|id| !accounted.contains(id)) {
        return Err(format!(
            "review coverage does not say whether {missing} was checked"
        ));
    }
    Ok(json!({
        "checked": checked,
        "unchecked": unchecked,
        "findings": cited,
        "unruledFindings": unruled,
    }))
}

#[cfg(test)]
mod tests;
