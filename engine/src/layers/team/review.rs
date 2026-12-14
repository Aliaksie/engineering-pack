//! What adopting or updating a team baseline brings into a project, before it is accepted:
//! each setting, standard, safety entry and skill the content adds, changes or removes, the
//! commands a standard runs and the scripts a skill carries. Content that cannot be adopted
//! (an invalid layer, a skill without its SKILL.md, a skill asking the host for tool
//! permissions) is refused here, so a preview never shows content `--apply` would refuse.
use super::{Content, LAYER_FILE, ORIGIN, SKILLS};
use crate::layers::{self, ENTRY_LISTS, Layer};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

type Result<T = ()> = std::result::Result<T, String>;

/// Front matter keys through which a skill asks a host for tool permissions.
const PERMISSION_KEYS: [&str; 2] = ["allowed-tools", "allowed_tools"];
/// File endings shown as scripts a skill carries; files under a `scripts/` folder are too.
const SCRIPT_ENDINGS: [&str; 9] = [
    ".sh", ".bash", ".zsh", ".ps1", ".bat", ".cmd", ".py", ".js", ".rb",
];

/// The layer document of `content`: its `layer.json`, or an empty layer without one.
pub fn document(content: &Content) -> Result<Value> {
    match content.iter().find(|(path, _)| path == LAYER_FILE) {
        Some((_, bytes)) => serde_json::from_slice(bytes)
            .map_err(|error| format!("{LAYER_FILE} is not JSON: {error}")),
        None => Ok(json!({})),
    }
}

/// One skill of the content: its folder name and its files relative to that folder.
struct Skill<'a> {
    files: Vec<(&'a str, &'a [u8])>,
}

fn skills(content: &Content) -> Result<BTreeMap<&str, Skill<'_>>> {
    let mut skills: BTreeMap<&str, Skill> = BTreeMap::new();
    for (path, bytes) in content {
        if path == LAYER_FILE {
            continue;
        }
        let Some((name, file)) = path
            .strip_prefix(SKILLS)
            .and_then(|rest| rest.strip_prefix('/'))
            .and_then(|rest| rest.split_once('/'))
        else {
            return Err(format!(
                "{path}: a team baseline holds {LAYER_FILE} and skill folders under {SKILLS}/ only"
            ));
        };
        skills
            .entry(name)
            .or_insert(Skill { files: Vec::new() })
            .files
            .push((file, bytes));
    }
    Ok(skills)
}

/// The front matter lines of a SKILL.md, without the fences.
fn front_matter(text: &str) -> Vec<&str> {
    let mut lines = text.lines();
    if lines.next().map(str::trim_end) != Some("---") {
        return Vec::new();
    }
    lines.take_while(|line| line.trim_end() != "---").collect()
}

fn script(file: &str) -> bool {
    file.starts_with("scripts/")
        || SCRIPT_ENDINGS
            .iter()
            .any(|ending| file.to_ascii_lowercase().ends_with(ending))
}

/// Refuse content a project cannot adopt as it is. The layer is validated as the team layer
/// would be read; each skill needs a SKILL.md naming its folder and may not ask the host for
/// tool permissions, which content selection never grants.
pub fn check(content: &Content) -> Result {
    super::paths(content)?;
    let document = document(content)?;
    let (known, ignored) = layers::known(&document);
    if !ignored.is_empty() {
        return Err(format!(
            "{LAYER_FILE}: fields this build does not know: {}",
            ignored.join(", ")
        ));
    }
    let (declaring, rest, _) = super::declared(&json!({"formatVersion": 1}), &known)
        .map_err(|error| format!("{LAYER_FILE}: {error}"))?;
    layers::validate(&Layer {
        origin: ORIGIN,
        label: LAYER_FILE.into(),
        document: &rest,
    })?;
    crate::contracts::validate_project(&declaring)
        .map_err(|error| format!("{LAYER_FILE}: {error}"))?;
    let skills = skills(content)?;
    for entry in declaring
        .pointer("/skills/declared")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let folder = entry["path"]
            .as_str()
            .unwrap_or_default()
            .rsplit('/')
            .next();
        if !folder.is_some_and(|folder| skills.contains_key(folder)) {
            return Err(format!(
                "{LAYER_FILE}: skill {} is declared but the baseline has no such skill folder",
                entry["name"].as_str().unwrap_or("?")
            ));
        }
    }
    for (name, skill) in skills {
        if !crate::contracts::kebab(name) {
            return Err(format!("skill folder {name} must be a kebab-case name"));
        }
        let Some((_, bytes)) = skill.files.iter().find(|(file, _)| *file == "SKILL.md") else {
            return Err(format!("skill {name} has no SKILL.md"));
        };
        let text = String::from_utf8_lossy(bytes);
        if crate::skills::front_matter_name(&text).as_deref() != Some(name) {
            return Err(format!(
                "skill {name}: its SKILL.md front matter must name it {name}"
            ));
        }
        if let Some(key) = front_matter(&text).iter().find_map(|line| {
            let key = line.split(':').next().unwrap_or_default().trim();
            PERMISSION_KEYS
                .iter()
                .find(|wanted| key.eq_ignore_ascii_case(wanted))
        }) {
            return Err(format!(
                "skill {name} asks the host for tool permissions ({key}); a team baseline does not grant them: remove the line in the source, and grant what the project needs in its own host settings"
            ));
        }
    }
    Ok(())
}

