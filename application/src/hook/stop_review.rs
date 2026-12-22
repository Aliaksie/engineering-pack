//! The stop summary: when a turn ends after changing files, what those changes introduced
//! (module dependencies the project does not declare, debt markers, anchor findings the
//! session was not told when the file was written) and the declared `review` items of their
//! scope, said once. The changes are read from the worktree, so a file written by a shell
//! command or a script counts like an edited one, and so does one the session committed
//! before the turn ended. A commit counts as the session's own only when a shell command the
//! session ran made it: another session working in the same checkout, or the user committing
//! by hand, is not this session's change. Where the host reports every tool call that writes,
//! an uncommitted file counts only when it was last written while one of the session's tool
//! calls ran: another session editing the same checkout meanwhile is not this session's
//! change either. The session remembers each changed file's content
//! and the commit it stopped on, so a stop reviews only files changed since the last one, and
//! what it was told, so the same finding never holds a stop twice. At a workspace root, a folder that is
//! no repository itself, each member repository is read the same way and its files are named
//! from the workspace root. While a ticket's plan waits for the user's approval, files the
//! session changed since the plan was chosen are named too: a shell command writes past the
//! hold on edit tools. When the session reported its task complete while steps the project
//! requires of the change are unmet, or reported a result the host observed otherwise, the
//! change record's unmet steps are named, once per state of them.
use crate::failure::Failure;
use crate::project::{Checkout, checkouts};
use crate::session::read_record;
use craft_engine::safety::secrets::Declared;
use craft_engine::session::delivered::{Checked, finding_key, rule_name};
use craft_engine::{debt, hash, routing, standards, test_honesty};
use craft_platform::{repository::snapshot::Reading, state};
use serde_json::{Map, Value, json};
use std::path::Path;

const RECORD_BYTES: usize = 128 * 1024;
/// How much `git status` and one file's diff may print; beyond, the stop stays quiet.
const STATUS_BYTES: usize = 256 * 1024;
const DIFF_BYTES: usize = 512 * 1024;
/// How large a changed file is read, and how many changed files one stop reviews: the most
/// recently written.
const FILE_BYTES: u64 = 512 * 1024;
const MAX_FILES: usize = 64;
/// How many `HEAD` movements back the last stop's commit is looked for, and how many of its
/// own commits a session remembers.
const REFLOG_ENTRIES: &str = "64";
const OWN_COMMITS: usize = 64;
/// How many tool-call spans a session keeps between two stops; beyond, the two earliest
/// become one that covers both.
const SPANS: usize = 256;
/// How far before a span and after it a file's modification time still falls within it: file
/// systems that keep coarse times round them down.
const BEFORE_MS: i64 = 2_000;
const AFTER_MS: i64 = 1_000;
/// How often a tool hook tries the record's lock before writing without it.
const LOCK_TRIES: u32 = 50;

fn record_file(root: &Path, session: &str, create: bool) -> Result<std::path::PathBuf, Failure> {
    Ok(state::file(
        root,
        "stop-review.json",
        create,
        Some(session),
    )?)
}

/// A Git query that gave no answer: it could not start or did not complete in time. The stop
/// writes nothing and leaves its changes to the next stop, instead of reading an empty answer
/// and recording the changes as reviewed.
struct Unread;

/// What one Git query answered.
enum Answer {
    Output(Vec<u8>),
    /// Git exited with an error or is not installed.
    Failed,
    /// The output outgrew its bound; asking again gives the same answer.
    Overflow,
}

impl Answer {
    fn output(self) -> Option<Vec<u8>> {
        match self {
            Answer::Output(bytes) => Some(bytes),
            Answer::Failed | Answer::Overflow => None,
        }
    }
}

fn git(directory: &Path, args: &[&str], max_bytes: usize) -> Result<Answer, Unread> {
    answer(craft_platform::process::git(directory, args, max_bytes))
}

fn answer(given: Result<Option<Vec<u8>>, String>) -> Result<Answer, Unread> {
    match given {
        Ok(Some(bytes)) => Ok(Answer::Output(bytes)),
        Ok(None) => Ok(Answer::Failed),
        Err(error) if craft_platform::process::overflowed(&error) => Ok(Answer::Overflow),
        Err(_) => Err(Unread),
    }
}

/// A file `git status` lists, named from the project root.
struct Listed {
    file: String,
    tracked: bool,
    deleted: bool,
}

/// A checkout's files that differ from `HEAD` (modified, added or untracked outside
/// ignores, and deleted test files); `None` without Git or when the listing overflows. A
/// checkout read from its top shares `tree`'s status; one below it lists only its own part.
fn dirty(tree: &Reading, checkout: &Checkout) -> Result<Option<Vec<Listed>>, Unread> {
    let output = if checkout.prefix.is_empty() {
        answer(tree.status(&checkout.directory))?
    } else {
        git(
            &checkout.directory,
            &[
                "status",
                "--porcelain=v1",
                "-z",
                "--untracked-files=all",
                "--no-renames",
                "--",
                ".",
            ],
            STATUS_BYTES,
        )?
    };
    let Some(output) = output.output().filter(|o| o.len() <= STATUS_BYTES) else {
        return Ok(None);
    };
    let mut entries = output.split(|byte| *byte == 0);
    let mut listed: Vec<(&str, &[u8])> = Vec::new();
    while let Some(entry) = entries.next() {
        let Some(code) = entry
            .get(..2)
            .and_then(|code| std::str::from_utf8(code).ok())
        else {
            continue;
        };
        listed.push((code, entry.get(3..).unwrap_or_default()));
        // The path a rename came from follows it, and is gone; a copy's is still there.
        if code.contains(['R', 'C'])
            && let Some(from) = entries.next()
            && code.contains('R')
        {
            listed.push(("D ", from));
        }
    }
    Ok(Some(
        listed
            .into_iter()
            .filter_map(|(code, path)| {
                let path = std::str::from_utf8(path)
                    .ok()?
                    .strip_prefix(&*checkout.prefix)?;
                // A deleted file adds nothing to review, unless it held tests.
                let deleted = code.contains('D');
                let file = format!("{}{path}", checkout.folder);
                (!path.is_empty()
                    && !routing::private_path(path)
                    && (!deleted || standards::change::test_file(&file)))
                .then(|| Listed {
                    file,
                    tracked: code != "??",
                    deleted,
                })
            })
            .collect(),
    ))
}

