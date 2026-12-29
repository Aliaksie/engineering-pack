//! Bounded summaries of the telemetry the rolling log rotates out, so a session stays
//! auditable after its raw events are gone. Events are folded once, as they leave the log,
//! so a summary and the retained events never hold the same event.
//!
//! An entry is one session, by its pseudonym, or one UTC day of events that carry no session.
//! Retention keeps entries whose last event is within `days`, then the newest `entries`, then
//! the newest that fit in [`BYTES`]; eviction drops the entry with the oldest last event first
//! and remembers the latest instant it dropped.
use super::report;
use crate::timestamp;
use crate::values::{lower_hex as hex, safe_integer, version_order};
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// Default age, in days of a summary's last event, and default number of entries.
pub const DAYS: i64 = 30;
pub const ENTRIES: usize = 256;
/// The summaries file never grows past this, whatever the configured limits.
pub const BYTES: usize = 262_144;
const MAX_DAYS: i64 = 365;
const MAX_ENTRIES: usize = 1024;
const FAILURES: usize = 32;
const SKILLS: usize = 32;
const NAME_BYTES: usize = 64;
const DAY_MS: i64 = 86_400_000;

/// How long summaries are kept; `.craft/telemetry.json` may set `summaries.days` and
/// `summaries.entries`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Policy {
    pub days: i64,
    pub entries: usize,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            days: DAYS,
            entries: ENTRIES,
        }
    }
}

impl Policy {
    pub fn to_value(self) -> Value {
        json!({ "days": self.days, "entries": self.entries, "maxBytes": BYTES })
    }
}

/// The policy a telemetry configuration sets; `None` when its `summaries` value is invalid.
pub fn policy(config: &Value) -> Option<Policy> {
    let mut policy = Policy::default();
    let Some(summaries) = config.get("summaries") else {
        return Some(policy);
    };
    let map = summaries.as_object()?;
    if map.keys().any(|key| key != "days" && key != "entries") {
        return None;
    }
    if let Some(days) = map.get("days") {
        policy.days = safe_integer(days).filter(|days| (1..=MAX_DAYS).contains(days))?;
    }
    if let Some(entries) = map.get("entries") {
        policy.entries =
            safe_integer(entries).filter(|n| (1..=MAX_ENTRIES as i64).contains(n))? as usize;
    }
    Some(policy)
}

/// An empty summaries state.
pub fn empty() -> Value {
    json!({ "formatVersion": 1, "entries": [], "evicted": { "entries": 0, "through": null } })
}

fn body(first: &str) -> Value {
    json!({
        "first": first, "last": first, "events": 0, "names": {}, "failures": [],
        "guidance": {}, "locates": 0, "discoveries": 0,
        "hooks": { "count": 0, "totalMs": 0, "maxMs": null },
    })
}

fn add(value: &mut Value, by: i64) {
    *value = json!(value.as_i64().unwrap_or(0) + by);
}

fn skill(text: &str) -> bool {
    (1..=NAME_BYTES).contains(&text.len())
        && text
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-:_.".contains(&b))
}

/// What tells one kind of failure from another; `state` is there only where the event named one.
const FAILURE_FIELDS: [&str; 4] = ["event", "command", "reason", "state"];

/// Add `by` failures like `failure` to a body's bounded list; past the bound, failures count
/// under `null`s.
fn add_failure(failures: &mut Vec<Value>, failure: &Value, by: i64) {
    if let Some(found) = failures
        .iter_mut()
        .find(|f| FAILURE_FIELDS.iter().all(|key| f[*key] == failure[*key]))
    {
        add(&mut found["count"], by);
    } else if failures.len() < FAILURES - 1 {
        let mut row = json!({ "event": failure["event"], "command": failure["command"],
            "reason": failure["reason"], "count": by });
        // Absent rather than null: a release that knows no `state` then reads the other rows.
        if !failure["state"].is_null() {
            row["state"] = failure["state"].clone();
        }
        failures.push(row);
    } else if let Some(rest) = failures.iter_mut().find(|f| f["event"].is_null()) {
        add(&mut rest["count"], by);
    } else {
        failures.push(json!({ "event": null, "command": null, "reason": null, "count": by }));
    }
}

