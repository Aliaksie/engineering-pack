//! Work the session picked up from a tracker, and whether its start waits for the user's
//! delivery choice. An issue the session read, then a branch, an edit or a commit, is work on
//! an issue whatever the prompt said: until the user chose how it is delivered, that first
//! change is refused with the step that asks them.
use super::{
    ANSWER, ANSWERS_SEEN, BRANCHED, INTAKE, PICKUP, RECORD_BYTES, SAID, SCOPE, STOPPED,
    WORK_OFFERED, attended, locked, modules, record_file,
};
use crate::failure::Failure;
use crate::session::read_record;
use craft_engine::ticket::{self, pickup};
use craft_platform::state;
use serde_json::{Value, json};
use std::path::Path;

/// How many issue ids a session keeps between two decisions.
const ISSUES: usize = 8;

/// The issues `command` reads: with a known tracker CLI, or as the project's configured
/// `task.read` does. `None` when it reads none.
pub(crate) fn reads(settings: &Value, command: &str) -> Option<Vec<String>> {
    pickup::reads(command).or_else(|| {
        let (marker, plan) = configured(settings)?;
        let args: Vec<String> = plan["args"]
            .as_array()?
            .iter()
            .filter_map(|arg| arg.as_str().map(str::to_owned))
            .collect();
        pickup::configured_reads(command, plan["command"].as_str()?, &args, marker)
    })
}

/// The issue a tool call reads, as [`reads`] says of a command; empty when it names none.
pub(crate) fn tool_read(settings: &Value, call: &Value) -> Option<String> {
    let (tool, input) = (call["tool"].as_str()?, &call["input"]);
    pickup::tool_read(tool, input).or_else(|| {
        let (marker, plan) = configured(settings)?;
        if !tool.ends_with(plan["tool"].as_str()?) {
            return None;
        }
        let field = plan["arguments"].as_object()?.iter().find(|(_, value)| {
            value.as_str() == Some(marker)
                || value.as_u64().is_some_and(|id| marker.parse() == Ok(id))
        });
        let id = field.map(|(name, _)| &input[name.as_str()]);
        Some(id.map_or_else(String::new, |id| {
            id.as_str().map_or_else(|| id.to_string(), str::to_owned)
        }))
    })
}

/// The project's own `task.read`, planned for a stand-in issue so its place is known.
fn configured(settings: &Value) -> Option<(&'static str, Value)> {
    ["90071", "CRAFT-90071"].into_iter().find_map(|marker| {
        craft_engine::services::plan(settings, "task.read", &json!({"id": marker}))
            .ok()
            .map(|plan| (marker, plan))
    })
}

/// Whether a tracker's issue still waits for the user's choice in this session: one read or
/// taken in, and no delivery chosen since. Work named otherwise is then asked about too, so
/// another name does not skip the question.
pub(super) fn waits(root: &Path, session: &str) -> bool {
    let record = record_file(root, session, false)
        .and_then(|file| read_record(&file, RECORD_BYTES))
        .unwrap_or(Value::Null);
    record[PICKUP].is_object() || undecided(&record).is_some()
}

/// The session read issues `ids`; none when the read did not name one. Issues of the work
/// already decided are not picked up again.
pub(crate) fn note(root: &Path, session: &str, ids: &[String]) -> Result<(), Failure> {
    let file = record_file(root, session, true)?;
    let _lock = locked(&file);
    let mut record = read_record(&file, RECORD_BYTES)?;
    let decided = record["ticket"].as_str().and_then(ticket::issue_id);
    let ids: Vec<&String> = ids.iter().filter(|id| !id.is_empty()).collect();
    if decided.is_some() && !ids.is_empty() && ids.iter().all(|id| Some(*id) == decided.as_ref()) {
        return Ok(());
    }
    let mut kept: Vec<String> = issues(&record);
    let before = kept.len();
    for id in ids {
        if kept.len() < ISSUES && id.len() <= 64 && !kept.contains(id) {
            kept.push(id.clone());
        }
    }
    if record[PICKUP].is_object() && kept.len() == before {
        return Ok(());
    }
    if record.is_null() {
        record = json!({"formatVersion": 1});
    }
    record[PICKUP] = json!({"issues": kept, "at": crate::telemetry::now_ms()});
    Ok(state::write(&file, &record, RECORD_BYTES, false)?)
}

