//! Declared rules: a standard with `match` holds files to a pattern without a model. One
//! rule forbids a pattern on the lines a change adds, requires one in the file, or, with
//! neither, finds any change to the files it selects. Each finding carries the rule's id,
//! its severity and message. The application reads the files and their added lines; the
//! result here depends only on those, so the session, a Git hook and CI agree on the same
//! content against the same base.
use crate::contracts::relative_file;
use crate::safety::secrets::{Declared, glob_match};
use crate::values::object;
use regex::{Regex, RegexBuilder};
use serde_json::{Map, Value, json};

type Result<T = ()> = std::result::Result<T, String>;

/// Finding severities, least first: `error` fails a check run, `warn` and `info` report.
pub const SEVERITIES: [&str; 3] = ["info", "warn", "error"];
const MATCH_FIELDS: [&str; 4] = ["files", "forbid", "require", "lines"];
const LINES: [&str; 2] = ["added", "all"];
const MAX_FILES: usize = 16;
const MAX_PATTERN: usize = 512;
/// Compiled size a consumer pattern may take; the engine matches in linear time.
const PATTERN_BYTES: usize = 1 << 20;
/// Findings kept per rule and file; the rest are counted.
const MAX_FINDINGS: usize = 20;
const MAX_MESSAGE: usize = 200;

fn pattern(text: &str) -> Result<Regex> {
    RegexBuilder::new(text)
        .multi_line(true)
        .crlf(true)
        .size_limit(PATTERN_BYTES)
        .dfa_size_limit(PATTERN_BYTES)
        .build()
        .map_err(|error| {
            let first = error.to_string();
            let first = first.lines().last().unwrap_or_default().trim().to_owned();
            format!("is not a valid pattern: {first}")
        })
}

/// Validate a standard's `match`, `severity` and `message`, which come together.
pub fn validate(id: &str, standard: &Map<String, Value>) -> Result {
    let Some(declared) = standard.get("match") else {
        if standard.contains_key("severity") || standard.contains_key("message") {
            return Err(format!(
                "standard {id}: severity and message belong to a rule with match"
            ));
        }
        return Ok(());
    };
    for other in ["file", "folder", "anchor", "run", "checklist", "when"] {
        if standard.contains_key(other) {
            return Err(format!("standard {id}: a rule with match takes no {other}"));
        }
    }
    match standard.get("level").and_then(Value::as_str) {
        None | Some("check") => {}
        Some(_) => {
            return Err(format!(
                "standard {id}: a rule with match is checked; a rule that needs judgement is a review standard with a checklist"
            ));
        }
    }
    let rule = object(declared, &MATCH_FIELDS, &format!("standard {id} match"))?;
    if let Some(files) = rule.get("files") {
        let files = files
            .as_array()
            .filter(|files| !files.is_empty() && files.len() <= MAX_FILES)
            .ok_or_else(|| {
                format!("standard {id} match.files takes 1..{MAX_FILES} path patterns")
            })?;
        for file in files {
            let glob = file
                .as_str()
                .ok_or_else(|| format!("standard {id} match.files entries must be text"))?;
            let braced = glob.split('{').skip(1).any(|rest| {
                rest.split('}')
                    .next()
                    .is_some_and(|inner| inner.contains('/'))
            });
            if braced || glob.ends_with('/') {
                return Err(format!(
                    "standard {id} match.files {glob}: braces hold no `/` and a folder is written `folder/**`"
                ));
            }
            relative_file(&json!(glob.replace(['*', '?', '{', '}', ','], "x")))
                .map_err(|error| format!("standard {id} match.files {glob}: {error}"))?;
        }
    }
    for field in ["forbid", "require"] {
        if let Some(text) = rule.get(field) {
            let text = text
                .as_str()
                .filter(|text| !text.is_empty() && text.chars().count() <= MAX_PATTERN)
                .ok_or_else(|| {
                    format!(
                        "standard {id} match.{field} must be a pattern of at most {MAX_PATTERN} characters"
                    )
                })?;
            pattern(text).map_err(|error| format!("standard {id} match.{field} {error}"))?;
        }
    }
    if rule.contains_key("forbid") && rule.contains_key("require") {
        return Err(format!(
            "standard {id} match takes forbid or require, not both; declare two rules"
        ));
    }
    if rule
        .get("lines")
        .is_some_and(|lines| !lines.as_str().is_some_and(|lines| LINES.contains(&lines)))
    {
        return Err(format!("standard {id} match.lines must be added or all"));
    }
    if rule.contains_key("lines") && !rule.contains_key("forbid") {
        return Err(format!("standard {id} match.lines applies to forbid only"));
    }
    if !rule.contains_key("files") && !rule.contains_key("forbid") && !rule.contains_key("require")
    {
        return Err(format!(
            "standard {id} match needs files, forbid or require"
        ));
    }
    if !standard
        .get("severity")
        .and_then(Value::as_str)
        .is_some_and(|severity| SEVERITIES.contains(&severity))
    {
        return Err(format!(
            "standard {id}: a rule needs severity info, warn or error"
        ));
    }
    if !standard
        .get("message")
        .and_then(Value::as_str)
        .is_some_and(|text| !text.trim().is_empty() && text.chars().count() <= MAX_MESSAGE)
    {
        return Err(format!(
            "standard {id}: a rule needs a message of at most {MAX_MESSAGE} characters"
        ));
    }
    Ok(())
}

