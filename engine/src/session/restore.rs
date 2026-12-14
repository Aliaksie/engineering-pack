//! Whether what a compaction dropped came back: the session's restore record says when a
//! resume was prepared, whether it was delivered and by which host event, and the view
//! `craft session` and `craft doctor` show of it.
//!
//! `{formatVersion: 1, pending, host?, compactions?, preparedAt?, compactedAt?, nothing?,
//! delivered?: {lifecycle, event, at}, dropped?}`; `Null` is no record. `pending` is a resume
//! waiting for the next event that can show context. `nothing` marks a compaction with
//! nothing to restate: no bound task, kept rule, scope standard or session decision. `dropped` counts deliveries
//! the host's hook output ceiling left out, which keep the resume pending. A record an earlier
//! version wrote holds only `pending` and still reads.
use crate::timestamp;
use serde_json::{Value, json};

/// Bytes of a restore record.
pub const BYTES: usize = 1024;

/// Lifecycles a resume can be delivered at, in the order a host reaches them after a
/// compaction.
const CARRIERS: &[&str] = &["after-compact", "before-prompt", "after-tool"];

fn count(value: &Value) -> u64 {
    value.as_u64().unwrap_or(0)
}

fn base(record: &Value) -> Value {
    if record.is_object() {
        record.clone()
    } else {
        json!({"formatVersion": 1})
    }
}

fn remove(record: &mut Value, fields: &[&str]) {
    if let Some(record) = record.as_object_mut() {
        for field in fields {
            record.shift_remove(*field);
        }
    }
}

/// Whether a resume waits for delivery.
pub fn pending(record: &Value) -> bool {
    record["pending"] == true
}

/// The record after `host` compacted the session's context at `at`: a resume prepared when
/// there is something to restate, otherwise a compaction with nothing to restate.
pub fn compacted(record: &Value, host: &str, at: i64, restate: bool) -> Value {
    let mut next = base(record);
    next["host"] = json!(host);
    next["compactions"] = json!(count(&record["compactions"]).saturating_add(1));
    remove(&mut next, &["delivered", "dropped", "nothing"]);
    if restate {
        next["pending"] = json!(true);
        next["preparedAt"] = json!(at);
        remove(&mut next, &["compactedAt"]);
    } else {
        next["pending"] = json!(false);
        next["nothing"] = json!(true);
        next["compactedAt"] = json!(at);
        remove(&mut next, &["preparedAt"]);
    }
    next
}

/// The record after the resume was given to the host at `lifecycle`, its native `event`.
pub fn delivered(record: &Value, lifecycle: &str, event: &str, at: i64) -> Value {
    let mut next = base(record);
    next["pending"] = json!(false);
    next["delivered"] = json!({"lifecycle": lifecycle, "event": event, "at": at});
    next
}

/// The record after the host's output ceiling left the resume out: it stays pending.
pub fn dropped(record: &Value) -> Value {
    let mut next = base(record);
    next["pending"] = json!(true);
    next["dropped"] = json!(count(&record["dropped"]).saturating_add(1));
    remove(&mut next, &["delivered"]);
    next
}

/// The host's native name for `lifecycle`, with the matcher that selects it where one event
/// serves two lifecycles (Claude Code's `SessionStart` after a compaction).
pub fn event_name(host: &str, lifecycle: &str) -> Option<String> {
    let mapping = crate::skills::hosts()[host]["events"].get(lifecycle)?;
    let name = mapping["name"].as_str()?;
    Some(match mapping["matcher"].as_str() {
        Some(matcher) if lifecycle == "after-compact" => format!("{name} ({matcher})"),
        _ => name.to_owned(),
    })
}

/// Whether `host` tells its hooks a compaction is coming, so a resume can be prepared.
pub fn observable(host: &str) -> bool {
    event_name(host, "before-compact").is_some()
}