fn issues(record: &Value) -> Vec<String> {
    record[PICKUP]["issues"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|id| id.as_str().map(str::to_owned))
        .collect()
}

/// The intake whose choice the user has not made: decided by Craft or asked, and no delivery
/// recorded for it since.
fn undecided(record: &Value) -> Option<&str> {
    let intake = &record[INTAKE];
    let reference = intake["ticket"].as_str()?;
    if record[STOPPED]["ticket"] == reference {
        return None;
    }
    let same = record["ticket"] == reference;
    let decided = same
        && (record["source"] != super::BY_CRAFT
            || record["acceptedAt"].as_i64() >= intake["at"].as_i64());
    (!decided).then_some(reference)
}

/// Why a change of the repository waits, with the step that lets it go on; `None` when
/// nothing waits, no one can answer, or the record cannot be read. `starting` is a new branch
/// or worktree: once a delivery was chosen, only that starts work on another issue, so
/// reading one for background holds nothing.
pub(crate) fn due(root: &Path, session: &str, host: &str, starting: bool) -> Option<String> {
    let file = record_file(root, session, false).ok()?;
    let record = read_record(&file, RECORD_BYTES).ok()?;
    let asked = undecided(&record);
    let picked =
        record[PICKUP].is_object() && (starting || record.get("ticket").is_none_or(Value::is_null));
    if asked.is_none() && !picked || attended(root, session).unattended {
        return None;
    }
    // A task claimed from a plan or an earlier session was decided where it was planned.
    if asked.is_none() && crate::session::bound(root, session).unwrap_or(true) {
        return None;
    }
    let craft = crate::craft();
    let command = |selector: &str| {
        format!(
            "{craft} ticket {selector} --criteria clear|unclear|missing --questions <n> --path <file> [--path <file>]... --host {host} --session {session}"
        )
    };
    let alone = "Run it as a command of its own, then follow the `next` it prints";
    if let Some(reference) = asked {
        let choice = match record[INTAKE]["mode"].as_str() {
            Some("ask") => "its open questions are not answered",
            _ => "the user has not chosen how to deliver it",
        };
        return Some(format!(
            "Craft holds this change: {reference} was taken in and {choice}. Ask the user as the intake's `next` said. To see it again, run `{}`. If the user moved on to other work, name that with `--ticket` or `--work <name>` instead. {alone}.",
            command(&ticket::selector(reference))
        ));
    }
    let ids = issues(&record);
    let (named, selector) = match ids.as_slice() {
        [] => (String::new(), "--ticket <its URL or key>".to_owned()),
        [id] => (format!(" ({id})"), format!("--ticket {id}")),
        ids => (
            format!(" ({})", ids.join(", ")),
            "--ticket <its URL or key>".to_owned(),
        ),
    };
    Some(format!(
        "Craft holds this change: this session read a tracker issue{named} and the user was not asked how to deliver the work. For the issue this change is for, run `{}`. For work that belongs to no issue, name it with `--work <name>` in place of `--ticket`. {alone}: it says how to ask the user whether to plan first or implement directly. A subagent that cannot ask reports this to the session that started it.",
        command(&selector)
    ))
}

