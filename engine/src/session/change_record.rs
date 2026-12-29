//! One evidence record per change: the steps the project requires of it, what the host
//! observed of each, what the agent reported, and on which revision.
//!
//! Every step comes from the project's own declarations or the user's choice of delivery,
//! never from a built-in ceremony: plan approval when the ticket was delivered plan-first,
//! each declared check that covers the change, each required acceptance criterion and each
//! review standard whose checklist applies. A project that declares none requires nothing.
//!
//! The record is derived from facts other records already hold and is never stored. It checks
//! that evidence exists and is current, never that a criterion is semantically met. A step
//! without evidence for the whole change is `missing`; evidence on another revision is `stale`; evidence on a
//! revision that cannot be told is `unknown`; a host observation that disagrees with what the
//! agent reported is `contradicted`; a check the project runs at a later stage is `deferred`.
//! Each step's `basis` says whether its evidence is the host's observation (`observed`) or
//! the agent's statement (`reported`). A check the agent only reported passed stays `unknown`: a
//! statement Craft could have observed and did not. [`reviews`] decides the review steps. A criterion judged `not-applicable` is
//! neither met nor failed and stays listed.
//!
//! Facts, each optional:
//! `{current: {identities: [digest]}, plan: {id, delivery, approval}, checks: {run, left},
//! checkRuns: {runs}, acceptance, reviews: {standards, repositories,
//! results, open}, claims: {complete}}`. `current.identities` are the
//! digests that stand for the content now: the tree's source and content, and each content a
//! commit of the whole tree carried forward. `approval` is the plan approval view, `checks` the check plan for the change, `checkRuns`
//! the session's check history (`{unread: true}` when it could not be read) and `acceptance`
//! the coverage of the task's contract, which already weighs the observed tests. `unread` names the records Craft could not read; the record repeats it, so a view
//! says what it could not tell rather than reporting a step absent.
use super::acceptance;
use serde_json::{Value, json};

pub mod reviews;

/// Step states, the settled ones first.
pub const STATES: [&str; 8] = [
    "satisfied",
    "deferred",
    "not-applicable",
    "unknown",
    "missing",
    "stale",
    "failed",
    "contradicted",
];

/// The states that leave nothing to say: every other one is reported.
fn settled(state: &str) -> bool {
    matches!(state, "satisfied" | "deferred")
}

fn items(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

/// How one piece of evidence relates to the content now, by the identities it was bound to:
/// `current` when one stands for the content now, `stale` when none does, `unknown` when
/// neither side can be told.
fn freshness(identities: &[&Value], current: &[Value]) -> &'static str {
    let known: Vec<&&Value> = identities.iter().filter(|i| !i.is_null()).collect();
    if known.is_empty() || current.is_empty() {
        "unknown"
    } else if known.iter().any(|identity| current.contains(identity)) {
        "current"
    } else {
        "stale"
    }
}

fn step(id: String, kind: &str, required_by: String) -> Value {
    json!({"id": id, "kind": kind, "requiredBy": required_by, "state": "missing",
        "basis": null, "observed": null, "reported": null, "evidence": null})
}

/// Plan approval, required when the ticket was delivered plan-first. The user's answer the
/// host saw, or the approval command the user ran, is observed; the approval command the
/// agent ran is its report of the user's answer. A plan carried out as it stands because no one
/// could answer is `deferred`: the approval stays open, and the agent can do nothing about it.
fn approval(plan: &Value) -> Option<Value> {
    if plan["delivery"] != "plan" {
        return None;
    }
    let id = plan["id"].as_str().unwrap_or("plan");
    let mut entry = step(
        format!("approval:{id}"),
        "approval",
        "ticket:plan-first".into(),
    );
    let view = &plan["approval"];
    if view["current"] != true && plan["proceeded"].is_object() {
        entry["state"] = json!("deferred");
        entry["proceeded"] = plan["proceeded"].clone();
        return Some(entry);
    }
    if view.is_null() {
        return Some(entry);
    }
    let source = view["source"].as_str().unwrap_or("unknown");
    let fact = json!({"revision": view["revision"], "source": source});
    let basis = match source {
        "user" | crate::ticket::HOST_OBSERVED => "observed",
        "agent" => "reported",
        _ => "unknown",
    };
    if basis != "unknown" {
        entry[basis] = fact;
        entry["basis"] = json!(basis);
    }
    entry["evidence"] = json!({"revision": view["revision"]});
    entry["state"] = json!(if view["current"] != true {
        "stale"
    } else if basis == "unknown" {
        "unknown"
    } else {
        "satisfied"
    });
    Some(entry)
}

