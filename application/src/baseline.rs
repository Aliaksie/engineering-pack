//! `craft baseline`: adopt, update or remove the team baseline a project keeps. Without
//! `--apply` every action only previews what it would bring in. Only this command reads the
//! source, and only when a person runs it; reading the project afterwards uses the kept copy.
use crate::failure::Failure;
use craft_engine::layers::team::{self, Content, review};
use craft_platform::{baseline, documents, files};
use serde_json::{Value, json};
use std::path::Path;

pub struct Request<'a> {
    pub source: Option<&'a str>,
    pub revision: Option<&'a str>,
    /// The digest the content must have, as another project's pin states it.
    pub digest: Option<&'a str>,
    pub update: bool,
    pub remove: bool,
    pub apply: bool,
}

const COMMIT: &str = "commit .craft/project.json, .craft/baseline/ and the skill copies so CI and teammates use the same layer";

fn project(root: &Path) -> Result<Value, Failure> {
    let file = root.join(".craft/project.json");
    documents::project(root).map_err(|error| Failure::from(error).about(&file.to_string_lossy()))
}

/// The project's pin as JSON, or `null`.
fn pinned(project: &Value) -> Result<Value, Failure> {
    Ok(match team::pin(project)? {
        Some(pin) => json!({"source": pin.source, "revision": pin.revision, "digest": pin.digest}),
        None => Value::Null,
    })
}

/// Whether the kept content matches the pin: `matches`, `missing` or `differs`.
fn kept(root: &Path, digest: &str) -> (&'static str, Option<Content>) {
    match baseline::kept(root) {
        Ok(Some(content)) if team::digest(&content) == digest => ("matches", Some(content)),
        Ok(None) => ("missing", None),
        _ => ("differs", None),
    }
}

/// The content of `source` at `revision` and the commit it came from (`None` for a folder).
fn acquire(
    root: &Path,
    source: &str,
    revision: Option<&str>,
) -> Result<(Option<String>, Content), Failure> {
    let source = team::source(source)?;
    if team::git(source) {
        let revision = revision.map(team::revision).transpose()?;
        let (commit, content) = baseline::fetch(source, revision)?;
        return Ok((Some(commit), content));
    }
    if revision.is_some() {
        return Err("--revision applies to a Git source; a folder is read as it is".into());
    }
    let folder = Path::new(source);
    let folder = if folder.is_absolute() {
        folder.to_path_buf()
    } else {
        root.join(folder)
    };
    Ok((None, baseline::folder(&folder)?))
}

/// Replace the project's `baseline` field (`None` removes it), keeping every other field.
fn write_pin(root: &Path, mut project: Value, pin: Option<Value>) -> Result<(), String> {
    let map = project
        .as_object_mut()
        .ok_or("project configuration must be an object")?;
    match pin {
        Some(pin) => {
            map.insert(team::FIELD.into(), pin);
        }
        None => {
            map.remove(team::FIELD);
        }
    }
    let file = root.join(".craft/project.json");
    let mut text = serde_json::to_string_pretty(&project)
        .map_err(|error| format!("the project file cannot be serialized: {error}"))?;
    text.push('\n');
    files::replace(&file, text.as_bytes(), None)
        .map_err(|error| format!("{} cannot be written: {error}", file.display()))
}

