//! Local telemetry store: the optional `.craft/telemetry.json` configuration, a private
//! per-worktree key, a bounded JSONL log with one backup and the summaries of events the
//! log rotated out, all written under the log's `.lock` protocol.
use crate::Error;
use crate::state;
use craft_engine::telemetry::{report::Storage, summary};
use serde_json::{Value, json};
use std::{
    fs::{self, OpenOptions},
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub const MAX_BYTES: u64 = 1_048_576;
pub const BATCH_EVENTS: usize = 32;
const LINE_BYTES: usize = 8192;
const LOG: &str = "telemetry/events.jsonl";
const SUMMARIES: &str = "telemetry/summaries.json";
/// Every installed package's hook writes this log, and hosts start them in parallel, so a
/// writer must outwait the others' appends even on a slow or emulated machine.
const LOCK_WAIT: Duration = Duration::from_millis(250);

/// The physical project root, or the absolute spelling when it cannot be resolved.
pub fn root(root: &Path) -> PathBuf {
    state::canonical_root(root)
        .unwrap_or_else(|_| std::path::absolute(root).unwrap_or_else(|_| root.to_path_buf()))
}

/// Raw configuration, `{}` when absent. Validation belongs to the caller.
pub fn configuration(root: &Path) -> Result<Value, Error> {
    let folder = root.join(".craft");
    if fs::symlink_metadata(&folder).is_ok_and(|meta| meta.file_type().is_symlink()) {
        return Err("invalid telemetry directory".into());
    }
    Ok(state::read(&folder.join("telemetry.json"), 4096)?.unwrap_or_else(|| json!({})))
}

pub fn random_bytes<const N: usize>() -> Result<[u8; N], Error> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|e| Error::from(e.to_string()))?;
    Ok(bytes)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A random RFC 4122 version 4 UUID, as `crypto.randomUUID` formats it.
pub fn uuid() -> Result<String, Error> {
    let mut bytes = random_bytes::<16>()?;
    bytes[6] = bytes[6] & 0x0f | 0x40;
    bytes[8] = bytes[8] & 0x3f | 0x80;
    let text = hex(&bytes);
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &text[..8],
        &text[8..12],
        &text[12..16],
        &text[16..20],
        &text[20..]
    ))
}

/// The worktree's pseudonym for `session`, creating the private key on first use.
pub fn identity(root: &Path, session: &str) -> Result<String, Error> {
    let file = state::file(root, "telemetry/key.json", true, None)?;
    let mut data = state::read(&file, 256)?;
    if data.is_none() {
        let bytes = format!("{}\n", json!({ "key": hex(&random_bytes::<32>()?) }));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        match options
            .open(&file)
            .and_then(|mut handle| handle.write_all(bytes.as_bytes()))
        {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.into()),
        }
        data = state::read(&file, 256)?;
    }
    pseudonym(data.as_ref(), session)
}

/// The pseudonym for `session` when the worktree key exists; never creates the key.
pub fn existing_identity(root: &Path, session: &str) -> Result<Option<String>, Error> {
    let file = state::file(root, "telemetry/key.json", false, None)?;
    match state::read(&file, 256)? {
        None | Some(Value::Null) => Ok(None),
        data => pseudonym(data.as_ref(), session).map(Some),
    }
}

/// The pseudonyms of `sessions`, in order, when the worktree key exists; never creates it.
pub fn existing_identities(root: &Path, sessions: &[&str]) -> Result<Option<Vec<String>>, Error> {
    let file = state::file(root, "telemetry/key.json", false, None)?;
    match state::read(&file, 256)? {
        None | Some(Value::Null) => Ok(None),
        data => sessions
            .iter()
            .map(|session| pseudonym(data.as_ref(), session))
            .collect::<Result<_, _>>()
            .map(Some),
    }
}

fn pseudonym(data: Option<&Value>, session: &str) -> Result<String, Error> {
    let key = data
        .and_then(|data| data["key"].as_str())
        .unwrap_or_default();
    if !craft_engine::values::lower_hex(key, 64) {
        return Err("invalid telemetry key".into());
    }
    Ok(craft_engine::telemetry::session_identity(key, session))
}