/// Whether a declaration is a rule.
pub fn is_rule(standard: &Value) -> bool {
    standard.get("match").is_some()
}

/// Whether `path` matches a `match.files` pattern: `*` and `?` stay within one segment, `**`
/// spans any number, `{a,b}` is either. A pattern without `/` matches the file name in any
/// folder, as `*.ts`.
pub fn selects(glob: &str, path: &str) -> bool {
    let glob = glob.trim_start_matches("./");
    if !glob.contains('/') {
        let name = path.rsplit('/').next().unwrap_or(path);
        return segment(glob, name);
    }
    let globs: Vec<&str> = glob.split('/').collect();
    let parts: Vec<&str> = path.split('/').collect();
    segments(&globs, &parts)
}

fn segment(glob: &str, name: &str) -> bool {
    let glob: Vec<char> = glob.chars().collect();
    let name: Vec<char> = name.chars().collect();
    glob_match(&glob, &name)
}

/// Whether the segment patterns match the path segments. Each pair of positions is judged
/// once, so several `**` cost time linear in their product, never exponential.
fn segments(globs: &[&str], parts: &[&str]) -> bool {
    let mut seen = vec![None; (globs.len() + 1) * (parts.len() + 1)];
    segments_from(globs, parts, 0, 0, &mut seen)
}

fn segments_from(
    globs: &[&str],
    parts: &[&str],
    glob: usize,
    part: usize,
    seen: &mut [Option<bool>],
) -> bool {
    let slot = glob * (parts.len() + 1) + part;
    if let Some(known) = seen[slot] {
        return known;
    }
    let result = match globs.get(glob) {
        None => part == parts.len(),
        Some(&"**") => {
            (part..=parts.len()).any(|skip| segments_from(globs, parts, glob + 1, skip, seen))
        }
        Some(pattern) => parts.get(part).is_some_and(|name| {
            segment(pattern, name) && segments_from(globs, parts, glob + 1, part + 1, seen)
        }),
    };
    seen[slot] = Some(result);
    result
}

/// Whether the rule reads file content: a `forbid` or `require` pattern. A rule with neither
/// finds the change to a selected file and reads nothing.
pub fn reads_content(standard: &Value) -> bool {
    let rule = &standard["match"];
    rule.get("forbid").is_some() || rule.get("require").is_some()
}

