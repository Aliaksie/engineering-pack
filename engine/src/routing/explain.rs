//! Where a route's guidance came from: for each standard, safety entry and skill, the layer
//! that supplied it, what it hid or displaced, why the route selected it, and what the host
//! may do with skills of the same name. The route is Craft's prediction; what a host lists
//! is stated only as its documented rule, and as unknown where no rule is recorded.
use crate::layers;
use crate::skills;
use serde_json::{Map, Value, json};

/// One SKILL.md found under a name a route skill could be listed by, in a folder the host
/// reads: `scope` is `project` or `user`; `digest` is the SHA-256 of the whole file.
pub struct Copy {
    pub path: String,
    pub scope: &'static str,
    pub name: Option<String>,
    pub digest: Option<String>,
}

/// What the explanation reads besides the settings and the route.
pub struct Facts<'a> {
    pub host: &'a str,
    /// Field → each value it took, in merge order, as `craft config --explain` reads it.
    pub history: &'a Map<String, Value>,
    pub copies: &'a [Copy],
    /// Package skill (`package:skill`) → SHA-256 of its SKILL.md in the installed package;
    /// empty when no installed package was found.
    pub packaged: &'a Map<String, Value>,
}

const ROUTE_ONLY: &str =
    "prediction from declarations; the host's own listing decides what it loads";

fn strings(value: &Value) -> impl Iterator<Item = &str> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
}

/// The layer that set `field` last and the steps beneath it, latest first.
fn origin(history: &Map<String, Value>, field: &str) -> Option<(Value, Vec<Value>)> {
    let (last, earlier) = history.get(field)?.as_array()?.split_last()?;
    let hidden = earlier
        .iter()
        .rev()
        .map(|step| {
            if step.get("disabled").is_some() {
                json!({"origin": step["origin"], "disabled": true})
            } else {
                json!({"origin": step["origin"]})
            }
        })
        .collect();
    Some((last["origin"].clone(), hidden))
}

/// The id inside `prefix[id]`.
fn entry_id<'a>(field: &'a str, prefix: &str) -> Option<&'a str> {
    field
        .strip_prefix(prefix)?
        .strip_prefix('[')?
        .strip_suffix(']')
}

fn standards(settings: &Value, route: &Value, history: &Map<String, Value>) -> Vec<Value> {
    let declared = settings["standards"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    let mut rows: Vec<Value> = route["standards"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|standard| {
            let id = standard["id"].as_str().unwrap_or_default();
            let mut row = json!({"id": id, "level": standard["level"], "status": "applies"});
            match origin(history, &format!("standards[{id}]")) {
                Some((layer, hidden)) => {
                    row["layer"] = layer;
                    if !hidden.is_empty() {
                        row["overrides"] = Value::Array(hidden);
                    }
                }
                // Not declared by any layer: one of Craft's defaults for the kind of work.
                None => row["layer"] = json!("craft-default"),
            }
            let scope = declared
                .iter()
                .find(|entry| entry["id"] == id)
                .and_then(|entry| entry.get("scope"));
            row["selectedBy"] = match scope {
                Some(scope) => json!({"scope": scope}),
                None if row["layer"] == "craft-default" => {
                    json!({"intent": route["intent"], "rule": "anchors.defaults"})
                }
                None => json!({"scope": "every change"}),
            };
            row
        })
        .collect();
    for (field, steps) in history {
        let Some(id) = entry_id(field, "standards") else {
            continue;
        };
        let Some((last, _)) = steps.as_array().and_then(|steps| steps.split_last()) else {
            continue;
        };
        if last.get("disabled").is_none() {
            continue;
        }
        let (layer, hidden) = origin(history, field).expect("history row");
        let mut row = json!({"id": id, "status": "disabled", "layer": layer});
        if !hidden.is_empty() {
            row["overrides"] = Value::Array(hidden);
        }
        rows.push(row);
    }
    rows
}

fn safety(history: &Map<String, Value>) -> Vec<Value> {
    history
        .iter()
        .filter(|(field, _)| layers::beneath(field, "safety"))
        .filter_map(|(field, _)| {
            let (layer, hidden) = origin(history, field)?;
            let steps = history[field].as_array()?;
            let off = steps.last()?.get("disabled").is_some();
            let mut row = json!({"field": field, "layer": layer});
            if off {
                row["status"] = json!("disabled");
            }
            if !hidden.is_empty() {
                row["overrides"] = Value::Array(hidden);
            }
            Some(row)
        })
        .collect()
}

/// The folder name a host lists a route skill by: the bare name for a project skill,
/// `package-skill` on hosts with flat names; `None` on plugin hosts, whose package skills
/// live inside the plugin and are listed under its namespace.
fn folder_name(skill: &str, plugin_names: bool) -> Option<String> {
    if skills::consumer(skill) || !plugin_names {
        return Some(skills::host_name(skill, plugin_names));
    }
    None
}

/// The skill's own name: `review-code` for `craft-delivery:review-code` or
/// `project:review-code`.
fn bare(skill: &str) -> &str {
    skill.split_once(':').map_or(skill, |(_, name)| name)
}

/// What the host table records about listing skills of the same name; `None` where it
/// records nothing.
fn discovery(host: &str) -> Option<&'static Value> {
    let discovery = &skills::hosts()[host]["listing"]["discovery"];
    discovery.is_object().then_some(discovery)
}

