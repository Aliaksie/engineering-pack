//! Declared rules as `craft check` evaluates them: each selected file read from the project
//! and, for a rule on added lines, compared with the base of the change. The engine decides
//! the findings; this reads the files and asks Git which lines a change adds.
use crate::failure::Failure;
use craft_engine::{checks, debt, standards::rules};
use craft_platform::process;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::Duration;

/// Bytes of one file a rule reads; a larger file is reported unread.
const FILE_BYTES: u64 = 524_288;
/// Bytes of one checkout's diff against the base Git may print.
const DIFF_BYTES: usize = 33_554_432;
/// Bytes of one checkout's list of tracked files.
const LISTING_BYTES: usize = 16_777_216;
/// How long one of those Git listings may take.
const LISTING_TIME: Duration = Duration::from_secs(60);

/// What a change is compared with: for each checkout, the files Git tracks and the lines its
/// diff against `HEAD`, or the merge base of `--base`, adds to each, read once per run.
pub(crate) struct Base {
    checkouts: Vec<Compared>,
}

struct Compared {
    folder: String,
    /// `None` when the checkout has no commit to compare with: every line counts.
    tracked: Option<HashSet<String>>,
    added: HashMap<String, Vec<usize>>,
}

/// Git's output of `args` in `directory` within the listing bounds; `Err` names what was too
/// large or too slow, so a run never reads a partial diff as a whole one.
fn listing(directory: &Path, args: &[&str], what: &str) -> Result<Option<Vec<u8>>, Failure> {
    Ok(process::git_within(
        what,
        directory,
        args,
        DIFF_BYTES.max(LISTING_BYTES),
        LISTING_TIME,
    )?)
}