fn origin(check: &Value) -> String {
    let name = check["module"]
        .as_str()
        .or_else(|| check["standard"].as_str())
        .unwrap_or("?");
    let kind = if check.get("module").is_some() {
        "module"
    } else {
        "standard"
    };
    format!("{kind}:{name}")
}

/// The result that decides check `id` in the session's history, with the run it came from: the
/// newest one, but not a pass that left out files the check covers where an earlier run on
/// the content now says more.
fn deciding_result<'a>(
    runs: &'a Value,
    id: &Value,
    current: &[Value],
) -> Option<(&'a Value, &'a Value)> {
    let results: Vec<(&Value, &Value)> = items(&runs["runs"])
        .iter()
        .rev()
        .filter_map(|run| {
            ["checks", "skipped"].iter().find_map(|field| {
                items(&run[*field])
                    .iter()
                    .find(|entry| &entry["id"] == id)
                    .map(|entry| (run, entry))
            })
        })
        .collect();
    let decides = |(run, entry): &&(&Value, &Value)| {
        freshness(&[&run["source"], &run["content"]], current) == "current"
            && (!passed(entry) || crate::checks::covers_all(entry))
    };
    results.iter().find(decides).or(results.first()).copied()
}

/// A check skipped for want of a file it takes has nothing of the change to read.
fn passed(entry: &Value) -> bool {
    matches!(entry["result"].as_str(), Some("passed" | "skipped"))
}

/// The check plan of a change whose files are not all known: `plan`, for the files that are,
/// with the rest of `every` declared check marked `possible`, since each may cover another.
pub fn possible(plan: &Value, every: &Value) -> Value {
    let mut plan = plan.clone();
    for field in ["run", "left"] {
        let mut kept = items(&plan[field]).to_vec();
        for check in items(&every[field]) {
            if !kept.iter().any(|known| known["id"] == check["id"]) {
                let mut check = check.clone();
                check["possible"] = json!(true);
                kept.push(check);
            }
        }
        plan[field] = json!(kept);
    }
    plan
}

/// Declared checks: each one the change's stage runs, from the newest run of it in the
/// session, unknown when that history could not be read; each one left to a later stage,
/// deferred. A pass that left out changed files the check covers is no evidence for the
/// change: `missing`, or `unknown` when the run does not say what it took.
fn checks(facts: &Value, current: &[Value]) -> Vec<Value> {
    let unread = facts["checkRuns"]["unread"] == true;
    let mut steps = Vec::new();
    for check in items(&facts["checks"]["run"]) {
        let id = check["id"].as_str().unwrap_or("?");
        let mut entry = step(format!("check:{id}"), "check", origin(check));
        entry["stage"] = check["stage"].clone();
        if unread {
            entry["state"] = json!("unknown");
        } else if let Some((run, result)) =
            deciding_result(&facts["checkRuns"], &check["id"], current)
        {
            let verdict = result["result"].as_str().unwrap_or("unknown");
            entry["basis"] = json!("observed");
            entry["observed"] = json!({"result": verdict, "stage": run["stage"]});
            entry["evidence"] = json!({"identity": run["source"], "at": run["at"]});
            // A run binds to the tree with its index and to the content alone: staging since
            // leaves the files it checked as they were.
            let bound = [&run["source"], &run["content"]];
            if !result["leftOut"].is_null() && !crate::checks::covers_all(result) {
                entry["observed"]["leftOut"] = result["leftOut"].clone();
            }
            entry["state"] = json!(match (freshness(&bound, current), verdict) {
                ("stale", _) => "stale",
                ("unknown", _) => "unknown",
                (_, "passed" | "skipped") if crate::checks::covers_all(result) => "satisfied",
                (_, "passed" | "skipped") if !result["leftOut"].is_null() => "missing",
                (_, "failed") => "failed",
                _ => "unknown",
            });
        }
        // Whether the check covers a file of the change is itself not known.
        if check["possible"] == true && entry["state"] == "missing" {
            entry["state"] = json!("unknown");
        }
        steps.push(entry);
    }
    for check in items(&facts["checks"]["left"]) {
        let id = check["id"].as_str().unwrap_or("?");
        let mut entry = step(format!("check:{id}"), "check", origin(check));
        entry["stage"] = check["stage"].clone();
        entry["state"] = json!("deferred");
        steps.push(entry);
    }
    steps
}

