//! The independent review a pull request is offered before it opens. The offer is due while
//! no review of the branch's commits is known and the user did not choose to go without one;
//! it is made once per branch. Commits made after a review are not offered another: the user
//! is told which commit the review covers.
use super::{ANSWERS_SEEN, RECORD_BYTES, SAID, attended, locked, record_file};
use crate::failure::Failure;
use crate::session::read_record;
use craft_engine::ticket::{self, pull};
use craft_platform::{process, state};
use serde_json::{Value, json};
use std::path::Path;

/// The offer made for the branch a pull request opens from: `{branch, head, at, choice?,
/// source?}`.
pub(super) const OFFER: &str = "reviewOffer";
/// The commits the agent reported an independent review of, newest last.
const REVIEWED: &str = "reviewed";
const KEPT: usize = 8;
const GIT_BYTES: usize = 4096;
/// Longest branch name an offer keeps, so the session's small record holds it.
const BRANCH_CHARS: usize = 200;

/// The commit a pull request opens with.
pub(crate) struct Pull {
    directory: std::path::PathBuf,
    branch: String,
    head: String,
    base: Option<String>,
}

fn git(directory: &Path, args: &[&str]) -> Option<String> {
    let output = process::git(directory, args, GIT_BYTES).ok()??;
    Some(String::from_utf8(output).ok()?.trim().to_owned())
}

/// The pull request `opened` from the checkout at `directory`; `None` when Git cannot name
/// its commit, so nothing is known to offer a review of.
pub(crate) fn pull(directory: &Path, opened: &pull::Opened) -> Option<Pull> {
    let current = git(directory, &["rev-parse", "HEAD", "--abbrev-ref", "HEAD"])?;
    let (at, name) = current.split_once('\n')?;
    let other = opened.head.as_deref().filter(|head| *head != name);
    let named = other.and_then(|head| {
        [
            format!("refs/heads/{head}"),
            format!("refs/remotes/origin/{head}"),
        ]
        .iter()
        .find_map(|name| {
            let commit = format!("{name}^{{commit}}");
            git(directory, &["rev-parse", "--verify", "--quiet", &commit])
        })
    });
    // A detached checkout has no branch: its commit names the offer.
    let branch = other.unwrap_or(if name == "HEAD" { short(at) } else { name });
    (branch.len() <= BRANCH_CHARS).then(|| Pull {
        directory: directory.to_path_buf(),
        branch: branch.to_owned(),
        head: named.unwrap_or_else(|| at.to_owned()),
        base: opened.base.clone(),
    })
}

/// Whether a pull request may open without asking.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Standing {
    /// Reviewed as it is, the user chose to go without, or no one can answer.
    Settled,
    /// The review covers this earlier commit of the branch.
    Older(String),
    /// Not reviewed; the user chose the review, or was not asked yet.
    Due { chosen: bool },
}

fn short(commit: &str) -> &str {
    commit.get(..7).unwrap_or(commit)
}

fn ancestor(directory: &Path, commit: &str, of: &str) -> bool {
    git(directory, &["merge-base", "--is-ancestor", commit, of]).is_some()
}

/// The commits the session has a review of, newest first: ones a checked review names and
/// ones the agent reported.
fn reviewed(root: &Path, session: &str, record: &Value) -> Vec<String> {
    let reported = record[REVIEWED].as_array().into_iter().flatten().rev();
    reported
        .filter_map(|commit| commit.as_str().map(str::to_owned))
        .chain(crate::change_record::reviewed_commits(root, session))
        .filter(|commit| craft_engine::review::artifact::object_id(commit))
        .take(KEPT)
        .collect()
}