/// The key an event is summarized under: its session, or its UTC day without one.
fn key(event: &Value) -> (String, &'static str) {
    if event["attributes"]["identityScope"] == "session" {
        (
            event["sessionId"].as_str().unwrap_or_default().into(),
            "session",
        )
    } else {
        (
            event["timestamp"].as_str().unwrap_or_default()[..10].into(),
            "day",
        )
    }
}

/// Summaries of `records` by session or day, in order of first appearance. Invalid records are
/// skipped, as the report skips them.
pub fn summarize(records: &[Value]) -> Vec<Value> {
    let mut entries: Vec<Value> = Vec::new();
    let mut operations: Vec<(usize, String, &'static str)> = Vec::new();
    let mut discoveries: Vec<(usize, String, Option<String>)> = Vec::new();
    for record in records {
        let Some(event) = report::event(record) else {
            continue;
        };
        let (id, scope) = key(&event);
        let at = event["timestamp"].as_str().unwrap_or_default();
        let index = match entries.iter().position(|e| e[scope] == id.as_str()) {
            Some(index) => index,
            None => {
                let mut entry = json!({ scope: id });
                for (field, value) in body(at).as_object().unwrap() {
                    entry[field] = value.clone();
                }
                entries.push(entry);
                entries.len() - 1
            }
        };
        let entry = &mut entries[index];
        if at < entry["first"].as_str().unwrap_or_default() {
            entry["first"] = json!(at);
        }
        if at > entry["last"].as_str().unwrap_or_default() {
            entry["last"] = json!(at);
        }
        add(&mut entry["events"], 1);
        let name = event["name"].as_str().unwrap_or_default();
        add(&mut entry["names"][name], 1);
        let attributes = &event["attributes"];
        if event["outcome"] == "failure" || name == "diagnostic" {
            let command = if name == "cli.command" {
                attributes["command"].clone()
            } else {
                Value::Null
            };
            let reason = event.get("reasonCode").cloned().unwrap_or(Value::Null);
            let failures = entry["failures"].as_array_mut().unwrap();
            let failure = json!({ "event": name, "command": command, "reason": reason,
                "state": attributes["state"] });
            add_failure(failures, &failure, 1);
        }
        let operation = event["operationId"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        match name {
            "guidance.selected" => {
                let selected = record["attributes"]["skill"].as_str().filter(|s| skill(s));
                if let Some(selected) = selected {
                    let guidance = entry["guidance"].as_object_mut().unwrap();
                    if guidance.contains_key(selected) || guidance.len() < SKILLS {
                        add(&mut entry["guidance"][selected], 1);
                    }
                }
            }
            "host.hook" => {
                if let Some(ms) =
                    safe_integer(&record["durationMs"]).filter(|ms| (0..=86_400_000).contains(ms))
                {
                    let hooks = &mut entry["hooks"];
                    add(&mut hooks["count"], 1);
                    add(&mut hooks["totalMs"], ms);
                    if hooks["maxMs"].as_i64().is_none_or(|max| ms > max) {
                        hooks["maxMs"] = json!(ms);
                    }
                }
            }
            "cli.command" if attributes["command"] == "locate" => {
                operations.push((index, operation, "locate"));
            }
            "discovery.completed" => {
                let parent = event["parentOperationId"].as_str().map(str::to_string);
                discoveries.push((index, operation, parent));
            }
            _ => {}
        }
    }
    // A literal locate, or a prompt-time lookup searching its gaps, records that search as a
    // child: only discovery outside a locate command or another discovery is its own lookup.
    for (index, _, _) in &operations {
        add(&mut entries[*index]["locates"], 1);
    }
    for (index, _, parent) in &discoveries {
        let nested = parent.as_ref().is_some_and(|parent| {
            operations.iter().any(|(_, id, _)| id == parent)
                || discoveries.iter().any(|(_, id, _)| id == parent)
        });
        if !nested {
            add(&mut entries[*index]["discoveries"], 1);
        }
    }
    entries
}

/// Sum `from` into `into`; both are bodies of the same key.
pub fn merge(into: &mut Value, from: &Value) {
    for field in ["first", "last"] {
        let (a, b) = (into[field].as_str(), from[field].as_str());
        let earlier = if field == "first" { b < a } else { b > a };
        if a.is_none() || b.is_some() && earlier {
            into[field] = from[field].clone();
        }
    }
    for field in ["events", "locates", "discoveries"] {
        add(&mut into[field], from[field].as_i64().unwrap_or(0));
    }
    for (name, count) in from["names"].as_object().into_iter().flatten() {
        add(&mut into["names"][name], count.as_i64().unwrap_or(0));
    }
    for (name, count) in from["guidance"].as_object().into_iter().flatten() {
        let room = into["guidance"]
            .as_object()
            .is_some_and(|g| g.contains_key(name) || g.len() < SKILLS);
        if room {
            add(&mut into["guidance"][name], count.as_i64().unwrap_or(0));
        }
    }
    let mut failures = into["failures"].as_array().cloned().unwrap_or_default();
    for failure in from["failures"].as_array().into_iter().flatten() {
        let count = failure["count"].as_i64().unwrap_or(0);
        add_failure(&mut failures, failure, count);
    }
    into["failures"] = json!(failures);
    let hooks = &from["hooks"];
    add(
        &mut into["hooks"]["count"],
        hooks["count"].as_i64().unwrap_or(0),
    );
    add(
        &mut into["hooks"]["totalMs"],
        hooks["totalMs"].as_i64().unwrap_or(0),
    );
    if let Some(max) = hooks["maxMs"].as_i64()
        && into["hooks"]["maxMs"].as_i64().is_none_or(|m| max > m)
    {
        into["hooks"]["maxMs"] = json!(max);
    }
}

fn scope(entry: &Value) -> Option<(&'static str, &str)> {
    if let Some(session) = entry["session"].as_str() {
        return Some(("session", session));
    }
    entry["day"].as_str().map(|day| ("day", day))
}

/// Fold the summaries of `records`, which just left the log, into `state` and apply the
/// retention `policy` at `now`. No state (`Null`) starts empty; an unreadable one starts over
/// and marks everything before `now` as evicted, since what it held is unknown.
pub fn fold(state: &Value, records: &[Value], now: i64, policy: Policy) -> Value {
    let unreadable = !state.is_null() && validate(state).is_err();
    let mut state = if unreadable || state.is_null() {
        empty()
    } else {
        state.clone()
    };
    if unreadable {
        state["evicted"]["through"] = json!(timestamp::format(now));
    }
    let mut entries = state["entries"].as_array().cloned().unwrap_or_default();
    for summary in summarize(records) {
        let found = scope(&summary)
            .and_then(|(field, id)| entries.iter_mut().find(|entry| entry[field] == id));
        match found {
            Some(entry) => merge(entry, &summary),
            None => entries.push(summary),
        }
    }
    // Newest last event first; eviction takes from the end.
    entries.sort_by(|a, b| b["last"].as_str().cmp(&a["last"].as_str()));
    let oldest = timestamp::format(now - policy.days * DAY_MS);
    let mut evicted = Vec::new();
    while entries.len() > policy.entries
        || entries
            .last()
            .is_some_and(|e| e["last"].as_str().unwrap_or_default() < oldest.as_str())
    {
        evicted.push(entries.pop().unwrap());
    }
    state["entries"] = json!(entries);
    while serde_json::to_vec(&state).map_or(0, |b| b.len()) > BYTES - 256 {
        let Some(entry) = state["entries"].as_array_mut().and_then(Vec::pop) else {
            break;
        };
        evicted.push(entry);
    }
    if !evicted.is_empty() {
        let through = evicted
            .iter()
            .filter_map(|e| e["last"].as_str())
            .chain(state["evicted"]["through"].as_str())
            .max()
            .map(str::to_string);
        add(&mut state["evicted"]["entries"], evicted.len() as i64);
        state["evicted"]["through"] = json!(through);
    }
    state
}

fn count(value: &Value) -> bool {
    safe_integer(value).is_some_and(|n| n >= 0)
}

fn stamp(value: &Value) -> bool {
    value.as_str().is_some_and(report::stored_timestamp)
}

fn valid_entry(entry: &Value) -> bool {
    let Some(map) = entry.as_object() else {
        return false;
    };
    let keyed = match scope(entry) {
        Some(("session", id)) => hex(id, 32),
        Some((_, day)) => {
            day.len() == 10 && timestamp::parse(&format!("{day}T00:00:00.000Z")).is_some()
        }
        None => false,
    };
    let names = entry["names"].as_object().is_some_and(|names| {
        names
            .iter()
            .all(|(name, n)| super::EVENT_NAMES.contains(&name.as_str()) && count(n))
    });
    let guidance = entry["guidance"].as_object().is_some_and(|guidance| {
        guidance.len() <= SKILLS && guidance.iter().all(|(name, n)| skill(name) && count(n))
    });
    let text = |value: &Value, allowed: &dyn Fn(&str) -> bool| {
        value.is_null() || value.as_str().is_some_and(allowed)
    };
    let failures = entry["failures"].as_array().is_some_and(|failures| {
        failures.len() <= FAILURES
            && failures.iter().all(|f| {
                let state = f.get("state");
                f.as_object()
                    .is_some_and(|m| m.len() == if state.is_some() { 5 } else { 4 })
                    && state.is_none_or(|state| {
                        state
                            .as_str()
                            .is_some_and(|s| super::enumerated("state", s))
                    })
                    && text(&f["event"], &|n| super::EVENT_NAMES.contains(&n))
                    && text(&f["command"], &|c| super::enumerated("command", c))
                    && text(&f["reason"], &|r| super::REASON_CODES.contains(&r))
                    && count(&f["count"])
            })
    });
    let hooks = &entry["hooks"];
    map.len() == 10
        && keyed
        && stamp(&entry["first"])
        && stamp(&entry["last"])
        && ["events", "locates", "discoveries"]
            .iter()
            .all(|f| count(&entry[*f]))
        && names
        && guidance
        && failures
        && hooks.as_object().is_some_and(|m| m.len() == 3)
        && count(&hooks["count"])
        && count(&hooks["totalMs"])
        && (hooks["maxMs"].is_null() || count(&hooks["maxMs"]))
}

/// Validate a summaries state, as numbers normalized the way `JSON.parse` reads them.
pub fn validate(state: &Value) -> Result<(), &'static str> {
    let evicted = &state["evicted"];
    let valid = state.as_object().is_some_and(|map| map.len() == 3)
        && safe_integer(&state["formatVersion"]) == Some(1)
        && evicted.as_object().is_some_and(|map| map.len() == 2)
        && count(&evicted["entries"])
        && (evicted["through"].is_null() || stamp(&evicted["through"]))
        && state["entries"]
            .as_array()
            .is_some_and(|entries| entries.len() <= MAX_ENTRIES && entries.iter().all(valid_entry));
    if valid {
        Ok(())
    } else {
        Err("invalid telemetry summaries")
    }
}

/// The summary of one session pseudonym, if one is kept.
pub fn session<'a>(state: &'a Value, id: &str) -> Option<&'a Value> {
    state["entries"]
        .as_array()?
        .iter()
        .find(|entry| entry["session"] == id)
}