/// A regular file's bytes, `None` when absent, a link, too large or a file that commonly
/// holds secrets or matches a declared secret-file pattern: a finding quotes the line it is
/// about.
fn bytes(root: &Path, secrets: &Declared, file: &str) -> Option<Vec<u8>> {
    if secrets.secret_file(file) {
        return None;
    }
    match std::fs::symlink_metadata(root.join(file)) {
        Ok(meta) if meta.is_file() && meta.len() <= FILE_BYTES => {
            std::fs::read(root.join(file)).ok()
        }
        _ => None,
    }
}

/// The commit `HEAD` names, `None` without Git, before the first commit or when Git gave no
/// answer.
pub(crate) fn head(root: &Path) -> Option<String> {
    Reading::of(root).head(root).ok().flatten()
}

/// Files the session committed since `base`, the commit its last stop saw: only when every
/// movement of `HEAD` since then was a commit. After a pull, a checkout, a rebase or a reset
/// the difference holds other people's work, so nothing is taken from it. Of the commits, only
/// those in `own` (made by a command this session ran) count, and a file another commit in
/// the range also changed is left out: its markers could be someone else's.
fn committed(root: &Path, base: &str, current: &str, own: &[&str]) -> Result<Vec<String>, Unread> {
    let moves = git(
        root,
        &["reflog", "-n", REFLOG_ENTRIES, "--format=%H %gs", "HEAD"],
        STATUS_BYTES,
    )?;
    let Some(moves) = moves.output() else {
        return Ok(Vec::new());
    };
    let moves = String::from_utf8_lossy(&moves);
    let mut reached = false;
    for entry in moves.lines() {
        let (id, action) = entry.split_once(' ').unwrap_or((entry, ""));
        if id == base {
            reached = true;
            break;
        }
        // A merge concluded by hand is a commit too, and brings other people's work.
        let kinds = ["commit:", "commit (initial):", "commit (amend):"];
        if !kinds.iter().any(|kind| action.starts_with(kind)) {
            return Ok(Vec::new());
        }
    }
    if !reached {
        return Ok(Vec::new());
    }
    let range = format!("{base}..{current}");
    let listed = git(
        root,
        &[
            "-c",
            "core.quotePath=false",
            "log",
            "--format=%x01%H",
            "--name-only",
            "--no-renames",
            // Only the project's files, named from its root.
            "--relative",
            &range,
        ],
        STATUS_BYTES,
    )?;
    let Some(listed) = listed.output() else {
        return Ok(Vec::new());
    };
    let listed = String::from_utf8_lossy(&listed);
    let (mut ours, mut theirs): (Vec<&str>, Vec<&str>) = (Vec::new(), Vec::new());
    for commit in listed.split('\u{1}').filter(|c| !c.is_empty()) {
        let mut lines = commit.lines();
        let id = lines.next().unwrap_or_default().trim();
        let files = lines.filter(|path| {
            // A name Git still quotes holds a newline or a quote: no file to read.
            !path.is_empty() && !path.starts_with('"') && !routing::private_path(path)
        });
        if own.contains(&id) {
            ours.extend(files);
        } else {
            theirs.extend(files);
        }
    }
    let mut files: Vec<String> = ours
        .into_iter()
        .filter(|file| !theirs.contains(file))
        .map(str::to_owned)
        .collect();
    files.sort();
    files.dedup();
    Ok(files)
}

/// One changed file as a stop sees it.
struct Dirty {
    /// Which of the stop's checkouts holds it.
    checkout: usize,
    file: String,
    tracked: bool,
    bytes: Vec<u8>,
    digest: String,
    /// A tracked test file deleted from the worktree: no bytes, the digest [`DELETED`].
    deleted: bool,
}

/// The digest a record keeps for a deleted test file.
const DELETED: &str = "deleted";

impl Dirty {
    fn deleted(checkout: usize, file: String) -> Self {
        Dirty {
            checkout,
            file,
            tracked: true,
            bytes: Vec::new(),
            digest: DELETED.to_owned(),
            deleted: true,
        }
    }
}

