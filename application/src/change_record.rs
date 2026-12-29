//! The change record of a session, built from the records the session already keeps: the
//! plan approval of its ticket, the declared checks over the files it changed and the runs of
//! them, the observed test status, the acceptance coverage of its task and the review
//! standards of its change. Nothing is written but the contents a whole-tree commit carries.
use crate::failure::Failure;
use crate::session::read_record;
use craft_engine::session::{self, change_record};
use craft_engine::{checks, routing, standards};
use craft_platform::{
    repository::snapshot::{self, Reading},
    state,
};
use serde_json::{Value, json};
use std::path::Path;

mod reviews;
use reviews::{REVIEWS_BYTES, reviews_file};
pub(crate) use reviews::{Returned, record_review, reviewed_commits};

const CARRIED: &str = "carried-sources.json";
/// The links, and while a commit runs the files it may take.
const CARRIED_BYTES: usize = 131_072;
/// The stop review's record, read for the commit each checkout was on when the session began.
const STOP_REVIEW: &str = "stop-review.json";
const STOP_REVIEW_BYTES: usize = 128 * 1024;

fn carried_file(root: &Path, session: &str, create: bool) -> Result<std::path::PathBuf, Failure> {
    session::identity(&json!(session), &json!("carried-sources"))?;
    Ok(state::file(root, CARRIED, create, Some(session))?)
}

fn repositories(root: &Path, session: &str) -> Option<Value> {
    crate::session::active_binding(root, session)
        .ok()
        .flatten()
        .and_then(|binding| binding.get("repositories").cloned())
}

/// Whether the session ran a check or a test whose source a commit could carry.
fn has_runs(root: &Path, session: &str) -> bool {
    ["check-runs.json", "test-runs.json"]
        .iter()
        .any(|name| state::file(root, name, false, Some(session)).is_ok_and(|file| file.exists()))
}

/// Before the session's own `git commit`: the content of the tree with its uncommitted files,
/// which the commit carries forward if it takes exactly that.
pub(crate) fn commit_started(root: &Path, session: &str) -> Result<(), Failure> {
    if !has_runs(root, session) {
        return Ok(());
    }
    let repositories = repositories(root, session);
    let tree = Reading::of(root);
    let checkouts =
        crate::test_runs::checkouts(&tree.task_changes(repositories.as_ref(), &|_| None)?);
    let checkouts = Value::from(checkouts);
    let content = checks::content(&checkouts);
    let source = crate::test_runs::source(&tree, repositories.as_ref())?;
    let file = carried_file(root, session, true)?;
    let Some(_lock) = state::lock(&file)? else {
        return Ok(());
    };
    let mut record = read_record(&file, CARRIED_BYTES)?;
    if !record.is_object() {
        record = json!({"formatVersion": 1, "links": []});
    }
    record["pending"] = content;
    record["pendingSource"] = source;
    // Files that were not all read stand for no content.
    record["pendingFiles"] = if record["pending"].is_null() {
        Value::Null
    } else {
        checkouts
    };
    Ok(state::write(&file, &record, CARRIED_BYTES, false)?)
}

