//! `craft acceptance-import`: acceptance criteria from the specification documents a
//! repository keeps, as a draft contract a task can start with. Reads the named documents and
//! change folders under the root; writes only the draft the caller names with `--out`.
use crate::failure::Failure;
use craft_engine::session::acceptance::import::{self, Change, Document};
use craft_platform::specification::{self, Kind};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

/// What a caller asks to import, with paths relative to `root`.
pub struct Request<'a> {
    pub root: &'a Path,
    pub specs: &'a [String],
    pub changes: &'a [String],
    pub previous: Option<&'a Value>,
    pub intent: Option<&'a str>,
    /// Where to write the draft contract, already resolved.
    pub out: Option<PathBuf>,
}

fn failed(error: impl std::fmt::Display) -> Failure {
    Failure::from(error.to_string())
}

/// A root-relative name as the documents of a folder spell it: no `./` or trailing `/`.
fn plain(name: &str) -> &str {
    let mut name = name.trim_end_matches('/');
    while let Some(rest) = name.strip_prefix("./") {
        name = rest;
    }
    name
}

fn document(root: &Path, path: &str) -> Result<Option<Document>, Failure> {
    let path = plain(path);
    Ok(specification::read(root, path)
        .map_err(failed)?
        .map(|text| Document {
            identity: craft_engine::hash(text.as_bytes()),
            path: path.to_owned(),
            text,
        }))
}

fn specification_file(path: &str) -> bool {
    path.ends_with(".feature") || path.rsplit('/').next() == Some("spec.md")
}

/// The documents a `--spec` names: a file, or the `spec.md` and `.feature` files of a folder.
fn specs(root: &Path, name: &str) -> Result<Vec<Document>, Failure> {
    let name = plain(name);
    let missing = || failed(format!("{name} does not exist under the root"));
    match specification::kind(root, name).map_err(failed)? {
        Kind::Missing => Err(missing()),
        Kind::File => Ok(vec![document(root, name)?.ok_or_else(missing)?]),
        Kind::Directory => {
            let names =
                specification::documents(root, name, &specification_file).map_err(failed)?;
            if names.is_empty() {
                return Err(failed(format!(
                    "{name} holds no spec.md or .feature document"
                )));
            }
            names
                .iter()
                .map(|path| document(root, path)?.ok_or_else(missing))
                .collect()
        }
    }
}

/// The change documents of a change folder, `<layout>/changes/<change>/specs/<capability>/
/// spec.md`, each paired with the base the layout keeps at `<layout>/specs/<capability>/spec.md`.
fn changes(root: &Path, name: &str) -> Result<Vec<Change>, Failure> {
    let name = plain(name);
    let (parent, _) = name.rsplit_once('/').unwrap_or(("", name));
    let layout = match parent.rsplit_once('/') {
        Some((layout, "changes")) => Some(layout),
        None if parent == "changes" => Some(""),
        _ => None,
    }
    .ok_or_else(|| {
        failed(format!(
            "{name} is not a change folder: one sits at <folder>/changes/<change>, beside <folder>/specs"
        ))
    })?;
    if !matches!(
        specification::kind(root, name).map_err(failed)?,
        Kind::Directory
    ) {
        return Err(failed(format!("{name} is not a folder under the root")));
    }
    let prefix = format!("{name}/specs/");
    let names = specification::documents(root, name, &|path: &str| {
        path.starts_with(&prefix) && path.ends_with("/spec.md")
    })
    .map_err(failed)?;
    if names.is_empty() {
        return Err(failed(format!(
            "{name} holds no specs/<capability>/spec.md change document"
        )));
    }
    names
        .iter()
        .map(|path| {
            let capability = &path[prefix.len()..];
            let base_path = if layout.is_empty() {
                format!("specs/{capability}")
            } else {
                format!("{layout}/specs/{capability}")
            };
            Ok(Change {
                document: document(root, path)?
                    .ok_or_else(|| failed(format!("{path} could not be read")))?,
                base: document(root, &base_path)?,
                base_path,
            })
        })
        .collect()
}