/// Leaves of a layer's settings by dotted field, without the id-merged lists.
fn leaves(value: &Value, path: &str, out: &mut BTreeMap<String, Value>) {
    if ENTRY_LISTS.contains(&path) {
        return;
    }
    match value {
        Value::Object(map) if !map.is_empty() => {
            for (key, item) in map {
                let field = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{path}.{key}")
                };
                leaves(item, &field, out);
            }
        }
        _ if path.is_empty() || path == "$schema" || path == "formatVersion" => {}
        _ => {
            out.insert(path.to_string(), value.clone());
        }
    }
}

fn entries<'a>(document: &'a Value, list: &str) -> BTreeMap<&'a str, &'a Value> {
    document
        .pointer(&format!("/{}", list.replace('.', "/")))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|entry| Some((entry["id"].as_str()?, entry)))
        .collect()
}

/// How each key of `before` and `after` changed, in key order; unchanged keys are counted.
fn compare<'a, K: Ord + Clone, V: PartialEq>(
    before: &BTreeMap<K, V>,
    after: &'a BTreeMap<K, V>,
    unchanged: &mut usize,
) -> Vec<(K, &'static str, Option<&'a V>)> {
    let mut keys: Vec<&K> = before.keys().chain(after.keys()).collect();
    keys.sort();
    keys.dedup();
    let mut rows = Vec::new();
    for key in keys {
        let change = match (before.get(key), after.get(key)) {
            (None, Some(_)) => "added",
            (Some(_), None) => "removed",
            (Some(old), Some(new)) if old != new => "changed",
            _ => {
                *unchanged += 1;
                continue;
            }
        };
        rows.push((key.clone(), change, after.get(key)));
    }
    rows
}

/// What a standard does, as a reader of the preview needs it: the anchor it names, the
/// checklist it adds, or the command `craft check` runs.
fn standard(entry: &Value) -> Map<String, Value> {
    let mut row = Map::new();
    if entry.get("disabled") == Some(&json!(true)) {
        row.insert("disables".into(), json!(true));
    } else if let Some(anchor) = entry["anchor"].as_str() {
        row.insert("anchor".into(), json!(anchor));
    } else if let Some(run) = entry.get("run") {
        let mut command = vec![run["command"].as_str().unwrap_or("?").to_string()];
        command.extend(
            run["args"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_string),
        );
        row.insert("runs".into(), json!(command.join(" ")));
    } else if entry.get("checklist").is_some() {
        row.insert("checklist".into(), json!(true));
    }
    row
}