/// Required acceptance criteria, from the coverage of the task's contract, which decides
/// them. A verified criterion is satisfied. A pass, observed earlier or only reported, is
/// contradicted when the current tree's tests failed since, and a reported pass when the
/// coverage finds the criterion failed. One that is only reported stays unknown: a pass of
/// other tests does not confirm it.
fn criteria(coverage: &Value) -> Vec<Value> {
    let records = items(&coverage["records"]);
    items(&coverage["criteria"])
        .iter()
        .filter(|criterion| criterion["required"] == true)
        .map(|criterion| {
            let id = criterion["id"].as_str().unwrap_or("?");
            let mut entry = step(format!("criterion:{id}"), "criterion", "contract".into());
            let mine: Vec<&Value> = records
                .iter()
                .filter(|record| items(&record["criterionIds"]).contains(&criterion["id"]))
                .collect();
            let (seen, said): (Vec<&Value>, Vec<&Value>) =
                mine.iter().partition(|record| acceptance::observed(record));
            let brief = |record: &&Value| {
                json!({"id": record["id"], "kind": record["kind"], "execution": record["execution"],
                    "freshness": record["freshness"]})
            };
            if !seen.is_empty() {
                entry["observed"] = json!(seen.iter().map(brief).collect::<Vec<_>>());
            }
            if !said.is_empty() {
                entry["reported"] = json!(said.iter().map(brief).collect::<Vec<_>>());
            }
            let current_pass =
                |r: &&Value| r["freshness"] == "current" && r["execution"] == "passed";
            let claimed_pass = said.iter().any(current_pass);
            if mine.iter().any(|r| r["freshness"] == "current") {
                let observed = seen.iter().any(|r| r["freshness"] == "current");
                entry["basis"] = json!(if observed { "observed" } else { "reported" });
            }
            if let Some(newest) = mine.iter().max_by_key(|r| r["observedAt"].as_str()) {
                entry["evidence"] =
                    json!({"identity": newest["binding"]["identity"], "at": newest["observedAt"]});
            }
            let fresh = |state: &str| mine.iter().any(|r| r["freshness"] == state);
            entry["state"] = json!(match criterion["status"].as_str() {
                Some("verified") => "satisfied",
                Some("failed")
                    if claimed_pass || criterion["reason"] == acceptance::TESTS_FAILED =>
                {
                    "contradicted"
                }
                Some("failed") => "failed",
                Some("unknown") => "unknown",
                Some("not-applicable") => "not-applicable",
                _ if fresh("stale") && !fresh("current") => "stale",
                _ if fresh("unknown") => "unknown",
                _ => "missing",
            });
            entry
        })
        .collect()
}

/// What else holds the task, as its coverage says: a required constraint in conflict, a
/// blocking decision, an open attempt, and tests seen failing that no criterion already shows.
/// Only a task with a contract, or one reported complete, is held to them.
fn holds(facts: &Value, criteria: &[Value]) -> Vec<Value> {
    let coverage = &facts["acceptance"];
    if coverage["assurance"] != "attributed" && facts["claims"]["complete"] != true {
        return Vec::new();
    }
    let mut steps = Vec::new();
    for (field, kind) in [("conflicts", "conflict"), ("decisions", "decision")] {
        for id in items(&coverage[field]) {
            let id = id.as_str().unwrap_or("?");
            steps.push(step(format!("{kind}:{id}"), kind, "contract".into()));
        }
    }
    let mut observed = |id: &str, kind: &str, state: &str| {
        let mut entry = step(id.into(), kind, "task".into());
        entry["state"] = json!(state);
        steps.push(entry);
    };
    if coverage["blockers"] == true {
        observed("attempts", "attempt", "failed");
    }
    let shown = criteria.iter().any(|c| c["state"] == "contradicted");
    match coverage["tests"].as_str() {
        Some("failed") if !shown => observed("tests", "tests", "failed"),
        Some(acceptance::UNREAD) => observed("tests", "tests", "unknown"),
        _ => {}
    }
    steps
}