/// The native events of `host` that can deliver a pending resume, first reached first.
pub fn carriers(host: &str) -> Vec<String> {
    let events = &crate::skills::hosts()[host]["events"];
    CARRIERS
        .iter()
        .filter(|lifecycle| events[**lifecycle]["context"] == true)
        .filter_map(|lifecycle| event_name(host, lifecycle))
        .collect()
}

fn listed(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} or {last}", rest.join(", ")),
    }
}

fn instant(value: &Value) -> Value {
    value
        .as_i64()
        .map_or(Value::Null, |ms| json!(timestamp::format(ms)))
}

/// What became of the last compaction's resume: `{status, host, compactions, preparedAt?,
/// compactedAt?, deliveredBy?, deliveredAt?, waitsFor?, droppedAtCeiling?}`, where status is
/// `delivered`, `pending`, `nothing-to-restate` or, with no record, `not-observable` for a
/// host that reports no compaction. `Null` when there is nothing to say.
pub fn view(record: &Value, host: Option<&str>) -> Value {
    let host = record["host"].as_str().or(host);
    if !record.is_object() {
        return match host {
            Some(host) if !observable(host) && crate::skills::hosts().get(host).is_some() => {
                json!({"status": "not-observable", "host": host})
            }
            _ => Value::Null,
        };
    }
    let status = if pending(record) {
        "pending"
    } else if record["delivered"].is_object() {
        "delivered"
    } else if record["nothing"] == true {
        "nothing-to-restate"
    } else {
        return Value::Null;
    };
    let mut view = json!({"status": status, "compactions": count(&record["compactions"]).max(1)});
    if let Some(host) = host {
        view["host"] = json!(host);
    }
    for (field, value) in [
        ("preparedAt", instant(&record["preparedAt"])),
        ("compactedAt", instant(&record["compactedAt"])),
        ("deliveredBy", record["delivered"]["event"].clone()),
        ("deliveredAt", instant(&record["delivered"]["at"])),
    ] {
        if !value.is_null() {
            view[field] = value;
        }
    }
    if status == "pending"
        && let Some(host) = host
    {
        view["waitsFor"] = json!(carriers(host));
    }
    if count(&record["dropped"]) > 0 {
        view["droppedAtCeiling"] = record["dropped"].clone();
    }
    view
}

/// One line on the view, or `None` for a `Null` view.
pub fn line(view: &Value) -> Option<String> {
    let text = |field: &str| view[field].as_str().unwrap_or("?").to_owned();
    let mut line = match view["status"].as_str()? {
        "delivered" => format!(
            "Resume after compaction: delivered by {} at {}",
            text("deliveredBy"),
            text("deliveredAt")
        ),
        "pending" => {
            let carriers: Vec<String> = view["waitsFor"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|name| name.as_str().map(str::to_owned))
                .collect();
            let prepared = view["preparedAt"]
                .as_str()
                .map_or(String::new(), |at| format!(" at {at}"));
            match carriers.as_slice() {
                [] => format!(
                    "Resume after compaction: prepared{prepared}, not delivered; this host has no event that shows it"
                ),
                names => format!(
                    "Resume after compaction: prepared{prepared}, not delivered yet; it goes with the next {}",
                    listed(names)
                ),
            }
        }
        "nothing-to-restate" => format!(
            "Resume after compaction: nothing to restate at {} (no bound task, kept rule, scope standard or session decision)",
            text("compactedAt")
        ),
        "not-observable" => format!(
            "Resume after compaction: {} reports no compaction to hooks, so Craft cannot prepare one",
            text("host")
        ),
        _ => return None,
    };
    if let Some(dropped) = view["droppedAtCeiling"].as_u64() {
        line.push_str(&format!(
            "; left out {dropped} time{} to fit the host's hook output ceiling",
            if dropped == 1 { "" } else { "s" }
        ));
    }
    if let Some(compactions) = view["compactions"].as_u64().filter(|n| *n > 1) {
        line.push_str(&format!(" ({compactions} compactions this session)"));
    }
    Some(line)
}

#[cfg(test)]
mod tests;
