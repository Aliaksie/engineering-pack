//! Test runs the hooks observe: one history per session, each run with the verdict its
//! runner's summary gave and the source digest of the tree it ran on. A run counts for the
//! code only while that digest is the current one.
use crate::failure::Failure;
use crate::session::read_record;
use craft_engine::session::{self, test_runs};
use craft_platform::{
    files,
    repository::snapshot::{Changes, Reading},
    state,
};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

const RUNS_FILE: &str = "test-runs.json";
const RUNS_BYTES: usize = 65_536;
/// Bytes read from the end of a finished background command's output.
const OUTPUT_TAIL_BYTES: usize = 65_536;

fn file(root: &Path, session: &str, create: bool) -> Result<PathBuf, Failure> {
    session::identity(&serde_json::json!(session), &serde_json::json!("test-runs"))?;
    Ok(state::file(root, RUNS_FILE, create, Some(session))?)
}

/// The source digest of the tree as it is now (`null` when it cannot be fingerprinted), over
/// the repositories a task names, as acceptance evidence binds to it.
pub fn source(tree: &Reading, repositories: Option<&Value>) -> Result<Value, Failure> {
    Ok(session::source(&tree.workspace(repositories)?))
}

/// The [`craft_engine::checks::content`] of the tree as it is now over the same
/// repositories, and whether a file is unstaged or untracked, so a commit takes other content.
pub fn content(tree: &Reading, repositories: Option<&Value>) -> Result<(Value, bool), Failure> {
    let found = tree.task_changes(repositories, &|_| None)?;
    let unstaged = found.iter().any(|(_, changes)| changes.unstaged);
    let checkouts = Value::from(checkouts(&found));
    Ok((craft_engine::checks::content(&checkouts), unstaged))
}

/// Each checkout of `found` as [`craft_engine::checks::content`] reads it.
pub fn checkouts(found: &[(String, Changes)]) -> Vec<Value> {
    found
        .iter()
        .map(|(path, changes)| {
            serde_json::json!({"path": path, "head": changes.head,
                "files": changes.uncommitted, "complete": changes.complete})
        })
        .collect()
}

/// A test command as the host reported it: where it ran and, when the host names it, the id
/// of its tool call, so the same event delivered twice is one run.
pub struct Ran<'a> {
    pub host: &'a str,
    pub command: &'a str,
    pub call: Option<&'a str>,
}

/// Record one observed run; returns it. A busy history keeps its state. The same tool
/// call delivered again records nothing and returns `null`: what it says was said.
pub fn record(
    root: &Path,
    session: &str,
    ran: &Ran,
    verdict: &Value,
    repositories: Option<&Value>,
) -> Result<Value, Failure> {
    let source = source(&Reading::of(root), repositories)?;
    record_at(root, session, ran, verdict, &source)
}

/// Record one observed run against the source digest the caller captured, for a command
/// that may itself have changed the tree it ran on.
pub fn record_at(
    root: &Path,
    session: &str,
    ran: &Ran,
    verdict: &Value,
    source: &Value,
) -> Result<Value, Failure> {
    let at = craft_engine::timestamp::format(crate::telemetry::now_ms());
    let mut run = test_runs::observation(verdict, ran.command, ran.host, &at, source);
    if let Some(call) = ran.call {
        run["call"] = json!(call);
    }
    let target = file(root, session, true)?;
    let Some(_lock) = state::lock(&target)? else {
        return Ok(run);
    };
    let history = read_record(&target, RUNS_BYTES)?;
    if test_runs::known(&history, &run) {
        return Ok(Value::Null);
    }
    let next = test_runs::observed(&history, run.clone());
    state::write(&target, &next, RUNS_BYTES, false)?;
    Ok(run)
}