fn same_name(copies: &[&Copy], host: &str) -> Option<Value> {
    let scopes: Vec<&str> = copies.iter().map(|copy| copy.scope).collect();
    if copies.len() < 2 {
        return None;
    }
    let rule = discovery(host).map_or("unknown", |d| d["sameName"].as_str().unwrap_or("unknown"));
    let resolution = match rule {
        "user-wins" if scopes.contains(&"user") && scopes.contains(&"project") => {
            let user = copies
                .iter()
                .find(|copy| copy.scope == "user")
                .expect("user copy");
            format!(
                "{host} runs the user copy {}; the project copy is not used under this name",
                user.path
            )
        }
        "both-listed" => {
            format!("{host} lists every copy; which one runs is the model's or user's choice")
        }
        _ => format!("{host} records no rule for skills of the same name; resolution unknown"),
    };
    Some(json!({"rule": rule, "resolution": resolution}))
}

fn built_in(name: &str, host: &str) -> Option<Value> {
    let discovery = discovery(host)?;
    if !strings(&discovery["builtIns"]).any(|built| built == name) {
        return None;
    }
    let rule = discovery["builtInName"].as_str().unwrap_or("unknown");
    let resolution = match rule {
        "skill-wins" => format!(
            "the skill replaces {host}'s built-in {name}; its aliases still run the built-in"
        ),
        _ => format!(
            "{host} records no rule for a skill named like its built-in {name}; resolution unknown"
        ),
    };
    Some(json!({"name": name, "rule": rule, "resolution": resolution}))
}

/// Whether a copy is the installed package skill, or another file under its name.
fn compared(copy: &Copy, packaged: Option<&Value>) -> &'static str {
    match (copy.digest.as_deref(), packaged.and_then(Value::as_str)) {
        (Some(own), Some(installed)) if own == installed => "same-as-installed-package",
        (Some(_), Some(_)) => "differs-from-installed-package",
        _ => "not-compared",
    }
}

/// What upgrading the package does to the skill and to each copy found under its name.
fn upgrade(skill: &str, plugin_names: bool, copies: &[Value]) -> Value {
    if skills::consumer(skill) {
        return json!("the project owns it; a package upgrade does not touch it");
    }
    if plugin_names {
        let mut text = "the host's plugin installer replaces it inside the plugin".to_string();
        if !copies.is_empty() {
            text.push_str("; copies in skill folders stay as they are and are listed beside it");
        }
        return json!(text);
    }
    let edited = copies.iter().any(|copy| {
        copy["scope"] == "project" && copy["content"] == "differs-from-installed-package"
    });
    if edited {
        json!("merging the upgraded overlay replaces the project copy, and its local edits with it")
    } else if copies.iter().any(|copy| copy["scope"] == "project") {
        json!("merging the upgraded overlay replaces the project copy")
    } else {
        json!("unknown: no copy found under its name in a folder the host reads")
    }
}

fn copy_row(copy: &Copy, packaged: Option<&Value>, skill: &str) -> Value {
    let mut row = json!({"path": copy.path, "scope": copy.scope});
    match copy.name.as_deref() {
        Some(name) => row["name"] = json!(name),
        None => row["name"] = Value::Null,
    }
    if !skills::consumer(skill) {
        row["content"] = json!(compared(copy, packaged));
    }
    row
}