/// After that command: when it left nothing uncommitted and every file holds what it held
/// before, the content before it stands for the content now. A failed commit or one of part of
/// the tree leaves files uncommitted, and a merge, pull, checkout, reset, stash or edit in the
/// same command leaves files with other content: neither links anything.
pub(crate) fn commit_made(root: &Path, session: &str) -> Result<(), Failure> {
    let file = carried_file(root, session, false)?;
    if !file.exists() {
        return Ok(());
    }
    let Some(_lock) = state::lock(&file)? else {
        return Ok(());
    };
    let record = read_record(&file, CARRIED_BYTES)?;
    let pending = &record["pending"];
    if pending.is_null() {
        return Ok(());
    }
    let repositories = repositories(root, session);
    let tree = Reading::of(root);
    let (after, _) = crate::test_runs::content(&tree, repositories.as_ref())?;
    let before = &record["pendingFiles"];
    let of = |path: &str| {
        before
            .as_array()
            .into_iter()
            .flatten()
            .find(|checkout| checkout["path"] == path)
    };
    let found = tree.task_changes(repositories.as_ref(), &|path| {
        of(path)?["head"].as_str().map(str::to_owned)
    })?;
    let same = found.iter().all(|(path, changes)| {
        let top = tree.root().join(path);
        let digest = |file: &str| snapshot::content_digest(&top, file);
        changes.complete
            && changes.uncommitted.is_empty()
            && of(path).is_some_and(|before| {
                change_record::took_exactly(before, changes.committed.as_deref(), &digest)
            })
    });
    let (after, source_after) = if same {
        (
            after,
            crate::test_runs::source(&tree, repositories.as_ref())?,
        )
    } else {
        (Value::Null, Value::Null)
    };
    // The content links carry check runs; the tree with its index carries test runs and
    // acceptance evidence, which bind to it.
    let next = change_record::carried(&record, pending, &after);
    let next = change_record::carried(&next, &record["pendingSource"], &source_after);
    Ok(state::write(&file, &next, CARRIED_BYTES, false)?)
}

/// The commit a checkout was on when the session began, as the stop review keeps it: under
/// `began` once a stop ran, since each stop moves `head` on; `head` for the root,
/// `heads[<repository>]` for a selected repository.
fn session_start(record: &Value, path: &str) -> Option<String> {
    let record = record.get("began").unwrap_or(record);
    let head = if path.is_empty() {
        &record["head"]
    } else {
        &record["heads"][path.trim_end_matches('/')]
    };
    head.as_str().map(str::to_owned)
}

/// The files the session's change holds: committed since the session began, where the stop
/// review kept that commit, and uncommitted; and whether they are all of them, which they are
/// not when Git could not list them or listed too many.
fn changed_files(
    tree: &Reading,
    session: &str,
    repositories: Option<&Value>,
) -> Result<(Vec<Value>, bool), Failure> {
    let start = state::file(tree.root(), STOP_REVIEW, false, Some(session))
        .ok()
        .and_then(|file| read_record(&file, STOP_REVIEW_BYTES).ok())
        .unwrap_or(Value::Null);
    let found = tree.task_changes(repositories, &|path| session_start(&start, path))?;
    let mut files: Vec<String> = Vec::new();
    let complete = found.iter().all(|(path, changes)| {
        changes.complete && (changes.committed.is_some() || session_start(&start, path).is_none())
    });
    for (path, changes) in found {
        let named = changes
            .committed
            .unwrap_or_default()
            .into_iter()
            .chain(changes.uncommitted.into_iter().map(|(file, _)| file));
        for file in named {
            let file = if path.is_empty() {
                file
            } else {
                format!("{}/{file}", path.trim_end_matches('/'))
            };
            if !routing::private_path(&file) {
                files.push(file);
            }
        }
    }
    files.sort();
    files.dedup();
    let files = files.into_iter().map(Value::from).collect();
    Ok((files, complete))
}

/// What the caller already knows of the change: the intent of its work and, from a stop that
/// read the changed files' facts, review standards that apply besides those of its scope.
#[derive(Default)]
pub(crate) struct Known {
    pub intent: Option<String>,
    pub reviewed: Vec<Value>,
}

/// The trees that stand for the one `repository` describes: its source, then each one a
/// whole-tree commit of the session carried to it. An unreadable record carries nothing.
pub(crate) fn sources(root: &Path, session: &str, repository: &Value) -> Vec<Value> {
    let carried = carried_file(root, session, false)
        .and_then(|file| read_record(&file, CARRIED_BYTES))
        .unwrap_or(Value::Null);
    items(&change_record::identities(
        &session::source(repository),
        &carried,
    ))
}