/// A path as `git diff` prints it after `+++ b/`: C-quoted when it holds unusual bytes.
fn unquoted(path: &str) -> String {
    let Some(inner) = path
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
    else {
        return path.to_owned();
    };
    let mut bytes = Vec::new();
    let mut chars = inner.bytes().peekable();
    while let Some(byte) = chars.next() {
        if byte != b'\\' {
            bytes.push(byte);
            continue;
        }
        match chars.next() {
            Some(b'n') => bytes.push(b'\n'),
            Some(b't') => bytes.push(b'\t'),
            Some(digit @ b'0'..=b'7') => {
                let mut value = u32::from(digit - b'0');
                for _ in 0..2 {
                    if let Some(next) = chars.next_if(|next| (b'0'..=b'7').contains(next)) {
                        value = value * 8 + u32::from(next - b'0');
                    }
                }
                bytes.push(u8::try_from(value).unwrap_or(b'?'));
            }
            Some(other) => bytes.push(other),
            None => {}
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// The lines a `git diff -U0` of many files adds, by the path after `+++ b/`.
fn added_by_file(diff: &str) -> HashMap<String, Vec<usize>> {
    let mut files: HashMap<String, Vec<usize>> = HashMap::new();
    let mut current: Option<(String, String)> = None;
    let mut flush = |current: &mut Option<(String, String)>| {
        if let Some((path, patch)) = current.take() {
            let lines = debt::changes(&patch).0.into_iter().map(|(line, _)| line);
            files.entry(path).or_default().extend(lines);
        }
    };
    for line in diff.lines() {
        if line.starts_with("diff --git ") {
            flush(&mut current);
        } else if let Some(path) = line.strip_prefix("+++ ") {
            let path = unquoted(path);
            current = path
                .strip_prefix("b/")
                .map(|path| (path.to_owned(), String::new()));
        } else if let Some((_, patch)) = current.as_mut() {
            patch.push_str(line);
            patch.push('\n');
        }
    }
    flush(&mut current);
    files
}

impl Base {
    pub(crate) fn of(root: &Path, base: Option<&str>) -> Result<Self, Failure> {
        Self::compared(root, base, None)
    }

    /// The change to one project-relative `file` against `HEAD`, as a run of `craft check`
    /// at this moment compares it, without listing the rest of the project.
    pub(crate) fn of_file(root: &Path, file: &str) -> Result<Self, Failure> {
        Self::compared(root, None, Some(file))
    }

    fn compared(root: &Path, base: Option<&str>, only: Option<&str>) -> Result<Self, Failure> {
        let mut checkouts = Vec::new();
        for checkout in crate::project::checkouts(root) {
            let pathspec = match only {
                None => ".".to_owned(),
                Some(file) => match file.strip_prefix(&checkout.folder) {
                    Some(inside) => inside.to_owned(),
                    None => continue,
                },
            };
            let directory = &checkout.directory;
            let revision = match base {
                Some(base) => process::git(
                    directory,
                    &["merge-base", "--end-of-options", base, "HEAD"],
                    256,
                )?
                .map(|output| String::from_utf8_lossy(&output).trim().to_owned())
                .filter(|id| !id.is_empty()),
                None => process::git(directory, &["rev-parse", "--verify", "-q", "HEAD"], 256)?
                    .map(|_| "HEAD".to_owned()),
            };
            let Some(revision) = revision else {
                checkouts.push(Compared {
                    folder: checkout.folder,
                    tracked: None,
                    added: HashMap::new(),
                });
                continue;
            };
            let tracked = listing(
                directory,
                &["--literal-pathspecs", "ls-files", "-z", "--", &pathspec],
                "the tracked files",
            )?
            .map(|output| {
                String::from_utf8_lossy(&output)
                    .split('\0')
                    .filter(|path| !path.is_empty())
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
            let diff = listing(
                directory,
                &[
                    "--literal-pathspecs",
                    "-c",
                    "core.quotePath=false",
                    "diff",
                    &revision,
                    "-U0",
                    "--relative",
                    "--no-renames",
                    "--no-color",
                    "--no-ext-diff",
                    "--no-textconv",
                    "--",
                    &pathspec,
                ],
                "the diff against the base",
            )?
            .unwrap_or_default();
            checkouts.push(Compared {
                folder: checkout.folder,
                tracked: Some(tracked),
                added: added_by_file(&String::from_utf8_lossy(&diff)),
            });
        }
        Ok(Self { checkouts })
    }

    /// The checkout holding project-relative `file` and the file's path within it.
    fn within<'a>(&'a self, file: &'a str) -> Option<(&'a Compared, &'a str)> {
        let compared = self
            .checkouts
            .iter()
            .filter(|compared| file.starts_with(&compared.folder))
            .max_by_key(|compared| compared.folder.len())?;
        Some((compared, &file[compared.folder.len()..]))
    }

    /// The 1-based lines the change adds to project-relative `file`; `None` when every line
    /// counts: an untracked file, a file outside any checkout or no commit to compare with.
    pub(crate) fn added(&self, file: &str) -> Option<Vec<usize>> {
        let (compared, path) = self.within(file)?;
        if !compared.tracked.as_ref()?.contains(path) {
            return None;
        }
        Some(compared.added.get(path).cloned().unwrap_or_default())
    }

    /// Whether `file` differs from the base: untracked, or a tracked file the diff names.
    pub(crate) fn changed(&self, file: &str) -> bool {
        let Some((compared, path)) = self.within(file) else {
            return true;
        };
        match &compared.tracked {
            Some(tracked) if tracked.contains(path) => compared.added.contains_key(path),
            _ => true,
        }
    }
}

/// The declared rules that hold project-relative `file`, in declaration order.
pub(crate) fn applying<'a>(settings: &'a Value, file: &str) -> Vec<&'a Value> {
    rules::declared(settings)
        .into_iter()
        .filter(|rule| rules::applies(settings, rule, file))
        .collect()
}

/// The verdicts of the rules `held` on changed `file` whose content is `bytes`: `added` the
/// lines the change adds, `None` when every line counts. A file that is not text is checked
/// only by a rule on the change alone, as `craft check` reports it unread to the others.
pub(crate) fn file_verdicts(
    held: &[&Value],
    file: &str,
    bytes: &[u8],
    added: Option<&[usize]>,
) -> Vec<Value> {
    let text = std::str::from_utf8(bytes).ok();
    held.iter()
        .filter_map(|rule| rules::verdict(rule, file, text, added))
        .collect()
}

/// Every tracked file of the project, named from its root, for a run over all files.
pub(crate) fn tracked(root: &Path) -> Result<Vec<String>, Failure> {
    let mut files = Vec::new();
    for checkout in crate::project::checkouts(root) {
        let Some(output) = listing(
            &checkout.directory,
            &["ls-files", "-z", "--", "."],
            "the tracked files",
        )?
        else {
            continue;
        };
        files.extend(
            String::from_utf8_lossy(&output)
                .split('\0')
                .filter(|path| !path.is_empty())
                .map(|path| format!("{}{path}", checkout.folder)),
        );
    }
    Ok(files)
}

/// The project's content of `file`: `Ok(None)` when it is gone, `Err` with the reason when it
/// is not read (too large, not text).
fn content(root: &Path, file: &str) -> Result<Option<String>, &'static str> {
    let path = root.join(file);
    let Ok(meta) = std::fs::symlink_metadata(&path) else {
        return Ok(None);
    };
    if !meta.is_file() {
        return Err("not a regular file");
    }
    if meta.len() > FILE_BYTES {
        return Err("larger than a rule reads");
    }
    let bytes = std::fs::read(&path).map_err(|_| "unreadable")?;
    String::from_utf8(bytes).map(Some).map_err(|_| "not text")
}

/// The verdict of the planned rule `check` over `files`: `failed` when a finding has `error`
/// severity, or an `error` rule could not read a file it selects; else `passed` with any
/// `warn` and `info` findings. Lines added are read against `base`; without one every line
/// counts. A rule on the change alone reads no file.
pub(crate) fn verdict(
    root: &Path,
    settings: &Value,
    check: &Value,
    files: &[String],
    base: Option<&Base>,
) -> Value {
    let started = std::time::Instant::now();
    let Some((rule, matcher)) = rules::declared(settings)
        .into_iter()
        .find(|rule| rule["id"] == check["standard"])
        .and_then(|rule| Some((rule, rules::Matcher::new(rule)?)))
    else {
        return checks::skipped(check);
    };
    let mut verdicts = Vec::new();
    let mut unread = Vec::new();
    for file in files {
        let content = if rules::reads_content(rule) {
            match content(root, file) {
                Ok(content) => content,
                Err(reason) => {
                    unread.push(json!({"file": file, "reason": reason}));
                    continue;
                }
            }
        } else {
            None
        };
        let added = match (base, rules::reads_added(rule)) {
            (Some(base), true) => base.added(file),
            _ => None,
        };
        verdicts.extend(matcher.verdict(file, content.as_deref(), added.as_deref()));
    }
    let unread_error = !unread.is_empty() && rule["severity"] == "error";
    let failed = rules::fails(&verdicts) || unread_error;
    let mut entry = check.clone();
    entry["result"] = json!(if failed { "failed" } else { "passed" });
    entry["reason"] = json!(if rules::fails(&verdicts) {
        "error-finding"
    } else if unread_error {
        "file-not-read"
    } else {
        "no-error-finding"
    });
    entry["files"] = json!(files.len());
    entry["durationMs"] = json!(u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX));
    if !verdicts.is_empty() {
        entry["findings"] = json!(verdicts);
    }
    if !unread.is_empty() {
        entry["unread"] = json!(unread);
    }
    entry
}
