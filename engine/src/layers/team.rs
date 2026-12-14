//! The team baseline: a layer a project adopts from a shared source and keeps in its own
//! repository (`.craft/baseline/`), pinned by the source, the revision it came from and the
//! digest of its content. Reading a project only checks the kept content against that digest;
//! nothing is fetched, and content that does not match is refused whole, never merged in part.
use crate::values::object;
use serde_json::Value;

pub mod review;

type Result<T = ()> = std::result::Result<T, String>;

/// Adopted content: each file by its `/`-separated path under `FOLDER`, with its bytes.
pub type Content = Vec<(String, Vec<u8>)>;

/// The layer's name in `ORDER`.
pub const ORIGIN: &str = "team";
/// The project field that pins the baseline.
pub const FIELD: &str = "baseline";
/// Where the adopted content lives, relative to the project root.
pub const FOLDER: &str = ".craft/baseline";
/// The settings file of the adopted content, relative to `FOLDER`.
pub const LAYER_FILE: &str = "layer.json";
/// The folder of the adopted skills, relative to `FOLDER`.
pub const SKILLS: &str = "skills";
/// Bounds of the adopted content: it is read on every hook.
pub const MAX_FILES: usize = 256;
pub const MAX_BYTES: usize = 4 * 1024 * 1024;
const MAX_SOURCE: usize = 2048;
const DIGEST_PREFIX: &str = "sha256:";

/// The pin as the project declares it.
#[derive(Debug, PartialEq)]
pub struct Pin<'a> {
    pub source: &'a str,
    pub revision: Option<&'a str>,
    pub digest: &'a str,
}

/// The project's pin, when it declares one; `Err` for one it cannot be.
pub fn pin(project: &Value) -> Result<Option<Pin<'_>>> {
    let Some(value) = project.get(FIELD) else {
        return Ok(None);
    };
    let map = object(value, &["source", "revision", "digest"], FIELD)?;
    let text = |field: &str| map.get(field).and_then(Value::as_str);
    let source = self::source(text("source").unwrap_or_default())?;
    let revision = match map.get("revision") {
        None => None,
        Some(Value::String(revision)) if commit(revision) => Some(revision.as_str()),
        Some(_) => return Err("baseline revision must be a full commit id".into()),
    };
    let digest = text("digest")
        .filter(|digest| {
            digest
                .strip_prefix(DIGEST_PREFIX)
                .is_some_and(|hex| hex.len() == 64 && lower_hex(hex))
        })
        .ok_or("baseline digest must be sha256: and 64 lowercase hex digits")?;
    Ok(Some(Pin {
        source,
        revision,
        digest,
    }))
}

/// A source as a person names it: a folder or a Git URL, never an option for Git and never
/// a URL that carries a secret.
pub fn source(text: &str) -> Result<&str> {
    if text.trim().is_empty()
        || text.starts_with('-')
        || text.len() > MAX_SOURCE
        || text.chars().any(char::is_control)
    {
        return Err("baseline source must be a path or a Git URL".into());
    }
    if credentials(text) {
        return Err(
            "baseline source may not hold credentials; let Git's own credential helper supply them"
                .into(),
        );
    }
    Ok(text)
}

/// Whether `source` names a Git repository (`scheme://…` or `user@host:path`) rather than a
/// folder on this machine.
pub fn git(source: &str) -> bool {
    if source.contains("://") {
        return true;
    }
    source
        .split_once(':')
        .is_some_and(|(host, _)| host.contains('@') && !host.contains('/') && !host.contains('\\'))
}

/// A revision a person asks for: a branch, tag or commit, never an option for Git.
pub fn revision(text: &str) -> Result<&str> {
    if text.is_empty()
        || text.starts_with('-')
        || text.len() > 256
        || text.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err("baseline revision must be a branch, tag or commit".into());
    }
    Ok(text)
}

/// Whether `path` of a source is adopted: the settings file and the skills, nothing else.
pub fn selected(path: &str) -> bool {
    path == LAYER_FILE || path == SKILLS || path.starts_with(&format!("{SKILLS}/"))
}

/// Names an operating system drops into folders; never part of the content.
pub const METADATA: [&str; 3] = [".DS_Store", "Thumbs.db", "desktop.ini"];

/// Names Windows reserves in any folder, with or without an extension.
const RESERVED: [&str; 4] = ["con", "prn", "aux", "nul"];