pub fn run(request: Request) -> Result<Value, Failure> {
    if request.specs.is_empty() && request.changes.is_empty() {
        return Err(failed(
            "acceptance-import needs at least one --spec or --change",
        ));
    }
    let mut documents = Vec::new();
    for name in request.specs {
        for document in specs(request.root, name)? {
            if !documents.iter().any(|d: &Document| d.path == document.path) {
                documents.push(document);
            }
        }
    }
    let mut paired = Vec::new();
    for name in request.changes {
        paired.extend(changes(request.root, name)?);
    }
    let read: Vec<PathBuf> = documents
        .iter()
        .map(|d| &d.path)
        .chain(paired.iter().map(|c| &c.document.path))
        .chain(paired.iter().map(|c| &c.base_path))
        .map(|path| request.root.join(path))
        .collect();
    let observed = craft_platform::repository::now()
        .parse::<i64>()
        .map(craft_engine::timestamp::format)
        .unwrap_or_default();
    let mut result = import::import(&import::Request {
        documents,
        changes: paired,
        previous: request.previous,
        intent: request.intent,
        observed_at: &observed,
    })
    .map_err(failed)?;
    if let Some(out) = request.out {
        let contract = &result["contract"];
        if contract.is_null() {
            return Err(failed(
                "no criterion was found, so there is no draft to write; see review",
            ));
        }
        let canonical = |path: &Path| std::fs::canonicalize(path).ok();
        let target = out
            .parent()
            .and_then(canonical)
            .zip(out.file_name())
            .map(|(folder, file)| folder.join(file));
        if target.as_ref().is_some_and(|target| {
            read.iter()
                .any(|path| canonical(path).as_ref() == Some(target))
        }) {
            return Err(failed(format!(
                "{} is a specification this import read; the draft never replaces one",
                out.display()
            )));
        }
        let mut bytes = serde_json::to_vec_pretty(contract).expect("JSON values serialize");
        bytes.push(b'\n');
        craft_platform::files::replace(&out, &bytes, None)?;
        result["written"] = Value::String(out.display().to_string());
    }
    Ok(result)
}

/// The current identity of each file a specification source of `contract` cites, `null` when
/// it no longer exists; a file that cannot be read is left out, so its sources stay unmarked.
pub fn observe(root: &Path, contract: &Value) -> Map<String, Value> {
    let mut observed = Map::new();
    let sources = contract["context"]["sources"].as_array();
    for source in sources.into_iter().flatten() {
        let Some(path) = craft_engine::session::views::specification_path(source) else {
            continue;
        };
        if observed.contains_key(path) {
            continue;
        }
        match specification::read(root, path) {
            Ok(Some(text)) => {
                observed.insert(path.into(), craft_engine::hash(text.as_bytes()).into());
            }
            Ok(None) => {
                observed.insert(path.into(), Value::Null);
            }
            Err(_) => {}
        }
    }
    observed
}

/// A short account of an import: the criteria, decisions and what needs review.
pub fn text(result: &Value) -> String {
    let count = |value: &Value| value.as_array().map_or(0, Vec::len);
    let contract = &result["contract"];
    let mut lines = vec![format!(
        "Craft: {} criteria imported{}, open decisions: {}",
        count(&contract["criteria"]),
        match result["omitted"].as_u64() {
            Some(n) if n > 0 => format!(" ({n} more not held)"),
            _ => String::new(),
        },
        contract["decisions"]
            .as_array()
            .map_or(0, |d| d.iter().filter(|d| d["resolved"] != true).count()),
    )];
    for entry in result["criteria"].as_array().into_iter().flatten() {
        let change = entry["change"]
            .as_str()
            .map(|c| format!(" [{c}]"))
            .unwrap_or_default();
        lines.push(format!(
            "- {} {}:{}{change}",
            entry["id"].as_str().unwrap_or_default(),
            entry["path"].as_str().unwrap_or_default(),
            entry["line"]
        ));
    }
    for item in result["history"].as_array().into_iter().flatten() {
        lines.push(format!(
            "history: {} {}",
            item["id"].as_str().unwrap_or_default(),
            item["reason"].as_str().unwrap_or_default()
        ));
    }
    for item in result["review"].as_array().into_iter().flatten() {
        lines.push(format!(
            "review: {}:{} {}",
            item["path"].as_str().unwrap_or_default(),
            item["line"],
            item["reason"].as_str().unwrap_or_default()
        ));
    }
    if let Some(revision) = result.get("revision") {
        lines.push(format!(
            "against the previous contract: {} added, {} modified, {} removed, {} unchanged; its evidence is {}",
            count(&revision["added"]),
            count(&revision["modified"]),
            count(&revision["removed"]),
            count(&revision["unchanged"]),
            revision["evidence"].as_str().unwrap_or_default()
        ));
    }
    match result["written"].as_str() {
        Some(out) => lines.push(format!(
            "draft: {out}; start a task with it: task-start --contract {out}"
        )),
        None if !contract.is_null() => lines
            .push("draft: not written; --out <file> writes it for task-start --contract".into()),
        None => {}
    }
    lines.join("\n") + "\n"
}