pub fn run(root: &Path, request: Request) -> Result<Value, Failure> {
    let chosen = [request.source.is_some(), request.update, request.remove];
    if chosen.iter().filter(|chosen| **chosen).count() > 1 {
        return Err("baseline takes one of --source, --update and --remove".into());
    }
    for (name, given) in [
        ("revision", request.revision.is_some()),
        ("digest", request.digest.is_some()),
    ] {
        if given && request.source.is_none() && !request.update {
            return Err(format!("--{name} goes with --source or --update").into());
        }
    }
    let project = project(root)?;
    let previous = pinned(&project)?;
    if request.remove {
        return remove(root, project, previous, request.apply);
    }
    let source = match (request.source, previous["source"].as_str()) {
        (Some(source), _) => source.to_string(),
        (None, Some(source)) if request.update => source.to_string(),
        (None, None) if request.update => {
            return Err(
                "no team baseline to update; adopt one with `craft baseline --source <folder or Git URL>`".into(),
            );
        }
        _ => {
            if request.apply {
                return Err("baseline takes --apply with --source, --update or --remove".into());
            }
            return Ok(status(root, previous));
        }
    };
    let (commit, content) = acquire(root, &source, request.revision)?;
    review::check(&content).map_err(|error| format!("team baseline from {source}: {error}"))?;
    let digest = team::digest(&content);
    if let Some(expected) = request.digest
        && expected != digest
    {
        return Err(format!(
            "the content of {source} hashes to {digest}, not the expected {expected}; nothing was written"
        )
        .into());
    }
    let state = previous["digest"].as_str().map(|digest| kept(root, digest));
    let before = state.as_ref().and_then(|(_, content)| content.as_ref());
    let changes = review::review(before, &content)?;
    let pin = json!({"source": source, "revision": commit, "digest": digest});
    let copies = team::copies(before, Some(&content), |path| {
        baseline::skill_folder(root, path)
    })?;
    let pinned_now = previous == pin && state.as_ref().is_some_and(|(kept, _)| *kept == "matches");
    let current = pinned_now && !copies.iter().any(writes);
    let mut report = json!({
        "action": if request.update { "update" } else { "adopt" },
        "source": source,
        "revision": commit,
        "digest": digest,
        "previous": previous,
        "review": changes,
        "copies": shown(&copies),
        "state": if current { "current" } else if request.apply { "applied" } else { "preview" },
    });
    if let Some((kept, _)) = state.filter(|(kept, _)| *kept != "matches") {
        // What the review compared with: the pinned content is not here to compare.
        report["kept"] = json!(kept);
    }
    if request.apply && !current {
        let mut pin = pin;
        if commit.is_none() {
            pin.as_object_mut().map(|map| map.remove("revision"));
        }
        if !pinned_now {
            baseline::install(root, &content, || write_pin(root, project, Some(pin)))?;
        }
        place(root, &copies, Some(&content))?;
    }
    Ok(json!({"baseline": report}))
}

/// Whether a copy row changes a file.
fn writes(row: &Value) -> bool {
    ["copy", "update", "remove"].contains(&row["action"].as_str().unwrap_or_default())
}

/// The copy rows a person acts on: all but those already current.
fn shown(copies: &[Value]) -> Value {
    json!(
        copies
            .iter()
            .filter(|row| row["action"] != "current")
            .collect::<Vec<_>>()
    )
}

/// Write the skill copies the rows call for, from `content`. The kept content and pin are in
/// place by now: a copy that cannot be written is named, and the same command run again
/// writes what is still missing.
fn place(root: &Path, copies: &[Value], content: Option<&Content>) -> Result<(), Failure> {
    for row in copies.iter().filter(|row| writes(row)) {
        let path = row["path"].as_str().unwrap_or_default();
        let files = match (row["action"].as_str(), content) {
            (Some("remove"), _) | (_, None) => None,
            (_, Some(content)) => Some(team::skill_files(
                content,
                row["skill"].as_str().unwrap_or_default(),
            )),
        };
        baseline::place_skill(root, path, files.as_ref()).map_err(|error| {
            format!("the baseline itself is in place, but {error}; run the same command again to finish the skill copies")
        })?;
    }
    Ok(())
}

fn status(root: &Path, previous: Value) -> Value {
    let mut report = json!({"action": "status", "previous": previous});
    if let Some(digest) = previous["digest"].as_str() {
        report["kept"] = json!(kept(root, digest).0);
    }
    json!({"baseline": report})
}

fn remove(root: &Path, project: Value, previous: Value, apply: bool) -> Result<Value, Failure> {
    if previous.is_null() {
        return Err("no team baseline to remove".into());
    }
    let digest = previous["digest"].as_str().unwrap_or_default();
    let (state, content) = kept(root, digest);
    let changes = match &content {
        Some(content) => review::removal(content)?,
        None => json!({}),
    };
    let copies = team::copies(content.as_ref(), None, |path| {
        baseline::skill_folder(root, path)
    })?;
    if apply {
        baseline::uninstall(root, || write_pin(root, project, None))?;
        place(root, &copies, None)?;
    }
    let mut report = json!({
        "action": "remove",
        "previous": previous,
        "review": changes,
        "copies": shown(&copies),
        "state": if apply { "applied" } else { "preview" },
    });
    if state != "matches" {
        report["kept"] = json!(state);
    }
    Ok(json!({"baseline": report}))
}

