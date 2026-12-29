//! The revision-bound review tools: `review-prepare` snapshots a committed comparison into a
//! new artifact, `review-check` validates a returned review against it and
//! `review-publication` plans a comment for an authorized publisher. `review-followup` reads
//! a fetched pull request observation and says what its reviewer should do next. None of
//! them posts or contacts a code host.
use crate::Outcome;
use crate::failure::Failure;
use crate::project::absolute;
use crate::telemetry::observe;
use crate::telemetry::{Operation, Recorder};
use craft_engine::{
    review::artifact::{self, PROVIDERS, SEVERITIES, Target, VERIFICATION},
    review::followup::{self, Facts},
    review::rules::{self, GUIDE_BYTES},
    timestamp,
    values::{js_blank, normalize_numbers},
};
use craft_platform::{
    documents::PROJECT_BYTES,
    files::{ReadError, read_bounded},
    repository::comparison,
};
use serde_json::{Map, Value, json};
use std::{
    collections::HashMap,
    fs::OpenOptions,
    io::{self, Write},
    path::Path,
};

/// A snapshot holds a diff of up to 16 MiB; JSON escaping can grow it several times.
const SNAPSHOT_BYTES: usize = 128 * 1024 * 1024;
const REVIEW_BYTES: usize = 8 * 1024 * 1024;
const OBSERVATION_BYTES: usize = 16 * 1024 * 1024;
const STALE_DAYS: i64 = 5;
/// A guide larger than this is named without its text.
const GUIDE_READ_BYTES: usize = 1024 * 1024;

#[derive(Clone, Copy)]
pub enum Command {
    Prepare,
    Input,
    Findings,
    Check,
    Publication,
    Followup,
}

impl Command {
    fn options(self) -> &'static [&'static str] {
        match self {
            Self::Prepare => &[
                "root",
                "base",
                "head",
                "provider",
                "repository",
                "change-id",
                "output",
                "session",
                "issue",
                "max-findings",
                "min-severity",
            ],
            Self::Findings => &["input", "review"],
            Self::Input => &["diff", "context"],
            Self::Check => &["snapshot", "review", "root", "session"],
            Self::Publication => &["snapshot", "review", "current-base", "current-head"],
            Self::Followup => &[
                "observation",
                "reviewer",
                "now",
                "stale-days",
                "acknowledged-threads",
            ],
        }
    }

    fn usage(self) -> &'static str {
        match self {
            Self::Prepare => {
                "review-prepare --base ref --head ref --output file [--root <dir>] [--provider local|github|gitlab --repository name --change-id n] [--session id] [--issue url-or-key] [--max-findings n] [--min-severity high|medium|low]"
            }
            Self::Findings => "review-findings --input request.json --review reply.json",
            Self::Input => "review-input --diff file [--context file]",
            Self::Check => {
                "review-check --snapshot snapshot.json --review review.json [--root <dir>] [--session id]"
            }
            Self::Publication => {
                "review-publication --snapshot snapshot.json --review review.json --current-base sha --current-head sha [--authorized]"
            }
            Self::Followup => {
                "review-followup --observation response.json --reviewer login [--now time] [--stale-days n] [--acknowledged-threads id,...]"
            }
        }
    }

    fn phase(self) -> &'static str {
        match self {
            Self::Input | Self::Findings => unreachable!("offline input bypasses telemetry"),
            Self::Prepare => "prepared",
            Self::Check => "validated",
            Self::Publication => "publication-planned",
            Self::Followup => "followup-checked",
        }
    }
}

struct Options {
    values: HashMap<String, String>,
    authorized: bool,
}

impl Options {
    fn get(&self, name: &str) -> Option<&str> {
        self.values.get(name).map(String::as_str)
    }
}

/// Named options only, each at most once and with a nonempty value.
fn parse(command: Command, args: &[String]) -> Result<Options, Failure> {
    let usage = || Failure::from(format!("usage: craft {}", command.usage()));
    let mut options = Options {
        values: HashMap::new(),
        authorized: false,
    };
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let name = arg.strip_prefix("--").ok_or_else(usage)?;
        if matches!(command, Command::Publication) && name == "authorized" {
            if std::mem::replace(&mut options.authorized, true) {
                return Err(usage());
            }
            continue;
        }
        let value = args.next().filter(|value| !value.is_empty());
        match value {
            Some(value) if command.options().contains(&name) => {
                if options.values.insert(name.into(), value.clone()).is_some() {
                    return Err(usage());
                }
            }
            _ => return Err(usage()),
        }
    }
    Ok(options)
}

fn required<'a>(options: &'a Options, command: Command, name: &str) -> Result<&'a str, Failure> {
    options
        .get(name)
        .ok_or_else(|| format!("usage: craft {}", command.usage()).into())
}

