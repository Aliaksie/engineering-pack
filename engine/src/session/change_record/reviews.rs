//! What the reviews of a session say of its change, repository by repository. A review counts
//! for the repository it was prepared in, and only when its range holds everything the
//! session changed there. Findings of a review that requested changes stay open until a later
//! review of the whole change names each of them.
//!
//! A kept result is `{baseSha, headSha, mergeBase, repository, folder, recommendation, findings,
//! at}`; one an earlier release kept has no `repository` or `folder`, so what it covered cannot
//! be told. A repository fact is `{path, id, folder, start, head, uncommitted, standards,
//! ancestors}`: its identity, the project's folder in it, the commit the session began on, the
//! one it is on, whether files are uncommitted (`null` when Git could not say), the ids of the review standards that cover what
//! changed there, and for each reviewed merge base whether it is `start` or before it, `null`
//! where Git could not say.
use super::{items, step};
use serde_json::{Value, json};

/// Results a session keeps, newest last.
pub const KEPT: usize = 8;
/// Open findings a session keeps; those beyond are kept as one without a name.
pub const OPEN: usize = 64;
/// A longer finding id is kept as its digest.
const ID_CHARS: usize = 64;

/// How much of a repository's change a review covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Coverage {
    /// All of it, as it is now.
    Whole,
    /// All that is committed; files are uncommitted.
    Uncommitted,
    /// Its range starts early enough and ends before the current commit.
    Earlier,
    /// Nothing, or less than the session's change.
    Part,
    /// Another repository.
    Other,
    /// Craft cannot compare the two.
    Unknown,
}

impl Coverage {
    pub fn name(self) -> &'static str {
        match self {
            Self::Whole => "whole",
            Self::Uncommitted => "uncommitted",
            Self::Earlier => "earlier",
            Self::Part => "part",
            Self::Other => "other",
            Self::Unknown => "unknown",
        }
    }

    /// Whether the review saw every commit of the change, so it may close findings.
    fn committed(self) -> bool {
        matches!(self, Self::Whole | Self::Uncommitted)
    }

    /// The state of a review step that has no better evidence.
    fn state(self) -> &'static str {
        match self {
            Self::Uncommitted | Self::Earlier => "stale",
            Self::Part | Self::Other => "missing",
            Self::Whole | Self::Unknown => "unknown",
        }
    }
}

/// How much of `repository`'s change the kept `result` covers.
pub fn coverage(result: &Value, repository: &Value) -> Coverage {
    let head = &result["headSha"];
    let base = match &result["mergeBase"] {
        Value::Null => &result["baseSha"],
        base => base,
    };
    let known = !result["repository"].is_null();
    if known && !repository["id"].is_null() && result["repository"] != repository["id"] {
        return Coverage::Other;
    }
    if !head.is_null() && base == head {
        return Coverage::Part;
    }
    if head.is_null() || repository["head"].is_null() {
        return Coverage::Unknown;
    }
    let moved = head != &repository["head"];
    if !known || repository["id"].is_null() {
        // Whatever it covered, it is not a review of the current commit.
        return if moved {
            Coverage::Earlier
        } else {
            Coverage::Unknown
        };
    }
    // A review prepared in a folder reads that folder only.
    let (Some(folder), Some(project)) = (result["folder"].as_str(), repository["folder"].as_str())
    else {
        return Coverage::Unknown;
    };
    if !project.starts_with(folder) {
        return Coverage::Part;
    }
    match base
        .as_str()
        .and_then(|base| repository["ancestors"][base].as_bool())
    {
        None => Coverage::Unknown,
        Some(false) => Coverage::Part,
        Some(true) if moved => Coverage::Earlier,
        Some(true) if repository["uncommitted"] == true => Coverage::Uncommitted,
        Some(true) if repository["uncommitted"].is_null() => Coverage::Unknown,
        Some(true) => Coverage::Whole,
    }
}

/// How much `result` covers of the repository it is about, the first of `repositories` it is
/// not foreign to.
pub fn covered(result: &Value, repositories: &[Value]) -> Coverage {
    repositories
        .iter()
        .map(|repository| coverage(result, repository))
        .find(|coverage| *coverage != Coverage::Other)
        .unwrap_or(if repositories.is_empty() {
            Coverage::Unknown
        } else {
            Coverage::Other
        })
}

fn name(id: &str) -> String {
    if id.chars().count() <= ID_CHARS {
        id.to_owned()
    } else {
        crate::hash(id.as_bytes())
    }
}

/// The findings still open: `{repository, id}`, either `null` where it is not known. A record
/// of an earlier release keeps no ids: a review in it that requested changes leaves one open
/// finding without a name.
fn open(record: &Value) -> Vec<Value> {
    if let Some(open) = record["open"].as_array() {
        return open.clone();
    }
    let requested = items(&record["results"])
        .iter()
        .any(|result| result["recommendation"] == "request-changes");
    if requested {
        vec![json!({"repository": null, "id": null})]
    } else {
        Vec::new()
    }
}