/// The failures of `bodies`, summed and ordered by count, then by event, command, reason and state.
pub fn failures<'a>(bodies: impl IntoIterator<Item = &'a Value>) -> Value {
    let mut total = Vec::new();
    for body in bodies {
        for failure in body["failures"].as_array().into_iter().flatten() {
            let count = failure["count"].as_i64().unwrap_or(0);
            add_failure(&mut total, failure, count);
        }
    }
    let key = |f: &Value| FAILURE_FIELDS.map(|field| f[field].as_str().map(str::to_string));
    total.sort_by(|a, b| {
        b["count"]
            .as_i64()
            .cmp(&a["count"].as_i64())
            .then_with(|| key(a).cmp(&key(b)))
    });
    json!(total)
}

/// Where an activity view came from: retained events, kept summaries, both or neither.
pub fn source(events: bool, summaries: bool) -> &'static str {
    match (events, summaries) {
        (true, true) => "events+summaries",
        (true, false) => "events",
        (false, true) => "summaries",
        (false, false) => "none",
    }
}

/// Failures recorded since `since`, a stored timestamp, from retained `records` and the kept
/// `state`, with the source they came from. Each event is in one of the two, never both.
pub fn activity(records: &[Value], state: &Value, since: &str) -> Value {
    let recent: Vec<Value> = records
        .iter()
        .filter(|r| r["timestamp"].as_str().is_some_and(|at| at >= since))
        .cloned()
        .collect();
    let fresh = summarize(&recent);
    let kept = self::since(state, since);
    let mut activity = json!({
        "source": source(!fresh.is_empty(), !kept.is_empty()),
        "failures": failures(fresh.iter().chain(kept.iter().copied())),
        "evictedThrough": state["evicted"]["through"],
    });
    if let Some(uncounted) = uncounted(&recent) {
        activity["uncounted"] = uncounted;
    }
    activity
}