/// Remember a test command the host moved to the background (`background`: its `task` and,
/// when named, its `output` file) with the tree it started on. No run is recorded until its
/// result arrives.
pub fn started(
    root: &Path,
    session: &str,
    ran: &Ran,
    background: &Value,
    repositories: Option<&Value>,
) -> Result<(), Failure> {
    let source = source(&Reading::of(root), repositories)?;
    let target = file(root, session, true)?;
    let Some(_lock) = state::lock(&target)? else {
        return Ok(());
    };
    let entry = json!({"task": background["task"], "output": background["output"],
        "call": ran.call, "command": ran.command, "host": ran.host, "source": source});
    let next = test_runs::awaited(&read_record(&target, RUNS_BYTES)?, entry);
    Ok(state::write(&target, &next, RUNS_BYTES, false)?)
}

/// Record the runs of background test commands the host's `prompt` says have ended, each
/// against the tree it started on. A task this session did not start as a test command, or
/// one whose output is gone, records nothing.
pub fn arrived(root: &Path, session: &str, prompt: &str) -> Result<(), Failure> {
    let ended = test_runs::notified(prompt);
    if ended.is_empty() {
        return Ok(());
    }
    let target = file(root, session, false)?;
    if !target.exists() {
        return Ok(());
    }
    for task in ended {
        let found = {
            let Some(_lock) = state::lock(&target)? else {
                return Ok(());
            };
            let history = read_record(&target, RUNS_BYTES)?;
            let id = task["task"].as_str().unwrap_or_default();
            let Some((found, next)) = test_runs::arrived(&history, id) else {
                continue;
            };
            state::write(&target, &next, RUNS_BYTES, false)?;
            found
        };
        let Some(output) = [&found["output"], &task["output"]]
            .iter()
            .find_map(|path| path.as_str())
            .and_then(|path| files::read_tail(Path::new(path), OUTPUT_TAIL_BYTES).ok())
        else {
            continue;
        };
        // The whole command, not the shortened form a run keeps.
        let command = found["command"].as_str().unwrap_or_default();
        let verdict = test_runs::classify_command(
            task["exit"].as_i64(),
            &String::from_utf8_lossy(&output),
            command,
        );
        let ran = Ran {
            host: found["host"].as_str().unwrap_or("host"),
            command,
            call: found["call"].as_str(),
        };
        record_at(root, session, &ran, &verdict, &found["source"])?;
    }
    Ok(())
}

/// Add the runs an earlier session's directory `from` keeps to this session's history, oldest
/// first, for a task handed over with its evidence. A history that cannot be read refuses.
pub fn adopt(root: &Path, session: &str, from: &Path) -> Result<(), Failure> {
    let earlier = read_record(&from.join(RUNS_FILE), RUNS_BYTES)?;
    if earlier["runs"].as_array().is_none_or(Vec::is_empty) {
        return Ok(());
    }
    let target = file(root, session, true)?;
    let Some(_lock) = state::lock(&target)? else {
        return Err("the session's test-run record is busy; adopt the task again".into());
    };
    let own = read_record(&target, RUNS_BYTES)?;
    let next = test_runs::merged(&earlier, &own);
    Ok(state::write(&target, &next, RUNS_BYTES, false)?)
}

/// What a session observed that evidence may be taken from: the trees and contents that
/// stand for the one now, the current one first, and the ids of the project's declared checks.
pub struct Basis<'a> {
    pub sources: &'a [Value],
    pub contents: &'a [Value],
    pub declared: &'a [String],
}