fn regular(file: &Path) -> Result<u64, Error> {
    match fs::symlink_metadata(file) {
        Ok(meta) if meta.is_file() && meta.len() <= MAX_BYTES => Ok(meta.len()),
        Ok(_) => Err("invalid telemetry file".into()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(0),
        Err(error) => Err(error.into()),
    }
}

/// Retained records of the log and its backup, oldest file first, with storage facts.
/// Reads take no lock, so a concurrent writer may be partly visible.
pub fn snapshot(root: &Path) -> Result<(Vec<Value>, Storage), Error> {
    let file = state::file(root, LOG, false, None)?;
    let mut backup = file.as_os_str().to_owned();
    backup.push(".1");
    let mut records = Vec::new();
    let mut storage = Storage {
        max_file_bytes: MAX_BYTES,
        ..Storage::default()
    };
    for (path, is_backup) in [(PathBuf::from(backup), true), (file, false)] {
        match fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_file() && meta.len() <= MAX_BYTES => {}
            Ok(_) => return Err("invalid telemetry file".into()),
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            Err(error) => return Err(error.into()),
        }
        let content = fs::read(&path)?;
        storage.files += 1;
        storage.bytes += content.len() as u64;
        storage.backup_present |= is_backup;
        records.extend(parse(&content, &mut storage));
    }
    Ok((records, storage))
}

/// The schema-1 records of one log file, counting the lines it skips in `storage`.
fn parse(content: &[u8], storage: &mut Storage) -> Vec<Value> {
    let mut records = Vec::new();
    for line in String::from_utf8_lossy(content).split('\n') {
        if line.is_empty() {
            continue;
        }
        if line.len() > LINE_BYTES {
            storage.oversized_lines += 1;
            continue;
        }
        match serde_json::from_str::<Value>(line) {
            Ok(record) if record["schemaVersion"].as_f64() == Some(1.0) => records.push(record),
            Ok(_) => storage.unsupported_records += 1,
            Err(_) => storage.malformed_lines += 1,
        }
    }
    records
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as i64)
}

/// The retention policy the configuration sets; the defaults when it sets none or is invalid.
pub fn policy(root: &Path) -> summary::Policy {
    configuration(root)
        .ok()
        .and_then(|config| summary::policy(&config))
        .unwrap_or_default()
}

/// The kept summaries and the size of their file: `None` when there are none. The state is
/// returned as read; validation belongs to the caller.
pub fn summaries(root: &Path) -> Result<Option<(Value, u64)>, Error> {
    let file = state::file(root, SUMMARIES, false, None)?;
    let Some(state) = state::read(&file, summary::BYTES)? else {
        return Ok(None);
    };
    Ok(Some((state, regular_summaries(&file)?)))
}

fn regular_summaries(file: &Path) -> Result<u64, Error> {
    match fs::symlink_metadata(file) {
        Ok(meta) if meta.is_file() => Ok(meta.len()),
        Ok(_) => Err("invalid telemetry file".into()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(0),
        Err(error) => Err(error.into()),
    }
}

/// Summarize the backup the log is about to drop into the kept summaries. The caller holds
/// the log's lock, which every summaries writer takes.
fn fold_backup(root: &Path, backup: &Path) -> Result<(), Error> {
    if regular(backup)? == 0 {
        return Ok(());
    }
    let records = parse(&fs::read(backup)?, &mut Storage::default());
    let file = state::file(root, SUMMARIES, true, None)?;
    // An unreadable file starts over: the fold reports it as evicted history.
    let current = state::read(&file, summary::BYTES)
        .ok()
        .flatten()
        .map(|mut state| {
            craft_engine::values::normalize_numbers(&mut state);
            state
        })
        .unwrap_or(Value::Null);
    let folded = summary::fold(&current, &records, now_ms(), policy(root));
    if state::read(&file, summary::BYTES).is_err() {
        fs::remove_file(&file)?;
    }
    state::write(&file, &folded, summary::BYTES, false)
}

/// Remove every kept summary; `false` when another writer held the log past the wait.
pub fn forget_summaries(root: &Path) -> Result<bool, Error> {
    let file = state::file(root, LOG, true, None)?;
    let Some(_ticket) = wait_lock(&file, LOCK_WAIT * 8)? else {
        return Ok(false);
    };
    let summaries = state::file(root, SUMMARIES, false, None)?;
    match fs::remove_file(&summaries) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(true),
        Err(error) => Err(error.into()),
    }
}