/// What Craft observed of the tree `repository` describes, which every reader of a task's
/// acceptance judges it on: its [`sources`] and the status of its tests. A run history that
/// cannot be read is `unread`, never no failure.
pub(crate) fn observed(
    tree: &Reading,
    session: &str,
    repository: &Value,
    repositories: Option<&Value>,
) -> session::Observed {
    let sources = sources(tree.root(), session, repository);
    let tests = match crate::test_runs::status_carried(tree, session, repositories, &sources) {
        Ok(status) => status.unwrap_or(Value::Null),
        Err(_) => json!({"status": session::acceptance::UNREAD}),
    };
    session::Observed { sources, tests }
}

/// The contents that stand for the working tree now, as [`sources`] gives the trees.
pub(crate) fn contents(
    tree: &Reading,
    session: &str,
    repositories: Option<&Value>,
) -> Result<Vec<Value>, Failure> {
    let (content, _) = crate::test_runs::content(tree, repositories)?;
    let carried = read_record(&carried_file(tree.root(), session, false)?, CARRIED_BYTES)?;
    Ok(items(&change_record::identities(&content, &carried)))
}

fn items(value: &Value) -> Vec<Value> {
    value.as_array().cloned().unwrap_or_default()
}

/// The change record of `session` now. A record Craft cannot read is named in `unread`, never
/// an error; only a tree Git cannot describe at all fails.
pub(crate) fn build(
    root: &Path,
    settings: &Value,
    session: &str,
    known: Known,
) -> Result<Value, Failure> {
    build_from(&Reading::of(root), settings, session, known)
}