/// The user answered a question of the host: a choice in the delivery question about the
/// session's last intake is kept, so only that answer records it.
pub(crate) fn chosen(root: &Path, session: &str, answers: &Value) -> Result<(), Failure> {
    let Ok(file) = record_file(root, session, false) else {
        return Ok(());
    };
    let _lock = locked(&file);
    let mut record = read_record(&file, RECORD_BYTES)?;
    let Some(reference) = record[INTAKE]["ticket"].as_str().map(str::to_owned) else {
        return Ok(());
    };
    let Some(choice) = pickup::observed_choice(answers, &reference) else {
        return Ok(());
    };
    record[ANSWER] =
        json!({"ticket": reference, "choice": choice.name(), "at": crate::telemetry::now_ms()});
    Ok(state::write(&file, &record, RECORD_BYTES, false)?)
}

/// Who chose to implement `reference` directly: `host-observed` when the user picked it in
/// the host's question, `agent` when Craft only has the agent's word. Refused where Craft
/// sees the user's answers and saw neither that choice nor any words of theirs since the
/// question was due.
pub(super) fn direct_source(
    record: &Value,
    reference: &str,
    unattended: bool,
) -> Result<&'static str, Failure> {
    let answer = &record[ANSWER];
    let asked = record[INTAKE]["at"].as_i64().unwrap_or(0);
    let current = answer["ticket"] == reference && answer["at"].as_i64().unwrap_or(0) >= asked;
    if current && answer["choice"] == "direct" {
        return Ok(ticket::HOST_OBSERVED);
    }
    let since = asked.max(record["acceptedAt"].as_i64().unwrap_or(0));
    let said = record[SAID].as_i64().is_some_and(|at| at >= since);
    if record[ANSWERS_SEEN] != true || unattended || said || current && answer["choice"] == "other"
    {
        return Ok("agent");
    }
    Err(format!(
        "the user has not chosen to implement {reference} directly; ask them with the host's question tool, the question ending with \"{}\", options \"{}\" and \"{}\" (in the user's language, mark and numbers kept), then record their choice",
        pickup::delivery_mark(reference),
        pickup::PLAN_FIRST,
        pickup::DIRECT
    )
    .into())
}

/// A new branch or worktree: whether it starts other work than the delivery the session
/// decided or was offered last. The first one belongs to that work, and so does each one
/// while its plan is open.
pub(crate) fn branched(root: &Path, session: &str) -> Result<bool, Failure> {
    let file = record_file(root, session, true)?;
    let _lock = locked(&file);
    let mut record = read_record(&file, RECORD_BYTES)?;
    if record.is_null() {
        record = json!({"formatVersion": 1});
    }
    if record[BRANCHED] != true {
        record[BRANCHED] = json!(true);
        state::write(&file, &record, RECORD_BYTES, false)?;
        return Ok(false);
    }
    let open = record["delivery"] == "plan"
        && record["plan"]
            .as_str()
            .and_then(|plan| crate::plan::read(root, plan).ok()?)
            .is_some_and(|plan| plan["state"] != "completed");
    Ok(!open)
}

/// The modules `files` add to work Craft itself decided as direct from the files the agent
/// named: said once, so the delivery is decided again for what the work became.
pub(crate) fn outgrown(
    root: &Path,
    settings: &Value,
    session: &str,
    files: &[String],
) -> Result<Vec<String>, Failure> {
    let Ok(file) = record_file(root, session, false) else {
        return Ok(Vec::new());
    };
    let _lock = locked(&file);
    let mut record = read_record(&file, RECORD_BYTES)?;
    let Some(decided) = record[SCOPE].as_array().filter(|scope| !scope.is_empty()) else {
        return Ok(Vec::new());
    };
    let added: Vec<String> = modules(settings, files)?
        .into_iter()
        .filter(|module| !decided.iter().any(|known| known == module))
        .collect();
    // A change of tests only names its test folder; the code it tests is what counts.
    let code = files
        .iter()
        .any(|file| !craft_engine::standards::change::test_file(file));
    if added.is_empty() || !code {
        return Ok(Vec::new());
    }
    if let Some(fields) = record.as_object_mut() {
        fields.remove(SCOPE);
        fields.insert(WORK_OFFERED.into(), json!(true));
    }
    state::write(&file, &record, RECORD_BYTES, false)?;
    Ok(added)
}