/// The record of one change from `facts` (see the module documentation):
/// `{steps, unmet, quiet, overstated, unread, digest}`. `unmet` lists the ids of steps not satisfied
/// or deferred, in step order; `quiet` is true when there are none and every record was read. `overstated` is true when
/// the agent reported the change complete while a step is unmet. `digest` names the steps and
/// their states only, so a revision that moves without changing them repeats no report.
pub fn record(facts: &Value) -> Value {
    let current = items(&facts["current"]["identities"]).to_vec();
    let mut steps: Vec<Value> = approval(&facts["plan"]).into_iter().collect();
    steps.extend(checks(facts, &current));
    let criteria = criteria(&facts["acceptance"]);
    let holds = holds(facts, &criteria);
    steps.extend(criteria);
    steps.extend(holds);
    steps.extend(reviews::steps(facts));
    let unmet: Vec<Value> = steps
        .iter()
        .filter(|entry| !settled(entry["state"].as_str().unwrap_or("unknown")))
        .map(|entry| entry["id"].clone())
        .collect();
    let overstated = facts["claims"]["complete"] == true && !unmet.is_empty();
    let states: Vec<Value> = steps
        .iter()
        .map(|entry| json!([entry["id"], entry["state"]]))
        .collect();
    json!({
        "steps": steps,
        "unmet": unmet,
        "quiet": unmet.is_empty() && items(&facts["unread"]).is_empty(),
        "overstated": overstated,
        "unread": items(&facts["unread"]),
        "digest": crate::digest(&json!([states, overstated])),
    })
}

/// Links a session record keeps, newest last.
pub const LINKS: usize = 16;

/// A session's carried contents with the commit that took the whole tree from content `from`
/// to `to` added: `{formatVersion: 1, links: [{from, to}]}`, the oldest beyond [`LINKS`] dropped. A
/// source that could not be told, or a commit that left the tree as it was, links nothing.
pub fn carried(record: &Value, from: &Value, to: &Value) -> Value {
    let mut links: Vec<Value> = items(&record["links"]).to_vec();
    if !from.is_null() && !to.is_null() && from != to {
        let link = json!({"from": from, "to": to});
        links.retain(|kept| kept != &link);
        links.push(link);
    }
    let excess = links.len().saturating_sub(LINKS);
    links.drain(..excess);
    json!({"formatVersion": 1, "links": links})
}

/// Whether a commit took one checkout exactly as it was: `before` is its `{head, files:
/// [[file, digest]]}` ahead of the command, `committed` the files that differ between that head
/// and the one now (`None` when Git cannot say) and `now` the digest of a file's content now,
/// with nothing left uncommitted.
pub fn took_exactly(
    before: &Value,
    committed: Option<&[String]>,
    now: &dyn Fn(&str) -> String,
) -> bool {
    let Some(committed) = committed else {
        return false;
    };
    let files = items(&before["files"]);
    committed
        .iter()
        .all(|file| files.iter().any(|entry| entry[0] == *file))
        && files
            .iter()
            .all(|entry| entry[0].as_str().is_some_and(|file| entry[1] == now(file)))
}

/// The contents that stand for the content now: `source` itself and, link by link, each one a
/// whole-tree commit of the session carried to one already in the set. Empty when the tree
/// cannot be told.
pub fn identities(source: &Value, carried: &Value) -> Value {
    if source.is_null() {
        return json!([]);
    }
    let mut found = vec![source.clone()];
    loop {
        let before = found.len();
        for link in items(&carried["links"]) {
            if found.contains(&link["to"]) && !found.contains(&link["from"]) {
                found.push(link["from"].clone());
            }
        }
        if found.len() == before {
            return json!(found);
        }
    }
}

#[cfg(test)]
mod tests;