/// The report as a person reads it.
pub fn text(report: &Value) -> String {
    let report = &report["baseline"];
    let previous = &report["previous"];
    let named = |pin: &Value| {
        let source = pin["source"].as_str().unwrap_or("?");
        match pin["revision"].as_str() {
            Some(revision) => format!("{source} at {revision}"),
            None => source.to_string(),
        }
    };
    let state = report["state"].as_str().unwrap_or_default();
    let action = report["action"].as_str().unwrap_or_default();
    let mut lines = Vec::new();
    let kept = match report["kept"].as_str() {
        Some("missing") => {
            Some("the pinned content is missing here: the review compares with nothing")
        }
        Some("differs") => {
            Some("the kept content no longer matches its pin: the review compares with nothing")
        }
        _ => None,
    };
    match action {
        "status" if previous.is_null() => {
            return "no team baseline; adopt one with `craft baseline --source <folder or Git URL>` (a preview; --apply adopts it)".into();
        }
        "status" => {
            let digest = previous["digest"].as_str().unwrap_or("?");
            return match report["kept"].as_str() {
                Some("matches") => format!(
                    "team baseline from {} ({digest}): content matches its pin",
                    named(previous)
                ),
                Some("missing") => format!(
                    "team baseline from {} ({digest}): content missing; restore .craft/baseline from version control, or adopt the pin again with `craft baseline --update --revision <pinned revision> --apply`",
                    named(previous)
                ),
                _ => format!(
                    "team baseline from {} ({digest}): content differs from its pin and is not used; restore .craft/baseline from version control, or review and adopt with `craft baseline --update`",
                    named(previous)
                ),
            };
        }
        "remove" => {
            lines.push(match state {
                "applied" => format!("removed the team baseline from {}; the organization, user and project layers remain", named(previous)),
                _ => format!("would remove the team baseline from {}:", named(previous)),
            });
        }
        _ if state == "current" => {
            return format!(
                "the team baseline from {} is current ({}); nothing to write",
                named(report),
                report["digest"].as_str().unwrap_or("?")
            );
        }
        _ => {
            let from = if previous.is_null() {
                String::new()
            } else {
                format!(" over {}", named(previous))
            };
            let verb = match (action, state) {
                ("update", "applied") => "updated to",
                ("update", _) => "would update to",
                (_, "applied") => "adopted",
                _ => "would adopt",
            };
            lines.push(format!(
                "{verb} the team baseline from {}{from} ({}):",
                named(report),
                report["digest"].as_str().unwrap_or("?")
            ));
        }
    }
    if let Some(kept) = kept {
        lines.push(format!("  {kept}"));
    }
    if report["review"].is_object() && report["review"] != json!({}) {
        lines.extend(review::lines(&report["review"]));
    }
    let applied = state == "applied";
    for row in report["copies"].as_array().into_iter().flatten() {
        let path = row["path"].as_str().unwrap_or("?");
        lines.push(match (row["action"].as_str().unwrap_or("?"), applied) {
            ("copy", false) => format!("  copy to {path}"),
            ("copy", true) => format!("  copied to {path}"),
            ("update", false) => format!("  replace the team copy {path}"),
            ("update", true) => format!("  replaced the team copy {path}"),
            ("remove", false) => format!("  delete the team copy {path}"),
            ("remove", true) => format!("  deleted the team copy {path}"),
            (_, _) => format!("  keep {path}: {}", row["reason"].as_str().unwrap_or("")),
        });
    }
    lines.push(match (action, state) {
        ("remove", "applied") => {
            "commit the removal of .craft/baseline/, its skill copies and the pin in .craft/project.json".into()
        }
        ("remove", _) => "run again with --apply to remove it".into(),
        (_, "applied") => COMMIT.into(),
        _ => "run again with --apply to accept it; nothing was written".into(),
    });
    lines.join("\n")
}