/// [`build`] over a reading of the tree the caller already took.
fn build_from(
    tree: &Reading,
    settings: &Value,
    session: &str,
    known: Known,
) -> Result<Value, Failure> {
    let root = tree.root();
    let mut unread: Vec<&str> = Vec::new();
    let binding = crate::session::active_binding(root, session).ok().flatten();
    let repositories = binding
        .as_ref()
        .and_then(|binding| binding.get("repositories").cloned());
    let repository = tree.workspace(repositories.as_ref())?;
    let source = session::source(&repository);
    let (content, _) = crate::test_runs::content(tree, repositories.as_ref())?;
    let carried =
        match carried_file(root, session, false).and_then(|f| read_record(&f, CARRIED_BYTES)) {
            Ok(record) => record,
            Err(_) => {
                unread.push("carried-sources");
                Value::Null
            }
        };
    // The tree with its index as it is now, then each one a whole-tree commit of the session
    // carried here; check runs also by the content they read.
    let mut identities = items(&change_record::identities(&source, &carried));
    for content in items(&change_record::identities(&content, &carried)) {
        if !identities.contains(&content) {
            identities.push(content);
        }
    }
    let mut facts = json!({
        "current": {"identities": identities},
    });

    if crate::ticket::plan_first(root, session) {
        let id = binding.as_ref().and_then(|b| b["plan"].as_str());
        let plan = id.map(|id| crate::plan::read(root, id));
        let (approval, proceeded) = match plan {
            Some(Ok(Some(plan))) => (
                crate::ticket::approval(root, session, &plan),
                crate::ticket::proceeded(root, session, &plan),
            ),
            Some(Err(_)) => {
                unread.push("plan");
                (None, None)
            }
            _ => (None, None),
        };
        facts["plan"] = json!({"id": id.unwrap_or("plan"), "delivery": "plan",
            "approval": approval, "proceeded": proceeded});
    }

    let (files, complete) = changed_files(tree, session, repositories.as_ref())?;
    if !complete {
        unread.push("changed-files");
    }
    let scope = routing::scope(settings, &files).ok();
    if let Some(scope) = &scope
        && checks::enabled(settings)
    {
        facts["checks"] = checks::plan(settings, scope, checks::DEFAULT_STAGE, false)?;
        if !complete {
            // Any declared check may cover a file that is not listed.
            let every = checks::plan(settings, scope, checks::DEFAULT_STAGE, true)?;
            facts["checks"] = change_record::possible(&facts["checks"], &every);
        }
        facts["checkRuns"] = crate::checks::history(root, session).unwrap_or_else(|_| {
            unread.push("check-runs");
            json!({"unread": true})
        });
    }
    let observed = observed(tree, session, &repository, repositories.as_ref());
    if observed.tests["status"] == session::acceptance::UNREAD {
        unread.push("test-runs");
    }

    if let Some(task) = binding.as_ref().and_then(|b| b["task"].as_str()) {
        let state = crate::session::state_file(root, session, task, false)
            .and_then(|file| read_record(&file, crate::session::STATE_BYTES));
        match state {
            Ok(state) if !state.is_null() => {
                match session::task_acceptance(&state, &repository, &observed) {
                    Ok(coverage) => facts["acceptance"] = coverage,
                    Err(_) => unread.push("acceptance"),
                }
                let record = &state["taskRecord"];
                facts["claims"] = json!({"complete": record["status"] == "completed" && record["goalComplete"] == true});
            }
            Ok(_) => {}
            Err(_) => unread.push("task"),
        }
    }

    let intent = known.intent.as_deref().unwrap_or("implement");
    let mut reviewed: Vec<Value> = scope
        .as_ref()
        .map(|scope| standards::reviewed(settings, intent, scope, &[]))
        .unwrap_or_default();
    for standard in known.reviewed {
        if !reviewed.iter().any(|kept| kept["id"] == standard["id"]) {
            reviewed.push(standard);
        }
    }
    if !complete {
        // Any of the project's review standards may cover a file that is not listed.
        for mut standard in standards::reviews(settings, intent) {
            if !reviewed.iter().any(|kept| kept["id"] == standard["id"]) {
                standard["possible"] = json!(true);
                reviewed.push(standard);
            }
        }
    }
    let saved = reviews_file(root, session, false)
        .and_then(|file| read_record(&file, REVIEWS_BYTES))
        .unwrap_or_else(|_| {
            unread.push("reviews");
            Value::Null
        });
    let reviewed_in = if reviewed.is_empty() {
        Vec::new()
    } else {
        let covering = |files: &[Value]| -> Vec<Value> {
            routing::scope(settings, files)
                .map(|scope| standards::reviewed(settings, intent, &scope, &[]))
                .unwrap_or_default()
                .iter()
                .map(|standard| standard["id"].clone())
                .collect()
        };
        reviews::repositories(
            tree,
            session,
            repositories.as_ref(),
            &items(&saved["results"]),
            &covering,
        )?
    };
    facts["reviews"] = json!({"standards": reviewed, "repositories": reviewed_in,
        "results": saved["results"], "open": saved["open"]});
    facts["unread"] = json!(unread);
    let mut record = change_record::record(&facts);
    record["source"] = source;
    Ok(record)
}

/// Unmet steps a stop or a completion lists; more are counted.
const LISTED: usize = 8;

/// What a stop or a completion says of `record`: its unmet steps, at most [`LISTED`], and
/// whether a completion report overstated them. `None` when the record is quiet. With
/// `approval_said`, a waiting plan approval the caller already named is left out.
pub(crate) fn unmet(record: &Value, approval_said: bool) -> Option<Value> {
    let steps: Vec<Value> = record["steps"]
        .as_array()?
        .iter()
        .filter(|step| {
            record["unmet"]
                .as_array()
                .is_some_and(|ids| ids.contains(&step["id"]))
        })
        .filter(|step| !(approval_said && step["kind"] == "approval"))
        .map(|step| {
            let mut said = json!({"id": step["id"], "kind": step["kind"], "state": step["state"],
                "basis": step["basis"], "requiredBy": step["requiredBy"], "stage": step["stage"]});
            if let Some(left) = step["observed"].get("leftOut") {
                said["leftOut"] = left.clone();
            }
            said
        })
        .collect();
    let unread = record["unread"].as_array().filter(|u| !u.is_empty());
    if steps.is_empty() && unread.is_none() {
        return None;
    }
    let more = steps.len().saturating_sub(LISTED);
    let mut said =
        json!({"steps": steps[..steps.len() - more], "overstated": record["overstated"]});
    if more > 0 {
        said["more"] = json!(more);
    }
    if let Some(unread) = unread {
        said["unread"] = json!(unread);
    }
    Some(said)
}