pub(crate) fn standing(root: &Path, session: &str, pull: &Pull) -> Standing {
    let record = record_file(root, session, false)
        .and_then(|file| read_record(&file, RECORD_BYTES))
        .unwrap_or(Value::Null);
    if attended(root, session).unattended {
        return Standing::Settled;
    }
    let known = reviewed(root, session, &record);
    if known.contains(&pull.head) {
        return Standing::Settled;
    }
    // A review of an earlier pull request is part of the base by now and covers none of this.
    let base = pull.base.as_deref().unwrap_or("HEAD");
    let base = format!("refs/remotes/origin/{base}");
    if let Some(older) = known.iter().find(|commit| {
        ancestor(&pull.directory, commit, &pull.head) && !ancestor(&pull.directory, commit, &base)
    }) {
        return Standing::Older(short(older).to_owned());
    }
    let offer = &record[OFFER];
    let choice = offer["choice"]
        .as_str()
        .filter(|_| offer["branch"] == pull.branch.as_str());
    match choice {
        Some("open") => Standing::Settled,
        choice => Standing::Due {
            chosen: choice == Some("review"),
        },
    }
}

/// Keep that the review of `pull` is offered now, once per branch, so an answer is known to
/// be about it. A hook made the offer: where it also reads the host's question tool, only
/// the user's answer goes without the review.
fn offered(root: &Path, session: &str, host: &str, pull: &Pull) -> Result<(), Failure> {
    let file = record_file(root, session, true)?;
    let _lock = locked(&file);
    let mut record = read_record(&file, RECORD_BYTES)?;
    if record.is_null() {
        record = json!({"formatVersion": 1});
    }
    if crate::hook::host_path(host, "approval").is_some() {
        record[ANSWERS_SEEN] = json!(true);
    }
    if record[OFFER]["branch"] == pull.branch.as_str() {
        record[OFFER]["head"] = json!(pull.head);
    } else {
        record[OFFER] = json!({"branch": pull.branch, "head": pull.head,
            "at": crate::telemetry::now_ms()});
    }
    Ok(state::write(&file, &record, RECORD_BYTES, false)?)
}

fn record_command(session: &str, choice: &str) -> String {
    format!(
        "{} ticket --review {choice} --session {session}",
        crate::craft()
    )
}

/// Why the pull request waits, with the question that lets it go on; `None` when it does not.
pub(crate) fn hold(
    root: &Path,
    session: &str,
    host: &str,
    pull: &Pull,
) -> Result<Option<String>, Failure> {
    let Standing::Due { chosen } = standing(root, session, pull) else {
        return Ok(None);
    };
    offered(root, session, host, pull)?;
    let (branch, commit) = (&pull.branch, short(&pull.head));
    let review = format!(
        "{}; fix what it finds, then record the reviewed commit with `{} --commit {commit}`",
        ticket::review_by(&crate::hook::reviewer(Some(host))),
        record_command(session, "done")
    );
    if chosen {
        return Ok(Some(format!(
            "Craft holds this pull request: the user chose a review of {branch} first and none is recorded. To review it with {}, {review}. If the user now wants it opened without one, run `{}`.",
            ticket::REVIEW_SKILL,
            record_command(session, "skip")
        )));
    }
    let tool = crate::hook::question_tool(host)
        .map_or(" in your reply".to_owned(), |tool| format!(" with {tool}"));
    Ok(Some(format!(
        "Craft holds this pull request: no independent review of {branch} at {commit} is recorded. Ask the user{tool}, also when they asked for the pull request: question \"Review {branch} before the pull request? {}\", options \"{} (Recommended)\" and \"{}\", in the user's language with the question's last mark and the option numbers kept. For a review with {}, {review}. If they choose to open it now, open it again; if it is still held, run `{}` first. A subagent that cannot ask reports this to the session that started it.",
        pull::mark(branch),
        pull::REVIEW,
        pull::OPEN,
        ticket::REVIEW_SKILL,
        record_command(session, "skip")
    )))
}

/// What the host's own confirmation of the pull request adds for the user and for the agent:
/// one question both offers the review and confirms the opening. `None` when a review covers
/// the commit or no one can answer.
pub(crate) fn confirmation(
    root: &Path,
    session: &str,
    host: &str,
    pull: &Pull,
) -> Option<(String, Option<String>)> {
    match standing(root, session, pull) {
        Standing::Settled => None,
        Standing::Older(commit) => Some((
            format!("The review covers {commit}, not the commits after it."),
            None,
        )),
        Standing::Due { .. } => Some((
            format!(
                "No independent review of {} at {} is recorded: allow it to open without one, or decline to have it reviewed first.",
                pull.branch,
                short(&pull.head)
            ),
            Some(format!(
                "If the user declines, offer a review of {} with {}: {}; then record it with `{} --commit {}`.",
                pull.branch,
                ticket::REVIEW_SKILL,
                ticket::review_by(&crate::hook::reviewer(Some(host))),
                record_command(session, "done"),
                short(&pull.head)
            )),
        )),
    }
}