/// Whether `path` stays inside the folder it is written to on every platform: `/`-separated
/// names, none empty, `.`, `..` or `.git`, none holding `\`, `:` or a control character, none
/// ending in a dot or a space, and none a name Windows reserves.
pub fn contained(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 1024
        && path.split('/').all(|name| {
            let lower = name.to_ascii_lowercase();
            let stem = lower.split('.').next().unwrap_or_default();
            let device = stem.len() == 4
                && (stem.starts_with("com") || stem.starts_with("lpt"))
                && stem.as_bytes()[3].is_ascii_digit();
            !name.is_empty()
                && name != "."
                && name != ".."
                && lower != ".git"
                && !name.ends_with(['.', ' '])
                && !name
                    .chars()
                    .any(|c| c == '\\' || c == ':' || c.is_control())
                && !RESERVED.contains(&stem)
                && !device
        })
}

/// Refuse content with a path that would leave its folder, or two paths that name the same
/// file on a case-insensitive file system.
pub fn paths(content: &Content) -> Result {
    let mut seen: Vec<String> = Vec::new();
    for (path, _) in content {
        if !contained(path) {
            return Err(format!(
                "team baseline content {path:?} is not a plain path inside the baseline"
            ));
        }
        let folded = path.to_lowercase();
        if seen.contains(&folded) {
            return Err(format!(
                "team baseline content {path} differs from another file only by case"
            ));
        }
        seen.push(folded);
    }
    Ok(())
}

/// The project skill folders the adopted skills are copied to: together they reach every
/// host Craft supports.
pub const COPIES: [&str; 2] = [".agents/skills", ".claude/skills"];

/// The team layer's `skills.declared` joined with the project's. The layer declares its
/// skills by their place in the content (`skills/<name>`); each entry is pointed at the copy
/// in the first of `COPIES` and placed before the project's own, and an entry whose name the
/// project declares itself is left out, since the project wins. Returns the project with the
/// joined declarations, the layer without them, and the names the layer declared that remain.
pub fn declared(project: &Value, layer: &Value) -> Result<(Value, Value, Vec<String>)> {
    let Some(entries) = layer.pointer("/skills/declared") else {
        return Ok((project.clone(), layer.clone(), Vec::new()));
    };
    let entries = entries
        .as_array()
        .ok_or("skills.declared must be an array")?;
    let own: Vec<&str> = project
        .pointer("/skills/declared")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry["name"].as_str())
        .collect();
    let mut joined = Vec::new();
    let mut names = Vec::new();
    for entry in entries {
        let name = entry["name"].as_str().unwrap_or("?");
        let path = entry["path"].as_str().unwrap_or_default();
        let folder = path
            .strip_prefix(SKILLS)
            .and_then(|rest| rest.strip_prefix('/'))
            .filter(|folder| crate::contracts::kebab(folder))
            .ok_or_else(|| {
                format!("skill {name}: path must be {SKILLS}/<skill> in the team baseline")
            })?;
        if entry.pointer("/scope/modules").is_some() {
            return Err(format!(
                "skill {name}: scope.modules names project modules; declare it in the project"
            ));
        }
        if own.contains(&name) {
            continue;
        }
        let mut entry = entry.clone();
        entry["path"] = Value::String(format!("{}/{folder}", COPIES[0]));
        names.push(name.to_string());
        joined.push(entry);
    }
    let mut project = project.clone();
    if !joined.is_empty() {
        joined.extend(
            project
                .pointer("/skills/declared")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default(),
        );
        let map = project.as_object_mut().ok_or("project must be an object")?;
        let skills = map
            .entry("skills")
            .or_insert_with(|| Value::Object(Default::default()));
        skills["declared"] = Value::Array(joined);
    }
    let mut layer = layer.clone();
    if let Some(skills) = layer.get_mut("skills").and_then(Value::as_object_mut) {
        skills.remove("declared");
        if skills.is_empty() {
            layer.as_object_mut().map(|map| map.remove("skills"));
        }
    }
    Ok((project, layer, names))
}

/// The files of skill `name` in `content`, relative to its folder.
pub fn skill_files(content: &Content, name: &str) -> Content {
    let prefix = format!("{SKILLS}/{name}/");
    content
        .iter()
        .filter_map(|(path, bytes)| Some((path.strip_prefix(&prefix)?.to_string(), bytes.clone())))
        .collect()
}