/// Whether the last stop found the session's change record at odds with what was reported, told
/// then or before. An unreadable record says nothing.
pub(crate) fn held_at_stop(root: &Path, session: &str) -> bool {
    state::file(root, STOP_REVIEW, false, Some(session))
        .ok()
        .and_then(|file| read_record(&file, STOP_REVIEW_BYTES).ok())
        .is_some_and(|record| !record["changeRecord"].is_null())
}

/// Whether the task bound to `session` was reported complete: its change record can then hold
/// a turn's end without any file changing, when a later observation contradicts the report.
/// Reads the binding and the task's state; anything unread is no claim.
pub(crate) fn claimed(root: &Path, session: &str) -> bool {
    let Some(task) = crate::session::active_binding(root, session)
        .ok()
        .flatten()
        .and_then(|binding| binding["task"].as_str().map(str::to_owned))
    else {
        return false;
    };
    crate::session::state_file(root, session, &task, false)
        .and_then(|file| read_record(&file, crate::session::STATE_BYTES))
        .is_ok_and(|state| {
            state["taskRecord"]["status"] == "completed"
                && state["taskRecord"]["goalComplete"] == true
        })
}

/// Count a change `record` a stop or a completion said in the session's delivery record, for
/// the session summary and the value ledger: every unmet step, listed or not. A busy or
/// unreadable record leaves it uncounted rather than changing what was said.
pub(crate) fn count_said(root: &Path, session: &str, record: &Value, completion: bool) {
    let unmet = record["unmet"].as_array().map_or(&[][..], Vec::as_slice);
    let steps = record["steps"].as_array().map_or(&[][..], Vec::as_slice);
    let of = |state: &str| {
        steps
            .iter()
            .filter(|step| step["state"] == state && unmet.contains(&step["id"]))
            .count() as u64
    };
    let (contradicted, stale) = if completion {
        (0, 0)
    } else {
        (of("contradicted"), of("stale"))
    };
    let overstated = completion && record["overstated"] == true;
    let _ = crate::hook::delivered::update(root, session, |record| {
        Some(craft_engine::session::delivered::change_record(
            record,
            overstated,
            contradicted,
            stale,
        ))
    });
}

/// Whether a turn's end holds on `record`: what the agent reported is at odds with what the
/// host observed, a completion reported while required steps are unmet or a reported result
/// the host observed otherwise. Work still under way leaves steps unmet without saying so:
/// the next-step notice names a declared check that has not run on the change, the approval
/// hold a plan that waits, and a completion every unmet step.
fn holds(record: &Value) -> bool {
    record["overstated"] == true
        || record["steps"]
            .as_array()
            .is_some_and(|steps| steps.iter().any(|step| step["state"] == "contradicted"))
}

/// What a turn's stop says of the session's change record: its unmet steps when it
/// [`holds`], unless the session was told this same record (`told`, the digest it last
/// heard). Returns what to say and the digest to keep; a record that does not hold keeps no
/// digest, so one that holds later is told again. A record that cannot be built says nothing.
pub(crate) fn at_stop(
    tree: &Reading,
    settings: &Value,
    session: &str,
    known: Known,
    told: &Value,
    approval_said: bool,
) -> (Option<Value>, Value) {
    let Ok(record) = build_from(tree, settings, session, known) else {
        return (None, told.clone());
    };
    if !holds(&record) {
        return (None, Value::Null);
    }
    if &record["digest"] == told {
        return (None, told.clone());
    }
    let said = unmet(&record, approval_said);
    if said.is_some() {
        count_said(tree.root(), session, &record, false);
    }
    (said, record["digest"].clone())
}

#[cfg(test)]
mod tests;
