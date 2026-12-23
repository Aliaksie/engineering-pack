//! The independent review a pull request is offered before it opens. The offer is due while
//! no review of the branch's commits is known and the user did not choose to go without one;
//! it is made once per branch. Commits made on the branch after a review are not offered
//! another: the user is told which commit the review covers. A review of another branch, or
//! one Git cannot place, covers only the very commit it names.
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
/// The commits the agent reported an independent review of, newest last: `{commit, branch?}`.
pub(super) const REVIEWED: &str = "reviewed";
const KEPT: usize = 4;
const GIT_BYTES: usize = 4096;
/// Longest branch name an offer keeps, so the session's small record holds it.
const BRANCH_CHARS: usize = 200;

/// The commit a pull request opens with.
pub(crate) struct Pull {
    directory: std::path::PathBuf,
    branch: String,
    head: String,
    base: Option<String>,
    /// The same command commits first, so the request opens with a later commit than `head`.
    moves: bool,
}

fn git(directory: &Path, args: &[&str]) -> Option<String> {
    let output = process::git(directory, args, GIT_BYTES).ok()??;
    Some(String::from_utf8(output).ok()?.trim().to_owned())
}

/// The pull request `opened` from the checkout at `directory`; `None` when Git cannot name
/// its commit, so nothing is known to offer a review of.
pub(crate) fn pull(directory: &Path, opened: &pull::Opened, moves: bool) -> Option<Pull> {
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
        moves,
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

impl Pull {
    /// Whether `commit` belongs to this branch's own work: in its history and, where the
    /// base is known, not part of the base already.
    fn holds(&self, commit: &str) -> bool {
        let base = self.base.as_deref().unwrap_or("HEAD");
        let base = format!("refs/remotes/origin/{base}");
        ancestor(&self.directory, commit, &self.head) && !ancestor(&self.directory, commit, &base)
    }
}

pub(crate) fn standing(root: &Path, session: &str, pull: &Pull) -> Standing {
    let record = record_file(root, session, false)
        .and_then(|file| read_record(&file, RECORD_BYTES))
        .unwrap_or(Value::Null);
    if attended(root, session).unattended {
        return Standing::Settled;
    }
    let reported: Vec<&Value> = record[REVIEWED].as_array().into_iter().flatten().collect();
    let exact = reported
        .iter()
        .any(|kept| kept["commit"] == pull.head.as_str())
        || crate::change_record::reviewed_commits(root, session).contains(&pull.head);
    if exact {
        return if pull.moves {
            Standing::Older(short(&pull.head).to_owned())
        } else {
            Standing::Settled
        };
    }
    // Fixes on the reviewed branch are not offered another review; a branch cut from it, or
    // one of the same name begun anew, is another request.
    let older = reported.iter().rev().find_map(|kept| {
        let commit = kept["commit"].as_str()?;
        (kept["branch"] == pull.branch.as_str() && pull.holds(commit)).then_some(commit)
    });
    if let Some(older) = older {
        return Standing::Older(short(older).to_owned());
    }
    let offer = &record[OFFER];
    // An answer to the offer at a turn's end names no branch; it is about this one.
    let same = offer["branch"].is_null()
        || offer["branch"] == pull.branch.as_str()
            && offer["head"]
                .as_str()
                .is_some_and(|head| head == pull.head || pull.holds(head));
    match offer["choice"].as_str().filter(|_| same) {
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
    let offer = &record[OFFER];
    let same = offer["branch"] == pull.branch.as_str()
        && offer["head"]
            .as_str()
            .is_some_and(|head| head == pull.head || pull.holds(head));
    if same && offer["head"] == pull.head.as_str() {
        return Ok(());
    }
    if same || offer["at"].is_i64() && offer["branch"].is_null() {
        record[OFFER]["branch"] = json!(pull.branch);
        record[OFFER]["head"] = json!(pull.head);
    } else {
        record[OFFER] = json!({"branch": pull.branch, "head": pull.head,
            "at": crate::telemetry::now_ms()});
    }
    Ok(state::write(&file, &record, RECORD_BYTES, false)?)
}

/// A choice made before any pull request belongs to the first one that opens.
fn bind(root: &Path, session: &str, pull: &Pull) -> Result<(), Failure> {
    let Ok(file) = record_file(root, session, false) else {
        return Ok(());
    };
    let _lock = locked(&file);
    let mut record = read_record(&file, RECORD_BYTES)?;
    if record[OFFER]["choice"].is_null() || !record[OFFER]["branch"].is_null() {
        return Ok(());
    }
    record[OFFER]["branch"] = json!(pull.branch);
    record[OFFER]["head"] = json!(pull.head);
    Ok(state::write(&file, &record, RECORD_BYTES, false)?)
}

/// What the agent tells the user when the request opens with commits after the reviewed one.
pub(crate) fn uncovered(root: &Path, session: &str, pull: &Pull) -> Option<String> {
    match standing(root, session, pull) {
        Standing::Older(commit) => Some(format!(
            "Craft: the review of {} covers {commit}, not the commits after it; tell the user so.",
            pull.branch
        )),
        _ => None,
    }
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
    let chosen = match standing(root, session, pull) {
        Standing::Settled => {
            bind(root, session, pull)?;
            return Ok(None);
        }
        Standing::Older(_) => return Ok(None),
        Standing::Due { chosen } => chosen,
    };
    offered(root, session, host, pull)?;
    let (branch, commit) = (&pull.branch, short(&pull.head));
    let review = format!(
        "{}; fix what it finds, then record the reviewed commit with `{} --commit {commit}`",
        ticket::review_by(&crate::hook::reviewer(Some(host))),
        record_command(session, "done")
    );
    let tool = crate::hook::question_tool(host)
        .map_or(" in your reply".to_owned(), |tool| format!(" with {tool}"));
    if chosen {
        return Ok(Some(format!(
            "Craft holds this pull request: the user chose a review of {branch} first and none is recorded. To review it with {}, {review}. If the user now wants it opened without one, ask again{tool} with a question ending with \"{}\", options \"{}\" and \"{}\"{}.",
            ticket::REVIEW_SKILL,
            pull::mark(branch),
            pull::REVIEW,
            pull::OPEN,
            if crate::hook::host_path(host, "approval").is_some() {
                String::new()
            } else {
                format!(", then run `{}`", record_command(session, "skip"))
            }
        )));
    }
    Ok(Some(format!(
        "Craft holds this pull request: no independent review of {branch} at {commit} is recorded. Ask the user{tool}, also when they asked for the pull request: question \"Review {branch} before the pull request? {}\", options \"{} (Recommended)\" and \"{}\", in the user's language with the question's last mark and the option numbers kept. For a review with {}, {review}. If they choose to open it now, open it again; if it is still held, run `{}` first. A subagent that cannot ask reports this to the session that started it.",
        pull::mark(branch),
        pull::REVIEW,
        pull::OPEN,
        ticket::REVIEW_SKILL,
        record_command(session, "skip")
    )))
}

/// What a safety rule's question about a command that opens the pull request says of its review.
pub(crate) struct Confirmation {
    /// For the user, where the host asks them about the command.
    pub ask: String,
    /// For the agent, where the host cannot ask and the user runs the command themselves.
    pub refusal: String,
    /// For the agent beside the question: what to do if the user declines.
    pub note: Option<String>,
}

/// What Craft's own confirmation of a command that opens the pull request adds. Where the host
/// asks, one question both offers the review and confirms the command. `None` when a review
/// covers the commit, the user chose, or no one can answer.
pub(crate) fn confirmation(
    root: &Path,
    session: &str,
    host: &str,
    pull: &Pull,
) -> Result<Option<Confirmation>, Failure> {
    let (branch, commit) = (&pull.branch, short(&pull.head));
    Ok(match standing(root, session, pull) {
        Standing::Settled => {
            bind(root, session, pull)?;
            None
        }
        Standing::Older(commit) => {
            let text = format!("The review covers {commit}, not the commits after it.");
            Some(Confirmation {
                ask: text.clone(),
                refusal: text,
                note: None,
            })
        }
        Standing::Due { .. } => {
            offered(root, session, host, pull)?;
            let unreviewed = format!(
                "It opens a pull request, and no independent review of {branch} at {commit} is recorded"
            );
            let review = format!(
                "review {branch} with {}: {}; then record it with `{} --commit {commit}`.",
                ticket::REVIEW_SKILL,
                ticket::review_by(&crate::hook::reviewer(Some(host))),
                record_command(session, "done"),
            );
            Some(Confirmation {
                ask: format!(
                    "{unreviewed}: allow it to open without one, or decline to have it reviewed first."
                ),
                refusal: format!(
                    "{unreviewed}: offer the user one before they run the command. If they want it, {review}"
                ),
                note: Some(format!(
                    "If the user declines the pull request to have it reviewed, {review}"
                )),
            })
        }
    })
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

/// The branch whose work `commit` is: the one offered when it holds the commit, else the only
/// local branch at it. `None` when more than one is, or none.
fn branch_of(root: &Path, commit: &str, offered: Option<&str>) -> Option<String> {
    if let Some(branch) = offered
        && ancestor(root, commit, &format!("refs/heads/{branch}"))
    {
        return Some(branch.to_owned());
    }
    let format = "--format=%(refname:short)";
    let at = git(
        root,
        &["for-each-ref", "refs/heads", "--points-at", commit, format],
    )?;
    let mut names = at.lines().filter(|name| name.len() <= BRANCH_CHARS);
    names
        .next()
        .filter(|_| names.next().is_none())
        .map(str::to_owned)
}

/// Whether a remote of the checkout at `directory` is a repository named `name`.
pub(crate) fn has_remote(directory: &Path, name: &str) -> bool {
    let urls = git(directory, &["config", "--get-regexp", r"^remote\..*\.url$"]);
    urls.is_none_or(|urls| {
        urls.lines().any(|line| {
            let url = line.trim_end_matches('/').trim_end_matches(".git");
            url.rsplit(['/', ':']).next() == Some(name)
        })
    })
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
            let branch = branch_of(root, &full, record[OFFER]["branch"].as_str());
            let mut kept = record[REVIEWED].as_array().cloned().unwrap_or_default();
            kept.retain(|earlier| earlier["commit"] != full.as_str());
            kept.push(json!({"commit": full, "branch": branch}));
            let excess = kept.len().saturating_sub(KEPT);
            kept.drain(..excess);
            record[REVIEWED] = json!(kept);
            json!({"review": "done", "commit": full, "source": "agent", "recorded": true,
                "next": "Open the pull request. If commits follow the reviewed one, tell the user the review does not cover them."})
        }
        "skip" => {
            let offer = &record[OFFER];
            if !offer.is_object() {
                return Err(
                    "no review was offered in this session yet; open the pull request first".into(),
                );
            }
            let branch = offer["branch"].as_str().unwrap_or("the change").to_owned();
            // Words said after the user picked the review are no choice against it.
            let said = record[SAID].as_i64() >= offer["at"].as_i64() && offer["choice"] != "review";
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
    record[OFFER].is_object() || record[REVIEWED].is_array()
}
