//! What Craft caught across a project's sessions: one entry per session with the counts its
//! delivery record holds, kept for a bounded period and number of sessions, and summed over a
//! period for `craft report`. Counts and rule names only; no path, text or session id.
//!
//! `{formatVersion: 1, sessions: [{session, first, last, counts: {<count>: n},
//! kinds: {<kind>: {raised?, fixed?, dismissed?, leftOpen?}}, rules: {<rule>: {…}}}]}`, oldest
//! first. `session` is a one-way identity of the session id; `first` and `last` are the
//! milliseconds of the first and the latest turn end that wrote the entry. A count or kind
//! this version does not know is a later version's: it is kept and left out of the report.
use crate::session::delivered;
use serde_json::{Map, Value, json};

/// Days an entry is kept after its session's last write.
pub const DAYS: i64 = 90;
/// Sessions the ledger keeps; the oldest are forgotten first.
pub const SESSIONS: usize = 256;
/// Largest ledger file.
pub const BYTES: usize = 1_048_576;
/// Rules one entry names; the rules with the most findings are kept.
const ENTRY_RULES: usize = 32;
const DAY_MS: i64 = 86_400_000;
/// The session counts an entry keeps, in the order a report lists them.
pub const COUNTS: &[&str] = &[
    "findingsRaised",
    "findingsFixed",
    "findingsDismissed",
    "findingsLeftOpen",
    "emptyTestRuns",
    "testsRefuted",
    "completionsOverstated",
    "claimsContradicted",
    "evidenceStale",
    "lookupsAnswered",
    "resumes",
    "commandsRefused",
    "hookFailures",
];
const STATES: &[&str] = &["raised", "fixed", "dismissed", "leftOpen"];
/// Counts and kinds one entry may hold, those of later versions included, and the longest
/// name of one.
const ENTRY_COUNTS: usize = 32;
const ENTRY_KINDS: usize = 16;
const NAME_BYTES: usize = 64;

/// The one-way identity a ledger entry gives `session`.
pub fn session_key(session: &str) -> String {
    crate::identity(&["ledger", session])[..16].to_string()
}

fn total(tally: &Value) -> u64 {
    STATES
        .iter()
        .map(|state| tally[*state].as_u64().unwrap_or(0))
        .sum()
}

/// The entry of a session whose delivery record is `record`, written at `now`; `earlier` is
/// its entry already in the ledger. `None` when the session counted nothing.
pub fn entry(session: &str, record: &Value, now: i64, earlier: Option<&Value>) -> Option<Value> {
    let all = delivered::counts(record);
    let counts: Map<String, Value> = COUNTS
        .iter()
        .filter_map(|name| {
            let count = all[*name].as_u64().filter(|count| *count > 0)?;
            Some((name.to_string(), json!(count)))
        })
        .collect();
    if counts.is_empty() {
        return None;
    }
    let findings = delivered::findings(record);
    let mut rules: Vec<(&String, &Value)> = findings["rules"]
        .as_object()
        .into_iter()
        .flatten()
        .collect();
    rules.sort_by(|a, b| total(b.1).cmp(&total(a.1)).then(a.0.cmp(b.0)));
    rules.truncate(ENTRY_RULES);
    let rules: Map<String, Value> = rules
        .into_iter()
        .map(|(id, tally)| (id.clone(), tally.clone()))
        .collect();
    let first = earlier
        .and_then(|entry| entry["first"].as_i64())
        .unwrap_or(now);
    Some(json!({
        "session": session_key(session),
        "first": first,
        "last": now,
        "counts": counts,
        "kinds": findings["kinds"],
        "rules": rules,
    }))
}

/// The entry of `session` in `ledger`, if any.
pub fn find<'a>(ledger: &'a Value, session: &str) -> Option<&'a Value> {
    let key = session_key(session);
    ledger["sessions"]
        .as_array()?
        .iter()
        .find(|entry| entry["session"] == key.as_str())
}

/// The identity of what `entry` says, apart from when it was written: the session's delivery
/// record keeps it, so an unchanged session does not read the ledger again.
pub fn digest(entry: &Value) -> String {
    crate::digest(&json!([entry["counts"], entry["kinds"], entry["rules"]]))[..16].to_string()
}

/// Whether `entry` says what `earlier` already says, apart from when it was written.
pub fn same(entry: &Value, earlier: Option<&Value>) -> bool {
    earlier.is_some_and(|earlier| {
        ["counts", "kinds", "rules"]
            .iter()
            .all(|field| entry[*field] == earlier[*field])
    })
}

/// `ledger` with `entry` in place of its session's earlier one, the newest last, and without
/// entries older than [`DAYS`] at `now` or past [`SESSIONS`] and [`BYTES`].
pub fn merged(ledger: &Value, entry: Value, now: i64) -> Value {
    let mut sessions: Vec<Value> = ledger["sessions"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|earlier| earlier["session"] != entry["session"])
        .collect();
    sessions.push(entry);
    sessions.sort_by_key(|entry| entry["last"].as_i64().unwrap_or(0));
    sessions.retain(|entry| now - entry["last"].as_i64().unwrap_or(0) < DAYS * DAY_MS);
    let excess = sessions.len().saturating_sub(SESSIONS);
    sessions.drain(..excess);
    let mut ledger = json!({"formatVersion": 1, "sessions": sessions});
    while serde_json::to_vec(&ledger).map_or(0, |bytes| bytes.len()) > BYTES {
        let sessions = ledger["sessions"].as_array_mut().expect("sessions");
        if sessions.len() <= 1 {
            break;
        }
        sessions.remove(0);
    }
    ledger
}