/// An I/O failure that names what was attempted and keeps its kind for telemetry.
fn described(error: io::Error, action: &str) -> Failure {
    Failure::from(io::Error::new(error.kind(), format!("{action}: {error}")))
}

/// A JSON artifact, decoded as text first so invalid UTF-8 is replaced rather than refused.
fn artifact(file: &str, max_bytes: usize, label: &str) -> Result<Value, Failure> {
    let bytes = read_bounded(&absolute(file), max_bytes).map_err(|error| match error {
        ReadError::Io(error) => described(error, &format!("cannot read {label} {file}")),
        _ => format!(
            "{label} exceeds {} MiB or is not a regular file",
            max_bytes >> 20
        )
        .into(),
    })?;
    let mut value: Value = serde_json::from_str(&String::from_utf8_lossy(&bytes))
        .map_err(|error| format!("invalid {label} JSON: {error}"))?;
    normalize_numbers(&mut value);
    Ok(value)
}

fn snapshot(options: &Options) -> Result<Value, Failure> {
    let provider = options.get("provider").unwrap_or("local");
    let repository = options.get("repository").unwrap_or("local");
    let change_id = options.get("change-id");
    if !PROVIDERS.contains(&provider) {
        return Err("unsupported review provider".into());
    }
    if provider != "local" && !change_id.is_some_and(|id| artifact::change_id(&json!(id))) {
        return Err("remote change id required".into());
    }
    if js_blank(repository) {
        return Err("repository identity required".into());
    }
    let refs = [options.get("base"), options.get("head")];
    let [Some(base), Some(head)] = refs.map(|r| r.filter(|r| !r.starts_with('-'))) else {
        return Err("explicit base and head references required".into());
    };
    let bounds = rules::bounds(
        options.get("max-findings"),
        options.get("min-severity"),
        &SEVERITIES,
    )?;
    let root = absolute(options.get("root").unwrap_or("."));
    let compared = comparison::compare(&root, base, head)?;
    let (standards, guides) = review_rules(&root, &compared.base, &compared.files)?;
    let mut snapshot = json!({
        "formatVersion": 1,
        "provider": provider,
        "repository": repository,
        "changeId": change_id,
        "baseSha": compared.base,
        "headSha": compared.head,
        "mergeBase": compared.merge_base,
        "files": compared.files,
        "diff": compared.diff,
        "verification": VERIFICATION,
        "standards": standards,
        "guides": guides,
    });
    if let Some(bounds) = bounds {
        snapshot["bounds"] = bounds;
    }
    // Where the range was read, so a session's change record can tell which repository it covers.
    if let Some(checkout) = comparison::checkout(&root) {
        snapshot["checkout"] = json!({"id": checkout.id, "folder": checkout.folder});
    }
    artifact::validate_snapshot(&snapshot)?;
    Ok(snapshot)
}

/// The effective settings with the project configuration `base` holds, so a change cannot
/// loosen the standards it is reviewed against. Without one at `base`, the checkout's.
fn base_settings(root: &Path, base: &str) -> Result<Value, Failure> {
    let path = ".craft/project.json";
    let Some(blob) = comparison::file_at(root, base, path, PROJECT_BYTES)? else {
        return crate::project::settings(root, None);
    };
    if !blob.regular {
        return Err(format!("{path} at the base revision is not a regular file").into());
    }
    let bytes = blob.bytes.ok_or(format!(
        "{path} at the base revision exceeds {} MiB",
        PROJECT_BYTES >> 20
    ))?;
    let project: Value = serde_json::from_str(&String::from_utf8_lossy(&bytes))
        .map_err(|error| format!("{path} at the base revision is not valid JSON: {error}"))?;
    crate::project::settings_of(root, project)
}

/// The rules a review of `files` answers to: the declared standards whose place covers them,
/// as `base` declares them, and the REVIEW.md guides above them as `base` holds them. The
/// change under review cannot rewrite its own rules; a guide it edits is marked `changed` so
/// the reviewer inspects that edit as part of the change.
fn review_rules(root: &Path, base: &str, files: &[String]) -> Result<(Value, Value), Failure> {
    let settings = base_settings(root, base).map_err(|failure| {
        Failure::from(format!(
            "the project's standards could not be read: {}",
            failure.message
        ))
    })?;
    let changed: Vec<Value> = files.iter().map(|file| json!(file)).collect();
    let scope = craft_engine::routing::scope(&settings, &changed)?;
    let standards = craft_engine::standards::for_review(&settings, &scope);
    let paths = rules::guide_paths(files);
    let guides: Vec<Value> = comparison::files_at(root, base, &paths, GUIDE_READ_BYTES)?
        .into_iter()
        .map(|blob| {
            let mut guide = json!({"path": blob.path, "changed": files.contains(&blob.path)});
            match blob.bytes {
                Some(bytes) => {
                    let text = String::from_utf8_lossy(&bytes);
                    let mut end = text.len().min(GUIDE_BYTES);
                    while !text.is_char_boundary(end) {
                        end -= 1;
                    }
                    guide["text"] = json!(&text[..end]);
                    if end < text.len() {
                        guide["truncated"] = json!(true);
                    }
                }
                None => {
                    guide["text"] = json!("");
                    guide["truncated"] = json!(true);
                }
            }
            guide
        })
        .collect();
    Ok((Value::Array(standards), Value::Array(guides)))
}