/// How a project's declarations or a layer changed this skill in the route.
fn decision(skill: &str, sources: &[Value], history: &Map<String, Value>) -> Map<String, Value> {
    let mut row = Map::new();
    let replacement = sources.iter().find(|source| {
        source.get("status").is_none() && strings(&source["replaces"]).any(|target| target == skill)
    });
    let own = sources.iter().find(|source| source["skill"] == skill);
    if let Some(replacement) = replacement {
        row.insert("status".into(), json!("replaced"));
        row.insert("replacedBy".into(), replacement["skill"].clone());
        row.insert("layer".into(), json!("project"));
        row.insert(
            "reason".into(),
            json!(format!(
                "skills.declared {} replaces it",
                bare(replacement["skill"].as_str().unwrap_or_default())
            )),
        );
        row.insert(
            "change".into(),
            json!("remove the declaration from skills.declared to route the package skill again"),
        );
        return row;
    }
    match own.and_then(|source| source["status"].as_str()) {
        Some("disabled") => {
            let layer =
                origin(history, "skills.disables").map_or(json!("project"), |(layer, _)| layer);
            row.insert("status".into(), json!("disabled"));
            row.insert("layer".into(), layer.clone());
            row.insert(
                "reason".into(),
                json!(format!(
                    "skills.disables in the {} layer names it",
                    layer.as_str().unwrap_or("project")
                )),
            );
            row.insert(
                "change".into(),
                json!(format!(
                    "remove it from skills.disables in the {} layer",
                    layer.as_str().unwrap_or("project")
                )),
            );
        }
        Some("unavailable") => {
            row.insert("status".into(), json!("unavailable"));
            row.insert("layer".into(), json!("project"));
            row.insert("reason".into(), own.expect("source")["reason"].clone());
        }
        Some("not-installed") => {
            row.insert("status".into(), json!("not-installed"));
            row.insert(
                "reason".into(),
                json!("the host has not installed its package"),
            );
        }
        _ => {}
    }
    row
}

/// Why the route selected a skill it names.
fn selected_by(skill: &Value, route: &Value, sources: &[Value]) -> Value {
    let id = skill.as_str().unwrap_or_default();
    if let Some(source) = sources
        .iter()
        .find(|source| source["skill"] == *skill && source.get("status").is_none())
    {
        return match source.get("replaces") {
            Some(replaces) => {
                json!({"declaration": format!("skills.declared {}", bare(id)), "replaces": replaces})
            }
            None => {
                json!({"declaration": format!("skills.declared {}", bare(id)), "scope": "matched"})
            }
        };
    }
    let selection = route["loading"]["selections"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|entry| strings(&entry["skills"]).any(|s| s == id));
    match selection {
        Some(entry) => json!({"catalog": entry["id"], "when": entry["reason"]}),
        None => json!({"modules": "the stack skills of a selected module"}),
    }
}

/// Every skill a route names, then those it left out: replaced, disabled, unavailable or not
/// installed. These are the names whose copies an explanation looks for.
pub fn named(route: &Value) -> Vec<Value> {
    let mut named: Vec<Value> = route["skills"].as_array().cloned().unwrap_or_default();
    for source in route["skillSources"].as_array().into_iter().flatten() {
        for skill in std::iter::once(&source["skill"])
            .chain(source["replaces"].as_array().into_iter().flatten())
        {
            if skill.is_string() && !named.contains(skill) {
                named.push(skill.clone());
            }
        }
    }
    named
}

/// The folder names a host could list `skill` under: its own name and, on hosts with flat
/// names, `package-skill`.
pub fn folder_names(skill: &str, host: &str) -> Vec<String> {
    let mut names = vec![bare(skill).to_string()];
    if let Some(listed) = folder_name(skill, skills::plugin_names(host))
        && !names.contains(&listed)
    {
        names.push(listed);
    }
    names
}