/// A tally of finding states; a state this version does not know is a later version's.
fn valid_tally(tally: &Value) -> bool {
    tally.as_object().is_some_and(|tally| {
        tally
            .iter()
            .all(|(state, count)| state.len() <= NAME_BYTES && count.is_u64())
    })
}

fn valid_tallies(tallies: &Value, valid_name: impl Fn(&str) -> bool, most: usize) -> bool {
    tallies.as_object().is_some_and(|tallies| {
        tallies.len() <= most
            && tallies
                .iter()
                .all(|(name, tally)| valid_name(name) && valid_tally(tally))
    })
}

fn valid_entry(entry: &Value) -> bool {
    let Some(fields) = entry.as_object() else {
        return false;
    };
    let known = ["session", "first", "last", "counts", "kinds", "rules"];
    let named = |name: &str| !name.is_empty() && name.len() <= NAME_BYTES;
    let counts = entry["counts"].as_object().is_some_and(|counts| {
        counts.len() <= ENTRY_COUNTS
            && counts
                .iter()
                .all(|(name, count)| named(name) && count.is_u64())
    });
    let rule = |name: &str| !name.is_empty() && name.len() <= delivered::RULE_BYTES;
    fields.keys().all(|field| known.contains(&field.as_str()))
        && entry["session"]
            .as_str()
            .is_some_and(|key| crate::values::lower_hex(key, 16))
        && entry["first"].as_i64().is_some_and(|first| first >= 0)
        && entry["last"]
            .as_i64()
            .is_some_and(|last| Some(last) >= entry["first"].as_i64())
        && counts
        && valid_tallies(&entry["kinds"], named, ENTRY_KINDS)
        && valid_tallies(&entry["rules"], rule, ENTRY_RULES)
}

/// A ledger as this module writes it; `Null` is an empty ledger.
pub fn validate(ledger: &Value) -> Result<(), String> {
    if ledger.is_null() {
        return Ok(());
    }
    let valid = ledger["formatVersion"] == 1
        && ledger.as_object().is_some_and(|fields| {
            fields
                .keys()
                .all(|field| field == "formatVersion" || field == "sessions")
        })
        && ledger["sessions"]
            .as_array()
            .is_some_and(|sessions| sessions.len() <= SESSIONS && sessions.iter().all(valid_entry));
    if valid {
        Ok(())
    } else {
        Err("invalid value ledger".into())
    }
}

fn add_tallies(target: &mut Value, tallies: &Value) {
    for (name, tally) in tallies.as_object().into_iter().flatten() {
        for state in STATES {
            if let Some(count) = tally[*state].as_u64() {
                let sum = target[name][*state].as_u64().unwrap_or(0) + count;
                target[name][*state] = json!(sum);
            }
        }
    }
}