/// The user answered a question of the host: the choice in the review question about the
/// branch last offered is kept.
pub(crate) fn answered(root: &Path, session: &str, answers: &Value) -> Result<(), Failure> {
    let Ok(file) = record_file(root, session, false) else {
        return Ok(());
    };
    let _lock = locked(&file);
    let mut record = read_record(&file, RECORD_BYTES)?;
    let Some(choice) = record[OFFER]["branch"]
        .as_str()
        .and_then(|branch| pull::observed_choice(answers, branch))
    else {
        return Ok(());
    };
    record[OFFER]["choice"] = json!(match choice {
        pull::Choice::Review => "review",
        pull::Choice::Open => "open",
    });
    record[OFFER]["source"] = json!(ticket::HOST_OBSERVED);
    Ok(state::write(&file, &record, RECORD_BYTES, false)?)
}

/// `craft ticket --review done|skip`: the agent reports the commit an independent review
/// covered, or that the user goes without one. Where Craft sees the user's answers, only
/// their words since the offer skip it.
pub(super) fn record(
    root: &Path,
    session: Option<&str>,
    choice: &str,
    commit: Option<&str>,
) -> Result<Value, Failure> {
    let session = session.ok_or("--review requires --session")?;
    let file = record_file(root, session, true)?;
    let _lock = locked(&file);
    let mut record = read_record(&file, RECORD_BYTES)?;
    if record.is_null() {
        record = json!({"formatVersion": 1});
    }
    let answer = match choice {
        "done" => {
            let named = commit
                .or_else(|| record[OFFER]["head"].as_str())
                .ok_or("--review done requires --commit with the commit the review covered")?;
            let full = named
                .chars()
                .all(|c| c.is_ascii_hexdigit())
                .then(|| format!("{named}^{{commit}}"))
                .and_then(|named| git(root, &["rev-parse", "--verify", "--quiet", &named]))
                .ok_or_else(|| format!("no commit {named} in this repository"))?;
            let mut kept = record[REVIEWED].as_array().cloned().unwrap_or_default();
            kept.retain(|commit| *commit != full.as_str());
            kept.push(json!(full));
            let excess = kept.len().saturating_sub(KEPT);
            kept.drain(..excess);
            record[REVIEWED] = json!(kept);
            json!({"review": "done", "commit": full, "source": "agent", "recorded": true,
                "next": "Open the pull request. If commits follow the reviewed one, tell the user the review does not cover them."})
        }
        "skip" => {
            let offer = &record[OFFER];
            let Some(branch) = offer["branch"].as_str().map(str::to_owned) else {
                return Err(
                    "no pull request was offered a review in this session; open it first".into(),
                );
            };
            let said = record[SAID].as_i64() >= offer["at"].as_i64();
            if record[ANSWERS_SEEN] == true
                && offer["choice"] != "open"
                && !said
                && !attended(root, session).unattended
            {
                return Err(format!(
                    "the user has not chosen to open {branch} without a review; ask them with the host's question tool, the question ending with \"{}\", options \"{}\" and \"{}\" (in the user's language, mark and numbers kept)",
                    pull::mark(&branch),
                    pull::REVIEW,
                    pull::OPEN
                )
                .into());
            }
            if offer["choice"] != "open" {
                record[OFFER]["choice"] = json!("open");
                record[OFFER]["source"] = json!("agent");
            }
            json!({"review": "skip", "branch": branch, "source": record[OFFER]["source"],
                "recorded": true, "next": "Open the pull request."})
        }
        _ => return Err("--review takes done or skip".into()),
    };
    state::write(&file, &record, RECORD_BYTES, false)?;
    Ok(answer)
}

/// Whether the session's change was offered its review, or has one: a planned delivery's own
/// offer at the end of a turn is then not made on top.
pub(super) fn known(record: &Value) -> bool {
    record[OFFER]["branch"].is_string() || record[REVIEWED].is_array()
}