/// Ledger records that ask for the observed run (`"tests": "observed"`) get it: the test run
/// that decides the current tree or, where the record's check is one the project declares or
/// the record names one (`"observed:<id>"`), the newest `craft check` run of it. Both that
/// request and a record carrying observed counts need format 2; observed counts must be ones
/// Craft gave, from this session's runs or the ledger already `saved`; and a tree with no
/// observed run refuses the request.
pub fn fill_evidence(
    root: &Path,
    session: &str,
    basis: &Basis,
    saved: &Value,
    ledger: &mut Value,
) -> Result<(), Failure> {
    let asks = |record: &Value| {
        record["tests"]
            .as_str()
            .is_some_and(|tests| tests == "observed" || tests.starts_with("observed:"))
    };
    let claims = |record: &Value| record["tests"]["source"] == "observed";
    let Some(records) = ledger["records"].as_array() else {
        return Ok(());
    };
    if !records.iter().any(|record| asks(record) || claims(record)) {
        return Ok(());
    }
    if ledger["formatVersion"] != 2 {
        return Err(
            "observed test evidence needs an acceptance ledger with formatVersion 2".into(),
        );
    }
    let history = read_record(&file(root, session, false)?, RUNS_BYTES)?;
    if let Some(record) = records
        .iter()
        .find(|record| !test_runs::vouched(record, &history, saved))
    {
        return Err(format!(
            "acceptance evidence {} claims observed tests Craft did not observe; ask for them with \"tests\": \"observed\" or declare them with source declared",
            record["id"]
        )
        .into());
    }
    if !records.iter().any(asks) {
        return Ok(());
    }
    let run = basis
        .sources
        .iter()
        .find_map(|source| test_runs::current(&history, source));
    let mut checks = None;
    for record in ledger["records"]
        .as_array_mut()
        .into_iter()
        .flatten()
        .filter(|record| asks(record))
    {
        let named = record["tests"]
            .as_str()
            .and_then(|tests| tests.strip_prefix("observed:"))
            .or(record["checkId"].as_str())
            .map(str::to_owned)
            .filter(|id| {
                record["tests"] != "observed" || basis.declared.iter().any(|known| known == id)
            });
        if let Some(id) = named {
            if checks.is_none() {
                checks = Some(crate::checks::history(root, session)?);
            }
            let history = checks.as_ref().unwrap_or(&Value::Null);
            *record =
                test_runs::check_evidence(record, &id, history, basis.sources, basis.contents)?;
            continue;
        }
        let run = run.ok_or(
            "no test run observed on the current tree in this session; run the tests through the host's shell tool first",
        )?;
        *record = test_runs::evidence(record, run)?;
        // A whole-tree commit carried the tree the run saw to the current one.
        record["binding"]["identity"] = basis.sources[0].clone();
    }
    Ok(())
}

/// [`status`], or when no run was observed on the tree now, that of the newest tree in
/// `sources` (the tree now first, then each one a whole-tree commit carried to it) a run was
/// observed on.
pub fn status_carried(
    tree: &Reading,
    session: &str,
    repositories: Option<&Value>,
    sources: &[Value],
) -> Result<Option<Value>, Failure> {
    let status = status(tree, session, repositories)?;
    if !status
        .as_ref()
        .is_some_and(|status| status["status"] == "not-run")
    {
        return Ok(status);
    }
    let history = read_record(&file(tree.root(), session, false)?, RUNS_BYTES)?;
    for source in sources.iter().skip(1) {
        if test_runs::current(&history, source).is_some() {
            return Ok(Some(test_runs::status(&history, source)));
        }
    }
    Ok(status)
}

/// The test status of the current tree in `session`: `{status, …}` by the run that decides
/// it, or `None` when the session observed no test run at all.
pub fn status(
    tree: &Reading,
    session: &str,
    repositories: Option<&Value>,
) -> Result<Option<Value>, Failure> {
    let history = read_record(&file(tree.root(), session, false)?, RUNS_BYTES)?;
    if history.is_null() {
        return Ok(None);
    }
    let status = test_runs::status(&history, &source(tree, repositories)?);
    // Runs an earlier release recorded carry the source as it fingerprinted the tree.
    if status["status"] == "not-run" {
        let earlier = session::source(&tree.earlier(repositories)?);
        if test_runs::current(&history, &earlier).is_some() {
            return Ok(Some(test_runs::status(&history, &earlier)));
        }
    }
    Ok(Some(status))
}