/// The skill folder names in `content`.
pub fn skill_names(content: &Content) -> Vec<String> {
    let mut names: Vec<String> = content
        .iter()
        .filter_map(|(path, _)| {
            let rest = path.strip_prefix(SKILLS)?.strip_prefix('/')?;
            Some(rest.split_once('/')?.0.to_string())
        })
        .collect();
    names.dedup();
    names
}

fn sorted(mut files: Content) -> Content {
    files.sort_by(|left, right| left.0.cmp(&right.0));
    files
}

/// What to do with each copy of a team skill in the project's skill folders (`COPIES`) when
/// the kept content goes from `before` to `after` (`None`: no content). `here` reads the copy
/// now at a project path. A copy is written only where there is none, or where it is still
/// the team's earlier copy; a project's own skill of that name, or a copy edited in the
/// project, is kept and named. Each row: `path`, `skill`, `action` (`copy`, `update`,
/// `remove`, `keep` or `current`) and, for `keep`, why.
pub fn copies(
    before: Option<&Content>,
    after: Option<&Content>,
    mut here: impl FnMut(&str) -> std::result::Result<Option<Content>, String>,
) -> Result<Vec<Value>> {
    let mut names: Vec<String> = before
        .into_iter()
        .chain(after)
        .flat_map(skill_names)
        .collect();
    names.sort();
    names.dedup();
    let mut rows = Vec::new();
    for name in &names {
        let old = before
            .map(|content| sorted(skill_files(content, name)))
            .filter(|files| !files.is_empty());
        let new = after
            .map(|content| sorted(skill_files(content, name)))
            .filter(|files| !files.is_empty());
        for folder in COPIES {
            let path = format!("{folder}/{name}");
            let found = here(&path)?.map(sorted);
            let (action, reason) = match (&new, &found) {
                (new, found) if new == found => ("current", None),
                (Some(_), None) => ("copy", None),
                (Some(_), found) if found == &old => ("update", None),
                (Some(_), _) => (
                    "keep",
                    Some(
                        "the project's own skill of this name, or a copy edited in the project, is not overwritten",
                    ),
                ),
                (None, found) if found == &old => ("remove", None),
                (None, _) => ("keep", Some("edited in the project; left in place")),
            };
            let mut row = serde_json::json!({"path": path, "skill": name, "action": action});
            if let Some(reason) = reason {
                row["reason"] = serde_json::json!(reason);
            }
            rows.push(row);
        }
    }
    Ok(rows)
}

fn lower_hex(text: &str) -> bool {
    text.bytes()
        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// A full SHA-1 or SHA-256 commit id.
fn commit(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && lower_hex(text)
}

/// Whether a URL source carries a secret in its user part: any user part of an HTTP URL, where
/// it can only be a token or a password, and a password anywhere else. `git@host:repo` names
/// an SSH user, not a secret.
fn credentials(source: &str) -> bool {
    let Some((scheme, rest)) = source.split_once("://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let Some((user, _)) = authority.rsplit_once('@') else {
        return false;
    };
    let scheme = scheme.to_ascii_lowercase();
    scheme == "http" || scheme == "https" || user.contains(':')
}

/// The digest of adopted content: every file by its `/`-separated path under `FOLDER`, in
/// path order, as `path`, a newline, the SHA-256 of its bytes and a newline, hashed again.
/// A renamed, added, removed or changed file changes it.
pub fn digest(files: &[(String, Vec<u8>)]) -> String {
    let mut sorted: Vec<&(String, Vec<u8>)> = files.iter().collect();
    sorted.sort_by(|left, right| left.0.cmp(&right.0));
    let mut listing = String::new();
    for (path, bytes) in sorted {
        listing.push_str(path);
        listing.push('\n');
        listing.push_str(&crate::hash(bytes));
        listing.push('\n');
    }
    format!("{DIGEST_PREFIX}{}", crate::hash(listing.as_bytes()))
}

/// What a team layer may not set beyond any baseline layer: a safety rule that passes a
/// command. Shared content may ask or forbid; only the project decides what runs unasked.
pub fn validate(document: &Value) -> Result {
    for rule in document["safety"]["rules"].as_array().into_iter().flatten() {
        if rule["outcome"] == "allow" {
            let id = rule["id"].as_str().unwrap_or("?");
            return Err(format!(
                "safety rule {id}: a team baseline may ask or forbid, not allow; declare allow rules in the project"
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
