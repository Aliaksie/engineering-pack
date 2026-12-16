//! The repository's value ledger on disk: each turn end writes the session's counts into it,
//! and `craft report` reads it. From a hook it is best effort: a busy ledger is skipped and
//! written at a later turn end, and an unchanged session reads nothing.
use crate::failure::Failure;
use craft_engine::session::ledger;
use craft_platform::state;
use serde_json::Value;
use std::path::Path;

/// The ledger; `Null` when there is none.
pub fn read(root: &Path) -> Result<Value, Failure> {
    let file = state::ledger(root, false)?;
    let ledger = state::read(&file, ledger::BYTES)?.unwrap_or(Value::Null);
    ledger::validate(&ledger)?;
    Ok(ledger)
}

/// Write `session`'s entry at `now` when its delivery record counts something the ledger was
/// not given yet. Returns whether the ledger was written.
pub fn record(root: &Path, session: &str, now: i64) -> Result<bool, Failure> {
    let delivered = crate::hook::delivered::read(root, session)?;
    let Some(entry) = ledger::entry(session, &delivered, now, None) else {
        return Ok(false);
    };
    let digest = ledger::digest(&entry);
    if delivered["ledgered"] == digest.as_str() {
        return Ok(false);
    }
    let file = state::ledger(root, true)?;
    let Some(_lock) = state::lock(&file)? else {
        return Ok(false);
    };
    let current = state::read(&file, ledger::BYTES)?.unwrap_or(Value::Null);
    ledger::validate(&current)?;
    let earlier = ledger::find(&current, session);
    let entry = ledger::entry(session, &delivered, now, earlier).unwrap_or(entry);
    let written = !ledger::same(&entry, earlier);
    if written {
        state::write(
            &file,
            &ledger::merged(&current, entry, now),
            ledger::BYTES,
            false,
        )?;
    }
    drop(_lock);
    crate::hook::delivered::update(root, session, |record| {
        (record["ledgered"] != digest.as_str()).then(|| {
            let mut next = record.clone();
            next["ledgered"] = serde_json::json!(digest);
            next
        })
    })?;
    Ok(written)
}

const DAY_MS: i64 = 86_400_000;

/// The start of the period `since` names at `now`: `<n>d` for the last n days (default 7),
/// or a date (`YYYY-MM-DD`) or instant.
fn period(since: Option<&str>, now: i64) -> Result<i64, Failure> {
    let since = since.unwrap_or("7d");
    if let Some(days) = since.strip_suffix('d').and_then(|n| n.parse::<i64>().ok()) {
        return (1..=36_500)
            .contains(&days)
            .then(|| now - days * DAY_MS)
            .ok_or_else(|| "report --since takes a number of days from 1 to 36500".into());
    }
    craft_engine::timestamp::parse(since)
        .ok_or_else(|| "report --since takes <n>d or a date (YYYY-MM-DD)".into())
}

/// What the ledger holds for the period `since` names, summed per count, kind and rule.
pub fn report(root: &Path, since: Option<&str>, now: i64) -> Result<Value, Failure> {
    let since = period(since, now)?;
    let mut report = ledger::report(&read(root)?, since);
    report["activity"] = activity(root, since);
    Ok(report)
}

/// Craft's own failures in the period, from the retained telemetry and the summaries of
/// what the log rotated out; an unreadable store says so instead of failing the report.
fn activity(root: &Path, since: i64) -> Value {
    use craft_engine::telemetry::summary;
    let root = craft_platform::telemetry::root(root);
    let records = match craft_platform::telemetry::snapshot(&root) {
        Ok((records, _)) => records,
        Err(error) => return serde_json::json!({ "error": error.to_string() }),
    };
    match crate::telemetry::retained::summaries(&root) {
        Ok(kept) => summary::activity(&records, &kept, &craft_engine::timestamp::format(since)),
        Err(error) => serde_json::json!({ "error": error.message }),
    }
}