/// The explanation of one route: standards, safety entries and skills with their origin.
pub fn explain(settings: &Value, route: &Value, facts: &Facts) -> Value {
    let plugin_names = skills::plugin_names(facts.host);
    let sources = route["skillSources"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    let named = named(route);
    let skills: Vec<Value> = named
        .iter()
        .map(|skill| {
            let id = skill.as_str().unwrap_or_default();
            let mut row = Map::new();
            row.insert("skill".into(), skill.clone());
            let team = skills::consumer(id)
                && strings(&settings["skills"]["team"]).any(|name| name == bare(id));
            row.insert(
                "owner".into(),
                json!(if team {
                    "team"
                } else if skills::consumer(id) {
                    "project"
                } else {
                    "package"
                }),
            );
            row.insert(
                "listedAs".into(),
                json!(skills::host_name(id, plugin_names)),
            );
            let changed = decision(id, sources, facts.history);
            if changed.is_empty() {
                row.insert("status".into(), json!("routed"));
                row.insert("selectedBy".into(), selected_by(skill, route, sources));
            }
            row.extend(changed);
            let names = folder_names(id, facts.host);
            let packaged = facts.packaged.get(id);
            let found: Vec<&Copy> = facts
                .copies
                .iter()
                .filter(|copy| {
                    let dir = copy.path.rsplit('/').next().unwrap_or_default();
                    names.iter().any(|name| name == dir)
                })
                .collect();
            let copies: Vec<Value> = found
                .iter()
                .map(|copy| copy_row(copy, packaged, id))
                .collect();
            if !copies.is_empty() {
                row.insert("copies".into(), json!(copies));
            }
            let mut host = Map::new();
            if let Some(rule) = same_name(&found, facts.host) {
                host.insert("sameName".into(), rule);
            }
            let listed = skills::host_name(id, plugin_names);
            if let Some(rule) = built_in(&listed, facts.host) {
                host.insert("builtIn".into(), rule);
            }
            if !host.is_empty() {
                row.insert("host".into(), Value::Object(host));
            }
            let upgrade = if team {
                json!("`craft baseline --update` replaces its copies; a copy edited in the project is kept and reported")
            } else {
                upgrade(id, plugin_names, &copies)
            };
            row.insert("upgrade".into(), upgrade);
            Value::Object(row)
        })
        .collect();
    let evidence = discovery(facts.host).map_or_else(
        || json!({"host": facts.host, "evidence": "none recorded: same-name and built-in resolution unknown"}),
        |d| json!({"host": facts.host, "evidence": d["evidence"], "source": d["source"]}),
    );
    json!({
        "standards": standards(settings, route, facts.history),
        "safety": safety(facts.history),
        "skills": skills,
        "steps": steps(route),
        "hostRules": evidence,
        "packagesCompared": facts.packaged.len(),
        "packageSkills": named.iter().filter(|skill| skill.as_str().is_some_and(|s| !skills::consumer(s))).count(),
        "basis": ROUTE_ONLY,
    })
}

/// Each step the route carries, with the catalog entry and selector that chose it.
fn steps(route: &Value) -> Vec<Value> {
    let selections = route["loading"]["selections"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    route["steps"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|step| {
            let when = selections
                .iter()
                .find(|entry| entry["id"] == step["id"])
                .map_or(Value::Null, |entry| entry["reason"].clone());
            let mut row = json!({"id": step["id"], "step": step["step"], "selectedBy": {"catalog": step["id"], "when": when}});
            for key in ["reference", "path"] {
                if let Some(value) = step.get(key) {
                    row[key] = value.clone();
                }
            }
            row
        })
        .collect()
}

fn hidden_text(row: &Value) -> String {
    let hidden: Vec<String> = strings_of(&row["overrides"]);
    if hidden.is_empty() {
        String::new()
    } else {
        format!(" over {}", hidden.join(", "))
    }
}

fn strings_of(steps: &Value) -> Vec<String> {
    steps
        .as_array()
        .into_iter()
        .flatten()
        .map(|step| {
            let origin = step["origin"].as_str().unwrap_or("?");
            if step["disabled"] == true {
                format!("disabled ({origin})")
            } else {
                origin.to_string()
            }
        })
        .collect()
}

/// Why the route selected a skill, as one phrase.
fn selected_text(selected: &Value) -> Option<String> {
    if let Some(declaration) = selected["declaration"].as_str() {
        return Some(match selected.get("replaces") {
            Some(replaces) => format!(
                "{declaration} replaces {}",
                strings(replaces).collect::<Vec<_>>().join(", ")
            ),
            None => format!("{declaration}, whose scope matches"),
        });
    }
    if let Some(catalog) = selected["catalog"].as_str() {
        return Some(format!(
            "Craft's catalog entry {catalog} for {}",
            selected["when"]
        ));
    }
    selected["modules"].as_str().map(str::to_string)
}

/// The explanation as text: one line per item, its consequences indented beneath it.
pub fn text(route: &Value) -> String {
    let explanation = &route["explanation"];
    let mut lines = vec![format!(
        "intent {}{}",
        route["intent"].as_str().unwrap_or("?"),
        route["prompt"]
            .as_str()
            .map(|_| " (from the prompt)".to_string())
            .unwrap_or_default()
    )];
    let standards = explanation["standards"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    if !standards.is_empty() {
        lines.push("standards:".into());
    }
    for row in standards {
        let id = row["id"].as_str().unwrap_or("?");
        let layer = row["layer"].as_str().unwrap_or("?");
        let hidden = hidden_text(row);
        if row["status"] == "disabled" {
            lines.push(format!("  {id}: disabled by the {layer} layer{hidden}"));
        } else {
            let level = row["level"].as_str().unwrap_or("?");
            let why = match &row["selectedBy"]["scope"] {
                Value::String(text) => text.clone(),
                Value::Null => "Craft's default for the kind of work".to_string(),
                scope => format!("scope {scope}"),
            };
            lines.push(format!(
                "  {id} ({level}) from the {layer} layer{hidden}; {why}"
            ));
        }
    }
    let safety = explanation["safety"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    if !safety.is_empty() {
        lines.push("safety:".into());
    }
    for row in safety {
        let field = row["field"].as_str().unwrap_or("?");
        let layer = row["layer"].as_str().unwrap_or("?");
        let off = if row["status"] == "disabled" {
            " disabled"
        } else {
            ""
        };
        lines.push(format!(
            "  {field}{off} from the {layer} layer{}",
            hidden_text(row)
        ));
    }
    let skills = explanation["skills"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    if !skills.is_empty() {
        lines.push("skills:".into());
    }
    for row in skills {
        let skill = row["skill"].as_str().unwrap_or("?");
        let line = match row["status"].as_str().unwrap_or("?") {
            "replaced" => format!(
                "  {skill}: replaced by {}",
                row["replacedBy"].as_str().unwrap_or("?")
            ),
            "routed" => format!(
                "  {skill}: routed{}, listed as {}",
                if row["owner"] == "team" {
                    " from the team baseline"
                } else {
                    ""
                },
                row["listedAs"].as_str().unwrap_or("?")
            ),
            status => format!("  {skill}: {status}"),
        };
        lines.push(line);
        if let Some(why) = selected_text(&row["selectedBy"]) {
            lines.push(format!("    why: {why}"));
        }
        if let Some(reason) = row["reason"].as_str() {
            lines.push(format!("    why: {reason}"));
        }
        if let Some(change) = row["change"].as_str() {
            lines.push(format!("    to change: {change}"));
        }
        for copy in row["copies"].as_array().into_iter().flatten() {
            let content = copy["content"]
                .as_str()
                .map(|c| format!(", {}", c.replace('-', " ")))
                .unwrap_or_default();
            lines.push(format!(
                "    copy: {} ({}{content})",
                copy["path"].as_str().unwrap_or("?"),
                copy["scope"].as_str().unwrap_or("?")
            ));
        }
        for key in ["sameName", "builtIn"] {
            if let Some(resolution) = row["host"][key]["resolution"].as_str() {
                lines.push(format!("    host: {resolution}"));
            }
        }
        if let Some(upgrade) = row["upgrade"].as_str() {
            lines.push(format!("    upgrade: {upgrade}"));
        }
    }
    let steps = explanation["steps"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    if !steps.is_empty() {
        lines.push("steps:".into());
    }
    for row in steps {
        lines.push(format!(
            "  {}: {}",
            row["id"].as_str().unwrap_or("?"),
            row["step"].as_str().unwrap_or("?")
        ));
        if let Some(why) = selected_text(&row["selectedBy"]) {
            lines.push(format!("    why: {why}"));
        }
        if let Some(read) = row["path"].as_str().or(row["reference"].as_str()) {
            lines.push(format!("    read: {read}"));
        }
    }
    let rules = &explanation["hostRules"];
    lines.push(match rules["source"].as_str() {
        Some(source) => format!(
            "host rules for {}: {} ({source})",
            rules["host"].as_str().unwrap_or("?"),
            rules["evidence"].as_str().unwrap_or("?")
        ),
        None => format!("host rules: {}", rules["evidence"].as_str().unwrap_or("?")),
    });
    let compared = explanation["packagesCompared"].as_u64().unwrap_or(0);
    let packaged = explanation["packageSkills"].as_u64().unwrap_or(0);
    if packaged > 0 && compared == 0 {
        lines.push("installed packages: not found; copies not compared with them".into());
    } else if compared < packaged {
        lines.push(format!(
            "installed packages: {compared} of {packaged} package skills found to compare copies with"
        ));
    }
    lines.push(format!("note: {ROUTE_ONLY}"));
    let mut text = lines.join("\n");
    text.push('\n');
    text
}

#[cfg(test)]
mod tests;