/// Each dirty file's content now, with its hash and whether Git tracks it. `None` when no
/// checkout could be read; a member repository that cannot is left out.
fn observed(
    tree: &Reading,
    secrets: &Declared,
    checkouts: &[Checkout],
) -> Result<Option<Vec<Dirty>>, Unread> {
    let root = tree.root();
    let mut listed: Vec<(usize, Vec<Listed>)> = Vec::new();
    for (index, checkout) in checkouts.iter().enumerate() {
        if let Some(files) = dirty(tree, checkout)? {
            listed.push((index, files));
        }
    }
    if listed.is_empty() {
        return Ok(None);
    }
    // The files read are the most recently written: a session's own changes are the newest
    // in a worktree that already held many changed files, such as an overlay not yet
    // committed. The session start and each stop rank alike, so an older file that falls out
    // of the window is never taken for a new change. A deleted file is ranked by its folder.
    let mut files: Vec<(usize, String, bool, bool)> = listed
        .into_iter()
        .flat_map(|(index, files)| {
            files
                .into_iter()
                .map(move |found| (index, found.file, found.tracked, found.deleted))
        })
        .collect();
    files.sort_by_cached_key(|(_, file, _, deleted)| {
        let written = if *deleted {
            Path::new(file)
                .parent()
                .and_then(|folder| last_written(root, &folder.to_string_lossy()))
        } else {
            last_written(root, file)
        };
        (std::cmp::Reverse(written), file.clone())
    });
    files.truncate(MAX_FILES);
    files.sort_by(|a, b| a.1.cmp(&b.1));
    Ok(Some(
        files
            .into_iter()
            .filter_map(|(checkout, file, tracked, deleted)| {
                if deleted {
                    return Some(Dirty::deleted(checkout, file));
                }
                let bytes = bytes(root, secrets, &file)?;
                let digest = hash(&bytes);
                Some(Dirty {
                    checkout,
                    file,
                    tracked,
                    bytes,
                    digest,
                    deleted: false,
                })
            })
            .collect(),
    ))
}

/// The commit a record keeps for a checkout: `head` for the project's own, `heads` by
/// folder for a member repository.
fn seen<'a>(record: &'a Value, checkout: &Checkout) -> Option<&'a str> {
    match checkout.folder.strip_suffix('/') {
        Some(member) => record["heads"][member].as_str(),
        None => record["head"].as_str(),
    }
}

/// The record of a stop: each changed file's content, what the session was told, the commits
/// it made and the commit every checkout is on.
fn record(
    files: &[Dirty],
    delivered: &[String],
    own: &[&str],
    checkouts: &[Checkout],
    heads: &[Option<String>],
) -> Value {
    let mut record = json!({"formatVersion": 1, "files": hashes(files), "delivered": delivered});
    if !own.is_empty() {
        record["commits"] = json!(own);
    }
    let mut members = Map::new();
    for (checkout, head) in checkouts.iter().zip(heads) {
        let Some(head) = head else { continue };
        match checkout.folder.strip_suffix('/') {
            Some(member) => drop(members.insert(member.to_owned(), json!(head))),
            None => record["head"] = json!(head),
        }
    }
    if !members.is_empty() {
        record["heads"] = Value::Object(members);
    }
    record
}

fn hashes(files: &[Dirty]) -> Value {
    Value::Object(
        files
            .iter()
            .map(|dirty| (dirty.file.clone(), json!(dirty.digest)))
            .collect::<Map<_, _>>(),
    )
}

/// The commits every checkout was on when the session began, which each stop's `head` and
/// `heads` move past: kept from the first stop on, taken before that from the record the
/// session start (or the first commit command) wrote. None when that record named no commit.
fn began(record: &Value) -> Option<Value> {
    if let Some(began) = record.get("began") {
        return Some(began.clone());
    }
    let mut began = Map::new();
    for key in ["head", "heads"] {
        if let Some(value) = record.get(key) {
            began.insert(key.to_owned(), value.clone());
        }
    }
    (!began.is_empty()).then_some(Value::Object(began))
}

/// Remember what the worktree already holds when a session starts, so the first stop reviews
/// only what this session changes. A resumed session keeps its record.
pub fn baseline(root: &Path, session: &str, settings: &Value) -> Result<(), Failure> {
    if !relevant(root, session, settings) {
        return Ok(());
    }
    let file = record_file(root, session, true)?;
    if file.exists() {
        return Ok(());
    }
    let checkouts = checkouts(root);
    let secrets = Declared::of(settings);
    // Without an answer from Git no baseline is kept, as without Git.
    let tree = Reading::of(root);
    let Ok(Some(files)) = observed(&tree, &secrets, &checkouts) else {
        return Ok(());
    };
    let Ok(heads) = heads(&tree, &checkouts) else {
        return Ok(());
    };
    let record = record(&files, &[], &[], &checkouts, &heads);
    Ok(state::write(&file, &record, RECORD_BYTES, false)?)
}

/// Remember what the worktree holds when the user chooses to plan a ticket first: those files
/// were not changed while the plan waits for approval. A worktree that cannot be read keeps
/// no baseline.
pub fn approval_baseline(root: &Path, session: &str, settings: &Value) -> Result<(), Failure> {
    let secrets = Declared::of(settings);
    let held = observed(&Reading::of(root), &secrets, &checkouts(root))
        .ok()
        .flatten()
        .map(|files| hashes(&files));
    update(root, session, |record| match held {
        Some(held) => record["beforeApproval"] = held,
        None => drop(record.as_object_mut().map(|r| r.remove("beforeApproval"))),
    })
}

fn heads(tree: &Reading, checkouts: &[Checkout]) -> Result<Vec<Option<String>>, Unread> {
    checkouts
        .iter()
        .map(|c| tree.head(&c.directory).map_err(|_| Unread))
        .collect()
}

/// Whether stops follow the session's changes: to review them, to name a declared check that
/// covers them, or to offer the review of a planned change.
fn relevant(root: &Path, session: &str, settings: &Value) -> bool {
    standards::stop_relevant(settings)
        || craft_engine::session::next::tracks_changes(settings)
        // A change the user chose to plan first waits for approval of its plan and ends with a
        // review offer once files changed.
        || crate::ticket::plan_first(root, session)
}