/// `record` with `result` of the returned `review` added. A review that covers the change
/// closes the open findings it names, under `resolved` or, when it approves, among its own;
/// one that requests changes opens its findings.
pub fn kept(record: &Value, result: &Value, review: &Value, coverage: Coverage) -> Value {
    let repository = &result["repository"];
    let ids: Vec<String> = items(&review["findings"])
        .iter()
        .filter_map(|finding| finding["id"].as_str().map(name))
        .collect();
    let mut open = open(record);
    if coverage.committed() {
        let mut named: Vec<String> = items(&review["resolved"])
            .iter()
            .filter_map(|id| id.as_str().map(name))
            .collect();
        if result["recommendation"] == "approve" {
            named.extend(ids.iter().cloned());
        }
        open.retain(|entry| {
            let mine = entry["repository"].is_null() || &entry["repository"] == repository;
            // One without a name cannot be asked for: a review of the whole change answers it.
            let closed = entry["id"]
                .as_str()
                .is_none_or(|id| named.iter().any(|named| named == id));
            !(mine && closed)
        });
    }
    if result["recommendation"] == "request-changes" {
        let mut asked: Vec<Value> = ids.into_iter().map(Value::from).collect();
        if asked.is_empty() {
            asked.push(Value::Null);
        }
        for id in asked {
            let entry = json!({"repository": repository, "id": id});
            if !open.contains(&entry) {
                open.push(entry);
            }
        }
    }
    if open.len() > OPEN {
        let last = open[open.len() - 1]["repository"].clone();
        open.truncate(OPEN - 1);
        open.push(json!({"repository": last, "id": null}));
    }
    let mut results = items(&record["results"]).to_vec();
    results.push(result.clone());
    let excess = results.len().saturating_sub(KEPT);
    results.drain(..excess);
    json!({"formatVersion": 1, "results": results, "open": open})
}

/// The names of the open findings of `repository` in `record`, and whether any is open, named
/// or not.
pub fn unresolved(record: &Value, repository: &Value) -> (Vec<Value>, bool) {
    let mine: Vec<Value> = open(record)
        .into_iter()
        .filter(|entry| entry["repository"].is_null() || &entry["repository"] == repository)
        .collect();
    let any = !mine.is_empty();
    let named = mine
        .into_iter()
        .map(|entry| entry["id"].clone())
        .filter(|id| !id.is_null())
        .collect();
    (named, any)
}

/// What the reviews say of one repository: the state, the result it rests on and the names of
/// the findings left open.
struct Decided<'a> {
    state: &'static str,
    result: Option<&'a Value>,
    open: Vec<Value>,
}

/// The newest review of the whole change decides, unless a finding is still open; without one,
/// the newest review of the repository says why there is none.
fn decided<'a>(facts: &'a Value, repository: &Value) -> Decided<'a> {
    let (open, any) = unresolved(facts, &repository["id"]);
    let results: Vec<(&Value, Coverage)> = items(&facts["results"])
        .iter()
        .rev()
        .map(|result| (result, coverage(result, repository)))
        .filter(|(_, coverage)| *coverage != Coverage::Other)
        .collect();
    let whole = results
        .iter()
        .find(|(_, coverage)| *coverage == Coverage::Whole);
    let (state, result) = if let Some((result, _)) = whole {
        let state = match result["recommendation"].as_str() {
            _ if any => "failed",
            Some("approve") => "satisfied",
            Some("request-changes") => "failed",
            _ => "unknown",
        };
        (state, Some(*result))
    } else if let Some((result, coverage)) = results.first() {
        // Requested changes stand on the current commit, however little of it was read since.
        let standing = any
            && matches!(coverage, Coverage::Part | Coverage::Unknown)
            && result["headSha"] == repository["head"]
            && repository["uncommitted"] != true;
        let state = if standing { "failed" } else { coverage.state() };
        (state, Some(*result))
    } else {
        ("missing", None)
    };
    Decided {
        state,
        result,
        open,
    }
}

/// How far from met a state is, for the repository that decides a step.
fn distance(state: &str) -> usize {
    ["satisfied", "unknown", "missing", "stale", "failed"]
        .iter()
        .position(|known| *known == state)
        .unwrap_or(1)
}

/// Review standards whose checklist applies: each is as met as in the repository furthest from
/// it, among those where it covers what the session changed, or all of them when none is named.
/// Craft checks that a review of this revision exists and holds the whole change, not that its
/// findings are right.
pub(super) fn steps(facts: &Value) -> Vec<Value> {
    let facts = &facts["reviews"];
    let repositories = items(&facts["repositories"]);
    items(&facts["standards"])
        .iter()
        .map(|standard| {
            let id = standard["id"].as_str().unwrap_or("?");
            let mut entry = step(format!("review:{id}"), "review", format!("standard:{id}"));
            let covering: Vec<&Value> = repositories
                .iter()
                .filter(|repository| items(&repository["standards"]).contains(&standard["id"]))
                .collect();
            let asked = if covering.is_empty() {
                repositories.iter().collect()
            } else {
                covering
            };
            let found: Vec<(&Value, Decided)> = asked
                .into_iter()
                .map(|repository| (repository, decided(facts, repository)))
                .collect();
            let Some((repository, furthest)) =
                found.iter().max_by_key(|(_, found)| distance(found.state))
            else {
                // No repository to compare a review with.
                if !items(&facts["results"]).is_empty() {
                    entry["state"] = json!("unknown");
                }
                return entry;
            };
            // Whether the standard covers a file of the change is itself not known.
            let state = match furthest.state {
                "missing" if standard["possible"] == true => "unknown",
                state => state,
            };
            entry["state"] = json!(state);
            if let Some(result) = furthest.result {
                entry["basis"] = json!("observed");
                entry["observed"] = json!({"recommendation": result["recommendation"],
                    "head": result["headSha"], "findings": result["findings"],
                    "covers": coverage(result, repository).name()});
                entry["evidence"] = json!({"identity": result["headSha"], "at": result["at"]});
            }
            if !furthest.open.is_empty() {
                entry["open"] = json!(furthest.open);
            }
            // Where a review has to start to hold the whole change.
            if furthest.state != "satisfied" && !repository["start"].is_null() {
                entry["from"] = repository["start"].clone();
            }
            if found.len() > 1 {
                entry["repositories"] = found
                    .iter()
                    .map(|(repository, found)| {
                        json!({"path": repository["path"], "state": found.state})
                    })
                    .collect();
            }
            entry
        })
        .collect()
}

#[cfg(test)]
mod tests;