/// The sessions of `ledger` whose last write is at or after `since`, summed:
/// `{since, sessions, first?, last?, counts, kinds, rules}`. Every count is present, zero
/// included; kinds and rules list only those with findings, rules by most findings.
pub fn report(ledger: &Value, since: i64) -> Value {
    let entries: Vec<&Value> = ledger["sessions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|entry| entry["last"].as_i64().is_some_and(|last| last >= since))
        .collect();
    let mut counts: Map<String, Value> = COUNTS
        .iter()
        .map(|name| (name.to_string(), json!(0)))
        .collect();
    let (mut kinds, mut rules) = (json!({}), json!({}));
    for entry in &entries {
        for name in COUNTS {
            let sum =
                counts[*name].as_u64().unwrap_or(0) + entry["counts"][*name].as_u64().unwrap_or(0);
            counts[*name] = json!(sum);
        }
        add_tallies(&mut kinds, &entry["kinds"]);
        add_tallies(&mut rules, &entry["rules"]);
    }
    let kinds: Map<String, Value> = delivered::KINDS
        .iter()
        .filter_map(|(_, name)| Some((name.to_string(), kinds.get(*name)?.clone())))
        .collect();
    let mut rules: Vec<(String, Value)> = rules
        .as_object()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .collect();
    rules.sort_by(|a, b| total(&b.1).cmp(&total(&a.1)).then(a.0.cmp(&b.0)));
    let mut result = json!({
        "since": since,
        "sessions": entries.len(),
        "counts": counts,
        "kinds": kinds,
        "rules": rules.into_iter().collect::<Map<String, Value>>(),
    });
    if let Some(first) = entries.iter().filter_map(|e| e["first"].as_i64()).min() {
        result["first"] = json!(first);
    }
    if let Some(last) = entries.iter().filter_map(|e| e["last"].as_i64()).max() {
        result["last"] = json!(last);
    }
    result
}

fn day(ms: i64) -> String {
    crate::timestamp::format(ms)[..10].to_string()
}

fn tally_text(tally: &Value) -> String {
    let of = |state: &str| tally[state].as_u64().unwrap_or(0);
    let mut parts = vec![
        format!("{} raised", of("raised")),
        format!("{} fixed", of("fixed")),
    ];
    if of("dismissed") > 0 {
        parts.push(format!("{} left in place after an edit", of("dismissed")));
    }
    if of("leftOpen") > 0 {
        parts.push(format!("{} left open", of("leftOpen")));
    }
    parts.join(", ")
}

/// The report as text.
pub fn text(report: &Value) -> String {
    let sessions = report["sessions"].as_u64().unwrap_or(0);
    let since = day(report["since"].as_i64().unwrap_or(0));
    if sessions == 0 {
        return format!(
            "Craft recorded nothing in this project since {since}: no session counted a finding, test run, refused verification, unmet or contradicted report, lookup, restored context, refusal or hook failure.\n{}{}",
            uncounted_text(&report["activity"]["uncounted"]),
            activity_text(&report["activity"])
        );
    }
    let first = day(report["first"].as_i64().unwrap_or(0));
    let last = day(report["last"].as_i64().unwrap_or(0));
    let plural = if sessions == 1 { "session" } else { "sessions" };
    let of = |name: &str| report["counts"][name].as_u64().unwrap_or(0);
    let mut out =
        format!("Craft in this project since {since}: {sessions} {plural} ({first} to {last})\n");
    out.push_str(&format!(
        "\nFindings: {}\n",
        tally_text(&json!({
            "raised": of("findingsRaised"),
            "fixed": of("findingsFixed"),
            "dismissed": of("findingsDismissed"),
            "leftOpen": of("findingsLeftOpen"),
        }))
    ));
    for (name, tally) in report["kinds"].as_object().into_iter().flatten() {
        out.push_str(&format!("  {name}: {}\n", tally_text(tally)));
    }
    if let Some(rules) = report["rules"]
        .as_object()
        .filter(|rules| !rules.is_empty())
    {
        out.push_str("\nBy rule:\n");
        for (id, tally) in rules {
            out.push_str(&format!("  {id}: {}\n", tally_text(tally)));
        }
    }
    out.push('\n');
    for (name, label) in [
        ("emptyTestRuns", "Test runs that ran no test"),
        (
            "testsRefuted",
            "Passing verifications refused after a failing test run",
        ),
        (
            "completionsOverstated",
            "Completions reported while required steps were unmet",
        ),
        (
            "claimsContradicted",
            "Reported results contradicted by what Craft observed",
        ),
        (
            "evidenceStale",
            "Required steps whose evidence was on an earlier revision",
        ),
        ("lookupsAnswered", "Lookups answered from the project index"),
        ("resumes", "Contexts restored after compaction"),
        ("commandsRefused", "Commands refused by the safety policy"),
        ("hookFailures", "Hook failures"),
    ] {
        out.push_str(&format!("{label}: {}\n", of(name)));
    }
    out.push_str(&uncounted_text(&report["activity"]["uncounted"]));
    out.push_str(&activity_text(&report["activity"]));
    out
}

/// The sessions an earlier release ran without writing the ledger: their counts are unknown.
fn uncounted_text(uncounted: &Value) -> String {
    let sessions = uncounted["sessions"].as_u64().unwrap_or(0);
    if sessions == 0 {
        return String::new();
    }
    let versions: Vec<&str> = uncounted["versions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    format!(
        "\nNot counted: {sessions} {} ran hooks of Craft {}, which writes no counts here; what they caught is unknown, not zero.\n",
        if sessions == 1 { "session" } else { "sessions" },
        versions.join(", ")
    )
}

/// Craft's own failures in the period, and where they were read from.
fn activity_text(activity: &Value) -> String {
    if let Some(error) = activity["error"].as_str() {
        return format!("\nCraft's own failures: unknown, telemetry unreadable ({error})\n");
    }
    let Some(failures) = activity["failures"].as_array() else {
        return String::new();
    };
    let from = match activity["source"].as_str() {
        Some("events+summaries") => "retained events and session summaries",
        Some("summaries") => "session summaries",
        Some("events") => "retained events",
        _ => "nothing retained",
    };
    let total: u64 = failures.iter().filter_map(|f| f["count"].as_u64()).sum();
    let mut out = format!("\nCraft's own failures (from {from}): {total}\n");
    for failure in failures.iter().take(10) {
        out.push_str(&format!(
            "  {}\n",
            crate::telemetry::summary::failure_text(failure)
        ));
    }
    if failures.len() > 10 {
        out.push_str(&format!("  and {} more in --json\n", failures.len() - 10));
    }
    if let Some(through) = activity["evictedThrough"].as_str() {
        out.push_str(&format!(
            "  History through {} is no longer kept.\n",
            &through[..10.min(through.len())]
        ));
    }
    out
}

#[cfg(test)]
mod tests;