/// The commits a record names as made by the session.
fn own_commits(record: &Value) -> Vec<&str> {
    record["commits"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect()
}

/// Before a shell command of the session runs `git commit`: the commit each checkout is on,
/// so the command's own commit can be told from one another session makes meanwhile.
pub fn commit_started(root: &Path, session: &str, settings: &Value) -> Result<(), Failure> {
    if !relevant(root, session, settings) {
        return Ok(());
    }
    let file = record_file(root, session, true)?;
    let mut record = read_record(&file, RECORD_BYTES)?;
    if !record.is_object() {
        record = json!({"formatVersion": 1});
    }
    // A `HEAD` Git gave no answer for stays `null`: the reflog's times still tell the
    // command's commits apart.
    let mut heads = Map::new();
    for checkout in checkouts(root) {
        let head = head(&checkout.directory);
        // Without a commit seen at session start (Git gave no answer then), the commit before
        // the session's first commit command is where its own commits start.
        if let Some(head) = &head
            && seen(&record, &checkout).is_none()
        {
            match checkout.folder.strip_suffix('/') {
                Some(member) => record["heads"][member] = json!(head),
                None => record["head"] = json!(head),
            }
        }
        heads.insert(checkout.folder, head.map_or(Value::Null, Value::from));
    }
    record["committing"] = Value::Object(heads);
    record["committingAt"] = json!(crate::telemetry::now_ms() / 1000);
    Ok(state::write(&file, &record, RECORD_BYTES, false)?)
}

/// After that command: each checkout's commits since `commit_started` join the session's own.
/// A failed commit adds none. Where Git gave no answer, the command's time window is kept and
/// the next stop reads it.
pub fn commit_made(root: &Path, session: &str, settings: &Value) -> Result<(), Failure> {
    if !relevant(root, session, settings) {
        return Ok(());
    }
    let file = record_file(root, session, false)?;
    let mut record = read_record(&file, RECORD_BYTES)?;
    let Some(fields) = record.as_object_mut() else {
        return Ok(());
    };
    let Some(before) = fields.remove("committing") else {
        return Ok(());
    };
    // A record an earlier version wrote has no start time: only `HEAD` tells a commit then.
    let since = fields.remove("committingAt").and_then(|at| at.as_i64());
    let until = crate::telemetry::now_ms() / 1000;
    let mut own: Vec<String> = own_commits(&record)
        .into_iter()
        .map(str::to_owned)
        .collect();
    let mut pending = pending_commits(&record);
    for checkout in checkouts(root) {
        let before = before[checkout.folder.as_str()].as_str();
        if since.is_none() && before.is_none() {
            continue;
        }
        let window = Window {
            folder: checkout.folder.clone(),
            since: since.unwrap_or(0),
            until,
            before: before.map(str::to_owned),
        };
        match window.commits(&checkout.directory) {
            Ok(made) => own.extend(made),
            Err(Unread) => pending.push(window),
        }
    }
    record["commits"] = json!(bounded(own));
    let excess = pending.len().saturating_sub(PENDING_WINDOWS);
    pending.drain(..excess);
    match record.as_object_mut() {
        Some(fields) if pending.is_empty() => drop(fields.remove("pendingCommits")),
        _ => {
            record["pendingCommits"] = json!(pending.iter().map(Window::value).collect::<Vec<_>>())
        }
    }
    Ok(state::write(&file, &record, RECORD_BYTES, false)?)
}

/// How many commit commands whose commits Git could not list a record keeps for its next stop.
const PENDING_WINDOWS: usize = 16;

/// The time a commit command ran in one checkout, in seconds, and the commit `HEAD` named
/// before it when Git said.
struct Window {
    folder: String,
    since: i64,
    until: i64,
    before: Option<String>,
}

impl Window {
    fn value(&self) -> Value {
        json!({"folder": self.folder, "since": self.since, "until": self.until, "before": self.before})
    }

    /// The commits the reflog of `directory` records within the window, newest first, ending
    /// at `before`.
    fn commits(&self, directory: &Path) -> Result<Vec<String>, Unread> {
        let moves = git(
            directory,
            &[
                "reflog",
                "-n",
                REFLOG_ENTRIES,
                "--date=unix",
                "--format=%H %gd %gs",
                "HEAD",
            ],
            STATUS_BYTES,
        )?;
        let Some(moves) = moves.output() else {
            return Ok(Vec::new());
        };
        let mut made = Vec::new();
        for entry in String::from_utf8_lossy(&moves).lines() {
            let mut parts = entry.splitn(3, ' ');
            let (Some(id), Some(at)) = (parts.next(), parts.next()) else {
                break;
            };
            let Some(at) = at
                .strip_prefix("HEAD@{")
                .and_then(|at| at.strip_suffix('}'))
                .and_then(|at| at.parse::<i64>().ok())
            else {
                break;
            };
            if self.before.as_deref() == Some(id) || at < self.since {
                break;
            }
            let action = parts.next().unwrap_or_default();
            if at <= self.until && action.starts_with("commit") {
                made.push(id.to_owned());
            }
        }
        Ok(made)
    }
}

fn pending_commits(record: &Value) -> Vec<Window> {
    record["pendingCommits"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|window| {
            Some(Window {
                folder: window["folder"].as_str()?.to_owned(),
                since: window["since"].as_i64()?,
                until: window["until"].as_i64()?,
                before: window["before"].as_str().map(str::to_owned),
            })
        })
        .collect()
}

/// The session's own commits without repeats, the latest [`OWN_COMMITS`].
fn bounded(mut own: Vec<String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    own.retain(|id| seen.insert(id.clone()));
    let excess = own.len().saturating_sub(OWN_COMMITS);
    own.drain(..excess);
    own
}

/// Change the session's record under its lock. Parallel tool calls of one session write it
/// at once; a lock still held after a short wait is not waited for.
fn update(root: &Path, session: &str, change: impl FnOnce(&mut Value)) -> Result<(), Failure> {
    let file = record_file(root, session, true)?;
    let mut lock = None;
    for _ in 0..LOCK_TRIES {
        lock = state::lock(&file)?;
        if lock.is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let mut record = read_record(&file, RECORD_BYTES)?;
    if !record.is_object() {
        record = json!({"formatVersion": 1});
    }
    change(&mut record);
    state::write(&file, &record, RECORD_BYTES, false)?;
    drop(lock);
    Ok(())
}

/// Before a tool call of the session runs: a span opens, to close when the call ends.
pub fn tool_started(root: &Path, session: &str, settings: &Value) -> Result<(), Failure> {
    if !relevant(root, session, settings) {
        return Ok(());
    }
    let now = crate::telemetry::now_ms();
    update(root, session, |record| {
        let mut spans = record["spans"].as_array().cloned().unwrap_or_default();
        spans.push(json!([now, null]));
        if spans.len() > SPANS {
            let (first, second) = (spans.remove(0), spans.remove(0));
            let end = match (first[1].as_i64(), second[1].as_i64()) {
                (Some(a), Some(b)) => json!(a.max(b)),
                _ => Value::Null,
            };
            spans.insert(0, json!([first[0], end]));
        }
        record["spans"] = json!(spans);
    })
}

/// After a tool call of the session: the latest open span closes. Parallel calls close each
/// other's spans, which covers the same time. A span that never closes (a host that reports
/// no failed call) lasts until the stop. Without an open span (its start was not recorded),
/// the call's end stands for it: a write that just finished falls within the slack.
pub fn tool_finished(root: &Path, session: &str, settings: &Value) -> Result<(), Failure> {
    if !relevant(root, session, settings) {
        return Ok(());
    }
    let now = crate::telemetry::now_ms();
    update(root, session, |record| {
        let open = record["spans"]
            .as_array_mut()
            .and_then(|spans| spans.iter_mut().rev().find(|span| span[1].is_null()));
        match open {
            Some(open) => open[1] = json!(now),
            None => {
                let mut spans = record["spans"].as_array().cloned().unwrap_or_default();
                if spans.len() < SPANS {
                    spans.push(json!([now, now]));
                }
                record["spans"] = json!(spans);
            }
        }
    })
}

/// When `file` was last written, in milliseconds; `None` when it cannot be read.
fn last_written(root: &Path, file: &str) -> Option<i64> {
    let meta = std::fs::symlink_metadata(root.join(file)).ok()?;
    let modified = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .and_then(|since| i64::try_from(since.as_millis()).ok())?;
    // A command can keep a file's old modification time (`cp -p`, an archive extracted); the
    // status change time it cannot set says when the content was written. Windows keeps no
    // such time, so there a file written that way is not counted.
    #[cfg(unix)]
    let modified = {
        use std::os::unix::fs::MetadataExt;
        modified.max(meta.ctime().saturating_mul(1000) + meta.ctime_nsec() / 1_000_000)
    };
    Some(modified)
}

/// Whether `file` was last written while a span of `spans` ran; an open span lasts to `now`.
fn written_within(root: &Path, file: &str, spans: &[Value], now: i64) -> bool {
    let Some(modified) = last_written(root, file) else {
        return true;
    };
    spans.iter().any(|span| {
        let (Some(start), end) = (span[0].as_i64(), span[1].as_i64().unwrap_or(now)) else {
            return false;
        };
        start - BEFORE_MS <= modified && modified <= end + AFTER_MS
    })
}

/// The lines `file`, named within its checkout at `root`, adds and removes against `base`:
/// every line of an untracked file; `None` when the diff is too large or there is no commit
/// to compare with.
fn lines(
    root: &Path,
    file: &str,
    tracked: bool,
    bytes: &[u8],
    base: &str,
) -> Result<Option<Vec<debt::Hunk>>, Unread> {
    let diff = tracked
        .then(|| {
            git(
                root,
                &[
                    "diff",
                    base,
                    "-U0",
                    "--no-color",
                    "--no-ext-diff",
                    "--no-textconv",
                    "--",
                    file,
                ],
                DIFF_BYTES,
            )
        })
        .transpose()?
        .map(Answer::output);
    Ok(match diff {
        Some(Some(diff)) => Some(debt::hunks(&String::from_utf8_lossy(&diff))),
        // Too large to compare, or no commit to compare with: unknown.
        Some(None) => None,
        None => Some(vec![debt::Hunk {
            at: 1,
            added: String::from_utf8_lossy(bytes)
                .lines()
                .enumerate()
                .map(|(index, line)| (index + 1, line.to_owned()))
                .collect(),
            removed: Vec::new(),
        }]),
    })
}

/// What `base` held of `file`, named within its checkout at `root`: `Ok(None)` when it held no
/// such file, `Err` when it is too large to compare.
fn earlier(
    root: &Path,
    file: &str,
    tracked: bool,
    base: &str,
) -> Result<Result<Option<Vec<u8>>, ()>, Unread> {
    if !tracked {
        return Ok(Ok(None));
    }
    Ok(
        match git(root, &["show", &format!("{base}:./{file}")], DIFF_BYTES)? {
            Answer::Output(bytes) => Ok(Some(bytes)),
            Answer::Failed => Ok(None),
            Answer::Overflow => Err(()),
        },
    )
}

/// Whether `base` lacks the top-level folder of `file`, named within its checkout at `root`.
fn new_folder(root: &Path, file: &str, base: &str) -> Result<bool, Unread> {
    let Some((top, _)) = file.split_once('/') else {
        return Ok(false);
    };
    Ok(matches!(
        git(root, &["cat-file", "-e", &format!("{base}:{top}")], 1024)?,
        Answer::Failed
    ))
}

/// Files the session was told findings for that the stop does not review because they no
/// longer differ from what it compares against (reverted, or rewritten outside any hook),
/// checked again on their current content so that findings gone from them count as fixed.
/// Nothing is said for them. A deleted file has no finding of any kind; otherwise only
/// anchor and dependency checks are repeated: debt markers are new against a base that a
/// clean file no longer shows.
fn settled(root: &Path, settings: &Value, told: &Value, reviewed: &[&str]) -> Vec<Checked> {
    let Some(open) = told["findings"]["open"].as_object() else {
        return Vec::new();
    };
    open.iter()
        .filter(|(scope, _)| *scope != "commit" && !reviewed.contains(&scope.as_str()))
        .filter_map(|(scope, keys)| {
            if !root.join(scope).exists() {
                let mut kinds: Vec<char> = keys
                    .as_array()?
                    .iter()
                    .filter_map(|key| key.as_str()?.chars().next())
                    .collect();
                kinds.sort_unstable();
                kinds.dedup();
                return Some(Checked {
                    scope: scope.clone(),
                    kinds: kinds.into_iter().collect(),
                    ..Checked::default()
                });
            }
            crate::hook::delivery::file_findings(root, settings, scope, &Value::Null).1
        })
        .collect()
}

/// The files of `changed` written while the session's ticket plan waits for the user's
/// approval, with why it waits and the step that lets work go on; `None` when nothing waits or
/// every changed file held the same content when the plan was chosen.
fn unapproved(
    root: &Path,
    session: &str,
    host: &str,
    record: &Value,
    changed: &[&Dirty],
) -> Option<Value> {
    let files: Vec<&str> = changed
        .iter()
        .filter(|dirty| record["beforeApproval"][dirty.file.as_str()] != json!(dirty.digest))
        .map(|dirty| dirty.file.as_str())
        .collect();
    if files.is_empty() {
        return None;
    }
    let crate::ticket::Due { why, next } = crate::ticket::awaiting(root, session, host)?;
    Some(json!({"files": files, "why": why, "next": next}))
}

/// What one stop found.
#[derive(Default)]
pub struct Stopped {
    pub summary: Option<Value>,
    pub checked: Vec<Checked>,
    /// Files named from the project root that changed since the last stop.
    pub changed: Vec<String>,
    /// Git gave no answer in time, so this stop reviewed nothing and left its changes to the
    /// next stop.
    pub deferred: bool,
}

/// The stop summary for this turn, or `None` when nothing changed since the last stop or the
/// session was told all of it. While the host continues a held stop (`stop_active`) nothing
/// is said or recorded: a stop is never held twice in a row, and what the continuation
/// changes is reviewed at the next stop. With it, each changed file as a scope the stop
/// checked, so a finding that is gone counts as fixed, and the files changed since the last
/// stop. With `attribute`, an uncommitted file counts only when the session's tool calls
/// were running as it was last written.
pub fn stop(
    tree: &Reading,
    session: &str,
    settings: &Value,
    intent: Option<&str>,
    stop_active: bool,
    attribute: bool,
    host: &str,
) -> Result<Stopped, Failure> {
    if stop_active || !relevant(tree.root(), session, settings) {
        return Ok(Stopped::default());
    }
    match review(tree, session, settings, intent, attribute, host) {
        Ok(stopped) => Ok(stopped),
        // Nothing was written: the next stop reviews the same changes.
        Err(Stop::Unread) => Ok(Stopped {
            deferred: true,
            ..Stopped::default()
        }),
        Err(Stop::Failed(failure)) => Err(failure),
    }
}

/// Why a stop's review ended without a result.
enum Stop {
    Unread,
    Failed(Failure),
}

impl From<Unread> for Stop {
    fn from(_: Unread) -> Self {
        Stop::Unread
    }
}

impl From<Failure> for Stop {
    fn from(failure: Failure) -> Self {
        Stop::Failed(failure)
    }
}

fn review(
    tree: &Reading,
    session: &str,
    settings: &Value,
    intent: Option<&str>,
    attribute: bool,
    host: &str,
) -> Result<Stopped, Stop> {
    let root = tree.root();
    let checkouts = checkouts(root);
    let secrets = Declared::of(settings);
    let Some(files) = observed(tree, &secrets, &checkouts)? else {
        return Ok(Stopped::default());
    };
    let file = record_file(root, session, true)?;
    let record = read_record(&file, RECORD_BYTES)?;
    let delivered: Vec<String> = record["delivered"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|key| key.as_str().map(str::to_owned))
        .collect();
    // Commit commands whose commits Git could not list then are read now; still unread, the
    // stop waits for the next one.
    let mut own: Vec<String> = own_commits(&record)
        .into_iter()
        .map(str::to_owned)
        .collect();
    for window in pending_commits(&record) {
        if let Some(checkout) = checkouts.iter().find(|c| c.folder == window.folder) {
            own.extend(window.commits(&checkout.directory)?);
        }
    }
    let own = bounded(own);
    let own: Vec<&str> = own.iter().map(String::as_str).collect();
    let heads = heads(tree, &checkouts)?;
    // Work the session committed since its last stop is clean now, and still its change.
    // Markers are new against the commit the last stop saw, whether or not they were
    // committed since; without one (an older record, no commit yet), against `HEAD`.
    let mut landed: Vec<Dirty> = Vec::new();
    // Every file the session committed since its last stop, including one edited again
    // since: it is dirty, so not in `landed`, and still in a commit the session made.
    let mut committed_files: Vec<String> = Vec::new();
    let mut bases: Vec<&str> = vec!["HEAD"; checkouts.len()];
    for (index, checkout) in checkouts.iter().enumerate() {
        let (Some(base), Some(current)) = (seen(&record, checkout), heads[index].as_deref()) else {
            continue;
        };
        if base == current {
            continue;
        }
        let room = MAX_FILES.saturating_sub(files.len() + landed.len());
        let before = landed.len();
        let from = committed_files.len();
        committed_files.extend(
            committed(&checkout.directory, base, current, &own)?
                .into_iter()
                .map(|file| format!("{}{file}", checkout.folder)),
        );
        landed.extend(
            committed_files[from..]
                .iter()
                .filter(|file| !files.iter().any(|dirty| dirty.file == **file))
                .take(room)
                .cloned()
                .filter_map(|file| {
                    // A committed deletion is a change only for a test file.
                    if !root.join(&file).exists() {
                        return standards::change::test_file(&file)
                            .then(|| Dirty::deleted(index, file));
                    }
                    let bytes = bytes(root, &secrets, &file)?;
                    let digest = hash(&bytes);
                    Some(Dirty {
                        checkout: index,
                        file,
                        tracked: true,
                        bytes,
                        digest,
                        deleted: false,
                    })
                }),
        );
        if landed.len() > before {
            bases[index] = base;
        }
    }
    let spans = record["spans"].as_array().cloned().unwrap_or_default();
    let now = crate::telemetry::now_ms();
    // A deletion leaves no file: the folder it was removed from was written then.
    let written = |dirty: &Dirty| {
        let file = match Path::new(&dirty.file).parent() {
            Some(folder) if dirty.deleted => folder.to_string_lossy().into_owned(),
            _ => dirty.file.clone(),
        };
        !attribute || written_within(root, &file, &spans, now)
    };
    let changed: Vec<&Dirty> = files
        .iter()
        .filter(|dirty| written(dirty))
        .chain(&landed)
        .filter(|dirty| record["files"][dirty.file.as_str()] != json!(dirty.digest))
        .collect();
    let mut next = self::record(&files, &delivered, &own, &checkouts, &heads);
    if let Some(began) = began(&record) {
        next["began"] = began;
    }
    if let Some(held) = record.get("beforeApproval") {
        next["beforeApproval"] = held.clone();
    }
    // Anchor findings the session heard when it edited the file are not said again.
    let told = crate::hook::delivered::read(root, session).unwrap_or(Value::Null);
    let mut summary = None;
    let reviewed: Vec<&str> = files
        .iter()
        .chain(&landed)
        .map(|dirty| dirty.file.as_str())
        .collect();
    let mut checked = settled(root, settings, &told, &reviewed);
    let mut approval_said = false;
    let mut review_items: Vec<Value> = Vec::new();
    if !changed.is_empty() {
        let mut findings = Vec::new();
        let mut facts: Vec<(String, Vec<&str>)> = Vec::new();
        let markers_on = standards::debt_markers(settings);
        let honesty = standards::test_honesty(settings);
        let conditions = standards::conditions(settings);
        let wants = |fact: &str| conditions.contains(&fact);
        for Dirty {
            checkout,
            file,
            tracked,
            bytes,
            deleted,
            ..
        } in changed.iter().copied()
        {
            let within = &checkouts[*checkout];
            let inside = file.strip_prefix(&*within.folder).unwrap_or(file);
            let base = bases[*checkout];
            if *deleted {
                if honesty && let Ok(Some(old)) = earlier(&within.directory, inside, true, base)? {
                    let mut scope = Checked {
                        scope: file.clone(),
                        kinds: "t".into(),
                        ..Checked::default()
                    };
                    let old = String::from_utf8_lossy(&old);
                    if let Some(mut finding) = test_honesty::deleted(file, &old) {
                        scope.found('t', &Value::Null, &finding["rule"], &finding["message"]);
                        finding["file"] = json!(file);
                        findings.push(finding);
                    }
                    checked.push(scope);
                }
                continue;
            }
            let held = crate::checks::rules::applying(settings, file);
            // Only a file with test code is read for weakened tests.
            let tests =
                honesty && test_honesty::region(file, &String::from_utf8_lossy(bytes)).is_some();
            let hunks =
                if tests || markers_on || wants("behavior") || wants("prose") || !held.is_empty() {
                    lines(&within.directory, inside, *tracked, bytes, base)?
                } else {
                    None
                };
            let diff = hunks.as_deref().map(debt::flatten);
            if !conditions.is_empty() {
                let (created, imports) = if wants("structure") {
                    match earlier(&within.directory, inside, *tracked, base)? {
                        Ok(old) => (
                            old.is_none(),
                            crate::dependencies::added(root, settings, file, bytes, old.as_deref()),
                        ),
                        Err(()) => (false, Vec::new()),
                    }
                } else {
                    (false, Vec::new())
                };
                let change = standards::Change {
                    file,
                    lines: diff
                        .as_ref()
                        .map(|(added, removed)| (&added[..], &removed[..])),
                    created,
                    new_folder: created && new_folder(&within.directory, inside, base)?,
                    imports: &imports,
                    committed: committed_files.contains(file),
                };
                facts.push((file.clone(), standards::change::facts(settings, &change)));
            }
            let from = findings.len();
            for verdict in crate::dependencies::verdicts(root, settings, file, bytes) {
                for finding in verdict["findings"].as_array().into_iter().flatten() {
                    let mut finding = finding.clone();
                    finding["file"] = json!(file);
                    finding["standard"] = verdict["standard"].clone();
                    findings.push(finding);
                }
            }
            if markers_on && let Some((added, removed)) = &diff {
                for mut finding in debt::markers_of(added, removed, !honesty) {
                    finding["file"] = json!(file);
                    findings.push(finding);
                }
            }
            let mut rules: Vec<(String, String)> = Vec::new();
            let mut name = |standard: &Value, rule: &Value| {
                if let Some(named) = rule_name(standard, rule)
                    && !rules.contains(&named)
                {
                    rules.push(named);
                }
            };
            for finding in &findings[from..] {
                name(&finding["standard"], &finding["rule"]);
            }
            let mut keys: Vec<String> = findings[from..]
                .iter()
                .map(|finding| {
                    let kind = if finding.get("standard").is_some() {
                        'd'
                    } else {
                        'm'
                    };
                    finding_key(
                        kind,
                        &finding["standard"],
                        &finding["rule"],
                        &finding["message"],
                    )
                })
                .collect();
            // Test changes that weaken what the suite checks, against the same base.
            if tests && let Some(hunks) = &hunks {
                let text = String::from_utf8_lossy(bytes);
                for mut finding in test_honesty::findings(file, &text, hunks) {
                    name(&Value::Null, &finding["rule"]);
                    keys.push(finding_key(
                        't',
                        &Value::Null,
                        &finding["rule"],
                        &finding["message"],
                    ));
                    finding["file"] = json!(file);
                    findings.push(finding);
                }
            }
            // A file no edit hook saw (a shell command or a script wrote it) was never
            // checked against its anchors: the stop does it, and says what is new.
            let anchors = standards::file_checks(settings, file);
            if !anchors.is_empty() {
                let heard = &told["findings"]["open"][file.as_str()];
                let text = String::from_utf8_lossy(bytes);
                for verdict in standards::verdicts(&anchors, &text, Some(file)) {
                    for finding in verdict["findings"].as_array().into_iter().flatten() {
                        let key = finding_key(
                            'a',
                            &verdict["standard"],
                            &finding["rule"],
                            &finding["message"],
                        );
                        name(&verdict["standard"], &finding["rule"]);
                        let known = heard
                            .as_array()
                            .is_some_and(|heard| heard.iter().any(|k| k == key.as_str()));
                        if !known {
                            let mut finding = finding.clone();
                            finding["file"] = json!(file);
                            finding["standard"] = verdict["standard"].clone();
                            findings.push(finding);
                        }
                        keys.push(key);
                    }
                }
            }
            // Declared rules read the lines added against the same base as the markers; a
            // diff too large to read counts every line, as `craft check` without a base does.
            if !held.is_empty() {
                let added: Option<Vec<usize>> = diff
                    .as_ref()
                    .map(|(added, _)| added.iter().map(|(line, _)| *line).collect());
                let heard = &told["findings"]["open"][file.as_str()];
                let verdicts =
                    crate::checks::rules::file_verdicts(&held, file, bytes, added.as_deref());
                for verdict in verdicts {
                    for finding in verdict["findings"].as_array().into_iter().flatten() {
                        let key = finding_key(
                            'r',
                            &verdict["standard"],
                            &finding["rule"],
                            &finding["message"],
                        );
                        name(&verdict["standard"], &finding["rule"]);
                        let known = heard
                            .as_array()
                            .is_some_and(|heard| heard.iter().any(|k| k == key.as_str()));
                        if !known {
                            let mut finding = finding.clone();
                            finding["file"] = json!(file);
                            finding["standard"] = verdict["standard"].clone();
                            finding["severity"] = verdict["severity"].clone();
                            findings.push(finding);
                        }
                        if !keys.contains(&key) {
                            keys.push(key);
                        }
                    }
                }
            }
            // The stop looked at this file for dependency findings and, where they apply,
            // markers, anchor checks and declared rules.
            let mut kinds = String::from("d");
            if markers_on {
                kinds.push('m');
            }
            // A diff too large to read leaves the file's weakened tests as they were.
            if tests && hunks.is_some() {
                kinds.push('t');
            }
            if !anchors.is_empty() {
                kinds.push('a');
            }
            if !held.is_empty() {
                kinds.push('r');
            }
            checked.push(Checked {
                scope: file.clone(),
                kinds,
                keys,
                rules,
                edited: false,
            });
        }
        let paths: Vec<Value> = changed.iter().map(|dirty| json!(dirty.file)).collect();
        let review = routing::scope(settings, &paths)
            .map(|scope| {
                standards::reviewed(settings, intent.unwrap_or("implement"), &scope, &facts)
            })
            .unwrap_or_default();
        if let Some(stop) = debt::stop(&findings, &review, &delivered) {
            next["delivered"] = json!(debt::delivered(&delivered, &stop.keys));
            summary = Some(stop.summary);
        }
        let waiting = unapproved(root, session, host, &record, &changed);
        approval_said = waiting.is_some();
        if let Some(waiting) = waiting {
            summary.get_or_insert_with(|| json!({}))["approval"] = waiting;
        }
        review_items = review;
    }
    // The steps the project requires of the whole change, said once per state of them: after
    // a turn that changed files, and after a reported completion, which a later observation
    // can contradict without any file changing.
    if !changed.is_empty() || crate::change_record::claimed(root, session) {
        let known = crate::change_record::Known {
            intent: intent.map(str::to_owned),
            reviewed: review_items,
        };
        let (unmet, told) = crate::change_record::at_stop(
            tree,
            settings,
            session,
            known,
            &record["changeRecord"],
            approval_said,
        );
        if let Some(unmet) = unmet {
            summary.get_or_insert_with(|| json!({}))["changeRecord"] = unmet;
        }
        if !told.is_null() {
            next["changeRecord"] = told;
        }
    } else if let Some(told) = record.get("changeRecord") {
        next["changeRecord"] = told.clone();
    }
    if next != record {
        state::write(&file, &next, RECORD_BYTES, false).map_err(Failure::from)?;
    }
    let changed = changed.iter().map(|dirty| dirty.file.clone()).collect();
    Ok(Stopped {
        summary,
        checked,
        changed,
        deferred: false,
    })
}