/// The first release whose turn end writes the value ledger.
const LEDGER_SINCE: &str = "0.0.12";

/// Sessions whose hooks ran, at least once, in a release that writes no value ledger, such as
/// after a rollback: `{sessions, versions}`, versions oldest first. What those hooks caught is
/// unknown, not zero. `None` when there is none among `records`; summaries keep no version.
fn uncounted(records: &[Value]) -> Option<Value> {
    let earlier: Vec<(&str, &str)> = records
        .iter()
        .filter(|r| r["name"] == "host.hook" && r["attributes"]["identityScope"] == "session")
        .filter_map(|r| Some((r["sessionId"].as_str()?, r["packVersion"].as_str()?)))
        .filter(|(_, version)| version_order(version, LEDGER_SINCE).is_lt())
        .collect();
    let sessions: BTreeSet<&str> = earlier.iter().map(|(session, _)| *session).collect();
    let mut versions: Vec<&str> = earlier.iter().map(|(_, version)| *version).collect();
    versions.sort_by(|a, b| version_order(a, b));
    versions.dedup();
    (!sessions.is_empty()).then(|| json!({"sessions": sessions.len(), "versions": versions}))
}

/// One failure as a line: `craft <command>` for a command, the event name otherwise.
pub fn failure_text(failure: &Value) -> String {
    let subject = match (failure["event"].as_str(), failure["command"].as_str()) {
        (Some("cli.command"), Some(command)) => format!("craft {command}"),
        (Some(event), _) => event.to_string(),
        (None, _) => "other failures".to_string(),
    };
    let reason = failure["reason"].as_str().unwrap_or("no reason code");
    let state = failure["state"]
        .as_str()
        .map_or(String::new(), |state| format!(" ({state})"));
    format!(
        "{subject}: {reason}{state} ×{}",
        failure["count"].as_u64().unwrap_or(0)
    )
}

/// Entries whose last event is at or after `since`, a stored timestamp.
pub fn since<'a>(state: &'a Value, since: &str) -> Vec<&'a Value> {
    state["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|entry| entry["last"].as_str().is_some_and(|last| last >= since))
        .collect()
}

/// Retention facts for `craft doctor`: entries kept, their span, the policy and evictions.
pub fn retained(state: &Value, bytes: u64, policy: Policy) -> Value {
    let entries = state["entries"].as_array().map_or(&[][..], Vec::as_slice);
    let first = entries.iter().filter_map(|e| e["first"].as_str()).min();
    json!({
        "entries": entries.len(), "bytes": bytes, "oldest": first,
        "evicted": state["evicted"], "policy": policy.to_value(),
    })
}

#[cfg(test)]
mod tests;
