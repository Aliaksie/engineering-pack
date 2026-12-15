//! The facts a ticket's delivery is decided on, each from where it can be read: labels, state
//! and acceptance criteria from the tracker's read of the issue, the files the issue names
//! from Git, and only what neither shows from the agent. Each fact names its source, and a
//! field the tracker returned empty is told from one it could not give.
use serde_json::{Value, json};

/// Path-like words read from an issue, and the length of one.
const CANDIDATES: usize = 64;
const CANDIDATE: usize = 256;

/// What was read for the ticket.
pub struct Read<'a> {
    /// The issue as the tracker's read translates (`services::translate`), `None` without one.
    pub task: Option<&'a Value>,
    /// The files and folders the issue names that Git tracks; `None` when Git gave no answer.
    pub tracked: Option<&'a [String]>,
}

/// What the agent states.
pub struct Stated<'a> {
    pub criteria: Option<&'a str>,
    pub labels: &'a [String],
    pub paths: &'a [String],
}

/// Why the tracker gave nothing for a field.
fn unavailable(read: &Read, field: &str) -> Option<String> {
    match read.task {
        None => Some("no tracker read".into()),
        Some(task) if task[field].is_null() => Some(format!("the tracker's read holds no {field}")),
        Some(_) => None,
    }
}

/// `value` with the sources that gave it, and why one that could have gave nothing.
fn fact(value: Value, sources: &[&str], missing: Option<String>) -> Value {
    let source = if sources.is_empty() {
        "none".to_owned()
    } else {
        sources.join("+")
    };
    let mut fact = json!({"value": value, "source": source});
    if let Some(reason) = missing {
        fact["unavailable"] = json!(reason);
    }
    fact
}

/// A list fact: what `read` gave (`None` when it could not) merged with what the agent states.
fn merged(
    read: Option<Vec<String>>,
    base: &str,
    stated: &[String],
    missing: Option<String>,
) -> Value {
    let mut sources = Vec::new();
    let mut value = Vec::new();
    if let Some(read) = read {
        sources.push(base);
        value.extend(read);
    }
    if !stated.is_empty() {
        sources.push("agent");
        for item in stated {
            if !value.contains(item) {
                value.push(item.clone());
            }
        }
    }
    fact(json!(value), &sources, missing)
}

/// Each fact with its source: `criteria`, `labels`, `status` and `paths`. `criteria` has no
/// `value` when neither the tracker's read lists criteria nor the agent states them.
pub fn facts(read: &Read, stated: &Stated) -> Value {
    let strings = |value: &Value| -> Option<Vec<String>> {
        value.as_array().map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_owned))
                .collect()
        })
    };
    let listed = read
        .task
        .and_then(|task| task["body"].as_str())
        .map(super::criteria::stated)
        .map_or(0, |body| body.criteria.len());
    let criteria = match stated.criteria {
        Some(given) => fact(json!(given), &["agent"], None),
        None if listed > 0 => {
            let mut found = fact(json!("clear"), &["tracker"], None);
            found["listed"] = json!(listed);
            found
        }
        None => {
            let why = unavailable(read, "body")
                .unwrap_or_else(|| "the issue lists no acceptance criteria".into());
            json!({"source": "none", "unavailable": why})
        }
    };
    let labels = merged(
        read.task.and_then(|task| strings(&task["labels"])),
        "tracker",
        stated.labels,
        unavailable(read, "labels"),
    );
    let status = match read.task.map(|task| &task["status"]) {
        Some(Value::String(status)) => fact(json!(status), &["tracker"], None),
        _ => fact(Value::Null, &[], unavailable(read, "status")),
    };
    let paths = merged(
        read.tracked.map(<[String]>::to_vec),
        "git",
        stated.paths,
        read.tracked
            .is_none()
            .then(|| "Git gave no answer for the files the issue names".to_owned()),
    );
    json!({"criteria": criteria, "labels": labels, "status": status, "paths": paths})
}

/// The path-like words of `text`: a word with a `/` or a file name with an extension, in the
/// order written, without a URL, an issue reference or a `:line` suffix. Git decides which
/// name a file or folder it tracks.
pub fn named_paths(text: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let split = |c: char| c.is_whitespace() || "`'\"()[]{}<>,;|*".contains(c);
    for word in text.split(split) {
        let word = word.trim_end_matches(['.', ':', '!', '?']);
        let word = word.strip_prefix("./").unwrap_or(word);
        let word = match word.rsplit_once(':') {
            Some((path, line)) if !line.is_empty() && line.bytes().all(|b| b.is_ascii_digit()) => {
                path
            }
            _ => word,
        };
        let folder = word.ends_with('/');
        let word = word.trim_end_matches('/');
        if word.is_empty()
            || word.len() > CANDIDATE
            || word.contains("://")
            || word.contains(['#', '@', '\\', '=', '$', '~', '%'])
            || word.starts_with(['/', '-', '.'])
            || word.split('/').any(|part| part.is_empty() || part == "..")
        {
            continue;
        }
        let named = folder
            || word.contains('/')
            || word.rsplit_once('.').is_some_and(|(name, extension)| {
                name.len() > 1
                    && (1..=8).contains(&extension.len())
                    && extension.bytes().all(|b| b.is_ascii_alphanumeric())
                    && extension.bytes().any(|b| b.is_ascii_alphabetic())
            });
        if named && !found.iter().any(|seen| seen == word) {
            found.push(word.to_owned());
            if found.len() == CANDIDATES {
                break;
            }
        }
    }
    found
}

/// The candidates `named` that Git tracks, given the entries Git listed for them (a folder
/// with a trailing `/`): a tracked file itself, or a folder, written with a trailing `/`.
pub fn tracked(named: &[String], listed: &[String]) -> Vec<String> {
    named
        .iter()
        .filter_map(|name| {
            let below = |entry: &String| {
                entry
                    .strip_prefix(name.as_str())
                    .is_some_and(|rest| rest.starts_with('/'))
            };
            if listed.iter().any(|entry| entry == name) {
                Some(name.clone())
            } else if listed.iter().any(below) {
                Some(format!("{name}/"))
            } else {
                None
            }
        })
        .collect()
}