/// What adopting `after` over `before` (`None` for a first adoption) changes. Both are
/// content that passed `check`.
pub fn review(before: Option<&Content>, after: &Content) -> Result<Value> {
    let empty = Content::new();
    let before = before.unwrap_or(&empty);
    let (old, new) = (document(before)?, document(after)?);
    let mut unchanged = 0;

    let (mut old_leaves, mut new_leaves) = (BTreeMap::new(), BTreeMap::new());
    leaves(&old, "", &mut old_leaves);
    leaves(&new, "", &mut new_leaves);
    let settings: Vec<Value> = compare(&old_leaves, &new_leaves, &mut unchanged)
        .into_iter()
        .map(|(field, change, value)| {
            let mut row = json!({"field": field, "change": change});
            if let Some(value) = value {
                row["value"] = value.clone();
            }
            row
        })
        .collect();

    let mut standards = Vec::new();
    let mut safety = Vec::new();
    for list in ENTRY_LISTS {
        let (old_entries, new_entries) = (entries(&old, list), entries(&new, list));
        let rows = compare(&old_entries, &new_entries, &mut unchanged);
        for (id, change, entry) in rows {
            let mut row = Map::new();
            if list == "standards" {
                row.insert("id".into(), json!(id));
                row.insert("change".into(), json!(change));
                row.extend(entry.map(|entry| standard(entry)).unwrap_or_default());
                standards.push(Value::Object(row));
            } else {
                row.insert("list".into(), json!(list));
                row.insert("id".into(), json!(id));
                row.insert("change".into(), json!(change));
                if let Some(outcome) = entry.and_then(|entry| entry.get("outcome")) {
                    row.insert("outcome".into(), outcome.clone());
                }
                safety.push(Value::Object(row));
            }
        }
    }

    let fingerprint = |skill: &Skill| {
        let mut files: Vec<(String, String)> = skill
            .files
            .iter()
            .map(|(file, bytes)| (file.to_string(), crate::hash(bytes)))
            .collect();
        files.sort();
        files
    };
    let old_skills: BTreeMap<&str, Vec<(String, String)>> = skills(before)?
        .iter()
        .map(|(name, skill)| (*name, fingerprint(skill)))
        .collect();
    let new_skills_files = skills(after)?;
    let new_skills: BTreeMap<&str, Vec<(String, String)>> = new_skills_files
        .iter()
        .map(|(name, skill)| (*name, fingerprint(skill)))
        .collect();
    let skills: Vec<Value> = compare(&old_skills, &new_skills, &mut unchanged)
        .into_iter()
        .map(|(name, change, files)| {
            let mut row = json!({"name": name, "change": change});
            let scripts: Vec<&str> = files
                .into_iter()
                .flatten()
                .map(|(file, _)| file.as_str())
                .filter(|file| script(file))
                .collect();
            if !scripts.is_empty() {
                row["scripts"] = json!(scripts);
            }
            row
        })
        .collect();

    Ok(json!({
        "settings": settings,
        "standards": standards,
        "safety": safety,
        "skills": skills,
        "unchanged": unchanged,
    }))
}

/// What removing the kept `content` takes away.
pub fn removal(content: &Content) -> Result<Value> {
    review(Some(content), &Content::new())
}

/// The review as lines: `+` added, `~` changed, `-` removed.
pub fn lines(review: &Value) -> Vec<String> {
    let mark = |row: &Value| match row["change"].as_str() {
        Some("added") => "+",
        Some("removed") => "-",
        _ => "~",
    };
    let rows = |name: &str| review[name].as_array().cloned().unwrap_or_default();
    let mut lines = Vec::new();
    for row in rows("settings") {
        let field = row["field"].as_str().unwrap_or("?");
        lines.push(match row.get("value") {
            Some(value) => format!("  {} setting {field} = {value}", mark(&row)),
            None => format!("  {} setting {field}", mark(&row)),
        });
    }
    for row in rows("standards") {
        let id = row["id"].as_str().unwrap_or("?");
        let what = if let Some(anchor) = row["anchor"].as_str() {
            format!(" (anchor {anchor})")
        } else if let Some(command) = row["runs"].as_str() {
            format!(" (craft check runs: {command})")
        } else if row["checklist"] == true {
            " (checklist)".to_string()
        } else if row["disables"] == true {
            " (removes the entry of this id beneath it)".to_string()
        } else {
            String::new()
        };
        lines.push(format!("  {} standard {id}{what}", mark(&row)));
    }
    for row in rows("safety") {
        let list = row["list"].as_str().unwrap_or("?");
        let id = row["id"].as_str().unwrap_or("?");
        let outcome = row["outcome"]
            .as_str()
            .map(|outcome| format!(" ({outcome})"))
            .unwrap_or_default();
        lines.push(format!("  {} {list} {id}{outcome}", mark(&row)));
    }
    for row in rows("skills") {
        let name = row["name"].as_str().unwrap_or("?");
        let scripts: Vec<&str> = row["scripts"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let carries = if scripts.is_empty() {
            String::new()
        } else {
            format!(
                " (carries scripts, never run on adoption: {})",
                scripts.join(", ")
            )
        };
        lines.push(format!("  {} skill {name}{carries}", mark(&row)));
    }
    if lines.is_empty() {
        lines.push("  no change to settings, standards, safety entries or skills".into());
    }
    lines
}