/// Whether the rule `standard` holds `file`: its `match.files` select it (any file without
/// them) and its scope covers it. A rule that reads content never reads a file that
/// commonly holds secrets; a rule on the change alone still sees one change.
pub fn applies(settings: &Value, standard: &Value, file: &str) -> bool {
    if !is_rule(standard) || (reads_content(standard) && Declared::of(settings).secret_file(file)) {
        return false;
    }
    let selected = standard["match"]["files"].as_array().is_none_or(|files| {
        files
            .iter()
            .filter_map(Value::as_str)
            .any(|glob| selects(glob, file))
    });
    selected
        && crate::routing::scope(settings, &[json!(file)])
            .is_ok_and(|scope| super::covers(standard, &scope))
}

/// The declared rules, in declaration order, unless `routing.standardChecks` is false.
pub fn declared(settings: &Value) -> Vec<&Value> {
    if !super::checks_enabled(settings) {
        return Vec::new();
    }
    settings["standards"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|standard| is_rule(standard))
        .collect()
}

/// Whether the rule reads only the lines a change adds: a forbidden pattern, unless it says
/// `lines: all`. A required pattern reads the whole file.
pub fn reads_added(standard: &Value) -> bool {
    standard["match"].get("forbid").is_some() && standard["match"]["lines"] != "all"
}

/// A rule ready to check files: its patterns compiled once.
pub struct Matcher<'a> {
    standard: &'a Value,
    forbid: Option<Regex>,
    require: Option<Regex>,
}

impl<'a> Matcher<'a> {
    /// `None` for a declaration that is not a valid rule; validation refuses those first.
    pub fn new(standard: &'a Value) -> Option<Self> {
        let compiled = |field: &str| match standard["match"][field].as_str() {
            None => Ok(None),
            Some(text) => pattern(text).map(Some),
        };
        Some(Self {
            standard,
            forbid: compiled("forbid").ok()?,
            require: compiled("require").ok()?,
        })
    }

    /// The result over one changed `file`: `{standard, severity, file, findings: [{rule,
    /// line?, message}], more?}`, or `None` when it holds. `content` is the file now, `None`
    /// when the change deletes it; `added` the 1-based lines the change adds, `None` when
    /// every line counts (a new file, no base to compare with, or a run over all files). A
    /// rule with neither `forbid` nor `require` finds the change itself and reads nothing.
    pub fn verdict(
        &self,
        file: &str,
        content: Option<&str>,
        added: Option<&[usize]>,
    ) -> Option<Value> {
        let standard = self.standard;
        let id = standard["id"].as_str().unwrap_or_default();
        let message = standard["message"].as_str().unwrap_or_default();
        let finding = |line: Option<usize>| {
            let mut finding = json!({"rule": id, "message": message});
            if let Some(line) = line {
                finding["line"] = json!(line);
            }
            finding
        };
        let mut findings = Vec::new();
        let mut more = 0usize;
        if let Some(forbid) = &self.forbid {
            let content = content?;
            let whole = added.is_none() || standard["match"]["lines"] == "all";
            for (index, line) in content.lines().enumerate() {
                let number = index + 1;
                if (whole || added.is_some_and(|added| added.contains(&number)))
                    && forbid.is_match(line)
                {
                    if findings.len() < MAX_FINDINGS {
                        findings.push(finding(Some(number)));
                    } else {
                        more += 1;
                    }
                }
            }
        } else if let Some(require) = &self.require {
            if !require.is_match(content?) {
                findings.push(finding(None));
            }
        } else {
            findings.push(finding(None));
        }
        if findings.is_empty() {
            return None;
        }
        let mut verdict = json!({
            "standard": id,
            "severity": standard["severity"],
            "file": file,
            "findings": findings,
        });
        if more > 0 {
            verdict["more"] = json!(more);
        }
        Some(verdict)
    }
}

/// [`Matcher::verdict`] of the rule `standard`, compiled for this one file.
pub fn verdict(
    standard: &Value,
    file: &str,
    content: Option<&str>,
    added: Option<&[usize]>,
) -> Option<Value> {
    Matcher::new(standard)?.verdict(file, content, added)
}

/// Whether any of `verdicts` holds a finding of `error` severity.
pub fn fails(verdicts: &[Value]) -> bool {
    verdicts
        .iter()
        .any(|verdict| verdict["severity"] == "error")
}

#[cfg(test)]
mod tests;