fn wait_lock(file: &Path, wait: Duration) -> Result<Option<state::Lock>, Error> {
    let started = Instant::now();
    loop {
        if let Some(ticket) = state::lock(file)? {
            return Ok(Some(ticket));
        }
        let Some(remaining) = wait.checked_sub(started.elapsed()).filter(|r| !r.is_zero()) else {
            return Ok(None);
        };
        std::thread::sleep(remaining.min(Duration::from_millis(2)));
    }
}

/// Append up to 32 events atomically with respect to other writers. Returns `false`,
/// never an error, when the batch is dropped: telemetry is advisory. A writer waits
/// briefly for an active lock but never removes it.
pub fn append(root: &Path, events: &[Value]) -> bool {
    write_batch(root, events, LOCK_WAIT).unwrap_or(false)
}

fn write_batch(root: &Path, events: &[Value], wait: Duration) -> Result<bool, Error> {
    if events.is_empty() || events.len() > BATCH_EVENTS {
        return Ok(false);
    }
    let mut text = String::new();
    for event in events {
        let line = format!("{event}\n");
        if line.len() > LINE_BYTES {
            return Ok(false);
        }
        text.push_str(&line);
    }
    let file = state::file(root, LOG, true, None)?;
    let Some(_ticket) = wait_lock(&file, wait)? else {
        return Ok(false);
    };
    let size = regular(&file)?;
    let mut backup = file.as_os_str().to_owned();
    backup.push(".1");
    let backup = PathBuf::from(backup);
    regular(&backup)?;
    if size + text.len() as u64 > MAX_BYTES {
        // Telemetry is advisory: a summary that cannot be kept never blocks the log.
        let _ = fold_backup(root, &backup);
        match fs::remove_file(&backup) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        fs::rename(&file, &backup)?;
    }
    let mut options = OpenOptions::new();
    options.append(true).create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options
            .mode(0o600)
            .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32);
    }
    options
        .open(&file)
        .and_then(|mut handle| handle.write_all(text.as_bytes()))?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "craft-telemetry-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(state::canonical_root(&path).unwrap())
        }
        fn log(&self) -> PathBuf {
            state::file(&self.0, "telemetry/events.jsonl", false, None).unwrap()
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn identities_are_stable_per_worktree_and_uuids_are_version_four() {
        let fixture = Fixture::new();
        let first = identity(&fixture.0, "s1").unwrap();
        assert_eq!(identity(&fixture.0, "s1").unwrap(), first);
        assert_ne!(identity(&fixture.0, "s2").unwrap(), first);
        let key = state::file(&fixture.0, "telemetry/key.json", false, None).unwrap();
        fs::write(&key, "{\"key\":\"short\"}\n").unwrap();
        assert!(identity(&fixture.0, "s1").is_err());
        let id = uuid().unwrap();
        assert_eq!(id.len(), 36);
        assert_eq!(&id[14..15], "4");
        assert!(matches!(&id[19..20], "8" | "9" | "a" | "b"));
        assert_ne!(uuid().unwrap(), id);
    }

    #[test]
    fn batches_are_bounded_locked_and_rotated_once() {
        let fixture = Fixture::new();
        assert!(!append(&fixture.0, &[]));
        assert!(!append(&fixture.0, &vec![json!({}); BATCH_EVENTS + 1]));
        assert!(!append(
            &fixture.0,
            &[json!({ "a": "x".repeat(LINE_BYTES) })]
        ));
        assert!(append(&fixture.0, &[json!({ "n": 1 }), json!({ "n": 2 })]));
        let log = fixture.log();
        assert_eq!(fs::read_to_string(&log).unwrap(), "{\"n\":1}\n{\"n\":2}\n");
        let lock = PathBuf::from(format!("{}.lock", log.display()));
        fs::write(&lock, "other writer").unwrap();
        let started = Instant::now();
        assert!(!append(&fixture.0, &[json!({ "n": 3 })]));
        assert!(started.elapsed() >= LOCK_WAIT);
        assert_eq!(fs::read_to_string(&lock).unwrap(), "other writer");
        fs::remove_file(&lock).unwrap();
        fs::write(&log, vec![b'x'; MAX_BYTES as usize - 4]).unwrap();
        assert!(append(&fixture.0, &[json!({ "n": 4 })]));
        assert_eq!(fs::read_to_string(&log).unwrap(), "{\"n\":4}\n");
        assert_eq!(
            fs::metadata(format!("{}.1", log.display())).unwrap().len(),
            MAX_BYTES - 4
        );
        fs::write(&log, vec![b'x'; MAX_BYTES as usize + 1]).unwrap();
        assert!(!append(&fixture.0, &[json!({ "n": 5 })]));
    }

    #[test]
    fn a_rotation_summarizes_the_backup_it_drops_and_forget_removes_summaries() {
        let fixture = Fixture::new();
        let session = "a".repeat(32);
        let event = |n: u32| {
            json!({
                "schemaVersion": 1, "name": "host.hook", "kind": "operation",
                "timestamp": craft_engine::timestamp::format(now_ms()), "sessionId": session,
                "traceId": "b".repeat(32), "operationId": format!("1234abcd-1234-4abc-8abc-{n:012}"),
                "packVersion": "0.0.12", "attributes": { "identityScope": "session" },
                "outcome": "success", "durationMs": 3,
            })
        };
        let log = fixture.log();
        // The backup to be dropped holds two of the session's events and one bad line.
        let backup = format!("{}.1", log.display());
        fs::create_dir_all(log.parent().unwrap()).unwrap();
        fs::write(&backup, format!("{}\n{}\nnot json\n", event(1), event(2))).unwrap();
        fs::write(&log, vec![b'x'; MAX_BYTES as usize - 4]).unwrap();
        assert!(append(&fixture.0, &[event(3)]));
        let (state, bytes) = summaries(&fixture.0).unwrap().unwrap();
        assert!(bytes > 0);
        let kept = summary::session(&state, &session).unwrap();
        assert_eq!(kept["events"], 2);
        assert_eq!(kept["hooks"]["totalMs"], 6);
        // The event still in the log is not in the summary.
        let (records, _) = snapshot(&fixture.0).unwrap();
        assert_eq!(records.len(), 1);
        assert!(forget_summaries(&fixture.0).unwrap());
        assert!(summaries(&fixture.0).unwrap().is_none());
    }

    #[test]
    fn a_writer_outwaits_a_concurrent_hook_append() {
        // Parallel hooks of the installed packages contend for the log; on an emulated
        // runner one append held the lock past the former 25 ms wait and lost its events.
        let fixture = Fixture::new();
        let log = state::file(&fixture.0, "telemetry/events.jsonl", true, None).unwrap();
        let lock = PathBuf::from(format!("{}.lock", log.display()));
        fs::write(&lock, "").unwrap();
        let started = Instant::now();
        let releaser = {
            let lock = lock.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(80));
                fs::remove_file(lock).unwrap();
                started.elapsed()
            })
        };
        // The production wait, with errors surfaced rather than dropped as by `append`.
        let written = write_batch(&fixture.0, &[json!({ "n": 1 })], LOCK_WAIT).unwrap();
        let released = releaser.join().unwrap();
        // A loaded scheduler may release past the wait; a release inside it must be outwaited.
        assert!(
            written || released >= LOCK_WAIT,
            "released after {released:?}"
        );
        if written {
            assert_eq!(fs::read_to_string(&log).unwrap(), "{\"n\":1}\n");
        }
    }

    #[test]
    fn a_writer_waits_for_a_lock_released_within_the_wait() {
        let fixture = Fixture::new();
        let log = state::file(&fixture.0, "telemetry/events.jsonl", true, None).unwrap();
        let lock = PathBuf::from(format!("{}.lock", log.display()));
        fs::write(&lock, "").unwrap();
        let releaser = {
            let lock = lock.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(5));
                fs::remove_file(lock).unwrap();
            })
        };
        // A generous wait keeps the release inside it under a loaded scheduler.
        assert!(write_batch(&fixture.0, &[json!({ "n": 1 })], Duration::from_secs(5)).unwrap());
        releaser.join().unwrap();
        assert_eq!(fs::read_to_string(&log).unwrap(), "{\"n\":1}\n");
    }

    #[test]
    fn concurrent_batch_writers_append_complete_groups() {
        let fixture = Fixture::new();
        let root = fixture.0.clone();
        let writers: Vec<_> = (0..4)
            .map(|writer| {
                let root = root.clone();
                std::thread::spawn(move || {
                    (0..8)
                        .filter(|n| {
                            let batch: Vec<Value> = (0..5)
                                .map(|i| json!({ "writer": writer, "n": n, "i": i }))
                                .collect();
                            append(&root, &batch)
                        })
                        .count()
                })
            })
            .collect();
        let accepted: usize = writers.into_iter().map(|w| w.join().unwrap()).sum();
        assert!(accepted > 0);
        let text = fs::read_to_string(fixture.log()).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        // Each accepted batch is one complete group of five records.
        assert_eq!(lines.len(), accepted * 5);
        for line in lines {
            let event: Value = serde_json::from_str(line).unwrap();
            assert!(event["writer"].is_u64() && event["n"].is_u64(), "{line}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_log_is_refused_without_creating_its_target() {
        let fixture = Fixture::new();
        let log = state::file(&fixture.0, "telemetry/events.jsonl", true, None).unwrap();
        std::os::unix::fs::symlink(fixture.0.join("target"), &log).unwrap();
        assert!(!append(&fixture.0, &[json!({ "n": 1 })]));
        assert!(!fixture.0.join("target").exists());
    }

    #[test]
    fn snapshots_count_skipped_lines_and_never_create_keys() {
        let fixture = Fixture::new();
        assert_eq!(existing_identity(&fixture.0, "s1").unwrap(), None);
        let (records, storage) = snapshot(&fixture.0).unwrap();
        assert!(records.is_empty());
        assert_eq!((storage.files, storage.backup_present), (0, false));
        assert!(!fixture.0.join(".craft").exists());
        let log = state::file(&fixture.0, "telemetry/events.jsonl", true, None).unwrap();
        fs::write(
            format!("{}.1", log.display()),
            "{\"schemaVersion\":1,\"n\":0}\n",
        )
        .unwrap();
        let oversized = "x".repeat(LINE_BYTES + 1);
        let mut text = format!(
            "broken\nnull\n{{\"schemaVersion\":2}}\n{oversized}\n{{\"schemaVersion\":1.0}}\n"
        )
        .into_bytes();
        text.extend([0xff, b'\n']);
        fs::write(&log, &text).unwrap();
        let (records, storage) = snapshot(&fixture.0).unwrap();
        assert_eq!(records.len(), 2);
        assert_eq!(records[0]["n"], 0);
        assert_eq!(
            (
                storage.files,
                storage.backup_present,
                storage.malformed_lines,
                storage.unsupported_records,
                storage.oversized_lines
            ),
            (2, true, 2, 2, 1)
        );
        assert_eq!(storage.max_file_bytes, MAX_BYTES);
        let first = identity(&fixture.0, "s1").unwrap();
        assert_eq!(existing_identity(&fixture.0, "s1").unwrap(), Some(first));
        #[cfg(unix)]
        {
            fs::remove_file(&log).unwrap();
            std::os::unix::fs::symlink(fixture.0.join("target"), &log).unwrap();
            assert_eq!(
                snapshot(&fixture.0).unwrap_err().to_string(),
                "invalid telemetry file"
            );
        }
    }

    #[test]
    fn configuration_is_bounded_and_refuses_linked_folders() {
        let fixture = Fixture::new();
        assert_eq!(configuration(&fixture.0).unwrap(), json!({}));
        fs::create_dir(fixture.0.join(".craft")).unwrap();
        fs::write(
            fixture.0.join(".craft/telemetry.json"),
            r#"{"local":false}"#,
        )
        .unwrap();
        assert_eq!(
            configuration(&fixture.0).unwrap(),
            json!({ "local": false })
        );
        fs::write(fixture.0.join(".craft/telemetry.json"), vec![b' '; 4097]).unwrap();
        assert!(configuration(&fixture.0).is_err());
        #[cfg(unix)]
        {
            let other = Fixture::new();
            std::os::unix::fs::symlink(fixture.0.join(".craft"), other.0.join(".craft")).unwrap();
            assert!(configuration(&other.0).is_err());
        }
    }
}