/// Writes a new artifact only; an existing file is never replaced.
fn write_new(file: &Path, text: &str) -> Result<(), Failure> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let failed = |error| described(error, &format!("cannot create {}", file.display()));
    let mut handle = options.open(file).map_err(failed)?;
    handle.write_all(text.as_bytes()).map_err(failed)
}

fn prepare(
    options: &Options,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Result<String, Failure> {
    let output = options.get("output").ok_or(
        "--output is required; keep the diff in an artifact rather than the model transcript",
    )?;
    let summary = Map::from_iter([("phase".to_string(), json!("prepared"))]);
    let snapshot = observe(
        recorder,
        "review.completed",
        parent,
        "REVIEW_INVALID",
        summary,
        |_, _| snapshot(options),
    )?;
    let mut snapshot = snapshot;
    let root = absolute(options.get("root").unwrap_or("."));
    let session = options.get("session").filter(|s| !s.is_empty());
    if let Some(issue) =
        crate::task::change_issue(&root, session, options.get("issue"), recorder, parent)?
    {
        snapshot["issue"] = issue;
    }
    let file = absolute(output);
    let text = format!(
        "{}\n",
        serde_json::to_string_pretty(&snapshot).expect("JSON values serialize")
    );
    write_new(&file, &text)?;
    let receipt = json!({
        "artifact": file.to_string_lossy(),
        "baseSha": snapshot["baseSha"],
        "headSha": snapshot["headSha"],
        "files": snapshot["files"].as_array().map_or(0, Vec::len),
    });
    let mut receipt = receipt;
    if let Some(issue) = snapshot.get("issue") {
        receipt["issue"] = issue.clone();
    }
    Ok(format!("{receipt}\n"))
}

/// The follow-up check and whether every pull request in it could be decided.
fn followup(
    options: &Options,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Result<(Value, bool), Failure> {
    let command = Command::Followup;
    let file = required(options, command, "observation")?;
    let reviewer = required(options, command, "reviewer")?;
    let now = match options.get("now") {
        Some(text) => timestamp::parse(text).ok_or("--now must be an ISO 8601 time")?,
        None => crate::telemetry::now_ms(),
    };
    let stale_days = match options.get("stale-days") {
        Some(text) => text
            .parse::<u16>()
            .map(i64::from)
            .map_err(|_| "--stale-days must be a whole number of days up to 65535")?,
        None => STALE_DAYS,
    };
    let acknowledged = options
        .get("acknowledged-threads")
        .map(|ids| {
            ids.split(',')
                .filter(|id| !id.is_empty())
                .map(String::from)
                .collect()
        })
        .unwrap_or_default();
    let facts = Facts {
        reviewer,
        now,
        stale_days,
        acknowledged: &acknowledged,
    };
    let response = artifact(file, OBSERVATION_BYTES, "observation")?;
    let summary = Map::from_iter([("phase".to_string(), json!("followup-checked"))]);
    let result = observe(
        recorder,
        "review.completed",
        parent,
        "REVIEW_INVALID",
        summary,
        |_, _| Ok(followup::check(&response, &facts)?),
    )?;
    let complete = result["complete"] == true;
    Ok((result, complete))
}

fn evaluate(
    command: Command,
    options: &Options,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Result<(String, i32), Failure> {
    let pretty = |value: &Value| {
        format!(
            "{}\n",
            serde_json::to_string_pretty(value).expect("JSON values serialize")
        )
    };
    match command {
        Command::Input | Command::Findings => unreachable!("offline input bypasses telemetry"),
        Command::Prepare => return prepare(options, recorder, parent).map(|text| (text, 0)),
        // An undecided pull request is a result too; exit 1 tells the caller to refetch it.
        Command::Followup => {
            let (result, complete) = followup(options, recorder, parent)?;
            return Ok((pretty(&result), if complete { 0 } else { 1 }));
        }
        Command::Check | Command::Publication => {}
    }
    let snapshot_file = required(options, command, "snapshot")?;
    let review_file = required(options, command, "review")?;
    let summary = Map::from_iter([("phase".to_string(), json!(command.phase()))]);
    let result = if matches!(command, Command::Check) {
        let snapshot = artifact(snapshot_file, SNAPSHOT_BYTES, "snapshot")?;
        let review = artifact(review_file, REVIEW_BYTES, "review")?;
        let mut verdict = observe(
            recorder,
            "review.completed",
            parent,
            "REVIEW_INVALID",
            summary,
            |_, _| Ok(artifact::validate_review(&snapshot, &review)?),
        )?;
        // A session's valid review joins the change record of that session. The verdict stands
        // whether or not it could be kept, and says which.
        if let Some(session) = options.get("session").filter(|s| !s.is_empty()) {
            let root = absolute(options.get("root").unwrap_or("."));
            let at = timestamp::format(crate::telemetry::now_ms());
            let returned = crate::change_record::Returned {
                snapshot: &snapshot,
                review: &review,
                verdict: &verdict,
                at: &at,
            };
            match crate::change_record::record_review(&root, session, &returned) {
                Ok(kept) => {
                    verdict["session"] = json!("recorded");
                    verdict["covers"] = json!(kept.covers);
                    if !kept.open.is_empty() {
                        verdict["openFindings"] = json!(kept.open);
                    }
                }
                Err(failure) => {
                    verdict["session"] = json!("not-recorded");
                    verdict["sessionReason"] = json!(failure.message);
                }
            }
        }
        verdict
    } else {
        let target = Target {
            current_base: required(options, command, "current-base")?,
            current_head: required(options, command, "current-head")?,
            authorized: options.authorized,
        };
        let snapshot = artifact(snapshot_file, SNAPSHOT_BYTES, "snapshot")?;
        let review = artifact(review_file, REVIEW_BYTES, "review")?;
        let name = "review.publication-planned";
        observe(recorder, name, parent, "REVIEW_INVALID", summary, |_, _| {
            Ok(artifact::publication_plan(&snapshot, &review, &target)?)
        })?
    };
    Ok((pretty(&result), 0))
}

/// Read only operator-selected text. Never consult project configuration or start a recorder.
fn offline(command: Command, options: &Options) -> Result<String, Failure> {
    let read = |file: &str| -> Result<String, Failure> {
        let bytes = read_bounded(&absolute(file), craft_engine::review::input::INPUT_BYTES)
            .map_err(|_| {
                Failure::from("expected a readable regular file of at most 64 KiB".to_owned())
            })?;
        String::from_utf8(bytes).map_err(|_| "review input must be UTF-8".into())
    };
    if matches!(command, Command::Findings) {
        let packet = read(required(options, command, "input")?)?;
        let reply = read(required(options, command, "review")?)?;
        return Ok(craft_engine::review::input::locate(&packet, &reply)?);
    }
    let diff = read(required(options, command, "diff")?)?;
    let context = options.get("context").map(read).transpose()?;
    Ok(craft_engine::review::input::review_input(
        &diff,
        context.as_deref(),
    )?)
}

/// One review command under a top-level `review.command` operation.
pub fn run(command: Command, args: &[String]) -> Outcome {
    if args.iter().any(|arg| arg == "--help") {
        let help = json!({ "usage": command.usage() });
        return Outcome {
            exit_code: 0,
            stdout: format!(
                "{}\n",
                serde_json::to_string_pretty(&help).expect("JSON values serialize")
            ),
            stderr: String::new(),
            export: None,
        };
    }
    if matches!(command, Command::Input | Command::Findings) {
        let result = parse(command, args).and_then(|options| offline(command, &options));
        let (exit_code, stdout, stderr) = match result {
            Ok(text) => (0, text, String::new()),
            Err(error) => (2, String::new(), format!("{}\n", error.message)),
        };
        return Outcome {
            exit_code,
            stdout,
            stderr,
            export: None,
        };
    }
    let root = args
        .iter()
        .position(|arg| arg == "--root")
        .and_then(|index| args.get(index + 1))
        .filter(|value| !value.starts_with("--"));
    if let Err(failure) = crate::project::given_root(root.map(String::as_str)) {
        return Outcome {
            exit_code: 2,
            stdout: String::new(),
            stderr: format!("{}\n", failure.message),
            export: None,
        };
    }
    let root = root.map_or(".", String::as_str);
    let mut recorder = Recorder::open(&absolute(root), None, None);
    let operation = recorder.start("review.command", None);
    let result = parse(command, args)
        .and_then(|options| evaluate(command, &options, &mut recorder, &operation));
    let (attributes, failure) = match &result {
        Ok(_) => (
            Map::from_iter([("phase".to_string(), json!(command.phase()))]),
            None,
        ),
        Err(failure) => (Map::new(), Some(failure.code("REVIEW_INVALID"))),
    };
    recorder.complete(operation, attributes, failure);
    let (exit_code, stdout, stderr) = match result {
        Ok((text, exit_code)) => (exit_code, text, String::new()),
        Err(failure) => (2, String::new(), format!("{}\n", failure.message)),
    };
    Outcome {
        exit_code,
        stdout,
        stderr,
        export: recorder.finish(),
    }
}
